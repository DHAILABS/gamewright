const $ = selector => document.querySelector(selector);
const image = $('#preview');
const search = $('input[type=search]');
let captures = [], visible = [];
let [selected, pinned = '', percent = '50'] = location.hash.slice(1).split('~');
const reference = $('#reference');
const compare = $('#compare');
const slider = $('#split');
let difference = false;
function restoreSplit() {
  slider.value = /^([0-9]{1,2}|100)$/.test(percent) ? percent : '50';
}
restoreSplit();

function updateLink() {
  const suffix = pinned ? '~' + pinned + '~' + slider.value : '';
  if (selected) history.replaceState(null, '', '#' + selected + suffix);
}

function syncComparison() {
  const base = captures.find(i => i.id === pinned);
  const current = visible.find(i => i.id === selected);
  if (!base) pinned = '';
  compare.disabled = !current && !base;
  compare.textContent = base ? 'End comparison' : 'Compare';
  compare.setAttribute('aria-pressed', Boolean(base));
  $('#comparison').hidden = !base || !current;
  if (!base || !current) {
    reference.hidden = $('#divider').hidden = true;
    reference.removeAttribute('src');
    return;
  }
  if (reference.getAttribute('src') !== source(base)) {
    reference.hidden = true;
    reference.src = source(base);
    reference.alt = base.title;
  }
  $('#anchor').textContent = 'A  ·  ' + base.title;
  $('#candidate').textContent = current.id === pinned ? 'Select another capture' : 'B  ·  ' + current.title;
  $('#anchor').title = base.path;
  $('#candidate').title = current.path;
  showSplit();
}

function showSplit() {
  if (!pinned || !selected) return;
  const ready = reference.complete && reference.naturalWidth && image.complete && image.naturalWidth;
  const equal = ready && reference.naturalWidth === image.naturalWidth &&
    reference.naturalHeight === image.naturalHeight;
  $('#difference').disabled = !equal;
  $('#difference').title = equal ? 'Highlight changed pixels' : 'Requires matching dimensions';
  const diff = difference && equal;
  $('#difference').setAttribute('aria-pressed', Boolean(diff));
  reference.hidden = !ready;
  $('#divider').hidden = !ready || diff;
  slider.disabled = Boolean(diff);
  stage.classList.toggle('diff', Boolean(diff));
  if (!ready) return;
  const width = Math.min(stage.clientWidth, stage.clientHeight * image.naturalWidth / image.naturalHeight);
  const split = (stage.clientWidth - width) / 2 + width * Number(slider.value) / 100;
  stage.style.setProperty('--split', split + 'px');
}
slider.oninput = showSplit;
slider.onchange = updateLink;
reference.onload = showSplit;
reference.onerror = () => {
  reference.hidden = $('#divider').hidden = true;
  $('#anchor').textContent = 'Reference unavailable';
};
compare.onclick = () => {
  pinned = pinned ? '' : selected;
  difference = false;
  slider.value = '50';
  select(selected);
};
$('#difference').onclick = () => {
  difference = !difference;
  showSplit();
};
let previous = '';

function source(item) {
  return '/image/' + item.id + '?v=' + item.version;
}

function select(id, scroll = false) {
  const item = visible.find(i => i.id === id) || visible[0];
  selected = item?.id || '';
  $('#prev').disabled = $('#next').disabled = visible.length < 2;
  $('#stage').disabled = !item;
  $('#original').hidden = !item;
  $('#title').textContent = item?.title || 'Screenshots';
  $('#path').textContent = item?.path || '';
  syncComparison();
  if (!item) {
    image.hidden = true;
    image.removeAttribute('src');
    $('#size').textContent = '';
    $('#message').textContent = captures.length ? 'No matches' : 'Waiting for screenshots';
    return;
  }
  updateLink();
  $('#original').href = source(item);
  if (image.getAttribute('src') !== source(item)) {
    $('#size').textContent = '';
    $('#message').textContent = 'Loading…';
    image.alt = item.title;
    image.src = source(item);
    showSplit();
  }
  for (const button of $('nav').children) {
    const active = button.dataset.id === selected;
    button.setAttribute('aria-current', active);
    if (active && scroll && matchMedia('(min-width:841px)').matches) {
      button.scrollIntoView({block: 'nearest'});
    }
  }
}

image.onload = () => {
  image.hidden = false;
  showSplit();
  $('#message').textContent = '';
  $('#size').textContent = image.naturalWidth + ' × ' + image.naturalHeight;
};
image.onerror = () => {
  image.hidden = true;
  reference.hidden = $('#divider').hidden = true;
  $('#message').textContent = 'Image unavailable';
};

function render() {
  const filter = search.value.toLowerCase().trim();
  visible = captures.filter(item => (item.path + ' ' + item.title).toLowerCase().includes(filter));
  $('#count').textContent = visible.length + ' / ' + captures.length;
  $('nav').replaceChildren(...visible.map(item => {
    const button = document.createElement('button');
    button.dataset.id = item.id;
    button.title = item.path;
    const thumb = document.createElement('img');
    thumb.alt = '';
    thumb.loading = 'lazy';
    thumb.src = source(item);
    const label = document.createElement('span');
    const group = document.createElement('em');
    group.textContent = item.group;
    label.append(item.title, group);
    button.append(thumb, label);
    button.onclick = () => select(item.id);
    return button;
  }));
  select(selected);
}

async function refresh() {
  try {
    const response = await fetch('/images', {signal: AbortSignal.timeout(5000)});
    if (!response.ok) throw Error(response.status);
    const text = await response.text();
    if (text !== previous) {
      captures = JSON.parse(text);
      render();
      previous = text;
    }
    $('#status').textContent = 'Live · Local';
    $('#status').className = 'live';
  } catch {
    $('#status').textContent = 'Reconnecting';
    $('#status').className = '';
  } finally {
    setTimeout(refresh, document.hidden ? 10000 : 2000);
  }
}

function move(delta) {
  const index = visible.findIndex(item => item.id === selected);
  if (visible.length) select(visible[(index + delta + visible.length) % visible.length].id, true);
}

$('#prev').onclick = () => move(-1);
$('#next').onclick = () => move(1);
const stage = $('#stage');
new ResizeObserver(showSplit).observe(stage);
stage.onclick = async () => {
  if (document.fullscreenElement) return document.exitFullscreen();
  if (stage.classList.contains('expanded')) return stage.classList.remove('expanded');
  try {
    await stage.requestFullscreen();
  } catch {
    stage.classList.add('expanded');
  }
};
search.oninput = render;
document.addEventListener('keydown', event => {
  if (event.target === search || event.target === slider || event.metaKey || event.ctrlKey || event.altKey) return;
  if (pinned && (event.key === '[' || event.key === ']')) {
    slider.value = String(Number(slider.value) + (event.key === '[' ? -5 : 5));
    showSplit();
    updateLink();
  }
  if (event.key === 'Escape') stage.classList.remove('expanded');
  if (event.key === 'ArrowLeft') move(-1);
  if (event.key === 'ArrowRight') move(1);
  if (event.key === 'f') $('#stage').click();
});
window.addEventListener('hashchange', () => {
  [selected, pinned = '', percent = '50'] = location.hash.slice(1).split('~');
  restoreSplit();
  difference = false;
  search.value = '';
  if (captures.length) render();
});
refresh();
