'use strict';
const features = @@FEATURES@@;
const presets = @@PRESETS@@;
const repo = '@@REPO@@';
const $ = selector => document.querySelector(selector);
const $$ = selector => Array.from(document.querySelectorAll(selector));
const original = '<!doctype html>\n' + document.documentElement.outerHTML;
const escapeHTML = value => value.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');
const paths = {
  download:'M12 3v12m-5-5 5 5 5-5M4 15v4a2 2 0 002 2h12a2 2 0 002-2v-4',
  search:'M17 10.5a6.5 6.5 0 11-13 0 6.5 6.5 0 0113 0ZM15 15l6 6',
  play:'M6 4a1 1 0 011.5-.86l13 8a1 1 0 010 1.72l-13 8A1 1 0 016 20Z',
  info:'M22 12a10 10 0 11-20 0 10 10 0 0120 0ZM12 11v5m0-9v.2',
  down:'M6 9l6 6 6-6',close:'M5 5l14 14M5 19 19 5',
  book:'M12 6C9 4 6 4 2 5v14c4-1 7-1 10 1 3-2 6-2 10-1V5c-4-1-7-1-10 1v14',
  spark:'M10 4Q10 12 2 12q8 0 8 9 0-9 8-9-8 0-8-8M18 2v6m-3-3h6m-2 11v5m-2.5-2.5h5',
  All:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  '3D rendering':'m12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5m-9 5v10M8 5l8 5',
  Animation:'M7 3h10a4 4 0 014 4v10a4 4 0 01-4 4H7a4 4 0 01-4-4V7a4 4 0 014-4ZM10 8l6 4-6 4z',
  Platforms:'M4 3h16a2 2 0 012 2v10a2 2 0 01-2 2H4a2 2 0 01-2-2V5a2 2 0 012-2ZM12 17v4m-5 0h10',
  Tools:'M3 6h7m5 0h6M3 12h2m5 0h11M3 18h11m5 0h2M15 6a2.5 2.5 0 11-5 0 2.5 2.5 0 015 0Zm-5 6a2.5 2.5 0 11-5 0 2.5 2.5 0 015 0Zm9 6a2.5 2.5 0 11-5 0 2.5 2.5 0 015 0Z',
  'Scripting & scenes':'M6 6l-5 6 5 6m12-12 5 6-5 6M14 3l-4 18',
  '2D graphics & physics':'m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5',
  Assets:'M2 6a2 2 0 012-2h6l2 3h8a2 2 0 012 2v9a2 2 0 01-2 2H4a2 2 0 01-2-2Z',
  '3D physics':'M21 12a9 9 0 11-18 0 9 9 0 0118 0ZM3 12c3 4 15 4 18 0m-9-9c-5 3-5 15 0 18 5-3 5-15 0-18Z',
  Navigation:'m3 11 18-8-8 18-2-8z',
  'User interface':'M3 4h18v16H3zm0 5h18m-12 0v11',
  Audio:'M3 10v4m4-8v12m5-16v20m5-15v10m4-7v4',
  Input:'M8 6h8c3 0 4 2 5 7l1 4c0 4-4 4-7-1H9c-3 5-7 5-7 1l1-4c1-5 2-7 5-7ZM6 11h4M8 9v4m7-1h.1M18 10h.1',
  Networking:'M9 2h6v6H9zM2 16h6v6H2zm14 0h6v6h-6zM12 8v4M5 16v-4h14v4'
};
function icon(key) {
  const attrs = key === 'play' ? 'fill="currentColor"' : 'fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"';
  return '<svg aria-hidden="true" viewBox="0 0 24 24" '+attrs+'><path d="'+paths[key]+'"/></svg>';
}
for (const i of $$('[data-icon]')) i.outerHTML=icon(i.dataset.icon);
const checkout = location.protocol==='file:' && !document.documentElement.dataset.online;
const evidenceUrl = url=>checkout && url.startsWith(repo)?'../'+url.slice(repo.length):url;
for (const a of $$('[data-file]')) a.href=evidenceUrl(repo+'docs/'+a.dataset.file);
if(checkout) for (const a of $$('a[href]')) if(a.href.startsWith(repo)) a.href=evidenceUrl(a.href);
for (const a of $$('a[href^="https:"]')) { a.target='_blank'; a.rel='noopener noreferrer'; }
const definitions = {
  Working:'A specific workload works in Gamewright and has supporting evidence. Read the row for its scope.',
  Limited:'The feature works in a narrower range of cases or still needs testing on target hardware.',
  Missing:'Gamewright lacks the feature. The two gaps are XR headsets and an integrated add-on marketplace.',
  Extra:'This feature falls outside the original checklist. Other engines may offer similar tools.',
};
const areas = ['All', ...new Set(features.map(f=>f.area))];
const states = ['All', ...Object.keys(definitions)];
const dot = key => '<i class="dot '+key+'" aria-hidden="true"></i>';
const statusHTML = key => '<span class="status '+key+'">'+dot(key)+key+'</span>';
const count = '<span class="count"></span>';
$('#definitions').innerHTML=Object.entries(definitions).map(([key,desc])=>'<div class="definition">'+statusHTML(key)+'<span>'+desc+'</span></div>').join('');
$('#filters').innerHTML=states.map(key=>'<button title="'+(definitions[key]||'All Gamewright statuses')+'">'+(key==='All'?'':dot(key))+key+count+'</button>').join('');
$('#areas').innerHTML=areas.map(key=>'<button>'+icon(key)+(key==='All'?'All features':key)+count+'</button>').join('');
for(const area of areas) $('#area').add(new Option(area,area));
const logos=$$('thead span').map(e=>'<div class="engine" aria-hidden="true">'+e.innerHTML+'</div>');
const normalize=text=>text.toLowerCase().replace(/[\s_‐–-]+/g,' ').trim();
const index=features.map(f=>normalize([f.name,f.area,f.gw,f.gd,f.un,f.note,f.tags].join(' ')));
const presetIndex=presets.map(p=>normalize(p.join(' ')));
let state='All', area='All', presetTerm='';
const expanded=new Set();

