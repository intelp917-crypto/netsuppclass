'use strict';

/* NetSupp Classroom — the first screen.
   Inside the program the choice is written into `settings.json` by the two
   Tauri commands `read_setup` and `save_setup`, so it is the same file the
   rest of the program reads. Opened as a plain page (for development and for
   the screenshots), it falls back to this browser's storage and says so. */

const KEY = 'netsupp.setup.v1';
const CODE = /^[A-Z0-9]{6}$/;

const $ = (selector) => document.querySelector(selector);

function $$(selector) {
  return Array.from(document.querySelectorAll(selector));
}

const elements = {
  setup: $('#setup'),
  done: $('#done'),
  roles: $$('.role'),
  codePanel: $('#code-panel'),
  code: $('#class-code'),
  room: $('#room'),
  error: $('#form-error'),
  next: $('#continue'),
  change: $('#change'),
  doneTitle: $('#done-title'),
  doneText: $('#done-text'),
  doneRole: $('#done-role'),
  doneCodeRow: $('#done-code-row'),
  doneCode: $('#done-code'),
  doneNext: $('#done-next'),
  doneWhere: $('#done-where'),
  console: $('#console'),
  consoleSubtitle: $('#console-subtitle'),
  consoleCode: $('#class-code-view'),
  onlineCount: $('#online-count'),
  devicesCount: $('#devices-count'),
  shareScreen: $('#share-screen'),
  shareScreenLabel: $('#share-screen-label'),
  shareScreenStatus: $('#share-screen-status'),
  tableCount: $('#table-count'),
  reportDevices: $('#report-devices'),
  reportOnline: $('#report-online'),
  reportSessions: $('#report-sessions'),
  reportMinutes: $('#report-minutes'),
  reportTable: $('#report-table'),
  roomGroups: $('#room-groups'),
  manageCode: $('#manage-code'),
  search: $('#device-search'),
  onlineFilter: $('#online-filter'),
  roomFilter: $('#room-filter'),
  devices: $('#devices'),
  devicesEmpty: $('#devices-empty'),
  emptyTitle: $('#empty-title'),
  emptyText: $('#empty-text'),
  deviceTable: $('#device-table'),
  fileDrop: $('#file-drop'),
  filePicked: $('#file-picked'),
  fileName: $('#file-name'),
  fileSize: $('#file-size'),
  fileClear: $('#file-clear'),
  sendFile: $('#send-file'),
  sendStatus: $('#send-status'),
  pdfDrop: $('#pdf-drop'),
  pdfPicked: $('#pdf-picked'),
  pdfName: $('#pdf-name'),
  pdfSize: $('#pdf-size'),
  pdfClear: $('#pdf-clear'),
  pdfOpen: $('#pdf-open'),
  pdfStatus: $('#pdf-status'),
  pdfReader: $('#pdf-reader'),
  pdfReaderTitle: $('#pdf-reader-title'),
  pdfReaderStatus: $('#pdf-reader-status'),
  pdfFrame: $('#pdf-frame'),
  pdfWait: $('#pdf-wait'),
  pdfPrev: $('#pdf-prev'),
  pdfNext: $('#pdf-next'),
  pdfPage: $('#pdf-page'),
  pdfLock: $('#pdf-lock'),
  pdfSync: $('#pdf-sync'),
  pdfStop: $('#pdf-stop'),
  pdfSend: $('#pdf-send'),
  pdfClose: $('#pdf-close'),
  sendLesson: $('#send-lesson'),
  lessonTitle: $('#lesson-title'),
  lessonText: $('#lesson-text'),
  lessonStatus: $('#lesson-status'),
  assignmentTitle: $('#assignment-title'),
  assignmentText: $('#assignment-text'),
  assignmentDue: $('#assignment-due'),
  sendAssignment: $('#send-assignment'),
  assignmentStatus: $('#assignment-status'),
  compose: $('#compose'),
  composeDevice: $('#compose-device'),
  composeText: $('#compose-text'),
  composeSend: $('#compose-send'),
  drawer: $('#device-drawer'),
  drawerClose: $('#drawer-close'),
  drawerAvatar: $('#drawer-avatar'),
  drawerName: $('#drawer-name'),
  drawerSub: $('#drawer-sub'),
  drawerCanvas: $('#drawer-canvas'),
  drawerShotEmpty: $('#drawer-shot-empty'),
  drawerState: $('#drawer-state'),
  drawerRoom: $('#drawer-room'),
  drawerUser: $('#drawer-user'),
  drawerIp: $('#drawer-ip'),
  drawerOs: $('#drawer-os'),
  drawerBattery: $('#drawer-battery'),
  drawerWifi: $('#drawer-wifi'),
  drawerUsb: $('#drawer-usb'),
  drawerAttendance: $('#drawer-attendance'),
  drawerInfo: $('#drawer-info'),
  drawerLock: $('#drawer-lock'),
  drawerMessage: $('#drawer-message'),
  drawerUnlock: $('#drawer-unlock'),
  technician: $('#technician'),
  techDevice: $('#tech-device'),
  techApp: $('#tech-app'),
  techAudit: $('#tech-audit'),
  techError: $('#tech-error'),
  techRefresh: $('#tech-refresh'),
  techCopy: $('#tech-copy'),
  techChange: $('#tech-change'),
};

const state = {
  role: null,
  code: '',
  room: '',
  where: '',
  query: '',
  onlineOnly: false,
  roomFilter: '',
  layout: localStorage.getItem('netsupp.layout') || '12',
  view: null,
  drawer: null,
  page: 'live',
  files: { file: null, pdf: null },
  pdf: { page: 1, shared: false },
};

function tauriInvoke() {
  const tauri = window.__TAURI__;
  return tauri && tauri.core && typeof tauri.core.invoke === 'function'
    ? tauri.core.invoke
    : null;
}

function normalizeCode(text) {
  return text.toUpperCase().replace(/\s+/g, '');
}

function codeIsValid() {
  return state.role !== 'student' || CODE.test(state.code);
}

function paint() {
  for (const card of elements.roles) {
    card.dataset.checked = String(card.dataset.role === state.role);
  }
  elements.codePanel.hidden = state.role !== 'student';
  elements.next.disabled = state.role === null || !codeIsValid();
  const invalid = state.role === 'student' && state.code !== '' && !CODE.test(state.code);
  elements.code.setAttribute('aria-invalid', String(invalid));
}

function showError(message) {
  elements.error.textContent = message;
  elements.error.hidden = !message;
}

function readBrowser() {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) || 'null');
    if (saved && ['teacher', 'student', 'technician'].includes(saved.role)) {
      return saved;
    }
  } catch {
    return null;
  }
  return null;
}

