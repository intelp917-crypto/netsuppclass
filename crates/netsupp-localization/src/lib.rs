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
    pub const APP_TITLE: &str = "نتساپ کلاس";
    pub const APP_SUBTITLE: &str = "مدیریت و پایش کلاس رایانه";
    pub const NAV_DASHBOARD: &str = "داشبورد";
    pub const NAV_DEVICES: &str = "دستگاه‌ها";
    pub const NAV_CLASSROOMS: &str = "کلاس‌ها";
    pub const NAV_EVENTS: &str = "رویدادها";
    pub const NAV_ABOUT: &str = "درباره";
    pub const SEARCH_PLACEHOLDER: &str = "جست‌وجوی دستگاه، کاربر یا نشانی شبکه…";
    pub const FILTER_ALL: &str = "همه";
    pub const FILTER_ONLINE: &str = "آنلاین";
    pub const FILTER_OFFLINE: &str = "آفلاین";
    pub const FILTER_PENDING: &str = "در انتظار تأیید";
    pub const STAT_TOTAL: &str = "دستگاه‌ها";
    pub const STAT_ONLINE: &str = "آنلاین";
    pub const STAT_OFFLINE: &str = "آفلاین";
    pub const STAT_PENDING: &str = "در انتظار تأیید";
    pub const STAT_SESSIONS: &str = "نشست‌های فعال";
    pub const BTN_MESSAGE: &str = "ارسال پیام";
    pub const BTN_LOCK: &str = "قفل صفحه";
    pub const BTN_SHUTDOWN: &str = "خاموش‌کردن";
    pub const BTN_RESTART: &str = "راه‌اندازی مجدد";
    pub const BTN_LOGOFF: &str = "خروج از حساب";
    pub const BTN_WATCH: &str = "نمایش زنده";
    pub const BTN_STOP_WATCH: &str = "پایان نمایش";
    pub const BTN_APPROVE: &str = "تأیید دستگاه";
    pub const BTN_BLOCK: &str = "مسدودکردن";
    pub const BTN_REFRESH: &str = "به‌روزرسانی";
    pub const ENROLLMENT_TITLE: &str = "کد کلاس دستگاه";
    pub const ENROLLMENT_HELP: &str =
        "این کد را در عامل دانش‌آموز وارد کنید تا دستگاه به این کنسول وصل شود.";
    pub const NO_DEVICES: &str = "هنوز دستگاهی نیست. عامل دانش‌آموز را روی رایانه‌های کارگاه اجرا کنید.";
    pub const SELECT_DEVICE: &str = "برای دیدن جزئیات، یک دستگاه را انتخاب کنید.";
    pub const CONFIRM_DANGER: &str = "این فرمان روی رایانهٔ دانش‌آموز اجرا می‌شود. ادامه می‌دهید؟";
    pub const ABOUT_CREDITS: &str = "شناسنامه";
    pub const DISCOVERY_ACTIVE: &str = "جست‌وجوی خودکار روشن است";
    pub const DISCOVERY_OFF: &str = "جست‌وجوی خودکار خاموش است";
    pub const OFFLINE_MODE: &str = "کاملاً محلی (بدون نیاز به اینترنت)";
}

/// Status/verb phrases used in notifications and the event log.
pub mod messages {
    pub const CONNECTED: &str = "وصل شد";
    pub const DISCONNECTED: &str = "قطع شد";
    pub const ENROLLED: &str = "دستگاه ثبت شد";
    pub const UNAUTHORIZED: &str = "این دستگاه اجازهٔ اتصال ندارد";
    pub const WATCHING: &str = "صفحهٔ دانش‌آموز نمایش داده می‌شود";
    pub const WATCH_ENDED: &str = "نمایش صفحه پایان یافت";
    pub const COMMAND_SENT: &str = "فرمان ارسال شد";
    pub const COMMAND_DONE: &str = "فرمان اجرا شد";
    pub const COMMAND_FAILED: &str = "فرمان اجرا نشد";
    pub const MESSAGE_DELIVERED: &str = "پیام رسید";
    pub const DRIVER_LOADED: &str = "درایور هسته بارگذاری شده است";
    pub const DRIVER_ABSENT: &str = "درایور هسته بارگذاری نشده؛ فقط قابلیت‌های اصلی";
    pub const NO_INTERNET_NEEDED: &str = "همه‌چیز روی شبکهٔ محلی کار می‌کند";
}

/// Field labels shared between the dashboard and exported reports.
pub mod fields {
    pub const DEVICE_NAME: &str = "دستگاه";
    pub const STUDENT: &str = "دانش‌آموز";
    pub const IP: &str = "نشانی شبکه";
    pub const OS: &str = "سیستم‌عامل";
    pub const ARCH: &str = "معماری";
    pub const STATUS: &str = "وضعیت";
    pub const LAST_SEEN: &str = "آخرین بازدید";
    pub const CPU: &str = "پردازنده";
    pub const MEMORY: &str = "حافظه";
    pub const PROFILE: &str = "سطح پشتیبانی";
    pub const AGENT_VERSION: &str = "نسخهٔ عامل";
    pub const CLASSROOM: &str = "کلاس";
    pub const CAPTURE: &str = "روش تصویربرداری";
    pub const DRIVER: &str = "درایور";
    pub const UPTIME: &str = "زمان کارکرد";
}

/// JSON-safe error codes, kept aligned with the dashboard's toast messages.
pub fn error_text_fa(code: u16) -> &'static str {
    match code {
        400 => "درخواست نامعتبر است",
        401 => "احراز هویت نشده است",
        403 => "اجازه ندارید",
        404 => "پیدا نشد",
        409 => "وضعیت دستگاه اجازهٔ این کار را نمی‌دهد",
        426 => "پروتکل پشتیبانی نمی‌شود؛ عامل را به‌روز کنید",
        429 => "تلاش‌های بیش از حد",
        500 => "خطای داخلی",
        _ => "خطای ناشناخته",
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
    fn user_facing_strings_are_persian() {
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
                text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
                "string is not Persian: {text}"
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
