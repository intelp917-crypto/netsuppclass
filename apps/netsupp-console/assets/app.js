'use strict';

/* NetSupp Classroom — dashboard client.
   All device-supplied strings are inserted as text nodes (never as HTML), so a
   compromised or renamed agent cannot inject markup into the teacher console. */

const state = {
  snapshot: null,
  devices: new Map(),
  selected: null,
  checked: new Set(),
  filter: 'all',
  search: '',
  // Light is the product palette — the same sheet the setup wizard draws — and
  // the dark sheet is the one the teacher asks for with the toggle.
  theme: localStorage.getItem('netsupp-theme') || 'light',
  watchTimer: null,
  control: {
    active: false,
    device: null,
    seq: 0,
    queue: [],
    timer: null,
    pressedKeys: new Set(),
    pressedButtons: new Set(),
    lastMove: 0,
  },
};

const $ = (selector) => document.querySelector(selector);
// Latin digits everywhere: the mixed numeral system was a large part of why
// the old screens read as inconsistent.
const fa = (value) => String(value ?? '');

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
    toast('error', data.error || 'خطایی رخ داد');
    throw new Error(data.error || 'درخواست انجام نشد');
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
    title: 'انتخاب برای کار گروهی',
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
        text: device.authorized ? 'در انتظار نخستین تصویر…' : 'برای دیدن صفحه، دستگاه را تأیید کنید',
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
        ? el('button', { class: 'btn btn-sm', text: 'نمایش', onclick: (event) => { event.stopPropagation(); openDetail(device.id); } })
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
    { label: 'دستگاه‌ها', value: snapshot.stats.total, cls: '' },
    { label: 'آنلاین', value: snapshot.stats.online, cls: 'accent' },
    { label: 'آفلاین', value: snapshot.stats.offline, cls: '' },
    { label: 'در انتظار تأیید', value: snapshot.stats.pending, cls: 'warn' },
    { label: 'نشست‌های فعال', value: snapshot.stats.connected, cls: '' },
    { label: 'در حال نمایش', value: snapshot.stats.watching, cls: 'accent' },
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
    ['محصول', about.app_name_fa],
    ['نسخه', fa(about.version)],
    ['ساخت', about.build_number],
    ['معماری', about.architecture],
    ['توسعه‌دهنده', about.developer_fa],
    ['ناظر', about.supervisor_fa],
    ['دانشگاه', about.institute_fa],
    ['مجوز', about.license_fa],
    ['حق نشر', about.copyright_fa],
  ];
  $('#about-list').replaceChildren(...rows.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));

  const system = [
    ['سیستم‌عامل کنسول', snapshot.os_fa],
    ['سطح پشتیبانی', snapshot.profile_fa],
    ['درایور هسته', snapshot.driver_fa],
    ['سرویس عامل', snapshot.service_fa],
    ['جست‌وجوی خودکار', snapshot.network.discovery_enabled ? 'روشن' : 'خاموش'],
    ['درگاه جست‌وجو', fa(snapshot.network.discovery_port)],
    ['درگاه نشست عامل', fa(snapshot.network.session_port)],
    ['درگاه کنسول', fa(snapshot.network.http_port)],
    ['نشانی‌های محلی', snapshot.network.interfaces.join(', ') || '—'],
    ['زمان کارکرد', snapshot.started_fa],
  ];
  $('#system-list').replaceChildren(...system.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));
  $('#compat-note').textContent = about.compatibility_note_fa;
  $('#app-version').textContent = `نسخهٔ ${fa(about.version)}`;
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

const TOOLCHAIN_FA = {
  python: 'پایتون',
  gcc: 'سی (GCC)',
  'g++': 'سی++ (G++)',
  clang: 'کلنگ',
  msvc: 'ام‌اس‌وی‌سی',
  java: 'جاوا',
  dotnet: 'دات‌نت',
  node: 'نود.جی‌اس',
  go: 'گو',
  rust: 'راست',
  pascal: 'پاسکال',
  sqlite: 'اس‌کیوال‌آیت',
};

// Phase 9: what the student's computer can build and run, as the agent reported
// it. Unknown ids are shown as they are instead of being hidden.
function toolchainsFa(ids) {
  if (!Array.isArray(ids) || ids.length === 0) return '—';
  return ids.map((id) => TOOLCHAIN_FA[id] || id).join('، ');
}

let assignmentsAt = 0;

function renderAssignments(files) {
  const list = $('#assignments-list');
  if (!list) return;
  if (!files || files.length === 0) {
    list.replaceChildren(el('li', { class: 'muted', text: 'هنوز بسته‌ای دریافت نشده است.' }));
    return;
  }
  list.replaceChildren(
    ...files.map((file) =>
      el(
        'li',
        {},
        el('span', { class: 'share-name', text: file.name }),
        el('span', { class: 'muted small', text: `${file.size_fa} • ${String(file.device).slice(0, 8)}` }),
      ),
    ),
  );
}

// The list changes only when a bundle arrives, so it is refreshed at most every
// five seconds instead of on every snapshot.
async function loadAssignments(force = false) {
  if (!force && Date.now() - assignmentsAt < 5000) return;
  assignmentsAt = Date.now();
  const data = await api('/api/assignments', undefined, 'GET').catch(() => null);
  if (data) renderAssignments(data.files);
}