function writeBrowser(role, code, room) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ role, code, room }));
    return true;
  } catch {
    return false;
  }
}

function showSaved(role, code, where, room = '') {
  state.role = role;
  state.code = code || '';
  state.room = room || '';
  state.where = where;
  const input = document.querySelector(`input[name="role"][value="${role}"]`);
  if (input) {
    input.checked = true;
  }
  elements.code.value = state.code;
  elements.room.value = state.room;
  paint();
  if (role === 'technician') {
    showTechnician();
  } else {
    finish();
  }
}

function finish() {
  if (state.role === 'technician') {
    showTechnician();
    return;
  }
  const teacher = state.role === 'teacher';
  elements.doneTitle.textContent = teacher
    ? 'این رایانه اکنون نقش معلم را دارد'
    : 'این رایانه اکنون نقش دانش‌آموز را دارد';
  elements.doneText.textContent = teacher
    ? 'کنسول معلم در این رایانه باز می‌شود و کد کلاس را به دانش‌آموزها می‌دهد.'
    : 'عامل دانش‌آموز در سینی سیستم اجرا می‌شود و با همین کد به کلاس می‌پیوندد.';
  elements.doneRole.textContent = teacher ? 'معلم' : 'دانش‌آموز';
  elements.doneCodeRow.hidden = teacher;
  elements.doneCode.textContent = state.code;
  elements.doneWhere.textContent = state.where;
  elements.doneNext.textContent = teacher
    ? 'کد کلاس در کنسول دیده می‌شود؛ همان را به دانش‌آموزها بدهید.'
    : 'عامل دانش‌آموز در سینی سیستم اجرا می‌شود و با همین کد به کلاس می‌پیوندد.';
  elements.setup.hidden = true;
  elements.done.hidden = false;
}

function reset() {
  state.role = null;
  state.code = '';
  elements.code.value = '';
  for (const input of $$('input[name="role"]')) {
    input.checked = false;
  }
  showError('');
  paint();
  elements.done.hidden = true;
  elements.technician.hidden = true;
  elements.setup.hidden = false;
  elements.room.value = '';
}

function choose(role) {
  state.role = role;
  showError('');
  if (role !== 'student') {
    state.code = '';
    elements.code.value = '';
  }
  paint();
  if (role === 'student') {
    elements.code.focus();
  }
}

async function persist() {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      await invoke('save_setup', {
        role: state.role,
        code: state.role === 'student' ? state.code : null,
        room: state.room,
      });
      return 'در settings.json همین رایانه ذخیره شد.';
    } catch (error) {
      showError(`ذخیره نشد: ${error}`);
      return null;
    }
  }
  return writeBrowser(state.role, state.code, state.room)
    ? 'در همین مرورگر ذخیره شد؛ اجرای برنامه آن را در settings.json نگه می‌دارد.'
    : null;
}

/* --- the teacher's console ------------------------------------------ */

const cards = new Map();
let poll = null;
let composeTarget = null;

/* One icon set, drawn inline: no emoji, no image downloads. */
const ICONS = {
  info: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 11v6"/><path d="M12 7.5v.5"/></svg>',
  lock: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="10" width="14" height="10" rx="3"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/></svg>',
  message: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 5h16v12H10l-5 4z"/></svg>',
  unlock: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="10" width="14" height="10" rx="3"/><path d="M8 10V7a4 4 0 0 1 7.7-1.5"/></svg>',
};

function createCard() {
  const el = document.createElement('article');
  el.className = 'device';
  el.dataset.online = 'false';

  const shot = document.createElement('div');
  shot.className = 'device-shot';
  const canvas = document.createElement('canvas');
  canvas.width = 160;
  canvas.height = 90;
  const empty = document.createElement('p');
  empty.className = 'shot-empty';
  empty.textContent = 'در انتظار تصویر…';
  const online = document.createElement('span');
  online.className = 'device-online';
  const onlineDot = document.createElement('span');
  onlineDot.className = 'dot';
  const onlineText = document.createElement('span');
  online.append(onlineDot, onlineText);
  shot.append(canvas, empty, online);

  const body = document.createElement('div');
  body.className = 'device-body';
  const row = document.createElement('div');
  row.className = 'device-row';
  const avatar = document.createElement('span');
  avatar.className = 'avatar';
  const identity = document.createElement('div');
  identity.className = 'device-identity';
  const name = document.createElement('strong');
  name.className = 'device-name';
  const sub = document.createElement('span');
  sub.className = 'device-sub';
  identity.append(name, sub);
  const stateLabel = document.createElement('span');
  stateLabel.className = 'device-state';
  const dot = document.createElement('span');
  dot.className = 'dot';
  const stateText = document.createElement('span');
  stateLabel.append(dot, stateText);
  row.append(avatar, identity, stateLabel);

  const actions = document.createElement('div');
  actions.className = 'device-actions';
  const info = document.createElement('button');
  info.type = 'button';
  info.className = 'icon-btn';
  info.title = 'اطلاعات دستگاه';
  info.setAttribute('aria-label', 'اطلاعات دستگاه');
  info.innerHTML = ICONS.info;
  const lock = document.createElement('button');
  lock.type = 'button';
  lock.className = 'icon-btn';
  lock.title = 'قفل کلاس';
  lock.setAttribute('aria-label', 'قفل کلاس');
  lock.innerHTML = ICONS.lock;
  const message = document.createElement('button');
  message.type = 'button';
  message.className = 'icon-btn';
  message.title = 'پیام معلم';
  message.setAttribute('aria-label', 'پیام معلم');
  message.innerHTML = ICONS.message;
  const unlock = document.createElement('button');
  unlock.type = 'button';
  unlock.className = 'icon-btn';
  unlock.title = 'باز کردن دستگاه';
  unlock.setAttribute('aria-label', 'باز کردن دستگاه');
  unlock.innerHTML = ICONS.unlock;
  actions.append(info, lock, message, unlock);

  const feed = document.createElement('div');
  feed.className = 'device-feed';
  const tags = document.createElement('div');
  tags.className = 'device-tags';
  const commandLine = document.createElement('p');
  commandLine.className = 'command-result';
  const transfer = document.createElement('div');
  transfer.className = 'transfer';
  transfer.hidden = true;
  const bar = document.createElement('div');
  bar.className = 'transfer-bar';
  const fill = document.createElement('span');
  bar.append(fill);
  const transferText = document.createElement('p');
  transferText.className = 'transfer-text';
  transfer.append(bar, transferText);
  const helpLine = document.createElement('p');
  helpLine.className = 'device-help';
  helpLine.hidden = true;
  const lessonLine = document.createElement('p');
  lessonLine.className = 'device-lesson';
  lessonLine.hidden = true;
  const assignmentLine = document.createElement('p');
  assignmentLine.className = 'device-assignment';
  assignmentLine.hidden = true;
  const attendanceLine = document.createElement('p');
  attendanceLine.className = 'device-attendance';
  feed.append(
    tags,
    commandLine,
    transfer,
    lessonLine,
    assignmentLine,
    helpLine,
    attendanceLine
  );
  body.append(row, actions, feed);
  el.append(shot, body);
  return {
    el,
    canvas,
    empty,
    name,
    sub,
    tags,
    avatar,
    online,
    onlineText,
    stateText,
    info,
    lock,
    message,
    unlock,
    commandLine,
    transfer,
    fill,
    transferText,
    helpLine,
    lessonLine,
    assignmentLine,
    attendanceLine,
  };
}

