//! The version and build number.
//!
//! Both are written once here: the About view, the audit log and the installer
//! read them, so a release cannot show two different numbers.

/// The crate version (`Cargo.toml`), for example `2.0.0`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The date of the build, `YYYYMMDD.N`, so two builds of the same version are
/// still told apart in a bug report.
pub const BUILD_NUMBER: &str = "20261206.11";

/// What About shows: the version, the build and the institute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AboutInfo {
    pub version: &'static str,
    pub build: &'static str,
    pub institute_fa: &'static str,
}

impl AboutInfo {
    pub fn official() -> Self {
        Self {
            version: VERSION,
            build: BUILD_NUMBER,
            institute_fa: "دانشگاه ملی مهارت، کرج (شهید بهشتی)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_a_semantic_version() {
        assert_eq!(VERSION, "2.5.0");
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|part| part.parse::<u32>().is_ok()));
    }

    #[test]
    fn the_build_number_is_a_date_and_a_count() {
        let (date, count) = BUILD_NUMBER.split_once('.').expect("a date and a count");
        assert_eq!(date.len(), 8);
        assert!(date.chars().all(|c| c.is_ascii_digit()));
        assert!(count.parse::<u32>().is_ok());
    }

    #[test]
    fn about_reads_the_same_numbers() {
        let about = AboutInfo::official();
        assert_eq!(about.version, VERSION);
        assert_eq!(about.build, BUILD_NUMBER);
        assert!(about.institute_fa.contains("ملی مهارت"));
    }
}
