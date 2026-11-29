'use strict';

/* نت‌ساپ کلاس — dashboard client.
   All device-supplied strings are inserted as text nodes (never as HTML), so a
   compromised or renamed agent cannot inject markup into the teacher console. */

const state = {
  snapshot: null,
  devices: new Map(),
  selected: null,
  checked: new Set(),
  filter: 'all',
  search: '',
  theme: localStorage.getItem('netsupp-theme') || 'dark',
  watchTimer: null,
};

const $ = (selector) => document.querySelector(selector);
const fa = (value) => String(value ?? '').replace(/[0-9]/g, (d) => '۰۱۲۳۴۵۶۷۸۹'[d]);

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null) continue;
    if (key === 'class') node.className = value;
    else if (key === 'dataset') Object.assign(node.dataset, value);
    else if (key === 'text') node.textContent = value;
    else if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value);
  }
  for (const child of children.flat()) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return node;
}

function toast(level, text) {
  const node = el('div', { class: `toast ${level}`, text });
  $('#toasts').append(node);
  setTimeout(() => node.remove(), level === 'error' ? 7000 : 4200);
}

async function api(path, body, method = 'POST') {
  const response = await fetch(path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const data = await response.json().catch(() => ({}));
  if (!response.ok) {
    toast('error', data.error || 'خطای نامشخص رخ داد');
    throw new Error(data.error || 'request failed');
  }
  return data;
}

/* ------------------------------------------------------------------ */
/* rendering                                                           */
/* ------------------------------------------------------------------ */

const PRESENCE_CLASS = {
  online: 'online',
  offline: 'offline',
  pending: 'pending',
  unauthorized: 'unauthorized',
  incompatible: 'incompatible',
};

function barClass(percent) {
  if (percent >= 85) return 'bar danger';
  if (percent >= 60) return 'bar warn';
  return 'bar';
}

function deviceCard(device) {
  const offline = !device.connected;
  const card = el('article', {
    class: `device-card${offline ? ' is-offline' : ''}${state.selected === device.id ? ' is-selected' : ''}`,
    dataset: { id: device.id },
    tabindex: '0',
    role: 'button',
    'aria-label': `دستگاه ${device.name}`,
  });

  const thumb = el('div', { class: 'thumb' });
  const pick = el('input', {
    type: 'checkbox',
    class: 'pick',
    'aria-label': `انتخاب ${device.name}`,
    title: 'انتخاب برای اقدام گروهی',
  });
  pick.checked = state.checked.has(device.id);
  pick.addEventListener('click', (event) => event.stopPropagation());
  pick.addEventListener('change', () => {
    if (pick.checked) state.checked.add(device.id);
    else state.checked.delete(device.id);
    renderTargets();
  });
  thumb.append(pick);
  if (device.thumbnail_version > 0 && device.watching) {
    thumb.append(
      el('img', {
        src: `/api/device/${device.id}/thumbnail?v=${device.thumbnail_version}`,
        alt: `پیش‌نمایش ${device.name}`,
        loading: 'lazy',
      }),
      el('span', { class: 'live', text: 'زنده' }),
    );
  } else {
    thumb.append(
      el('div', {
        class: 'placeholder',
        text: device.authorized ? 'در انتظار تصویر…' : 'برای پایش، دستگاه را تأیید کنید',
      }),
    );
  }

  const cpu = device.cpu_percent ?? 0;
  const mem = device.memory_percent ?? 0;

  const body = el(
    'div',
    { class: 'card-body' },
    el(
      'div',
      { class: 'card-title' },
      el('h3', { text: device.name }),
      el('span', { class: `status ${PRESENCE_CLASS[device.presence] || 'offline'}` }, el('i', { class: 'dot' }), device.presence_fa),
    ),
    el('div', { class: 'card-student', text: device.student || device.user || '—' }),
    el(
      'div',
      { class: 'card-meta' },
      el('span', { class: 'ltr', text: device.ip || '—' }),
      el('span', { text: device.os || '—' }),
    ),
    el(
      'div',
      { class: 'gauges' },
      el('div', { class: 'gauge' }, el('span', { text: 'پردازنده' }), el('div', { class: barClass(cpu) }, el('i', { style: `width:${Math.min(cpu, 100)}%` })), el('span', { text: device.cpu_fa })),
      el('div', { class: 'gauge' }, el('span', { text: 'حافظه' }), el('div', { class: barClass(mem) }, el('i', { style: `width:${Math.min(mem, 100)}%` })), el('span', { text: device.memory_percent_fa })),
    ),
  );

  const footer = el(
    'div',
    { class: 'card-footer' },
    el('span', { class: 'muted small', text: device.last_seen_fa }),
    el(
      'div',
      { class: 'card-actions' },
      device.authorized
        ? el('button', { class: 'btn btn-sm', text: 'پایش', onclick: (event) => { event.stopPropagation(); openDetail(device.id); } })
        : el('button', { class: 'btn btn-sm btn-primary', text: 'تأیید', onclick: (event) => { event.stopPropagation(); setAuthorized(device.id, true); } }),
    ),
  );

  card.append(thumb, body, footer);
  card.addEventListener('click', () => openDetail(device.id));
  card.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      openDetail(device.id);
    }
  });
  return card;
}

