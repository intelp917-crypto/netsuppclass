//! Opening one http link in whatever program this Windows user reads pages
//! with. Used for the student's PDF reader, which is a loopback page.

/// Hand `url` to the shell. Failure is not fatal: the reader is still served.
#[cfg(windows)]
pub fn open_url(url: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    let file: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    // 1 is SW_SHOWNORMAL: a normal window, not one this program maximizes.
    let _ = unsafe {
        ShellExecuteW(
            0,
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
}

#[cfg(not(windows))]
pub fn open_url(url: &str) {
    eprintln!("open: {url}");
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_host_without_windows_only_prints_the_link() {
        #[cfg(not(windows))]
        super::open_url("http://127.0.0.1:1/");
    }
}