// -- class assignment timer (Phase 9B) --------------------------------
// The console owns the run; this card only shows the snapshot it receives and
// counts the seconds down locally, so the clock keeps moving between snapshots.
const ASSIGNMENT_LANGUAGES = {
  python: 'پایتون',
  gcc: 'سی (GCC)',
  gpp: 'سی++ (G++)',
  clang: 'Clang',
  msvc: 'Visual C++',
  java: 'جاوا',
  dotnet: 'دات‌نت',
  node: 'نود.جی‌اس',
  go: 'گو',
  rust: 'راست',
  pascal: 'پاسکال',
  other: 'زبان دیگر',
};
let assignmentDeadline = 0;

function faDigits(value) {
  return String(value).replace(/[0-9]/g, (digit) => '۰۱۲۳۴۵۶۷۸۹'[Number(digit)]);
}

// Phase 7B: the class's banned-program list. The console keeps the list and the
// agent enforces it, so this card only edits the stored names and pushes them.
const POLICY_MODE_LABELS = {
  off: 'سیاست خاموش است',
  deny: 'برنامه‌های ممنوع بسته می‌شوند',
  allow_preview: 'فقط گزارش — چیزی بسته نمی‌شود',
  allow: 'فقط برنامه‌های مجاز باز می‌مانند',
};

function renderPolicy(banned, mode) {
  const input = $('#policy-names');
  const count = $('#policy-count');
  const select = $('#policy-mode');
  if (!input || !count) return;
  const names = Array.isArray(banned) ? banned : [];
  const current = POLICY_MODE_LABELS[mode] ? mode : 'off';
  // Do not overwrite what the teacher is typing on every snapshot.
  if (document.activeElement !== input) input.value = names.join('\n');
  if (select && document.activeElement !== select) select.value = current;
  const label = POLICY_MODE_LABELS[current];
  count.textContent =
    current === 'off' ? label : `${label} — ${faDigits(names.length)} برنامه`;
}

function renderAssignment(assignment) {
  const panel = $('#assignment-panel');
  if (!panel) return;
  const badge = $('#assignment-state');
  const badgeText = $('#assignment-state-text');
  const box = $('#assignment-timer');
  const start = $('#assignment-start');
  const close = $('#assignment-close');
  if (!assignment) {
    badge.className = 'pill is-off';
    badgeText.textContent = 'شروع نشده';
    box.hidden = true;
    start.hidden = false;
    close.hidden = true;
    assignmentDeadline = 0;
    return;
  }
  const language = ASSIGNMENT_LANGUAGES[assignment.language] || assignment.language;
  box.hidden = false;
  start.hidden = assignment.open;
  close.hidden = !assignment.open;
  badge.className = `pill ${assignment.open ? 'is-on' : 'is-off'}`;
  badgeText.textContent = `${language} — ${assignment.open ? 'باز' : 'بسته'}`;
  $('#assignment-summary').textContent = `${assignment.title} — ${faDigits(assignment.submitted)} تحویل، مدت ${assignment.duration_fa}`;
  $('#assignment-remaining').textContent = assignment.remaining_fa;
  $('#assignment-progress').style.width = `${assignment.open ? 100 - assignment.progress_percent : 100}%`;
  assignmentDeadline = assignment.open ? Date.now() + assignment.remaining_secs * 1000 : 0;
  const list = $('#assignment-ranking');
  if (assignment.ranking.length === 0) {
    list.replaceChildren(
      el('li', {
        class: 'muted',
        text: assignment.open ? 'هنوز کسی تحویل نداده است.' : 'در این تکلیف کسی تحویل نداد.',
      }),
    );
    return;
  }
  list.replaceChildren(
    ...assignment.ranking.map((row) =>
      el(
        'li',
        {},
        el('span', { class: 'share-name', text: `${faDigits(row.rank)}. ${row.name}` }),
        el('span', { class: 'muted small', text: row.finished_fa }),
      ),
    ),
  );
}

