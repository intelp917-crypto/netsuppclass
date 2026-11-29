# راهنمای آزمون — NetSupp Classroom

---

## ۱. آزمون‌های خودکار موجود

```powershell
cargo test --workspace
```

| crate | چه چیزی آزمون می‌شود |
|---|---|
| `netsupp-core` | تقویم جلالی (تبدیل دوطرفه، سال کبیسه، مرزها)، ارقام فارسی، جداسازی LTR، پیکربندی (پیش‌فرض/رفت‌وبرگشت JSON)، شناسه‌ها |
| `netsupp-protocol` | رفت‌وبرگشت همه پیام‌ها، رد magic نادرست، نسخه ناسازگار، طول بیش از حد، قاب ناقص |
| `netsupp-security` | تولید/صدور/واردکردن هویت، امضا و تأیید رونوشت، HMAC کد ثبت، مقایسه زمان‌ثابت، محدودساز نرخ، ذخیره هویت |
| `netsupp-discovery` | ساخت/تحلیل بسته، جدول همتا (به‌روزرسانی، آفلاین‌شدن، تکراری)، jitter، جمع‌آوری روی loopback |
| `netsupp-network` | **۴ آزمون یکپارچگی واقعی** روی TCP loopback: کد نادرست، دست‌دادن کامل + فرمان، اتصال مجدد بدون کد، رد کلید تغییرکرده |
| `netsupp-windows-compat` | تشخیص سیستم‌عامل، طبقه‌بندی سازگاری، **ضبط واقعی صفحه و تولید JPEG معتبر**، متریک‌ها، فهرست سیستم |
| `netsupp-localization` | رشته‌های فارسی، ارقام، `ltr` |
| `netsupp-storage` / `netsupp-audit` | طرح پایگاه داده، زنجیره هش و تشخیص دستکاری |

اجرای یک crate خاص:

```powershell
cargo test -p netsupp-network -- --nocapture
```

### آزمون‌های مهمی که وجود دارند و باید سبز بمانند

1. `pinned_peers_reconnect_without_a_code` — تضمین می‌کند پس از ثبت، هیچ کدی لازم نیست.
2. `changed_agent_key_is_refused` — تضمین می‌کند تعویض کلید دستگاه رد می‌شود.
3. `agent_accepts_handshake_and_serves_a_command` — تضمین می‌کند فریم‌های AEAD در دو
   جهت درست رمز می‌شوند (این آزمون یک باگ واقعی «هر دو طرف با کلید c2s می‌نوشتند» را
   گرفت).
4. ضبط صفحه واقعی — خروجی باید JPEG با magic `FF D8` و حجم معقول باشد.

---

## ۲. آزمون سرتاسری دستی (رویه‌ای که واقعاً اجرا شد)

```powershell
# پاک‌سازی
Remove-Item -Recurse -Force .tmp -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force .tmp\console, .tmp\agent, .tmp\agentdata | Out-Null

# کنسول
Start-Process .\target\debug\netsupp-console.exe -ArgumentList '--headless','--config','.\.tmp\console'
Start-Sleep 2
$state = Invoke-RestMethod http://127.0.0.1:47830/api/state
$code = $state.snapshot.enrollment_code
"کد ثبت: $code"

# عامل
'{ "device_name": "رایانه آزمایشگاه ۱", "session_port": 47824, "data_dir": "' + (Resolve-Path .tmp\agentdata) + '" }' |
  Set-Content .tmp\agent\agent.json -Encoding utf8
.\target\debug\netsupp-agent.exe --config .\.tmp\agent enroll --code $code
Start-Process .\target\debug\netsupp-agent.exe -ArgumentList '--config','.\.tmp\agent','run'
Start-Sleep 6

# در حالت کلاس (پیش‌فرض) دستگاه خودکار پذیرفته می‌شود و این بلوک لازم نیست.
# برای حالت تأیید دستی، `require_approval: true` را در console.json بگذارید.
$s = Invoke-RestMethod http://127.0.0.1:47830/api/state
$dev = $s.snapshot.devices[0]
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($dev.id)/authorize" `
  -ContentType 'application/json' -Body '{"authorized":true}'
Start-Sleep 5

