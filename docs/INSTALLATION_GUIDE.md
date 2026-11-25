# راهنمای نصب — NetSupp Classroom

این سند نصب واقعی همین نسخه را توصیف می‌کند. جایی که نصب‌کننده گرافیکی وجود ندارد،
همان دستور خط فرمان آمده است.

> پیش‌نیاز: ویندوز ۱۰/۱۱ x64، دسترسی مدیر، و WebView2 Runtime برای پنجره کنسول
> (روی ویندوز ۱۱ معمولاً از پیش نصب است).

---

## ۱. کنسول استاد

کنسول **پرتابل** است: یک فایل اجرایی و یک پوشه داده. نیازی به نصب ندارد.

```powershell
# پوشه داده پیش‌فرض: %LOCALAPPDATA%\NetSupp\Console
.\netsupp-console.exe
```

برای استقرار کنترل‌شده (مثلاً روی درایو شبکه یا پوشه مؤسسه):

```powershell
.\netsupp-console.exe --config "D:\NetSupp\Console"
```

فایل‌های پوشه داده:

| فایل | توضیح |
|---|---|
| `console.json` | پیکربندی (پورت‌ها، نام، کلاس فعال) |
| `console.db` | پایگاه داده دستگاه‌ها/کلاس‌ها |
| `identity.bin` | هویت کنسول، محافظت‌شده با DPAPI |
| `audit.jsonl` | گزارش حسابرسی زنجیره‌ای |

**پورت کنسول ۴۷۸۳۰ فقط روی ۱۲۷٫۰٫۰٫۱ گوش می‌دهد و نباید در فایروال باز شود.**

---

## ۲. عامل دانش‌آموز

### ۲٫۱ ثبت و اجرا (ساده‌ترین راه)

```powershell
# ۱) کد ثبت را از کنسول بگیرید (صفحه اصلی یا: netsupp-console code)
# ۲) روی رایانه دانش‌آموز، با دسترسی مدیر:
.\netsupp-agent.exe enroll --code 66CSW0

# ۳) اجرا
.\netsupp-agent.exe run
```

پس از موفقیت، کد از `agent.json` پاک می‌شود و کلید کنسول سنجاق می‌گردد.

### ۲٫۲ نصب به‌عنوان سرویس ویندوز

```powershell
.\netsupp-agent.exe install-service --code 66CSW0
sc.exe query NetSuppAgent        # بررسی وضعیت
.\netsupp-agent.exe uninstall-service
```

سرویس با نام `NetSuppAgent` ثبت می‌شود. ⚠️ **محدودیت مهم:** سرویس در نشست ۰ اجرا
می‌شود و دسکتاپی برای ضبط ندارد؛ بنابراین برای پایش تصویری، عامل باید در نشست کاربر
اجرا شود. یکپارچه‌سازی سرویس + فرایند نشست کاربر کار فاز ۹ است و امروز انجام نشده.

### ۲٫۳ ابزارهای عیب‌یابی عامل

```powershell
.\netsupp-agent.exe status         # وضعیت دستگاه و اتصال
.\netsupp-agent.exe diagnostics    # گزارش سازگاری کامل
.\netsupp-agent.exe capture --out test.jpg   # آزمون ضبط صفحه
.\netsupp-agent.exe forget-console # پاک‌کردن سنجاق برای ثبت مجدد
```

---

## ۳. فایروال

روی رایانه‌های دانش‌آموز (ورودی):

```powershell
New-NetFirewallRule -DisplayName "NetSupp Agent" -Direction Inbound `
  -Protocol UDP -LocalPort 47823 -Action Allow -Profile Domain,Private
New-NetFirewallRule -DisplayName "NetSupp Session" -Direction Inbound `
  -Protocol TCP -LocalPort 47824 -Action Allow -Profile Domain,Private
```

روی رایانه استاد (خروجی معمولاً باز است؛ در صورت سیاست سخت‌گیرانه):

```powershell
New-NetFirewallRule -DisplayName "NetSupp Console Out" -Direction Outbound `
  -Protocol UDP -RemotePort 47823 -Action Allow -Profile Domain,Private
New-NetFirewallRule -DisplayName "NetSupp Console Session" -Direction Outbound `
  -Protocol TCP -RemotePort 47824 -Action Allow -Profile Domain,Private
```

> پروفایل `Public` را باز نکنید. در شبکه عمومی/دانشجویی، کشف و نشست نباید فعال باشد.

---

## ۴. استقرار گروهی (بی‌صدا)

```powershell
# روی هر رایانه، از یک اشتراک شبکه:
\\server\netsupp\netsupp-agent.exe install-service --code <CODE>
```

نکته‌ها:

* کد ثبت **مشترک** است؛ یک کد برای همه دستگاه‌های یک کلاس کافی است و هر دستگاه پس از
  ثبت، کد را پاک می‌کند.
* پس از استقرار، کد را از کنسول بچرخانید (`netsupp-console rotate-code`) تا کد لو رفته
  بی‌ارزش شود.
* هر دستگاه باید در کنسول **صریحاً تأیید** شود؛ نصب عامل به‌تنهایی اجازه پایش نمی‌دهد.

---

## ۵. ارتقا

```powershell
.\netsupp-agent.exe uninstall-service
# جایگزینی فایل اجرایی
.\netsupp-agent.exe install-service
```

هویت و سنجاق‌ها در پوشه داده می‌مانند، بنابراین دستگاه پس از ارتقا **بدون کد** دوباره
وصل می‌شود. اگر کلید تغییر کند (پاک‌کردن پوشه داده)، ثبت مجدد لازم است.

---

## ۶. حذف کامل

```powershell
.\netsupp-agent.exe uninstall-service
Remove-Item -Recurse "$env:PROGRAMDATA\NetSupp"     # داده عامل
Remove-Item -Recurse "$env:LOCALAPPDATA\NetSupp"    # داده کنسول (اگر روی همین ماشین)
Remove-NetFirewallRule -DisplayName "NetSupp Agent"
Remove-NetFirewallRule -DisplayName "NetSupp Session"
```

سپس دستگاه را در کنسول «مسدود» یا حذف کنید تا سنجاق آن پاک شود.

---

## ۷. درایور (اختیاری، امروز قابل نصب نیست)

درایور کامپایل و امضا نشده است. **بدون آن همه قابلیت‌های موجود کار می‌کنند.** نصب
درایور هرگز نباید Secure Boot را خاموش کند. جزئیات: `DRIVER_DESIGN.md`.

---

## ۸. بررسی سلامت پس از نصب

1. `netsupp-console.exe diagnostics` → سطح سازگاری و وضعیت شبکه.
2. در داشبورد، دستگاه باید حداکثر در ۱۵ ثانیه ظاهر شود.
3. پس از تأیید: تصویر بندانگشتی، CPU، حافظه، کاربر و رزولوشن نمایش داده شود.
4. `Get-Content audit.jsonl -Tail 5` → رکوردهای ثبت/تأیید با زنجیره سالم.
