//! The Windows Data Protection API, so the student's seed never sits on disk
//! in the clear.
//!
//! The seed is protected with machine scope: every user of that one computer
//! can unprotect it, and no other computer can, so a student who changes the
//! Windows account keeps the same class identity instead of enrolling again.

use std::io;

/// Encrypt bytes for this machine. The result can be read only on the
/// computer that wrote it; a copy taken to another computer does not open.
#[cfg(windows)]
pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let flags = CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN;
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    let _ = unsafe { LocalFree(output.pbData.cast()) };
    Ok(bytes)
}

/// Decrypt bytes this machine wrote. Bytes from another computer fail with
/// an operating-system error; the caller treats that as a first run.
#[cfg(windows)]
pub fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: sealed.len() as u32,
        pbData: sealed.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    let _ = unsafe { LocalFree(output.pbData.cast()) };
    Ok(bytes)
}

#[cfg(not(windows))]
pub fn protect(_plain: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "DPAPI exists only on Windows",
    ))
}

#[cfg(not(windows))]
pub fn unprotect(_sealed: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "DPAPI exists only on Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_round_trips() {
        let seed = [7u8; 32];
        let sealed = protect(&seed).expect("a writable folder");
        assert_ne!(sealed, seed, "the sealed seed must not be the seed");
        assert_eq!(
            unprotect(&sealed).expect("the same computer"),
            seed.to_vec()
        );
    }

    #[test]
    fn a_damaged_seed_is_refused() {
        let sealed = protect(&[9u8; 32]).expect("a writable folder");
        let mut damaged = sealed.clone();
        damaged[0] ^= 0xff;
        assert!(unprotect(&damaged).is_err());
        assert!(unprotect(&[]).is_err());
    }
}
