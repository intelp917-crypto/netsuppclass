//! The machine's own identity, and whether its disk is frozen.
//!
//! Classroom images are often protected by Faronics Deep Freeze: anything
//! written after the freeze is gone after the next reboot, and one reboot
//! undoes the whole lesson. A random identity stored in
//! `C:\ProgramData\NetSupp` therefore cannot survive, and the console would see
//! a brand-new device every morning — which is why the agent derives its
//! identity from the machine itself instead (see
//! `netsupp_security::Identity::machine`).
//!
//! Detection here is deliberately simple: Deep Freeze owns well-known processes
//! (`DFServ`, `DeepFrz`, `FrzState2k`), and a false negative only costs a notice
//! in the console.

/// `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid`, the value Windows itself
/// uses to identify an installation. It survives reboots and restores, and it
/// changes when the image is re-created from a different machine, which is the
/// right moment for the console to see a new device.
pub fn machine_guid() -> Option<String> {
    #[cfg(windows)]
    {
        use windows_registry::LOCAL_MACHINE;
        if let Ok(key) = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Cryptography") {
            if let Ok(guid) = key.get_string("MachineGuid") {
                let guid = guid.trim().to_lowercase();
                if !guid.is_empty() {
                    return Some(guid);
                }
            }
        }
    }
    None
}

/// Input to the deterministic identity: the machine GUID plus the computer
/// name, so two machines cloned from one image without `sysprep` still differ
/// once they are renamed, and a renamed machine is still recognised by its GUID.
pub fn fingerprint() -> Vec<u8> {
    let guid = machine_guid().unwrap_or_default();
    let host = netsupp_core::config::host_name();
    format!("netsupp-machine-v1|{guid}|{host}").into_bytes()
}

/// True for the process names Deep Freeze and its clones use. Input is a
/// lower-case file name with or without `.exe`.
pub fn is_deep_freeze_process(name: &str) -> bool {
    let stem = name.trim().to_ascii_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem).to_string();
    matches!(
        stem.as_str(),
        "dfserv" | "deepfrz" | "frzstate2k" | "dfc" | "dfinstall" | "dfserver"
    )
}

/// Whether any of `names` belongs to a frozen-disk product.
pub fn deep_freeze_running(names: &[String]) -> bool {
    names.iter().any(|name| is_deep_freeze_process(name))
}

/// Check the live process list.
pub fn deep_freeze_active() -> bool {
    let names: Vec<String> = super::list_processes()
        .into_iter()
        .map(|process| process.name)
        .collect();
    deep_freeze_running(&names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_known_freeze_processes() {
        for name in ["dfserv", "DFServ.exe", "deepfrz", "FrzState2k.exe", "dfc"] {
            assert!(is_deep_freeze_process(name), "{name} should be detected");
        }
        for name in ["explorer.exe", "netsupp-agent.exe", "df", "server.exe"] {
            assert!(!is_deep_freeze_process(name), "{name} is not Deep Freeze");
        }
    }

    #[test]
    fn scans_a_process_list() {
        let running = vec!["explorer.exe".to_string(), "dfserv.exe".to_string()];
        assert!(deep_freeze_running(&running));
        let plain = vec!["explorer.exe".to_string(), "winword.exe".to_string()];
        assert!(!deep_freeze_running(&plain));
    }

    #[test]
    fn the_fingerprint_is_stable_and_namespaced() {
        let first = fingerprint();
        let second = fingerprint();
        assert_eq!(first, second, "the same machine must derive the same bytes");
        assert!(first.starts_with(b"netsupp-machine-v1|"));
    }
}