function visibleDevices() {
  const term = state.search.trim().toLowerCase();
  return [...state.devices.values()]
    .filter((device) => {
      if (state.filter === 'online' && device.presence !== 'online') return false;
      if (state.filter === 'offline' && device.presence !== 'offline') return false;
      if (state.filter === 'pending' && device.presence !== 'pending') return false;
      if (!term) return true;
      return [device.name, device.student, device.user, device.ip, device.os]
        .filter(Boolean)
        .some((value) => value.toLowerCase().includes(term));
    })
    .sort((a, b) => Number(b.connected) - Number(a.connected) || a.name.localeCompare(b.name, 'fa'));
}

function renderGrid() {
  const grid = $('#device-grid');
  const devices = visibleDevices();
  grid.replaceChildren(...devices.map(deviceCard));
  const empty = $('#empty-state');
  empty.hidden = devices.length > 0;
  grid.hidden = devices.length === 0;
  if (state.snapshot) {
    $('#empty-code').textContent = state.snapshot.enrollment_code || '—';
  }
}

function renderStats(snapshot) {
  const items = [
    { label: 'کل دستگاه‌ها', value: snapshot.stats.total, cls: '' },
    { label: 'متصل', value: snapshot.stats.online, cls: 'accent' },
    { label: 'قطع', value: snapshot.stats.offline, cls: '' },
    { label: 'در انتظار تأیید', value: snapshot.stats.pending, cls: 'warn' },
    { label: 'نشست‌های فعال', value: snapshot.stats.connected, cls: '' },
    { label: 'در حال پایش', value: snapshot.stats.watching, cls: 'accent' },
  ];
  $('#stats').replaceChildren(
    ...items.map((item) =>
      el('div', { class: `stat ${item.cls}` }, el('span', { class: 'value', text: fa(item.value) }), el('span', { class: 'label', text: item.label })),
    ),
  );
}

function renderTable() {
  const tbody = $('#device-table tbody');
  const rows = visibleDevices().map((device) =>
    el(
      'tr',
      { class: state.selected === device.id ? 'is-selected' : '' },
      el(
        'td',
        { class: 'check' },
        (() => {
          const box = el('input', { type: 'checkbox', 'aria-label': `انتخاب ${device.name}` });
          box.checked = state.checked.has(device.id);
          box.addEventListener('change', () => {
            if (box.checked) state.checked.add(device.id);
            else state.checked.delete(device.id);
            renderTargets();
          });
          return box;
        })(),
      ),
      el('td', {}, el('button', { class: 'link-btn', text: device.name, onclick: () => openDetail(device.id) })),
      el('td', { text: device.student || '—' }),
      el('td', { class: 'ltr', text: device.ip || '—' }),
      el('td', { text: device.os || '—' }),
      el('td', {}, el('span', { class: `status ${PRESENCE_CLASS[device.presence] || 'offline'}` }, el('i', { class: 'dot' }), device.presence_fa)),
      el('td', { text: device.cpu_fa }),
      el('td', { text: device.memory_percent_fa }),
      el('td', { text: device.last_seen_fa }),
      el('td', {}, el('button', { class: 'btn btn-sm', text: 'جزئیات', onclick: () => openDetail(device.id) })),
    ),
  );
  tbody.replaceChildren(...rows);
  const selectAll = $('#select-all');
  const visible = visibleDevices();
  selectAll.checked = visible.length > 0 && visible.every((device) => state.checked.has(device.id));
  selectAll.indeterminate = !selectAll.checked && visible.some((device) => state.checked.has(device.id));
}

