import {cinema} from './cinema.js';
const el=id=>document.getElementById(id), keys=new Set();
const canvas=el('screen'), movie=el('cinema');
let playing=false, generation=0, muted=false, audio, gain, clip, runtime, packed;
let snow=0,activate=false;
let orbit=null,drag=null;
const orbitButton=el('orbit');
function inspect(view){
    orbit=view;
    orbitButton.textContent=view?'Follow':'Orbit';
    canvas.style.cursor=view?'grab':'auto';
}
orbitButton.onclick=()=>inspect(orbit?null:[Math.PI-.6,.02,.96]);
canvas.onpointerdown=e=>{
    if(!playing)return;
    drag=[e.clientX,e.clientY];canvas.setPointerCapture(e.pointerId);
};
canvas.onlostpointercapture=()=>{drag=null;};
canvas.onpointermove=e=>{
    if(!drag||!playing)return;
    const [a,b,r]=orbit||[0,.09,3.42];
    inspect([a+(drag[0]-e.clientX)*.009,Math.max(-.48,Math.min(.77,b+(e.clientY-drag[1])*.006)),r]);
    drag=[e.clientX,e.clientY];
};
canvas.onwheel=e=>{
    e.preventDefault();
    const [a,b,r]=orbit||[0,.09,3.42];
    inspect([a,b,Math.max(.54,Math.min(4.4,r*Math.exp(e.deltaY*.001)))]);
};

