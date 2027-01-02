//! Enttec DMX USB Pro / Mk2 binary message framing (`0x7E` ... `0xE7`).

use thiserror::Error;

/// Frame start delimiter.
pub const START_DELIMITER: u8 = 0x7E;
/// Frame end delimiter.
pub const END_DELIMITER: u8 = 0xE7;

/// Standard FTDI USB Vendor ID for Enttec DMX USB Pro adapters.
pub const FTDI_VID: u16 = 0x0403;
/// Standard FTDI USB Product ID for Enttec DMX USB Pro adapters.
pub const FTDI_PID: u16 = 0x6001;

/// Enttec label: Get Widget Parameters Request.
pub const LABEL_GET_WIDGET_PARAMS: u8 = 3;
/// Enttec label: Output Only Send DMX Packet (Port 1 / Pro V1).
pub const LABEL_SEND_DMX_PORT1: u8 = 6;
/// Enttec label: Get Widget Serial Number Request.
pub const LABEL_GET_SERIAL: u8 = 10;
/// Enttec label: Pro Mk2 API2 activation key.
pub const LABEL_MK2_API2_KEY: u8 = 0x0D;
/// Enttec label: Output Only Send DMX Packet (Pro Mk2 Port 2).
pub const LABEL_SEND_DMX_PORT2: u8 = 169;
/// Enttec label: Pro Mk2 port assignment request.
pub const LABEL_MK2_PORT_ASSIGN: u8 = 0xCB;

/// Pro Mk2 API2 activation key payload.
pub const MK2_API2_KEY_PAYLOAD: [u8; 4] = [0xAD, 0x88, 0xD0, 0xC8];
/// Pro Mk2 port assignment payload enabling both ports as DMX outputs.
pub const MK2_PORT_ASSIGN_BOTH_OUT: [u8; 2] = [0x01, 0x01];

/// Errors returned when decoding an Enttec DMX USB Pro frame.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EnttecDecodeError {
    #[error("frame too short ({actual} bytes, minimum 5)")]
    TooShort { actual: usize },
    #[error("invalid start delimiter: 0x{0:02x}")]
    InvalidStartDelimiter(u8),
    #[error("invalid end delimiter: 0x{0:02x}")]
    InvalidEndDelimiter(u8),
    #[error("frame length mismatch: header declares {declared} payload bytes, got {actual}")]
    LengthMismatch { declared: usize, actual: usize },
}

/// Encode an Enttec message frame (`[0x7E, label, len_lo, len_hi, payload..., 0xE7]`).
pub fn encode_frame(label: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len().min(usize::from(u16::MAX));
    let len_le = (len as u16).to_le_bytes();
    let mut out = Vec::with_capacity(5 + len);
    out.push(START_DELIMITER);
    out.push(label);
    out.extend_from_slice(&len_le);
    out.extend_from_slice(&payload[..len]);
    out.push(END_DELIMITER);
    out
}

/// Encode a DMX512 output frame for `port_index` (`1` = Port 1 / V1, `2` = Mk2 Port 2).
pub fn encode_dmx_frame(port_index: u8, dmx: &[u8]) -> Vec<u8> {
    let label = if port_index == 2 {
        LABEL_SEND_DMX_PORT2
    } else {
        LABEL_SEND_DMX_PORT1
    };
    let dmx_len = dmx.len().min(512);
    let mut payload = Vec::with_capacity(1 + dmx_len);
    payload.push(0x00); // DMX512 Start Code
    payload.extend_from_slice(&dmx[..dmx_len]);
    encode_frame(label, &payload)
}

/// Encode the two initialization frames required by Enttec DMX USB Pro Mk2 (API2 key + both ports out).
pub fn encode_mk2_api2_init() -> (Vec<u8>, Vec<u8>) {
    (
        encode_frame(LABEL_MK2_API2_KEY, &MK2_API2_KEY_PAYLOAD),
        encode_frame(LABEL_MK2_PORT_ASSIGN, &MK2_PORT_ASSIGN_BOTH_OUT),
    )
}

/// Decode a single Enttec message frame into `(label, payload)`.
pub fn decode_frame(buf: &[u8]) -> Result<(u8, Vec<u8>), EnttecDecodeError> {
    if buf.len() < 5 {
        return Err(EnttecDecodeError::TooShort { actual: buf.len() });
    }
    if buf[0] != START_DELIMITER {
        return Err(EnttecDecodeError::InvalidStartDelimiter(buf[0]));
    }
    let label = buf[1];
    let declared = usize::from(u16::from_le_bytes([buf[2], buf[3]]));
    let expected_total = 5 + declared;
    if buf.len() != expected_total {
        return Err(EnttecDecodeError::LengthMismatch {
            declared,
            actual: buf.len().saturating_sub(5),
        });
    }
    if buf[expected_total - 1] != END_DELIMITER {
        return Err(EnttecDecodeError::InvalidEndDelimiter(
            buf[expected_total - 1],
        ));
    }
    Ok((label, buf[4..4 + declared].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enttec_frame_and_dmx_roundtrip() {
        let raw = encode_dmx_frame(1, &[255, 128, 64]);
        let (label, payload) = decode_frame(&raw).expect("valid enttec frame");
        assert_eq!(label, LABEL_SEND_DMX_PORT1);
        assert_eq!(payload, vec![0x00, 255, 128, 64]);

        let raw_p2 = encode_dmx_frame(2, &[10, 20]);
        let (label2, payload2) = decode_frame(&raw_p2).expect("valid mk2 port2 frame");
        assert_eq!(label2, LABEL_SEND_DMX_PORT2);
        assert_eq!(payload2, vec![0x00, 10, 20]);

        assert_eq!(
            decode_frame(&[0x00, 6, 0, 0, 0xE7]),
            Err(EnttecDecodeError::InvalidStartDelimiter(0x00))
        );

        let (key_frame, assign_frame) = encode_mk2_api2_init();
        let (k_label, k_payload) = decode_frame(&key_frame).expect("valid mk2 key frame");
        assert_eq!(k_label, LABEL_MK2_API2_KEY);
        assert_eq!(k_payload, MK2_API2_KEY_PAYLOAD);
        let (a_label, a_payload) = decode_frame(&assign_frame).expect("valid mk2 assign frame");
        assert_eq!(a_label, LABEL_MK2_PORT_ASSIGN);
        assert_eq!(a_payload, MK2_PORT_ASSIGN_BOTH_OUT);
    }
}
