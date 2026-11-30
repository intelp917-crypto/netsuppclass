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
    pub const APP_TITLE: &str = "نت‌ساپ کلاس";
    pub const APP_SUBTITLE: &str = "سامانه مدیریت و پایش کلاس درس";
    pub const NAV_DASHBOARD: &str = "داشبورد";
    pub const NAV_DEVICES: &str = "دستگاه‌ها";
    pub const NAV_CLASSROOMS: &str = "کلاس‌ها";
    pub const NAV_EVENTS: &str = "رویدادها";
    pub const NAV_ABOUT: &str = "درباره";
    pub const SEARCH_PLACEHOLDER: &str = "جستجوی نام دستگاه، کاربر یا نشانی شبکه…";
    pub const FILTER_ALL: &str = "همه";
    pub const FILTER_ONLINE: &str = "متصل";
    pub const FILTER_OFFLINE: &str = "قطع";
    pub const FILTER_PENDING: &str = "در انتظار تأیید";
    pub const STAT_TOTAL: &str = "کل دستگاه‌ها";
    pub const STAT_ONLINE: &str = "متصل";
    pub const STAT_OFFLINE: &str = "قطع";
    pub const STAT_PENDING: &str = "در انتظار تأیید";
    pub const STAT_SESSIONS: &str = "نشست‌های فعال";
    pub const BTN_MESSAGE: &str = "ارسال پیام";
    pub const BTN_LOCK: &str = "قفل صفحه";
    pub const BTN_SHUTDOWN: &str = "خاموش کردن";
    pub const BTN_RESTART: &str = "راه‌اندازی مجدد";
    pub const BTN_LOGOFF: &str = "خروج کاربر";
    pub const BTN_WATCH: &str = "پایش زنده";
    pub const BTN_STOP_WATCH: &str = "پایان پایش";
    pub const BTN_APPROVE: &str = "تأیید دستگاه";
    pub const BTN_BLOCK: &str = "مسدود کردن";
    pub const BTN_REFRESH: &str = "به‌روزرسانی";
    pub const ENROLLMENT_TITLE: &str = "کد ثبت دستگاه";
    pub const ENROLLMENT_HELP: &str =
        "این کد را در عامل دانش‌آموز وارد کنید تا دستگاه به این کنسول متصل شود.";
    pub const NO_DEVICES: &str = "هنوز دستگاهی شناسایی نشده است. عامل دانش‌آموز را روی رایانه‌های آزمایشگاه اجرا کنید.";
    pub const SELECT_DEVICE: &str = "برای مشاهده جزئیات، یک دستگاه را انتخاب کنید.";
    pub const CONFIRM_DANGER: &str = "این فرمان روی رایانه دانش‌آموز اجرا می‌شود. ادامه می‌دهید؟";
    pub const ABOUT_CREDITS: &str = "شناسنامه نرم‌افزار";
    pub const DISCOVERY_ACTIVE: &str = "کشف خودکار شبکه فعال است";
    pub const DISCOVERY_OFF: &str = "کشف خودکار شبکه غیرفعال است";
    pub const OFFLINE_MODE: &str = "حالت کاملاً محلی (بدون نیاز به اینترنت)";
}

/// Status/verb phrases used in notifications and the event log.
pub mod messages {
    pub const CONNECTED: &str = "اتصال برقرار شد";
    pub const DISCONNECTED: &str = "اتصال قطع شد";
    pub const ENROLLED: &str = "دستگاه با موفقیت ثبت شد";
    pub const UNAUTHORIZED: &str = "این دستگاه مجاز به اتصال نیست";
    pub const WATCHING: &str = "در حال نمایش صفحه دانش‌آموز";
    pub const WATCH_ENDED: &str = "نمایش صفحه پایان یافت";
    pub const COMMAND_SENT: &str = "فرمان ارسال شد";
    pub const COMMAND_DONE: &str = "فرمان با موفقیت اجرا شد";
    pub const COMMAND_FAILED: &str = "اجرای فرمان ناموفق بود";
    pub const MESSAGE_DELIVERED: &str = "پیام به دستگاه ارسال شد";
    pub const DRIVER_LOADED: &str = "درایور هسته بارگذاری شده است";
    pub const DRIVER_ABSENT: &str = "درایور هسته بارگذاری نشده است؛ امکانات پایه فعال هستند";
    pub const NO_INTERNET_NEEDED: &str = "همه امکانات در شبکه محلی کار می‌کنند";
}

/// Field labels shared between the dashboard and exported reports.
pub mod fields {
    pub const DEVICE_NAME: &str = "نام دستگاه";
    pub const STUDENT: &str = "دانش‌آموز";
    pub const IP: &str = "نشانی شبکه";
    pub const OS: &str = "سیستم‌عامل";
    pub const ARCH: &str = "معماری";
    pub const STATUS: &str = "وضعیت";
    pub const LAST_SEEN: &str = "آخرین فعالیت";
    pub const CPU: &str = "پردازنده";
    pub const MEMORY: &str = "حافظه";
    pub const PROFILE: &str = "سطح سازگاری";
    pub const AGENT_VERSION: &str = "نسخه عامل";
    pub const CLASSROOM: &str = "کلاس";
    pub const CAPTURE: &str = "روش تصویربرداری";
    pub const DRIVER: &str = "درایور";
    pub const UPTIME: &str = "زمان روشن بودن";
}

/// JSON-safe error codes, kept aligned with the dashboard's toast messages.
pub fn error_text_fa(code: u16) -> &'static str {
    match code {
        400 => "درخواست نامعتبر است",
        401 => "احراز هویت انجام نشده است",
        403 => "دسترسی مجاز نیست",
        404 => "مورد درخواستی یافت نشد",
        409 => "وضعیت دستگاه اجازه این عمل را نمی‌دهد",
        426 => "نسخه پروتکل پشتیبانی نمی‌شود؛ عامل را به‌روزرسانی کنید",
        429 => "تعداد تلاش‌ها بیش از حد مجاز است",
        500 => "خطای داخلی سامانه",
        _ => "خطای نامشخص",
    }
}

/// Today's date and time in Jalali, for headers and exports.
pub fn now_fa() -> String {
    let secs = netsupp_core::jalali::unix_seconds_now();
    let date = netsupp_core::jalali::from_unix_seconds(secs);
    format!(
        "{}، {}",
        netsupp_core::jalali::weekday_name_fa(&date),
        date.format_fa()
    )
}

/// `۱۴:۰۵` — 24-hour clock in Persian digits (local time is supplied by the
/// caller; the Rust side only formats, it never guesses a timezone).
pub fn clock_fa(hour: u32, minute: u32) -> String {
    netsupp_core::persian::to_persian_digits(&format!("{hour:02}:{minute:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guards against English text leaking into a Persian-only interface.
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
        assert!(text.contains('،'));
        assert!(text.chars().any(|c| ('\u{06F0}'..='\u{06F9}').contains(&c)));
    }

    #[test]
    fn formats_clock() {
        assert_eq!(clock_fa(9, 5), "۰۹:۰۵");
    }
}
