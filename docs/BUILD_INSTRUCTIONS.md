# Build instructions — NetSupp Classroom

---

## 1. Verified toolchain

| Tool | Version this repository was built and tested with |
|---|---|
| rustc | 1.99.1 |
| cargo | 1.99.1 |
| target | `x86_64-pc-windows-msvc` |
| Windows | 11 build 26300 |
| WebView2 | installed (Evergreen) — required for the default dashboard window; `--native` skips it |
| Visual Studio Build Tools | required for the MSVC linker (C++ build tools) |
| WDK | **not installed** — the driver cannot be built here |

Other Rust versions probably work but are untested. The suggested minimum is Rust 1.85+
(edition 2024).

---

## 2. Building

```powershell
# the whole workspace (libraries + both programs)
cargo build

# programs only
cargo build -p netsupp-console -p netsupp-agent

# production build (LTO fat, strip, panic=abort) — about 2.5 minutes
cargo build --release -p netsupp-console -p netsupp-agent
```

Output:

```text
target\debug\netsupp-console.exe      (~12 MB, with symbols)
target\debug\netsupp-agent.exe
target\release\netsupp-console.exe    (~4.8 MB)
target\release\netsupp-agent.exe      (~2.1 MB)
```

The release profile in the root `Cargo.toml`:

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
```

---

## 3. Testing

```powershell
cargo test --workspace          # every test
cargo test -p netsupp-protocol  # message format
cargo test -p netsupp-network   # handshake/session (integration tests over loopback)
powershell -ExecutionPolicy Bypass -File tools/e2e.ps1   # the end-to-end path
```

Details in `TESTING_GUIDE.md`.

---

## 4. Key dependencies and version notes

| Dependency | Version | Note |
|---|---|---|
| `tokio` | 1.x | features: rt-multi-thread, net, time, sync, io-util, signal |
| `postcard` | 1.x | must enable `use-std` |
| `hkdf` / `hmac` / `sha2` | 0.12 / 0.12 / 0.10 | **must stay in the same family**; a mismatch breaks trait bounds |
| `ed25519-dalek` | 2.x | long-term identity |
| `x25519-dalek` | 2.x | ephemeral key exchange |
| `chacha20poly1305` | 0.10 | session AEAD |
| `rusqlite` | 0.3x | `bundled` feature — SQLite inside the binary |
| `windows` | 0.62 | FFI; some signatures differ in other versions (below) |
| `windows-registry` | 0.100 | `LOCAL_MACHINE.open`, `get_string`, `get_u32` |
| `image` | 0.25 | `jpeg` feature only |
| `axum` | 0.8 | UI server on loopback |
| `gpui` | 0.2.2 | native console window (D3D11.1) |

### `windows` 0.62 traps that cost time

* `CryptProtectData` wants a `CRYPT_INTEGER_BLOB` buffer, not `Vec<u8>`.
* `LoadLibraryW` takes a `PCWSTR` argument.
* `StretchBlt` returns a `BOOL` ⇒ `.as_bool()`.
* `QueryServiceStatusEx(handle, level, Option<&mut [u8]>, &mut needed)`.
* `DrawIconEx(..., HICON, ..., DI_FLAGS)`.
* `CURSORINFO.flags` is `CURSORINFO_FLAGS` and is compared with `CURSOR_SHOWING`.

---

## 5. Building the driver (not possible on this machine)

```powershell
# prerequisites: WDK + Visual Studio + cargo-wdk
cargo install cargo-wdk
cd drivers\netsupp-driver
cargo wdk build
```

The driver folder is deliberately **excluded** from the root workspace so a missing WDK never
breaks the programs. Details and safety rules: `DRIVER_DESIGN.md`.

---

## 6. Troubleshooting

| Error | Cause | Fix |
|---|---|---|
| `linker link.exe not found` | MSVC build tools missing | install "Desktop development with C++" |
| `failed to remove ...exe: Access is denied` | the program is running | stop the process, then build |
| `error: failed to select a version for netsupp-core` | inconsistent crate versions | every crate uses `version.workspace = true`; check the root `Cargo.toml` |
| `trait bound Hmac<Sha256>: Mac` is not satisfied | mismatched `hmac`/`sha2` versions | use the versions in the table above |
| the console window does not open | the GPU/D3D path failed | run with `--native` or `--headless` |
| port 47830 is busy | another console instance is running | `taskkill /IM netsupp-console.exe /F` or change `http_port` |

---

## 7. Cleaning up

```powershell
cargo clean                 # remove target
Remove-Item -Recurse .tmp   # remove local test data
```