function draw(canvas, device) {
  if (canvas.width !== device.width || canvas.height !== device.height) {
    canvas.width = device.width;
    canvas.height = device.height;
  }
  const context = canvas.getContext('2d');
  const image = context.createImageData(device.width, device.height);
  const rgb = device.rgb;
  for (let source = 0, target = 0; source < rgb.length; source += 3, target += 4) {
    image.data[target] = rgb[source];
    image.data[target + 1] = rgb[source + 1];
    image.data[target + 2] = rgb[source + 2];
    image.data[target + 3] = 255;
  }
  context.putImageData(image, 0, 0);
}

function render(view) {
  state.view = view;
  elements.consoleCode.textContent = view.class_code || '——';
  elements.manageCode.textContent = view.class_code || '——';
  elements.consoleSubtitle.textContent = view.devices.length
    ? `${view.devices.length.toLocaleString('fa-IR')} دستگاه در این کلاس؛ هر ثانیه تازه می‌شود.`
    : 'با پیوستن اولین دستگاه، این دیوار زنده می‌شود.';
  const online = view.devices.filter((device) => device.online).length;
  elements.onlineCount.textContent = online.toLocaleString('fa-IR');
  elements.devicesCount.textContent = `${view.devices.length.toLocaleString('fa-IR')} دستگاه`;
  elements.tableCount.textContent = `${view.devices.length.toLocaleString('fa-IR')} دستگاه`;
  for (const device of view.devices) {
    let card = cards.get(device.id);
    if (!card) {
      card = createCard();
      cards.set(device.id, card);
      elements.devices.append(card.el);
    }
    card.name.textContent = device.name;
    const info = device.info || null;
    card.sub.textContent = info && info.ip
      ? info.ip
      : device.id.slice(0, 8);
    card.avatar.textContent = device.name.trim().charAt(0) || '؟';
    card.tags.replaceChildren();
    if (info) {
      addTag(card.tags, info.room || 'بدون اتاق', 'room');
      if (info.user) addTag(card.tags, info.user, 'user');
      if (info.battery_percent !== null && info.battery_percent !== undefined) {
        addTag(card.tags, `باتری ${info.battery_percent.toLocaleString('fa-IR')}٪`, 'battery');
      }
      if (info.wifi_ssid) addTag(card.tags, `Wi‑Fi ${info.wifi_ssid}`, 'wifi');
      if (info.usb_count !== null && info.usb_count !== undefined) {
        addTag(card.tags, `USB ${info.usb_count.toLocaleString('fa-IR')}`, 'usb');
      }
    } else {
      addTag(card.tags, 'موجودی در راه', 'muted');
    }
    card.el.dataset.online = String(device.online);
    card.el.dataset.device = device.id;
    card.stateText.textContent = device.online ? 'آنلاین' : 'آفلاین';
    card.online.hidden = !device.online;
    card.onlineText.textContent = 'آنلاین';
    if (device.rgb && device.width > 0 && device.height > 0) {
      draw(card.canvas, device);
      card.empty.hidden = true;
    }
    card.commandLine.textContent = commandLine(device.command);
    card.helpLine.hidden = !device.help;
    if (device.help) {
      card.helpLine.textContent = `درخواست کمک: ${device.help.text}`;
    }
    card.attendanceLine.textContent = device.attendance
      ? `حضور ۲۴ ساعت: ${device.attendance.sessions.toLocaleString('fa-IR')} نشست، ${device.attendance.minutes.toLocaleString('fa-IR')} دقیقه`
      : '';
    const assignment = device.assignment;
    card.assignmentLine.hidden = !assignment;
    if (assignment) {
      const due = new Intl.DateTimeFormat('fa-IR', {
        dateStyle: 'short',
        timeStyle: 'short',
      }).format(new Date(Number(assignment.due_ms)));
      let answer = 'در راه';
      if (assignment.ok === true) {
        answer = 'رسید';
      } else if (assignment.ok === false) {
        answer = `دیر رسید یا نشد: ${assignment.detail}`;
      }
      card.assignmentLine.textContent = `تکلیف «${assignment.title}» — مهلت ${due} — ${answer}`;
    }
    card.lessonLine.hidden = !device.lesson;
    if (device.lesson) {
      card.lessonLine.textContent = device.lesson.ok
        ? `درس «${device.lesson.title}» — رسید`
        : `درس «${device.lesson.title}» — در راه یا خطا: ${device.lesson.detail}`;
    }
    card.transfer.hidden = !device.transfer;
    card.el.dataset.transfer = device.transfer ? device.transfer.state : '';
    if (device.transfer) {
      const percent = device.transfer.total === 0
        ? 0
        : Math.round((device.transfer.sent * 100) / device.transfer.total);
      card.fill.style.width = `${percent}%`;
      card.transferText.textContent = device.transfer.state === 'sending'
        ? `${device.transfer.name} — ${percent.toLocaleString('fa-IR')}٪`
        : device.transfer.state === 'done'
          ? `${device.transfer.name} — رسید`
          : `${device.transfer.name} — ناموفق: ${device.transfer.detail}`;
    }
    if (!card.bound) {
      card.bound = true;
      const send = async (kind, text) => {
        const invoke = tauriInvoke();
        if (!invoke) {
          return;
        }
        try {
          await invoke('device_command', { device: device.id, kind, text: text || '' });
        } catch (error) {
          showError(`فرمان نرفت: ${error}`);
        }
      };
      card.info.addEventListener('click', () => send('info', ''));
      card.lock.addEventListener('click', () => send('lock', ''));
      card.unlock.addEventListener('click', () => send('unlock', ''));
      card.message.addEventListener('click', () => openCompose(device, send));
      card.el.addEventListener('click', (event) => {
        if (event.target.closest('button')) return;
        openDrawer(device.id);
      });
    }
  }
  renderTable(view);
  renderReports(view);
  renderRooms(view);
  applyFilters();
  paintScreen(view.screen);
  if (state.drawer) updateDrawer(view);
}