# بررسی
$s = Invoke-RestMethod http://127.0.0.1:47830/api/state
$s.snapshot.devices[0] | Format-List name,presence_fa,connected,watching,cpu_fa,memory_fa,user,screen
Invoke-WebRequest "http://127.0.0.1:47830/api/device/$($dev.id)/thumbnail" -OutFile .tmp\thumb.jpg
(Get-Item .tmp\thumb.jpg).Length   # باید > 0 باشد (در آزمون: ~11000)
```

همین مسیر به‌صورت خودکار در `tools\e2e.ps1` اجرا می‌شود (کشف، پذیرش خودکار،
سلامت، بندانگشتی، پخش صفحه، قفل کلاس گروهی، گزارش حضور).

### معیارهای پذیرش این آزمون

- [x] دستگاه بدون وارد کردن IP پیدا می‌شود (< ۷ ثانیه)
- [x] دستگاه بدون هیچ تأییدی (اثبات کد ثبت) عضو کلاس می‌شود: `authorized = true`
- [x] بلافاصله: `connected = true`، `watching = true`
- [x] `cpu_fa`, `memory_fa`, `user`, `screen` پر می‌شوند
- [x] `/thumbnail` کد ۲۰۰ با JPEG معتبر برمی‌گرداند
- [x] پس از راه‌اندازی مجدد کنسول، دستگاه **بدون کد** دوباره وصل می‌شود
- [x] رابط فارسی، RTL، تاریخ جلالی و ارقام فارسی درست رندر می‌شوند
- [x] صفحه «درباره» نام توسعه‌دهنده/استاد/مؤسسه را دقیق نشان می‌دهد
- [x] پخش صفحه استاد: `broadcast.active = true` و `viewers ≥ 1` (در E2E: ۸ فریم در ۴ ثانیه)
- [x] قفل کلاس گروهی روی عامل اجرا و در حسابرسی هر دو طرف ثبت می‌شود
- [x] `/api/attendance.csv` فایل CSV با BOM و سرستون‌های فارسی برمی‌گرداند

---

## ۳. آزمون‌های امنیتی که باید اجرا شوند (و وضعیتشان)

| آزمون | وضعیت |
|---|---|
| کد ثبت نادرست | ✅ خودکار |
| کلید تغییرکرده دستگاه | ✅ خودکار |
| بازپخش Hello قدیمی | 🟡 طراحی پوشش می‌دهد (nonce)؛ آزمون اختصاصی ندارد |
| پیام بدشکل/طول غلط | ✅ در `netsupp-protocol` |
| تلاش فرمان بدون نشست احرازشده | 🟡 نشست بدون احراز ساخته نمی‌شود؛ آزمون صریح ندارد |
| ارسال POST با Origin بیگانه (CSRF) | 🟡 پیاده‌شده (`guard_origin`)؛ آزمون خودکار ندارد |
| مسیر فایل مخرب (عبور از پوشه) | ⬜ انتقال فایل هنوز پیاده نشده |
| ارتقای دسترسی از طریق پروتکل | ⬜ نیازمند آزمون fuzz روی دیکودر |
| fuzz / proptest | ⬜ فاز ۹ |

---

## ۴. آزمون‌هایی که **انجام نشده‌اند** (محدودیت صریح)

* ❌ نصب و اجرا روی ویندوز ۷، ۸، ۸.۱، ۱۰ (فقط ویندوز ۱۱ build 26300 آزمون شد).
* ❌ معماری x86 و ARM64 (فقط x64).
* ❌ آزمون با ۱۰ تا ۲۰۰ دستگاه هم‌زمان.
* ❌ آزمون گم‌شدن بسته/تأخیر/اشباع شبکه.
* ❌ آزمون سرویس ویندوز (`install-service`) روی ماشین واقعی.
* ❌ آزمون بارگذاری درایور (WDK موجود نیست).
* ❌ آزمون روی سخت‌افزار ضعیف (۲ گیگ رم، HDD).

هیچ‌کدام از این‌ها «قبول‌شده» فرض نمی‌شوند؛ در `WINDOWS_COMPATIBILITY.md` و
`ROADMAP.md` به‌عنوان کار باقی‌مانده آمده‌اند.

---

## ۵. قواعد آزمون برای مشارکت‌کنندگان

1. هر باگ رفتاری ⇒ اول یک آزمون که شکست می‌خورد، بعد اصلاح.
2. آزمون شبکه باید روی `127.0.0.1:0` (پورت تصادفی) اجرا شود تا با نمونه‌های در حال
   اجرا تصادم نکند.
3. آزمون نباید به شبکه واقعی، اینترنت یا داده کاربر وابسته باشد.
4. هر آزمون ضبط صفحه باید خروجی را اعتبارسنجی کند (magic + طول)، نه فقط «خطا نداد».
5. آزمون‌هایی که به ویندوز واقعی نیاز دارند با `#[cfg(windows)]` محافظت شوند.
