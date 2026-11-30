# Kernel driver — state and build

> ⚠️ **This driver has not been compiled or tested.** This machine has no WDK. The code in this
> folder is a documented skeleton, not a production driver. The program works fully without it.

---

## Why is it here?

The driver is deliberately kept **outside** the main workspace (`exclude` in the root `Cargo.toml`)
so a missing WDK never breaks building the console and the agent. The only remaining justification
for a driver is enforcing policy at a level a local administrator cannot bypass; every existing
capability (screen capture, commands, system inventory) uses documented user-mode APIs.

Full analysis and the IOCTL contract: [`../docs/DRIVER_DESIGN.md`](../docs/DRIVER_DESIGN.md).

---

## Prerequisites

| Tool | Note |
|---|---|
| Visual Studio 2022 + Desktop C++ | compiler and linker |
| Windows Driver Kit (WDK) | matching the installed Windows SDK |
| `cargo-wdk` | `cargo install cargo-wdk` |
| EV certificate (for distribution) | driver signing; during development only test signing on a test machine |

---

## Building (on a machine with the WDK)

```powershell
cd drivers\netsupp-driver
cargo wdk build            # produces the .sys
cargo wdk build --release
```

Installing on a **test machine only with test signing** (which requires disabling Secure Boot — fine
for development, **never** for a real environment):

```powershell
# test machine only, never a real lab
bcdedit /set testsigning on
```

Real distribution must go through Microsoft signing (Attestation/WHQL) so it loads with Secure Boot
enabled. **No release of this product may make installing its driver conditional on disabling Secure
Boot.**

---

## Security rules the driver code must follow

1. `METHOD_BUFFERED` only; validate input/output lengths before any access.
2. `ProbeForRead`/`ProbeForWrite` for user-mode buffers.
3. Fixed maximum size (4 KB); no dynamic allocation on the IOCTL path.
4. A struct version at the head of the buffer; an unknown version ⇒ `STATUS_INVALID_PARAMETER`.
5. Device access for SYSTEM/Administrators only.
6. Full cleanup in `CLEANUP`/`CLOSE`; repeated load/unload without leaks.
7. No hooks, no kernel patching, no unrestricted memory access.

---

## State

| Item | State |
|---|---|
| Crate skeleton and IOCTL contract | ✅ written |
| Compiling with the WDK | ⬜ |
| Load test + Driver Verifier | ⬜ |
| Signing | ⬜ |
| Fallback path without the driver in the program | ✅ complete and tested |