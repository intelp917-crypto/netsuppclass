//! Build identity, used by the About page and by the version negotiation in the
//! protocol handshake.

use crate::platform::CompatProfile;
use serde::{Deserialize, Serialize};

/// Bumped by the release pipeline (`tools/bump-build.ps1`) or CI.
pub const BUILD_NUMBER: &str = "20261204.10";
pub const APP_NAME_FA: &str = "نتساپ کلاس";
pub const APP_NAME_EN: &str = "NetSupp Classroom";

/// Institutional credits. These are the *only* official credits for the
/// project; they are also mirrored in `docs/CREDITS.md` and in the About page
/// payload. Keep them in one place so a future release can change them without
/// touching UI code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AboutInfo {
    pub app_name_fa: String,
    pub app_name_en: String,
    pub version: String,
    pub build_number: String,
    pub architecture: String,
    pub developer_fa: String,
    pub supervisor_fa: String,
    pub institute_fa: String,
    pub copyright_fa: String,
    pub license_fa: String,
    pub compatibility_note_fa: String,
}

impl AboutInfo {
    pub fn official() -> Self {
        Self {
            app_name_fa: APP_NAME_FA.to_string(),
            app_name_en: APP_NAME_EN.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            build_number: BUILD_NUMBER.to_string(),
            architecture: format!(
                "{} / {}",
                std::env::consts::ARCH,
                if cfg!(target_pointer_width = "64") {
                    "64-bit"
                } else {
                    "32-bit"
                }
            ),
            developer_fa: "Siamak Royatvand Ghiasvand".to_string(),
            supervisor_fa: "Prof. Baroutkar".to_string(),
            institute_fa: "دانشگاه ملی مهارت، کرج (شهید بهشتی)".to_string(),
            copyright_fa: format!(
                "© 2026 — همهٔ حقوق برای توسعه‌دهنده و دانشگاه محفوظ است. نسخهٔ {} (ساخت {})",
                env!("CARGO_PKG_VERSION"),
                BUILD_NUMBER
            ),
            license_fa: "مجوز نهادی — دانشگاه ملی مهارت، کرج (شهید بهشتی)".to_string(),
            compatibility_note_fa:
                "پشتیبانی کامل: ویندوز ۱۰ نسخهٔ 1809 و تازه‌تر، ویندوز ۱۱، ویندوز سرور 2019 و تازه‌تر. \
                 ویندوز ۷ SP1، ۸ و ۸.۱ فقط با بستهٔ سازگاری قدیمی و پس از پایلوت."
                    .to_string(),
        }
    }
}

/// Runtime build descriptor sent in the handshake so a console can refuse an
/// agent that is too old to speak the current protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    pub app_version: String,
    pub build_number: String,
    pub arch: String,
    pub profile: CompatProfile,
    pub protocol_version: u16,
}

impl BuildInfo {
    pub fn current(protocol_version: u16) -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            build_number: BUILD_NUMBER.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            profile: CompatProfile::Modern,
            protocol_version,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_credits_are_exact() {
        let about = AboutInfo::official();
        assert_eq!(about.developer_fa, "Siamak Royatvand Ghiasvand");
        assert_eq!(about.supervisor_fa, "Prof. Baroutkar");
        assert_eq!(about.institute_fa, "دانشگاه ملی مهارت، کرج (شهید بهشتی)");
        assert_eq!(about.app_name_fa, "نتساپ کلاس");
        assert!(about.copyright_fa.contains("2026"));
    }
}
