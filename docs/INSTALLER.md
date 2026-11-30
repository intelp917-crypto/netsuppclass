# نصب‌کننده و میان‌بر میزکار

`netsupp-setup.exe` یک برنامهٔ نیتیو Win32 است: نه PowerShell، نه `cmd`، نه
پنجرهٔ کنسول. هر نقش با همان فایل نصب می‌شود.

## ۱. اجرای معمول

```
netsupp-setup.exe                               # ویزارد گرافیکی
netsupp-setup.exe --role teacher --silent       # نصب بی‌صدا (استاد)
netsupp-setup.exe --role student --code ABC123 --silent
netsupp-setup.exe --uninstall [--purge] [--silent]
netsupp-setup.exe --dir "D:\NetSupp"            # مسیر دلخواه
netsupp-setup.exe --per-user                    # بدون درخواست UAC
```

## ۲. دو حالت نصب

| حالت | مسیر | چه چیزی ثبت می‌شود |
|---|---|---|
| ماشینی (با UAC) | `C:\Program Files\NetSupp` | قاعدهٔ فایروال، نگهبان سامانه‌ای (Task Scheduler, SYSTEM)، ثبت در `HKLM`، میان‌بر در Desktop عمومی |
| کاربری (بدون UAC) | `%LOCALAPPDATA%\Programs\NetSupp` | فقط برنامه + میان‌بر در Desktop کاربر + ثبت در `HKCU`؛ فایروال و نگهبان ثبت نمی‌شوند |

اگر کاربر پنجرهٔ UAC را رد کند، نصب‌کننده **متوقف نمی‌شود**: پیام کوتاهی نشان
می‌دهد و با حالت کاربری ادامه می‌دهد. این رفتار برای رایانه‌هایی است که استاد
دسترسی مدیر ندارد.

## ۳. رفع مشکل «آیکون برنامه را باز نمی‌کند»

علت‌های ممکن و کاری که این نسخه انجام می‌دهد:

| علت | رفتار فعلی |
|---|---|
| میان‌بر قدیمی به فایل حذف‌شده اشاره می‌کرد | همهٔ نام‌های قدیمی (فارسی، `?????? ????`، انگلیسی) در Desktop عمومی، Desktop کاربر و Start Menu پاک و از نو ساخته می‌شوند |
| فرایند کنسول هنگام شروع بی‌صدا می‌مرد (WebView2 نبود) | پنجرهٔ بومی GPUI جای WebView2 را گرفت؛ اگر آن هم ممکن نبود، WebView2 و سپس مرورگر پیش‌فرض امتحان می‌شود |
| خطای شروع فقط در کنسولِ محوشده دیده می‌شد | هر خطای شروع یک **MessageBox فارسی** با مسیر `console.log` نشان می‌دهد |
| دوبار کلیک، وقتی نسخه‌ای از قبل باز است | اگر پورت محلی در اختیار نمونهٔ باز باشد، همان پنجره به جلو می‌آید (`FindWindow` + `SetForegroundWindow`) نه اینکه برنامه بی‌صدا خارج شود |
| `.lnk` بدون `ShowCmd` | اکنون `SetShowCmd(SW_SHOWNORMAL)` صریح تنظیم می‌شود |

برای عیب‌یابی دستی:

```powershell
Get-Content "$env:LOCALAPPDATA\NetSupp\Console\console.log" -Tail 40
Get-Content "$env:ProgramData\NetSupp\setup.log" -Tail 40
```

## ۴. پرش/سوسو زدن پنجرهٔ نصب

ویزارد با GDI+ رسم می‌شود ولی دیگر **مستقیماً روی پنجره** نمی‌کشد:

* هر فریم در یک بیت‌مپ آفسکرین (هم‌اندازهٔ پنجره) رسم و با یک `BitBlt`
  منتقل می‌شود؛
* `WM_ERASEBKGND` مصرف می‌شود و کلاس پنجره `CS_HREDRAW|CS_VREDRAW` ندارد،
  پس تغییر اندازه باعث پاک‌شدن کل قاب نمی‌شود؛
* در زمان نصب، فقط وقتی درصد یا متن وضعیت تغییر کند `InvalidateRect`
  صدا زده می‌شود (قبلاً هر ۶۰ms کل پنجره دوباره رسم می‌شد).

## ۵. ساخت بسته

```powershell
.\installers\build-setup.ps1           # پوشه + ZIP
.\installers\build-setup.ps1 -Exe      # + فایل تک‌فایلی IExpress
```

خروجی در `dist\NetSupp-Setup-<version>\` و `dist\NetSupp-Setup-<version>.zip`.

## ۶. آزمون انجام‌شده

* `netsupp-setup.exe --self-test <dir>`: نوشتن/خواندن `agent.json` و ساخت
  میان‌بر با نام فارسی.
* `cargo test --workspace` (۱۴۳ آزمون) و `tools/e2e.ps1` سبز.
* **نصب واقعی با UAC روی این ماشین انجام نشده** (نیازمند تأیید مدیر است)؛
  مسیر نصب ماشینی، ثبت فایروال و نگهبان باید یک بار روی یک دستگاه آزمایشی
  تأیید شود.
