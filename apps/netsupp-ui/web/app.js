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
    ? 'گام بعدی: فهرست دستگاه‌ها، تصویر زنده و کنترل در M3 ساخته می‌شود؛ ثبت‌نام و کد کلاس در M2.'
    : 'گام بعدی: ثبت‌نام با کد کلاس و کشف خودکار در M2 ساخته می‌شود؛ کنترل و فایل در M3.';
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

async function bootstrap() {
  const invoke = tauriInvoke();
  if (invoke) {
    try {
      const saved = await invoke('read_setup');
      if (saved && saved.role) {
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
