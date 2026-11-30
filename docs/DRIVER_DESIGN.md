# Kernel driver design — NetSupp Classroom

> **Real state: not compiled and not tested.** This machine has no WDK and `cargo-wdk` is not
> installed. `drivers/netsupp-driver` is a documented skeleton, deliberately kept outside the main
> workspace so `cargo build` never depends on it. **No claim is made that this driver is
> production-ready**, and the program works fully without it.

---

## 1. Is a driver needed at all?

The rule this project follows: a driver only when a concrete requirement **cannot** be met with
documented user-mode APIs. Requirement by requirement:

| Requirement | User-mode path | Result |
|---|---|---|
| Screen capture | GDI (`StretchBlt`) on every version; DXGI/WGC for speed | ✅ no driver |
| Mouse/keyboard injection | `SendInput` (documented, in the interactive session) | ✅ no driver |
| Shutdown/restart/sign-out | `ExitWindowsEx` with a privileged token | ✅ no driver |
| Message to a session | `WTSSendMessage` | ✅ no driver |
| Hardware inventory | WMI/registry | ✅ no driver |
| Windows service | SCM | ✅ no driver |
| System-level input lock (before a user signs in) | — | ⚠️ only a driver or Group Policy |
| Preventing a local admin from changing policy | — | ⚠️ needs a driver or GPO |

**Conclusion:** everything in phases 1–7 works in user mode. A driver is only justified for
"enforcing policy at a level a local administrator cannot bypass" — and even then the right tool
for an institute is **Group Policy** plus a standard student account, not a kernel hook. That is
why the driver sits in phase 8 and is optional.

---

## 2. Proposed scope (the smallest possible surface)

If it is ever built, the driver has exactly three jobs:

1. **Policy state**: hold one small, versioned structure ("class active + rule set") that the
   service sets through an IOCTL.
2. **Notification**: raise an event to the service when something tries to change sensitive
   settings (so it lands in the audit log).
3. **Query**: answer "is this operation allowed while the class is active?" for user-mode
   components (for example blocking disallowed programs with
   `PsSetCreateProcessNotifyRoutineEx`, and only if it is genuinely needed).

**Explicitly out of scope:** unrestricted kernel memory access, SSDT hooking, kernel patching,
bypassing PatchGuard, injecting code into unrelated processes, keylogging, file or process
hiding.

---

## 3. IOCTL contract (draft)

```text
Device:  \Device\NetSuppPolicy
Symlink: \??\NetSuppPolicy        (SYSTEM/Administrators only)

IOCTL_NETSUPP_SET_POLICY     (0x00222004)  IN  PolicyBlob
IOCTL_NETSUPP_QUERY_POLICY   (0x00222008)  OUT PolicyBlob
IOCTL_NETSUPP_GET_STATS      (0x0022200C)  OUT StatsBlob
IOCTL_NETSUPP_CLEAR_POLICY   (0x00222010)  —
```

Strict rules for every IOCTL:

* `METHOD_BUFFERED` with explicit `FILE_WRITE_ACCESS`/`FILE_READ_ACCESS`.
* Check `InputBufferLength`/`OutputBufferLength` before any read or write.
* `ProbeForRead`/`ProbeForWrite` for user buffers.
* Fixed, known maximum size (4 KB, say); no dynamic allocation on the IOCTL path.
* Versioned (`struct_version`) plus struct size in the buffer header; an unknown version ⇒
  `STATUS_INVALID_PARAMETER`.
* No raw user-mode pointers are stored in retained structures.
* Concurrent requests are serialised by one read/write lock; there are no long operations.
* `IRP_MJ_CLEANUP` and `IRP_MJ_CLOSE` release everything; repeated load/unload is tested for leaks.

---

## 4. Proposed driver repository layout

```text
drivers/netsupp-driver/
├── Cargo.toml            # its own workspace; cargo-wdk
├── build.rs              # wdk-build
├── netsupp-driver.wdk.json
├── src/
│   ├── lib.rs            # #![no_std], DriverEntry
│   ├── device.rs         # device/symlink creation, dispatch
│   ├── ioctl.rs          # validation and handling
│   ├── policy.rs         # versioned policy structure
│   └── queue.rs          # KMDF queues
└── README.md             # build steps and prerequisites
```

---

## 5. Signing and distribution

* A production driver **must** be signed with an EV certificate through the Microsoft Partner
  Center / Attestation Signing so it loads on Windows 10/11 with Secure Boot enabled.
* Installing the driver must **never** require disabling Secure Boot, enabling test signing or
  changing the driver-signing policy. If the driver does not load, the program continues with its
  user-mode capabilities and the About view says "the kernel driver is not loaded; core features
  are active".
* The installer checks the signature (`WinVerifyTrust`), the OS version and the architecture
  before installing, and offers a complete removal.
* Pre-release testing: Driver Verifier (all standard rules plus low-resource simulation), a long
  run, repeated load/unload, and malformed-input tests.

---

## 6. Current code state

| Item | State |
|---|---|
| Crate skeleton and documentation | ✅ written (outside the workspace) |
| Compiling with the WDK | ⬜ not done — no WDK on this machine |
| Load test | ⬜ |
| Signing | ⬜ |
| Fallback path without the driver | ✅ **complete**: every existing capability runs in user mode |

When reporting driver state to the user, the program asks
`netsupp_windows_compat::service` whether the service/device exists and honestly shows
"not loaded"; it never claims the driver is loaded when it is not.