//! Persian (Farsi) user-facing text.
//!
//! The product has **one** language: Persian. There is no English UI and no
//! language switch — this crate exists so that the strings used by the Rust side
//! (CLI output, JSON field labels, notifications, error messages shown in the
//! dashboard) live in one place, are unit-tested for accidental English, and can
//! be revised without touching logic.
//!
//! The dashboard's own HTML/CSS carries its copy inline for layout reasons; the
//! labels that must agree with the backend (presence states, audit actions,
//! compatibility profiles) come from `netsupp-core` / `netsupp-audit` so there is
//! exactly one source of truth per term.

/// Display-order conversion for text engines without bidi (the native console).
pub mod rtl;

/// Top-level navigation and page titles.
pub mod ui {
    pub const APP_TITLE: &str = "NetSupp Classroom";
    pub const APP_SUBTITLE: &str = "Classroom management and monitoring";
    pub const NAV_DASHBOARD: &str = "Dashboard";
    pub const NAV_DEVICES: &str = "Devices";
    pub const NAV_CLASSROOMS: &str = "Classes";
    pub const NAV_EVENTS: &str = "Events";
    pub const NAV_ABOUT: &str = "About";
    pub const SEARCH_PLACEHOLDER: &str = "Search device, user or network address…";
    pub const FILTER_ALL: &str = "All";
    pub const FILTER_ONLINE: &str = "Online";
    pub const FILTER_OFFLINE: &str = "Offline";
    pub const FILTER_PENDING: &str = "Awaiting approval";
    pub const STAT_TOTAL: &str = "Devices";
    pub const STAT_ONLINE: &str = "Online";
    pub const STAT_OFFLINE: &str = "Offline";
    pub const STAT_PENDING: &str = "Awaiting approval";
    pub const STAT_SESSIONS: &str = "Active sessions";
    pub const BTN_MESSAGE: &str = "Send message";
    pub const BTN_LOCK: &str = "Lock screen";
    pub const BTN_SHUTDOWN: &str = "Shut down";
    pub const BTN_RESTART: &str = "Restart";
    pub const BTN_LOGOFF: &str = "Sign out";
    pub const BTN_WATCH: &str = "Live view";
    pub const BTN_STOP_WATCH: &str = "Stop viewing";
    pub const BTN_APPROVE: &str = "Approve device";
    pub const BTN_BLOCK: &str = "Block";
    pub const BTN_REFRESH: &str = "Refresh";
    pub const ENROLLMENT_TITLE: &str = "Device class code";
    pub const ENROLLMENT_HELP: &str =
        "Type this code in the student agent to connect the device to this console.";
    pub const NO_DEVICES: &str = "No devices yet. Run the student agent on the lab computers.";
    pub const SELECT_DEVICE: &str = "Select a device to see its details.";
    pub const CONFIRM_DANGER: &str = "This command runs on the student computer. Continue?";
    pub const ABOUT_CREDITS: &str = "Credits";
    pub const DISCOVERY_ACTIVE: &str = "Automatic discovery is on";
    pub const DISCOVERY_OFF: &str = "Automatic discovery is off";
    pub const OFFLINE_MODE: &str = "Fully local (no internet needed)";
}

/// Status/verb phrases used in notifications and the event log.
pub mod messages {
    pub const CONNECTED: &str = "Connected";
    pub const DISCONNECTED: &str = "Disconnected";
    pub const ENROLLED: &str = "Device enrolled";
    pub const UNAUTHORIZED: &str = "This device is not allowed to connect";
    pub const WATCHING: &str = "Showing the student screen";
    pub const WATCH_ENDED: &str = "Screen viewing ended";
    pub const COMMAND_SENT: &str = "Command sent";
    pub const COMMAND_DONE: &str = "Command succeeded";
    pub const COMMAND_FAILED: &str = "Command failed";
    pub const MESSAGE_DELIVERED: &str = "Message delivered";
    pub const DRIVER_LOADED: &str = "Kernel driver loaded";
    pub const DRIVER_ABSENT: &str = "Kernel driver not loaded; core features only";
    pub const NO_INTERNET_NEEDED: &str = "Everything works on the local network";
}

/// Field labels shared between the dashboard and exported reports.
pub mod fields {
    pub const DEVICE_NAME: &str = "Device";
    pub const STUDENT: &str = "Student";
    pub const IP: &str = "Network address";
    pub const OS: &str = "OS";
    pub const ARCH: &str = "Arch";
    pub const STATUS: &str = "State";
    pub const LAST_SEEN: &str = "Last seen";
    pub const CPU: &str = "CPU";
    pub const MEMORY: &str = "Memory";
    pub const PROFILE: &str = "Support level";
    pub const AGENT_VERSION: &str = "Agent version";
    pub const CLASSROOM: &str = "Class";
    pub const CAPTURE: &str = "Capture method";
    pub const DRIVER: &str = "Driver";
    pub const UPTIME: &str = "Uptime";
}

/// JSON-safe error codes, kept aligned with the dashboard's toast messages.
pub fn error_text_fa(code: u16) -> &'static str {
    match code {
        400 => "Bad request",
        401 => "Not authenticated",
        403 => "Not allowed",
        404 => "Not found",
        409 => "The device state does not allow that",
        426 => "Unsupported protocol; update the agent",
        429 => "Too many attempts",
        500 => "Internal error",
        _ => "Unknown error",
    }
}

/// Today's date and time in Jalali, for headers and exports.
pub fn now_fa() -> String {
    let secs = netsupp_core::jalali::unix_seconds_now();
    let date = netsupp_core::jalali::from_unix_seconds(secs);
    format!(
        "{} {}",
        netsupp_core::jalali::weekday_name_fa(&date),
        date.format_fa()
    )
}

/// `۰۹:۰۵` — a 24-hour clock written with Persian digits. Kept for the Jalali clock
/// tests and any Persian-formatted output; the English UI shows the clock with Latin
/// digits and the Rust side only formats, it never guesses a timezone.
pub fn clock_fa(hour: u32, minute: u32) -> String {
    netsupp_core::persian::to_persian_digits(&format!("{hour:02}:{minute:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guards against Persian text leaking back into the English interface: a
    /// single mirrored label is what made the window look broken.
    #[test]
    fn user_facing_strings_are_english() {
        let strings = [
            ui::APP_TITLE,
            ui::NAV_DASHBOARD,
            ui::BTN_MESSAGE,
            ui::NO_DEVICES,
            ui::ENROLLMENT_HELP,
            messages::COMMAND_FAILED,
            fields::DEVICE_NAME,
            fields::STATUS,
            error_text_fa(403),
            error_text_fa(500),
        ];
        for text in strings {
            assert!(
                !text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
                "string is not English: {text}"
            );
        }
    }

    #[test]
    fn formats_jalali_now() {
        let text = now_fa();
        assert!(text.contains(' '));
        assert!(text.chars().any(|c| ('\u{06F0}'..='\u{06F9}').contains(&c)));
    }

    #[test]
    fn formats_clock() {
        assert_eq!(clock_fa(9, 5), "۰۹:۰۵");
    }
}
