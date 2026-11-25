//! IOCTL contract between the service and the driver.
//!
//! Pure arithmetic and validation only: no WDK calls, so the codes can be
//! checked on the host and the same constants can be shared with the service.

use crate::policy::{PolicyBlob, PolicyError};

/// Device type we claim. Custom range starts at 0x8000; 0x8330 is ours.
pub const FILE_DEVICE_NETSUPP: u32 = 0x8330;

pub const METHOD_BUFFERED: u32 = 0;
pub const FILE_READ_ACCESS: u32 = 0b01;
pub const FILE_WRITE_ACCESS: u32 = 0b10;
pub const FILE_ANY_ACCESS: u32 = 0b00;

/// Windows `CTL_CODE` macro, evaluated at compile time.
pub const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

pub const IOCTL_NETSUPP_SET_POLICY: u32 = ctl_code(
    FILE_DEVICE_NETSUPP,
    0x800,
    METHOD_BUFFERED,
    FILE_WRITE_ACCESS,
);
pub const IOCTL_NETSUPP_QUERY_POLICY: u32 = ctl_code(
    FILE_DEVICE_NETSUPP,
    0x801,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);
pub const IOCTL_NETSUPP_GET_STATS: u32 = ctl_code(
    FILE_DEVICE_NETSUPP,
    0x802,
    METHOD_BUFFERED,
    FILE_READ_ACCESS,
);
pub const IOCTL_NETSUPP_CLEAR_POLICY: u32 = ctl_code(
    FILE_DEVICE_NETSUPP,
    0x803,
    METHOD_BUFFERED,
    FILE_WRITE_ACCESS,
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ioctl {
    SetPolicy,
    QueryPolicy,
    GetStats,
    ClearPolicy,
}

/// Map a raw code to a known request. Unknown codes must be refused with
/// `STATUS_INVALID_DEVICE_REQUEST` rather than ignored.
pub const fn decode(code: u32) -> Option<Ioctl> {
    match code {
        IOCTL_NETSUPP_SET_POLICY => Some(Ioctl::SetPolicy),
        IOCTL_NETSUPP_QUERY_POLICY => Some(Ioctl::QueryPolicy),
        IOCTL_NETSUPP_GET_STATS => Some(Ioctl::GetStats),
        IOCTL_NETSUPP_CLEAR_POLICY => Some(Ioctl::ClearPolicy),
        _ => None,
    }
}

/// Errors surfaced as NTSTATUS by the dispatch routine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IoctlError {
    UnknownCode,
    BadPolicy(PolicyError),
    /// Output buffer smaller than the structure we must return.
    OutputTooSmall { needed: usize, provided: usize },
}

/// Validate a SET_POLICY request. `input_len` is what the I/O manager reported,
/// not what the caller claims inside the blob.
pub fn check_set_policy(blob: &PolicyBlob, input_len: usize) -> Result<(), IoctlError> {
    crate::policy::validate(blob, input_len).map_err(IoctlError::BadPolicy)
}

/// Validate an output buffer for QUERY_POLICY / GET_STATS.
pub fn check_output(provided: usize, needed: usize) -> Result<(), IoctlError> {
    if provided < needed {
        return Err(IoctlError::OutputTooSmall { needed, provided });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_distinct_and_stable() {
        let codes = [
            IOCTL_NETSUPP_SET_POLICY,
            IOCTL_NETSUPP_QUERY_POLICY,
            IOCTL_NETSUPP_GET_STATS,
            IOCTL_NETSUPP_CLEAR_POLICY,
        ];
        for (i, a) in codes.iter().enumerate() {
            for (j, b) in codes.iter().enumerate() {
                if i != j {
                    assert_ne!(a, b);
                }
            }
        }
        // Pinned so an accidental edit cannot silently change the ABI.
        assert_eq!(IOCTL_NETSUPP_SET_POLICY, 0x8333_2004);
        assert_eq!(IOCTL_NETSUPP_QUERY_POLICY, 0x8333_2008);
        assert_eq!(IOCTL_NETSUPP_GET_STATS, 0x8333_200C);
        assert_eq!(IOCTL_NETSUPP_CLEAR_POLICY, 0x8333_2010);
    }

    #[test]
    fn decode_round_trips() {
        assert_eq!(decode(IOCTL_NETSUPP_SET_POLICY), Some(Ioctl::SetPolicy));
        assert_eq!(decode(0x1234_5678), None);
    }

    #[test]
    fn small_output_is_refused() {
        assert_eq!(check_output(10, 20), Err(IoctlError::OutputTooSmall { needed: 20, provided: 10 }));
        assert_eq!(check_output(20, 20), Ok(()));
    }
}