/* A page share answers with `page=2 locked=0`; the card says that in Persian
   instead of showing the small wire text, and anything else stays as it is. */
function commandLine(command) {
  if (!command) return '';
  if (!command.ok) return `خطا: ${command.detail}`;
  const page = /^page=(\d+) locked=([01])$/.exec(command.detail);
  if (!page) return `پاسخ: ${command.detail}`;
  const number = Number(page[1]).toLocaleString('fa-IR');
  return page[2] === '1'
    ? `PDF — صفحهٔ ${number}، اسکرول با معلم`
    : `PDF — صفحهٔ ${number}، اسکرول آزاد`;
}

function addTag(parent, text, kind) {
  const tag = document.createElement('span');
  tag.className = `device-tag ${kind}`;
  tag.textContent = text;
  parent.append(tag);
}

function renderTable(view) {
  const rows = [];
  for (const device of view.devices) {
    const info = device.info || {};
    const tr = document.createElement('tr');
    tr.dataset.device = device.id;
    const name = document.createElement('td');
    const strong = document.createElement('strong');
    strong.textContent = device.name;
    const small = document.createElement('span');
    small.className = 'cell-sub ltr';
    small.textContent = device.id.slice(0, 8);
    name.append(strong, small);
    const user = document.createElement('td');
    user.textContent = [info.user, info.ip].filter(Boolean).join(' · ') || '—';
    const room = document.createElement('td');
    room.textContent = info.room || 'بدون اتاق';
    const status = document.createElement('td');
    const pill = document.createElement('span');
    pill.className = `status-pill ${device.online ? 'online' : 'offline'}`;
    pill.textContent = device.online ? 'آنلاین' : 'آفلاین';
    status.append(pill);
    const health = document.createElement('td');
    health.textContent = [
      info.battery_percent !== null && info.battery_percent !== undefined
        ? `${info.battery_percent.toLocaleString('fa-IR')}٪`
        : null,
      info.wifi_ssid || null,
    ].filter(Boolean).join(' · ') || '—';
    const attendance = document.createElement('td');
    attendance.textContent = device.attendance
      ? `${device.attendance.sessions.toLocaleString('fa-IR')} / ${device.attendance.minutes.toLocaleString('fa-IR')}د`
      : '—';
    const action = document.createElement('td');
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'row-open';
    button.textContent = 'باز کردن';
    button.addEventListener('click', () => openDrawer(device.id));
    action.append(button);
    tr.append(name, user, room, status, health, attendance, action);
    rows.push(tr);
  }
  if (!rows.length) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 7;
    td.className = 'cell-empty';
    td.textContent = 'هنوز دستگاهی ثبت نشده است.';
    tr.append(td);
    rows.push(tr);
  }
  elements.deviceTable.replaceChildren(...rows);
}

function renderReports(view) {
  let sessions = 0;
  let minutes = 0;
  for (const device of view.devices) {
    sessions += device.attendance ? device.attendance.sessions : 0;
    minutes += device.attendance ? device.attendance.minutes : 0;
  }
  elements.reportDevices.textContent = view.devices.length.toLocaleString('fa-IR');
  elements.reportOnline.textContent = view.devices
    .filter((device) => device.online)
    .length.toLocaleString('fa-IR');
  elements.reportSessions.textContent = sessions.toLocaleString('fa-IR');
  elements.reportMinutes.textContent = minutes.toLocaleString('fa-IR');
  const rows = [];
  for (const device of view.devices) {
    const tr = document.createElement('tr');
    const info = device.info || {};
    const cells = [
      device.name,
      info.room || 'بدون اتاق',
      device.attendance ? device.attendance.sessions.toLocaleString('fa-IR') : '۰',
      device.attendance ? device.attendance.minutes.toLocaleString('fa-IR') : '۰',
      device.online ? 'آنلاین' : 'آفلاین',
    ];
    for (const value of cells) {
      const td = document.createElement('td');
      td.textContent = value;
      tr.append(td);
    }
    rows.push(tr);
  }
  if (!rows.length) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    td.colSpan = 5;
    td.className = 'cell-empty';
    td.textContent = 'برای گزارش، اول یک دستگاه به کلاس بپیوندد.';
    tr.append(td);
    rows.push(tr);
  }
  elements.reportTable.replaceChildren(...rows);
}

function renderRooms(view) {
  const rooms = new Map();
  for (const device of view.devices) {
    const room = device.info && device.info.room ? device.info.room : 'بدون اتاق';
    rooms.set(room, (rooms.get(room) || 0) + 1);
  }
  const options = [new Option('همه', '')];
  for (const room of rooms.keys()) {
    options.push(new Option(room, room === 'بدون اتاق' ? '__none__' : room));
  }
  const selected = state.roomFilter;
  elements.roomFilter.replaceChildren(...options);
  const allowed = [...elements.roomFilter.options].some((option) => option.value === selected);
  elements.roomFilter.value = allowed ? selected : '';
  state.roomFilter = elements.roomFilter.value;
  const groups = [];
  for (const [room, count] of rooms) {
    const group = document.createElement('div');
    group.className = 'room-group';
    const title = document.createElement('strong');
    title.textContent = room;
    const value = document.createElement('span');
    value.textContent = `${count.toLocaleString('fa-IR')} دستگاه`;
    group.append(title, value);
    groups.push(group);
  }
  if (!groups.length) {
    const empty = document.createElement('p');
    empty.className = 'help';
    empty.textContent = 'هنوز اتاقی گزارش نشده است.';
    groups.push(empty);
  }
  elements.roomGroups.replaceChildren(...groups);
}

function applyFilters() {
  if (!state.view) return;
  const query = state.query.trim().toLowerCase();
  let visible = 0;
  for (const device of state.view.devices) {
    const info = device.info || {};
    const text = [
      device.name,
      device.id,
      info.hostname,
      info.user,
      info.ip,
      info.room,
      info.os,
    ].filter(Boolean).join(' ').toLowerCase();
    const room = info.room || 'بدون اتاق';
    const roomMatch = !state.roomFilter
      || (state.roomFilter === '__none__' ? room === 'بدون اتاق' : room === state.roomFilter);
    const match = (!query || text.includes(query))
      && (!state.onlineOnly || device.online)
      && roomMatch;
    const card = cards.get(device.id);
    if (card) card.el.hidden = !match;
    const row = [...elements.deviceTable.querySelectorAll('tr')]
      .find((item) => item.dataset.device === device.id);
    if (row) row.hidden = !match;
    if (match) visible += 1;
  }
  const total = state.view.devices.length;
  elements.devicesCount.textContent = total === visible
    ? `${total.toLocaleString('fa-IR')} دستگاه`
    : `${visible.toLocaleString('fa-IR')} از ${total.toLocaleString('fa-IR')}`;
  elements.devicesEmpty.hidden = visible > 0;
  if (total === 0) {
    elements.emptyTitle.textContent = 'هنوز دستگاهی نپیوسته است.';
    elements.emptyText.textContent = 'کد کلاس را به دانش‌آموزها بدهید؛ هر دستگاه با اولین اتصال اینجا ظاهر می‌شود.';
  } else if (visible === 0) {
    elements.emptyTitle.textContent = 'چیزی با این فیلتر پیدا نشد.';
    elements.emptyText.textContent = 'جستجو را پاک کنید یا فیلتر اتاق و آنلاین را بردارید.';
  }
}