function renderAbout(snapshot) {
  const about = snapshot.about;
  const rows = [
    ['نام نرم‌افزار', about.app_name_fa],
    ['نسخه', fa(about.version)],
    ['شماره ساخت', about.build_number],
    ['معماری', about.architecture],
    ['توسعه‌دهنده نرم‌افزار', about.developer_fa],
    ['استاد راهنما', about.supervisor_fa],
    ['مؤسسه آموزشی', about.institute_fa],
    ['پروانه استفاده', about.license_fa],
    ['حق نشر', about.copyright_fa],
  ];
  $('#about-list').replaceChildren(...rows.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));

  const system = [
    ['سیستم‌عامل کنسول', snapshot.os_fa],
    ['سطح سازگاری', snapshot.profile_fa],
    ['درایور هسته', snapshot.driver_fa],
    ['سرویس عامل', snapshot.service_fa],
    ['کشف خودکار', snapshot.network.discovery_enabled ? 'فعال' : 'غیرفعال'],
    ['پورت کشف', fa(snapshot.network.discovery_port)],
    ['پورت نشست عامل', fa(snapshot.network.session_port)],
    ['پورت کنسول', fa(snapshot.network.http_port)],
    ['نشانی‌های محلی', snapshot.network.interfaces.join('، ') || '—'],
    ['مدت اجرا', snapshot.started_fa],
  ];
  $('#system-list').replaceChildren(...system.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));
  $('#compat-note').textContent = about.compatibility_note_fa;
  $('#app-version').textContent = `نسخه ${fa(about.version)}`;
  $('#build-number').textContent = `ساخت ${about.build_number}`;
}

function renderClassrooms(snapshot) {
  const list = $('#classroom-list');
  const classrooms = snapshot.classrooms || [];
  if (!classrooms.length) {
    list.replaceChildren(el('li', { class: 'muted', text: 'هنوز کلاسی تعریف نشده است.' }));
  } else {
    list.replaceChildren(
      ...classrooms.map((room) =>
        el(
          'li',
          {},
          el('div', {}, el('strong', { text: room.name }), el('div', { class: 'meta', text: `${fa(room.devices)} دستگاه${room.description ? ' — ' + room.description : ''}` })),
          el('button', { class: 'btn btn-sm btn-danger', text: 'حذف', onclick: () => removeClassroom(room.id) }),
        ),
      ),
    );
  }

  const select = $('#classroom-select');
  const current = state.selected ? state.devices.get(state.selected)?.classroom_id : null;
  select.replaceChildren(
    el('option', { value: '', text: 'بدون کلاس' }),
    ...classrooms.map((room) => el('option', { value: String(room.id), text: room.name, selected: room.id === current ? 'selected' : undefined })),
  );
}

