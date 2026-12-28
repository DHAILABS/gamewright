"use strict";
const $ = selector => document.querySelector(selector);
const canvas = $("canvas"), ctx = canvas.getContext("2d");
const source = $("#source"), item = $("#item"), time = $("#time");
const [initial, tick] = location.hash.slice(1).split("/");
let trace, frames, objects, bounds, animation, generation = 0;
const digits = n => Number(n).toFixed(2);
const vector = v => v.map(digits).join(", ");
function fit() {
  const b = [Infinity, Infinity, -Infinity, -Infinity];
  function include(shape, [x,y]) {
    const r = shape.type === "box" ? Math.hypot(...shape.size)/2 :
      shape.type === "segment" ? Math.max(...shape.ends.map(p => Math.hypot(...p))) :
      shape.type === "capsule" ? shape.height/2 : shape.radius;
    b[0] = Math.min(b[0],x-r); b[1] = Math.min(b[1],y-r);
    b[2] = Math.max(b[2],x+r); b[3] = Math.max(b[3],y+r);
  }
  for (const tile of trace.tiles) {
    const [x,y] = tile.position, [w,h] = tile.shape.size;
    b[0]=Math.min(b[0],x-w/2); b[1]=Math.min(b[1],y-h/2);
    b[2]=Math.max(b[2],x+w/2); b[3]=Math.max(b[3],y+h/2);
  }
  for (const frame of frames) for (const [id,state] of Object.entries(frame.states)) {
    include(objects.get(id).shape, state.position);
  }
  return b;
}
function draw() {
  if (!frames) return;
  const frame = frames[+time.value];
  const ratio = window.devicePixelRatio || 1;
  const width = canvas.clientWidth, height = canvas.clientHeight;
  if (!width || !height) return;
  const [x0,y0,x1,y1] = bounds;
  const k = Math.min((width-22)/(x1-x0),(height-22)/(y1-y0));
  canvas.width = Math.round(width*ratio); canvas.height = Math.round(height*ratio);
  ctx.scale(ratio,ratio);
  ctx.translate((width-(x1+x0)*k)/2,(height-(y1+y0)*k)/2);
  ctx.scale(k,k);
  ctx.lineWidth=1/k;
  const spacing = Math.max(1, Math.ceil(14/k));
  ctx.strokeStyle="#1a3045"; ctx.beginPath();
  for (let i=0;i<256 && i*spacing<x1-x0;i++){
    const x=Math.ceil(x0)+i*spacing;ctx.moveTo(x,y0);ctx.lineTo(x,y1);
  }
  for(let i=0;i<256 && i*spacing<y1-y0;i++){
    const y=Math.ceil(y0)+i*spacing;ctx.moveTo(x0,y);ctx.lineTo(x1,y);
  }
  ctx.stroke();
  const active = new Set(frame.pairs.flatMap(p=>p.bodies));
  function body(obj,state) {
    const {shape,id} = obj;
    const selected = item.value===id;
    const color = obj.sensor ? "#ffc474" : obj.mode==="dynamic" ? "#66e9e1" :
      obj.mode==="platform" ? "#caafff" : "#7a9cc8";
    ctx.save();
    ctx.translate(...state.position); ctx.rotate(state.angle_deg*Math.PI/180);
    ctx.lineWidth=(selected||active.has(id)?2.7:1)/k;
    ctx.strokeStyle=active.has(id)?"#fff1ae":color;
    ctx.fillStyle=color+(obj.sensor?"29":obj.mode==="fixed"?"49":"ab");
    if(obj.sensor)ctx.setLineDash([4/k,3/k]);
    ctx.beginPath();
    if(shape.type==="box"){
      const [w,h]=shape.size;ctx.rect(-w/2,-h/2,w,h);
    }else if(shape.type==="disk")ctx.arc(0,0,shape.radius,0,2*Math.PI);
    else if(shape.type==="segment"){ctx.moveTo(...shape.ends[0]);ctx.lineTo(...shape.ends[1]);}
    else ctx.roundRect(-shape.radius,-shape.height/2,2*shape.radius,shape.height,shape.radius);
    ctx.fill();ctx.stroke();
    if(selected){
      ctx.setLineDash([]);ctx.strokeStyle="#ffffff";ctx.lineWidth=1.4/k;
      ctx.beginPath();ctx.moveTo(0,0);ctx.lineTo(shape.radius||shape.size?.[0]/2||0,0);ctx.stroke();
    }
    ctx.restore();
    if(obj.mode!=="fixed"||obj.sensor){
      const [x,y]=state.position;
      ctx.save();ctx.translate(x,y);ctx.scale(1/k,1/k);
      ctx.font="600 12px system-ui";ctx.textAlign="center";
      ctx.lineWidth=4;ctx.strokeStyle="#081323";ctx.fillStyle=color;
      const offset=obj.sensor?32:-21;
      ctx.strokeText(id,0,offset);ctx.fillText(id,0,offset);ctx.restore();
    }
  }
  const removed=new Set(trace.inputs.filter(i=>i.tick<=frame.tick&&i.action.op==="remove").map(i=>i.action.id));
  for(const tile of trace.tiles)if(!removed.has(tile.id))body(tile,tile);
  ctx.beginPath();ctx.strokeStyle="#65f4d899";ctx.lineWidth=3/k;
  for (let i=Math.max(0,frame.tick-50);i<=frame.tick;i++) {
    const s=frames[i].states[item.value];if(s)ctx.lineTo(...s.position);
  }
  ctx.stroke();
  for(const obj of trace.bodies){
    const state=frame.states[obj.id];if(state)body(obj,state);
  }
}
function render(index){
  time.value=index;
  const frame=frames[+time.value];
  $("output").textContent=frame.tick+" / "+time.max;
  const s=frame.states[item.value];
  const rows=s?[["Position (m)",vector(s.position)],["Velocity (m/s)",vector(s.velocity)],
    ["Rotation",digits(s.angle_deg)+"°"],["State",s.sleeping?"Asleep":objects.get(item.value).mode],
    ["Contacts",frame.pairs.filter(p=>p.bodies.includes(item.value)).length]]:[["State","Removed"]];
  $("dl").replaceChildren(...rows.flatMap(([key,value])=>{
    const term=document.createElement("dt"), desc=document.createElement("dd");
    term.textContent=key;desc.textContent=value;return [term,desc];
  }));
  for(const el of $("#events").children)el.classList.toggle("on",+el.value===frame.tick);
  draw();
}
function stop(){
  cancelAnimationFrame(animation);animation=0;$("#play").textContent="Play";
}
function seek(i){
  stop();render(i);
  history.replaceState(null,"","#"+source.value+"/"+time.value);
}
$("#play").onclick=()=>{
  if(animation){seek(time.value);return;}
  const from=+time.value===+time.max?0:+time.value, start=performance.now();
  $("#play").textContent="Pause";
  function update(now){
    const next=from+Math.floor((now-start)*trace.hz/1000);
    if(next>=+time.max){seek(+time.max);return;}
    render(next);animation=requestAnimationFrame(update);
  }
  animation=requestAnimationFrame(update);
};
$("#prev").onclick=()=>seek(+time.value-1);
$("#next").onclick=()=>seek(+time.value+1);
item.onchange=time.oninput=()=>seek(time.value);
window.addEventListener("resize",draw);
async function load(index=0){
  stop();
  const id=++generation;
  $("#report").hidden=true;
  frames=null;
  const result=await fetch("/replays/"+source.value);
  const data=await result.json();
  if(id!==generation)return;
  if(data.version!==1||!data.bodies?.length||!data.checkpoints?.length||
    !data.checkpoints.every((f,i)=>f.tick===i))throw Error("Use a full physics2d trace");
  trace=data;
  frames=trace.checkpoints;
  objects=new Map(trace.bodies.map(b=>[b.id,b]));
  item.replaceChildren(...trace.bodies.map(b=>new Option(b.id,b.id)));
  bounds=fit();time.max=frames.length-1;
  $("#events").replaceChildren();
  for(const {pair,entered,tick} of trace.contacts){
    const button=document.createElement("button");
    button.value=tick;button.className="event";
    button.textContent=String(tick).padStart(3,"0")+"  "+(entered?"+":"−")+"  "+pair.bodies.join(" · ");
    button.onclick=()=>{item.value=pair.bodies.find(n=>objects.get(n)?.mode==="dynamic")||pair.bodies.find(n=>objects.has(n))||item.value;seek(tick);};
    $("#events").append(button);
  }
  $("#info").textContent=trace.hz+" Hz   ·   "+trace.tiles.length+" walls   ·   "+trace.contacts.length+" contact events";
  $("#report").hidden=false;
  seek(Number.isInteger(+index)?+index:0);
}
function error(e){$("#info").textContent=e.message;$("#report").hidden=true;}
source.onchange=()=>load().catch(error);
fetch("/replays").then(r=>r.json()).then(names=>{
  if(!names.length)throw Error("No local physics traces");
  source.replaceChildren(...names.map(n=>new Option(n,n)));
  if(names.includes(initial))source.value=initial;
  return load(tick);
}).catch(error);
