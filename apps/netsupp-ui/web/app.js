'use strict';

/* NetSupp Classroom — the first screen.
   Inside the program the choice is written into `settings.json` by the two
   Tauri commands `read_setup` and `save_setup`, so it is the same file the
   rest of the program reads. Opened as a plain page (for development and for
   the screenshots), it falls back to this browser's storage and says so. */

const KEY = 'netsupp.setup.v2';

const $ = (selector) => document.querySelector(selector);

function $$(selector) {
  return Array.from(document.querySelectorAll(selector));
}

const elements = {
  setup: $('#setup'),
  done: $('#done'),
  roles: $$('.role'),
  room: $('#room'),
  error: $('#form-error'),
  next: $('#continue'),
  change: $('#change'),
  doneTitle: $('#done-title'),
  doneText: $('#done-text'),
  doneRole: $('#done-role'),
  doneNext: $('#done-next'),
  doneWhere: $('#done-where'),
  console: $('#console'),
  consoleSubtitle: $('#console-subtitle'),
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
  assignmentDuePicker: $('#assignment-due-picker'),
  assignmentCalendar: $('#assignment-calendar'),
  assignmentCalendarPopover: $('#assignment-calendar-popover'),
  jalaliPrev: $('#jalali-prev'),
  jalaliNext: $('#jalali-next'),
  jalaliMonth: $('#jalali-month'),
  jalaliYear: $('#jalali-year'),
  jalaliDays: $('#jalali-days'),
  jalaliHour: $('#jalali-hour'),
  jalaliMinute: $('#jalali-minute'),
  jalaliToday: $('#jalali-today'),
  jalaliClear: $('#jalali-clear'),
  jalaliConfirm: $('#jalali-confirm'),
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
};

