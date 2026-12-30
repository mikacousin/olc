//! Pure-Rust MIDI 1.0 wire codec (Note On/Off, Control Change, Pitch Bend, SysEx).

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors produced while decoding MIDI 1.0 wire bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MidiCodecError {
    #[error("empty MIDI message")]
    EmptyMessage,
    #[error("unsupported or invalid MIDI status byte 0x{0:02X}")]
    InvalidStatus(u8),
    #[error("truncated MIDI message")]
    Truncated,
    #[error("invalid SysEx framing")]
    InvalidSysEx,
}

/// Core MIDI 1.0 channel and system-exclusive messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiMessage {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        control: u8,
        value: u8,
    },
    /// 14-bit pitch bend value in `0..=16383` (center `8192`).
    PitchBend {
        channel: u8,
        value: u16,
    },
    /// System Exclusive payload without leading `0xF0` or trailing `0xF7`.
    SysEx(Vec<u8>),
}

/// Encode a [`MidiMessage`] into MIDI 1.0 wire bytes.
pub fn encode_midi(msg: &MidiMessage) -> Vec<u8> {
    match msg {
        MidiMessage::NoteOff {
            channel,
            note,
            velocity,
        } => vec![0x80 | (channel & 0x0F), note & 0x7F, velocity & 0x7F],
        MidiMessage::NoteOn {
            channel,
            note,
            velocity,
        } => vec![0x90 | (channel & 0x0F), note & 0x7F, velocity & 0x7F],
        MidiMessage::ControlChange {
            channel,
            control,
            value,
        } => vec![0xB0 | (channel & 0x0F), control & 0x7F, value & 0x7F],
        MidiMessage::PitchBend { channel, value } => {
            let clamped = (*value).min(16383);
            let lsb = (clamped & 0x7F) as u8;
            let msb = ((clamped >> 7) & 0x7F) as u8;
            vec![0xE0 | (channel & 0x0F), lsb, msb]
        }
        MidiMessage::SysEx(payload) => {
            let mut out = Vec::with_capacity(payload.len() + 2);
            out.push(0xF0);
            out.extend(payload.iter().map(|&b| b & 0x7F));
            out.push(0xF7);
            out
        }
    }
}

/// Decode MIDI 1.0 wire bytes into a [`MidiMessage`].
pub fn decode_midi(bytes: &[u8]) -> Result<MidiMessage, MidiCodecError> {
    let Some(&status) = bytes.first() else {
        return Err(MidiCodecError::EmptyMessage);
    };

    if status == 0xF0 {
        if bytes.len() < 2 || *bytes.last().unwrap_or(&0) != 0xF7 {
            return Err(MidiCodecError::InvalidSysEx);
        }
        return Ok(MidiMessage::SysEx(bytes[1..bytes.len() - 1].to_vec()));
    }

    let kind = status & 0xF0;
    let channel = status & 0x0F;
    match kind {
        0x80 => {
            if bytes.len() < 3 {
                return Err(MidiCodecError::Truncated);
            }
            Ok(MidiMessage::NoteOff {
                channel,
                note: bytes[1] & 0x7F,
                velocity: bytes[2] & 0x7F,
            })
        }
        0x90 => {
            if bytes.len() < 3 {
                return Err(MidiCodecError::Truncated);
            }
            Ok(MidiMessage::NoteOn {
                channel,
                note: bytes[1] & 0x7F,
                velocity: bytes[2] & 0x7F,
            })
        }
        0xB0 => {
            if bytes.len() < 3 {
                return Err(MidiCodecError::Truncated);
            }
            Ok(MidiMessage::ControlChange {
                channel,
                control: bytes[1] & 0x7F,
                value: bytes[2] & 0x7F,
            })
        }
        0xE0 => {
            if bytes.len() < 3 {
                return Err(MidiCodecError::Truncated);
            }
            let lsb = u16::from(bytes[1] & 0x7F);
            let msb = u16::from(bytes[2] & 0x7F);
            Ok(MidiMessage::PitchBend {
                channel,
                value: (msb << 7) | lsb,
            })
        }
        _ => Err(MidiCodecError::InvalidStatus(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_note_cc_pitchbend_and_sysex() {
        let msgs = [
            MidiMessage::NoteOn {
                channel: 2,
                note: 60,
                velocity: 127,
            },
            MidiMessage::NoteOff {
                channel: 2,
                note: 60,
                velocity: 0,
            },
            MidiMessage::ControlChange {
                channel: 0,
                control: 7,
                value: 100,
            },
            MidiMessage::PitchBend {
                channel: 1,
                value: 8192,
            },
            MidiMessage::PitchBend {
                channel: 1,
                value: 16383,
            },
            MidiMessage::SysEx(vec![0x00, 0x00, 0x66, 0x14, 0x12, 0x00, b'H', b'i']),
        ];

        for msg in msgs {
            let wire = encode_midi(&msg);
            let decoded = decode_midi(&wire).expect("decode");
            assert_eq!(decoded, msg);
        }
    }

    #[test]
    fn rejects_invalid_or_truncated_midi_bytes() {
        assert_eq!(decode_midi(&[]), Err(MidiCodecError::EmptyMessage));
        assert_eq!(decode_midi(&[0x90, 60]), Err(MidiCodecError::Truncated));
        assert_eq!(
            decode_midi(&[0xF0, 1, 2]),
            Err(MidiCodecError::InvalidSysEx)
        );
        assert_eq!(
            decode_midi(&[0xC0, 1]),
            Err(MidiCodecError::InvalidStatus(0xC0))
        );
    }
}
