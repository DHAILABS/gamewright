const get = id => document.getElementById(id);
const canvas = get('scene');
function overlay(mode, message, choices=false) {
    get('overlay').hidden = false;
    get('mode').textContent = mode;
    get('message').textContent = message;
    get('choices').hidden = !choices;
    document.querySelector('header').inert = document.querySelector('footer').inert = true;
}
function failure(error) {
    console.error(error);
    overlay('Unable to play',error.message || String(error));
}

async function start() {
    if (!window.DecompressionStream) throw Error('This game needs a browser with gzip support');
    const raw = Uint8Array.from(atob(packed), c=>c.charCodeAt(0));
    const bytes = await new Response(new Blob([raw]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
    const {instance} = await WebAssembly.instantiate(bytes,{});
    const e = instance.exports, decoder = new TextDecoder();
    // A growth of WASM memory detaches any typed array pointing into it.
    const read = () => decoder.decode(new Uint8Array(e.memory.buffer,e.gw_ptr(),e.gw_len()));
    if (e.gw_version()!==1) throw Error('Unknown Gamewright web version');
    if (!e.gw_init()) throw Error(read());
    const meta = JSON.parse(read());
    get('title').textContent = document.title = meta.title;
    get('watch').hidden = get('demo').hidden = !meta.replay;
    let draw = renderer(canvas,e);
    let paused=false, lost=false, finished=false, replay=false, reset=true;
    let time=0, previous=null, request=0, bursts=[];
    const keys = new Set();
    let move=null, look=null, yaw=0, pitch=0, dx=0, dz=0, action=false;
    const stick = get('stick');
    function clear() {
        keys.clear();
        move = look = null;
        yaw = pitch = dx = dz = 0;
        action = false;
        stick.style.display = '';
        previous = null;
    }
    function suspend() {
        clear();
        paused = true;
        cancelAnimationFrame(request);
        if (!lost && !finished) {
            overlay(meta.title,'Paused',true);
            get('resume').hidden=false;
            get('resume').focus();
        }
    }
    function resume() {
        if (lost || finished) return;
        get('overlay').hidden=true;
        document.querySelector('header').inert = document.querySelector('footer').inert = false;
        paused=false;
        previous=null;
        cancelAnimationFrame(request);
        request=requestAnimationFrame(tick);
    }
    function restart(watch) {
        if (lost) return;
        clear();
        time=0;
        bursts=[];
        reset=true;
        finished=false;
        replay=watch;
        get('watch').querySelector('span').textContent=watch ? 'Play yourself' : 'Watch run';
        get('keys').hidden=get('touch').hidden=watch;
        resume();
    }
    get('pause').onclick=suspend;
    get('resume').onclick=resume;
    get('again').onclick=()=>restart(false);
    get('watch').onclick=()=>restart(!replay);
    get('demo').onclick=()=>restart(true);
    get('screen').hidden=!document.fullscreenEnabled;
    get('screen').onclick=async()=>{
        try {
            if (document.fullscreenElement) await document.exitFullscreen();
            else await document.documentElement.requestFullscreen();
        } catch { get('screen').hidden=true; }
    };
    let audio;
    const sound=get('sound');
    sound.hidden=!window.AudioContext;
    function chime(end) {
        if (!audio || sound.ariaPressed!=='true') return;
        (end ? [392,493.88,587.33,784,987.77] : [587.33,880,1174.66]).forEach((hz,i)=>{
            const t=audio.currentTime+.115*i;
            const sine=audio.createOscillator(), volume=audio.createGain();
            sine.frequency.value=hz;
            volume.gain.setValueAtTime(0,t);
            volume.gain.linearRampToValueAtTime(.065,t+.014);
            volume.gain.exponentialRampToValueAtTime(.0001,t+1.35);
            sine.connect(volume).connect(audio.destination);
            sine.start(t);
            sine.stop(t+1.4);
        });
    }
    sound.onclick=async()=>{
        audio ??= new AudioContext();
        const on=sound.ariaPressed!=='true';
        if (on) await audio.resume();
        else { await audio.close(); audio=null; }
        sound.ariaPressed=String(on);
        sound.ariaLabel=sound.title=on ? 'Mute sound' : 'Enable sound';
        if (on) chime(false);
    };

    addEventListener('keydown',ev=>{
        if (lost || ev.ctrlKey || ev.altKey || ev.metaKey) return;
        if (ev.code==='Escape' && !ev.repeat) return paused ? resume() : suspend();
        if (ev.code==='KeyR' && !ev.repeat) return restart(false);
        if (paused || finished || replay) return;
        if (ev.code==='Space' && ev.target instanceof HTMLButtonElement) return;
        if (ev.code==='Space' && !ev.repeat) action=true;
        keys.add(ev.code);
        if (ev.code.startsWith('Arrow') || ev.code==='Space') ev.preventDefault();
    });
    addEventListener('keyup',ev=>keys.delete(ev.code));
    addEventListener('blur',()=>{ if (!paused && !finished) suspend(); });
    document.addEventListener('visibilitychange',()=>{
        if (document.hidden && !paused && !finished) suspend();
    });
    canvas.onpointerdown=ev=>{
        if (paused || replay || finished || ev.button!==0) return;
        const start={id:ev.pointerId,x:ev.clientX,y:ev.clientY};
        if (ev.pointerType!=='mouse' && ev.clientX<innerWidth/2) {
            if (move) return;
            move=start;
            stick.style.cssText='display:block;left:'+move.x+'px;top:'+move.y+'px';
            stick.firstElementChild.style.transform='';
        } else {
            if (look) return;
            look=start;
        }
        canvas.setPointerCapture(ev.pointerId);
    };
    canvas.onpointermove=ev=>{
        if (move?.id===ev.pointerId) {
            const x=ev.clientX-move.x, z=ev.clientY-move.y;
            const length=Math.max(40,Math.hypot(x,z));
            dx=x/length;
            dz=z/length;
            stick.firstElementChild.style.transform='translate('+dx*30+'px,'+dz*30+'px)';
        } else if (look?.id===ev.pointerId) {
            const scale=ev.pointerType==='mouse' ? .004 : .007;
            yaw+=(ev.clientX-look.x)*scale;
            pitch-=(ev.clientY-look.y)*scale;
            look.x=ev.clientX;
            look.y=ev.clientY;
        }
    };
    canvas.onpointerup=canvas.onpointercancel=canvas.onlostpointercapture=ev=>{
        if (look?.id===ev.pointerId) look=null;
        if (move?.id===ev.pointerId) {
            move=null;
            dx=dz=0;
            stick.style.display='';
        }
    };
    canvas.addEventListener('webglcontextlost',ev=>{
        ev.preventDefault();
        lost=true;
        suspend();
        overlay(meta.title,'Restoring graphics…');
    });
    canvas.addEventListener('webglcontextrestored',()=>{
        try {
            draw=renderer(canvas,e);
            lost=false;
            if (finished) overlay(meta.title,meta.finish,true);
            else suspend();
        } catch (error) { failure(error); }
    });

    function hud(f) {
        const gems=get('gems');
        if (gems.children.length!==f.progress.length) {
            gems.replaceChildren(...f.progress.map(()=>document.createElement('i')));
        }
        f.progress.forEach((lit,i)=>gems.children[i].classList.toggle('lit',lit));
        if (get('task').textContent!==f.task) get('task').textContent=f.task;
        if (f.complete) {
            finished=true;
            clear();
            overlay(meta.title,meta.finish,true);
            get('resume').hidden=true;
            get('again').focus();
        }
    }
    const held = (...codes)=>Number(codes.some(code=>keys.has(code)));
    function tick(now) {
        if (lost || paused || finished) return;
        try {
            // Replays catch up through the game's own fixed ticks. Cap manual
            // movement more tightly so one slow draw cannot move across a room.
            const dt=previous===null ? 0 : Math.max(0,Math.min(replay ? 1 : .1,(now-previous)*.001));
            previous=now;
            time+=dt;
            const aspect=Math.max(canvas.clientWidth,1)/Math.max(canvas.clientHeight,1);
            const flags=held('ShiftLeft','ShiftRight') | (action?2:0) | (reset?4:0) | (replay?8:0);
            const x=dx+held('KeyD')-held('KeyA');
            const z=dz+held('KeyS','ArrowDown')-held('KeyW','ArrowUp');
            yaw+=(held('ArrowRight')-held('ArrowLeft'))*dt*1.85;
            if (!e.gw_step(time,dt,aspect,x,z,yaw,pitch,flags)) throw Error(read());
            action=reset=false;
            yaw=pitch=0;
            const [frame,vp]=JSON.parse(read());
            bursts=bursts.filter(b=>time-b.start<1);
            for (const p of frame.bursts) bursts.push({p,start:time});
            if (frame.bursts.length || frame.complete) chime(frame.complete);
            draw(frame,vp,time,bursts);
            hud(frame);
            if (!finished) request=requestAnimationFrame(tick);
        } catch (error) { paused=true; failure(error); }
    }
    resume();
}
start().catch(failure);