function tickAssignment() {
  if (!assignmentDeadline) return;
  const remaining = Math.max(0, Math.round((assignmentDeadline - Date.now()) / 1000));
  const text = `${String(Math.floor(remaining / 60)).padStart(2, '0')}:${String(remaining % 60).padStart(2, '0')}`;
  const clock = $('#assignment-remaining');
  if (clock) clock.textContent = faDigits(text);
  if (remaining === 0) assignmentDeadline = 0;
}
setInterval(tickAssignment, 1000);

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
    placeholder.textContent = device.authorized ? 'برای دیدن صفحه، «نمایش زنده» را بزنید' : 'این دستگاه هنوز تأیید نشده است';
  }

  const readiness = (state.snapshot?.readiness || []).find(
    (row) => row.device === device.id,
  );
  const rows = [
    ['وضعیت', device.presence_fa],
    ['آمادگی کارگاه', readiness ? readiness.state_fa : '—'],
    ...(readiness && readiness.reasons.length
      ? [['دلیل آمادگی', readiness.reasons.join('، ')]]
      : []),
    ['نشانی شبکه', `${device.ip || '—'}:${device.port}`],
    ['کاربر واردشده', device.user],
    [
      'پنجرهٔ روبه‌رو',
      device.foreground
        ? device.foreground_title
          ? `${device.foreground} — ${device.foreground_title}`
          : device.foreground
        : '—',
    ],
    ['سیستم‌عامل', device.os],
    ['ابزارهای برنامه‌نویسی', toolchainsFa(device.toolchains)],
    ['معماری', device.arch],
    ['سطح پشتیبانی', device.profile_fa],
    ['پردازنده', device.cpu_fa],
    ['حافظه', device.memory_fa],
    ['تفکیک تصویر', device.screen || '—'],
    ['زمان کارکرد', device.uptime_fa || '—'],
    ['نسخهٔ عامل', device.agent_version || '—'],
    [
      'دیپ‌فریز',
      device.deep_freeze
        ? 'فعال — تنظیمات هر ریاستارت پاک می‌شود و خودکار دوباره ثبت می‌شود'
        : 'غیرفعال',
    ],
    ['درایور هسته', device.driver_loaded ? 'بارگذاری‌شده' : 'بارگذاری‌نشده'],
    ['آخرین بازدید', device.last_seen_fa],
    ['آخرین فرمان', device.last_command || '—'],
  ];
  if (device.transfer_state) {
    rows.push([
      'انتقال فایل',
      `${device.transfer_name} — ${device.transfer_state_fa}${
        device.transfer_active
          ? ` (${device.transfer_percent_fa} of ${device.transfer_total_fa})`
          : device.transfer_detail
            ? ` (${device.transfer_detail})`
            : ''
      }`,
    ]);
  }
  $('#detail-list').replaceChildren(...rows.flatMap(([term, value]) => [el('dt', { text: term }), el('dd', { text: value })]));

  // Phase 7A: the last few foreground spans, newest first. The agent sends them
  // every ten seconds, so this list is a window into the last few minutes.
  const activity = $('#detail-activity');
  if (device.activity && device.activity.length > 0) {
    activity.replaceChildren(
      ...device.activity.map((row) =>
        el(
          'li',
          {},
          el(
            'span',
            { class: 'activity-head' },
            el('span', { class: 'activity-app', text: row.app }),
            el('span', { class: 'muted small', text: `${row.seconds_fa} • ${row.age_fa}` }),
          ),
          el('span', { class: 'activity-title', text: row.title || '—' }),
        ),
      ),
    );
  } else {
    activity.replaceChildren(el('li', { class: 'muted', text: 'هنوز فعالیتی گزارش نشده است.' }));
  }

  const violations = $('#detail-violations');
  if (device.violations && device.violations.length > 0) {
    violations.replaceChildren(
      ...device.violations.map((row) =>
        el(
          'li',
          {},
          el(
            'span',
            { class: 'activity-head' },
            el('span', { class: 'activity-app', text: row.app }),
            el('span', { class: 'muted small', text: `${row.result_fa} • ${row.age_fa}` }),
          ),
          el('span', { class: 'activity-title', text: `PID ${row.pid}` }),
        ),
      ),
    );
  } else {
    violations.replaceChildren(el('li', { class: 'muted', text: 'تخلفی ثبت نشده است.' }));
  }

  $('#approve-btn').textContent = device.authorized ? 'لغو تأیید' : 'تأیید دستگاه';
  $('#block-btn').textContent = device.blocked ? 'رفع مسدودی' : 'مسدودکردن';
  $('#rename-input').value = device.name;
  $('#student-input').value = device.student || '';

  const select = $('#classroom-select');
  select.value = device.classroom_id ? String(device.classroom_id) : '';

  for (const button of document.querySelectorAll('.detail-actions .btn[data-action]')) {
    const action = button.dataset.action;
    if (action === 'file') {
      // Files may be queued while the device is offline.
      button.disabled = !device.authorized;
      button.title = device.connected ? '' : 'دستگاه آفلاین است؛ فایل در صف ماند';
    } else if (['message', 'lock', 'inventory', 'shutdown', 'restart', 'logoff', 'watch', 'overlay', 'overlay_off', 'mute', 'unmute'].includes(action)) {
      button.disabled = !device.authorized || !device.connected;
    }
  }

  renderControl(device);
}

/* ------------------------------------------------------------------ */
/* remote control (Phase 4)                                            */
/* ------------------------------------------------------------------ */

/* Set-1 scan codes for a US physical layout. They describe **key positions**, not
   characters: with the layout synced to the console, the student's Windows
   produces the Persian (or any other) character for that position. */
const SCAN_CODES = {
  Escape: 0x01, Digit1: 0x02, Digit2: 0x03, Digit3: 0x04, Digit4: 0x05, Digit5: 0x06,
  Digit6: 0x07, Digit7: 0x08, Digit8: 0x09, Digit9: 0x0a, Digit0: 0x0b,
  Minus: 0x0c, Equal: 0x0d, Backspace: 0x0e, Tab: 0x0f,
  KeyQ: 0x10, KeyW: 0x11, KeyE: 0x12, KeyR: 0x13, KeyT: 0x14, KeyY: 0x15, KeyU: 0x16,
  KeyI: 0x17, KeyO: 0x18, KeyP: 0x19, BracketLeft: 0x1a, BracketRight: 0x1b, Enter: 0x1c,
  ControlLeft: 0x1d, KeyA: 0x1e, KeyS: 0x1f, KeyD: 0x20, KeyF: 0x21, KeyG: 0x22, KeyH: 0x23,
  KeyJ: 0x24, KeyK: 0x25, KeyL: 0x26, Semicolon: 0x27, Quote: 0x28, Backquote: 0x29,
  ShiftLeft: 0x2a, Backslash: 0x2b, KeyZ: 0x2c, KeyX: 0x2d, KeyC: 0x2e, KeyV: 0x2f,
  KeyB: 0x30, KeyN: 0x31, KeyM: 0x32, Comma: 0x33, Period: 0x34, Slash: 0x35,
  ShiftRight: 0x36, NumpadMultiply: 0x37, AltLeft: 0x38, Space: 0x39, CapsLock: 0x3a,
  F1: 0x3b, F2: 0x3c, F3: 0x3d, F4: 0x3e, F5: 0x3f, F6: 0x40, F7: 0x41, F8: 0x42,
  F9: 0x43, F10: 0x44, NumLock: 0x45, ScrollLock: 0x46,
  Numpad7: 0x47, Numpad8: 0x48, Numpad9: 0x49, NumpadSubtract: 0x4a,
  Numpad4: 0x4b, Numpad5: 0x4c, Numpad6: 0x4d, NumpadAdd: 0x4e,
  Numpad1: 0x4f, Numpad2: 0x50, Numpad3: 0x51, Numpad0: 0x52, NumpadDecimal: 0x53,
  F11: 0x57, F12: 0x58,
  NumpadEnter: 0x1c, NumpadDivide: 0x35,
};