function renderDetail() {
  const detail = $('#detail');
  if (!state.selected) {
    detail.hidden = true;
    return;
  }
  const device = state.devices.get(state.selected);
  if (!device) {
    state.selected = null;
    detail.hidden = true;
    return;
  }
  detail.hidden = false;
  $('#detail-name').textContent = device.name;
  $('#detail-sub').textContent = [device.student, device.ip].filter(Boolean).join(' • ') || '—';

  const image = $('#detail-image');
  const placeholder = $('#preview-placeholder');
  if (device.thumbnail_version > 0 && device.watching) {
    image.hidden = false;
    placeholder.hidden = true;
    image.src = `/api/device/${device.id}/thumbnail?v=${device.thumbnail_version}`;
  } else {
    image.hidden = true;
    placeholder.hidden = false;
    placeholder.textContent = device.authorized ? 'برای نمایش تصویر، دکمه «پایش زنده» را بزنید' : 'این دستگاه هنوز تأیید نشده است';
  }

  const rows = [
    ['وضعیت', device.presence_fa],
    ['نشانی شبکه', `${device.ip || '—'}:${device.port}`],
    ['کاربر فعال', device.user],
    ['سیستم‌عامل', device.os],
    ['معماری', device.arch],
    ['سطح سازگاری', device.profile_fa],
    ['پردازنده', device.cpu_fa],
    ['حافظه', device.memory_fa],
    ['رزولوشن', device.screen || '—'],
    ['زمان روشن بودن', device.uptime_fa || '—'],
    ['نسخه عامل', device.agent_version || '—'],
    ['درایور هسته', device.driver_loaded ? 'بارگذاری شده' : 'بارگذاری نشده'],
    ['آخرین فعالیت', device.last_seen_fa],
    ['آخرین فرمان', device.last_command || '—'],
  ];
  $('#detail-list').replaceChildren(...rows.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));

  $('#approve-btn').textContent = device.authorized ? 'لغو تأیید' : 'تأیید دستگاه';
  $('#block-btn').textContent = device.blocked ? 'رفع مسدودی' : 'مسدود کردن';
  $('#rename-input').value = device.name;
  $('#student-input').value = device.student || '';

  const select = $('#classroom-select');
  select.value = device.classroom_id ? String(device.classroom_id) : '';

  for (const button of document.querySelectorAll('.detail-actions .btn[data-action]')) {
    const action = button.dataset.action;
    if (['message', 'lock', 'inventory', 'shutdown', 'restart', 'logoff', 'watch', 'overlay', 'overlay_off', 'mute', 'unmute'].includes(action)) {
      button.disabled = !device.authorized || !device.connected;
    }
  }
}

function renderAll() {
  if (!state.snapshot) return;
  renderStats(state.snapshot);
  renderGrid();
  renderTable();
  renderAbout(state.snapshot);
  renderClassrooms(state.snapshot);
  renderDetail();
  const code = state.snapshot.enrollment_code || 'غیرفعال';
  $('#enroll-code').textContent = code;
  $('#enroll-code-top').textContent = code;
  $('#empty-code').textContent = code;
  $('#discovery-pill').className = `pill ${state.snapshot.network.discovery_enabled ? 'is-on' : 'is-off'}`;
  $('#discovery-text').textContent = state.snapshot.network.discovery_enabled ? 'کشف خودکار فعال' : 'کشف خودکار غیرفعال';
  $('#clock-date').textContent = state.snapshot.now_fa;
  renderBroadcast(state.snapshot.broadcast);
  renderTargets();
  const autoPill = $('#auto-pill');
  if (autoPill) autoPill.hidden = !state.snapshot.auto_accept;
}

function renderBroadcast(broadcast) {
  if (!broadcast) return;
  const button = $('#broadcast-toggle');
  const pill = $('#broadcast-pill');
  const active = Boolean(broadcast.active);
  button.textContent = active ? 'پایان پخش' : 'پخش صفحه';
  button.classList.toggle('is-live', active);
  pill.className = `pill ${active ? 'is-on' : 'is-off'}`;
  $('#broadcast-text').textContent = active
    ? `پخش فعال — ${broadcast.viewers} دستگاه`
    : 'پخش غیرفعال';
}