const state = {
  role: null,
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

/* --- Jalali dates ---------------------------------------------------
   The teacher's deadline is chosen and written in the Persian calendar,
   while the wire keeps epoch milliseconds. The conversion is the standard
   arithmetic Jalali algorithm; no extra library is shipped with the
   window. */

const JALALI_MONTHS = [
  'فروردین',
  'اردیبهشت',
  'خرداد',
  'تیر',
  'مرداد',
  'شهریور',
  'مهر',
  'آبان',
  'آذر',
  'دی',
  'بهمن',
  'اسفند',
];
const JALALI_BREAKS = [
  -61, 9, 38, 199, 426, 686, 756, 818, 1111, 1181, 1210, 1635, 2060, 2097, 2192,
  2262, 2324, 2394, 2456, 3178,
];
const jalaliPicker = {
  viewYear: 0,
  viewMonth: 0,
  year: 0,
  month: 0,
  day: 0,
  hour: 23,
  minute: 59,
  selected: false,
};

function jalaliDiv(a, b) {
  return Math.trunc(a / b);
}

function jalaliMod(a, b) {
  return a - Math.trunc(a / b) * b;
}

function jalaliCalendar(year, withoutLeap) {
  let leapJ = -14;
  let previous = JALALI_BREAKS[0];
  let jump = 0;
  if (year < previous || year >= JALALI_BREAKS[JALALI_BREAKS.length - 1]) {
    throw new RangeError('سال شمسی خارج از محدوده است');
  }
  for (let index = 1; index < JALALI_BREAKS.length; index += 1) {
    const current = JALALI_BREAKS[index];
    jump = current - previous;
    if (year < current) break;
    leapJ += jalaliDiv(jump, 33) * 8 + jalaliDiv(jalaliMod(jump, 33), 4);
    previous = current;
  }
  let n = year - previous;
  leapJ += jalaliDiv(n, 33) * 8 + jalaliDiv(jalaliMod(n, 33) + 3, 4);
  if (jalaliMod(jump, 33) === 4 && jump - n === 4) leapJ += 1;
  const gregorianYear = year + 621;
  const leapG =
    jalaliDiv(gregorianYear, 4) -
    jalaliDiv((jalaliDiv(gregorianYear, 100) + 1) * 3, 4) -
    150;
  const march = 20 + leapJ - leapG;
  let leap = 0;
  if (!withoutLeap) {
    if (jump - n < 6) n = n - jump + jalaliDiv(jump + 4, 33) * 33;
    leap = jalaliMod(jalaliMod(n + 1, 33) - 1, 4);
    if (leap === -1) leap = 4;
  }
  return { leap, gregorianYear, march };
}

function gregorianToJdn(year, month, day) {
  let value =
    jalaliDiv((year + jalaliDiv(month - 8, 6) + 100100) * 1461, 4) +
    jalaliDiv(153 * jalaliMod(month + 9, 12) + 2, 5) +
    day -
    34840408;
  value -=
    jalaliDiv(jalaliDiv(year + 100100 + jalaliDiv(month - 8, 6), 100) * 3, 4) - 752;
  return value;
}

function jdnToGregorian(jdn) {
  let value = 4 * jdn + 139361631;
  value += jalaliDiv(jalaliDiv(4 * jdn + 183187720, 146097) * 3, 4) * 4 - 3908;
  const index = jalaliDiv(jalaliMod(value, 1461), 4) * 5 + 308;
  const day = jalaliDiv(jalaliMod(index, 153), 5) + 1;
  const month = jalaliMod(jalaliDiv(index, 153), 12) + 1;
  const year = jalaliDiv(value, 1461) - 100100 + jalaliDiv(8 - month, 6);
  return { year, month, day };
}

function jalaliToJdn(year, month, day) {
  const calendar = jalaliCalendar(year, true);
  return (
    gregorianToJdn(calendar.gregorianYear, 3, calendar.march) +
    (month - 1) * 31 -
    jalaliDiv(month, 7) * (month - 7) +
    day -
    1
  );
}

function jdnToJalali(jdn) {
  const gregorianYear = jdnToGregorian(jdn).year;
  let year = gregorianYear - 621;
  const calendar = jalaliCalendar(year, false);
  const firstFarvardin = gregorianToJdn(
    gregorianYear,
    3,
    calendar.march,
  );
  let k = jdn - firstFarvardin;
  if (k >= 0) {
    if (k <= 185) {
      return { year, month: 1 + jalaliDiv(k, 31), day: jalaliMod(k, 31) + 1 };
    }
    k -= 186;
  } else {
    year -= 1;
    k += 179;
    if (calendar.leap === 1) k += 1;
  }
  return { year, month: 7 + jalaliDiv(k, 30), day: jalaliMod(k, 30) + 1 };
}

function jalaliMonthDays(year, month) {
  if (month <= 6) return 31;
  if (month <= 11) return 30;
  return jalaliCalendar(year, false).leap === 0 ? 30 : 29;
}

function dateToJalali(date) {
  return jdnToJalali(
    gregorianToJdn(date.getFullYear(), date.getMonth() + 1, date.getDate()),
  );
}

function jalaliToDate(year, month, day, hour, minute) {
  const gregorian = jdnToGregorian(jalaliToJdn(year, month, day));
  return new Date(
    gregorian.year,
    gregorian.month - 1,
    gregorian.day,
    hour,
    minute,
    0,
    0,
  );
}

function persianDigits(value) {
  return String(value).replace(/[0-9]/g, (digit) => '۰۱۲۳۴۵۶۷۸۹'[Number(digit)]);
}

function latinDigits(value) {
  return String(value)
    .replace(/[۰-۹]/g, (digit) => String(digit.charCodeAt(0) - 0x06f0))
    .replace(/[٠-٩]/g, (digit) => String(digit.charCodeAt(0) - 0x0660));
}

function padTwo(value) {
  return String(value).padStart(2, '0');
}

function jalaliStamp(year, month, day, hour, minute) {
  return `${persianDigits(year)}/${persianDigits(padTwo(month))}/${persianDigits(
    padTwo(day),
  )} ${persianDigits(padTwo(hour))}:${persianDigits(padTwo(minute))}`;
}

function formatJalaliDateTime(ms) {
  const date = new Date(Number(ms));
  if (!Number.isFinite(Number(ms)) || Number.isNaN(date.getTime())) return '—';
  const jalali = dateToJalali(date);
  return jalaliStamp(
    jalali.year,
    jalali.month,
    jalali.day,
    date.getHours(),
    date.getMinutes(),
  );
}

function parseJalaliInput(text) {
  const normalized = latinDigits(String(text || ''))
    .trim()
    .replace(/[.\-]/g, '/')
    .replace(/[：]/g, ':');
  const match = normalized.match(
    /^(\d{4})\/(\d{1,2})\/(\d{1,2})(?:\s+(\d{1,2}):(\d{1,2}))?$/,
  );
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = match[4] === undefined ? 23 : Number(match[4]);
  const minute = match[5] === undefined ? 59 : Number(match[5]);
  if (year < 1200 || year > 1700 || month < 1 || month > 12) return null;
  if (day < 1 || day > jalaliMonthDays(year, month)) return null;
  if (hour > 23 || minute > 59) return null;
  const date = jalaliToDate(year, month, day, hour, minute);
  if (Number.isNaN(date.getTime())) return null;
  return { year, month, day, hour, minute, date, ms: date.getTime() };
}

function calendarSelect(year, month, day, hour, minute) {
  jalaliPicker.year = year;
  jalaliPicker.month = month;
  jalaliPicker.day = day;
  jalaliPicker.hour = hour;
  jalaliPicker.minute = minute;
  jalaliPicker.selected = true;
}

function calendarShowAt(year, month) {
  jalaliPicker.viewYear = year;
  jalaliPicker.viewMonth = month;
}

function calendarOpen() {
  elements.jalaliHour.removeAttribute('aria-invalid');
  elements.jalaliMinute.removeAttribute('aria-invalid');
  const typed = parseJalaliInput(elements.assignmentDue.value);
  const now = new Date();
  if (typed) {
    calendarSelect(typed.year, typed.month, typed.day, typed.hour, typed.minute);
    calendarShowAt(typed.year, typed.month);
  } else {
    const today = dateToJalali(now);
    calendarSelect(today.year, today.month, today.day, 23, 59);
    calendarShowAt(today.year, today.month);
  }
  elements.assignmentCalendarPopover.hidden = false;
  elements.assignmentCalendar.setAttribute('aria-expanded', 'true');
  renderCalendar();
  elements.jalaliConfirm.focus();
}

function calendarClose() {
  elements.assignmentCalendarPopover.hidden = true;
  elements.assignmentCalendar.setAttribute('aria-expanded', 'false');
}

function calendarToggle() {
  if (elements.assignmentCalendarPopover.hidden) {
    calendarOpen();
  } else {
    calendarClose();
  }
}

function calendarSyncTime() {
  const hour = Number(latinDigits(elements.jalaliHour.value));
  const minute = Number(latinDigits(elements.jalaliMinute.value));
  if (Number.isInteger(hour) && hour >= 0 && hour <= 23) {
    jalaliPicker.hour = hour;
  }
  if (Number.isInteger(minute) && minute >= 0 && minute <= 59) {
    jalaliPicker.minute = minute;
  }
}

function renderCalendar() {
  if (!jalaliPicker.viewYear || !jalaliPicker.viewMonth) return;
  elements.jalaliMonth.value = String(jalaliPicker.viewMonth);
  elements.jalaliYear.value = persianDigits(jalaliPicker.viewYear);
  elements.jalaliDays.replaceChildren();

  const length = jalaliMonthDays(jalaliPicker.viewYear, jalaliPicker.viewMonth);
  const first = jalaliToDate(jalaliPicker.viewYear, jalaliPicker.viewMonth, 1, 0, 0);
  const offset = (first.getDay() + 1) % 7;
  for (let blank = 0; blank < offset; blank += 1) {
    const cell = document.createElement('span');
    cell.className = 'jalali-blank';
    cell.setAttribute('aria-hidden', 'true');
    elements.jalaliDays.append(cell);
  }

  const today = dateToJalali(new Date());
  for (let day = 1; day <= length; day += 1) {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'jalali-day';
    button.textContent = persianDigits(day);
    button.dataset.day = String(day);
    const isSelected =
      jalaliPicker.selected &&
      jalaliPicker.year === jalaliPicker.viewYear &&
      jalaliPicker.month === jalaliPicker.viewMonth &&
      jalaliPicker.day === day;
    const isToday =
      today.year === jalaliPicker.viewYear &&
      today.month === jalaliPicker.viewMonth &&
      today.day === day;
    if (isSelected) button.classList.add('selected');
    if (isToday) button.classList.add('today');
    button.setAttribute('aria-pressed', String(isSelected));
    button.addEventListener('click', () => {
      calendarSyncTime();
      calendarSelect(
        jalaliPicker.viewYear,
        jalaliPicker.viewMonth,
        day,
        jalaliPicker.hour,
        jalaliPicker.minute,
      );
      renderCalendar();
    });
    elements.jalaliDays.append(button);
  }

  elements.jalaliHour.value = persianDigits(padTwo(jalaliPicker.hour));
  elements.jalaliMinute.value = persianDigits(padTwo(jalaliPicker.minute));
  elements.jalaliConfirm.disabled = !jalaliPicker.selected;
}

function calendarStep(step) {
  let year = jalaliPicker.viewYear;
  let month = jalaliPicker.viewMonth + step;
  if (month < 1) {
    month = 12;
    year -= 1;
  } else if (month > 12) {
    month = 1;
    year += 1;
  }
  if (year < 1200 || year > 1700) return;
  jalaliPicker.selected = false;
  calendarShowAt(year, month);
  renderCalendar();
}

function calendarConfirm() {
  calendarSyncTime();
  if (!jalaliPicker.selected) return;
  const hour = Number(latinDigits(elements.jalaliHour.value));
  const minute = Number(latinDigits(elements.jalaliMinute.value));
  if (
    !Number.isInteger(hour) ||
    hour < 0 ||
    hour > 23 ||
    !Number.isInteger(minute) ||
    minute < 0 ||
    minute > 59
  ) {
    elements.jalaliHour.setAttribute('aria-invalid', 'true');
    elements.jalaliMinute.setAttribute('aria-invalid', 'true');
    return;
  }
  elements.jalaliHour.removeAttribute('aria-invalid');
  elements.jalaliMinute.removeAttribute('aria-invalid');
  elements.assignmentDue.value = jalaliStamp(
    jalaliPicker.year,
    jalaliPicker.month,
    jalaliPicker.day,
    hour,
    minute,
  );
  elements.assignmentDue.removeAttribute('aria-invalid');
  calendarClose();
  elements.assignmentDue.focus();
}

function calendarToday() {
  const today = dateToJalali(new Date());
  calendarSyncTime();
  calendarSelect(today.year, today.month, today.day, jalaliPicker.hour, jalaliPicker.minute);
  calendarShowAt(today.year, today.month);
  renderCalendar();
}

function calendarClear() {
  elements.assignmentDue.value = '';
  elements.assignmentDue.removeAttribute('aria-invalid');
  elements.jalaliHour.removeAttribute('aria-invalid');
  elements.jalaliMinute.removeAttribute('aria-invalid');
  jalaliPicker.selected = false;
  calendarClose();
  elements.assignmentDue.focus();
}

function wireJalaliPicker() {
  for (let month = 1; month <= 12; month += 1) {
    const option = document.createElement('option');
    option.value = String(month);
    option.textContent = JALALI_MONTHS[month - 1];
    elements.jalaliMonth.append(option);
  }
  elements.assignmentCalendar.addEventListener('click', calendarToggle);
  elements.jalaliPrev.addEventListener('click', () => calendarStep(-1));
  elements.jalaliNext.addEventListener('click', () => calendarStep(1));
  elements.jalaliMonth.addEventListener('change', () => {
    jalaliPicker.selected = false;
    jalaliPicker.viewMonth = Number(elements.jalaliMonth.value);
    renderCalendar();
  });
  elements.jalaliYear.addEventListener('change', () => {
    const year = Number(latinDigits(elements.jalaliYear.value));
    if (Number.isInteger(year) && year >= 1200 && year <= 1700) {
      jalaliPicker.selected = false;
      jalaliPicker.viewYear = year;
      renderCalendar();
    } else {
      renderCalendar();
    }
  });
  elements.jalaliToday.addEventListener('click', calendarToday);
  elements.jalaliClear.addEventListener('click', calendarClear);
  elements.jalaliConfirm.addEventListener('click', calendarConfirm);
  elements.assignmentDue.addEventListener('input', () => {
    elements.assignmentDue.removeAttribute('aria-invalid');
  });
  elements.assignmentDue.addEventListener('change', () => {
    const typed = parseJalaliInput(elements.assignmentDue.value);
    if (typed) {
      elements.assignmentDue.value = jalaliStamp(
        typed.year,
        typed.month,
        typed.day,
        typed.hour,
        typed.minute,
      );
      elements.assignmentDue.removeAttribute('aria-invalid');
    } else if (elements.assignmentDue.value.trim()) {
      elements.assignmentDue.setAttribute('aria-invalid', 'true');
    }
  });
  elements.assignmentDue.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      calendarOpen();
    }
  });
  document.addEventListener('click', (event) => {
    if (
      !elements.assignmentCalendarPopover.hidden &&
      !elements.assignmentDuePicker.contains(event.target)
    ) {
      calendarClose();
    }
  });
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && !elements.assignmentCalendarPopover.hidden) {
      calendarClose();
      elements.assignmentCalendar.focus();
    }
  });
}