/* Keys that share a scan code with a left-hand twin. */
const EXTENDED_CODES = new Set([
  'ControlRight', 'AltRight', 'MetaLeft', 'MetaRight', 'ArrowUp', 'ArrowDown',
  'ArrowLeft', 'ArrowRight', 'Insert', 'Delete', 'Home', 'End', 'PageUp', 'PageDown',
  'NumpadEnter', 'NumpadDivide', 'NumLock',
]);

const EXTENDED_SCAN = {
  ControlRight: 0x1d, ArrowUp: 0x48, ArrowDown: 0x50, ArrowLeft: 0x4b, ArrowRight: 0x4d,
  Insert: 0x52, Delete: 0x53, Home: 0x47, End: 0x4f, PageUp: 0x49, PageDown: 0x51,
  MetaLeft: 0x5b, MetaRight: 0x5c,
};

const MODIFIER_CODES = new Set([
  'ShiftLeft', 'ShiftRight', 'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight',
  'MetaLeft', 'MetaRight',
]);

function isTypingTarget(target) {
  return target && ['INPUT', 'SELECT', 'TEXTAREA'].includes(target.tagName);
}

function resetControlState() {
  const control = state.control;
  if (control.timer) clearTimeout(control.timer);
  control.timer = null;
  control.queue = [];
  control.pressedKeys.clear();
  control.pressedButtons.clear();
  control.lastMove = 0;
}

async function sendInputBatch(deviceId, seq, events) {
  const response = await fetch(`/api/device/${deviceId}/input`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ seq, events }),
    keepalive: true,
  });
  if (!response.ok) {
    const data = await response.json().catch(() => ({}));
    throw new Error(data.error || 'ارسال ورودی ممکن نشد');
  }
}

function queueInput(event) {
  const control = state.control;
  if (!control.active || !control.device) return;
  control.queue.push(event);
  if (!control.timer) {
    control.timer = setTimeout(flushInput, 16);
  }
}

async function flushInput() {
  const control = state.control;
  control.timer = null;
  if (!control.active || !control.device || !control.queue.length) return;
  const deviceId = control.device;
  const events = control.queue.splice(0, control.queue.length);
  try {
    await sendInputBatch(deviceId, ++control.seq, events);
  } catch (error) {
    if (control.active) {
      toast('error', `ارسال ورودی ممکن نشد: ${error.message}`);
      controlStop(true);
    }
  }
}

async function startControl() {
  const id = state.selected;
  const device = id ? state.devices.get(id) : null;
  if (!id || !device?.authorized || !device.connected) return;
  if (!device.watching) {
    await api(`/api/device/${id}/watch`, { width: 1280, fps: 6, quality: 70 }).catch(() => {});
  }
  const mode = $('#control-mode').value || 'full';
  try {
    const view = await api(`/api/device/${id}/control`, { active: true, mode });
    resetControlState();
    state.control.active = true;
    state.control.device = id;
    state.control.seq = 0;
    $('#detail-preview').classList.add('is-controlling');
    $('#detail-preview').focus({ preventScroll: true });
    renderControl(device);
    toast('success', `${view.mode_fa || 'کنترل'} شروع شد — برای پایان Escape را بزنید`);
  } catch (error) {
    // `api` already showed the reason.
  }
}

async function openFileDialog() {
  const data = await api('/api/share', undefined, 'GET').catch(() => null);
  if (!data) return;
  $('#share-dir').textContent = data.dir || '—';
  const list = $('#share-list');
  if (!data.files?.length) {
    list.replaceChildren(
      el('p', { class: 'muted small', text: 'در پوشهٔ اشتراک فایلی نیست. فایل را در نشانی بالا بگذارید و این پنجره را دوباره باز کنید.' }),
    );
  } else {
    list.replaceChildren(
      ...data.files.map((file) =>
        el(
          'div',
          { class: 'share-row' },
          el('span', { class: 'name', text: file.name, title: file.name }),
          el('span', { class: 'muted small', text: file.size_fa }),
          el(
            'span',
            { class: 'share-actions' },
            el('button', {
              class: 'btn btn-sm btn-primary',
              text: 'این دستگاه',
              onclick: () => sendSharedFile(file.name),
            }),
            state.checked.size
              ? el('button', {
                  class: 'btn btn-sm',
                  text: `به ${fa(state.checked.size)} دستگاه انتخاب‌شده`,
                  onclick: () => sendSharedGroup(file.name),
                })
              : null,
          ),
        ),
      ),
    );
  }
  $('#file-dialog').showModal();
}

async function sendSharedGroup(name) {
  const ids = [...state.checked];
  if (!ids.length) return;
  try {
    const result = await api('/api/group/share', { name, ids });
    $('#file-dialog').close();
    const parts = [`${fa(result.sent || 0)} ارسال‌شده`, `${fa(result.queued || 0)} در صف`];
    if (result.failed) parts.push(`${fa(result.failed)} ناموفق`);
    toast(result.failed ? 'warning' : 'success', `«${name}» — ${parts.join('، ')}`);
  } catch (error) {
    // `api` already reported the reason.
  }
}

