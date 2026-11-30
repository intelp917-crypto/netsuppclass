# Discovery engine — NetSupp Classroom

Implementation: `crates/netsupp-discovery`. Goal: the teacher sees every computer in the lab
without typing a single IP — no internet, no DNS, no cloud service.

---

## 1. Why three mechanisms at once

| Mechanism | Where it is required |
|---|---|
| Limited IPv4 broadcast (`255.255.255.255`) | a flat lab switch — the common case |
| IPv4 multicast (`239.255.42.42`) | switches with IGMP snooping that limit broadcast storms |
| Loopback send | console and agent on one machine (tests and single-computer use) |
| Unicast probe (optional) | devices whose periodic announcement we missed |

None of them works everywhere on its own: some Wi-Fi access points isolate clients, routers do
not forward layer-2 broadcast, and Windows firewall profiles differ.

---

## 2. Two ports, not one

```text
agent  ──announce──▶  UDP 47823 (console listens)
console ──probe───▶   UDP 47824 (agent listens)
```

Reason: one socket cannot be both a "broadcast listener" and a "unicast responder" with
different meanings without ambiguity. Separate ports let each side listen only to what concerns
it, and the firewall opens with one explicit rule per direction.

---

## 3. Packet format

```text
MAGIC "NSUP" | version u8 | kind u8 | postcard payload
```

`MAX_PACKET = 1400` bytes so it fits inside one Ethernet frame (no IP fragmentation).

```rust
AnnouncePacket {
    version: u8, kind: Announce|Probe,
    device_id: DeviceId,          // 16 bytes
    display_name: String,
    os: OsInfo,                   // name, build, architecture
    agent_version: String, build_number: String,
    session_port: u16,            // TCP session port (47824)
    enrolled: bool,               // is a console key pinned
    capabilities: Vec<String>,    // so the UI can disable impossible actions
    nonce: [u8; 8],               // replay detection on the switch cache
    ts_unix: i64,
    relayed: bool,                // forwarded by a cross-subnet relay
}
```

**Announcements are not authenticated and must not be.** Anyone can forge a packet, so the
content is only a *hint*: address, name, port. No command ever runs because of an announcement.
Real identity and permission are proven in the TCP handshake with an Ed25519 signature.

---

## 4. Timing and network load

| Parameter | Value | Reason |
|---|---|---|
| Announce interval | 15 s, jitter ±20% | breaks thundering herds; at 50 devices ≈ 3 packets/s |
| Offline threshold | 50 s (≈ 3 missed periods) | tolerates two lost announcements without a false disconnect |
| Packet size | < 1.4 KB | one Ethernet frame, no fragmentation |
| Probing | only when needed (unknown or stale device) | avoids pointless periodic traffic |

At 100 devices with a 15 s interval the total discovery traffic is roughly **7 packets per second,
under 10 KB/s** — a careless screen stream uses hundreds of KB/s. Discovery must never be the
bottleneck.

---

## 5. Peer table and states

`PeerTable` keys announcements by `device_id`, not by IP, so:

* a DHCP address change is the same device, not a new one;
* two devices sharing one `device_id` (a cloned VM image) are flagged as duplicates and only one
  becomes the connection target; the other raises a compatibility warning;
* a disconnect is detected after `offline_after`, without polling: the deadline is computed from
  the last announcement.

States shown to the teacher: **awaiting approval**, **online**, **offline**, **blocked**,
**incompatible**. "Awaiting approval" means the device was found but the teacher has not allowed
it; in that state nothing but its name and OS is shown and no command is sent.

---

## 6. Multiple network interfaces

* The interface list comes from `GetAdaptersAddresses` (name, IPv4/IPv6, state, multicast,
  loopback).
* Announcements go out on every active non-loopback interface; a device with two NICs (Ethernet +
  Wi-Fi) is seen once with one `device_id` and its addresses are merged.
* Loopback is covered separately so a console and agent on one machine work (which is exactly
  what the end-to-end test uses).
* Network change (cable, Wi-Fi switch): the announcement socket is rebuilt; a send error is not
  fatal and the next cycle retries. ⬜ The `NotifyIpInterfaceChange` event is not wired yet;
  detection relies on the send error plus the next cycle.

---

## 7. Across subnets (VLAN)

Layer-2 broadcast does not cross a router, and multicast needs PIM. The planned answers:

1. **Discovery relay** (⬜): an instance that hears announcements on one subnet and re-emits them
   on another with `relayed = true`.
2. **Manual endpoints** (⬜ in the UI, 🟡 in configuration): a list of console/agent addresses to
   probe directly.
3. **Configurable multicast group**: `multicast_group_v4` in the configuration, to match the
   institute's network policy.

None of these replaces security: a device discovered on another subnet still has to enroll and be
approved.

---

## 8. Troubleshooting

| Symptom | Likely cause | Check |
|---|---|---|
| no device appears | Windows firewall closes UDP 47823 | inbound UDP 47823 rule on the domain/private profile |
| only some devices | client isolation on the AP, or a different VLAN | test with a cable on the same switch |
| wrong device name | computer renamed, announcement still cached | wait up to 50 s or press refresh |
| two devices with one name | cloned VM image (same `device_id`) | reinstall the agent on one of them |
| announcement arrives but no connection | TCP 47824 is closed | inbound TCP 47824 rule |

Diagnostic tools: `netsupp-console diagnostics` (compatibility and network report) and
`GET /api/diagnostics`.