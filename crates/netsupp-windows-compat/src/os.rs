//! Operating-system identification.

use netsupp_core::platform::OsInfo;

/// Marketing-friendly name for a build number, in Persian where the UI needs it.
///
/// The mapping is intentionally coarse: the UI shows "Windows 10" for 19041 and
/// "Windows 11" for 22000+, which is what a lab administrator expects.
pub fn os_name_for(major: u32, minor: u32, build: u32, product_type: u32) -> String {
    let server = product_type == 3;
    match (major, minor) {
        (10, _) if build >= 22_000 => {
            if server {
                "Windows Server 2022/2025".to_string()
            } else {
                "Windows 11".to_string()
            }
        }
        (10, _) => {
            if server {
                format!("Windows Server (build {build})")
            } else {
                "Windows 10".to_string()
            }
        }
        (6, 3) => {
            if server {
                "Windows Server 2012 R2".to_string()
            } else {
                "Windows 8.1".to_string()
            }
        }
        (6, 2) => {
            if server {
                "Windows Server 2012".to_string()
            } else {
                "Windows 8".to_string()
            }
        }
        (6, 1) => {
            if server {
                "Windows Server 2008 R2".to_string()
            } else {
                "Windows 7".to_string()
            }
        }
        (6, 0) => "Windows Vista".to_string(),
        (5, _) => "Windows XP".to_string(),
        _ => format!("Windows (نسخه {major}.{minor}.{build})"),
    }
}

/// Read the real OS version and architecture.
///
/// `GetVersionEx` is deliberately not used: without a compatibility manifest it
/// reports 6.2 for everything newer than Windows 8. The registry's
/// `CurrentBuild`/`CurrentMajorVersionNumber` values are what `winver` shows.
pub fn os_info() -> OsInfo {
    let arch = std::env::consts::ARCH.to_string();

    #[cfg(windows)]
    {
        use windows_registry::LOCAL_MACHINE;

        let path = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let mut major = 0u32;
        let mut minor = 0u32;
        let mut build = 0u32;
        let mut product_name = String::new();

        if let Ok(key) = LOCAL_MACHINE.open(path) {
            product_name = key.get_string("ProductName").unwrap_or_default();
            major = key.get_u32("CurrentMajorVersionNumber").unwrap_or(0);
            minor = key.get_u32("CurrentMinorVersionNumber").unwrap_or(0);
            build = key
                .get_string("CurrentBuild")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .or_else(|| key.get_u32("CurrentBuildNumber").ok())
                .unwrap_or(0);
            if major == 0 {
                // Windows 7 / 8.x: only "6.1" style CurrentVersion exists.
                if let Ok(version) = key.get_string("CurrentVersion") {
                    let mut parts = version.split('.');
                    major = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    minor = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                }
            }
            if build == 0 {
                build = key.get_u32("CurrentBuildNumber").unwrap_or(0);
            }
        }

        let product_type = product_type_from_name(&product_name);
        let name = if product_name.contains("Server") {
            os_name_for(major, minor, build, 3)
        } else {
            os_name_for(major, minor, build, product_type)
        };

        return OsInfo {
            name,
            major,
            minor,
            build,
            arch,
            product_type,
        };
    }

    #[cfg(not(windows))]
    {
        OsInfo {
            name: "Non-Windows (development)".into(),
            major: 0,
            minor: 0,
            build: 0,
            arch,
            product_type: 1,
        }
    }
}

#[cfg(windows)]
fn product_type_from_name(product_name: &str) -> u32 {
    if product_name.contains("Server") {
        3
    } else {
        1
    }
    // Note: domain controllers report the same product name; the fine-grained
    // ProductType comes from GetVersionEx's extended struct, which is shimmed.
    // "Server" vs "workstation" is all the capability logic needs.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_builds_to_names() {
        assert_eq!(os_name_for(10, 0, 19045, 1), "Windows 10");
        assert_eq!(os_name_for(10, 0, 26100, 1), "Windows 11");
        assert_eq!(os_name_for(6, 1, 7601, 1), "Windows 7");
        assert_eq!(os_name_for(6, 3, 9600, 1), "Windows 8.1");
        assert!(os_name_for(10, 0, 20348, 3).contains("Server"));
    }

    #[test]
    fn detects_current_machine() {
        let info = os_info();
        assert!(info.major >= 6, "unexpected OS info: {info:?}");
        assert!(!info.name.is_empty());
        assert!(!info.arch.is_empty());
    }
}
