//! The inventory message is the only place a student tells the teacher what
//! its machine is. Its round trip keeps absent facts absent instead of
//! turning them into zeroes.

use netsupp_protocol::ProtocolError;
use netsupp_protocol::message::{MAX_INVENTORY_HOSTNAME, Message};

fn round_trip(message: Message) {
    let bytes = message.encode();
    assert_eq!(Message::decode(&bytes), Ok(message));
}

#[test]
fn inventory_round_trips_with_and_without_optional_facts() {
    round_trip(Message::Inventory {
        hostname: "DESKTOP-3U3020C".to_string(),
        os: "Windows 11 build 26300".to_string(),
        ip: "192.168.1.20".to_string(),
        user: "LAB\\student".to_string(),
        room: "آزمایشگاه ۳".to_string(),
        battery_percent: Some(87),
        wifi_ssid: Some("NMS-KARAJ".to_string()),
        wifi_signal: Some(74),
        usb_count: Some(4),
    });
    round_trip(Message::Inventory {
        hostname: "PC-02".to_string(),
        os: "Windows 11".to_string(),
        ip: "—".to_string(),
        user: "—".to_string(),
        room: String::new(),
        battery_percent: None,
        wifi_ssid: None,
        wifi_signal: None,
        usb_count: None,
    });
}

#[test]
fn an_inventory_field_over_its_limit_is_refused() {
    let bytes = Message::Inventory {
        hostname: "x".repeat(MAX_INVENTORY_HOSTNAME + 1),
        os: String::new(),
        ip: String::new(),
        user: String::new(),
        room: String::new(),
        battery_percent: None,
        wifi_ssid: None,
        wifi_signal: None,
        usb_count: None,
    }
    .encode();
    assert_eq!(
        Message::decode(&bytes),
        Err(ProtocolError::Message("a text field is over its limit"))
    );
}
