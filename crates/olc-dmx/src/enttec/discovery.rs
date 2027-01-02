//! Multi-OS serial port auto-discovery for Enttec DMX USB Pro / Mk2 interfaces.

use serialport::SerialPortType;

use crate::enttec::transport::EnttecPortInfo;

/// Parse a hex USB VID/PID file content (e.g. `"0403\n"`) into a `u16`.
pub fn parse_hex_usb_id(raw: &str) -> Option<u16> {
    let trimmed = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    u16::from_str_radix(trimmed, 16).ok()
}

/// Discover candidate USB-serial ports across Linux, macOS, and Windows.
pub fn discover_enttec_ports() -> Vec<EnttecPortInfo> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    let mut out: Vec<EnttecPortInfo> = ports
        .into_iter()
        .filter_map(|p| match p.port_type {
            SerialPortType::UsbPort(info) => Some(EnttecPortInfo {
                port_name: p.port_name,
                vid: info.vid,
                pid: info.pid,
                product: info.product,
            }),
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.port_name.cmp(&b.port_name));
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
            product: Some("DMX USB PRO MK2".into()),
        }];
        assert!(ports[0].is_ftdi_enttec());
        assert!(ports[0].is_mk2());
        assert_eq!(
            resolve_port_name("Auto-detect", &ports),
            Some("/dev/ttyUSB0".into())
        );
        // Should never panic on any host OS
        let _ = discover_enttec_ports();
    }
}