function referenceLinks(refs) {
  const label=url=>{
    if (url.startsWith(repo)) return 'Gamewright evidence';
    if (url.includes('store.godotengine.org')) return 'Terrain3D add-on';
    if (url.includes('godotengine.org')) return 'Godot manual';
    if (url.includes('/Packages/')) return 'Unity package';
    if (url.includes('feature-comparison')) return 'Unity render pipelines';
    if (url.includes('/script')) return 'Unity API';
    return 'Unity manual';
  };
  const used={};
  return refs.map(url=>{
    const name=label(url);
    used[name]=(used[name]||0)+1;
    return '<a target="_blank" rel="noopener noreferrer" href="'+escapeHTML(evidenceUrl(url))+'">'+icon('book')+name+(used[name]>1?' '+used[name]:'')+'</a>';
  }).join('');
}

function row(f) {
  const open=expanded.has(f.id);
  const more=f.id==='r-particles'?'<button class="presets text">'+icon('spark')+(presetTerm?'View matching presets':'Browse 108 presets')+'</button>':'';
  return '<tr class="feature'+(open?' open':'')+'"><th scope="row"><button class="name" aria-controls="'+f.id+'" aria-expanded="'+open+'">'+escapeHTML(f.name)+icon('down')+'</button>'+statusHTML(f.state)+'</th>'+
    '<td class="gw">'+logos[0]+escapeHTML(f.gw)+more+'</td><td>'+logos[1]+escapeHTML(f.gd)+'</td><td>'+logos[2]+escapeHTML(f.un)+'</td></tr>'+
    '<tr id="'+f.id+'" class="details"'+(open?'':' hidden')+'><td colspan="4"><strong>Gamewright · '+escapeHTML(f.name)+'</strong><p>'+escapeHTML(f.note)+'</p><div class="links">'+referenceLinks(f.refs)+'</div></td></tr>';
}
function render() {
  const term=normalize($('#query').value);
  presetTerm=term && presetIndex.some(text=>text.includes(term))?term:'';
  const hits=features.filter((f,i)=>index[i].includes(term)||(f.id==='r-particles'&&presetTerm));
  const inArea=f=>area==='All'||f.area===area;
  const inState=f=>state==='All'||f.state===state;
  const result=hits.filter(f=>inArea(f)&&inState(f));
  for (const [i,button] of $$('#filters button').entries()) {
    button.setAttribute('aria-pressed',states[i]===state);
    button.querySelector('.count').textContent=hits.filter(f=>inArea(f)&&(!i||f.state===states[i])).length;
  }
  for (const [i,button] of $$('#areas button').entries()) {
    const n=hits.filter(f=>inState(f)&&(!i||f.area===areas[i])).length;
    button.setAttribute('aria-pressed',areas[i]===area);
    button.querySelector('.count').textContent=n;
    $('#area').options[i].textContent=(i?areas[i]:'All areas')+' ('+n+')';
  }
  $('#area').value=area;
  $('#selection').hidden=!term && area==='All' && state==='All';
  $('#summary').textContent=result.length+' of '+features.length+' features';
  $('#empty').hidden=!!result.length;
  $('table').hidden=!result.length;
  let prev='',html='';
  for(const f of result){
    if(f.area!==prev){
      prev=f.area;
      const n=result.filter(r=>r.area===prev).length;
      html+='<tr class="group"><th colspan="4"><div>'+icon(prev)+escapeHTML(prev)+' <small>· &nbsp;'+n+' feature'+(n===1?'':'s')+'</small></div></th></tr>';
    }
    html+=row(f);
  }
  $('tbody').innerHTML=html;
}
function filter() {
  render();
  if($('.toolbar').getBoundingClientRect().y<0) $('.toolbar').scrollIntoView();
}
$('#query').oninput=render;
$('#clear').onclick=()=>{ state=area='All'; $('#query').value=''; filter(); };
$('#area').onchange=e=>{area=e.target.value;filter();};
$$('#areas button').forEach((button,i)=>button.onclick=()=>{area=areas[i];filter();});
$$('#filters button').forEach((button,i)=>button.onclick=()=>{state=states[i];filter();});
$('tbody').onclick=e=>{
  const tr=e.target.closest('.feature');
  if(!tr||(window.getSelection().toString()&&!e.target.closest('button')))return;
  if(e.target.closest('.presets'))return browsePresets();
  const btn=tr.querySelector('.name'), detail=tr.nextElementSibling;
  const open=detail.hidden;
  detail.hidden=!open;
  tr.classList.toggle('open',open);
  btn.setAttribute('aria-expanded',open);
  if(open) expanded.add(detail.id); else expanded.delete(detail.id);
  if(open && detail.getBoundingClientRect().bottom>innerHeight)detail.scrollIntoView({block:'nearest'});
};

