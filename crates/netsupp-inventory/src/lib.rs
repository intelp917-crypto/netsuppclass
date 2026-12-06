//! What a classroom console may know about a student's machine, collected in
//! user mode: the name Windows shows, the Windows build, the local IPv4
//! address, the logged-in user, the room label and the few device facts the
//! plan allows. No keystrokes, no browsing content and no kernel driver.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Inventory {
    pub hostname: String,
    pub os: String,
    pub ip: String,
    pub user: String,
    pub room: String,
    /// `None` when Windows does not report a battery (a desktop).
    pub battery_percent: Option<u8>,
    pub wifi_ssid: Option<String>,
    /// 0–100, `None` when the machine is not on Wi-Fi.
    pub wifi_signal: Option<u8>,
    /// Number of present USB devices, `None` when the device tree cannot be read.
    pub usb_count: Option<u8>,
}

/// Collect the facts that need no administrator and no network request.
/// `display_name` and `room` come from this computer's `settings.json`.
pub fn collect(display_name: &str, room: &str) -> Inventory {
    let system = netsupp_win::inventory::collect();
    Inventory {
        hostname: if display_name.trim().is_empty() {
            system.hostname
        } else {
            display_name.trim().to_string()
        },
        os: system.os,
        ip: system.ip,
        user: system.user,
        room: room.trim().to_string(),
        battery_percent: system.battery_percent,
        wifi_ssid: system.wifi_ssid,
        wifi_signal: system.wifi_signal,
        usb_count: system.usb_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_display_name_wins_over_the_plain_host_name() {
        let inventory = collect("کلاس ۱۰۲", "آزمایشگاه ۳");
        assert!(!inventory.hostname.is_empty());
        assert_eq!(inventory.hostname, "کلاس ۱۰۲");
        assert_eq!(inventory.room, "آزمایشگاه ۳");
    }

    #[test]
    fn the_room_is_trimmed() {
        let inventory = collect("", "  اتاق ۲  ");
        assert_eq!(inventory.room, "اتاق ۲");
    }
}
