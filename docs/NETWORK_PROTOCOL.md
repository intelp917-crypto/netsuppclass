# پروتکل شبکه — NetSupp Classroom

نسخه پروتکل: **2** · حداقل نسخه پشتیبانی‌شده: **2** · پیاده‌سازی: `crates/netsupp-protocol`،
`crates/netsupp-network`، `crates/netsupp-security`.

---

## ۱. چارچوب (framing)

هر پیام روی TCP یک قاب است:

```text
آفست  اندازه  فیلد
0     4       magic = "NSP1"
4     2       version (u16, little-endian) — اکنون 2
6     1       channel (u8)
7     1       flags (u8)  — bit0 = FLAG_ENCRYPTED
8     4       payload_len (u32, little-endian) — حداکثر 4 MiB
12    N       payload (postcard)
```

* `HEADER_LEN = 12`، `MAX_PAYLOAD = 4 * 1024 * 1024`.
* magic نادرست → `BadMagic`؛ نسخه خارج از بازه → `UnsupportedVersion`؛ طول بیش از حد →
  `FrameTooLarge`. هر سه باعث بستن اتصال می‌شوند، نه panic.
* ترتیب بایت‌ها **little-endian** است (سازگار با x86/x64/ARM64 ویندوز).
* کدگذاری بار با `postcard` (بدون شِما، فشرده، بدون تخصیص اضافی). هرگز داده خام و
  تأییدنشده به عملیات ممتاز نمی‌رود: ابتدا نسخه، طول و نوع پیام بررسی می‌شود.

### کانال‌ها

| کانال | مقدار | کاربرد | صف |
|---|---|---|---|
| `Control` | 0 | دست‌دادن، احراز، ضربان، فرمان، نتیجه، رویداد | کران‌دار، **هرگز حذف نمی‌شود** |
| `Input` | 1 | ورودی ماوس/صفحه‌کلید (نسخه ۲) | صف ۳۲تایی؛ فقط حرکت ماوس قابل حذف |
| `Screen` | 2 | فریم صفحه | کران‌دار، **قابل حذف** |
| `Files` | 3 | انتقال فایل (فاز ۵؛ قطعه ۲۵۶KiB) | صف ۸تایی، با فشار عقب |
| `Bulk` | 4 | فهرست/تشخیص پس‌زمینه | کران‌دار، قابل حذف |

نویسنده با `select!` جانب‌دار اجرا می‌شود: تا وقتی پیامی در `Control`/`Input` باشد،
`Screen`/`Bulk` نوشته نمی‌شود. صف صفحه پر شود ⇒ قدیمی‌ترین فریم دور ریخته می‌شود
(تازگی مهم‌تر از کامل بودن است).

پیام‌های نسخه ۲ (`InputBatch`، `InputAck`، `ControlSession`) در
[`PROTOCOL_V2.md`](PROTOCOL_V2.md) و پیام نسخه ۳ (`FileResume`) و قواعد
سازگاری فعلی در [`PROTOCOL_V3.md`](PROTOCOL_V3.md) توضیح داده شده‌اند.

---

## ۲. ترتیب دست‌دادن

```text
کنسول (مشتری)                                        عامل (سرور، پورت 47824)
     │  TCP connect(ip, session_port)                        │
     │──── Hello {ver, device_id, nonce_c, pubkey_c, enrolled, caps, …} ───▶
     │◀─── HelloAck {ver, console_id, nonce_s, pubkey_s, enrollment_required,
     │                server_time, min_protocol, max_protocol}
     │
     │  T = SHA-256( encode(Hello) ‖ encode(HelloAck) )      ← رونوشت دست‌دادن
     │
     │  [اگر سنجاق وجود ندارد یا عامل enrollment_required بدهد]
     │──── Enroll { HMAC-SHA256(code, T ‖ "console") } ────▶
     │◀─── EnrollAck { granted: true }  |  { granted: false, reason, code }
     │
     │──── Auth { Ed25519_c(T ‖ "console"), eph_c } ───────▶
     │◀─── AuthOk { Ed25519_s(T ‖ "agent"), eph_s, HMAC(code, T ‖ "agent") }
     │        (یا AuthFail / Error)
     │
     │  X25519(eph_c, eph_s) → HKDF-SHA256(salt=T) → (c2s, s2c)
     │
     │═══════════ نشست رمزنگاری‌شده (ChaCha20-Poly1305) ═══════════
```