async function toggleBroadcast() {
  const current = state.snapshot?.broadcast;
  const active = !(current && current.active);
  try {
    const result = await api('/api/broadcast', { active });
    if (state.snapshot) state.snapshot.broadcast = result;
    renderBroadcast(result);
    toast('success', active ? 'پخش صفحه استاد آغاز شد' : 'پخش صفحه استاد پایان یافت');
  } catch (error) {
    toast('error', `پخش صفحه ناموفق بود: ${error.message}`);
  }
}

function applySnapshot(snapshot) {
  state.snapshot = snapshot;
  state.devices = new Map(snapshot.devices.map((device) => [device.id, device]));
  for (const id of [...state.checked]) if (!state.devices.has(id)) state.checked.delete(id);
  if (state.selected && !state.devices.has(state.selected)) state.selected = null;
  renderAll();
}

function applyDevice(device) {
  state.devices.set(device.id, device);
  if (!device.authorized || !device.connected) state.checked.delete(device.id);
  const card = document.querySelector(`.device-card[data-id="${CSS.escape(device.id)}"]`);
  const shouldShow = visibleDevices().some((item) => item.id === device.id);
  if (card && shouldShow) card.replaceWith(deviceCard(device));
  else renderGrid();
  renderTable();
  if (state.selected === device.id) renderDetail();
  if (state.snapshot) {
    const devices = [...state.devices.values()];
    const stats = {
      total: devices.length,
      online: devices.filter((d) => d.presence === 'online').length,
      offline: devices.filter((d) => d.presence === 'offline').length,
      pending: devices.filter((d) => d.presence === 'pending').length,
      connected: devices.filter((d) => d.connected).length,
      watching: devices.filter((d) => d.watching).length,
    };
    state.snapshot.stats = stats;
    renderStats(state.snapshot);
  }
  renderTargets();
}

/* ------------------------------------------------------------------ */
/* actions                                                             */
/* ------------------------------------------------------------------ */

async function openDetail(id) {
  state.selected = id;
  renderGrid();
  renderTable();
  renderDetail();
  const device = state.devices.get(id);
  if (device?.authorized && device.connected) {
    await api(`/api/device/${id}/watch`, { width: 1280, fps: 6, quality: 70 }).catch(() => {});
  }
}

async function closeDetail() {
  const id = state.selected;
  state.selected = null;
  renderDetail();
  renderGrid();
  renderTable();
  if (id) {
    const device = state.devices.get(id);
    if (device?.authorized && device.connected) {
      await api(`/api/device/${id}/watch`, { width: 400, fps: 1, quality: 45 }).catch(() => {});
    }
  }
}

function confirmAction(title, text) {
  return new Promise((resolve) => {
    const dialog = $('#confirm-dialog');
    $('#confirm-title').textContent = title;
    $('#confirm-text').textContent = text;
    const handler = () => {
      dialog.close();
      resolve(dialog.returnValue === 'ok');
    };
    dialog.addEventListener('close', handler, { once: true });
    dialog.showModal();
  });
}

async function setAuthorized(id, authorized) {
  await api(`/api/device/${id}/authorize`, { authorized }).catch(() => {});
}

async function runCommand(command, extra = {}) {
  const id = state.selected;
  if (!id) return;
  const device = state.devices.get(id);
  const labels = {
    overlay: ['قفل کلاس', 'صفحه این دستگاه با یک پوشش تمام‌صفحه پوشانده می‌شود. ادامه می‌دهید؟'],
    lock: ['قفل صفحه', 'صفحه این دستگاه قفل می‌شود. ادامه می‌دهید؟'],
    shutdown: ['خاموش کردن دستگاه', 'این رایانه خاموش می‌شود و کار دانش‌آموز از دست می‌رود. ادامه می‌دهید؟'],
    restart: ['راه‌اندازی مجدد', 'این رایانه راه‌اندازی مجدد می‌شود. ادامه می‌دهید؟'],
    logoff: ['خروج کاربر', 'کاربر از سیستم خارج می‌شود. ادامه می‌دهید؟'],
  };
  if (labels[command]) {
    const [title, text] = labels[command];
    const ok = await confirmAction(title, `${device?.name || ''} — ${text}`);
    if (!ok) return;
  }
  await api(`/api/device/${id}/command`, { command, ...extra }).catch(() => {});
}

