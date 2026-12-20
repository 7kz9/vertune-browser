'use strict';
// The undo buffer is intentionally per-window and kept out of state.json and sync.
const closedTabs = [];
function reopen() {
  const old = closedTabs.shift();
  if (!old) {
    notify('Нет недавно закрытых вкладок');
    return;
  }
  const { position, ...t } = old;
  t.id = state.next++;
  const groupEnd = t.group ? state.tabs.findLastIndex((x) => x.group === t.group) : -1;
  let index = Math.min(position, state.tabs.length);
  if (groupEnd >= 0)
    index = Math.min(
      groupEnd + 1,
      Math.max(
        index,
        state.tabs.findIndex((x) => x.group === t.group),
      ),
    );
  else if (
    index > 0 &&
    state.tabs[index]?.group &&
    state.tabs[index - 1].group === state.tabs[index].group
  ) {
    const group = state.tabs[index].group;
    index = state.tabs.findLastIndex((x) => x.group === group) + 1;
  }
  state.tabs.splice(index, 0, t);
  select(t);
}
const scenes = {
  fjord: 'Сияние',
  ember: 'Дюны',
  silk: 'Шёлк',
  ocean: 'Океан',
  dusk: 'Сумерки',
  aurora: 'Северное сияние',
  orbit: 'Орбита',
  graphite: 'Графит',
};
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
function paintTheme() {
  const body = document.body;
  body.dataset.chrome = state.chromeStyle === 'classic' ? 'classic' : 'graphite';
  body.classList.toggle('still', state.eco || !state.motion || reduced.matches || !!mode.safe);
  body.classList.toggle('drift', !!state.ambient && !body.classList.contains('still'));
  body.style.setProperty('--shade', Math.min(75, Math.max(0, Number(state.shade) || 0)) / 100);
  mediaState();
  const choice = Object.hasOwn(scenes, state.bg) ? state.bg : 'graphite';
  if (body.dataset.bg !== choice) {
    body.dataset.bg = choice;
    const wall = document.querySelector('#landscape .wall');
    wall.dataset.scene = choice;
    if (!body.classList.contains('still') && !$('start').hidden)
      wall.animate([{ opacity: 0.35 }, { opacity: 1 }], { duration: 280, easing: 'ease-out' });
  }
}
reduced.addEventListener('change', () => {
  paintTheme();
  if (panel === 'design') render();
});
function caption(text) {
  const label = append(el('div', text));
  label.className = 'sectionTitle';
  return label;
}
function switching(label, glyph, on, fn) {
  const b = btn(glyph, label, () => {
    const enabled = b.getAttribute('aria-checked') !== 'true';
    b.setAttribute('aria-checked', enabled);
    fn(enabled);
  });
  b.className = 'switchLine';
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', !!on);
  b.setAttribute('aria-label', label);
  const track = el('i');
  track.className = 'rail';
  track.setAttribute('aria-hidden', 'true');
  b.append(el('span', label), track);
  return append(b);
}
// A wrapping keyboard-accessible radio group, sized by the drawer, never a native popup.
function options(label, values, selected, onchange, kind = 'choices') {
  caption(label);
  const group = append(el('div'));
  group.className = kind;
  group.setAttribute('role', 'radiogroup');
  group.setAttribute('aria-label', label);
  const keys = Object.keys(values);
  const grid = kind === 'gallery';
  if (!grid) group.style.setProperty('--cols', keys.length > 3 ? 2 : keys.length);
  const buttons = keys.map((value, i) => {
    const b = el('button');
    b.setAttribute('role', 'radio');
    b.setAttribute('aria-label', values[value]);
    b.dataset.value = value;
    if (grid) {
      const thumb = el('i');
      thumb.dataset.scene = value;
      thumb.className = 'swatch';
      b.append(thumb, icon(el('i'), 'check'));
    }
    b.append(el('span', values[value]));
    b.onclick = () => {
      mark(value);
      onchange(value);
    };
    b.onkeydown = (e) => {
      let index = i;
      if (e.key === 'Home') index = 0;
      else if (e.key === 'End') index = keys.length - 1;
      else if (e.key === 'ArrowRight') index++;
      else if (e.key === 'ArrowLeft') index--;
      else if (e.key === 'ArrowDown') index += grid ? 2 : 1;
      else if (e.key === 'ArrowUp') index -= grid ? 2 : 1;
      else return;
      e.preventDefault();
      const n = buttons[(index + keys.length) % keys.length];
      n.focus();
      n.click();
    };
    group.append(b);
    return b;
  });
  function mark(v) {
    for (const b of buttons) {
      const active = b.dataset.value === v;
      b.setAttribute('aria-checked', active);
      b.tabIndex = active ? 0 : -1;
    }
  }
  mark(keys.includes(selected) ? selected : keys[0]);
  return group;
}
function appearance() {
  const skins = { graphite: 'Графит', classic: 'Классика' };
  options('Оформление браузера', skins, state.chromeStyle, (value) => {
    state.chromeStyle = value;
    paintTheme();
    save();
  });
  switching('Режим «Фокус»', 'panel-left-close', focusTabs, setFocusMode).id = 'focusModeSwitch';
  note('Скрывает ряд вкладок в этом окне. Ctrl+Shift+F включает и выключает режим, Ctrl+Shift+A открывает поиск по вкладкам.');
  options(
    'Фон новой вкладки',
    scenes,
    state.bg,
    (value) => {
      state.localMedia=false;state.bg = value;
      paintTheme();
      save();
    },
    'gallery',
  );
  if(!mode.private&&!mode.safe){
   const file=el('input');file.type='file';file.accept='image/jpeg,image/png,image/webp,video/mp4,video/webm';file.hidden=true;
   action('folder-open','Своё фото или видео',()=>file.click());
   file.onchange=async()=>{
     const f=file.files[0];if(!f)return;
     if(!/^(image\/(jpeg|png|webp)|video\/(mp4|webm))$/.test(f.type)||f.size>100*1024*1024)return notify('Выберите JPG, PNG, WebP, MP4 или WebM до 100 МБ');
     try{await mediaDB(f);state.localMedia=true;showMedia(f);save();render()}catch{notify('Ошибка сохранения фона')}
   };
   if(state.localMedia)action('trash-2','Удалить свой фон',async()=>{await mediaDB(null);state.localMedia=false;mediaState();save();render()})
  }
  const head = caption('Затемнение');
  const out = el('span', state.shade + '%');
  head.append(out);
  const shade = append(el('input'));
  shade.type = 'range';
  shade.min = '0';
  shade.max = '75';
  shade.value = state.shade;
  shade.setAttribute('aria-label', 'Затемнение');
  shade.style.setProperty('--level', shade.valueAsNumber / 0.75 + '%');
  shade.oninput = () => {
    state.shade = shade.valueAsNumber;
    shade.style.setProperty('--level', state.shade / 0.75 + '%');
    out.textContent = state.shade + '%';
    paintTheme();
    save();
  };
  caption('Движение');
  const motion = switching('Анимации интерфейса', 'motion', state.motion, (on) => {
    state.motion = on;
    paintTheme();
    drift.disabled = !on;
    save();
  });
  const drift = switching('Движение фона', 'waves', state.ambient, (on) => {
    state.ambient = on;
    paintTheme();
    save();
  });
  drift.disabled = !state.motion;
  if (reduced.matches || mode.safe||state.eco) {
    motion.disabled = drift.disabled = true;
    note(
      state.eco?'Экономия энергии отключает движение.':mode.safe
        ? 'Анимация отключена в резервном режиме.'
        : 'Windows ограничивает анимации. Настройки сохранятся.',
    );
  }
  action('settings', 'Все настройки', () => openPanel('settings'));
}

