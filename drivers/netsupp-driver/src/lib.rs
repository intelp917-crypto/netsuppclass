//! NetSupp policy driver — **skeleton, not buildable here**.
//!
//! The development machine has no WDK, so this crate is excluded from the main
//! workspace and has never been compiled. Read `../../README.md` and
//! `../../../docs/DRIVER_DESIGN.md` before touching it.
//!
//! What exists: the pure, testable parts — the versioned policy blob and the
//! IOCTL contract (`policy.rs`, `ioctl.rs`). Both are `no_std`, contain no WDK
//! calls and can be unit-tested on the host with `cargo test` in this crate.
//!
//! What is deliberately **not** written here: `DriverEntry`, `EvtDeviceAdd`,
//! the WDF queue and the dispatch routine. Their exact signatures depend on the
//! `wdk` crate version installed next to the WDK, and writing them from memory
//! would produce code that looks finished but has never been compiled — the
//! opposite of what this project promises. They must be generated from the
//! `cargo wdk new` KMDF template and then wired to `ioctl::decode` /
//! `ioctl::check_set_policy`.
//!
//! Safety rules the dispatch routine must keep (see docs/DRIVER_DESIGN.md):
//!   * `METHOD_BUFFERED` only; check `InputBufferLength`/`OutputBufferLength`.
//!   * Probe user buffers with `ProbeForRead`/`ProbeForWrite`.
//!   * Fixed maximum size (4 KiB); no dynamic allocation on the IOCTL path.
//!   * Unknown IOCTL ⇒ `STATUS_INVALID_DEVICE_REQUEST`.
//!   * Open the device only for SYSTEM/Administrators.
//!   * Free everything on `IRP_MJ_CLEANUP` / `IRP_MJ_CLOSE`.

#![no_std]
#![allow(dead_code)]

pub mod ioctl;
pub mod policy;

/// Device and symbolic link names. The service opens
/// `\\\\.\\NetSuppPolicy`; the SDDL on the device object restricts access.
pub const DEVICE_NAME: &str = "\\Device\\NetSuppPolicy";
pub const SYMLINK_NAME: &str = "\\??\\NetSuppPolicy";
pub const SERVICE_NAME: &str = "NetSuppPolicy";

/// Driver version reported through `IOCTL_NETSUPP_GET_STATS` so the service can
/// detect a mismatched driver instead of guessing.
pub const DRIVER_VERSION: u32 = 0x0001_0000; // 1.0.0