function setLayout(value) {
  const layout = ['8', '12', '16'].includes(String(value)) ? String(value) : '12';
  state.layout = layout;
  elements.devices.className = `devices wall l${layout}`;
  for (const button of document.querySelectorAll('[data-layout]')) {
    button.classList.toggle('active', button.dataset.layout === layout);
  }
  try {
    localStorage.setItem('netsupp.layout', layout);
  } catch {
    // Private browsing can refuse storage; the layout still applies for this run.
  }
}

function showPage(name) {
  state.page = name;
  for (const section of document.querySelectorAll('.workspace-page')) {
    section.hidden = section.id !== `page-${name}`;
  }
  for (const button of document.querySelectorAll('.rail-item')) {
    const active = button.dataset.page === name;
    button.classList.toggle('active', active);
    if (active) button.setAttribute('aria-current', 'page');
    else button.removeAttribute('aria-current');
  }
}

function openDrawer(id) {
  const device = state.view && state.view.devices.find((item) => item.id === id);
  if (!device) return;
  state.drawer = id;
  updateDrawer(state.view);
  if (!elements.drawer.open) elements.drawer.showModal();
}

function closeDrawer() {
  state.drawer = null;
  if (elements.drawer.open) elements.drawer.close();
}

function updateDrawer(view) {
  const device = view.devices.find((item) => item.id === state.drawer);
  if (!device) {
    closeDrawer();
    return;
  }
  const info = device.info || {};
  elements.drawerName.textContent = device.name;
  elements.drawerSub.textContent = device.online ? 'آنلاین' : 'آفلاین';
  elements.drawerAvatar.textContent = device.name.trim().charAt(0) || '؟';
  elements.drawerAvatar.dataset.online = String(device.online);
  elements.drawerState.textContent = device.online ? 'آنلاین' : 'آفلاین';
  elements.drawerRoom.textContent = info.room || 'بدون اتاق';
  elements.drawerUser.textContent = info.user || '—';
  elements.drawerIp.textContent = info.ip || '—';
  elements.drawerOs.textContent = info.os || '—';
  elements.drawerBattery.textContent = info.battery_percent !== null && info.battery_percent !== undefined
    ? `${info.battery_percent.toLocaleString('fa-IR')}٪`
    : '—';
  elements.drawerWifi.textContent = info.wifi_ssid
    ? `${info.wifi_ssid}${info.wifi_signal !== null && info.wifi_signal !== undefined ? ` (${info.wifi_signal.toLocaleString('fa-IR')}٪)` : ''}`
    : '—';
  elements.drawerUsb.textContent = info.usb_count !== null && info.usb_count !== undefined
    ? `${info.usb_count.toLocaleString('fa-IR')} دستگاه`
    : '—';
  elements.drawerAttendance.textContent = device.attendance
    ? `${device.attendance.sessions.toLocaleString('fa-IR')} نشست، ${device.attendance.minutes.toLocaleString('fa-IR')} دقیقه`
    : '—';
  if (device.rgb && device.width > 0 && device.height > 0) {
    draw(elements.drawerCanvas, device);
    elements.drawerCanvas.hidden = false;
    elements.drawerShotEmpty.hidden = true;
  } else {
    const context = elements.drawerCanvas.getContext('2d');
    context.fillStyle = '#0b1120';
    context.fillRect(0, 0, elements.drawerCanvas.width, elements.drawerCanvas.height);
    elements.drawerCanvas.hidden = true;
    elements.drawerShotEmpty.hidden = false;
    elements.drawerShotEmpty.textContent = device.online ? 'در انتظار تصویر…' : 'دستگاه آفلاین است.';
  }
  for (const button of [elements.drawerInfo, elements.drawerLock, elements.drawerMessage, elements.drawerUnlock]) {
    button.disabled = !device.online;
    button.title = device.online ? '' : 'این فرمان فقط برای دستگاه آنلاین فرستاده می‌شود.';
  }
}

async function sendCommand(id, kind, text) {
  const invoke = tauriInvoke();
  if (!invoke) return;
  try {
    await invoke('device_command', { device: id, kind, text: text || '' });
  } catch (error) {
    showError(`فرمان نرفت: ${error}`);
  }
}

function techRow(parent, label, value) {
  const row = document.createElement('div');
  const dt = document.createElement('dt');
  const dd = document.createElement('dd');
  dt.textContent = label;
  dd.textContent = value || '—';
  row.append(dt, dd);
  parent.append(row);
}

function renderTechnician(data) {
  elements.techDevice.replaceChildren();
  elements.techApp.replaceChildren();
  elements.techAudit.replaceChildren();
  techRow(elements.techDevice, 'نام رایانه', data.hostname);
  techRow(elements.techDevice, 'سیستم‌عامل', data.os);
  techRow(elements.techDevice, 'IP', data.ip);
  techRow(elements.techDevice, 'کاربر', data.user);
  techRow(elements.techDevice, 'اتاق', data.room || 'بدون اتاق');
  techRow(elements.techDevice, 'باتری', data.battery_percent !== null && data.battery_percent !== undefined ? `${data.battery_percent.toLocaleString('fa-IR')}٪` : '—');
  techRow(elements.techDevice, 'Wi‑Fi', data.wifi_ssid || '—');
  techRow(elements.techDevice, 'USB', data.usb_count !== null && data.usb_count !== undefined ? `${data.usb_count.toLocaleString('fa-IR')} دستگاه` : '—');
  techRow(elements.techApp, 'نسخه', data.version);
  techRow(elements.techApp, 'ساخت', data.build);
  techRow(elements.techApp, 'دستگاه‌های ثبت‌شده', data.devices.toLocaleString('fa-IR'));
  techRow(elements.techApp, 'مسیر داده', data.data_dir);
  techRow(elements.techAudit, 'وضعیت زنجیره', data.audit);
  techRow(elements.techAudit, 'نوع', 'هش‌دار، فقط محلی');
}