async function sendSharedFile(name) {
  const id = state.selected;
  if (!id) return;
  try {
    await api(`/api/device/${id}/share`, { name });
    $('#file-dialog').close();
    toast('success', `ارسال «${name}»`);
  } catch (error) {
    // `api` already reported the reason.
  }
}

async function controlStop(silent = false) {
  const control = state.control;
  if (!control.device) return;
  const id = control.device;
  control.active = false;

  const releases = [];
  for (const key of control.pressedKeys) {
    const [scan, extended] = key.split(':').map(Number);
    releases.push({ Key: { scan, extended: Boolean(extended), down: false } });
  }
  for (const button of control.pressedButtons) {
    releases.push({ Button: { button, down: false } });
  }
  resetControlState();
  try {
    if (releases.length) await sendInputBatch(id, ++control.seq, releases);
    await api(`/api/device/${id}/control`, { active: false });
  } catch (error) {
    // Even if the link died, the local state is already released.
  }
  control.device = null;
  $('#detail-preview').classList.remove('is-controlling');
  const device = state.devices.get(id);
  if (device) renderControl(device);
  if (!silent) toast('info', 'کنترل از راه دور پایان یافت');
}

function previewPoint(event) {
  const image = $('#detail-image');
  if (!image || image.hidden || !image.naturalWidth) return null;
  const rect = image.getBoundingClientRect();
  const scale = Math.min(rect.width / image.naturalWidth, rect.height / image.naturalHeight);
  if (!Number.isFinite(scale) || scale <= 0) return null;
  const width = image.naturalWidth * scale;
  const height = image.naturalHeight * scale;
  const originX = rect.left + (rect.width - width) / 2;
  const originY = rect.top + (rect.height - height) / 2;
  const px = (event.clientX - originX) / width;
  const py = (event.clientY - originY) / height;
  if (px < 0 || px > 1 || py < 0 || py > 1) return null;
  return { x: Math.round(px * 65535), y: Math.round(py * 65535) };
}

function onPointerMove(event) {
  const control = state.control;
  if (!control.active || control.device !== state.selected) return;
  const now = performance.now();
  if (now - control.lastMove < 16) return;
  const point = previewPoint(event);
  if (!point) return;
  control.lastMove = now;
  queueInput({ MoveAbs: point });
}

function onPointerDown(event) {
  const control = state.control;
  if (!control.active || event.button > 2) return;
  event.preventDefault();
  $('#detail-preview').focus({ preventScroll: true });
  const point = previewPoint(event);
  if (!point) return;
  const button = ['Left', 'Middle', 'Right'][event.button];
  control.pressedButtons.add(button);
  try { $('#detail-preview').setPointerCapture(event.pointerId); } catch {}
  queueInput({ MoveAbs: point });
  queueInput({ Button: { button, down: true } });
}

function onPointerUp(event) {
  const control = state.control;
  if (!control.active || event.button > 2) return;
  const button = ['Left', 'Middle', 'Right'][event.button];
  if (!control.pressedButtons.has(button)) return;
  control.pressedButtons.delete(button);
  queueInput({ Button: { button, down: false } });
  try { $('#detail-preview').releasePointerCapture(event.pointerId); } catch {}
}

function onWheel(event) {
  if (!state.control.active) return;
  event.preventDefault();
  queueInput({ Wheel: { delta: event.deltaY > 0 ? -1 : 1 } });
}

function scanFor(event) {
  if (Object.prototype.hasOwnProperty.call(EXTENDED_SCAN, event.code)) {
    return { scan: EXTENDED_SCAN[event.code], extended: true };
  }
  const scan = SCAN_CODES[event.code];
  if (scan === undefined) return null;
  return { scan, extended: EXTENDED_CODES.has(event.code) };
}

function onKeyDown(event) {
  const control = state.control;
  if (!control.active) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    controlStop();
    return;
  }
  if (isTypingTarget(event.target)) return;
  const mapped = scanFor(event);
  if (!mapped) return;
  event.preventDefault();
  if (event.repeat && MODIFIER_CODES.has(event.code)) return;
  control.pressedKeys.add(`${mapped.scan}:${mapped.extended ? 1 : 0}`);
  queueInput({ Key: { scan: mapped.scan, extended: mapped.extended, down: true } });
}

function onKeyUp(event) {
  const control = state.control;
  if (!control.active) return;
  if (isTypingTarget(event.target)) return;
  const mapped = scanFor(event);
  if (!mapped) return;
  event.preventDefault();
  control.pressedKeys.delete(`${mapped.scan}:${mapped.extended ? 1 : 0}`);
  queueInput({ Key: { scan: mapped.scan, extended: mapped.extended, down: false } });
}

function renderControl(device) {
  const bar = $('#control-bar');
  if (!bar) return;
  const allowed = Boolean(device.authorized && device.connected);
  bar.hidden = !allowed;
  if (!allowed) {
    if (state.control.active && state.control.device === device.id) controlStop(true);
    return;
  }
  if (!state.control.active && device.control_active && state.control.device !== device.id) {
    // A session may already be open (page reload, second window): adopt it so the
    // stop button and further input work instead of starting a duplicate.
    state.control.active = true;
    state.control.device = device.id;
    state.control.seq = device.control_seq || 0;
  }
  const active = state.control.active && state.control.device === device.id;
  $('#control-start').hidden = active;
  $('#control-stop').hidden = !active;
  $('#control-mode').disabled = active;
  $('#control-hint').hidden = !active;
  $('#control-state').textContent = active
    ? `${device.control_mode_fa || 'در حال کنترل'} — پاسخ ${device.control_rtt_fa || '—'}`
    : 'کنترل از راه دور';
  $('#detail-preview').classList.toggle('is-controlling', active);
}