wireJalaliPicker();

function tauriInvoke() {
  const tauri = window.__TAURI__;
  return tauri && tauri.core && typeof tauri.core.invoke === 'function'
    ? tauri.core.invoke
    : null;
}

function paint() {
  for (const card of elements.roles) {
    card.dataset.checked = String(card.dataset.role === state.role);
  }
  elements.next.disabled = state.role === null;
}

function showError(message) {
  elements.error.textContent = message;
  elements.error.hidden = !message;
}

function readBrowser() {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) || 'null');
    if (saved && ['teacher', 'student'].includes(saved.role)) {
      return saved;
    }
  } catch {
    return null;
  }
  return null;
}

function writeBrowser(role, room) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ role, room }));
    return true;
  } catch {
    return false;
  }
}

function showSaved(role, where, room = '') {
  state.role = role;
  state.room = room || '';
  state.where = where;
  const input = document.querySelector(`input[name="role"][value="${role}"]`);
  if (input) {
    input.checked = true;
  }
  elements.room.value = state.room;
  paint();
  finish();
}

function finish() {
  const teacher = state.role === 'teacher';
  elements.doneTitle.textContent = teacher
    ? 'این رایانه اکنون نقش معلم را دارد'
    : 'این رایانه اکنون نقش دانش‌آموز را دارد';
  elements.doneText.textContent = teacher
    ? 'کنسول معلم در این رایانه باز می‌شود و هر دستگاه دانش‌آموز خودش پیدا می‌شود.'
    : 'عامل دانش‌آموز در سینی سیستم اجرا می‌شود و با همین کد به کلاس می‌پیوندد.';
  elements.doneRole.textContent = teacher ? 'معلم' : 'دانش‌آموز';
  elements.doneWhere.textContent = state.where;
  elements.doneNext.textContent = teacher
    ? 'عامل را روی دستگاه‌های دانش‌آموز اجرا کنید؛ پیوند خودکار است.'
    : 'عامل دانش‌آموز در سینی سیستم اجرا می‌شود و با همین کد به کلاس می‌پیوندد.';
  elements.setup.hidden = true;
  elements.done.hidden = false;
}