async function refreshTechnician() {
  elements.techError.hidden = true;
  const invoke = tauriInvoke();
  if (!invoke) {
    elements.techError.hidden = false;
    elements.techError.textContent = 'این صفحه در اجرای مرورگری داده‌ای ندارد؛ برنامهٔ ویندوز را باز کنید.';
    return;
  }
  try {
    const data = await invoke('technician_state');
    state.tech = data;
    renderTechnician(data);
  } catch (error) {
    elements.techError.hidden = false;
    elements.techError.textContent = `خواندن وضعیت نشد: ${error}`;
  }
}

function showTechnician() {
  elements.setup.hidden = true;
  elements.done.hidden = true;
  elements.console.hidden = true;
  elements.technician.hidden = false;
  refreshTechnician();
}

async function refresh() {
  const invoke = tauriInvoke();
  if (!invoke) {
    return;
  }
  try {
    render(await invoke('console_state'));
  } catch {
    // The console may still be starting, or the window is closing; the last
    // frame stays on screen instead of flickering away.
  }
}

async function showConsole() {
  elements.setup.hidden = true;
  elements.done.hidden = true;
  elements.technician.hidden = true;
  elements.console.hidden = false;
  showPage(state.page || 'live');
  await refresh();
  if (!poll) {
    poll = setInterval(refresh, 1000);
  }
}

async function startTeacherConsole() {
  const invoke = tauriInvoke();
  if (!invoke) {
    return false;
  }
  try {
    await invoke('start_console');
    await showConsole();
    return true;
  } catch (error) {
    showError(`کنسول باز نشد: ${error}`);
    return false;
  }
}

async function submit() {
  if (!state.role) {
    showError('اول نقش این رایانه را انتخاب کنید.');
    return;
  }
  if (state.role === 'student' && !CODE.test(state.code)) {
    showError('کد کلاس باید شش کاراکتر لاتین یا رقم باشد، مثل ABC123.');
    elements.code.focus();
    return;
  }
  showError('');
  elements.next.disabled = true;
  const where = await persist();
  elements.next.disabled = false;
  if (where === null) {
    showError('ذخیره نشد؛ دوباره تلاش کنید.');
    return;
  }
  state.where = where;
  if (state.role === 'teacher' && tauriInvoke()) {
    await startTeacherConsole();
    return;
  }
  if (state.role === 'technician') {
    showTechnician();
    return;
  }
  finish();
}

elements.devices.addEventListener('click', (event) => {
  const card = event.target.closest('.device');
  if (!card || event.target.closest('button')) return;
  openDrawer(card.dataset.device);
});

for (const card of elements.roles) {
  card.addEventListener('click', () => {
    const input = card.querySelector('input');
    if (input) {
      input.checked = true;
    }
    choose(card.dataset.role);
  });
  card.querySelector('input').addEventListener('change', () => choose(card.dataset.role));
}

elements.code.addEventListener('input', () => {
  state.code = normalizeCode(elements.code.value);
  elements.code.value = state.code;
  paint();
});

elements.room.addEventListener('input', () => {
  state.room = elements.room.value;
});

elements.code.addEventListener('keydown', (event) => {
  if (event.key === 'Enter') {
    event.preventDefault();
    if (state.role && codeIsValid()) {
      submit();
    }
  }
});

elements.next.addEventListener('click', () => {
  submit();
});
elements.change.addEventListener('click', () => {
  reset();
});

elements.search.addEventListener('input', () => {
  state.query = elements.search.value;
  applyFilters();
});
elements.onlineFilter.addEventListener('click', () => {
  state.onlineOnly = !state.onlineOnly;
  elements.onlineFilter.classList.toggle('active', state.onlineOnly);
  elements.onlineFilter.setAttribute('aria-pressed', String(state.onlineOnly));
  applyFilters();
});
elements.roomFilter.addEventListener('change', () => {
  state.roomFilter = elements.roomFilter.value;
  applyFilters();
});

/* --- the teacher's screen, shared with the whole class --------------- */

function paintScreen(screen) {
  if (!screen) return;
  const devices = Number(screen.devices || 0);
  const frames = Number(screen.frames || 0);
  elements.shareScreen.setAttribute('aria-pressed', String(Boolean(screen.sharing)));
  elements.shareScreen.classList.toggle('active', Boolean(screen.sharing));
  elements.shareScreenLabel.textContent = screen.sharing
    ? 'اشتراک صفحه روشن است'
    : 'اشتراک صفحهٔ معلم';
  if (screen.sharing) {
    elements.shareScreenStatus.textContent = `${frames.toLocaleString('fa-IR')} تصویر برای ${devices.toLocaleString('fa-IR')} دستگاه رفته؛ دستگاه تازه از تصویر بعدی همین صفحه را می‌بیند.`;
  } else if (frames > 0 || devices > 0) {
    elements.shareScreenStatus.textContent = `اشتراک تمام شد؛ ${devices.toLocaleString('fa-IR')} دستگاه خبردار شد.`;
  } else {
    elements.shareScreenStatus.textContent = '';
  }
}

elements.shareScreen.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  if (!invoke) {
    elements.shareScreenStatus.textContent = 'این دکمه در برنامهٔ ویندوز کار می‌کند؛ مرورگر صفحهٔ این رایانه را نمی‌بیند.';
    return;
  }
  const on = elements.shareScreen.getAttribute('aria-pressed') !== 'true';
  elements.shareScreen.disabled = true;
  try {
    paintScreen(await invoke('screen_share', { on }));
  } catch (error) {
    elements.shareScreenStatus.textContent = `اشتراک نشد: ${error}`;
  }
  elements.shareScreen.disabled = false;
});
for (const button of document.querySelectorAll('[data-layout]')) {
  button.addEventListener('click', () => setLayout(button.dataset.layout));
}
for (const button of document.querySelectorAll('.rail-item')) {
  button.addEventListener('click', () => showPage(button.dataset.page));
}

elements.drawerClose.addEventListener('click', closeDrawer);
elements.drawer.addEventListener('click', (event) => {
  if (event.target === elements.drawer) closeDrawer();
});
elements.drawerInfo.addEventListener('click', () => state.drawer && sendCommand(state.drawer, 'info', ''));
elements.drawerLock.addEventListener('click', () => state.drawer && sendCommand(state.drawer, 'lock', ''));
elements.drawerUnlock.addEventListener('click', () => state.drawer && sendCommand(state.drawer, 'unlock', ''));
elements.drawerMessage.addEventListener('click', () => {
  const device = state.view && state.view.devices.find((item) => item.id === state.drawer);
  if (device) openCompose(device, (kind, text) => sendCommand(device.id, kind, text));
});

