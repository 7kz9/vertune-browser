'use strict';
const $ = (id) => document.getElementById(id);
const el = (tag, text) => {
  const a = document.createElement(tag);
  if (text != null) a.textContent = text;
  return a;
};
const icon = (a, key) => {
  a.innerHTML = glyphs[key] || '';
  return a;
};
document.querySelectorAll('[data-icon]').forEach((a) => icon(a, a.dataset.icon));
const engines = {
  DuckDuckGo: 'https://duckduckgo.com/?q=',
  Яндекс: 'https://yandex.ru/search/?text=',
  Google: 'https://www.google.com/search?q=',
};
// These neutral palettes are intentionally not matched to service brand colors.
const shortcutPalette = [
  ['#33385d', '#ddd9ff'], ['#25434b', '#a8e8ed'], ['#46344c', '#f4c8ee'],
  ['#3d3b35', '#f4dab1'], ['#303d57', '#b9dbff'], ['#2d4341', '#bde7d2'],
];
const site = (name, host, logo) => ({ name, url: 'https://' + host + '/', logo });
const defaults = () => ({
  version: 1,
  next: 1,
  tabs: [],
  active: 0,
  history: [],
  favorites: [],
  notes: '',
  profile: 'Локальный профиль',
  bg: 'fjord',
  chromeStyle: 'graphite',
  motion: true,
  ambient: true,
  shade: 26,
  engine: 'DuckDuckGo',
  icons: false,
  block: true,
  delay: '15',
  sleepExceptions: [],
  pending:[],leftSidebar:true,vertical:false,eco:false,adaptive:true,sites: {}, exceptions:[],
  collapsed: [],
  dir: '',
  records: { marks: {}, prefs: {} },
  tiles: [
    site('YouTube', 'www.youtube.com', 'youtube'),
    site('Telegram', 'web.telegram.org', 'telegram'),
    site('GitHub', 'github.com', 'github'),
    {
      name: 'Работа',
      items: [
        site('Почта', 'mail.google.com', 'gmail'),
        site('Диск', 'drive.google.com', 'googledrive'),
        site('Figma', 'www.figma.com', 'figma'),
        site('Notion', 'www.notion.so', 'notion'),
      ],
    },
    site('Spotify', 'open.spotify.com', 'spotify'),
    site('ВКонтакте', 'vk.com', 'vk'),
    site('Википедия', 'ru.wikipedia.org', 'wikipedia'),
    site('Pinterest', 'www.pinterest.com', 'pinterest'),
    site('Twitch', 'www.twitch.tv', 'twitch'),
  ],
});
let state = defaults(),
  panel = '',
  folder = null,
  saveTimer,
  toastTimer,
  ready = false;
// Focus is a window mode, not a profile setting.
let focusTabs = false;
let vpnPausedTab = 0;
const failedTabs = new Set();
const cache = new Map(),
  loading = new Set();
const current = () => state.tabs.find((t) => t.id === state.active);
const send = (cmd, data = null, id = state.active, serial = null) =>
  window.ipc.postMessage(JSON.stringify(serial == null ? [cmd, id, data] : [cmd, id, data, serial]));
