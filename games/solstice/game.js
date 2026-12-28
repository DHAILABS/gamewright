// Browser host. All meshes, progression, characters and cameras come from the native game.
async function renderer(canvas, wasm, full, economy, fail) {
  if (!navigator.gpu) throw Error('Live play needs WebGPU. The recorded route works here.');
  const adapter = await navigator.gpu.requestAdapter({powerPreference:'high-performance'});
  if (!adapter) throw Error('No WebGPU adapter. You can still watch the film.');
  const d=await adapter.requestDevice(), ctx=canvas.getContext('webgpu');
  d.lost.then(()=>fail('Graphics connection lost. Reload to resume.'));
  d.addEventListener('uncapturederror',e=>fail(e.error.message));
  const small=adapter.info?.isFallbackAdapter || matchMedia('(max-width:850px)').matches ||
    /swiftshader|llvmpipe/i.test(adapter.info?.description||'') || location.search.includes('economy');
  canvas.width=small?768:1280; canvas.height=small?432:720;
  const format=navigator.gpu.getPreferredCanvasFormat();
  ctx.configure({device:d,format});
  const code=(small?economy:full).replace('@fragment fn finish(v:Full)->@location(0) vec4f','fn grade_out(v:Full)->vec4f')+
    '\n@fragment fn finish(v:Full)->@location(0) vec4f{let c=grade_out(v).rgb;return vec4f(select(1.055*pow(c,vec3f(1./2.4))-.055,12.92*c,c<=vec3f(.0031308)),1.);}';
  const module=d.createShaderModule({code});
  const report=await module.getCompilationInfo();
  for(const m of report.messages)if(m.type==='error')throw Error(m.lineNum+' '+m.message);
  const material='rgba16float', depth='depth32float';
  const tex=(format,side)=>d.createTexture({size:[side||canvas.width,side||canvas.height],format,
    usage:GPUTextureUsage.RENDER_ATTACHMENT|GPUTextureUsage.TEXTURE_BINDING}).createView();
  const bytes=i=>new Uint8Array(wasm.memory.buffer,wasm.ptr(i),wasm.size(i));
  const data=[0,1,2,3,4].map(i=>{
    const usage=(i===3?GPUBufferUsage.UNIFORM:GPUBufferUsage.VERTEX)|GPUBufferUsage.COPY_DST;
    const buffer=d.createBuffer({size:wasm.size(i),usage});
    d.queue.writeBuffer(buffer,0,bytes(i));return buffer;
  });
  const shadow=tex(depth,small?1024:2048),scene=tex(material),z=tex(depth),lake=tex(material);
  const distant=tex(material),gardenDepth=tex(depth);
  const flowers=d.createBuffer({size:wasm.size(6),usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
  const resources=[{buffer:data[3]},shadow,d.createSampler({magFilter:'linear',minFilter:'linear'}),scene,z,lake,distant,gardenDepth];
  const geom={arrayStride:40,attributes:[0,1,2,3].map(i=>({shaderLocation:i,offset:12*i,format:i===3?'float32':'float32x3'}))};
  async function pipeline(vs,fs,slots) {
    const target={format:fs==='finish'?format:material};
    if(fs==='cast_shadow')target.writeMask=0;
    const add={srcFactor:'one',dstFactor:'one',operation:'add'};
    if(fs==='fx')target.blend={color:add,alpha:add};
    const opts={layout:'auto',label:fs,vertex:{module,entryPoint:vs,buffers:['full','flakes'].includes(vs)?[]:[geom]},
      fragment:{module,entryPoint:fs,targets:vs==='shadow'?[]:[target]}};
    if(['horizon','paint','cast_shadow','garden_sky','garden_fs'].includes(fs))
      opts.depthStencil={format:depth,depthWriteEnabled:fs==='cast_shadow'||fs==='garden_fs',depthCompare:fs==='paint'?'equal':'less-equal'};
    const p=await d.createRenderPipelineAsync(opts);
    const bind=d.createBindGroup({layout:p.getBindGroupLayout(0),entries:slots.map(binding=>({binding,resource:resources[binding]}))});
    return (pass,...meshes)=>{
      pass.setPipeline(p);pass.setBindGroup(0,bind);
      for(const i of meshes){pass.setVertexBuffer(0,data[i]);pass.draw(data[i].size/40);}
      if(!meshes.length)pass.draw(vs==='flakes'?4900*6:3);
    };
  }
  const over={srcFactor:'one',dstFactor:'one-minus-src-alpha',operation:'add'};
  const splat=await d.createRenderPipelineAsync({
    layout:'auto',vertex:{module,entryPoint:'splat_vertex',buffers:[{
      arrayStride:48,stepMode:'instance',attributes:[0,1,2].map(i=>({shaderLocation:i,offset:16*i,format:'float32x4'}))}]},
    fragment:{module,entryPoint:'splat_pixel',targets:[{format:material,blend:{color:over,alpha:over}}]},
    depthStencil:{format:depth,depthWriteEnabled:false,depthCompare:'less-equal'}
  });
  const [sun,sky,solid,sea,fx,post,pre,garden,traveler,sunset]=await Promise.all([
    pipeline('shadow','cast_shadow',[0]),pipeline('full','horizon',[0]),
    pipeline('solid','paint',[0,1]),pipeline('sea','water',[0,1,2,3,4]),
    pipeline('flakes','fx',[0,4]),pipeline('full','finish',[0,1,2,3,4,5,6,7]),pipeline('solid','cast_shadow',[0]),
    pipeline('garden_vs','garden_fs',[0]),pipeline('traveler_vs','garden_fs',[0]),pipeline('full','garden_sky',[0])]);
  return ()=>{
    for(const i of [2,3])d.queue.writeBuffer(data[i],0,bytes(i));
    const enc=d.createCommandEncoder();
    function pass(view,zview) {
      return enc.beginRenderPass({
        colorAttachments:view?[{view,loadOp:'clear',storeOp:'store',clearValue:[0,0,0,0]}]:[],
        depthStencilAttachment:zview?{view:zview,depthLoadOp:'clear',depthStoreOp:'store',depthClearValue:1}:undefined});
    }
    if(wasm.info(12)>0){
      const other=pass(distant,gardenDepth);
      garden(other,4);traveler(other,2);sunset(other);
      if(wasm.size(5)){
        d.queue.writeBuffer(flowers,0,bytes(5));
        other.setPipeline(splat);other.setVertexBuffer(0,flowers);other.draw(6,wasm.size(5)/48);
      }
      other.end();
    }
    let p=pass(null,shadow);sun(p,0,2);p.end();
    p=pass(scene,z);pre(p,0,2);solid(p,0,2);sky(p);p.end();
    p=pass(lake);sea(p,1);fx(p);p.end();
    p=pass(ctx.getCurrentTexture().createView());post(p);p.end();
    d.queue.submit([enc.finish()]);
    return d.queue.onSubmittedWorkDone();
  };
}

function game(binary, full, economy) {
  let generation=0;
  const el=id=>document.getElementById(id), keys=new Set(), save='solstice-v1';
  let w,draw,paused=true,building=false,cast=0,last,acc=0,sound,oldCast=-1,oldFoot=0;
  let tape=[],tick=0,previous='',lastSave=-1;
  const titles=['Burn the thorns','Freeze the lake','Melt the seal','Wake the shrine','Step into the ring'];
  const spells=['Ember','Frost','Ember','Light'];
  const clear=()=>{keys.clear();cast=0;last=0;};
  function saveGame(){
    if(!w||tick<1||tick>216000)return;
    try {localStorage.setItem(save,JSON.stringify([tick,tape]));}catch{}
  }
  function reset(resume=false) {
    w.start();clear();tick=0;tape=[];previous='';lastSave=-1;
    if(resume)try{
      const [n,log]=JSON.parse(localStorage.getItem(save));
      if(Number.isInteger(n)&&n>0&&n<=216000&&log.length<=n){
        let j=0;
        for(;tick<n;tick++){
          if(log[j+1]?.[0]===tick)j++;
          const [,x,z,turn,c]=log[j];w.step(x,z,turn,c,0);
        }
        tape=log;
      }
    }catch{w.start();tick=0;tape=[];}
    oldCast=w.info(5);oldFoot=w.info(7);
    acc=0;w.prepare(0,16/9,el('canvas').width,el('canvas').height);
  }
  function bell(hz,vol,length,to=hz,delay=0){
    if(!sound||sound.state!=='running')return;
    const t=sound.currentTime+delay, tone=sound.createOscillator(),gain=sound.createGain();
    tone.frequency.value=hz;tone.frequency.exponentialRampToValueAtTime(to,t+length);
    gain.gain.value=0;gain.gain.linearRampToValueAtTime(vol,t+.025);gain.gain.exponentialRampToValueAtTime(.0001,t+length);
    tone.connect(gain).connect(sound.destination);tone.start(t);tone.stop(t+length);
  }
  function step(){
    const held=(a,b)=>+(keys.has(a)||keys.has(b));
    const x=held('KeyD')-held('KeyA'),z=held('KeyW','ArrowUp')-held('KeyS','ArrowDown');
    const turn=2.15*(held('ArrowRight')-held('ArrowLeft'));
    const key=[x,z,turn,cast].join(',');
    if(key!==previous){tape.push([tick,x,z,turn,cast]);previous=key;}
    w.step(x,z,turn,cast,0);cast=0;tick++;
    if(w.info(5)!==oldCast){
      oldCast=w.info(5);const f=[0,146.83,440,293.66][w.info(6)];
      bell(f/2,.14,.63,f*3);bell(f,.1,1.9,f,.57);bell(f*1.5,.065,1.8,f*1.5,.62);
    }
    if(w.info(7)!==oldFoot){oldFoot=w.info(7);bell(105,.034,.082,55);}
    if(tick-lastSave>=120){lastSave=tick;saveGame();}
  }
  function hud(){
    const stage=w.info(1),near=!!w.info(2),win=w.info(3)>0,wait=w.info(0)-w.info(5)<1.06;
    el('objective').textContent=win?'The hanging garden':titles[stage];
    el('next').textContent=win?'Journey complete':stage===4?'Walk forward':wait?'Spell in flight':near?'Cast '+spells[stage]+'  ·  E':'Approach the gate';
    el('cast').disabled=stage===4||wait;el('cast').classList.toggle('ready',near);
    el('cast').textContent=spells[stage]||'Dawn';
    el('compass').style.transform='rotate('+(-w.info(9))+'rad)';
  }
  async function frame(t,seq){
    if(paused||seq!==generation)return;
    if(!document.hidden){
      acc+=last?Math.min(0.12,(t-last)*.001):0;last=t;
      while(acc>=1/60){step();acc-=1/60;}
      w.prepare(0,16/9,el('canvas').width,el('canvas').height);hud();
      try {await draw();}catch(e){return fail(e.message);}
    }
    if(!paused&&seq===generation)requestAnimationFrame(t=>frame(t,seq));
  }
  function fail(msg){
    console.error(msg);el('warning').hidden=false;
    el('warning').textContent='Live play unavailable. '+msg;home();
  }
  function home(){
    if(!paused)saveGame();
    sound?.suspend();paused=true;clear();el('live').hidden=true;el('intro').hidden=false;
    el('play').textContent='Play';el('play').disabled=false;
    if(document.fullscreenElement)document.exitFullscreen();
  }
  async function play() {
    if(building||!paused)return;
    building=true;el('play').disabled=true;el('play').textContent='Loading…';el('warning').hidden=true;
    el('movie').pause();if(draw)el('listen').textContent='Sound on';
    try{
      if(window.AudioContext){sound??=new AudioContext();sound.resume();}
      if(!w)w=(await WebAssembly.instantiate(binary,{})).instance.exports;
      reset(true);
      if(!draw)draw=await renderer(el('canvas'),w,full,economy,fail);
      el('intro').hidden=true;el('live').hidden=false;paused=false;
      el('live').scrollIntoView({block:'center'});
      const seq=++generation;requestAnimationFrame(t=>frame(t,seq));
    }catch(e){fail(e.message);}finally{building=false;}
  }
  el('play').onclick=play;el('close').onclick=home;
  el('restart').onclick=()=>{reset();try{localStorage.removeItem(save);}catch{}};
  el('expand').onclick=()=>document.fullscreenElement?document.exitFullscreen():el('live').requestFullscreen?.();
  el('listen').onclick=()=>{if(sound?.state==='running'){sound.suspend();el('listen').textContent='Sound off';}
    else if(sound){sound.resume();el('listen').textContent='Sound on';}};
  el('cast').onclick=()=>cast=4;
  for(const b of document.querySelectorAll('[data-move]')){
    b.onpointerdown=e=>{b.setPointerCapture(e.pointerId);keys.add(b.dataset.move);};
    b.onlostpointercapture=()=>keys.delete(b.dataset.move);
  }
  window.addEventListener('blur',clear);
  window.addEventListener('pagehide',()=>{if(!paused)saveGame();});
  window.addEventListener('keydown',e=>{
    if(paused||e.altKey||e.ctrlKey||e.metaKey)return;
    if(e.code==='Escape'){home();return;}
    if(!/^(Arrow(Left|Right|Up|Down)|Key[WASDE]|Space|Digit[123])$/.test(e.code))return;
    e.preventDefault();keys.add(e.code);
    if(!e.repeat)cast=({Digit1:1,Digit2:2,Digit3:3,KeyE:4,Space:4})[e.code]||cast;
  });
  window.addEventListener('keyup',e=>keys.delete(e.code));
}
