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
  consoleCode: $('#class-code-view'),
  devices: $('#devices'),
  devicesEmpty: $('#devices-empty'),
  filePath: $('#file-path'),
  sendFile: $('#send-file'),
  sendStatus: $('#send-status'),
  sendLesson: $('#send-lesson'),
  lessonStatus: $('#lesson-status'),
  assignmentDue: $('#assignment-due'),
  sendAssignment: $('#send-assignment'),
  assignmentStatus: $('#assignment-status'),
};

const state = {
  role: null,
  code: '',
  where: '',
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
    if (saved && (saved.role === 'teacher' || saved.role === 'student')) {
      return saved;
    }
  } catch {
    return null;
  }
  return null;
}

function writeBrowser(role, code) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ role, code }));
    return true;
  } catch {
    return false;
  }
}

function showSaved(role, code, where) {
  state.role = role;
  state.code = code || '';
  state.where = where;
  const input = document.querySelector(`input[name="role"][value="${role}"]`);
  if (input) {
    input.checked = true;
  }
  elements.code.value = state.code;
  paint();
  finish();
}

function finish() {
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
    : 'ثبت‌نام و کد کلاس ساخته شد (M2)؛ سینی سیستم و قفل در M4 می‌آیند.';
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
  elements.setup.hidden = false;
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
      });
      return 'در settings.json همین رایانه ذخیره شد.';
    } catch (error) {
      showError(`ذخیره نشد: ${error}`);
      return null;
    }
  }
  return writeBrowser(state.role, state.code)
    ? 'در همین مرورگر ذخیره شد؛ اجرای برنامه آن را در settings.json نگه می‌دارد.'
    : null;
}

/* --- the teacher's console ------------------------------------------ */

const cards = new Map();
let poll = null;

function createCard() {
  const el = document.createElement('article');
  el.className = 'device';
  const shot = document.createElement('div');
  shot.className = 'shot';
  const canvas = document.createElement('canvas');
  canvas.width = 160;
  canvas.height = 90;
  const empty = document.createElement('p');
  empty.className = 'shot-empty';
  empty.textContent = 'در انتظار تصویر…';
  shot.append(canvas, empty);
  const meta = document.createElement('div');
  meta.className = 'device-meta';
  const name = document.createElement('strong');
  name.className = 'device-name';
  const stateLabel = document.createElement('span');
  stateLabel.className = 'device-state';
  const dot = document.createElement('span');
  dot.className = 'dot';
  const stateText = document.createElement('span');
  stateLabel.append(dot, stateText);
  meta.append(name, stateLabel);

  const actions = document.createElement('div');
  actions.className = 'device-actions';
  const info = document.createElement('button');
  info.type = 'button';
  info.className = 'btn small';
  info.textContent = 'اطلاعات';
  const lock = document.createElement('button');
  lock.type = 'button';
  lock.className = 'btn small';
  lock.textContent = 'قفل کلاس';
  const message = document.createElement('button');
  message.type = 'button';
  message.className = 'btn small';
  message.textContent = 'پیام معلم';
  const unlock = document.createElement('button');
  unlock.type = 'button';
  unlock.className = 'btn small';
  unlock.textContent = 'باز کردن';
  actions.append(info, lock, message, unlock);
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
  el.append(
    shot,
    meta,
    actions,
    commandLine,
    transfer,
    lessonLine,
    assignmentLine,
    helpLine,
    attendanceLine
  );
  return {
    el,
    canvas,
    empty,
    name,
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
  elements.consoleCode.textContent = view.class_code || '——';
  elements.devicesEmpty.hidden = view.devices.length > 0;
  for (const device of view.devices) {
    let card = cards.get(device.id);
    if (!card) {
      card = createCard();
      cards.set(device.id, card);
      elements.devices.append(card.el);
    }
    card.name.textContent = device.name;
    card.el.dataset.online = String(device.online);
    card.stateText.textContent = device.online ? 'آنلاین' : 'آفلاین';
    if (device.rgb && device.width > 0 && device.height > 0) {
      draw(card.canvas, device);
      card.empty.hidden = true;
    }
    card.commandLine.textContent = device.command
      ? device.command.ok
        ? `پاسخ: ${device.command.detail}`
        : `خطا: ${device.command.detail}`
      : '';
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
      card.message.addEventListener('click', () => {
        const text = window.prompt('متن پیام برای این کلاس:', '');
        if (text === null) {
          return;
        }
        send('message', text);
      });
    }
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
  finish();
}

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

elements.sendLesson.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  if (!invoke) {
    return;
  }
  const title = window.prompt('عنوان درس:', '');
  if (title === null) {
    return;
  }
  const text = window.prompt('متن درس:', '');
  if (text === null) {
    return;
  }
  elements.lessonStatus.textContent = 'در حال فرستادن درس…';
  try {
    const count = await invoke('lesson_to_online', { title, text });
    elements.lessonStatus.textContent = `درس به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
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
  const title = window.prompt('عنوان تکلیف:', '');
  if (title === null) {
    return;
  }
  const text = window.prompt('متن تکلیف:', '');
  if (text === null) {
    return;
  }
  elements.assignmentStatus.textContent = 'در حال فرستادن تکلیف…';
  try {
    const count = await invoke('assignment_to_online', { title, text, dueMs });
    elements.assignmentStatus.textContent = `تکلیف به ${count.toLocaleString('fa-IR')} دستگاه رفت.`;
    await refresh();
  } catch (error) {
    elements.assignmentStatus.textContent = `تکلیف نرفت: ${error}`;
  }
});

elements.sendFile.addEventListener('click', async () => {
  const invoke = tauriInvoke();
  const path = elements.filePath.value.trim();
  if (!invoke) {
    return;
  }
  if (!path) {
    elements.sendStatus.textContent = 'اول مسیر فایل را بنویسید.';
    return;
  }
  elements.sendStatus.textContent = 'در حال فرستادن…';
  try {
    const count = await invoke('send_file_to_online', { path });
    elements.sendStatus.textContent = `به ${count.toLocaleString('fa-IR')} دستگاه فرستاده شد.`;
    await refresh();
  } catch (error) {
    elements.sendStatus.textContent = `نفرستاد: ${error}`;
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
        showSaved(saved.role, saved.code, 'از settings.json همین رایانه خوانده شد.');
        return;
      }
    } catch {
      // A first run with no settings file is normal; the screen stays open.
    }
  } else {
    const saved = readBrowser();
    if (saved) {
      showSaved(saved.role, saved.code, 'از حافظهٔ همین مرورگر خوانده شد.');
      return;
    }
  }
  paint();
}

bootstrap();