if(location.hash==='#film')watch();
if(location.hash==='#walk')watch('walk.mp4');
function exit(){
    playing=false;generation++;keys.clear();activate=false;
    if(audio)audio.close();
    audio=null;
    movie.pause();
    for(const id of ['cinema','back','screen','hud'])el(id).hidden=true;
    el('menu').hidden=false;el('message').textContent='';el('play').disabled=false;
    el('play').textContent='Play';
}
function fail(text){
    exit();el('message').textContent=text;
}
function watch(src='lowline.mp4'){
    if(movie.getAttribute('src')!==src)movie.src=src;
    exit();el('menu').hidden=true;movie.hidden=false;el('back').hidden=false;
    movie.currentTime=0;movie.play().catch(()=>{});
}
async function load(){
    const res=await fetch('district.bin');
    if(!res.ok)throw Error('District download failed. Try reloading.');
    const buf=await new Response(res.body.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
    const n=new DataView(buf).getUint32(0,true);
    const manifest=JSON.parse(new TextDecoder().decode(new Uint8Array(buf,4,n)));
    const files={};
    let offset=n+4;
    for(const [name,length] of Object.entries(manifest)){
        files[name]=new Uint8Array(buf,offset,length);offset+=length;
    }
    if(offset!==buf.byteLength)throw Error('Incomplete district data.');
    const {instance}=await WebAssembly.instantiate(files.wasm);
    return {w:instance.exports,files};
}
function cue(start,length,loop=false){
    if(!audio||!clip)return;
    const source=audio.createBufferSource();
    source.buffer=clip;source.connect(gain);source.loop=loop;
    if(loop){source.loopStart=0;source.loopEnd=length;source.start();}
    else source.start(0,start,length);
}
async function play(){
    const session=++generation;
    el('message').textContent='';
    if(!navigator.gpu){fail('Live play needs WebGPU. You can watch the film here.');return;}
    el('play').disabled=true;el('play').textContent='Loading…';
    try{
        const ac=audio=new AudioContext();
        await ac.resume();
        packed??=load();
        const {w,files}=await packed;
        if(session!==generation)return;
        gain=audio.createGain();gain.gain.value=muted?0:.91;gain.connect(audio.destination);
        const music=ac.decodeAudioData(files.mix.slice().buffer);
        const start=()=>{const p=w.start(files.motion.length/4);new Uint8Array(w.memory.buffer,p,files.motion.length).set(files.motion);};
        const data=()=>{
            const ptr=w.draw(false,canvas.width,canvas.height,snow);
            return new Uint8Array(w.memory.buffer,ptr,w.info(0)*4);
        };
        start();snow=0;inspect(null);drag=null;
        const tier=el('quality').value;
        if(runtime?.choice!==tier){
            el('play').textContent='Warming up…';
            const launch=await cinema(canvas,files,tier,data().byteLength,text=>{runtime=null;fail(text);});
            const renderer=await launch(data());
            if(session!==generation){renderer.dispose();return;}
            runtime?.dispose();
            runtime={...renderer,choice:tier};canvas.dataset.tier=runtime.tier;
        }
        clip=await music;
        if(session!==generation)return;
        start();cue(0,40,true);
        el('menu').hidden=true;canvas.hidden=false;canvas.tabIndex=-1;canvas.focus();el('hud').hidden=false;playing=true;
        el('weather').textContent='Rain';
        let last=0,acc=0,foot=0,stage=0,fly=false,weather=0;
        const held=(a,b)=>+(keys.has(a)||keys.has(b));
        async function frame(time){
            if(!playing||session!==generation)return;
            try{
                acc+=Math.min(.25,last?(time-last)*.001:0);last=time;
                if(acc<1/60&&w.info(3)>0){requestAnimationFrame(frame);return;}
                while(acc>=1/60){
                    const turn=2.12*(held('ArrowRight')-held('ArrowLeft'));
                    w.step(held('KeyD')-held('KeyA'),held('KeyW','ArrowUp')-held('KeyS','ArrowDown'),turn,activate,false);
                    activate=false;acc-=1/60;
                    weather+=Math.sign(snow-weather)*Math.min(.004,Math.abs(snow-weather));
                    if(foot!==w.info(4)){foot=w.info(4);cue(62+(foot%4),.65);}
                    if(stage!==w.info(1)){
                        cue(50+4*stage,3.6);stage=w.info(1);if(stage===3)cue(46,3.8);
                    }
                    if(!fly&&w.info(3)>14.1+(16.8-w.info(5))/4.65){fly=true;cue(40,6);}
                }
                const range=w.info(2),ready=stage<3&&Math.abs(range)<1.45;
                el('task').textContent=stage===3?(w.info(5)>=33?'Shift complete':'Gate open · Walk ahead'):
                    'Relay '+(stage+1)+' / 3  ·  '+Math.ceil(Math.abs(range))+' m';
                el('action').hidden=!ready;
                el('hint').hidden=ready||(!orbit&&w.info(3)>9);
                el('hint').textContent=orbit?'Drag to orbit  ·  Scroll to zoom  ·  H for HUD':'WASD to walk   ·   ← → to turn   ·   E to restore   ·   C for close-up';
                w.inspect(...(orbit||[0,0,-1]));
                const ptr=w.draw(false,canvas.width,canvas.height,weather);
                await runtime.render(new Uint8Array(w.memory.buffer,ptr,w.info(0)*4));
                requestAnimationFrame(frame);
            }catch(error){fail(error.message);}
        }
        requestAnimationFrame(frame);
    }catch(error){
        if(session===generation){packed=null;fail(error.message+'  The film is available from the menu.');}
    }
}
el('play').onclick=play;el('watch').onclick=()=>watch();el('back').onclick=el('quit').onclick=exit;
el('sound').onclick=()=>{muted=!muted;gain.gain.value=muted?0:.91;el('sound').textContent=muted?'Unmute':'Mute';};
el('weather').onclick=()=>{snow=1-snow;el('weather').textContent=snow?'Snow':'Rain';};
el('action').onclick=()=>{activate=true;};
window.addEventListener('keydown',e=>{
    if(e.code==='Escape'){exit();return;}
    if(!playing)return;
    if(e.code==='KeyH'&&!e.repeat)el('hud').hidden=!el('hud').hidden;
    if(e.code==='KeyC'&&!e.repeat)orbitButton.click();
    keys.add(e.code);
    if(e.code==='KeyE'||e.code==='Space'&&e.target===document.body){activate=true;e.preventDefault();}
    if(e.code.startsWith('Arrow'))e.preventDefault();
});
window.addEventListener('keyup',e=>keys.delete(e.code));
window.addEventListener('blur',()=>{keys.clear();activate=false;});
document.addEventListener('visibilitychange',()=>{
    if(!audio)return;
    if(document.hidden)audio.suspend();else audio.resume();
});
for(const b of document.querySelectorAll('[data-key]')){
    b.onpointerdown=e=>{b.setPointerCapture(e.pointerId);keys.add(b.dataset.key);};
    b.onlostpointercapture=()=>keys.delete(b.dataset.key);
}
