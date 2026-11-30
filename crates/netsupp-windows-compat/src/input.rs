//! Low-level input injection (`SendInput`) and keyboard-layout sync.
//!
//! ## Design decisions
//!
//! * **Scan codes, not characters.** The console sends `KEYEVENTF_SCANCODE`
//!   events so the student's layout and IME decide the character, exactly as if
//!   the physical keyboard were pressed. Sending Unicode characters instead
//!   breaks Persian input under an IME and produces the wrong glyphs under a
//!   mismatched layout.
//! * **Absolute coordinates.** Pointer positions travel as 0..=65535 on both
//!   axes and are injected with `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`,
//!   which covers multi-monitor arrangements without knowing the monitor count.
//! * **One call per batch.** A batch becomes a single `SendInput`, so the OS
//!   applies the events atomically with respect to other injection sources.
//!
//! ## Honest limits
//!
//! `SendInput` obeys UIPI: it cannot reach a window owned by a process with a
//! higher integrity level (an elevated app, or the UAC secure desktop). Such
//! windows silently ignore the events. Ctrl+Alt+Del is a Secure Attention
//! Sequence and is *not* injectable at all; only `SendSAS` from a signed service
//! can request it, which this build does not do. Both limits are reported by the
//! capability probe and documented in `docs/SECURITY_MODEL.md`.

use netsupp_protocol::{InputEvent, MouseButton};

/// Result of one batch injection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InjectReport {
    pub applied: u16,
    pub error: Option<String>,
}

/// Normalise a pixel position on a `width`×`height` desktop to the 0..=65535
/// range used by `SendInput`. Pure so it is testable on every platform.
pub fn normalize_point(x: i32, y: i32, width: i32, height: i32) -> (u16, u16) {
    if width <= 0 || height <= 0 {
        return (0, 0);
    }
    let nx = (x.clamp(0, width - 1) as i64 * 65_535 / (width as i64 - 1).max(1)) as u16;
    let ny = (y.clamp(0, height - 1) as i64 * 65_535 / (height as i64 - 1).max(1)) as u16;
    (nx, ny)
}

/// The value the console should send as `layout_hkl`: its own active keyboard
/// layout, so the agent can switch the student's foreground window to match.
#[cfg(windows)]
pub fn current_layout() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    unsafe { GetKeyboardLayout(0).0 as u32 }
}

#[cfg(not(windows))]
pub fn current_layout() -> u32 {
    0
}

/// Ask the foreground window to activate `hkl`. A window is free to ignore this
/// (some games and full-screen apps do); the scan codes still arrive, just under
/// the student's own layout.
#[cfg(windows)]
pub fn post_layout_to_foreground(hkl: u32) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
    };
    if hkl == 0 {
        return;
    }
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return;
        }
        let _ = PostMessageW(
            Some(hwnd),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(hkl as isize),
        );
    }
}

#[cfg(not(windows))]
pub fn post_layout_to_foreground(_hkl: u32) {}

/// Inject one batch. Every event is validated before any is sent: a malformed
/// batch must not leave half a chord pressed.
#[cfg(windows)]
pub fn inject(events: &[InputEvent]) -> InjectReport {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEINPUT, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
        MOUSE_EVENT_FLAGS, SendInput, VIRTUAL_KEY,
    };

    if events.is_empty() {
        return InjectReport::default();
    }
    if events.len() > 256 {
        return InjectReport {
            applied: 0,
            error: Some("دسته ورودی بیش از حد بزرگ است".into()),
        };
    }

    let mut inputs: Vec<INPUT> = Vec::with_capacity(events.len());
    for event in events {
        match event {
            InputEvent::MoveAbs { x, y } => {
                // The console already normalises; clamp again so a compromised
                // console cannot send a coordinate that wraps the pointer to the
                // other edge of the virtual desktop.
                let dx = i32::from(*x).min(65_535);
                let dy = i32::from(*y).min(65_535);
                inputs.push(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            InputEvent::Button { button, down } => {
                let flag: MOUSE_EVENT_FLAGS = match (button, down) {
                    (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
                    (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
                    (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                    (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
                    (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
                };
                inputs.push(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: 0,
                            dwFlags: flag,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            InputEvent::Wheel { delta } => {
                inputs.push(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: (i32::from(*delta) * 120) as u32,
                            dwFlags: MOUSEEVENTF_WHEEL,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
            InputEvent::Key {
                scan,
                extended,
                down,
            } => {
                let mut flags = KEYEVENTF_SCANCODE;
                if *extended {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if !*down {
                    flags |= KEYEVENTF_KEYUP;
                }
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: *scan,
                            dwFlags: flags as KEYBD_EVENT_FLAGS,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }
    }

    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        InjectReport {
            applied: sent as u16,
            error: None,
        }
    } else {
        let code = unsafe { windows::Win32::Foundation::GetLastError() };
        InjectReport {
            applied: sent as u16,
            error: Some(format!(
                "تزریق ورودی ناقص انجام شد ({}/{}، خطای {}) — احتمالاً پنجره مقصد با دسترسی بالاتر باز است",
                sent,
                inputs.len(),
                code.0
            )),
        }
    }
}

#[cfg(not(windows))]
pub fn inject(events: &[InputEvent]) -> InjectReport {
    InjectReport {
        applied: 0,
        error: Some(format!(
            "تزریق ورودی روی این سیستم‌عامل پشتیبانی نمی‌شود ({} رویداد نادیده گرفته شد)",
            events.len()
        )),
    }
}

/// Release the modifiers and mouse buttons a stuck connection could otherwise
/// leave held. Called when a control session ends, including after a crash of the
/// console side.
#[cfg(windows)]
pub fn release_all() {
    let keys: &[(u16, bool)] = &[
        (0x2A, false), // left shift
        (0x36, false), // right shift
        (0x1D, false), // left ctrl
        (0x1D, true),  // right ctrl
        (0x38, false), // left alt
        (0x38, true),  // right alt
        (0x5B, true),  // left win
        (0x5C, true),  // right win
    ];
    let mut inputs: Vec<InputEvent> = keys
        .iter()
        .map(|(scan, extended)| InputEvent::Key {
            scan: *scan,
            extended: *extended,
            down: false,
        })
        .collect();
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        inputs.push(InputEvent::Button { button, down: false });
    }
    let _ = inject(&inputs);
}

#[cfg(not(windows))]
pub fn release_all() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_map_to_full_range() {
        assert_eq!(normalize_point(0, 0, 1920, 1080), (0, 0));
        assert_eq!(normalize_point(1919, 1079, 1920, 1080), (65_535, 65_535));
    }

    #[test]
    fn outside_the_screen_is_clamped() {
        assert_eq!(normalize_point(-50, 5000, 1920, 1080), (0, 65_535));
    }

    #[test]
    fn degenerate_size_is_safe() {
        assert_eq!(normalize_point(10, 10, 0, 0), (0, 0));
        assert_eq!(normalize_point(10, 10, 1, 1), (0, 0));
    }

    #[test]
    fn empty_batch_is_a_noop_on_every_platform() {
        // On Windows this really calls SendInput with an empty slice.
        assert_eq!(inject(&[]), InjectReport::default());
    }

    #[cfg(not(windows))]
    #[test]
    fn unsupported_platform_reports_an_error() {
        let report = inject(&[InputEvent::Wheel { delta: 1 }]);
        assert!(report.error.is_some());
        assert_eq!(report.applied, 0);
    }
}
