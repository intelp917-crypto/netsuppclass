//! Network interface enumeration.

use std::net::{IpAddr, Ipv4Addr};

use if_addrs::IfAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceInfo {
    pub name: String,
    pub is_loopback: bool,
    pub ipv4: Vec<Ipv4Addr>,
    pub ipv6: Vec<IpAddr>,
}

impl InterfaceInfo {
    pub fn primary_ipv4(&self) -> Option<Ipv4Addr> {
        self.ipv4.first().copied()
    }
}

/// All non-link-local interfaces, loopback excluded.
pub fn list_interfaces() -> Vec<InterfaceInfo> {
    let mut out: Vec<InterfaceInfo> = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            let mut entry = InterfaceInfo {
                name: iface.name.clone(),
                is_loopback: iface.is_loopback(),
                ipv4: Vec::new(),
                ipv6: Vec::new(),
            };
            match iface.addr {
                IfAddr::V4(v4) => entry.ipv4.push(v4.ip),
                IfAddr::V6(v6) => {
                    let ip = v6.ip;
                    if !ip.is_unicast_link_local() {
                        entry.ipv6.push(IpAddr::V6(ip));
                    }
                }
            }
            if let Some(existing) = out.iter_mut().find(|i| i.name == entry.name) {
                existing.ipv4.extend(entry.ipv4);
                existing.ipv6.extend(entry.ipv6);
            } else {
                out.push(entry);
            }
        }
    }
    out.retain(|i| !i.is_loopback && (!i.ipv4.is_empty() || !i.ipv6.is_empty()));
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Local addresses suitable for display in the console and for building a
/// "connect me" hint in announcements.
pub fn local_ipv4_addresses() -> Vec<Ipv4Addr> {
    list_interfaces()
        .into_iter()
        .filter_map(|i| i.primary_ipv4())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumeration_returns_loopback_free_entries() {
        let ifaces = list_interfaces();
        for iface in ifaces {
            assert!(!iface.is_loopback);
            assert!(!iface.ipv4.is_empty() || !iface.ipv6.is_empty());
        }
        let _ = local_ipv4_addresses();
    }
}
