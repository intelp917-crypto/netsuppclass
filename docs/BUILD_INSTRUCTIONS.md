# راهنمای ساخت — NetSupp Classroom

---

## ۱. زنجیره ابزار تأییدشده

| ابزار | نسخه‌ای که این مخزن با آن ساخته و آزمون شده |
|---|---|
| rustc | 1.99.1 |
| cargo | 1.99.1 |
| هدف | `x86_64-pc-windows-msvc` |
| ویندوز | 11 build 26300 |
| WebView2 | نصب‌شده (Evergreen) — فقط برای پنجره کنسول |
| Visual Studio Build Tools | لازم برای MSVC linker (C++ build tools) |
| WDK | **نصب نیست** — ساخت درایور ممکن نیست |

نسخه‌های دیگر Rust احتمالاً کار می‌کنند ولی آزمون نشده‌اند. حداقل نسخه پیشنهادی
Rust 1.85+ (به‌خاطر edition 2024).

---

## ۲. ساخت

```powershell
# کل workspace (کتابخانه‌ها + هر دو برنامه)
cargo build

# فقط برنامه‌ها
cargo build -p netsupp-console -p netsupp-agent

# نسخه تولیدی (LTO fat، strip، panic=abort) — حدود ۲٫۵ دقیقه
cargo build --release -p netsupp-console -p netsupp-agent
```

خروجی:

```text
target\debug\netsupp-console.exe      (~12 MB، با نمادها)
target\debug\netsupp-agent.exe
target\release\netsupp-console.exe    (~4.4 MB)
target\release\netsupp-agent.exe      (~1.9 MB)
```

پروفایل release در `Cargo.toml` ریشه:

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
```

---

## ۳. آزمون

```powershell
cargo test --workspace          # همه آزمون‌ها
cargo test -p netsupp-protocol  # قالب پیام
cargo test -p netsupp-network   # دست‌دادن/نشست (۴ آزمون یکپارچگی روی loopback)
```

جزئیات در `TESTING_GUIDE.md`.

---

## ۴. وابستگی‌های مهم و نکات نسخه

| وابستگی | نسخه | نکته |
|---|---|---|
| `tokio` | 1.x | features: rt-multi-thread, net, time, sync, io-util, signal |
| `postcard` | 1.x | باید با `use-std` فعال شود |
| `hkdf` / `hmac` / `sha2` | 0.12 / 0.12 / 0.10 | **باید هم‌خانواده باشند**؛ ناسازگاری نسخه باعث خطای trait می‌شود |
| `ed25519-dalek` | 2.x | هویت بلندمدت |
| `x25519-dalek` | 2.x | تبادل کلید گذرا |
| `chacha20poly1305` | 0.10 | AEAD نشست |
| `rusqlite` | 0.3x | ویژگی `bundled` — SQLite درون باینری |
| `windows` | 0.62 | FFI؛ برخی امضاها در نسخه‌های دیگر متفاوت‌اند (پایین را ببینید) |
| `windows-registry` | 0.100 | `LOCAL_MACHINE.open`, `get_string`, `get_u32` |
| `image` | 0.25 | فقط ویژگی `jpeg` |
| `axum` | 0.8 | سرور رابط روی loopback |
| `wry` + `tao` | 0.5x / 0.3x | پنجره WebView2 (فقط کنسول) |
| `image`/`gdi` | — | ضبط صفحه در `netsupp-windows-compat` |

### دام‌های نسخه `windows` 0.62 که وقت گرفتند

* `CryptProtectData` بافر `CRYPT_INTEGER_BLOB` می‌خواهد، نه `Vec<u8>`.
* `LoadLibraryW` آرگومان `PCWSTR` می‌گیرد.
* `StretchBlt` مقدار `BOOL` برمی‌گرداند ⇒ `.as_bool()`.
* `QueryServiceStatusEx(handle, level, Option<&mut [u8]>, &mut needed)`.
* `DrawIconEx(..., HICON, ..., DI_FLAGS)`.
* `CURSORINFO.flags` از نوع `CURSORINFO_FLAGS` است و با `CURSOR_SHOWING` مقایسه می‌شود.

---

## ۵. ساخت درایور (امکان‌پذیر نیست روی این ماشین)

```powershell
# پیش‌نیاز: WDK + Visual Studio + cargo-wdk
cargo install cargo-wdk
cd drivers\netsupp-driver
cargo wdk build
```

پوشه درایور عمداً از workspace ریشه **exclude** شده است تا نبودِ WDK، ساخت برنامه‌ها را
نشکند. جزئیات و قواعد امنیتی: `DRIVER_DESIGN.md`.

---

## ۶. عیب‌یابی

| خطا | علت | راه‌حل |
|---|---|---|
| `linker link.exe not found` | MSVC build tools نصب نیست | نصب «Desktop development with C++» |
| `failed to remove ...exe: Access is denied` | برنامه در حال اجراست | ابتدا فرایند را ببندید، بعد بسازید |
| `error: failed to select a version for netsupp-core` | نسخه‌های crate ناهماهنگ | همه crate‌ها `version.workspace = true` دارند؛ `Cargo.toml` ریشه را بررسی کنید |
| `trait bound Hmac<Sha256>: Mac` برقرار نیست | نسخه‌های `hmac`/`sha2` ناهماهنگ | همان نسخه‌های جدول بالا |
| پنجره کنسول باز نمی‌شود | WebView2 Runtime نیست | نصب Evergreen Runtime یا اجرا با `--headless` |
| پورت 47830 اشغال است | نمونه دیگری از کنسول در حال اجراست | `taskkill /IM netsupp-console.exe /F` یا `http_port` را تغییر دهید |

---

## ۷. پاک‌سازی

```powershell
cargo clean                 # حذف target
Remove-Item -Recurse .tmp   # حذف داده آزمون محلی
```
