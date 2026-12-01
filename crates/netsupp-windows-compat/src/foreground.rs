//! What the student has in front of them.
//!
//! A teacher watching thirty thumbnails cannot read what a window title says at
//! 400 pixels, and a thumbnail alone never answers "is anyone actually working?".
//! This module answers both with one cheap call: the process name of the
//! foreground window, plus its title.
//!
//! Deliberate limits, because this is the most sensitive data the agent reports:
//!
//! * **One window, sampled on the health tick.** No history, no window list, no
//!   keystrokes, no clipboard. The console keeps the latest value and nothing
//!   else; the audit log records commands, not window titles.
//! * **The title is truncated and flattened.** Newlines and control characters
//!   are removed and the string is capped at [`MAX_TITLE_CHARS`], so a document
//!   title cannot smuggle a fake "OK" line into a log or a report.
//! * **The path is reduced to a file stem.** `C:\Program Files\...\winword.exe`
//!   becomes `winword`: enough for a teacher, and it does not broadcast the
//!   student's folder layout.
//! * **Failure is normal.** A secure desktop, a higher-integrity foreground
//!   window (UIPI) or a closing process means "unknown", never an error.
//!
//! None of this is a keylogger: it reads the window the OS already says is in
//! front, once every few seconds, and the student's own device keeps no record.

/// Longest title kept, in characters.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest process name kept, in characters.
pub const MAX_PROCESS_CHARS: usize = 48;

/// The window that currently has focus, as far as the agent can see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundApp {
    /// Executable file stem, lower case (`winword`, `chrome`, `code`).
    pub process: String,
    /// Window title, whitespace-collapsed and truncated.
    pub title: String,
}

impl ForegroundApp {
    /// `winword — Report.docx`, with the title omitted when it adds nothing.
    pub fn label(&self) -> String {
        if self.title.is_empty() || self.title.eq_ignore_ascii_case(&self.process) {
            self.process.clone()
        } else {
            format!("{} — {}", self.process, self.title)
        }
    }
}

/// Read the foreground window's process and title.
///
/// Returns `None` on a non-Windows build, on a secure desktop, when the window
/// belongs to a process this session may not query (UIPI), or when it has no
/// title at all.
pub fn foreground_app() -> Option<ForegroundApp> {
    #[cfg(windows)]
    {
        platform::foreground_app()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Collapse whitespace and drop control characters, then truncate on a character
/// boundary.
pub fn clean_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_TITLE_CHARS * 2));
    let mut last_was_space = false;
    for ch in raw.chars() {
        // Whitespace first: a tab or a newline is also a control character, and
        // the point is to turn it into one space rather than drop it.
        if ch.is_whitespace() {
            if !last_was_space && !out.is_empty() {
                out.push(' ');
            }
            last_was_space = true;
            continue;
        }
        if ch.is_control() || ch == '\u{200b}' {
            continue;
        }
        last_was_space = false;
        out.push(ch);
        if out.chars().count() >= MAX_TITLE_CHARS {
            break;
        }
    }
    out.trim_end().to_string()
}

/// Reduce a full image path to its lower-case file stem.
pub fn process_name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let mut out: String = stem.chars().take(MAX_PROCESS_CHARS).collect();
    out.make_ascii_lowercase();
    out
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    use windows::core::PWSTR;

    use super::{ForegroundApp, clean_title, process_name};

    pub fn foreground_app() -> Option<ForegroundApp> {
        unsafe {
            let window: HWND = GetForegroundWindow();
            if window.is_invalid() {
                return None;
            }

            let mut pid = 0u32;
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                window,
                Some(&mut pid),
            );
            if pid == 0 {
                return None;
            }

            let process = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(handle) => {
                    let mut buffer = [0u16; 1024];
                    let mut size = buffer.len() as u32;
                    let read = QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_WIN32,
                        PWSTR(buffer.as_mut_ptr()),
                        &mut size,
                    );
                    let _ = CloseHandle(handle);
                    if read.is_err() || size == 0 {
                        return None;
                    }
                    process_name(&String::from_utf16_lossy(&buffer[..size as usize]))
                }
                Err(_) => return None,
            };
            if process.is_empty() {
                return None;
            }

            let mut title_buffer = [0u16; 512];
            let len = GetWindowTextW(window, &mut title_buffer);
            let title = if len > 0 {
                clean_title(&String::from_utf16_lossy(
                    &title_buffer[..len.min(title_buffer.len() as i32) as usize],
                ))
            } else {
                String::new()
            };

            Some(ForegroundApp { process, title })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_flattened_and_capped() {
        assert_eq!(clean_title("Report  —\tfinal\n\nv2"), "Report — final v2");
        assert_eq!(clean_title("   "), "");
        assert_eq!(clean_title("a\u{7}b\u{1b}[31m"), "ab[31m");
        let long = "x".repeat(200);
        assert_eq!(clean_title(&long).chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn process_is_the_file_stem() {
        assert_eq!(
            process_name(r"C:\Program Files\Microsoft Office\WINWORD.EXE"),
            "winword"
        );
        assert_eq!(process_name("/usr/bin/Code"), "code");
        assert_eq!(process_name("chrome"), "chrome");
        assert_eq!(process_name(""), "");
    }

    #[test]
    fn label_skips_a_redundant_title() {
        let app = ForegroundApp {
            process: "code".into(),
            title: "Code".into(),
        };
        assert_eq!(app.label(), "code");
        let app = ForegroundApp {
            process: "winword".into(),
            title: "Report.docx".into(),
        };
        assert_eq!(app.label(), "winword — Report.docx");
    }

    #[cfg(windows)]
    #[test]
    fn reads_a_foreground_window_or_reports_unknown() {
        // A headless or locked session legitimately has none; what must never
        // happen is a panic or a title that still contains a newline.
        if let Some(app) = foreground_app() {
            assert!(!app.process.is_empty());
            assert!(!app.title.contains('\n'));
            assert!(app.title.chars().count() <= MAX_TITLE_CHARS);
        }
    }
}