* **`T`** هر دو `nonce` را در بر می‌گیرد، پس بازپخش یک `Hello` قدیمی بی‌فایده است.
* `Hello` شامل `device_id` و کلید عمومی بلندمدت فرستنده است.
* `HelloAck` بازه پروتکل قابل قبول را اعلام می‌کند تا نسخه قدیمی بتواند دلیل ناسازگاری
  را نشان دهد.
* `expected_device`: کنسول پیش از اتصال می‌داند به کدام دستگاه وصل می‌شود (از کشف).
  اگر پاسخی با `console_id` متفاوت بیاید — نشانه DHCP کهنه یا جعل — اتصال با
  `TrustMismatch` رد می‌شود. **کلید سنجاق‌شده هم با همان شناسه جست‌وجو می‌شود، نه با
  شناسه خود کنسول.**

### کلیدهای نشست

```text
shared  = X25519(eph_private_self, eph_public_peer)
okm     = HKDF-SHA256(salt = T, ikm = shared, info = "netsupp-session-v1", 64 بایت)
c2s     = okm[0..32]     // کنسول می‌نویسد، عامل می‌خواند
s2c     = okm[32..64]    // عامل می‌نویسد، کنسول می‌خواند
```

`Established { keys, peer, enrolled_now, role }` نقش را حمل می‌کند؛ `Session::start`
بر اساس `role` انتخاب می‌کند کدام کلید برای نوشتن است. (این باگ واقعی بود که آزمون
یکپارچگی آن را گرفت: هر دو طرف با `c2s` می‌نوشتند و فریم‌ها تأیید نمی‌شدند.)

### AEAD و ضد بازپخش

* الگوریتم: ChaCha20-Poly1305، nonce = شمارنده ۱۲ بایتی **به‌ازای هر جهت**، که از صفر
  شروع و هر فریم یک واحد زیاد می‌شود.
* چون شمارنده در nonce است، تکرار یا جابه‌جایی فریم باعث شکست تأیید می‌شود؛ کلیدها
  یکتا برای هر نشست‌اند، پس شمارنده هرگز تکرار نمی‌شود.
* هر خطای رمزگشایی ⇒ ارسال `Error` و بستن نشست (fail closed).

---

## ۳. پیام‌ها

`Message` یک enum با تگ است. دسته‌ها:

| دسته | پیام‌ها |
|---|---|
| دست‌دادن | `Hello`, `HelloAck`, `Enroll(EnrollProof)`, `EnrollAck`, `Auth(AuthProof)`, `AuthOk`, `AuthFail` |
| نگهداشت | `Ping`, `Pong` |
| سلامت | `Health(HealthReport)`, `Inventory(InventoryReport)` |
| فرمان | `Command(CommandRequest)`, `CommandResult(CommandResult)` |
| ارتباط | `Chat`, `Notice` |
| صفحه | `ScreenFrame(ScreenFrame)` (دانش‌آموز → استاد)، `Broadcast(BroadcastFrame)` (استاد → همه) |
| خطا | `Error { code, message }` |

نمونه: `CommandRequest { id: u64, command: AgentCommand }` و
`AgentCommand::{Ping, RequestInventory, ShowMessage{…}, LockSession, Logoff,
Shutdown{delay_secs}, Restart{delay_secs}, StartScreenWatch{width, fps, quality},
StopScreenWatch, ShowOverlay{title, body}, DismissOverlay, MuteAudio{mute}}`.

