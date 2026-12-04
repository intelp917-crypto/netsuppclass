//! «آمادگی کارگاه» — one glance before the bell (M1).
//!
//! The console already knows everything this needs: the health report, the
//! inventory, the connection state and the clock of every device. This module
//! turns that into one verdict per machine with the reason in plain Persian, so
//! a teacher can fix the room before the lesson instead of during it.
//!
//! The rules are pure, so they are tested without a network: the caller only
//! assembles [`Input`].

/// Less free disk space than this is an error: the agent and the assignment
/// bundles need room.
pub const MIN_DISK_MB: u32 = 2_048;
/// A machine whose clock is this far from the console's cannot take a fair place
/// in a timed assignment, so it is at least a warning.
pub const MAX_CLOCK_SKEW_SECS: i64 = 120;
/// A device heard from longer ago than this is not "ready" even if it is listed.
pub const MAX_SILENCE_SECS: i64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ready,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ready => "ready",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }

    pub fn fa(self) -> &'static str {
        match self {
            Level::Ready => "آماده",
            Level::Warn => "هشدار",
            Level::Error => "ایراد",
        }
    }
}

pub struct Input<'a> {
    pub connected: bool,
    pub authorized: bool,
    pub agent_version: &'a str,
    /// Console clock minus the device's reported clock, in seconds.
    pub clock_skew_secs: i64,
    pub toolchains: usize,
    pub disk_free_mb: u32,
    /// Seconds since the last health report; `None` when none arrived yet.
    pub silence_secs: Option<i64>,
}

impl Input<'_> {
    /// The level and the reasons, most important first.
    pub fn evaluate(&self, expected_version: &str) -> (Level, Vec<String>) {
        let mut level = Level::Ready;
        let mut reasons = Vec::new();
        if !self.connected {
            reasons.push("به کلاس وصل نیست".to_string());
            level = Level::Error;
        }
        if !self.authorized {
            reasons.push("در کنسول تأیید نشده است".to_string());
            level = Level::Error;
        }
        if self.disk_free_mb < MIN_DISK_MB {
            reasons.push(format!(
                "فضای دیسک کم است ({})",
                netsupp_core::persian::format_bytes_fa(u64::from(self.disk_free_mb) * 1024 * 1024)
            ));
            level = Level::Error;
        }
        if !self.agent_version.is_empty()
            && self.agent_version.split_whitespace().next() != Some(expected_version)
        {
            reasons.push(format!(
                "نسخهٔ عامل {} است، کنسول {}",
                self.agent_version, expected_version
            ));
            if level == Level::Ready {
                level = Level::Warn;
            }
        }
        if self.clock_skew_secs.abs() > MAX_CLOCK_SKEW_SECS {
            reasons.push(format!(
                "ساعت رایانه {} با کنسول اختلاف دارد",
                netsupp_core::persian::format_duration_fa(self.clock_skew_secs.unsigned_abs())
            ));
            if level == Level::Ready {
                level = Level::Warn;
            }
        }
        if matches!(self.silence_secs, Some(seconds) if seconds > MAX_SILENCE_SECS) {
            reasons.push("مدتی است گزارشی نفرستاده".to_string());
            if level == Level::Ready {
                level = Level::Warn;
            }
        }
        if self.toolchains == 0 {
            reasons.push("هیچ ابزار برنامه‌نویسی پیدا نشد".to_string());
            if level == Level::Ready {
                level = Level::Warn;
            }
        }
        if reasons.is_empty() {
            reasons.push("همه‌چیز مرتب است".to_string());
        }
        (level, reasons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input<'static> {
        Input {
            connected: true,
            authorized: true,
            agent_version: "1.18.0",
            clock_skew_secs: 0,
            toolchains: 3,
            disk_free_mb: 20_000,
            silence_secs: Some(4),
        }
    }

    #[test]
    fn a_healthy_device_is_ready() {
        let (level, reasons) = input().evaluate("1.18.0");
        assert_eq!(level, Level::Ready);
        assert_eq!(reasons, vec!["همه‌چیز مرتب است".to_string()]);
    }

    #[test]
    fn a_disconnected_device_is_an_error() {
        let mut offline = input();
        offline.connected = false;
        let (level, reasons) = offline.evaluate("1.18.0");
        assert_eq!(level, Level::Error);
        assert!(reasons.iter().any(|reason| reason.contains("وصل نیست")));
    }

    #[test]
    fn a_wrong_clock_is_a_warning_with_the_gap() {
        let mut skewed = input();
        skewed.clock_skew_secs = -300;
        let (level, reasons) = skewed.evaluate("1.18.0");
        assert_eq!(level, Level::Warn);
        assert!(reasons.iter().any(|reason| reason.contains("اختلاف")));
    }

    #[test]
    fn an_old_agent_and_no_toolchains_are_reported() {
        let mut old = input();
        old.agent_version = "1.17.0";
        let (level, reasons) = old.evaluate("1.18.0");
        assert_eq!(level, Level::Warn);
        assert!(reasons.iter().any(|reason| reason.contains("1.17.0")));

        let mut bare = input();
        bare.toolchains = 0;
        let (_, reasons) = bare.evaluate("1.18.0");
        assert!(reasons.iter().any(|reason| reason.contains("ابزار")));
    }

    #[test]
    fn a_full_disk_is_an_error_and_outranks_a_warning() {
        let mut full = input();
        full.toolchains = 0;
        full.disk_free_mb = 100;
        let (level, _) = full.evaluate("1.18.0");
        assert_eq!(level, Level::Error, "an error survives a later warning");
    }

    #[test]
    fn a_silent_device_is_a_warning() {
        let mut silent = input();
        silent.silence_secs = Some(600);
        let (level, _) = silent.evaluate("1.18.0");
        assert_eq!(level, Level::Warn);
    }
}