let media=null,reading=false;
function mediaDB(value){
 return new Promise((ok,fail)=>{
 const req=indexedDB.open('LumaWall',1);req.onupgradeneeded=()=>req.result.createObjectStore('files');req.onerror=fail;
 req.onsuccess=()=>{const db=req.result,tx=db.transaction('files',value===undefined?'readonly':'readwrite'),s=tx.objectStore('files');
 const op=value===undefined?s.get('wall'):value===null?s.delete('wall'):s.put(value,'wall');
 tx.oncomplete=()=>{ok(op.result);db.close()};tx.onabort=fail}
 })
}
function showMedia(file){
 if(media){URL.revokeObjectURL(media.src);media.remove()}
 media=el(file.type.startsWith('video')?'video':'img');media.className='localWall';media.muted=true;media.loop=true;
 media.onerror=()=>notify('Формат фона не поддерживается');
 media.src=URL.createObjectURL(file);$('landscape').append(media);mediaState()
}
function mediaState(){
 if(!state.localMedia){if(media){media.pause?.();media.remove();URL.revokeObjectURL(media.src);media=null}return}
 if(!media&&!reading){reading=true;mediaDB().then(f=>{if(f&&state.localMedia)showMedia(f)}).catch(()=>notify('Фон недоступен')).finally(()=>reading=false)}
 if(media?.tagName==='VIDEO'){
 if(document.hidden||$('start').hidden||document.body.classList.contains('still')||!state.ambient)media.pause();
 else media.play().catch(()=>{})
 }
}
new MutationObserver(mediaState).observe($('start'),{attributes:true,attributeFilter:['hidden']});
document.addEventListener('visibilitychange',mediaState)