elements.techRefresh.addEventListener('click', refreshTechnician);
elements.techChange.addEventListener('click', reset);
elements.techCopy.addEventListener('click', async () => {
  if (!state.tech || !state.tech.data_dir) return;
  try {
    await navigator.clipboard.writeText(state.tech.data_dir);
    elements.techCopy.textContent = 'کپی شد';
    setTimeout(() => { elements.techCopy.textContent = 'کپی مسیر داده'; }, 1400);
  } catch {
    elements.techError.hidden = false;
    elements.techError.textContent = 'کپی نشد؛ مسیر را از فهرست بالا بردارید.';
  }
});

elements.sendLesson.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  if (!invoke) {
    return;
  }
  const title = elements.lessonTitle.value.trim();
  const text = elements.lessonText.value.trim();
  if (!title || !text) {
    elements.lessonStatus.textContent = 'عنوان و متن درس را پر کنید.';
    return;
  }
  elements.lessonStatus.textContent = 'در حال فرستادن درس…';
  try {
    const count = await invoke('lesson_to_online', { title, text });
    elements.lessonStatus.textContent = `درس به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
    elements.lessonTitle.value = '';
    elements.lessonText.value = '';
    await refresh();
  } catch (error) {
    elements.lessonStatus.textContent = `درس نرفت: ${error}`;
  }
});

elements.sendAssignment.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  if (!invoke) {
    return;
  }
  const when = elements.assignmentDue.value;
  const dueMs = when ? new Date(when).getTime() : NaN;
  if (!Number.isFinite(dueMs)) {
    elements.assignmentStatus.textContent = 'اول مهلت را انتخاب کنید.';
    return;
  }
  const title = elements.assignmentTitle.value.trim();
  const text = elements.assignmentText.value.trim();
  if (!title || !text) {
    elements.assignmentStatus.textContent = 'عنوان و متن تکلیف را پر کنید.';
    return;
  }
  elements.assignmentStatus.textContent = 'در حال فرستادن تکلیف…';
  try {
    const count = await invoke('assignment_to_online', { title, text, dueMs });
    elements.assignmentStatus.textContent = `تکلیف به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
    elements.assignmentTitle.value = '';
    elements.assignmentText.value = '';
    await refresh();
  } catch (error) {
    elements.assignmentStatus.textContent = `تکلیف نرفت: ${error}`;
  }
});

/* --- choosing files: the Windows dialog, and dragging one in --------- */

function humanSize(bytes) {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  if (bytes < 1024) return `${bytes.toLocaleString('fa-IR')} بایت`;
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toLocaleString('fa-IR', { maximumFractionDigits: 1 })} کیلوبایت`;
  }
  return `${(bytes / (1024 * 1024)).toLocaleString('fa-IR', { maximumFractionDigits: 1 })} مگابایت`;
}

function slotStatus(kind) {
  return kind === 'pdf' ? elements.pdfStatus : elements.sendStatus;
}

async function setFile(kind, path) {
  const invoke = tauriInvoke();
  if (!invoke || !path) return;
  try {
    const facts = await invoke('file_facts', { path });
    if (kind === 'pdf' && !facts.pdf) {
      elements.pdfStatus.textContent = 'این فایل PDF نیست؛ برای فایل‌های دیگر کارت «ارسال فایل» را ببینید.';
      return;
    }
    state.files[kind] = { path, name: facts.name, size: facts.size, pdf: facts.pdf };
    if (kind === 'pdf') {
      elements.pdfName.textContent = facts.name;
      elements.pdfSize.textContent = humanSize(facts.size);
      elements.pdfPicked.hidden = false;
      elements.pdfDrop.hidden = true;
      elements.pdfOpen.disabled = false;
      elements.pdfStatus.textContent = '';
    } else {
      elements.fileName.textContent = facts.name;
      elements.fileSize.textContent = humanSize(facts.size);
      elements.filePicked.hidden = false;
      elements.fileDrop.hidden = true;
      elements.sendFile.disabled = false;
      elements.sendStatus.textContent = '';
    }
  } catch (error) {
    slotStatus(kind).textContent = `فایل خوانده نشد: ${error}`;
  }
}

function clearFile(kind) {
  state.files[kind] = null;
  if (kind === 'pdf') {
    elements.pdfPicked.hidden = true;
    elements.pdfDrop.hidden = false;
    elements.pdfOpen.disabled = true;
    elements.pdfStatus.textContent = '';
  } else {
    elements.filePicked.hidden = true;
    elements.fileDrop.hidden = false;
    elements.sendFile.disabled = true;
    elements.sendStatus.textContent = '';
  }
}

async function chooseFile(kind) {
  const invoke = tauriInvoke();
  if (!invoke) {
    slotStatus(kind).textContent = 'انتخاب فایل در برنامهٔ ویندوز انجام می‌شود؛ مرورگر مسیر فایل را نمی‌بیند.';
    return;
  }
  try {
    const path = await invoke('pick_file');
    if (path) await setFile(kind, path);
  } catch (error) {
    slotStatus(kind).textContent = `پنجرهٔ انتخاب باز نشد: ${error}`;
  }
}

function highlightDrop(on) {
  for (const zone of [elements.fileDrop, elements.pdfDrop]) {
    zone.classList.toggle('over', on);
  }
}

/* Tauri hands a real Windows path for a dropped file, which is what the
   console sends; a plain browser only has a File object and no path, so the
   zones say so instead of pretending. */
function wireNativeDrop() {
  const api = window.__TAURI__ && window.__TAURI__.webviewWindow;
  const view = api && typeof api.getCurrentWebview === 'function' ? api.getCurrentWebview() : null;
  if (!view || typeof view.onDragDropEvent !== 'function') return;
  view.onDragDropEvent((event) => {
    const payload = event.payload || {};
    if (payload.type === 'over' || payload.type === 'enter') {
      highlightDrop(true);
      return;
    }
    if (payload.type === 'leave') {
      highlightDrop(false);
      return;
    }
    if (payload.type !== 'drop') return;
    highlightDrop(false);
    const path = Array.isArray(payload.paths) ? payload.paths[0] : null;
    if (!path) return;
    const kind = path.toLowerCase().endsWith('.pdf') ? 'pdf' : 'file';
    setFile(kind, path);
  });
}

for (const [kind, zone] of [['file', elements.fileDrop], ['pdf', elements.pdfDrop]]) {
  zone.addEventListener('click', () => chooseFile(kind));
  zone.addEventListener('keydown', (event) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      chooseFile(kind);
    }
  });
  zone.addEventListener('dragover', (event) => {
    event.preventDefault();
    zone.classList.add('over');
  });
  zone.addEventListener('dragleave', () => zone.classList.remove('over'));
  zone.addEventListener('drop', (event) => {
    event.preventDefault();
    zone.classList.remove('over');
    const file = event.dataTransfer && event.dataTransfer.files && event.dataTransfer.files[0];
    if (!file) return;
    if (!tauriInvoke()) {
      slotStatus(kind).textContent = 'مرورگر مسیر فایل را نمی‌دهد؛ همین فایل را در برنامهٔ ویندوز رها کنید.';
    }
  });
}

elements.fileClear.addEventListener('click', () => clearFile('file'));
elements.pdfClear.addEventListener('click', () => clearFile('pdf'));

elements.sendFile.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  const file = state.files.file;
  if (!invoke || !file) return;
  elements.sendFile.disabled = true;
  elements.sendStatus.textContent = 'در حال فرستادن…';
  try {
    const count = await invoke('send_file_to_online', { path: file.path });
    elements.sendStatus.textContent = `«${file.name}» به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
    await refresh();
  } catch (error) {
    elements.sendStatus.textContent = `نفرستاد: ${error}`;
  }
  elements.sendFile.disabled = false;
});