const modal=$('#modal');
function show(title, markup, kind='') {
  $('#title').textContent=title;
  $('#body').innerHTML=markup;
  modal.className=kind;
  modal.showModal();
  modal.scrollTop=0;
}
$('#close').onclick=()=>modal.close();
modal.onclick=event=>{if(event.target===modal)modal.close();};
modal.onclose=()=>{ $('video')?.pause(); $('#body').replaceChildren(); };
$('#explain').onclick=()=>show('Gamewright status guide',$('#definitions').innerHTML+
  '<p>Expand a feature to see its evidence and documentation for all three engines.</p>');
function browsePresets() {
  show('108 VFX presets','<label class="search">'+icon('search')+'<input id="preset" type="search" placeholder="Search by name, group or effect…" aria-label="Search presets"></label><div id="presetCount" role="status"></div><div id="presetList" tabindex="0" aria-label="Preset list"></div>');
  function update() {
    const query=normalize($('#preset').value);
    const matches=presets.filter((p,i)=>presetIndex[i].includes(query));
    $('#presetCount').textContent=matches.length+' of '+presets.length+' presets';
    $('#presetList').innerHTML=matches.map(([name,group,desc])=>'<p><strong>'+escapeHTML(name)+'<small>'+escapeHTML(group)+'</small></strong>'+escapeHTML(desc)+'</p>').join('')||'Try another name or clear your search.';
    $('#presetList').scrollTop=0;
  }
  $('#preset').value=presetTerm;
  $('#preset').oninput=update;
  update();
  $('#preset').focus();
}
const titles={'second-moon-small':'The Second Moon','last-ward':'The Last Ward','shattered-kingdom':'The Shattered Kingdom','tide-vault':'The Tide Vault'};
for(const btn of $$('[data-reel]'))btn.onclick=()=>{
  const name=btn.dataset.reel, file=name+'.mp4';
  const local=location.protocol==='file:';
  const origin=document.documentElement.dataset.online;
  const online=local && origin?new URL(origin):null;
  const url=local?'media/'+file:file;
  show(titles[name],'<video controls playsinline preload="metadata" aria-label="'+titles[name]+'"></video><p id="hint">Gamewright capture · Contains flashes of light.</p>','movie');
  const player=$('video');
  player.onerror=()=>{
    const link=online?online.href:repo+'docs/media/'+file;
    $('#hint').innerHTML='The clip is unavailable here. <a target="_blank" rel="noopener" href="'+escapeHTML(link)+'">'+(online?'Open the hosted guide':'View the recording on GitHub')+'</a> with network access.';
  };
  if(!online) { player.src=url; player.play().catch(()=>{}); }
  else {
    $('#hint').innerHTML='Videos require network access. <a target="_blank" rel="noopener" href="'+escapeHTML(online.href)+'">Open the hosted guide</a>.';
    player.src=new URL(file,online).href;
  }
};
$('#download').onclick=()=>{
  const html=location.protocol==='file:'?original:original.replace('<html ', '<html data-online="'+escapeHTML(new URL('./',location.href).href+'#showcases')+'" ');
  const item=document.createElement('a');
  item.href=URL.createObjectURL(new Blob([html],{type:'text/html;charset=utf-8'}));
  item.download='Gamewright-Comparison.html';
  item.click();
  setTimeout(()=>URL.revokeObjectURL(item.href),15000);
};
$('#up').onclick=()=>window.scrollTo(0,0);
function navigate(){
  const page=['#sources','#showcases'].includes(location.hash)?location.hash:'#comparison';
  for(const panel of $$('[data-view]')) panel.hidden='#'+panel.dataset.view!==page;
  for(const a of $$('nav a')) {
    if(a.hash===page)a.setAttribute('aria-current','page');
    else a.removeAttribute('aria-current');
  }
  window.scrollTo(0,0);
}
addEventListener('hashchange',navigate);
addEventListener('keydown',e=>{
  if(e.key==='/'&&!modal.open&&!e.ctrlKey&&!e.altKey&&!e.metaKey&&!e.target.matches('input,select')){
    e.preventDefault();
    if($('[data-view=comparison]').hidden){history.pushState(null,'','#comparison');navigate();}
    $('#query').focus();
    $('#query').select();
  }
});
navigate();
render();