function reset() {
  state.role = null;
  for (const input of $$('input[name="role"]')) {
    input.checked = false;
  }
  showError('');
  paint();
  elements.done.hidden = true;
  elements.setup.hidden = false;
  elements.room.value = '';
}

function choose(role) {
  state.role = role;
  showError('');
  paint();
}

async function persist() {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      await invoke('save_setup', {
        role: state.role,
        room: state.room,
      });
      return 'در settings.json همین رایانه ذخیره شد.';
    } catch (error) {
      showError(`ذخیره نشد: ${error}`);
      return null;
    }
  }
  return writeBrowser(state.role, state.room)
    ? 'در همین مرورگر ذخیره شد؛ اجرای برنامه آن را در settings.json نگه می‌دارد.'
    : null;
}

/* --- the teacher's console ------------------------------------------ */

const cards = new Map();
let poll = null;
let composeTarget = null;

/* One icon set, drawn inline: no emoji, no image downloads. */
const ICONS = {
  info: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8.4"/><path d="M12 11.2v5.2"/><path d="M12 7.9v.5"/></svg>',
  lock: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4.8" y="10.2" width="14.4" height="9.6" rx="3"/><path d="M8.4 10.2V7.7a3.6 3.6 0 0 1 7.2 0v2.5"/><path d="M12 13.9v2.3"/></svg>',
  message: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 15.4a2.6 2.6 0 0 1-2.6 2.6H9.2L5 21v-3H6.6A2.6 2.6 0 0 1 4 15.4V8.6A2.6 2.6 0 0 1 6.6 6h10.8A2.6 2.6 0 0 1 20 8.6z"/></svg>',
  unlock: '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4.8" y="10.2" width="14.4" height="9.6" rx="3"/><path d="M8.4 10.2V7.7a3.6 3.6 0 0 1 6.7-1.7"/><path d="M12 13.9v2.3"/></svg>',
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
  const approve = document.createElement('button');
  approve.type = 'button';
  approve.className = 'icon-btn approve-device';
  approve.title = 'تأیید دستگاه جدید';
  approve.setAttribute('aria-label', 'تأیید دستگاه جدید');
  approve.textContent = '✓';
  actions.append(info, lock, message, unlock, approve);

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
    approve,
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
  const picture = new Image();
  picture.onload = () => context.drawImage(picture, 0, 0, canvas.width, canvas.height);
  picture.src = device.jpeg;
}

