//! Persian presentation helpers: digits, bidirectional isolation, sizes, times.
//!
//! The UI renders Persian text natively (WebView2/HarfBuzz), but the console
//! also formats values in Rust for exports, logs, CLI output and JSON payloads
//! consumed by the dashboard. Everything that ends up *inside* Persian prose and
//! is not Persian itself (IP addresses, ports, hex ids, URLs) must be wrapped
//! with Unicode isolates, otherwise the bidirectional algorithm reorders it.

/// Left-to-right isolate (FSI … PDI). Keeps addresses, ports and hex ids in
/// visual left-to-right order even inside a right-to-left paragraph.
pub fn isolate_ltr(value: &str) -> String {
    format!("\u{2068}{value}\u{2069}")
}

/// Convert ASCII digits to Persian (Eastern Arabic-Indic) digits.
pub fn to_persian_digits(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('۰' as u32 + (c as u32 - '0' as u32)).unwrap_or(c),
            other => other,
        })
        .collect()
}

/// Convert Persian/Arabic digits back to ASCII so that user input (ports,
/// IP addresses, exam scores typed on a Persian keyboard) can be parsed.
pub fn to_ascii_digits(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '۰'..='۹' => char::from_u32('0' as u32 + (c as u32 - '۰' as u32)).unwrap_or(c),
            '٠'..='٩' => char::from_u32('0' as u32 + (c as u32 - '٠' as u32)).unwrap_or(c),
            other => other,
        })
        .collect()
}

/// `۱۲٫۴ مگابایت` — binary units, one decimal for MB and above.
pub fn format_bytes_fa(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    let text = if b >= GB {
        format!("{:.1} گیگابایت", b / GB)
    } else if b >= MB {
        format!("{:.1} مگابایت", b / MB)
    } else if b >= KB {
        format!("{:.0} کیلوبایت", b / KB)
    } else {
        format!("{bytes} بایت")
    };
    to_persian_digits(&text).replace('.', "٫")
}

/// `2h 05m`, `12m 30s`, `45s` — the same span as `format_duration_fa`, for the
/// English interface.
pub fn format_duration_en(total_seconds: u64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    if days > 0 {
        format!("{days}d {:02}h", hours)
    } else if hours > 0 {
        format!("{hours}h {:02}m", minutes)
    } else if minutes > 0 {
        format!("{minutes}m {:02}s", seconds)
    } else {
        format!("{seconds}s")
    }
}

/// `1.4 GB`, `812 KB` — the same spans as `format_bytes_fa`, for the English UI.
pub fn format_bytes_en(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// `۲ ساعت و ۵ دقیقه`
pub fn format_duration_fa(total_seconds: u64) -> String {
    let days = total_seconds / 86_400;
    let hours = (total_seconds % 86_400) / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;

    let mut parts: Vec<String> = Vec::new();
    if days > 0 {
        parts.push(format!("{days} روز"));
    }
    if hours > 0 {
        parts.push(format!("{hours} ساعت"));
    }
    if minutes > 0 && days == 0 {
        parts.push(format!("{minutes} دقیقه"));
    }
    if seconds > 0 && days == 0 && hours == 0 {
        parts.push(format!("{seconds} ثانیه"));
    }
    if parts.is_empty() {
        parts.push("۰ ثانیه".to_string());
    }
    let joined = parts.join(" و ");
    to_persian_digits(&joined)
}

/// `همین حالا` / `۳ دقیقه پیش`
pub fn relative_time_fa(age_seconds: i64) -> String {
    let age = age_seconds.max(0);
    let text = if age < 10 {
        "همین حالا".to_string()
    } else if age < 60 {
        format!("{age} ثانیه پیش")
    } else if age < 3_600 {
        format!("{} دقیقه پیش", age / 60)
    } else if age < 86_400 {
        format!("{} ساعت پیش", age / 3_600)
    } else {
        format!("{} روز پیش", age / 86_400)
    };
    to_persian_digits(&text)
}

/// `۷۲٪`
pub fn format_percent_fa(value: f64) -> String {
    to_persian_digits(&format!("{:.0}", value.clamp(0.0, 100.0))) + "٪"
}

/// Persian labels for the compatibility profiles (Section 4 of the spec).
pub fn compat_profile_fa(profile: crate::platform::CompatProfile) -> &'static str {
    use crate::platform::CompatProfile::*;
    match profile {
        Modern => "پشتیبانی کامل",
        Reduced => "پشتیبانی با امکانات محدود",
        Legacy => "پشتیبانی آزمایشی (نسخه‌های قدیمی)",
        Unsupported => "پشتیبانی‌نشده",
    }
}

/// Persian labels for device presence states.
pub fn presence_fa(state: crate::platform::Presence) -> &'static str {
    use crate::platform::Presence::*;
    match state {
        Online => "متصل",
        Offline => "قطع",
        Pending => "در انتظار تأیید",
        Unauthorized => "غیرمجاز",
        Incompatible => "ناسازگار",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_digits_both_ways() {
        assert_eq!(to_persian_digits("192.168.1.10"), "۱۹۲.۱۶۸.۱.۱۰");
        assert_eq!(to_ascii_digits("۱۹۲.۱۶۸.۱.۱۰"), "192.168.1.10");
        assert_eq!(to_ascii_digits("۱۲۳abc"), "123abc");
    }

    #[test]
    fn isolates_ltr_runs() {
        let wrapped = isolate_ltr("192.168.1.10:47824");
        assert!(wrapped.starts_with('\u{2068}'));
        assert!(wrapped.ends_with('\u{2069}'));
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_bytes_fa(512), "۵۱۲ بایت");
        assert_eq!(format_bytes_fa(2048), "۲ کیلوبایت");
        assert!(format_bytes_fa(5 * 1024 * 1024).contains("مگابایت"));
    }

    #[test]
    fn formats_relative_time() {
        assert_eq!(relative_time_fa(0), "همین حالا");
        assert_eq!(relative_time_fa(90), "۱ دقیقه پیش");
        assert_eq!(relative_time_fa(7_200), "۲ ساعت پیش");
    }

    #[test]
    fn formats_percent() {
        assert_eq!(format_percent_fa(42.4), "۴۲٪");
        assert_eq!(format_percent_fa(140.0), "۱۰۰٪");
    }
}