`ShowOverlay` یک پوشش تمام‌صفحه بدون دکمه روی دسکتاپ دانش‌آموز است (قفل کلاس/آزمون)؛
`DismissOverlay` آن را برمی‌دارد. `MuteAudio` از `IAudioEndpointVolume::SetMute`
استفاده می‌کند و بنابراین idempotent است (برخلاف فشردن کلید قطع صدا).

`BroadcastFrame { seq, width, height, quality, captured_ms, jpeg, last }` روی کانال
`Screen` می‌رود. استاد صفحه را **یک‌بار** ضبط و JPEG می‌کند و همان پیام را با
`send_droppable` به همه نشست‌های مجاز می‌فرستد؛ هزینه هر دانش‌آموز اضافه یک seal
AEAD است، نه یک بار کدگذاری. فریم `last: true` (با JPEG خالی) پنجره نمایشگر را
می‌بندد. کندی یک دستگاه فقط باعث حذف فریم همان دستگاه می‌شود.

`CommandResult { id, ok, detail }` — `id` همان شناسه درخواست است تا پاسخ با فرمان جفت
شود؛ هر فرمان در کنسول مهلت دارد.

### نشست و نگهداشت اتصال

* `Ping` هر ۱۵ ثانیه؛ اگر ۴۵ ثانیه هیچ باریکه‌ای نرسد، نشست مرده اعلام می‌شود.
* بازاتصال با backoff نمایی و jitter (±۲۰٪) تا سقف ۳۰ ثانیه؛ پس از اتصال موفق،
  شمارنده صفر می‌شود. حلقه بی‌نهایت بی‌وقفه وجود ندارد.
* تغییر آدرس (DHCP/Wi-Fi) با کشف بعدی اصلاح می‌شود؛ دستگاه با `device_id` شناخته
  می‌شود نه با IP.

---

## ۴. اولویت‌بندی و backpressure

1. احراز و امنیت (همیشه اول)
2. ورودی کنترل از راه دور
3. فریم صفحه
4. فرمان‌های مدیریتی
5. پیام‌های کلاسی
6. انتقال فایل
7. فهرست/تشخیص پس‌زمینه

انتقال فایل بزرگ (فاز ۶) در `Files`/`Bulk` جریان می‌یابد و چون این صف‌ها کران‌دار و
قابل حذف‌اند، هرگز کنترل را قفل نمی‌کنند.

---

## ۵. نسخه‌بندی و سازگاری

* `PROTOCOL_VERSION` در `Hello`/`HelloAck` اعلام می‌شود.
* نسخه ناشناخته در دست‌دادن ⇒ `UnsupportedVersion` با پیام قابل نمایش به کاربر.
* افزودن پیام جدید در انتهای enum، سازگاری عقب‌رو را حفظ می‌کند (postcard با تگ
  عددی). تغییر معنای یک پیام موجود ⇒ افزایش نسخه.
* بسته کشف نسخه مستقل دارد (`PACKET_VERSION`)، چون کشف «بهترین تلاش» است و نسخه
  ناسازگار بی‌صدا نادیده گرفته می‌شود.

---

## ۶. آزمون‌ها

`crates/netsupp-network/tests/handshake.rs` (۴ آزمون یکپارچگی واقعی روی loopback):

1. `wrong_enrollment_code_is_rejected` — کد نادرست ⇒ `BadEnrollmentCode`.
2. `agent_accepts_handshake_and_serves_a_command` — دست‌دادن کامل، فرمان `Ping` و
   پاسخ آن روی نشست رمزنگاری‌شده.
3. `pinned_peers_reconnect_without_a_code` — ثبت، سپس اتصال دوم بدون هیچ کدی.
4. `changed_agent_key_is_refused` — کلید سنجاق‌شده متفاوت ⇒ `TrustMismatch`.

آزمون‌های واحد `netsupp-protocol`: رفت‌وبرگشت همه پیام‌ها، رد magic/نسخه/طول نامعتبر.
