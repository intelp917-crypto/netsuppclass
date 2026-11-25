//! Hardware inventory: CPU, memory, MAC/IP addresses, computer name.

use netsupp_core::config::host_name;

#[derive(Debug, Clone)]
pub struct HardwareInventory {
    pub computer_name: String,
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub memory_total_mb: u32,
    pub mac_addresses: Vec<String>,
    pub ip_addresses: Vec<String>,
}

/// Collect inventory. Every field degrades to an empty/zero value instead of
/// failing, so a machine with an unusual ACPI string or a missing registry key
/// still reports everything else.
pub fn collect() -> HardwareInventory {
    let (_, memory_total_mb) = crate::metrics::memory();

    HardwareInventory {
        computer_name: host_name(),
        cpu_model: cpu_model(),
        cpu_cores: std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1),
        memory_total_mb,
        mac_addresses: mac_addresses(),
        ip_addresses: ip_addresses(),
    }
}

fn cpu_model() -> String {
    #[cfg(windows)]
    {
        use windows_registry::LOCAL_MACHINE;
        if let Ok(key) = LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") {
            if let Ok(model) = key.get_string("ProcessorNameString") {
                let trimmed = model.trim().to_string();
                if !trimmed.is_empty() {
                    return trimmed;
                }
            }
        }
    }
    std::env::consts::ARCH.to_string()
}

fn mac_addresses() -> Vec<String> {
    match mac_address::get_mac_address() {
        Ok(Some(mac)) => vec![mac.to_string().to_uppercase()],
        _ => Vec::new(),
    }
}

fn ip_addresses() -> Vec<String> {
    netsupp_discovery_like_interfaces()
        .into_iter()
        .map(|ip| ip.to_string())
        .collect()
}

/// Local IPv4 addresses, without taking a dependency on the discovery crate
/// (which depends on this one). Same source, same filtering.
fn netsupp_discovery_like_interfaces() -> Vec<std::net::Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() {
                continue;
            }
            if let std::net::IpAddr::V4(v4) = iface.ip() {
                out.push(v4);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_plausible_inventory() {
        let inv = collect();
        assert!(!inv.computer_name.is_empty());
        assert!(inv.cpu_cores >= 1);
        assert!(!inv.cpu_model.is_empty());
    }
}
