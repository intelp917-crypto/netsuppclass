//! The machine facts that can be read without elevation and without a driver.
//!
//! The local IPv4 address comes from a UDP socket that never sends a packet:
//! connecting a datagram socket makes Windows choose the interface that would
//! carry the traffic, and asking for the local address does not touch the
//! network. Battery, Wi-Fi and the USB device tree use the documented Win32
//! APIs; a missing value stays `None` instead of becoming a guess.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemInfo {
    pub hostname: String,
    pub os: String,
    pub ip: String,
    pub user: String,
    pub battery_percent: Option<u8>,
    pub wifi_ssid: Option<String>,
    pub wifi_signal: Option<u8>,
    pub usb_count: Option<u8>,
}

#[cfg(windows)]
pub fn collect() -> SystemInfo {
    SystemInfo {
        hostname: hostname(),
        os: os_version(),
        ip: local_ipv4(),
        user: user_name(),
        battery_percent: battery_percent(),
        wifi_ssid: wifi().as_ref().map(|(ssid, _)| ssid.clone()),
        wifi_signal: wifi().map(|(_, signal)| signal),
        usb_count: usb_count(),
    }
}

#[cfg(not(windows))]
pub fn collect() -> SystemInfo {
    SystemInfo {
        hostname: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "NetSupp".to_string()),
        os: std::env::consts::OS.to_string(),
        ip: "—".to_string(),
        user: std::env::var("USERNAME").unwrap_or_else(|_| "—".to_string()),
        battery_percent: None,
        wifi_ssid: None,
        wifi_signal: None,
        usb_count: None,
    }
}

#[cfg(windows)]
fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "NetSupp".to_string())
}

#[cfg(windows)]
fn user_name() -> String {
    match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(domain), Ok(user)) if !domain.is_empty() => format!("{domain}\\{user}"),
        (_, Ok(user)) => user,
        _ => "—".to_string(),
    }
}

#[cfg(windows)]
fn local_ipv4() -> String {
    let Ok(socket) = std::net::UdpSocket::bind(("0.0.0.0", 0)) else {
        return "—".to_string();
    };
    // TEST-NET-3 is never a real destination; a datagram socket only asks
    // Windows to choose a route, so nothing is sent.
    if socket.connect(("203.0.113.1", 9)).is_err() {
        return "—".to_string();
    }
    match socket.local_addr() {
        Ok(std::net::SocketAddr::V4(address)) => address.ip().to_string(),
        _ => "—".to_string(),
    }
}

#[cfg(windows)]
fn os_version() -> String {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

    let name: Vec<u16> = "ntdll.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module == 0 {
        return "Windows".to_string();
    }
    let symbol = b"RtlGetVersion\0";
    let Some(function) = (unsafe { GetProcAddress(module, symbol.as_ptr()) }) else {
        return "Windows".to_string();
    };
    let function: RtlGetVersion = unsafe { std::mem::transmute(function) };
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    if unsafe { function(&mut info) } != 0 {
        return "Windows".to_string();
    }
    let edition = if info.dwMajorVersion >= 10 && info.dwBuildNumber >= 22000 {
        "Windows 11"
    } else if info.dwMajorVersion >= 10 {
        "Windows 10"
    } else {
        "Windows"
    };
    format!("{edition} build {}", info.dwBuildNumber)
}

#[cfg(windows)]
fn battery_percent() -> Option<u8> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    // 255 means "unknown"; a desktop reports it and has no battery.
    if status.BatteryLifePercent <= 100 {
        Some(status.BatteryLifePercent)
    } else {
        None
    }
}

#[cfg(windows)]
fn wifi() -> Option<(String, u8)> {
    use std::ffi::c_void;
    use windows_sys::Win32::NetworkManagement::WiFi::{
        WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle, WlanEnumInterfaces,
        WlanFreeMemory, WlanOpenHandle, WlanQueryInterface, wlan_interface_state_connected,
    };

    let mut negotiated = 0u32;
    let mut client = 0isize;
    let mut result = None;
    if unsafe { WlanOpenHandle(2, std::ptr::null(), &mut negotiated, &mut client) } != 0 {
        return None;
    }
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    if unsafe { WlanEnumInterfaces(client, std::ptr::null(), &mut list) } != 0 {
        unsafe { WlanCloseHandle(client, std::ptr::null()) };
        return None;
    }
    if !list.is_null() {
        let interfaces = unsafe { &*list };
        let first = interfaces.InterfaceInfo.as_ptr();
        for index in 0..interfaces.dwNumberOfItems as usize {
            let interface = unsafe { &*first.add(index) };
            if interface.isState != wlan_interface_state_connected {
                continue;
            }
            let mut size = 0u32;
            let mut data: *mut c_void = std::ptr::null_mut();
            let status = unsafe {
                WlanQueryInterface(
                    client,
                    &interface.InterfaceGuid,
                    7, // wlan_intf_opcode_current_connection
                    std::ptr::null(),
                    &mut size,
                    &mut data,
                    std::ptr::null_mut(),
                )
            };
            if status == 0 && !data.is_null() {
                let attributes = unsafe { &*(data as *const WLAN_CONNECTION_ATTRIBUTES) };
                let ssid = attributes.wlanAssociationAttributes.dot11Ssid;
                let length = (ssid.uSSIDLength as usize).min(32);
                let name = String::from_utf8_lossy(&ssid.ucSSID[..length]).to_string();
                let signal = attributes
                    .wlanAssociationAttributes
                    .wlanSignalQuality
                    .min(100) as u8;
                if !name.is_empty() {
                    result = Some((name, signal));
                }
                unsafe { WlanFreeMemory(data) };
            }
        }
        unsafe { WlanFreeMemory(list as *const c_void) };
    }
    unsafe { WlanCloseHandle(client, std::ptr::null()) };
    result
}

#[cfg(windows)]
fn usb_count() -> Option<u8> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_PRESENT, GUID_DEVCLASS_USB, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    };

    let set =
        unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_USB, std::ptr::null(), 0, DIGCF_PRESENT) };
    if set == 0 || set == -1 {
        return None;
    }
    let mut count = 0u32;
    let mut index = 0u32;
    loop {
        let mut data: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(set, index, &mut data) } == 0 {
            break;
        }
        count = count.saturating_add(1);
        index = index.saturating_add(1);
        if index > 100 {
            break;
        }
    }
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    Some(count.min(255) as u8)
}