function renderAll() {
  if (!state.snapshot) return;
  renderStats(state.snapshot);
  renderGrid();
  renderTable();
  renderAbout(state.snapshot);
  renderClassrooms(state.snapshot);
  renderDetail();
  const code = state.snapshot.enrollment_code || 'off';
  $('#enroll-code').textContent = code;
  $('#enroll-code-top').textContent = code;
  $('#empty-code').textContent = code;
  $('#discovery-pill').className = `pill ${state.snapshot.network.discovery_enabled ? 'is-on' : 'is-off'}`;
  $('#discovery-text').textContent = state.snapshot.network.discovery_enabled ? 'جست‌وجوی خودکار روشن' : 'جست‌وجوی خودکار خاموش';
  // `fa-IR` gives the Jalali calendar; `-u-nu-latn` keeps Latin digits, which
  // this dashboard uses for every number and address.
  $('#clock-date').textContent = new Date().toLocaleDateString('fa-IR-u-nu-latn', {
    weekday: 'long', day: 'numeric', month: 'long', year: 'numeric',
  });
  renderBroadcast(state.snapshot.broadcast);
  renderLesson(state.snapshot.lesson);
  renderReadiness(state.snapshot);
  renderAssignment(state.snapshot.assignment);
  renderPolicy(state.snapshot.policy, state.snapshot.policy_mode);
  renderTargets();
  loadAssignments();
  const autoPill = $('#auto-pill');
  if (autoPill) autoPill.hidden = !state.snapshot.auto_accept;
}

function renderBroadcast(broadcast) {
  if (!broadcast) return;
  const button = $('#broadcast-toggle');
  const pill = $('#broadcast-pill');
  const active = Boolean(broadcast.active);
  button.textContent = active ? 'پایان پخش' : 'پخش';
  button.classList.toggle('is-live', active);
  pill.className = `pill ${active ? 'is-on' : 'is-off'}`;
  $('#broadcast-text').textContent = active
    ? `در حال پخش — ${broadcast.viewers} دستگاه`
    : 'پخش خاموش';
}

async function toggleBroadcast() {
  const current = state.snapshot?.broadcast;
  const active = !(current && current.active);
  try {
    const result = await api('/api/broadcast', { active });
    if (state.snapshot) state.snapshot.broadcast = result;
    renderBroadcast(result);
    toast('success', active ? 'پخش آغاز شد' : 'پخش پایان یافت');
  } catch (error) {
    toast('error', `پخش انجام نشد: ${error.message}`);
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
  if (state.control.active && state.control.device !== id) {
    await controlStop(true);
  }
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
  if (state.control.active) await controlStop(true);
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
    overlay: ['قفل کلاس', 'یک پوشش تمام‌صفحه روی این دستگاه می‌آید. ادامه می‌دهید؟'],
    lock: ['قفل صفحه', 'صفحهٔ این دستگاه قفل می‌شود. ادامه می‌دهید؟'],
    shutdown: ['خاموش‌کردن', 'این رایانه خاموش می‌شود و کار ذخیره‌نشدهٔ دانش‌آموز از دست می‌رود. ادامه می‌دهید؟'],
    restart: ['راه‌اندازی مجدد', 'این رایانه دوباره راه‌اندازی می‌شود. ادامه می‌دهید؟'],
    logoff: ['خروج از حساب', 'کاربر از حساب خارج می‌شود. ادامه می‌دهید؟'],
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
    : `همهٔ دستگاه‌های متصل (${fa(total)})`;
}

async function groupCommand(command, extra = {}, confirmInfo = null) {
  const ids = groupTargets();
  if (!ids.length) {
    toast('warning', 'دستگاه متصل یا مجازی‌ای نیست');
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
      `فرمان به ${fa(result.sent)} دستگاه ارسال شد${result.failed ? `، ${fa(result.failed)} ناموفق` : ''}`,
    );
  } catch (error) {
    toast('error', `فرمان گروهی انجام نشد: ${error.message}`);
  }
}

async function watchAll() {
  const ids = groupTargets();
  if (!ids.length) {
    toast('warning', 'دستگاه متصل یا مجازی‌ای نیست');
    return;
  }
  for (const id of ids) {
    await api(`/api/device/${id}/watch`, { width: 400, fps: 1, quality: 45 }).catch(() => {});
  }
  toast('success', `نمایش روی ${fa(ids.length)} دستگاه درخواست شد`);
}

