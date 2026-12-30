//! Multi-OS serial port auto-discovery for Enttec DMX USB Pro / Mk2 interfaces.

use crate::enttec::transport::EnttecPortInfo;

/// Parse a hex USB VID/PID file content (e.g. `"0403\n"`) into a `u16`.
pub fn parse_hex_usb_id(raw: &str) -> Option<u16> {
    let trimmed = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    u16::from_str_radix(trimmed, 16).ok()
}

/// Discover candidate USB-serial ports across Linux, macOS, and Windows.
pub fn discover_enttec_ports() -> Vec<EnttecPortInfo> {
    #[cfg(target_os = "linux")]
    {
        discover_linux_ports()
    }
    #[cfg(target_os = "macos")]
    {
        discover_macos_ports()
    }
    #[cfg(target_os = "windows")]
    {
        discover_windows_ports()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
fn discover_linux_ports() -> Vec<EnttecPortInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/dev") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("ttyUSB") && !name.starts_with("ttyACM") {
            continue;
        }
        let sys_base = std::path::PathBuf::from("/sys/class/tty")
            .join(&name)
            .join("device/..");
        let vid = std::fs::read_to_string(sys_base.join("idVendor"))
            .ok()
            .and_then(|s| parse_hex_usb_id(&s))
            .unwrap_or(0);
        let pid = std::fs::read_to_string(sys_base.join("idProduct"))
            .ok()
            .and_then(|s| parse_hex_usb_id(&s))
            .unwrap_or(0);
        out.push(EnttecPortInfo {
            port_name: format!("/dev/{name}"),
            vid,
            pid,
        });
    }
    out.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    out
}

#[cfg(target_os = "macos")]
fn discover_macos_ports() -> Vec<EnttecPortInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/dev") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("cu.usbserial") || name.starts_with("cu.usbmodem") {
            out.push(EnttecPortInfo {
                port_name: format!("/dev/{name}"),
                vid: 0,
                pid: 0,
            });
        }
    }
    out.sort_by(|a, b| a.port_name.cmp(&b.port_name));
    out
}

#[cfg(target_os = "windows")]
fn discover_windows_ports() -> Vec<EnttecPortInfo> {
    let mut out = Vec::new();
    for n in 1..=16 {
        let path = format!("COM{n}");
        if std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("\\\\.\\{path}"))
            .is_ok()
        {
            out.push(EnttecPortInfo {
                port_name: path,
                vid: 0,
                pid: 0,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enttec::protocol::{FTDI_PID, FTDI_VID};
    use crate::enttec::transport::resolve_port_name;

    #[test]
    fn parses_hex_usb_ids_and_resolves_autodetect() {
        assert_eq!(parse_hex_usb_id("0403\n"), Some(FTDI_VID));
        assert_eq!(parse_hex_usb_id("0x6001"), Some(FTDI_PID));
        assert_eq!(parse_hex_usb_id("zzz"), None);

        let ports = vec![EnttecPortInfo {
            port_name: "/dev/ttyUSB0".into(),
            vid: FTDI_VID,
            pid: FTDI_PID,
        }];
        assert_eq!(
            resolve_port_name("Auto-detect", &ports),
            Some("/dev/ttyUSB0".into())
        );
        // Should never panic on any host OS
        let _ = discover_enttec_ports();
    }
}
