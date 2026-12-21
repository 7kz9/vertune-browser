'use strict';
let mode = {},
  targetTab,
  dragged,
  sharing = false,
  manifest = null,
  installed = [];
const siteLabels = new Map();
const sleeping = new Set(),
  live = new Set(),
  lastUsed = new Map(),
  tabAudio = new Map(),
  sleepPending = new Map();
let sleepSerial = 0;
const maxSleepExceptions = 128;
const palette = ['#ab9bff', '#80d7c6', '#ed99bc', '#ffb67e', '#90bcff'];
function color(group) {
  return palette[Array.from(group).reduce((a, c) => a + c.codePointAt(0), 0) % palette.length];
}
function cycle(step) {
  const a = state.tabs;
  select(a[(a.indexOf(current()) + step + a.length) % a.length]);
}
function initFeatures() {
  splitId=0;colors.clear();showLeftSidebar();setFocusMode(false);live.clear();
  sleeping.clear();
  sleepPending.clear();
  tabAudio.clear();
  lastUsed.clear();
  sendSleepPolicy();
  document.body.classList.toggle('private', !!mode.private);
  if (mode.private) {
    $('private').classList.add('on');
    $('private').append(el('span', 'Приватно'));
    $('private').title = 'Ещё одно приватное окно';
  }
  $('vpnRail').hidden = !!(mode.private || mode.safe);
  $('vpnRail').dataset.phase = 'off';
  $('vpnRail').title = 'VPN браузера · VLESS · выключен';
  policy();
}
$('private').onclick = () => send('incognito');
$('strip').onwheel = (e) => {
  // A vertical rail scrolls normally. Only remap the wheel on the horizontal strip.
  if (!state.vertical && !e.ctrlKey && e.deltaY) {
    $('strip').scrollLeft += e.deltaY;
    e.preventDefault();
  }
};
function shieldState() {
  let origin = null;
  try {
    const url = new URL(current()?.url);
    if (['http:', 'https:'].includes(url.protocol)) origin = url.origin;
  } catch { /* Start page has no site exception. */ }
  const enabled = state.block !== false;
  return { origin, enabled, excluded: !!origin && state.exceptions.includes(origin) };
}
function updateShieldState() {
  const { origin, enabled, excluded } = shieldState();
  const status = !enabled ? 'Сетевая блокировка выключена'
    : excluded ? 'Сетевая блокировка отключена для этой страницы'
    : origin ? 'Сетевая блокировка включена для этой страницы' : 'Сетевая блокировка включена';
  const shield = $('shield');
  icon(shield, enabled && !excluded ? 'shield-check' : 'shield-off')
    .classList.toggle('off', !enabled || excluded);
  shield.title = status + ' · Открыть защиту';
  shield.setAttribute('aria-label', shield.title);
  if ($('blockStatus')) $('blockStatus').textContent = status;
  if ($('restoreBlock')) $('restoreBlock').hidden = !(enabled && excluded);
}
function policy() {
  send('policy', { exceptions:state.exceptions,block: state.block, sites: state.sites });
  updateShieldState();
}
function groupTab(t, g) {
  t.pinned=false;
  state.tabs = state.tabs.filter((x) => x !== t);
  t.group = g;
  const i = g ? state.tabs.findLastIndex((x) => x.group === g) : -1;
  state.tabs.splice(i < 0 ? state.tabs.length : i + 1, 0, t);
  state.collapsed = state.collapsed.filter((n) => n !== g);
  hide();
  sync();
  save();
}
function drawTabs() {
  state.tabs.sort((a,b)=>Number(!!b.pinned)-Number(!!a.pinned));
  const strip = $('strip'),
    previous = strip.scrollLeft;
  const previousTabs = new Map(
    Array.from(strip.querySelectorAll('.tab'), (n) => [n.dataset.id, n]),
  );
  const next = [];
  let last = '';
  for (const t of state.tabs) {
    const g = t.group || '',
      collapsed = state.collapsed.includes(g);
    if (g && g !== last) {
      const label = el('button');
      label.className = 'bundle';
      label.style.background = color(g);
      label.append(
        el('span', g + (collapsed ? ' · ' + state.tabs.filter((i) => i.group === g).length : '')),
      );
      label.firstChild.className = 'label';
      label.title = g + ' · Свернуть или раскрыть';
      label.onclick = () => {
        state.collapsed = collapsed
          ? state.collapsed.filter((n) => n !== g)
          : [...state.collapsed, g];
        drawTabs();
        save();
      };
      label.ondragover = (e) => e.preventDefault();
      label.ondrop = (e) => {
        e.preventDefault();
        if (dragged) groupTab(dragged, g);
      };
      next.push(label);
    }
    last = g;
    if (collapsed && t !== current()) continue;
    const oldTab = previousTabs.get(String(t.id));
    const audible = tabAudio.get(t.id) === true;
    const signature = JSON.stringify([t.pinned,t.url, t.title, g, loading.has(t.id), sleeping.has(t.id), audible]);
    if (oldTab && oldTab.signature === signature) {
      oldTab.classList.toggle('selected', t === current());
      oldTab.setAttribute('aria-selected', t === current());
      next.push(oldTab);
      continue;
    }
    const tab = el('div');
    tab.signature = signature;
    tab.className = t.pinned?'tab pinned':'tab';
    tab.dataset.id = t.id;
    tab.draggable = true;
    tab.tabIndex = 0;
    tab.setAttribute('role', 'tab');
    tab.setAttribute('aria-selected', t === current());
    if (g) {
      tab.classList.add('grouped');
      tab.style.setProperty('--group', color(g));
    }
    if (t === current()) tab.classList.add('selected');
    const sleep = sleeping.has(t.id);
    if (sleep) tab.classList.add('sleep');
    let mark = icon(
      el('i'),
      sleep ? 'moon' : loading.has(t.id) ? 'rotate-cw' : t.url ? 'globe' : '',
    );
    if (!t.url) mark.className = 'logo';
    else if (audible) {
      mark.className = 'letter';
      mark.textContent = '♪';
      mark.title = 'Воспроизводится звук';
    } else if (!sleep && !loading.has(t.id)) {
      const host = new URL(t.url).hostname;
      const known = siteLabels.get(host);
      if (known) {
        mark = badge(known);
        mark.classList.add('tabicon');
      } else {
        mark.textContent = host
          .replace(/^www[.]/, '')
          .slice(0, 1)
          .toUpperCase();
        mark.className = 'letter';
      }
    }
    const span = el('span', title(t));
    span.className = 'label';
    tab.title = title(t) + '\n' + t.url + (audible ? '\nВоспроизводится звук' : '');
    tab.append(
      mark,
      span,
      btn('x', 'Закрыть вкладку', (e) => {
        e.stopPropagation();
        closeTab(t);
      }),
    );
    tab.onclick = () => select(t);
    tab.onkeydown = (e) => {
      if (e.key === 'Enter' && e.target === tab) select(t);
    };
    // Windows starts middle-button autoscroll on press, before auxclick.
    tab.onmousedown = (e) => {
      if (e.button === 1) e.preventDefault();
    };
    tab.onauxclick = (e) => {
      if (e.button !== 1) return;
      e.preventDefault();
      closeTab(t);
    };
    tab.oncontextmenu = (e) => {
      e.preventDefault();
      targetTab = t;
      openPanel('tab', null, contextDrawerSide(e, tab));
    };
    tab.ondragstart = (e) => {
      dragged = t;
      e.dataTransfer.setData('text/plain', String(t.id));
      e.dataTransfer.effectAllowed = 'move';
    };
    tab.ondragend = () => {
      dragged = null;
      tab.classList.remove('over');
    };
    tab.ondragover = (e) => {
      if (dragged) {
        e.preventDefault();
        tab.classList.add('over');
      }
    };
    tab.ondragleave = () => tab.classList.remove('over');
    tab.ondrop = (e) => {
      e.preventDefault();
      tab.classList.remove('over');
      if (!dragged || dragged === t || !!dragged.pinned!==!!t.pinned) return;
      const i = state.tabs.indexOf(t);
      state.tabs.splice(state.tabs.indexOf(dragged), 1);
      dragged.group = g;
      state.tabs.splice(i, 0, dragged);
      dragged = null;
      drawTabs();
      save();
    };
    next.push(tab);
  }
  const keep = new Set(next);
  for (const node of Array.from(strip.children)) if (!keep.has(node)) node.remove();
  for (const [index, node] of next.entries())
    if (strip.children[index] !== node) strip.insertBefore(node, strip.children[index] || null);
  strip.scrollLeft = previous;
  if (strip.dataset.active !== String(state.active)) {
    strip.dataset.active = state.active;
    strip.querySelector('.selected')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
}
function sleepHost(address) {
  try {
    const url = new URL(address);
    if (!['http:', 'https:'].includes(url.protocol)) return null;
    return url.hostname.toLowerCase().replace(/\.+$/, '') || null;
  } catch { return null; }
}
function cleanSleepExceptions(values) {
  if (!Array.isArray(values)) return [];
  return [...new Set(values.filter(s =>
    typeof s === 'string' && s.length <= 253 && s === sleepHost('https://' + s + '/')
  ))].slice(0, maxSleepExceptions);
}
function sleepExceptionAllowed() {
  return !mode.private && !mode.safe;
}
function sendSleepPolicy() {
  if (sleepExceptionAllowed()) send('sleepPolicy', state.sleepExceptions, 0);
}
function setSleepException(host, enabled) {
  if (!sleepExceptionAllowed() || !host) return;
  if (enabled && state.sleepExceptions.length >= maxSleepExceptions) {
    notify('Список исключений заполнен. Удалите сайт в панели «Память».');
    return;
  }
  state.sleepExceptions = enabled
    ? [...new Set([...state.sleepExceptions, host])]
    : state.sleepExceptions.filter(site => site !== host);
  sendSleepPolicy();
  save();
}
function sleepBlock(t) {
  if (tabAudio.get(t.id) === true) return 'Воспроизводится звук';
  if (sleepExceptionAllowed() && state.sleepExceptions.includes(sleepHost(t.url))) {
    return 'Сон отключён для сайта';
  }
  if (tabAudio.get(t.id) !== false) return 'Звуковая активность неизвестна';
  return '';
}
function canSleep(t) {
  return t.id !== splitId && t !== current() && !!sleepHost(t.url) && live.has(t.id)
    && !loading.has(t.id) && !failedTabs.has(t.id) && !sleeping.has(t.id)
    && !sleepPending.has(t.id) && !sleepBlock(t);
}
function sleepTab(t, manual = false) {
  if (!canSleep(t)) return;
  const serial = ++sleepSerial;
  sleepPending.set(t.id, { serial, manual });
  send('sleep', null, t.id, serial);
}
function autoSleep() {
  const wait = Number(state.delay);
  if (!ready || !Number.isFinite(wait) || wait <= 0) return;
  const minutes = state.eco ? Math.min(2, wait) : wait;
  const now = Date.now();
  for (const t of state.tabs) {
    if (now - lastUsed.get(t.id) >= minutes * 60000) sleepTab(t);
  }
}
function tabMenu(t) {
  note(title(t));
  if(t.url&&current().url&&t!==current()){
    action('group','Открыть слева рядом',()=>{
      const right=current();hide();
      if(!live.has(t.id)){send('show',t.url,t.id);send('show',right.url,right.id);live.add(t.id)}
      if (splitId && splitId !== t.id) lastUsed.set(splitId, Date.now());
      splitId=t.id;sleeping.delete(t.id);send('split',null,t.id);drawTabs()
    })
  }
  if(splitId)action('x','Завершить разделение',()=>select(current()));
  action('star',t.pinned?'Открепить вкладку':'Закрепить вкладку',()=>{
    t.pinned=!t.pinned;t.group='';hide();sync();save()
  });
  action('plus', 'Дублировать вкладку', () => add(t.url));
  if (canSleep(t))
    action('moon', 'Приостановить', () => {
      sleepTab(t, true);
      hide();
    });
  const host = sleepHost(t.url);
  if (host && sleepExceptionAllowed()) {
    const excluded = state.sleepExceptions.includes(host);
    action('shield-check', excluded ? 'Разрешить сон для этого сайта' : 'Никогда не усыплять этот сайт', () => {
      setSleepException(host, !excluded);
      hide();
    });
  }
  const name = field('Название группы');
  name.maxLength = 24;
  const create = () => {
    if (name.value.trim()) groupTab(t, name.value.trim());
  };
  action('group', 'Добавить в новую группу', create);
  name.onkeydown = (e) => {
    if (e.key === 'Enter') create();
  };
  for (const g of new Set(state.tabs.map((x) => x.group).filter(Boolean))) {
    if (g !== t.group) action('group', g, () => groupTab(t, g));
  }
  if (t.group) action('x', 'Убрать из группы', () => groupTab(t, ''));
  action('x', 'Закрыть вкладку', () => {
    hide();
    closeTab(t);
  });
}
let cosmeticSerial = 0, cosmeticPending = null, cosmeticPanel = null, cosmeticPreview = null;
let blockedStatsSerial = 0;
const networkStat = 'Запросов остановлено в этой вкладке';
const automaticStat = 'Элементов под автоскрытием на странице';
function requestBlockingStats() {
  if (panel === 'privacy' && shieldState().origin)
    send('blocked', null, state.active, ++blockedStatsSerial);
}
const cosmeticHost = () => {
  if (mode.private || mode.safe || failedTabs.has(state.active)) return null;
  try {
    const u = new URL(current()?.url);
    return ['https:', 'http:'].includes(u.protocol) && !u.hostname.startsWith('[')
      ? u.hostname.toLowerCase().replace(/\.$/, '') : null;
  } catch { return null; }
};
function cosmeticSend(cmd, id, value, serial) {
  window.ipc.postMessage(JSON.stringify([cmd, id, value, serial]));
}
function cosmeticContext() {
  const host = cosmeticHost();
  return host && { host, id: state.active, url: current().url };
}
function cosmeticMatch(entry) {
  const site = cosmeticContext();
  return entry && site && entry.id === site.id && entry.host === site.host && entry.url === site.url;
}
function clearCosmeticPreview() {
  const change = cosmeticPending?.kind === 'preview' ? cosmeticPending : cosmeticPreview;
  if (!change) return;
  if (cosmeticPending?.kind === 'preview') cosmeticPending = null;
  cosmeticPreview = null;
  cosmeticSend('cosmeticPreviewClear', change.id, null, change.serial);
}
function cosmeticInvalidate() {
  ++blockedStatsSerial;
  clearCosmeticPreview();
  const previous = cosmeticPending;
  cosmeticPending = cosmeticPanel = null;
  $('cosmeticPickerStatus').hidden = true;
  if (previous?.kind === 'pick') cosmeticSend('cosmeticCancel', previous.id, null, previous.serial);
}
function cosmeticRequest(kind, selector = null) {
  const site = cosmeticContext();
  if (!site || cosmeticPending) return;
  if (['add','remove','pick','preview'].includes(kind)) clearCosmeticPreview();
  const serial = ++cosmeticSerial;
  cosmeticPending = { ...site, kind, serial, selector };
  if (kind === 'pick') {
    hide();
    $('cosmeticPickerStatus').hidden = false;
  }
  cosmeticSend('cosmetic' + kind[0].toUpperCase() + kind.slice(1), site.id,
    selector == null ? null : { host: site.host, selector }, serial);
}
function cleanSelector(raw) {
  const s = typeof raw === 'string' ? raw.trim() : '';
  if (!s || s.length > 512 || /[{};\x00-\x1f\x7f]/.test(s)) return null;
  try { document.createDocumentFragment().querySelector(s); return s; }
  catch { return null; }
}
function drawCosmetic() {
  const into = $('cosmeticRules');
  if (!into) return;
  into.replaceChildren();
  const view = cosmeticMatch(cosmeticPanel) ? cosmeticPanel : null;
  const waiting = !!cosmeticPending && cosmeticMatch(cosmeticPending);
  const control = (label, fn, glyph = '') => {
    const b = btn(glyph, label, fn);
    b.type = 'button';
    b.classList.add('wide');
    b.append(el('span', label));
    into.append(b);
    return b;
  };
  if (waiting && cosmeticPending.kind === 'pick') {
    control('Отменить выбор элемента', cosmeticInvalidate, 'x');
    return;
  }
  control('Выбрать элемент на странице', () => cosmeticRequest('pick'), 'scan-line').disabled = waiting;
  if (!view) {
    into.append(el('p', waiting ? 'Загрузка правил…' : 'Правила недоступны.'));
    if (!waiting) control('Обновить список правил', () => {cosmeticRequest('list');drawCosmetic()}, 'refresh-cw');
    return;
  }
  const previewControl = (read) => {
    const cancel = cosmeticMatch(cosmeticPreview);
    const b = control(cancel ? 'Отменить предпросмотр' : 'Предпросмотр', () => {
      if (cancel) clearCosmeticPreview();
      else {
        const selector = cleanSelector(read());
        if (!selector) return notify('Введите корректный CSS-селектор.');
        cosmeticRequest('preview', selector);
      }
      drawCosmetic();
    }, cancel ? 'x' : 'eye-off');
    b.disabled = waiting;
  };
  if (cosmeticMatch(cosmeticPreview)) into.append(el('p', 'Предпросмотр активен только в этой вкладке.'));
  if (view.candidate) {
    into.append(el('p', 'Скрыть выбранный элемент?'));
    into.append(el('code', view.candidate));
    previewControl(() => view.candidate);
    control('Подтвердить скрытие', () => {
      cosmeticRequest('add', view.candidate);
      view.candidate = null;
      drawCosmetic();
    }, 'check').disabled = waiting;
    control('Отменить скрытие', () => { clearCosmeticPreview(); view.candidate = null; drawCosmetic(); }, 'x');
  }
  const input = el('input');
  input.placeholder = 'CSS-селектор, например .banner';
  input.setAttribute('aria-label', 'CSS-селектор для скрытия');
  input.value = view.draft || '';
  input.maxLength = 512;
  input.disabled = waiting;
  input.oninput = () => { view.draft = input.value; };
  into.append(input);
  const addRule = () => {
    const selector = cleanSelector(input.value);
    if (!selector) return notify('Введите корректный CSS-селектор.');
    cosmeticRequest('add', selector);
    drawCosmetic();
  };
  input.onkeydown = (event) => {
    if (event.key === 'Enter' && !waiting) addRule();
  };
  if (!view.candidate) previewControl(() => input.value);
  control('Добавить правило скрытия', addRule, 'plus').disabled = waiting;
  if (!view.selectors.length) into.append(el('p', 'Для этого сайта пока нет правил.'));
  for (const selector of view.selectors) {
    const r = el('div');
    r.className = 'row';
    r.append(el('code', selector));
    const remove = btn('x', 'Удалить правило ' + selector, () => {
      cosmeticRequest('remove', selector);
      drawCosmetic();
    });
    remove.disabled = waiting;
    r.append(remove);
    into.append(r);
  }
  if (view.undo) control('Вернуть удалённое правило', () => {
    cosmeticRequest('add', view.undo);
    drawCosmetic();
  }, 'rotate-cw').disabled = waiting;
}
function receiveCosmetic(key, id, value, serial) {
  const pending = cosmeticPending;
  if (!pending || pending.id !== id || pending.serial !== serial || !cosmeticMatch(pending)) return;
  cosmeticPending = null;
  $('cosmeticPickerStatus').hidden = true;
  if (key === 'cosmeticError') {
    notify(typeof value === 'string' ? value : 'Не удалось изменить скрытие элементов.');
  } else if (key === 'cosmeticPreviewed' && pending.kind === 'preview' &&
             value?.host === pending.host && value?.selector === pending.selector) {
    cosmeticPreview = pending;
  } else if (key === 'cosmeticRules' && value?.host === pending.host && Array.isArray(value.selectors)) {
    const previous = cosmeticMatch(cosmeticPanel) ? cosmeticPanel : null;
    const selectors = value.selectors.map(cleanSelector).filter(Boolean);
    const undo = pending.kind === 'remove' && !selectors.includes(pending.selector) ? pending.selector
      : selectors.includes(previous?.undo) ? null : previous?.undo;
    cosmeticPanel = { ...pending, selectors, undo, draft: pending.kind === 'add' ? '' : previous?.draft };
  } else if (key === 'cosmeticCandidate' && pending.kind === 'pick' && value?.host === pending.host) {
    const selector = cleanSelector(value.selector);
    if (selector) {
      if (!cosmeticMatch(cosmeticPanel)) cosmeticPanel = { ...pending, selectors: [] };
      cosmeticPanel.candidate = selector;
      openPanel('privacy', $('shield'));
    } else notify('Выбранный элемент нельзя скрыть этим правилом.');
  }
  drawCosmetic();
}
$('cosmeticPickerStatus').onclick = () => { cosmeticInvalidate(); openPanel('privacy', $('shield')); };
function privacy() {
  switching('Блокировка рекламы', 'shield-check', state.block, (value) => {
    state.block = value;
    policy();
    save();
  });
  const blockStatus = note('');
  blockStatus.id = 'blockStatus';
  blockStatus.setAttribute('role','status');
  note('Встроенные сетевые правила блокируют известные рекламные запросы. Реклама с домена самой страницы и внутри видео может оставаться.');
  const { origin } = shieldState();
  if (!origin) {
    updateShieldState();
    note('Откройте сайт для настройки его разрешений.');
    return;
  }
  note(origin);
  note(networkStat).id = 'blockedCount';
  if (!mode.safe) note(automaticStat).id = 'automaticCount';
  requestBlockingStats();
  const allowSite = (on) => {
    state.exceptions = state.exceptions.filter(x => x !== origin);
    if (on) state.exceptions.push(origin);
    policy();
    save();
    if (state.block !== false) send('reload');
  };
  const exception = switching('Исключение из блокировки', 'shield-off', state.exceptions.includes(origin), allowSite);
  action('shield-check','Убрать исключение и включить защиту для страницы', () => {
    exception.setAttribute('aria-checked','false');
    allowSite(false);
    exception.focus();
  }).id = 'restoreBlock';
  updateShieldState();
  append(el('h3', 'Скрытие элементов'));
  if (!mode.safe) note('Автоскрытие убирает известные рекламные блоки, в том числе появившиеся после загрузки страницы.');
  note('Ручные CSS-правила скрывают выбранные части страницы. Они не останавливают сетевые запросы.');
  if (!cosmeticHost()) {
    note('Скрытие элементов доступно на поддерживаемых сайтах в обычном режиме.');
  } else {
    append(el('section')).id = 'cosmeticRules';
    if (!cosmeticMatch(cosmeticPanel) && !cosmeticPending) cosmeticRequest('list');
    drawCosmetic();
  }
  for (const [key, name] of Object.entries({
    camera: 'Камера',
    mic: 'Микрофон',
    geo: 'Местоположение',
    notifications: 'Уведомления',
    clipboard: 'Чтение буфера обмена',
  })) {
    const rules = { default: 'Система', deny: 'Запретить' };
    if (origin.startsWith('https://')) rules.allow = 'Разрешить';
    options(name, rules, state.sites[origin]?.[key] || 'default', (value) => {
      state.sites[origin] ??= {};
      state.sites[origin][key] = value;
      policy();
      save();
    });
  }
  action('refresh-cw', 'Сбросить разрешения сайта', () => {
    delete state.sites[origin];
    policy();
    save();
    render();
  });
}
function memory() {
  const stat = append(el('div', '…'));
  stat.id = 'ram';
  stat.className = 'stat';
  note('Рабочая память Vertune и WebView2. Общие страницы памяти могут учитываться несколько раз.');
  send('memory');
  choice(
    'Приостановить неактивные вкладки через',
    { 0: 'Никогда', 5: '5 минут', 15: '15 минут', 30: '30 минут', 60: '1 час' },
    'delay',
  );
  note('Вкладки со звуком не засыпают. Для тихого звонка или фоновой задачи добавьте сайт в исключения через меню вкладки.');
  action('moon', 'Приостановить фоновые', () => {
    const eligible = state.tabs.filter(canSleep);
    if (!eligible.length) notify('Нет фоновых вкладок, которые можно безопасно приостановить.');
    else eligible.forEach(t => sleepTab(t));
  });
  for (const t of state.tabs) {
    const status = sleeping.has(t.id)
      ? 'Сон'
      : !t.url
        ? 'Табло'
        : !live.has(t.id)
          ? 'Не загружена'
          : t === current()
            ? 'Активна'
            : splitId === t.id
              ? 'Разделённый экран'
              : sleepBlock(t) || 'В фоне';
    const r = row(status + ' · ' + title(t), () => select(t));
    if (canSleep(t)) r.append(btn('moon', 'Приостановить', () => sleepTab(t, true)));
  }
  if (sleepExceptionAllowed() && state.sleepExceptions.length) {
    note('Сайты, которые не засыпают');
    for (const host of state.sleepExceptions) {
      action('x', 'Разрешить сон: ' + host, () => {
        setSleepException(host, false);
        render();
      });
    }
  }
}
function bytes(n) {
  return n > 1048575 ? (n / 1048576).toFixed(1) + ' МБ' : Math.ceil(n / 1024) + ' КБ';
}
function downloadsPanel() {
  const base = append(el('div'));
  base.id = 'recentDownloads';
  const recent = el('h3', 'За этот сеанс');
  const folder = btn('folder-open', 'Папка загрузок', () => send('openFolder'));
  folder.setAttribute('aria-label', 'Папка загрузок');
  const recentHead = el('div');
  recentHead.className = 'downloadsSection';
  recentHead.append(recent, folder);
  base.append(recentHead);
  const jobs = el('div');
  jobs.id = 'jobs';
  jobs.append(el('p', 'Запрашиваем список…'));
  base.append(jobs);
  const source = append(el('div'));
  source.id = 'downloadSource';
  source.append(el('h3', 'Добавить по ссылке'));
  const input = field('Прямая ссылка на файл');
  source.append(input);
  input.id = 'downloadLink';
  const start = () => {
    const url = direct(input.value);
    if (!url) return notify('Введите прямую ссылку');
    send('fetch', url);
    input.value = '';
    send('downloadList');
  };
  input.onkeydown = (e) => {
    if (e.key === 'Enter') start();
  };
  const fetch = action('download', 'Скачать · до 4 потоков', start);
  fetch.classList.add('primary');
  source.append(fetch);
  if(!mode.private&&!mode.safe){
    source.append(action('history','Скачать с докачкой',()=>{
      const url=direct(input.value);if(!url)return notify('Введите ссылку');
      const task={url,key:Math.max(Date.now(),...state.pending.map(x=>x.key+1))};state.pending.push(task);input.value='';resumeJob(task);drawResumableDownloads();
    }));
    source.append(note('Для докачки полный адрес сохраняется в профиле. После перезапуска нажмите «Продолжить».'));
    const resumable = el('div');
    resumable.id = 'resumableDownloads';
    source.append(resumable);
    drawResumableDownloads();
  }
  source.append(note('По прямой ссылке, без cookies. Если сервер не поддерживает части, используем один поток.'));
  send('downloadList');
}
function drawResumableDownloads() {
  const box = $('resumableDownloads');
  if (!box) return;
  const stale = new Map(Array.from(box.children, r => [r.dataset.downloadKey, r]));
  for (const task of state.pending) {
    if (running.has(task.key)) continue;
    const key = String(task.key);
    if (stale.delete(key)) continue;
    const r = row('Продолжить · ' + new URL(task.url).hostname, () => {
      resumeJob(task);
      drawResumableDownloads();
    }, () => {
      state.pending = state.pending.filter(x => x !== task);
      save();
      drawResumableDownloads();
    });
    r.dataset.downloadKey = key;
    box.append(r);
  }
  for (const r of stale.values()) {
    if (r.contains(document.activeElement)) $('downloadLink')?.focus({ preventScroll: true });
    r.remove();
  }
}
let activeDownloads = 0;
let badgeTimer;
function updateDownloadBadge(rows) {
  const count = rows.filter(job => job?.status === 'active').length;
  if (count === activeDownloads) return;
  activeDownloads = count;
  const btn = $('downloadsButton');
  const status = count ? 'Активных загрузок: ' + count : 'Активных загрузок нет';
  if (count) btn.dataset.activeDownloads = count > 9 ? '9+' : String(count);
  else delete btn.dataset.activeDownloads;
  btn.title = count ? 'Загрузки · ' + status : 'Загрузки';
  $('downloadStatus').textContent = status;
  setDownloadBadgePolling();
}
function setDownloadBadgePolling() {
  clearInterval(badgeTimer);
  badgeTimer = activeDownloads && panel !== 'downloads' && !document.hidden
    ? setInterval(() => send('downloadList'), 2400) : undefined;
}
function drawJobs(rows) {
  const box = $('jobs');
  if (!box) return;
  const signature = JSON.stringify(rows);
  if (box.jobsSignature === signature) return;
  box.jobsSignature = signature;
  const active = document.activeElement;
  const focused = box.contains(active) && active.closest('button[data-download-control]');
  const focusedJob = focused && focused.closest('[data-download-id]')?.dataset.downloadId;
  let nextFocus;
  box.replaceChildren();
  if (!rows.length) box.append(el('p', 'За этот сеанс загрузок нет.'));
  for (const d of [...rows].reverse()) {
    const b = el('div');
    b.className = 'job';
    b.dataset.downloadId = d.id;
    box.append(b);
    const status = { active: 'Загрузка', paused: 'Пауза', stopped: 'Прервано', complete: 'Готово' }[
      d.status
    ];
    const progress = el('progress');
    if (d.total > 0) {
      progress.max = d.total;
      progress.value = d.bytes;
    } else if (d.status === 'complete') progress.value = 1;
    const title = el('strong', d.path?.split(/[\\/]/).pop() || 'Файл');
    title.title = title.textContent;
    b.dataset.status = d.status;
    progress.setAttribute('aria-label', 'Загрузка · ' + title.textContent);
    b.append(
      title,
      progress,
      el(
        'p',
        status +
          ' · ' +
          bytes(d.bytes) +
          (d.total > 0 ? ' из ' + bytes(d.total) : '') +
          (d.lanes ? ' · ×' + d.lanes : ''),
      ),
    );
    if (d.message) b.append(el('p', d.message));
    if (['active', 'paused'].includes(d.status)) {
      const tools = el('div');
      tools.className = 'jobButtons';
      b.append(tools);
      const control = (action) => {
        send('control', { action, id: d.id });
        send('downloadList');
      };
      const toggle = d.status === 'active'
        ? btn('pause', 'Пауза', () => control('pause'))
        : btn('play', 'Продолжить', () => control('resume'));
      const cancel = btn('x', 'Отменить', () => control('cancel'));
      toggle.dataset.downloadControl = 'toggle';
      cancel.dataset.downloadControl = 'cancel';
      tools.append(toggle, cancel);
      if (focused && focusedJob === d.id) {
        nextFocus = focused.dataset.downloadControl === 'cancel' ? cancel : toggle;
      }
    }
  }
  if (focused) (nextFocus || $('downloadLink'))?.focus({ preventScroll: true });
}
function extensionPanel() {
  if (mode.private || mode.safe) {
    note('Расширения отключены в этом окне.');
    return;
  }
  note('Распакованное расширение WebView2');
  const path = field('Путь к папке с manifest.json', manifest?.path);
  path.oninput = () => {
    if ($('extConfirm')) $('extConfirm').disabled = true;
  };
  action('puzzle', 'Проверить разрешения', () => send('inspect', path.value.trim()));
  if (manifest) {
    const m = manifest;
    append(el('strong', String(m.name)));
    note(m.path);
    append(
      el(
        'pre',
        JSON.stringify({ API: m.permissions, Сайты: m.hosts, Скрипты: m.scripts }, null, 2),
      ),
    );
    note('Устанавливайте только доверенные расширения. Они могут читать данные посещаемых сайтов.');
    action('check', 'Разрешить и установить', () => {
      send('extension', { action: 'add', path: m.path });
      manifest = null;
    }).id = 'extConfirm';
  }
  append(el('div')).id = 'extList';
  drawExtensions();
  send('extension', { action: 'list' });
}
function drawExtensions() {
  const list = $('extList');
  if (!list) return;
  list.replaceChildren();
  for (const x of installed) {
    const b = el('div');
    b.className = 'job';
    b.append(el('strong', x.name), el('p', x.enabled ? 'Включено' : 'Выключено'));
    const buttons = el('div');
    buttons.className = 'jobButtons';
    buttons.append(
      btn(x.enabled ? 'pause' : 'play', x.enabled ? 'Отключить' : 'Включить', () =>
        send('extension', { action: 'toggle', id: x.id, enabled: !x.enabled }),
      ),
      btn('trash-2', 'Удалить', (e) => {
        if (!e.currentTarget.dataset.ok) {
          e.currentTarget.dataset.ok = '1';
          notify('Нажмите ещё раз для удаления');
          return;
        }
        send('extension', { action: 'remove', id: x.id });
      }),
    );
    b.append(buttons);
    list.append(b);
  }
}
const prefKeys = ['engine', 'block', 'bg', 'icons', 'delay'];
function track() {
  if (!ready || mode.private || mode.safe) return;
  const { marks, prefs } = state.records,
    now = Date.now();
  for (const key of prefKeys) {
    const value = String(state[key]);
    if (!prefs[key] || value !== prefs[key].value)
      prefs[key] = { value, time: prefs[key] ? now : 0 };
  }
  const urls = new Set();
  for (const f of state.favorites) {
    urls.add(f.url);
    const old = marks[f.url];
    if (!old || old.deleted || old.value !== f.title)
      marks[f.url] = {
        time: old ? now : state.lastSync ? now : 1,
        value: f.title || '',
        deleted: false,
      };
  }
  for (const [url, m] of Object.entries(marks))
    if (!m.deleted && !urls.has(url)) marks[url] = { time: now, value: '', deleted: true };
}
function sharingPanel() {
  if (mode.private || mode.safe) {
    note('Синхронизация отключена в этом окне.');
    return;
  }
  note(
    'Укажите одну и ту же синхронизируемую папку на каждом устройстве, например папку OneDrive.',
  );
  const path = field('Полный путь к папке', state.dir);
  note(
    'В файл синхронизации попадут закладки, поисковик, фон, загрузка значков, таймер сна и блокировка рекламы. Файл не зашифрован.',
  );
  const start = action('refresh-cw', sharing ? 'Синхронизация…' : 'Синхронизировать сейчас', () => {
    if (!path.value.trim()) return notify('Выберите папку');
    if (state.dir !== path.value.trim()) {
      state.autoSync = false;
      state.lastSync = 0;
    }
    state.dir = path.value.trim();
    save();
    sharing = true;
    start.disabled = true;
    send('share', { dir: state.dir, data: state.records });
  });
  start.disabled = sharing;
  if (state.dir && state.lastSync)
    switching('Автосинхронизация каждые 5 минут', 'clock-3', state.autoSync, (on) => {
      state.autoSync = on;
      save();
    });
  if (state.lastSync) note('Последнее обновление · ' + new Date(state.lastSync).toLocaleString());
  note(
    'Запустите синхронизацию по очереди на обоих устройствах. Побеждает более позднее изменение.',
  );
}
function applyShared(data) {
  track();
  for (const key of ['marks', 'prefs']) {
    for (const [k, v] of Object.entries(data[key])) {
      const local = state.records[key][k];
      if (!local || v.time >= local.time) state.records[key][k] = v;
    }
  }
  state.favorites = Object.entries(state.records.marks)
    .filter(([, m]) => !m.deleted)
    .sort((a, b) => b[1].time - a[1].time)
    .map(([url, m]) => ({ url, title: m.value }));
  for (const k of prefKeys) {
    const value = state.records.prefs[k].value;
    state[k] = ['block', 'icons'].includes(k) ? value === 'true' : value;
  }
  state.lastSync = Date.now();
  theme();
  tiles();
  policy();
  sync();
  save();
}
// The VPN drawer never writes to the browser profile/sync or localStorage.
// Only the native broker owns credentials. Replies contain presentation data only.
const vpnPhases = {
  off: 'Выключен', ready: 'Готов к подключению', loading: 'Загрузка подписки…',
  connecting: 'Подключение…', active: 'Включён для вкладок', blocked: 'Трафик заблокирован',
};
const vpnRoutes = {
  allTunnel: 'Все сайты через туннель',
  domesticDirect: 'Российские домены напрямую',
  domesticTunnel: 'Только российские домены через туннель',
};
const vpnAllowed = () => panel === 'vpn' && !mode.private && !mode.safe;
function vpnPanel() {
  if (!vpnAllowed()) return note('VPN доступен только в обычном окне Vertune.');
  const overview = append(el('section'));
  overview.className = 'vpn-overview';
  const statusRow = overview.appendChild(el('div'));
  statusRow.className = 'vpn-status-row';
  const status = statusRow.appendChild(el('p', 'Проверяем состояние…'));
  status.id = 'vpnPhase';
  status.setAttribute('role', 'status');
  const elapsed = statusRow.appendChild(el('time'));
  elapsed.id = 'vpnElapsed';
  elapsed.setAttribute('aria-label', 'Длительность сеанса');
  elapsed.hidden = true;
  const activeLocation = overview.appendChild(el('strong'));
  activeLocation.id = 'vpnActiveLocation';
  activeLocation.hidden = true;
  const controls = overview.appendChild(el('div'));
  controls.className = 'vpn-controls';
  const scope = overview.appendChild(el('p', 'Доступность сервера проверяется при открытии сайта. VPN действует только в Vertune.'));
  scope.id = 'vpnActiveScope';
  scope.hidden = true;
  const error = note('');
  error.id = 'vpnError';
  error.setAttribute('role', 'alert');
  error.hidden = true;
  const lastId = note('');
  lastId.id = 'vpnLastId';
  lastId.hidden = true;

  function label(name, id) {
    const node = append(el('label', name));
    node.className = 'sectionTitle';
    node.htmlFor = id;
  }
  function button(id, name, glyph, fn) {
    const b = action(glyph, name, () => {
      if (vpnAllowed() && !b.disabled && b.isConnected) fn();
    });
    b.id = id;
    b.disabled = true; // Await the native snapshot before enabling commands.
    return b;
  }
  function submit(cmd, data = null) {
    if (!vpnAllowed()) return;
    for (const b of content.querySelectorAll('button')) b.disabled = true;
    send(cmd, data, 0);
  }
  const locationHeading = append(el('h3', 'Локации'));
  locationHeading.id = 'vpnLocationHeading';
  locationHeading.className = 'sectionTitle';
  const locations = append(el('div'));
  locations.id = 'vpnLocation';
  locations.setAttribute('role', 'radiogroup');
  locations.setAttribute('aria-labelledby', locationHeading.id);
  const empty = append(el('p', 'Сначала импортируйте подписку или ключ.'));
  empty.id = 'vpnLocationEmpty';
  locations.hidden = true;
  label('Маршрут для страниц', 'vpnRoute');
  const route = append(el('select'));
  route.id = 'vpnRoute';
  for (const [value, name] of Object.entries(vpnRoutes)) route.add(new Option(name, value));
  label('Ключ или подписка', 'vpnInput');
  const input = field('vless://… или https://…');
  input.id = 'vpnInput';
  input.type = 'password';
  input.autocomplete = 'off';
  input.spellcheck = false;
  input.maxLength = 8192;
  input.setAttribute('autocapitalize', 'none');
  const deviceLabel = append(el('label'));
  deviceLabel.className = 'vpn-device-id';
  const deviceId = document.createElement('input');
  deviceId.type = 'checkbox';
  deviceId.id = 'vpnDeviceId';
  deviceLabel.append(deviceId, document.createTextNode('Отправлять ID Vertune (HWID)'));
  note('Только если подписка требует HWID. Случайный ID отправляется серверу подписки; он может занять слот устройства.');
  const dnsLabel = append(el('label'));
  dnsLabel.className = 'vpn-device-id';
  const fallbackDns = document.createElement('input');
  fallbackDns.type = 'checkbox';
  fallbackDns.id = 'vpnFallbackDns';
  dnsLabel.append(fallbackDns, document.createTextNode('Резервный DNS Google при таймауте'));
  note('Только для импорта подписки. Google получит имя сервера, но не ссылку, ключ или ID.');

  const importButton = button('vpnImport', 'Импортировать', 'plus', () => {
    const value = input.value.trim();
    if (!/^(?:vless|https):\/\/[^\s]+$/i.test(value)) {
      input.focus();
      return notify('Нужен один ключ vless:// или HTTPS-ссылка на подписку.');
    }
    input.value = '';
    submit('vpnImport', {input: value, sendDeviceId: deviceId.checked && /^https:\/\//i.test(value), fallbackDns: fallbackDns.checked && /^https:\/\//i.test(value)});
  });
  input.onkeydown = (e) => {
    if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); importButton.click(); }
  };
  const configInput = append(el('input'));
  configInput.type = 'file';
  configInput.accept = '.json,.txt,application/json,text/plain';
  configInput.hidden = true;
  const configButton = button('vpnImportConfig', 'Импортировать JSON-файл…', 'folder-open', () => configInput.click());
  configInput.onchange = async () => {
    const file = configInput.files[0];
    configInput.value = '';
    if (!file || !vpnAllowed() || configButton.disabled || !configButton.isConnected) return;
    if (file.size > 256 * 1024) return notify('Файл конфигурации слишком большой.');
    let body;
    try {
      body = new TextDecoder('utf-8', {fatal:true}).decode(await file.arrayBuffer()).trim();
    } catch {
      return notify('Не удалось прочитать файл. Нужен JSON в кодировке UTF-8.');
    }
    if (!vpnAllowed() || configButton.disabled || !configButton.isConnected) return;
    if (!/^[{\[]/.test(body)) return notify('В файле должен быть JSON-профиль Xray.');
    input.value = '';
    submit('vpnImport', {input:body, sendDeviceId:false, fallbackDns:false});
  };
  button('vpnRefresh', 'Обновить подписку', 'refresh-cw', () => submit('vpnRefresh', {sendDeviceId: deviceId.checked, fallbackDns:fallbackDns.checked}));
  note('Ссылка на подписку загружается напрямую по HTTPS. Поддерживаются VLESS/TLS и VLESS/TCP/REALITY в ссылках и JSON. JSON-файл читается на этом компьютере, без отправки ID.');
  const detail = append(el('details'));
  detail.id = 'vpnExceptions';
  detail.append(el('summary', 'Домены, которые всегда открываются напрямую'));
  const desc = el('label', 'По одному домену в строке, без адресов страниц.');
  desc.htmlFor = 'vpnDomains';
  const domains = el('textarea');
  domains.id = 'vpnDomains';
  domains.rows = 3;
  domains.maxLength = 8192;
  domains.placeholder = 'example.org';
  domains.spellcheck = false;
  domains.autocomplete = 'off';
  detail.append(desc, domains);
  note('Российские домены здесь: .ru и .рф. Страна сервера не учитывается. Исключения идут напрямую при любом маршруте.');
  const core = note('');
  core.id = 'vpnCore';
  button('vpnChooseCore', 'Выбрать файл Xray…', 'folder-open', () => submit('vpnChooseCore'));
  note('При смене соединения вкладки открываются заново. Сначала сохраните текст, введённый на сайтах.');
  const connect = button('vpnConnect', 'Подключить', 'play', () => {
    const selected = locations.querySelector('input:checked');
    if (!selected || selected.disabled) return;
    const index = Number(selected.value);
    if (!Number.isInteger(index) || index < 0 ||
        !Object.hasOwn(vpnRoutes, route.value)) return;
    const directDomains = domains.value.split(/[,;\s]+/u).filter(Boolean);
    submit('vpnConnect', {index, route: route.value, directDomains});
  });
  connect.classList.add('primary');
  const disconnect = button('vpnDisconnect', 'Отключить', 'pause', () => submit('vpnDisconnect'));
  disconnect.title = 'Отключить и вернуться к обычной сети';
  controls.append(connect, disconnect);
  note('Если туннель оборвётся, защищённые страницы не должны переключаться на прямое соединение. Чтобы вернуться к обычной сети, отключите VPN.');
  const forget = button('vpnForget', 'Забыть профиль и подписку', 'trash-2', () => {
    if (!forget.dataset.confirm) {
      forget.dataset.confirm = '1';
      forget.querySelector('span').textContent = 'Подтвердить удаление профиля и подписки';
      return;
    }
    delete forget.dataset.confirm;
    forget.querySelector('span').textContent = 'Забыть профиль и подписку';
    submit('vpnForget');
  });
  send('vpnStatus', null, 0);
}

// The broker returns fixed messages. Map known failures to actionable advice;
// never print unfamiliar strings from a URL, a provider, or a failed process.
function vpnMessage(error) {
  if (!error) return '';
  const known = [
    'Неподдерживаемые локации пропущены.', 'Ссылка отсутствует или слишком длинная.',
    'Файл конфигурации слишком большой.',
    'Выберите xray.exe из официальной сборки Xray.', 'Сначала отключите текущее подключение.',
    'Подключение отключено: обнаружено переопределение настроек WebView2.',
    'Локация больше недоступна.', 'Завершите или отмените загрузки перед сменой маршрута.',
    'Дождитесь загрузки подписки.',
    'Провайдер запросил идентификатор устройства (HWID). Включите отправку ID и повторите импорт.',
    'Провайдер не выдал серверы после отправки ID Vertune. Проверьте лимит устройств или уточните требования провайдера.',
    'Не удалось сохранить ID Vertune. Запрос не отправлен.', 'Достигнут предел сохранённых ID Vertune.',
    'Не удалось подготовить идентификатор Vertune.',
    'ID можно отправить только серверу подписки по HTTPS.', 'Встроенное ядро Xray повреждено или заменено. Распакуйте пакет Vertune заново.', 'Xray остановился. Сайты не переключены на прямое соединение.',
    'Хранилище недоступно. Изменения действуют до закрытия браузера.',
    'Не удалось сохранить данные VLESS. Изменения действуют до закрытия браузера.',
    'Не удалось открыть хранилище VLESS. Можно удалить сохранённые данные.',
    'Не удалось удалить сохранённые данные VLESS.', 'Нужна обычная HTTPS-ссылка на подписку.',
    'Адрес подписки должен быть доступным публичным HTTPS-сервером.',
    'Сервер не отдал подписку. Проверьте ссылку и доступ.', 'Ответ подписки слишком большой.',
    '[SUB-401] Сервер запросил авторизацию. Проверьте доступ к подписке.',
    '[SUB-403] Сервер отказал в доступе. Проверьте подписку или регистрацию устройства.',
    '[SUB-404] Сервер не нашёл эту подписку.',
    '[SUB-410] Сервер сообщил, что подписка удалена.',
    '[SUB-429] Сервер просит подождать перед повторным запросом.',
    '[SUB-5XX] Ошибка на сервере подписки.',
    '[SUB-ADDRESS] DNS не вернул подходящий публичный адрес. Запрос не отправлен.',
    '[SUB-BODY] Сервер прервал передачу списка локаций.',
    '[SUB-CLIENT] Не удалось запустить HTTPS-клиент. Запрос не отправлен.',
    '[SUB-CONNECT] Не удалось установить HTTPS-соединение с сервером подписки.',
    '[SUB-DNS-TIMEOUT] DNS не ответил вовремя. Запрос не отправлен.',
    '[SUB-DOH] Резервный DNS Google не дал адрес. Запрос подписки не отправлен.',
    '[SUB-DNS] Windows не смогла определить адрес сервера подписки. Запрос не отправлен.',
    '[SUB-HTTPS] Запрос HTTPS завершился без ответа сервера.',
    '[SUB-LINKS] В списке ссылок нет поддерживаемых профилей VLESS.',
    '[SUB-JSON] В ответе JSON нет поддерживаемых профилей VLESS/TCP/REALITY.',
    '[SUB-HTTP] Сервер не выдал подписку.',
    '[SUB-REDIRECT] Сервер перенаправил запрос. Vertune не пересылает ID на другой адрес.',
    '[SUB-TIMEOUT] Сервер не ответил по HTTPS вовремя.',
  ];
  if (known.includes(error)) return error;
  if (typeof error !== 'string') return 'Не удалось выполнить действие.';
  if (/transport|TCP or WebSocket|certificate-verified|unsupported/i.test(error))
    return '[SUB-PROTOCOL] Этот профиль не поддерживается. Нужен VLESS с проверяемым TLS либо VLESS/TCP/REALITY с поддерживаемыми параметрами.';
  if (/import limit|no servers|VLESS link|malformed|subscription/i.test(error))
    return '[SUB-FORMAT] Не удалось прочитать список локаций. Проверьте формат и размер подписки.';
  if (/exception|direct-routing|исключени/i.test(error))
    return 'Проверьте исключения: до 40 доменов, без адресов страниц и IP.';
  if (error === 'Could not safely bind Xray to the Vertune process.')
    return 'Windows не разрешила привязать Xray к Vertune. VPN не запущен.';
  if (/xray|core|proxy listener|proxy port/i.test(error))
    return 'Не удалось запустить Xray. Проверьте выбранный xray.exe из официального дистрибутива.';
  return 'Не удалось выполнить действие. Проверьте ссылку, маршрут и файл Xray.';
}

function vpnPlace(label) {
  const match = /^(\p{Regional_Indicator}{2})\s*/u.exec(label);
  if (!match || match[0].length === label.length) return {name:label, country:''};
  const country = Array.from(match[1], c => String.fromCharCode(c.codePointAt(0) - 0x1f1e6 + 65)).join('');
  return {name:label.slice(match[0].length), country};
}

function vpnDuration(seconds) {
  const padded = v => String(v).padStart(2, '0');
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60].map(padded).join(':');
}

function updateVpnPanel(v) {
  const phase = $('vpnPhase');
  if (!phase || !v || !Object.hasOwn(vpnPhases, v.phase) || !Array.isArray(v.locations)) return;
  const locations = $('vpnLocation'), route = $('vpnRoute'), domains = $('vpnDomains');
  const busy = ['loading', 'connecting'].includes(v.phase);
  const lock = busy || ['active', 'blocked'].includes(v.phase);
  const cancellable = ['connecting', 'active', 'blocked'].includes(v.phase);
  // Only short, printable labels are expected. Never echo URI-like data, UUIDs,
  // query fragments, or an arbitrary native error (which might contain a key).
  const labels = v.locations.slice(0, 512).map((item, i) => {
    const name = typeof item?.label === 'string' ? item.label.trim() : '';
    return !name || name.length > 100 || /[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069:/@?#=\\<>]|[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}/i.test(name)
      ? 'Локация ' + (i + 1) : name;
  });
  const selected = Number.isInteger(v.selected) && v.selected >= 0 && v.selected < labels.length ? v.selected : 0;
  const listKey = JSON.stringify(labels);
  if (locations.dataset.list !== listKey) {
    locations.dataset.list = listKey;
    delete locations.dataset.selected;
    locations.replaceChildren();
    labels.forEach((text, i) => {
      const row = el('label');
      row.className = 'vpn-location-card';
      const radio = el('input');
      radio.type = 'radio';
      radio.name = 'vpn-location';
      radio.value = String(i);
      radio.setAttribute('aria-label', text);
      const place = vpnPlace(text);
      const tile = el('span', place.country);
      tile.className = 'vpn-location-tile';
      tile.setAttribute('aria-hidden', 'true');
      if (!place.country) icon(tile, 'globe');
      const name = el('span', place.name);
      name.className = 'vpn-location-name';
      row.append(tile, name, radio);
      locations.append(row);
    });
  }
  locations.hidden = !labels.length;
  $('vpnLocationEmpty').hidden = !!labels.length;
  const radios = Array.from(locations.querySelectorAll('input'));
  if (locations.dataset.selected !== String(selected)) {
    locations.dataset.selected = String(selected);
    if (radios[selected]) radios[selected].checked = true;
  }
  radios.forEach((radio, i) => {
    radio.disabled = busy;
    radio.parentElement.classList.toggle('is-active', v.phase === 'active' && i === selected);
  });
  // A status tick must not overwrite edits that haven't been applied yet.
  const nativeRoute = Object.hasOwn(vpnRoutes, v.route) ? v.route : 'allTunnel';
  if (route.dataset.snapshot !== nativeRoute) { route.value = route.dataset.snapshot = nativeRoute; }
  const exceptions = (Array.isArray(v.directDomains) ? v.directDomains : [])
    .filter(x => typeof x === 'string' && /^[\p{L}\p{M}\p{N}.-]{1,253}$/u.test(x)).slice(0, 256).join('\n');
  if (domains.dataset.snapshot !== exceptions) { domains.value = domains.dataset.snapshot = exceptions; }
  const status = 'VPN: ' + vpnPhases[v.phase];
  if (phase.textContent !== status) phase.textContent = status;
  phase.dataset.phase = v.phase;
  const active = v.phase === 'active';
  $('vpnActiveScope').hidden = !active;
  const activeLocation = $('vpnActiveLocation');
  activeLocation.hidden = !active || !labels[selected];
  if (!activeLocation.hidden) {
    const name = 'Локация: ' + vpnPlace(labels[selected]).name;
    if (activeLocation.textContent !== name) activeLocation.textContent = name;
  } else if (activeLocation.textContent) activeLocation.textContent = '';
  const elapsed = $('vpnElapsed');
  elapsed.hidden = !(active && Number.isSafeInteger(v.connectedSeconds) && v.connectedSeconds >= 0);
  const duration = elapsed.hidden ? '' : vpnDuration(v.connectedSeconds);
  if (elapsed.textContent !== duration) elapsed.textContent = duration;
  if (!elapsed.hidden) elapsed.dateTime = 'PT' + v.connectedSeconds + 'S';
  else elapsed.removeAttribute('datetime');
  const err = $('vpnError');
  err.hidden = !v.error;
  // The host may report a safe short code or message; unknown values are never interpolated.
  const message = vpnMessage(v.error);
  const lastId = $('vpnLastId');
  lastId.hidden = !v.error || typeof v.lastIdRequested !== 'boolean';
  lastId.textContent = v.lastIdRequested === true
    ? 'Последняя попытка: отправка ID была выбрана.'
    : 'Последняя попытка: отправка ID не была выбрана.';
  if (err.textContent !== message) err.textContent = message;
  const bundledCore = typeof v.bundledCore === 'string' && /^\d{1,4}\.\d{1,4}\.\d{1,4}$/.test(v.bundledCore)
    ? v.bundledCore : '';
  $('vpnCore').textContent = bundledCore ? 'Xray-core ' + bundledCore + ' в комплекте'
    : v.coreReady ? 'Xray: файл выбран' : 'Для подключения выберите доверенный файл xray.exe.';
  $('vpnChooseCore').hidden = !!bundledCore;
  $('vpnInput').disabled = $('vpnDeviceId').disabled = $('vpnFallbackDns').disabled = lock;
  $('vpnImport').disabled = $('vpnImportConfig').disabled = $('vpnChooseCore').disabled = lock;
  $('vpnRefresh').disabled = lock || !v.hasSubscription;
  route.disabled = domains.disabled = busy;
  $('vpnConnect').disabled = busy || !labels.length || !v.coreReady;
  const connect = $('vpnConnect');
  const connectLabel = active ? 'Сменить локацию' : 'Подключить';
  if (connect.lastElementChild.textContent !== connectLabel) connect.lastElementChild.textContent = connectLabel;
  connect.setAttribute('aria-label', active ? 'Переключить локацию или маршрут' : connectLabel);
  connect.title = active ? 'Применить выбранную локацию или маршрут' : connectLabel;
  $('vpnDisconnect').disabled = !cancellable;
  $('vpnForget').disabled = lock || (!labels.length && !v.hasSubscription && !v.coreReady && !v.error);
}

function renderFeature(key) {
  const f = {
    privacy,
    vpn: vpnPanel,
    memory,
    extensions: extensionPanel,
    downloads: downloadsPanel,
    share: sharingPanel,
    tab: () => tabMenu(targetTab),
  }[key];
  if (f) {
    f();
    return true;
  }
  return false;
}
function handleEvent(key, id, v, extra) {
  switch (key) {
    case 'vpnResetTabs': {
      if (id !== 0 || !ready || mode.private || mode.safe || typeof v?.reload !== 'boolean') break;
      // The native host already destroyed page views. Keep tab URLs/titles but
      // don't send close or recreate background pages on the old connection.
      live.clear(); sleeping.clear(); loading.clear(); tabAudio.clear();
      sleepPending.clear(); lastUsed.clear(); splitId = 0;
      const t = current();
      if (!t) break;
      failedTabs.delete(t.id);
      vpnPausedTab = !v.reload && t.url ? t.id : 0;
      if (v.reload) {
        live.add(t.id);
        send('show', t.url, t.id);
      } else {
        const message = v.blocked === true ? 'Туннель недоступен. Прямое подключение не включено.'
          : 'VPN отключён. Если открыть или обновить вкладку, она загрузится через обычную сеть.';
        $('vpnPausedHint').textContent = message;
        notify(message);
      }
      sync();
      break;
    }
    case 'vpnStatus':
      if (id === 0 && !mode.private && !mode.safe && v && Object.hasOwn(vpnPhases, v.phase)) {
        const rail = $('vpnRail');
        rail.dataset.phase = v.phase;
        rail.title = 'VPN браузера · ' + vpnPhases[v.phase];
        if (panel === 'vpn') updateVpnPanel(v);
      }
      break;
    case 'cosmeticRules': case 'cosmeticPreviewed': case 'cosmeticCandidate': case 'cosmeticCancelled': case 'cosmeticError':
      receiveCosmetic(key, id, v, extra);
      break;
    case 'shortcut':
      if (v === 65 && extra) openToolbarPanel('tabs');
      else if (v === 70 && extra) toggleFocusMode();
      else if (v === 9) cycle(extra ? -1 : 1);
      else if (v === 84 && extra) reopen();
      else if (v === 78 && extra) send('incognito');
      else shortcut('Key' + String.fromCharCode(v));
      break;
    case 'memory':
      if ($('ram')) $('ram').textContent = bytes(v.bytes) + ' · ' + v.processes + ' проц.';
      break;
    case 'blockingStats':
      if (panel !== 'privacy' || id !== state.active || extra !== blockedStatsSerial) break;
      if ($('blockedCount') && Number.isSafeInteger(v?.network))
        $('blockedCount').textContent = networkStat + ' · ' + v.network;
      if ($('automaticCount'))
        $('automaticCount').textContent = automaticStat + ' · ' +
          (Number.isSafeInteger(v?.automatic) ? v.automatic : 'нет данных');
      break;
    case 'tabAudio': {
      if (!state.tabs.some(t => t.id === id)) break;
      const previous = tabAudio.get(id);
      const next = typeof v === 'boolean' ? v : null;
      if (previous === next) break;
      tabAudio.set(id, next);
      // A quiet gap between tracks should not immediately suspend a tab.
      if (previous === true && next === false) lastUsed.set(id, Date.now());
      drawTabs();
      if (panel === 'memory') render();
      break;
    }
    case 'woke':
      if (sleeping.delete(id)) {
        drawTabs();
        if (panel === 'memory') render();
      }
      break;
    case 'sleeping': {
      const request = sleepPending.get(id);
      if (!request || request.serial !== extra) break;
      sleepPending.delete(id);
      if (v === true && id !== state.active && id !== splitId) sleeping.add(id);
      else if (request.manual && typeof v === 'string' && v !== 'stale') {
        notify(v === 'audio' ? 'В этой вкладке воспроизводится звук.'
          : v === 'site' ? 'Для этого сайта сон отключён.'
          : 'WebView2 не смог безопасно приостановить вкладку.');
      }
      drawTabs();
      if (panel === 'memory') render();
      break;
    }
    case 'downloadStarted':
      // Built-in WebView chrome is suppressed; reflect start in our own toolbar.
      send('downloadList');
      break;
    case 'jobs':
      if (Array.isArray(v)) {
        updateDownloadBadge(v);
        drawJobs(v);
      }
      break;
    case 'tint':colors.set(id,v);tint();break;
    case 'refreshJobs': {
      const wasRunning = running.delete(extra);
      if(v){state.pending=state.pending.filter(x=>x.key!==v);save()}
      if (wasRunning || v) drawResumableDownloads();
      send('downloadList');
      if (panel !== 'downloads') notify('Проверьте результат в загрузках');
      break;
    }
    case 'extensions':
      installed = v;
      drawExtensions();
      break;
    case 'manifest':
      manifest = v;
      if (panel === 'extensions') render();
      break;
    case 'extChange':
      notify(v ? 'Изменения применены' : 'WebView2 отклонил изменение');
      if (panel === 'extensions') render();
      break;
    case 'shared':
      sharing = false;
      if (v) applyShared(v);
      if (!v || panel === 'share') notify(v ? 'Синхронизация завершена' : extra);
      if (panel === 'share') render();
      break;
    default:
      return false;
  }
  return true;
}
let panelTimer;
function setPanelPolling() {
  setDownloadBadgePolling();
  clearInterval(panelTimer);
  const query = { downloads: 'downloadList', memory: 'memory' }[panel];
  if (document.hidden) return;
  if (panel === 'vpn' && !mode.private && !mode.safe) panelTimer = setInterval(() => send('vpnStatus', null, 0), 1000);
  else if (panel === 'privacy') panelTimer = setInterval(requestBlockingStats, 1200);
  else if (query) panelTimer = setInterval(() => send(query), 1200);
}
document.addEventListener('visibilitychange', setPanelPolling);
setInterval(autoSleep, 30000);
function autoSync() {
  if (
    !ready ||
    sharing ||
    mode.private ||
    mode.safe ||
    !state.autoSync ||
    !state.dir ||
    panel === 'share'
  )
    return;
  track();
  sharing = true;
  send('share', { dir: state.dir, data: state.records });
}
setInterval(autoSync, 300000);
let splitId=0;
const colors=new Map(),running=new Set();
function resumeJob(t){
 running.add(t.key);save();send('save',state);
 window.ipc.postMessage(JSON.stringify(['fetch',state.active,t.url,t.key]))
}
function tint(){
 const c=colors.get(state.active)||'';
 document.body.style.setProperty('--site',state.adaptive&&/^#[a-f0-9]{6}$/i.test(c)?c:'#2c2c2f')
}
function setLeftSidebar(on) {
  state.leftSidebar = on;
  showLeftSidebar();
  save();
}
function showLeftSidebar() {
  const sidebar = $('leftSidebar');
  const restore = $('showLeftSidebar');
  const collapse = $('hideLeftSidebar');
  const focus = document.activeElement;
  const on = state.leftSidebar !== false;
  sidebar.hidden = !on;
  restore.hidden = on;
  restore.setAttribute('aria-expanded', String(on));
  collapse.setAttribute('aria-expanded', String(on));
  if (!on && sidebar.contains(focus)) restore.focus({ preventScroll: true });
  if (on && focus === restore) collapse.focus({ preventScroll: true });
  document.body.classList.toggle('sidebar-hidden', !on);
  send('leftSidebar', on);
}
$('showLeftSidebar').onclick = () => setLeftSidebar(true);
$('hideLeftSidebar').onclick = () => setLeftSidebar(false);
function setFocusMode(on) {
  const wasFocused = focusTabs;
  const focused = document.activeElement;
  focusTabs = on;
  document.body.classList.toggle('focus-mode', on);
  $('strip').hidden = on;
  for (const id of ['tabControlLabel', 'focusCaption', 'leaveFocus']) $(id).hidden = !on;
  $('focusModeSwitch')?.setAttribute('aria-checked', String(on));
  // Restore the previous orientation when leaving Focus, including the native page inset.
  axis();
  if (wasFocused && !on)
    $('strip').querySelector('.selected')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  if ((on && $('strip').contains(focused)) || (!on && focused === $('leaveFocus'))) {
    $('tabs').focus({ preventScroll: true });
  }
}
function toggleFocusMode() {
  hide();
  setFocusMode(!focusTabs);
  $('tabs').focus({ preventScroll: true });
}
$('leaveFocus').onclick = toggleFocusMode;
function axis() {
  const vertical = !!state.vertical && !focusTabs;
  document.body.classList.toggle('vertical', vertical);
  $('strip').setAttribute('aria-orientation', vertical ? 'vertical' : 'horizontal');
  send('vertical', vertical);
}
send('ready');
