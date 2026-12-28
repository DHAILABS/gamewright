'use strict';
const get = id => document.getElementById(id);
const fields = [
  ['update','Update','#67dec1'],['acquire','Acquire','#d897ef'],
  ['draw','Draw','#6caff3'],['present','Present','#f4b761'],
  ['between','Between frames','#668195'],['gpu','GPU main','#e8f7ff']
];
let profile, reference, group, index, visible=[], generation=0;
const ms = x => x == null ? 'Unavailable' : x.toFixed(2)+' ms';
function node(name, text, cls) {
  const el=document.createElement(name);
  el.textContent=text;
  if(cls) el.className=cls;
  return el;
}
function swatch(color) {
  const el=node('i','');
  el.style.backgroundColor=color;
  return el;
}
async function loadJSON(path) {
  const response=await fetch(path,{cache:'no-store'});
  if(!response.ok) throw Error('Unable to load the selected capture.');
  return response.json();
}
function stat(title,value,caption,warning) {
  const el=node('div','');
  el.append(node('span',title),node('strong',value,warning?'warning':''),node('small',caption));
  get('stats').append(el);
}
function list(id,rows) {
  const el=get(id);
  el.replaceChildren();
  if(!rows.length) el.append(node('span','No samples recorded','muted'));
  for(const [key,value,color] of rows) {
    const line=node('div','','row');
    const label=node('span',key);
    if(color) label.prepend(swatch(color));
    line.append(label,node('b',value));
    el.append(line);
  }
}
function graph() {
  if(!group) return;
  const canvas=get('plot'), width=canvas.clientWidth, height=canvas.clientHeight;
  const ratio=window.devicePixelRatio||1;
  canvas.width=Math.round(width*ratio);
  canvas.height=Math.round(height*ratio);
  const c=canvas.getContext('2d');
  c.scale(ratio,ratio);
  const max=Math.ceil(Math.max(24,group.max,...visible.map(v=>v.gpu||0))/5)*5;
  const y=value=>height-26-(height-42)*value/max;
  const step=(width-58)/visible.length;
  const x=i=>46+step*i;
  c.font='12px system-ui';
  c.textAlign='right';
  for(let t=0;t<=max;t+=Math.max(5,Math.ceil(max/35)*5)) {
    c.fillStyle='#263e4a';c.fillRect(45,y(t),width-57,1);
    c.fillStyle='#9eb8c2';c.fillText(t.toString(),38,y(t)+4);
  }
  c.fillStyle='#9eb8c2';c.fillText('ms',38,10);
  c.textAlign='center';
  const stride=Math.max(1,Math.ceil(visible.length/Math.max(2,width/48)));
  visible.forEach((row,i)=>{
    const mid=x(i+0.5);
    if(i%stride===0 || i>0&&row.index!==visible[i-1].index+1) {
      c.fillStyle='#abc1cb';c.fillText(row.index+1,mid,height-6);
    }
    if(i===index){c.fillStyle='#233a46';c.fillRect(x(i),9,step,y(0)-9);}
    let s=0;
    const w=Math.min(78,Math.max(1,step*0.78));
    for(const [key,,color] of fields.slice(0,5)) {
      c.fillStyle=color;
      c.fillRect(mid-w/2,y(s+row[key]),w,y(s)-y(s+row[key]));
      s+=row[key];
    }
    if(i===index){
      c.strokeStyle='#fff';c.lineWidth=1;
      c.strokeRect(mid-w/2-1,y(s)-1,w+2,y(0)-y(s)+1);
    }
    if(row.gpu!=null) {
      c.beginPath();c.arc(mid,y(row.gpu),Math.min(4,w/2),0,Math.PI*2);
      c.fillStyle='#e8f7ff';c.fill();c.strokeStyle='#07141b';c.stroke();
    }
    if(row.frame>20){c.fillStyle='#ff987d';c.fillRect(mid-w/2,y(row.frame)-5,w,3);}
    if(i&&row.index!==visible[i-1].index+1) {
      c.fillStyle='#b7c9d1';c.fillText('∥',x(i),12);
    }
  });
  c.strokeStyle='#ff987d';c.setLineDash([5,4]);c.beginPath();
  c.moveTo(45,y(20));c.lineTo(width-12,y(20));c.stroke();
}
function select(i) {
  index=Math.max(0,Math.min(i,visible.length-1));
  const row=visible[index];
  get('selection').textContent='Interval '+(row.index+1)+' of '+group.n+'  ·  '+ms(row.frame);
  get('selection').className=row.frame>20?'warning':'ok';
  get('plot').setAttribute('aria-valuenow',index+1);
  get('plot').setAttribute('aria-valuemax',visible.length);
  get('plot').setAttribute('aria-valuetext',get('selection').textContent);
  get('previous').disabled=index===0;
  get('next').disabled=index===visible.length-1;
  list('phases',fields.map(([k,label,color])=>[label,ms(row[k]),color]));
  const passes=[
    ['reflection','Planar reflection'],['shadow','Sun shadow map'],
    ['cascades','Far cascades'],['local_shadows','Local shadows'],
    ['scene','Scene'],['post','Post-processing'],['hud','HUD'],['scale','Display scale']
  ];
  list('passes',passes.filter(([k])=>row.passes?.[k]!=null).map(([k,label])=>[label,ms(row.passes[k])]));
  history.replaceState(null,'','#'+get('profile').value+'/'+(Number(get('group').value)+1)+'/'+(row.index+1));
  list('stages',row.stages.map(([k,v])=>[k,ms(v)]));
  list('counters',Object.entries(row.counters).map(([k,v])=>[k.replaceAll('_',' '),v.toLocaleString()]));
  graph();
}
function show() {
  const i=Number(get('group').value);
  group=profile.groups[i];
  visible=group.intervals.filter(Boolean);
  const ref=reference?.groups[i];
  const matches=ref&&ref.mode===group.mode&&String(ref.size)===String(group.size)&&ref.n===group.n;
  const caption=(key,defaultText)=>{
    if(!reference) return defaultText;
    if(!matches) return 'No matching group';
    if(group[key]==null||ref[key]==null) return 'Missing timing';
    const d=group[key]-ref[key];
    return (d>0?'+':'')+ms(d)+' vs reference';
  };
  get('stats').replaceChildren();
  stat('Frame p95',ms(group.p95),caption('p95','Median '+ms(group.p50)),group.p95>20);
  stat('Slowest interval',ms(group.max),caption('max','Group '+(i+1)+' of '+profile.groups.length),group.max>20);
  stat('Above 20 ms',group.over+' / '+group.n,profile.over+' of '+profile.samples+' in capture',group.over>0);
  stat('Main GPU p95',ms(group.gpu),caption('gpu','Input p95 '+ms(group.latency)),false);
  get('scope').textContent=group.mode+'  ·  '+group.size.join(' × ');
  get('coverage').textContent=visible.length===group.n?'All intervals recorded':visible.length+' detailed intervals of '+group.n+' · gaps omitted';
  get('report').hidden=false;
  get('status').textContent='';
  select(visible.findIndex(v=>v.index===group.worst));
}
function jump() {
  get('group').value=profile.worst;
  show();
}
function fail(error) {
  get('report').hidden=true;
  get('status').textContent=error.message;
}
async function load(preserve=false,place=[]) {
  const current=++generation;
  const id=get('profile').value,compare=get('reference').value;
  const query=k=>loadJSON('/profiles/'+encodeURIComponent(k));
  const [data,ref]=await Promise.all([query(id),compare?query(compare):null]);
  if(current!==generation) return;
  profile=data;
  reference=ref;
  if(preserve&&get('group').options.length===profile.groups.length){
    const old=index;
    show();
    select(old);
    return;
  }
  get('group').replaceChildren(...profile.groups.map((g,i)=>new Option((i+1)+' / '+g.mode+' · '+ms(g.p95),i)));
  const [g,n]=place.map(Number);
  if(Number.isInteger(g)&&g>0&&g<=profile.groups.length){
    get('group').value=g-1;
    show();
    const i=visible.findIndex(v=>v.index===n-1);
    if(i>=0) select(i);
  } else jump();
}
async function main() {
  const ids=await loadJSON('/profiles');
  if(!ids.length) throw Error('Publish a trace with python3 tools/frame_report.py TRACE NAME.');
  for(const [,label,color] of [...fields,['','20 ms budget','#ff987d']]) {
    const tag=node('span',label);
    tag.prepend(swatch(color));
    get('legend').append(tag);
  }
  get('profile').replaceChildren(...ids.map(id=>new Option(id,id)));
  get('reference').replaceChildren(new Option('None',''),...ids.map(id=>new Option(id,id)));
  function navigate(){
    const [id,...place]=location.hash.slice(1).split('/');
    if(ids.includes(id)) get('profile').value=id;
    return load(false,place);
  }
  window.addEventListener('hashchange',()=>navigate().catch(fail));
  get('profile').onchange=()=>load().catch(fail);
  get('reference').onchange=()=>load(true).catch(fail);
  get('group').onchange=show;
  get('worst').onclick=jump;
  get('previous').onclick=()=>select(index-1);
  get('next').onclick=()=>select(index+1);
  get('plot').onclick=e=>select(Math.floor((e.offsetX-46)*visible.length/(get('plot').clientWidth-58)));
  get('plot').onkeydown=e=>{
    const action={ArrowLeft:index-1,ArrowRight:index+1,Home:0,End:visible.length-1}[e.key];
    if(action!=null){e.preventDefault();select(action);}
  };
  window.addEventListener('resize',graph);
  await navigate();
}
main().catch(fail);