function render(view) {
  state.view = view;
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
    if (device.authorized === false) addTag(card.tags, 'در انتظار تأیید', 'muted');
    card.el.dataset.online = String(device.online);
    card.el.dataset.authorized = String(device.authorized !== false);
    card.approve.hidden = device.authorized !== false;
    card.el.dataset.device = device.id;
    card.stateText.textContent = device.online ? 'آنلاین' : 'آفلاین';
    card.online.hidden = !device.online;
    card.onlineText.textContent = 'آنلاین';
    if (device.jpeg && device.width > 0 && device.height > 0) {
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
      const due = formatJalaliDateTime(assignment.due_ms);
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
      card.approve.addEventListener('click', async () => {
        const invoke = tauriInvoke();
        if (!invoke) return;
        try {
          await invoke('approve_device', { device: device.id });
        } catch (error) {
          showError(`تأیید نشد: ${error}`);
        }
      });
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
    elements.emptyText.textContent = 'عامل را روی دستگاه‌های دانش‌آموز اجرا کنید؛ هر دستگاه خودش پیدا می‌شود و اینجا ظاهر می‌شود.';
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
  if (device.jpeg && device.width > 0 && device.height > 0) {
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

elements.room.addEventListener('input', () => {
  state.room = elements.room.value;
});

elements.room.addEventListener('keydown', (event) => {
  if (event.key === 'Enter') {
    event.preventDefault();
    submit();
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
    const fps = Number(screen.fps || 0);
    const rate = fps > 0 ? `، ${fps.toLocaleString('fa-IR')} تصویر در ثانیه` : '';
    elements.shareScreenStatus.textContent = `${frames.toLocaleString('fa-IR')} تصویر برای ${devices.toLocaleString('fa-IR')} دستگاه رفته${rate}؛ دستگاه تازه از تصویر بعدی همین صفحه را می‌بیند.`;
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
  const due = parseJalaliInput(elements.assignmentDue.value);
  if (!due) {
    elements.assignmentStatus.textContent =
      'مهلت را به شکل ۱۴۰۵/۰۹/۱۵ ۱۴:۳۰ بنویسید یا از تقویم شمسی انتخاب کنید.';
    elements.assignmentDue.setAttribute('aria-invalid', 'true');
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
    const count = await invoke('assignment_to_online', { title, text, dueMs: due.ms });
    elements.assignmentStatus.textContent = `تکلیف به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
    elements.assignmentTitle.value = '';
    elements.assignmentText.value = '';
    elements.assignmentDue.value = '';
    elements.assignmentDue.removeAttribute('aria-invalid');
    jalaliPicker.selected = false;
    calendarClose();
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
        showSaved(saved.role, 'از settings.json همین رایانه خوانده شد.', saved.room);
        return;
      }
    } catch {
      // A first run with no settings file is normal; the screen stays open.
    }
  } else {
    const saved = readBrowser();
    if (saved) {
      showSaved(saved.role, 'از حافظهٔ همین مرورگر خوانده شد.', saved.room);
      return;
    }
  }
  paint();
}

setLayout(state.layout);
elements.onlineFilter.classList.remove('active');
elements.onlineFilter.setAttribute('aria-pressed', 'false');
bootstrap();
