<p align="center">
  <img src="docs/university-logo.png" width="96" alt="دانشگاه ملی مهارت، کرج (شهید بهشتی)">
</p>

<h1 align="center">نتساپ کلاس</h1>

<p align="center">کنسول معلم و عامل دانش‌آموز برای کلاس آزمایشگاه ویندوز — فارسی، راست‌به‌چپ، یک MSI.</p>

<p align="center">
  <img src="https://img.shields.io/badge/نسخه-۲.۵.۰.۱۳-0B5D4E?style=flat-square" alt="نسخه">
  <img src="https://img.shields.io/badge/ویندوز-۱۰%20%7C%201۱-0D1B16?style=flat-square" alt="ویندوز">
</p>

## نصب

[**دانلود ۲.۵.۰.۱۳**](release/2.5.0.13/) — یک MSI، فایل `NetSuppUninstall.exe` و `SHA256SUMS` کنارش در همین مخزن.

```bat
msiexec /i NetSuppClassroom-2.5.0.13.msi /qn ROLE=student ROOM=LAB3
msiexec /i NetSuppClassroom-2.5.0.13.msi /qn ALLUSERS=1 ROLE=student
```

نصب تعاملی نخست نقش را می‌پرسد (معلم یا دانش‌آموز)؛ با نقش دانش‌آموز فقط عامل نصب می‌شود، همان لحظه در سینی می‌نشیند و از ویندوز بالا می‌آید.

برای نصب فقط برای یک کاربر `MSIINSTALLPERUSER=1` را اضافه کنید. حذف از منوی شروع («حذف نتساپ کلاس») انجام می‌شود. `AUTOSTART=0` و `FIREWALL=0` اجرای خودکار و قواعد فایروال را خاموش می‌کنند؛ `REMOVEDATA=1` تنظیمات را هم پاک می‌کند.

## ساخت

```bash
cargo build --release -p netsupp -p netsupp-ui
cargo test --workspace
bash tools/msi.sh
```

## چه چیزی کار می‌کند

اشتراک صفحهٔ معلم با H.264 روی ۱۲۸۰×۷۲۰ و ده تصویر در ثانیه؛ تصویری که تغییر نکرده فرستاده نمی‌شود. hello با Ed25519 امضا می‌شود، دستگاه تازه تا تأیید معلم وارد کلاس نمی‌شود و کلید معلم روی دانش‌آموز pin می‌شود.

[`docs/STATUS.md`](docs/STATUS.md) — تنها فهرست صادقانهٔ چیزهای سنجیده‌شده، با دلیل هر چیزی که نیست.

## درباره

- **توسعه‌دهنده:** سیامک رویتوند غیاثوند
- **استاد راهنما:** استاد باروتکار
- **دانشگاه:** دانشگاه ملی مهارت، کرج (شهید بهشتی)

© ۲۰۲۶ — پروانهٔ سازمانی، دانشگاه ملی مهارت، کرج (شهید بهشتی).