async function removeClassroom(id) {
  const ok = await confirmAction('حذف کلاس', 'کلاس حذف می‌شود و دستگاه‌هایش بدون کلاس می‌مانند. ادامه می‌دهید؟');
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
    dashboard: ['داشبورد', 'وضعیت زندهٔ رایانه‌های کلاس'],
    devices: ['دستگاه‌ها', 'همهٔ دستگاه‌های پیدا‌شده در یک جدول'],
    classrooms: ['کلاس‌ها', 'گروه‌بندی دستگاه‌ها برای هر درس'],
    events: ['رویدادها', 'دفتر فقط‌افزودنی کارهای مدیریتی'],
    about: ['درباره', 'شناسنامهٔ محصول و وضعیت سیستم'],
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
          // The audit row keeps the Jalali date the server formatted and adds the
          // local clock, so ten rows from one day stay distinguishable.
          el(
            'td',
            { class: 'when' },
            el('span', { text: entry.time_fa || '—' }),
            el('span', {
              class: 'ltr muted',
              text: new Date(entry.ts_unix * 1000).toLocaleTimeString('fa-IR-u-nu-latn', {
                hour: '2-digit',
                minute: '2-digit',
              }),
            }),
          ),
          el('td', { text: entry.actor }),
          el('td', { text: entry.action_fa || entry.action }),
          el('td', { class: 'ltr', text: entry.device_id ? entry.device_id.slice(0, 8) : '—' }),
          el('td', { text: entry.detail || '—' }),
        ),
      ),
    );
    const badge = $('#audit-status');
    badge.textContent = data.chain_ok ? `زنجیره سالم — ${fa(data.entries_total)} رویداد` : 'زنجیرهٔ رویدادها دست‌کاری شده است';
    badge.className = `badge ${data.chain_ok ? 'ok' : 'bad'}`;
  } catch (error) {
    $('#audit-status').textContent = 'خواندن دفتر رویدادها ممکن نشد';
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
    $('#discovery-text').textContent = 'ارتباط با کنسول قطع شد';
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
  $('#class-snapshot').addEventListener('click', async () => {
    const button = $('#class-snapshot');
    button.disabled = true;
    const label = button.textContent;
    button.textContent = 'در حال عکس‌برداری…';
    try {
      const report = await api('/api/snapshot', {});
      toast(
        'success',
        report.missing
          ? `عکس گروهی: ${fa(report.captured)} ذخیره شد، ${fa(report.missing)} پاسخ نداد — ${report.folder}`
          : `عکس گروهی: ${fa(report.captured)} دستگاه ذخیره شد — ${report.folder}`,
      );
    } catch {
      // api() already showed the server's message.
    } finally {
      button.disabled = false;
      button.textContent = label;
    }
  });
  $('#lock-class').addEventListener('click', () =>
    groupCommand('overlay', {}, [
      'قفل کلاس',
      'یک پوشش تمام‌صفحه روی دستگاه‌های انتخاب‌شده می‌آید. دانش‌آموز پیامی نمی‌بیند. ادامه می‌دهید؟',
    ]),
  );
  $('#unlock-class').addEventListener('click', () => groupCommand('overlay_off'));
  $('#group-watch').addEventListener('click', watchAll);
  $('#group-shutdown').addEventListener('click', () =>
    groupCommand('shutdown', {}, ['خاموش‌کردن همه', 'دستگاه‌های انتخاب‌شده خاموش می‌شوند. ادامه می‌دهید؟']),
  );
  $('#group-restart').addEventListener('click', () =>
    groupCommand('restart', {}, ['راه‌اندازی مجدد همه', 'دستگاه‌های انتخاب‌شده دوباره راه‌اندازی می‌شوند. ادامه می‌دهید؟']),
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
    await groupCommand('message', { title: 'پیام معلم', body: text, timeout_secs: 30 });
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
  $('#policy-apply')?.addEventListener('click', async () => {
    const names = $('#policy-names')
      .value.split(/[\n,;]+/)
      .map((name) => name.trim())
      .filter(Boolean);
    const mode = $('#policy-mode')?.value || 'deny';
    const result = await api('/api/policy', { mode, banned: names }).catch(() => null);
    if (!result) return;
    toast(
      result.sent > 0 ? 'success' : 'warning',
      result.sent > 0
        ? `سیاست برای ${faDigits(result.sent)} دستگاه اعمال شد`
        : 'ذخیره شد؛ هیچ دستگاهی متصل نیست',
    );
    await refresh();
  });

  $('#assignment-start')?.addEventListener('click', async () => {
    const title = $('#assignment-title').value.trim();
    if (!title) {
      toast('error', 'عنوان تکلیف را بنویسید');
      return;
    }
    const minutes = Number($('#assignment-minutes').value || 20);
    if (!Number.isFinite(minutes) || minutes < 1 || minutes > 120) {
      toast('error', 'مدت تکلیف باید بین ۱ تا ۱۲۰ دقیقه باشد');
      return;
    }
    const result = await api('/api/assignment/start', {
      title,
      language: $('#assignment-language').value,
      seconds: Math.round(minutes * 60),
    }).catch(() => null);
    if (!result) return;
    toast('success', `تکلیف برای ${result.sent} دستگاه شروع شد`);
    await refresh();
  });

  $('#assignment-close')?.addEventListener('click', async () => {
    const result = await api('/api/assignment/close', {}).catch(() => null);
    if (!result) return;
    toast('success', `تکلیف بسته شد (${result.sent} دستگاه خبردار شد)`);
    await refresh();
  });

  $('#assignments-collect')?.addEventListener('click', async () => {
    const folder = $('#assignments-folder').value.trim();
    if (!folder) {
      toast('error', 'نام پوشهٔ تکالیف را بنویسید');
      return;
    }
    const result = await api('/api/group/command', { ids: [], command: 'collect', folder }).catch(
      () => null,
    );
    if (!result) return;
    toast(
      result.sent > 0 ? 'success' : 'error',
      result.sent > 0
        ? `درخواست جمع‌آوری برای ${result.sent} دستگاه فرستاده شد`
        : 'هیچ دستگاهی متصل نیست',
    );
    loadAssignments(true);
  });
  $('#broadcast-toggle').addEventListener('click', toggleBroadcast);
  $('#theme-toggle').addEventListener('click', () => setTheme(state.theme === 'dark' ? 'light' : 'dark'));
  $('#detail-close').addEventListener('click', () => closeDetail());
  $('#control-start').addEventListener('click', startControl);
  $('#control-stop').addEventListener('click', () => controlStop());
  $('#control-mode').addEventListener('change', async () => {
    if (!state.control.active) return;
    await controlStop(true);
    await startControl();
  });
  const preview = $('#detail-preview');
  preview.addEventListener('pointermove', onPointerMove);
  preview.addEventListener('pointerdown', onPointerDown);
  window.addEventListener('pointerup', onPointerUp);
  window.addEventListener('pointercancel', onPointerUp);
  preview.addEventListener('wheel', onWheel, { passive: false });
  preview.addEventListener('contextmenu', (event) => {
    if (state.control.active) event.preventDefault();
  });
  preview.addEventListener('dragstart', (event) => event.preventDefault());
  document.addEventListener('keydown', onKeyDown);
  document.addEventListener('keyup', onKeyUp);
  $('#rotate-code').addEventListener('click', async () => {
    const ok = await confirmAction('کد تازهٔ کلاس', 'کد پیشین از کار می‌افتد. دستگاه‌های عضو‌شده تغییری نمی‌کنند. ادامه می‌دهید؟');
    if (!ok) return;
    const result = await api('/api/enrollment/rotate').catch(() => null);
    if (result?.code) toast('success', `کد تازهٔ کلاس: ${result.code}`);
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
      else if (action === 'file') await openFileDialog();
      else if (action === 'approve') {
        const device = state.devices.get(id);
        await setAuthorized(id, !device.authorized);
      } else if (action === 'block') {
        const device = state.devices.get(id);
        const ok = await confirmAction(device.blocked ? 'رفع مسدودی' : 'مسدودکردن دستگاه', 'دستگاه مسدود نه دیده می‌شود و نه کنترل. ادامه می‌دهید؟');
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
    await runCommand('message', { title: 'پیام معلم', body: text, timeout_secs: 30 });
  });

  document.addEventListener('keydown', (event) => {
    // Escape while controlling is consumed by onKeyDown (emergency stop).
    if (event.defaultPrevented) return;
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
  // `/?view=devices` opens that view directly, so a teacher can bookmark a
  // screen (and the documentation can photograph each one).
  const wanted = new URLSearchParams(location.search).get('view');
  if (wanted && ['dashboard', 'devices', 'classrooms', 'events', 'about'].includes(wanted)) {
    switchView(wanted);
  }
}

init();


/* ------------------------------------------------------------------ */
/* lesson session (M1)                                                 */
/* ------------------------------------------------------------------ */

function renderLesson(lesson) {
  const pill = $('#lesson-state');
  const stateText = $('#lesson-state-text');
  const start = $('#lesson-start');
  const close = $('#lesson-close');
  const report = $('#lesson-report');
  const summary = $('#lesson-summary');
  const timeline = $('#lesson-timeline');
  if (!pill) return;
  const open = Boolean(lesson && lesson.open);
  pill.className = `pill ${open ? 'is-on' : 'is-off'}`;
  stateText.textContent = lesson ? (open ? 'در جریان' : 'پایان یافته') : 'شروع نشده';
  start.hidden = open;
  close.hidden = !open;
  report.setAttribute('aria-disabled', lesson ? 'false' : 'true');
  summary.textContent = lesson
    ? [lesson.title, lesson.date_fa, lesson.duration_fa, lesson.note]
        .filter(Boolean)
        .join(' · ')
    : 'عنوان و زمان درس اینجا می‌آید.';
  timeline.replaceChildren();
  if (!lesson) return;
  // The newest six, oldest first, so the list reads like a clock.
  for (const event of lesson.events.slice(-6)) {
    const item = el('li');
    item.append(
      el('b', { text: event.at_fa }),
      document.createTextNode(
        ` ${event.kind_fa}${event.detail ? ` — ${event.detail}` : ''}`,
      ),
    );
    timeline.append(item);
  }
}

function renderReadiness(snapshot) {
  const summary = $('#readiness-summary');
  const chips = $('#readiness-chips');
  if (!summary || !chips) return;
  const rows = snapshot.readiness || [];
  const [ready, warn, error] = snapshot.readiness_counts || [0, 0, 0];
  summary.textContent = `آمادگی کارگاه: ${fa(ready)} آماده · ${fa(warn)} هشدار · ${fa(error)} ایراد`;
  chips.replaceChildren();
  for (const level of ['error', 'warn', 'ready']) {
    for (const row of rows.filter((item) => item.state === level).slice(0, 8)) {
      chips.append(
        el('span', {
          class: `chip readiness-${row.state}`,
          text: `${row.name} — ${row.state_fa}`,
          title: row.reasons.join('\n'),
        }),
      );
    }
  }
}

async function startLesson() {
  const title = $('#lesson-title').value.trim();
  if (!title) {
    toast('error', 'عنوان درس را بنویسید');
    return;
  }
  try {
    await api('/api/lesson/start', { title });
    $('#lesson-title').value = '';
    toast('success', 'جلسهٔ درس شروع شد');
    await refresh();
  } catch (error) {
    // `api` already showed the message.
  }
}

async function closeLesson() {
  try {
    await api('/api/lesson/close', {});
    toast('success', 'جلسهٔ درس بسته شد');
    await refresh();
  } catch (error) {
    // `api` already showed the message.
  }
}

async function checkReadiness() {
  try {
    const data = await api('/api/readiness/refresh', {});
    if (state.snapshot) {
      state.snapshot.readiness = data.devices || [];
    }
    renderReadiness(state.snapshot || {});
    toast('success', 'فهرست تازه از کلاس خواسته شد');
  } catch (error) {
    // `api` already showed the message.
  }
}

$('#lesson-start')?.addEventListener('click', startLesson);
$('#lesson-close')?.addEventListener('click', closeLesson);
$('#readiness-refresh')?.addEventListener('click', checkReadiness);
$('#lesson-title')?.addEventListener('keydown', (event) => {
  if (event.key === 'Enter') startLesson();
});
