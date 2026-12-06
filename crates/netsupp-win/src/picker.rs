//! The one Windows dialog the window needs: choosing a file to send.
//!
//! The console used to take a typed path, which asked a teacher to know where
//! Windows keeps a file. `GetOpenFileNameW` is the dialog every Windows program
//! shows, so the path comes back from the same place Explorer would give it.

use std::path::PathBuf;

/// Ask for one existing file. `None` means the teacher closed the dialog.
#[cfg(windows)]
pub fn pick_file(title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    let mut name = [0u16; 4096];
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    // The filter is a run of pairs ending in an empty pair; both halves must
    // carry their own zero.
    let filter: Vec<u16> = "همهٔ فایل‌ها\0*.*\0PDF\0*.pdf\0\0".encode_utf16().collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = name.as_mut_ptr();
    dialog.nMaxFile = name.len() as u32;
    dialog.lpstrTitle = title.as_ptr();
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let end = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    let path = String::from_utf16_lossy(&name[..end]);
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

/// Every supported machine is Windows; this keeps the crate compiling and its
/// tests running on a host without Win32.
#[cfg(not(windows))]
pub fn pick_file(_title: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_host_without_windows_gets_no_dialog() {
        #[cfg(not(windows))]
        assert!(super::pick_file("test").is_none());
    }
}