/* ------------------------------------------------------------------ */
/* classroom-wide actions                                              */
/* ------------------------------------------------------------------ */

function groupTargets() {
  const checked = [...state.checked].filter((id) => {
    const device = state.devices.get(id);
    return device && device.authorized && device.connected;
  });
  if (checked.length) return checked;
  return [...state.devices.values()]
    .filter((device) => device.authorized && device.connected)
    .map((device) => device.id);
}

function renderTargets() {
  const label = $('#class-targets');
  if (!label) return;
  const checked = groupTargets().length;
  const total = [...state.devices.values()].filter((device) => device.authorized && device.connected).length;
  label.textContent = state.checked.size
    ? `انتخاب‌شده: ${fa(checked)} دستگاه`
    : `همه دستگاه‌های متصل (${fa(total)})`;
}

async function groupCommand(command, extra = {}, confirmInfo = null) {
  const ids = groupTargets();
  if (!ids.length) {
    toast('warning', 'هیچ دستگاه متصل و مجازی وجود ندارد');
    return;
  }
  if (confirmInfo) {
    const ok = await confirmAction(confirmInfo[0], `${confirmInfo[1]}\n\nدستگاه‌ها: ${fa(ids.length)}`);
    if (!ok) return;
  }
  try {
    const result = await api('/api/group/command', { ids, command, ...extra });
    toast(
      result.failed ? 'warning' : 'success',
      `فرمان برای ${fa(result.sent)} دستگاه ارسال شد${result.failed ? `، ${fa(result.failed)} دستگاه ناموفق` : ''}`,
    );
  } catch (error) {
    toast('error', `اجرای گروهی ناموفق بود: ${error.message}`);
  }
}

async function watchAll() {
  const ids = groupTargets();
  if (!ids.length) {
    toast('warning', 'هیچ دستگاه متصل و مجازی وجود ندارد');
    return;
  }
  for (const id of ids) {
    await api(`/api/device/${id}/watch`, { width: 400, fps: 1, quality: 45 }).catch(() => {});
  }
  toast('success', `درخواست پایش برای ${fa(ids.length)} دستگاه ارسال شد`);
}

async function removeClassroom(id) {
  const ok = await confirmAction('حذف کلاس', 'این کلاس حذف می‌شود و دستگاه‌های آن بدون کلاس می‌مانند. ادامه می‌دهید؟');
  if (!ok) return;
  await api(`/api/classrooms/${id}`, undefined, 'DELETE').catch(() => {});
}

function showMessageDialog() {
  if (!state.selected) return;
  $('#message-text').value = '';
  $('#message-dialog').showModal();
}

/* ------------------------------------------------------------------ */
/* wiring                                                              */
/* ------------------------------------------------------------------ */

function setTheme(theme) {
  state.theme = theme;
  document.documentElement.dataset.theme = theme;
  localStorage.setItem('netsupp-theme', theme);
}

function updateClock() {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  $('#clock-time').textContent = fa(`${hh}:${mm}`);
}

function switchView(view) {
  for (const button of document.querySelectorAll('.nav-item')) {
    button.classList.toggle('is-active', button.dataset.view === view);
  }
  const titles = {
    dashboard: ['داشبورد', 'وضعیت زنده رایانه‌های کلاس'],
    devices: ['دستگاه‌ها', 'نمای جدولی همه دستگاه‌های شناسایی‌شده'],
    classrooms: ['کلاس‌ها', 'گروه‌بندی دستگاه‌ها برای هر درس'],
    events: ['رویدادها', 'گزارش تغییرناپذیر اقدامات مدیریتی'],
    about: ['درباره', 'شناسنامه نرم‌افزار و وضعیت سامانه'],
  };
  const [title, subtitle] = titles[view] || titles.dashboard;
  $('#page-title').textContent = title;
  $('#page-subtitle').textContent = subtitle;
  const map = {
    dashboard: '#view-dashboard',
    devices: '#view-devices',
    classrooms: '#view-classrooms',
    events: '#view-events',
    about: '#view-about',
  };
  for (const [key, selector] of Object.entries(map)) {
    $(selector).hidden = key !== view;
  }
  if (view === 'events') loadAudit();
}