function save() {
  if (!ready || mode.private || mode.safe) return;
  track();
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => send('save', state), 180);
}
function shutdown() {
  clearTimeout(saveTimer);
  if (mode.private || mode.safe) {
    send('quit');
    return;
  }
  send('quit', ready ? state : null);
}
function notify(s) {
  clearTimeout(toastTimer);
  $('toast').textContent = s;
  $('toast').hidden = false;
  toastTimer = setTimeout(() => ($('toast').hidden = true), 3300);
}
function direct(raw) {
  const s = raw.trim();
  if (!s || /[\u0000-\u001f]/.test(s)) return '';
  const explicit = /^https?:\/\//i.test(s);
  const host = s.split(/[/?#]/)[0];
  if (
    !explicit &&
    (/\s/.test(s) || !(host.includes('.') || /^(localhost|\[[0-9a-f:]+\])(:\d+)?$/i.test(host)))
  )
    return '';
  if (!explicit && /^[a-z][\w+.-]*:/i.test(s) && !/:\d+$/.test(host)) return '';
  try {
    const u = new URL(explicit ? s : (/^localhost(:|\/|$)/i.test(s) ? 'http://' : 'https://') + s);
    return u.hostname && !u.username && !u.password ? u.href : '';
  } catch {
    return '';
  }
}
function destination(raw) {
  const s = raw.trim();
  return s ? direct(s) || engines[state.engine] + encodeURIComponent(s) : '';
}
function title(t) {
  return t.title || t.url || 'Новая вкладка';
}
function sync() {
  const t = current();
  if (!t) return;
  tint();drawTabs();updateShieldState();
  $('count').textContent = state.tabs.length;
  $('tabs').setAttribute('aria-label', 'Поиск по вкладкам · ' + state.tabs.length);
  $('focusCaption').textContent = $('focusCaption').title = title(t);
  const failed = failedTabs.has(t.id);
  const paused = vpnPausedTab === t.id && !!t.url;
  $('start').hidden = !!t.url && !failed && !paused;
  $('vpnPaused').hidden = !paused;
  $('pageFailure').hidden = !failed;
  if (failed) $('failedAddress').textContent = t.url;
  if (document.activeElement !== $('address')) $('address').value = t.url;
  icon($('protocol'), !t.url ? 'search' : t.url.startsWith('https:') ? 'lock-keyhole' : 'globe');
  $('star').classList.toggle(
    'saved',
    state.favorites.some((f) => f.url === t.url),
  );
  $('star').disabled = !t.url;
  $('reload').classList.toggle('busy', loading.has(t.id));
  if (panel === 'tabs') refreshTabList();
}
function select(t, cmd = 'show') {
  vpnPausedTab = 0;
  if (state.active !== t.id || cmd === 'go') cosmeticInvalidate();
  hide();
  $('address').blur();
  if (state.active !== t.id && current()) lastUsed.set(state.active, Date.now());
  if (splitId && splitId !== t.id) lastUsed.set(splitId, Date.now());
  splitId=0;state.active = t.id;
  sleeping.delete(t.id);
  live.add(t.id);
  lastUsed.delete(t.id);
  if (t.group) state.collapsed = state.collapsed.filter((g) => g !== t.group);
  $('q').value = '';
  sync();
  send(cmd, failedTabs.has(t.id) ? '' : t.url);
  if (!t.url) $('q').focus();
  save();
}
function add(url = '') {
  const t = { id: state.next++, url, title: '' };
  state.tabs.push(t);
  select(t);
}
function closeTab(t) {
  const i = state.tabs.indexOf(t);
  if (i < 0) return;
  if (t.url) {
    closedTabs.unshift({ ...t, position: i });
    closedTabs.length = Math.min(20, closedTabs.length);
  }
  if (panel === 'tab' && targetTab === t) hide();
  state.tabs.splice(i, 1);
  loading.delete(t.id);
  failedTabs.delete(t.id);
  live.delete(t.id);
  sleeping.delete(t.id);
  sleepPending.delete(t.id);
  tabAudio.delete(t.id);
  lastUsed.delete(t.id);
  if(splitId===t.id)splitId=0;send('close', null, t.id);
  if (!state.tabs.length) add();
  else if (t.id === state.active) select(state.tabs[Math.min(i, state.tabs.length - 1)]);
  else {
    sync();
    save();
  }
}
function go(s) {
  // A pasted VLESS credential is never a search query or a history entry.
  if (/^\s*vless:\/\//i.test(s)) {
    $('q').value = '';
    $('address').value = current()?.url || '';
    if (mode.private || mode.safe) return notify('Импорт VLESS доступен в обычном окне.');
    openPanel('vpn', document.querySelector('header [data-panel="settings"]'));
    $('vpnInput').value = s.trim();
    $('vpnInput').focus();
    return;
  }
  const url = destination(s);
  if (!url) return;
  const t = current();
  failedTabs.delete(t.id);
  t.url = url;
  t.title = '';
  select(t, 'go');
}
function validStoredTab(t) {
  if (!t || !Number.isSafeInteger(t.id) || t.id < 1 || t.id >= 0xffffffff ||
      typeof t.url !== 'string' || (t.title != null && typeof t.title !== 'string') ||
      (t.group != null && typeof t.group !== 'string')) return false;
  if (t.url === '') return true;
  try {
    const u = new URL(t.url);
    return ['https:', 'http:'].includes(u.protocol) && !u.username && !u.password;
  } catch { return false; }
}
function enterRecovery() {
  // Read-only UI session: neither autosave nor quit may replace the user's profile.
  mode = { ...mode, safe: true, recovery: true };
  $('recoveryNotice').hidden = false;
}
function mountSession(saved) {
  state = { ...defaults(), ...saved };
  state.sleepExceptions = mode.private || mode.safe ? [] : cleanSleepExceptions(state.sleepExceptions);
  const ids = new Set();
  const tabs = state.tabs.filter(t => {
    if (!validStoredTab(t) || ids.has(t.id)) return false;
    ids.add(t.id);
    return true;
  });
  if (tabs.length !== state.tabs.length) enterRecovery();
  state.tabs = tabs;
  const next = Number.isSafeInteger(state.next) && state.next > 0 && state.next < 0xffffffff
    ? state.next : 1;
  state.next = tabs.reduce((n,t) => Math.max(n,t.id+1), next);
  initFeatures();
  theme();
  tiles();
  if (state.tabs.length) select(current() || state.tabs[0]);
  else add();
}
function retryPage() {
  const t = current();
  if (!t || !failedTabs.delete(t.id)) return;
  select(t, 'go');
}
function receive([key, id, v, extra]) {
  if (handleEvent(key, id, v, extra)) return;
  if (key === 'closeActiveTab') {
    // Drop a close queued for another tab before the UI/host selection settled.
    if (ready && state.active === v) closeTab(current());
    return;
  }
  if (key === 'drawerOutside') {
    if (extra === drawerGeneration) hide();
    return;
  }
  if (key === 'boot') {
    cosmeticInvalidate();
    clearTimeout(saveTimer);
    ready = false;
    closedTabs.length = 0;
    $('strip').replaceChildren();
    loading.clear();
    failedTabs.clear();
    cache.clear();
    mode = extra || {};
    $('recoveryNotice').hidden = true;
    try {
      mountSession(v);
    } catch (error) {
      // A damaged profile must not prevent the window from displaying. Keep its file
      // intact and make non-profile failures visible to the normal startup diagnostic.
      if (v == null) throw error;
      enterRecovery();
      mountSession(null);
    }
    ready = true;
    requestAnimationFrame(() => send('mounted'));
    return;
  }
  if (key === 'pageError') {
    const t = state.tabs.find((x) => x.id === id);
    if (t) {
      failedTabs.add(id);
      loading.delete(id);
      sync();
    }
    notify(v);
    return;
  }
  if (key === 'failure') {
    notify(v);
    loading.delete(id);
    sync();
    return;
  }
  if (key === 'icon') {
    cache.set(v, extra);
    if (state.icons)
      for (const mark of document.querySelectorAll('#tiles [data-site]')) {
        if (mark.dataset.site === v) {
          const img = el('img');
          img.src = extra;
          mark.replaceChildren(img);
        }
      }
    return;
  }
  if (key === 'download') {
    send('downloadList');
    if (panel !== 'downloads') notify(v.ok ? 'Загрузка завершена' : 'Загрузка прервана');
    return;
  }
  const t = state.tabs.find((t) => t.id === id);
  if (!t) return;
  if (key === 'popup') {
    if (direct(v)) add(v);
    return;
  }
  if (key === 'title') {
    t.title = v.slice(0, 200);
    if (state.history[0]?.url === t.url) state.history[0].title = t.title;
  }
  if (key === 'start') {
    loading.add(id);
    if (id === state.active) cosmeticInvalidate();
  }
  if (key === 'done') loading.delete(id);
  if (['url', 'done'].includes(key) && direct(v)) {
    const previous = t.url;
    if (t === current() && previous !== v) cosmeticInvalidate();
    t.url = v;
    if (panel === 'privacy' && t === current() && (previous !== v || key === 'done')) render();
    // A normal document is recorded at load completion; a fragment or
    // History API change updates the address without a new document load.
    if (!mode.private && (key === 'done' || (key === 'url' && extra === true))) {
      state.history = state.history.filter((h) => h.url !== v);
      state.history.unshift({ title: t.title, url: v, time: Date.now() });
      state.history.length = Math.min(500, state.history.length);
      if (panel === 'history') render();
    }
  }
  sync();
  save();
}
function badge(t) {
  const a = el('i');
  a.className = 'badge';
  a.setAttribute('aria-hidden', 'true');
  if (t.logo) {
    // Older profiles keep their shortcut metadata; only the artwork has changed.
    a.classList.add('monogram');
    const hash = Array.from(t.url).reduce((n, c) => (Math.imul(n, 31) + c.codePointAt(0)) >>> 0, 0);
    const [bg, fg] = shortcutPalette[hash % shortcutPalette.length];
    a.style.setProperty('--bg', bg);
    a.style.setProperty('--fg', fg);
    a.textContent = Array.from(t.name.trim()).slice(0, 2).join('').toLocaleUpperCase() || '•';
  } else {
    a.dataset.site = t.url;
    if (cache.get(t.url) && state.icons) {
      const img = el('img');
      img.alt = '';
      img.src = cache.get(t.url);
      a.append(img);
    } else {
      a.textContent = Array.from(t.name.trim())[0]?.toLocaleUpperCase() || '•';
      if (state.icons && !cache.has(t.url)) {
        cache.set(t.url, null);
        send('favicon', t.url);
      }
    }
  }
  return a;
}
function tiles() {
  siteLabels.clear();
  for (const entry of state.tiles.flatMap((x) => x.items || [x])) {
    if (entry.logo && direct(entry.url)) siteLabels.set(new URL(entry.url).hostname, entry);
  }
  const box = $('tiles');
  box.replaceChildren();
  for (const t of state.tiles) {
    const b = el('button');
    b.className = 'tile';
    b.style.setProperty('--order', Math.min(10, box.childElementCount));
    b.title = t.name + ' · Правая кнопка — изменить';
    if (t.items) {
      const mini = el('div');
      mini.className = 'mini';
      t.items.slice(0, 4).forEach((item) => mini.append(badge(item)));
      if (!t.items.length) icon(mini, 'folder');
      b.append(mini);
      b.onclick = () => {
        folder = t;
        openPanel('folder');
      };
    } else {
      b.append(badge(t));
      b.onclick = () => go(t.url);
    }
    b.append(el('span', t.name));
    b.oncontextmenu = (e) => {
      e.preventDefault();
      edit(t, state.tiles, !!t.items, contextDrawerSide(e, b));
    };
    box.append(b);
  }
  const plus = icon(el('button'), 'plus');
  plus.className = 'tile add';
  plus.style.setProperty('--order', Math.min(10, box.childElementCount));
  plus.title = 'Добавить сайт или папку';
  plus.onclick = () => edit(null, state.tiles);
  box.append(plus);
}
const labels = {
  settings: 'Настройки',
  design: 'Оформление',
  tabs: 'Вкладки',
  favorites: 'Избранное',
  downloads: 'Загрузки',
  history: 'История',
  notes: 'Заметки',
  privacy: 'Защита и разрешения',
  vpn: 'VPN браузера · VLESS',
  memory: 'Память',
  extensions: 'Расширения',
  share: 'Синхронизация',
  tab: 'Управление вкладкой',
  profile: 'Профиль',
  edit: 'Табло',
};
const content = $('content');
const drawer = $('drawer');
let panelTrigger = null;
let panelSide = null;
let drawerGeneration = 0;
function hide() {
  if (!panel) return;
  // A hidden drawer is still in the DOM. Remove any unsubmitted credential.
  if (panel === 'vpn') content.replaceChildren();
  if (panel === 'privacy') clearCosmeticPreview();
  panel = '';
  panelTrigger = null;
  panelSide = null;
  setPanelPolling();
  drawer.hidden = true;
  send('drawer', null, state.active, ++drawerGeneration);
  document.querySelectorAll('[data-panel]').forEach((b) => {
    b.classList.remove('active');
    b.setAttribute('aria-expanded', 'false');
  });
}
function filterTabs() {
  const query = $('findTab').value.trim().toLowerCase();
  let any = false;
  for (const r of $('tabResults').children) {
    r.hidden = !r.dataset.search.includes(query);
    any ||= !r.hidden;
  }
  $('emptyTabs').hidden = any;
}
function refreshTabList() {
  const results = $('tabResults');
  if (!results) return;
  $('reopenTab').hidden = !closedTabs.length;
  const previous = new Map(Array.from(results.children, r => [r.tabTarget, r]));
  const next = state.tabs.map(t => {
    const name = (t.pinned ? '◆ ' : '') + title(t);
    const r = previous.get(t) || row(name, () => select(t), () => closeTab(t), 'x', results);
    previous.delete(t);
    r.tabTarget = t;
    const button = r.firstElementChild;
    const label = button.firstElementChild;
    if (label.textContent !== name) label.textContent = button.title = name;
    r.dataset.search = [title(t), t.url, t.group].join(' ').toLowerCase();
    r.classList.toggle('active', t === current());
    return r;
  });
  for (const r of previous.values()) r.remove();
  for (const [index, r] of next.entries()) {
    if (results.children[index] !== r) results.insertBefore(r, results.children[index] || null);
  }
  filterTabs();
}
function openPanel(key, trigger = null, side = null) {
  if (panel === 'privacy' && key !== 'privacy') clearCosmeticPreview();
  const nextSide = side || (trigger ? drawerSide(trigger) : panelSide || 'left');
  const reset = panel !== key || panelSide !== nextSide;
  if (trigger || side || !panel) panelTrigger = trigger;
  send('drawer', nextSide, state.active, ++drawerGeneration);
  if (reset) content.scrollTop = 0;
  panel = key;
  panelSide = nextSide;
  drawer.dataset.side = nextSide;
  drawer.dataset.panel = key;
  setPanelPolling();
  drawer.hidden = false;
  document.querySelectorAll('[data-panel]').forEach((b) => {
    const active = b === panelTrigger;
    b.classList.toggle('active', active);
    b.setAttribute('aria-expanded', String(active));
  });
  render();
}
const drawerSide = (trigger) => trigger.dataset.drawerSide === 'right' ? 'right' : 'left';
function contextDrawerSide(event, target) {
  // A keyboard invocation has no mouse location; use the focused element.
  const rect = target.getBoundingClientRect();
  const x = event.button === 2 ? event.clientX : rect.left + rect.width / 2;
  return x > innerWidth / 2 ? 'right' : 'left';
}
// Keyboard shortcuts use the same side as the panel's dedicated button.
function openToolbarPanel(key) {
  openPanel(key, document.querySelector('[data-panel="' + key + '"]'));
}
function append(a) {
  content.append(a);
  return a;
}
function note(s) {
  return append(el('p', s));
}
function btn(key, name, fn) {
  const b = icon(el('button'), key);
  b.title = name;
  b.onclick = fn;
  return b;
}
function action(key, name, fn) {
  const b = btn(key, name, fn);
  b.className = 'wide';
  b.append(el('span', name));
  return append(b);
}
function row(name, fn, del, actionIcon = 'x', parent = content) {
  const r = parent.appendChild(el('div'));
  r.className = 'row';
  const b = btn('', name, fn);
  const s = el('span', name);
  s.className = 'label';
  b.append(s);
  r.append(b);
  if (del) r.append(btn(actionIcon, actionIcon === 'pencil' ? 'Изменить' : 'Удалить', del));
  return r;
}
function field(name, value = '', multi = false) {
  const a = el(multi ? 'textarea' : 'input');
  a.placeholder = name;
  a.value = value;
  a.setAttribute('aria-label', name);
  return append(a);
}
function choice(label, values, key) {
  options(label, values, state[key], (value) => {
    state[key] = value;
    theme();
    save();
  });
}
function theme() {
  paintTheme();
  $('profile').textContent = state.profile.trim().slice(0, 1).toUpperCase() || 'Л';
}
function edit(t, list, isFolder = !!t?.items, side = null) {
  openPanel('edit', null, side);
  const nested = list !== state.tiles;
  if (!t && !nested)
    action(isFolder ? 'globe' : 'folder-plus', isFolder ? 'Добавить сайт' : 'Создать папку', () =>
      edit(null, list, !isFolder),
    );
  const name = field(isFolder ? 'Название папки' : 'Название сайта', t?.name);
  name.maxLength = 60;
  const url = isFolder ? null : field('Адрес сайта', t?.url);
  const finish = () => {
    tiles();
    save();
    if (nested) openPanel('folder');
    else hide();
  };
  const commit = () => {
    const link = url && direct(url.value);
    if (url && !link) return notify('Укажите адрес сайта, например rust-lang.org');
    const label = name.value.trim() || (link && new URL(link).hostname);
    if (!label) return notify('Введите название');
    const item = isFolder
      ? { name: label, items: t?.items || [] }
      : { name: label, url: link, logo: t?.url === link ? t.logo : undefined };
    if (t) list[list.indexOf(t)] = item;
    else list.push(item);
    finish();
  };
  action('check', 'Сохранить', commit).classList.add('primary');
  if (t)
    action('trash-2', isFolder ? 'Удалить папку с содержимым' : 'Удалить плитку', (e) => {
      if (isFolder && !e.currentTarget.dataset.confirm) {
        e.currentTarget.dataset.confirm = 1;
        e.currentTarget.textContent = 'Подтвердить удаление папки';
        return;
      }
      list.splice(list.indexOf(t), 1);
      finish();
    });
  for (const input of [name, url])
    if (input)
      input.onkeydown = (e) => {
        if (e.key === 'Enter') commit();
      };
  name.focus();
}
function render() {
  content.replaceChildren();
  $('heading').textContent = panel === 'folder' ? folder.name : labels[panel];
  if (renderFeature(panel)) return;
  switch (panel) {
    case 'tabs': {
      const input = field('Поиск по вкладкам');
      input.id = 'findTab';
      input.oninput = filterTabs;
      input.onkeydown = e => {
        if (e.isComposing || !['Enter', 'ArrowDown'].includes(e.key)) return;
        const first = $('tabResults').querySelector('.row:not([hidden]) button');
        if (!first) return;
        e.preventDefault();
        if (e.key === 'Enter') first.click();
        else first.focus();
      };
      action('history', 'Вернуть закрытую вкладку', reopen).id = 'reopenTab';
      action('plus', 'Новая вкладка', () => add());
      const results = append(el('div'));
      results.id = 'tabResults';
      results.onkeydown = e => {
        if (e.isComposing || !['ArrowUp', 'ArrowDown'].includes(e.key)) return;
        const buttons = Array.from(results.querySelectorAll('.row:not([hidden]) button:first-child'));
        const i = buttons.indexOf(e.target);
        if (i < 0) return;
        e.preventDefault();
        if (e.key === 'ArrowUp') (buttons[i - 1] || input).focus();
        else buttons[i + 1]?.focus();
      };
      note('Ничего не найдено').id = 'emptyTabs';
      refreshTabList();
      input.focus();
      break;
    }
    case 'folder':
      folder.items.forEach((t) =>
        row(
          t.name,
          () => go(t.url),
          () => edit(t, folder.items),
          'pencil',
        ),
      );
      action('plus', 'Добавить сайт', () => edit(null, folder.items));
      break;
    case 'design':
      appearance();
      break;
    case 'settings':
      action('palette', 'Оформление и фоны', () => openPanel('design')).classList.add('primary');
      choice(
        'Поисковая система',
        Object.fromEntries(Object.keys(engines).map((n) => [n, n])),
        'engine',
      );
      switching('Загружать значки сайтов', 'globe', state.icons, (on) => {
        state.icons = on;
        tiles();
        save();
      });
      switching('Экономия энергии','moon',state.eco,on=>{state.eco=on;paintTheme();save()});
      switching('Левая боковая панель', 'panel-left-close', state.leftSidebar !== false, (on) => {
        setLeftSidebar(on);
        // Keep the settings button available as the drawer trigger when its rail disappears.
        if (!on && panelTrigger?.closest('#leftSidebar')) {
          const menu = document.querySelector('header [data-panel="settings"]');
          openPanel('settings', menu);
          content.querySelector('[aria-label="Левая боковая панель"]')?.focus({ preventScroll: true });
        }
      });
      switching('Вертикальные вкладки','group',state.vertical,on=>{state.vertical=on;axis();save()});
      switching('Цвет панели от сайта','palette',state.adaptive,on=>{state.adaptive=on;tint();save()});
      caption('Инструменты');
      action('eye-off', 'Новое приватное окно', () => send('incognito'));
      for (const [key, glyph] of [
        ['privacy', 'shield-check'],
        ...(!mode.private && !mode.safe ? [['vpn', 'globe']] : []),
        ['extensions', 'puzzle'],
        ['memory', 'cpu'],
        ['notes', 'notebook-pen'],
        ['favorites', 'star'],
        ['history', 'history'],
        ['downloads', 'download'],
        ['share', 'cloud'],
      ])
        action(glyph, labels[key], () => openPanel(key));
      caption('Табло');
      action('plus', 'Добавить плитку', () => edit(null, state.tiles));
      action('folder-plus', 'Создать папку', () => edit(null, state.tiles, true));
      note('Правый клик по плитке позволяет изменить или удалить её.');
      break;
    case 'profile': {
      note('Локальное имя');
      const name = field('Имя', state.profile);
      name.maxLength = 36;
      action('check', 'Сохранить', () => {
        state.profile = name.value.trim() || 'Локальный профиль';
        theme();
        save();
        hide();
      });
      note('Данные профиля Vertune хранятся на этом компьютере.');
      break;
    }
    case 'notes': {
      const area = field('Ваши записи сохраняются автоматически', state.notes, true);
      area.id = 'notes';
      area.maxLength = 100000;
      area.oninput = () => {
        state.notes = area.value;
        save();
      };
      area.focus();
      break;
    }
    case 'favorites':
    case 'history': {
      const list = state[panel];
      if (!list.length)
        note(
          panel === 'history'
            ? 'Вы ещё не открывали сайты.'
            : 'Нажмите звезду в адресной строке на открытом сайте.',
        );
      if (panel === 'history' && list.length)
        action('trash-2', 'Очистить список', () => {
          state.history = [];
          save();
          render();
        });
      list.forEach((t) => {
        const r = row(
          title(t),
          () => go(t.url),
          () => {
            list.splice(list.indexOf(t), 1);
            save();
            sync();
            render();
          },
        );
        r.firstChild.title = t.url + (t.time ? ' · ' + new Date(t.time).toLocaleString() : '');
      });
      break;
    }
  }
}
document.querySelectorAll('[data-panel]').forEach((button) => {
  button.setAttribute('aria-expanded', 'false');
  button.setAttribute('aria-controls', 'drawer');
  button.onclick = () =>
    panel === button.dataset.panel && panelTrigger === button
      ? hide()
      : openPanel(button.dataset.panel, button);
});
// Capture shell presses without preventing the default click or shifting focus.
document.addEventListener('pointerdown', (event) => {
  if (!panel || event.button !== 0 || !(event.target instanceof Element)) return;
  if (drawer.contains(event.target) || event.target.closest('[data-panel], [data-sidebar-toggle]')) return;
  hide();
}, { capture: true });
$('dismiss').onclick = hide;
$('new').onclick = () => add();
$('home').onclick = () => {
  if (current().url) add();
  else {
    hide();
    $('q').focus();
  }
};
for (const id of ['min', 'max', 'back', 'forward']) $(id).onclick = () => send(id);
$('retryPage').onclick = retryPage;
$('vpnResume').onclick = () => { if (vpnPausedTab === state.active) select(current()); };
$('reload').onclick = () => vpnPausedTab === state.active ? select(current()) : failedTabs.has(state.active) ? retryPage() : send('reload');
$('quit').onclick = shutdown;
$('drag').onmousedown = (e) => {
  if (e.button === 0) send('drag');
};
$('drag').ondblclick = () => send('max');
$('star').onclick = () => {
  const t = current();
  if (!t.url) return;
  const i = state.favorites.findIndex((f) => f.url === t.url);
  if (i === -1) state.favorites.unshift({ url: t.url, title: t.title });
  else state.favorites.splice(i, 1);
  sync();
  save();
  if (panel === 'favorites') render();
};
$('omni').onsubmit = (e) => {
  e.preventDefault();
  go($('address').value);
};
$('address').onfocus = () => $('address').select();
$('address').onblur = () => {
  if (current()) $('address').value = current().url;
};
$('search').onsubmit = (e) => {
  e.preventDefault();
  go($('q').value);
};
$('lens').onclick = () => add('https://lens.google.com/');
$('voice').onclick = () => {
  $('q').focus();
  const Speech = window.SpeechRecognition || window.webkitSpeechRecognition;
  const fallback = () => notify('Для диктовки в Windows нажмите Win + H');
  if (!Speech) return fallback();
  try {
    const rec = new Speech();
    rec.lang = 'ru-RU';
    rec.onresult = (e) => {
      $('q').value = e.results[0][0].transcript;
    };
    rec.onerror = fallback;
    rec.start();
  } catch {
    fallback();
  }
};
document.onkeydown = (e) => {
  // The host normally owns Ctrl+W; retain a shell keyboard fallback when the
  // accelerator is not delivered to its native handler.
  if (e.code === 'KeyW' && e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && !e.isComposing) {
    e.preventDefault();
    if (ready && !e.repeat) closeTab(current());
    return;
  }
  if (e.key === 'Escape') {
    if (cosmeticPending?.kind === 'pick') cosmeticInvalidate();
    const returnToTabs = panel === 'tabs';
    hide();
    $('address').blur();
    if (returnToTabs) $('tabs').focus();
  }
  if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && !e.isComposing &&
      ['KeyA', 'KeyF'].includes(e.code)) {
    e.preventDefault();
    if (!e.repeat) {
      if (e.code === 'KeyA') openToolbarPanel('tabs');
      else toggleFocusMode();
    }
    return;
  }
  if (e.ctrlKey && e.shiftKey && e.code === 'KeyT') {
    e.preventDefault();
    reopen();
    return;
  }
  if (e.ctrlKey && e.shiftKey && e.code === 'KeyN') {
    e.preventDefault();
    send('incognito');
    return;
  }
  if (e.ctrlKey && e.code === 'Tab') {
    e.preventDefault();
    cycle(e.shiftKey ? -1 : 1);
    return;
  }
  if (e.ctrlKey && !e.altKey && !e.shiftKey && shortcut(e.code)) e.preventDefault();
};
function shortcut(code) {
  const fn = {
    KeyT: () => add(),
    KeyJ: () => openToolbarPanel('downloads'),
    KeyL: () => $('address').focus(),
    KeyH: () => openToolbarPanel('history'),
  }[code];
  if (fn) fn();
  return !!fn;
}
for (const dir of ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw']) {
  const a = el('div');
  a.className = 'edge';
  const hor = dir.includes('n') ? 'top' : 'bottom',
    vert = dir.includes('e') ? 'right' : 'left';
  a.style.cssText =
    hor +
    ':0;' +
    vert +
    ':0;cursor:' +
    dir +
    '-resize;width:' +
    (dir.length === 2
      ? '8px;height:8px'
      : /[ns]/.test(dir)
        ? '100%;height:4px'
        : '4px;height:100%');
  a.onmousedown = (e) => {
    if (!e.button) send('resize', dir);
  };
  document.body.append(a);
}