/* --- the pdf reader: the teacher's page, or a free scroll ------------ */

function showPdfPage(page) {
  const file = state.files.pdf;
  if (!file) return;
  const next = Math.max(1, Math.round(Number(page) || 1));
  state.pdf.page = next;
  elements.pdfPage.value = String(next);
  const core = window.__TAURI__ && window.__TAURI__.core;
  const src = core && typeof core.convertFileSrc === 'function'
    ? core.convertFileSrc(file.path)
    : '';
  if (!src) {
    elements.pdfWait.hidden = false;
    elements.pdfWait.textContent = 'خواندن PDF فقط در برنامهٔ ویندوز انجام می‌شود.';
    return;
  }
  elements.pdfWait.hidden = false;
  elements.pdfWait.textContent = 'در حال خواندن PDF…';
  // The query makes the viewer load that page instead of keeping the one it
  // already has; the fragment is what Edge's viewer reads.
  elements.pdfFrame.src = `${src}?p=${next}#page=${next}`;
}

function openPdfReader() {
  const file = state.files.pdf;
  if (!file) return;
  elements.pdfReaderTitle.textContent = file.name;
  elements.pdfReaderStatus.textContent = '';
  state.pdf.shared = false;
  elements.pdfSync.disabled = true;
  elements.pdfStop.disabled = true;
  showPdfPage(1);
  if (!elements.pdfReader.open) elements.pdfReader.showModal();
}

async function syncPdf() {
  const invoke = tauriInvoke();
  const file = state.files.pdf;
  if (!invoke || !file) return null;
  const locked = elements.pdfLock.checked;
  try {
    const count = await invoke('pdf_to_online', {
      path: file.path,
      page: state.pdf.page,
      locked,
    });
    elements.pdfReaderStatus.textContent = `صفحهٔ ${state.pdf.page.toLocaleString('fa-IR')} — ${locked ? 'اسکرول با معلم' : 'اسکرول آزاد'} — ${count.toLocaleString('fa-IR')} دستگاه.`;
    return count;
  } catch (error) {
    elements.pdfReaderStatus.textContent = `همگام‌سازی نشد: ${error}`;
    return null;
  }
}

elements.pdfOpen.addEventListener('click', openPdfReader);
elements.pdfPrev.addEventListener('click', () => showPdfPage(state.pdf.page - 1));
elements.pdfNext.addEventListener('click', () => showPdfPage(state.pdf.page + 1));
elements.pdfPage.addEventListener('change', () => showPdfPage(elements.pdfPage.value));
elements.pdfLock.addEventListener('change', () => {
  if (state.pdf.shared) syncPdf();
});
elements.pdfSync.addEventListener('click', syncPdf);
elements.pdfStop.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  if (!invoke) return;
  try {
    const told = await invoke('pdf_stop');
    state.pdf.shared = false;
    elements.pdfSync.disabled = true;
    elements.pdfStop.disabled = true;
    elements.pdfStatus.textContent = '';
    elements.pdfReaderStatus.textContent = `اشتراک تمام شد؛ ${told.toLocaleString('fa-IR')} دستگاه خبردار شد.`;
  } catch (error) {
    elements.pdfReaderStatus.textContent = `اشتراک تمام نشد: ${error}`;
  }
});
elements.pdfClose.addEventListener('click', () => elements.pdfReader.close());
elements.pdfReader.addEventListener('click', (event) => {
  if (event.target === elements.pdfReader) elements.pdfReader.close();
});
elements.pdfFrame.addEventListener('load', () => {
  elements.pdfWait.hidden = true;
});

elements.pdfSend.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  const file = state.files.pdf;
  if (!invoke || !file) return;
  elements.pdfSend.disabled = true;
  elements.pdfReaderStatus.textContent = 'در حال فرستادن فایل…';
  try {
    const count = await invoke('send_file_to_online', { path: file.path });
    state.pdf.shared = true;
    elements.pdfSync.disabled = false;
    elements.pdfStop.disabled = false;
    await syncPdf();
    elements.pdfStatus.textContent = `PDF به ${count.toLocaleString('fa-IR')} دستگاه رسید؛ خوانندهٔ دانش‌آموز باز است.`;
    await refresh();
  } catch (error) {
    elements.pdfReaderStatus.textContent = `PDF نرفت: ${error}`;
  }
  elements.pdfSend.disabled = false;
});

wireNativeDrop();

function openCompose(device, send) {
  composeTarget = send;
  elements.composeDevice.textContent = `${device.name} — ${device.id}`;
  elements.composeText.value = '';
  elements.compose.showModal();
  elements.composeText.focus();
}

elements.composeSend.addEventListener('click', async (event) => {
  event.preventDefault();
  const text = elements.composeText.value.trim();
  if (!text) {
    elements.composeText.focus();
    return;
  }
  const send = composeTarget;
  composeTarget = null;
  elements.compose.close();
  if (send) {
    await send('message', text);
  }
});

elements.compose.addEventListener('close', () => {
  if (composeTarget) {
    elements.composeText.value = '';
    composeTarget = null;
  }
});

async function bootstrap() {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const saved = await invoke('read_setup');
      if (saved && saved.role) {
        if (saved.role === 'teacher' && (await startTeacherConsole())) {
          return;
        }
        showSaved(saved.role, saved.code, 'از settings.json همین رایانه خوانده شد.', saved.room);
        return;
      }
    } catch {
      // A first run with no settings file is normal; the screen stays open.
    }
  } else {
    const saved = readBrowser();
    if (saved) {
      showSaved(saved.role, saved.code, 'از حافظهٔ همین مرورگر خوانده شد.', saved.room);
      return;
    }
  }
  paint();
}

setLayout(state.layout);
elements.onlineFilter.classList.remove('active');
elements.onlineFilter.setAttribute('aria-pressed', 'false');
bootstrap();