async function loadAudit() {
  try {
    const response = await fetch('/api/audit?limit=120');
    const data = await response.json();
    const tbody = $('#audit-table tbody');
    const entries = [...(data.entries || [])].reverse();
    tbody.replaceChildren(
      ...entries.map((entry) =>
        el(
          'tr',
          {},
          el('td', { class: 'ltr', text: entry.time_fa || new Date(entry.ts_unix * 1000).toLocaleTimeString('fa-IR') }),
          el('td', { text: entry.actor }),
          el('td', { text: entry.action_fa || entry.action }),
          el('td', { class: 'ltr', text: entry.device_id ? entry.device_id.slice(0, 8) : '—' }),
          el('td', { text: entry.detail || '—' }),
        ),
      ),
    );
    const badge = $('#audit-status');
    badge.textContent = data.chain_ok ? `زنجیره سالم — ${fa(data.entries_total)} رویداد` : 'زنجیره رویدادها دست‌کاری شده است';
    badge.className = `badge ${data.chain_ok ? 'ok' : 'bad'}`;
  } catch (error) {
    $('#audit-status').textContent = 'خطا در خواندن گزارش';
  }
}

function connectEvents() {
  const source = new EventSource('/api/events');
  source.addEventListener('snapshot', (event) => applySnapshot(JSON.parse(event.data).snapshot ?? JSON.parse(event.data)));
  source.addEventListener('device', (event) => {
    const payload = JSON.parse(event.data);
    applyDevice(payload.device ?? payload);
  });
  source.addEventListener('removed', (event) => {
    const payload = JSON.parse(event.data);
    state.devices.delete(payload.id);
    renderGrid();
    renderTable();
  });
  source.addEventListener('toast', (event) => {
    const payload = JSON.parse(event.data);
    toast(payload.level, payload.text);
  });
  source.onerror = () => {
    $('#discovery-pill').classList.add('is-off');
    $('#discovery-text').textContent = 'اتصال به کنسول قطع شد';
  };
}

