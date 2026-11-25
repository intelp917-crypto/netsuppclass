# راهنمای توسعه — NetSupp Classroom

---

## ۱. قواعد کلی

1. **بدون وابستگی سنگین.** هر crate جدید باید توجیه داشته باشد؛ Electron، runtime
   جاوااسکریپت سمت سرور و فریم‌ورک‌های گرافیکی سنگین ممنوع‌اند.
2. **کد فارسی‌محور در رابط، انگلیسی در کد.** نام متغیرها/توابع انگلیسی؛ همه رشته‌های
   قابل مشاهده برای کاربر فارسی و از `netsupp-localization` (یا دارایی‌های رابط).
3. **هر API ویندوز پشت تشخیص.** اگر APIای روی نسخه‌ای نیست، مسیر جایگزین + گزارش
   سازگاری؛ هرگز `unwrap` روی فراخوانی FFI.
4. **بدون `panic` در مسیر شبکه.** خطا برگردانده می‌شود؛ `panic = "abort"` در release
   یعنی هر panic یک خروج کامل است.
5. **بدون polling.** تایمر یا رویداد؛ اگر مجبور شدی poll کنی، بازه را مستند کن.
6. **همه فرمان‌های ممتاز از یک نقطه عبور می‌کنند** (`agent::execute_command`) و
   مجوز/تأیید در همان‌جا بررسی می‌شود.

---

## ۲. سبک کد

* `cargo fmt` پیش از هر commit.
* `cargo clippy --workspace -- -D warnings` باید پاک باشد (هشدارهای موجود در حال
  پاک‌سازی‌اند).
* ایمپورت‌ها گروه‌بندی: std، وابستگی خارجی، crateهای داخلی.
* توابع عمومی با doc comment انگلیسی و دلیل (چرا)، نه توضیح بدیهی (چه).
* `unsafe` فقط در `netsupp-windows-compat` و با کامنت `// SAFETY:` که چرا معتبر است.
* خطاها با `thiserror`؛ پیام‌های خطای کاربرپسند فارسی در لایه رابط ساخته می‌شوند.

---

## ۳. افزودن یک پیام پروتکل

1. نوع ساختاری را در `crates/netsupp-protocol/src/messages.rs` تعریف کن.
2. یک واریانت به `Message` اضافه کن (در **انتهای** enum برای سازگاری عقب‌رو).
3. یک آزمون رفت‌وبرگشت در همان فایل اضافه کن (الگوی موجود را کپی کن).
4. اگر پیام در مسیر نشست استفاده می‌شود، کانال آن را مشخص کن (`Channel::…`).
5. اگر نسخه پروتکل باید بالا برود (تغییر معنای پیام موجود)، `PROTOCOL_VERSION` را
   افزایش بده و `MIN_SUPPORTED_VERSION` را بازبینی کن.
6. در `NETWORK_PROTOCOL.md` مستند کن.

## ۴. افزودن یک فرمان مدیریتی

1. واریانت جدید در `AgentCommand` (انتهای enum).
2. اجرای آن در `apps/netsupp-agent/src/main.rs::execute_command` با بررسی مجوز
   (`allow_admin_commands`) و برگرداندن پیام فارسی نتیجه.
3. اگر عملیات مخرب است، در رابط یک دیالوگ تأیید اضافه کن (`confirm()` در `app.js`).
4. ثبت در حسابرسی از سمت کنسول (`AuditAction`) — افزودن واریانت + برچسب فارسی.
5. آزمون: حداقل یک آزمون که فرمان از مسیر نشست اجرا و پاسخ دریافت شود.

## ۵. افزودن یک قابلیت ویندوز

1. تابع تشخیص در `netsupp-windows-compat/src/caps.rs` + فیلد در `Capabilities`.
2. پیاده‌سازی با `#[cfg(windows)]` و مسیر جایگزین برای غیرویندوز (برای آزمون‌پذیری).
3. اگر API ممکن است موجود نباشد: `module_available`/`GetProcAddress` پویا.
4. افزودن به گزارش `diagnostics` و به `Capability::as_str`.
5. مستندسازی در `WINDOWS_COMPATIBILITY.md` با وضعیت «تشخیص» یا «استفاده».

---

## ۶. نقشه فایل‌های کلیدی

| کار | فایل |
|---|---|
| پیکربندی و پیش‌فرض پورت‌ها | `crates/netsupp-core/src/config.rs` |
| تقویم جلالی و ارقام فارسی | `crates/netsupp-core/src/{jalali,persian}.rs` |
| قالب قاب و پیام‌ها | `crates/netsupp-protocol/src/{lib,messages}.rs` |
| هویت، امضا، HMAC، AEAD، DPAPI | `crates/netsupp-security/src/{identity,session,keystore,ratelimit}.rs` |
| بسته‌ها و جدول همتا | `crates/netsupp-discovery/src/{packets,lib}.rs` |
| دست‌دادن و نشست | `crates/netsupp-network/src/{handshake,session}.rs` |
| ضبط صفحه، متریک، SCM، WTS | `crates/netsupp-windows-compat/src/*.rs` |
| وضعیت و اتصال‌های کنسول | `apps/netsupp-console/src/state.rs` |
| مسیرهای HTTP و SSE | `apps/netsupp-console/src/api.rs` |
| رابط فارسی | `apps/netsupp-console/assets/{index.html,styles.css,app.js}` |
| حلقه عامل و فرمان‌ها | `apps/netsupp-agent/src/main.rs` |
| سنجاق کنسول در عامل | `apps/netsupp-agent/src/trust.rs` |

---

## ۷. کار با داده آزمون

همه داده‌های آزمون در `.tmp/` هستند و در `.gitignore` قرار دارند:

```text
.tmp/console/console.json      پیکربندی کنسول
.tmp/console/console.db        پایگاه داده
.tmp/console/identity.bin      هویت کنسول (DPAPI)
.tmp/console/audit.jsonl       حسابرسی
.tmp/agent/agent.json          پیکربندی عامل
.tmp/agentdata/…               داده عامل
```

**هرگز** داده آزمون را در `%PROGRAMDATA%` یا `%LOCALAPPDATA%` نساز؛ همان `--config`
را به `.tmp` بده. (این باگ یک‌بار رخ داد و اصلاح شد: `--config` اکنون مسیر داده را
تحمیل می‌کند.)

---

## ۸. چک‌لیست پیش از commit

- [ ] `cargo fmt`
- [ ] `cargo build --workspace`
- [ ] `cargo test --workspace`
- [ ] اگر رفتار شبکه/امنیتی تغییر کرده: آزمون یکپارچگی مرتبط سبز است
- [ ] اگر قابلیت جدید کاربری اضافه شده: رشته فارسی + حالت RTL بررسی شده
- [ ] مستند مربوط به‌روز شده (ROADMAP و سند فنی)
- [ ] هیچ کلید، کد ثبت یا مسیر شخصی در کد/لاگ نیست