function bindUi() {
  for (const button of document.querySelectorAll('.nav-item')) {
    button.addEventListener('click', () => switchView(button.dataset.view));
  }
  for (const chip of document.querySelectorAll('#filters .chip')) {
    chip.addEventListener('click', () => {
      state.filter = chip.dataset.filter;
      for (const other of document.querySelectorAll('#filters .chip')) {
        other.classList.toggle('is-active', other === chip);
      }
      renderGrid();
      renderTable();
    });
  }
  $('#search').addEventListener('input', (event) => {
    state.search = event.target.value;
    renderGrid();
    renderTable();
  });
  $('#refresh').addEventListener('click', () => refresh());
  $('#attendance').addEventListener('click', () => {
    window.location.href = '/api/attendance.csv';
  });
  $('#lock-class').addEventListener('click', () =>
    groupCommand('overlay', {}, [
      'قفل کلاس',
      'یک پوشش تمام‌صفحه روی دستگاه‌های انتخاب‌شده نمایش داده می‌شود. دانش‌آموز تأییدی نمی‌بیند. ادامه می‌دهید؟',
    ]),
  );
  $('#unlock-class').addEventListener('click', () => groupCommand('overlay_off'));
  $('#group-watch').addEventListener('click', watchAll);
  $('#group-shutdown').addEventListener('click', () =>
    groupCommand('shutdown', {}, ['خاموش کردن گروهی', 'دستگاه‌های انتخاب‌شده خاموش می‌شوند. ادامه می‌دهید؟']),
  );
  $('#group-restart').addEventListener('click', () =>
    groupCommand('restart', {}, ['راه‌اندازی مجدد گروهی', 'دستگاه‌های انتخاب‌شده راه‌اندازی مجدد می‌شوند. ادامه می‌دهید؟']),
  );
  $('#group-message').addEventListener('click', () => {
    $('#group-message-text').value = '';
    $('#group-message-dialog').showModal();
  });
  $('#group-message-send').addEventListener('click', async (event) => {
    const text = $('#group-message-text').value.trim();
    if (!text) {
      event.preventDefault();
      return;
    }
    await groupCommand('message', { title: 'پیام استاد', body: text, timeout_secs: 30 });
  });
  $('#select-all').addEventListener('change', (event) => {
    for (const device of visibleDevices()) {
      if (event.target.checked) state.checked.add(device.id);
      else state.checked.delete(device.id);
    }
    renderGrid();
    renderTable();
    renderTargets();
  });
  $('#broadcast-toggle').addEventListener('click', toggleBroadcast);
  $('#theme-toggle').addEventListener('click', () => setTheme(state.theme === 'dark' ? 'light' : 'dark'));
  $('#detail-close').addEventListener('click', () => closeDetail());
  $('#rotate-code').addEventListener('click', async () => {
    const ok = await confirmAction('صدور کد ثبت جدید', 'کد قبلی دیگر کار نمی‌کند. دستگاه‌های ثبت‌شده تحت تأثیر نیستند. ادامه می‌دهید؟');
    if (!ok) return;
    const result = await api('/api/enrollment/rotate').catch(() => null);
    if (result?.code) toast('success', `کد ثبت جدید: ${result.code}`);
  });

  for (const button of document.querySelectorAll('.detail-actions .btn[data-action]')) {
    button.addEventListener('click', async () => {
      const action = button.dataset.action;
      const id = state.selected;
      if (!id) return;
      if (action === 'watch') {
        await openDetail(id);
        await api(`/api/device/${id}/watch`, { width: 1280, fps: 6, quality: 70 }).catch(() => {});
      } else if (action === 'message') showMessageDialog();
      else if (action === 'inventory') await runCommand('inventory');
      else if (action === 'approve') {
        const device = state.devices.get(id);
        await setAuthorized(id, !device.authorized);
      } else if (action === 'block') {
        const device = state.devices.get(id);
        const ok = await confirmAction(device.blocked ? 'رفع مسدودی' : 'مسدود کردن دستگاه', 'دستگاه مسدود شده نه پایش می‌شود و نه فرمان می‌گیرد. ادامه می‌دهید؟');
        if (!ok) return;
        await api(`/api/device/${id}/block`, { authorized: !device.blocked }).catch(() => {});
      } else {
        await runCommand(action);
      }
    });
  }

  $('#rename-save').addEventListener('click', async () => {
    const id = state.selected;
    if (!id) return;
    await api(`/api/device/${id}/rename`, {
      name: $('#rename-input').value,
      student: $('#student-input').value,
    }).catch(() => {});
  });

  $('#classroom-select').addEventListener('change', async (event) => {
    const id = state.selected;
    if (!id) return;
    const value = event.target.value;
    await api(`/api/device/${id}/classroom`, { classroom_id: value ? Number(value) : null }).catch(() => {});
  });

  $('#classroom-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const form = new FormData(event.target);
    await api('/api/classrooms', { name: form.get('name'), description: form.get('description') || '' }).catch(() => {});
    event.target.reset();
  });

  $('#message-send').addEventListener('click', async (event) => {
    const text = $('#message-text').value.trim();
    if (!text) {
      event.preventDefault();
      return;
    }
    await runCommand('message', { title: 'پیام استاد', body: text, timeout_secs: 30 });
  });

  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && state.selected) closeDetail();
  });
}

async function refresh() {
  const data = await api('/api/state', undefined, 'GET').catch(() => null);
  if (data?.snapshot) applySnapshot(data.snapshot);
}

async function init() {
  setTheme(state.theme);
  bindUi();
  updateClock();
  setInterval(updateClock, 15000);
  await refresh();
  connectEvents();
}

init();
