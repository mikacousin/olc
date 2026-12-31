//! Mackie Control Universal LCD SysEx encoder (2 lines x 56 ASCII characters).

use olc_show::FaderBank;

use crate::midi::message::MidiMessage;

/// Mackie Control Universal LCD SysEx header (`00 00 66 14 12`).
pub const MACKIE_LCD_HEADER: [u8; 5] = [0x00, 0x00, 0x66, 0x14, 0x12];

/// Total ASCII characters per Mackie LCD line.
pub const LINE_WIDTH: usize = 56;
/// Character width of each channel strip on a Mackie LCD line.
pub const STRIP_WIDTH: usize = 7;
/// Number of channel strips per Mackie Control unit.
pub const NUM_STRIPS: u8 = 8;

/// Encodes text and [`FaderBank`] labels into Mackie Control LCD SysEx messages.
#[derive(Debug, Default, Clone, Copy)]
pub struct MackieLcd;

impl MackieLcd {
    /// Encode `text` onto LCD `line` (`0` = top, `1` = bottom).
    pub fn encode_line(text: &str, line: u8) -> Option<MidiMessage> {
        Self::encode_at_offset(text, line, 0)
    }

    /// Encode `text` into a 7-character strip (`0..8`) with a trailing `|` separator.
    pub fn encode_strip(text: &str, line: u8, strip: u8) -> Option<MidiMessage> {
        if line > 1 || strip >= NUM_STRIPS {
            return None;
        }
        let clean = to_printable_ascii(text);
        let mut cell: Vec<char> = clean.chars().take(STRIP_WIDTH - 1).collect();
        while cell.len() < STRIP_WIDTH - 1 {
            cell.push(' ');
        }
        cell.push('|');
        let formatted: String = cell.into_iter().collect();
        let offset = usize::from(strip) * STRIP_WIDTH;
        Self::encode_at_offset(&formatted, line, offset)
    }

    /// Clear both LCD lines with 56 spaces each.
    pub fn encode_clear() -> [MidiMessage; 2] {
        let blank = " ".repeat(LINE_WIDTH);
        [
            Self::encode_at_offset_unchecked(&blank, 0, 0),
            Self::encode_at_offset_unchecked(&blank, 1, 0),
        ]
    }

    /// Encode the active page's 8 fader strip labels (line 0) and page number (line 1).
    pub fn encode_fader_bank(bank: &FaderBank) -> Vec<MidiMessage> {
        let mut out = Vec::with_capacity(10);
        for strip in 0..NUM_STRIPS {
            let label = bank
                .get_effective(bank.active_page, u16::from(strip))
                .map_or("", |f| f.text.as_str());
            if let Some(msg) = Self::encode_strip(label, 0, strip) {
                out.push(msg);
            }
        }
        let blank = " ".repeat(LINE_WIDTH);
        out.push(Self::encode_at_offset_unchecked(&blank, 1, 0));

        let page_text = format!("Page {}", bank.active_page);
        let offset = LINE_WIDTH.saturating_sub(page_text.len()) / 2;
        out.push(Self::encode_at_offset_unchecked(&page_text, 1, offset));
        out
    }

    fn encode_at_offset(text: &str, line: u8, col_offset: usize) -> Option<MidiMessage> {
        if line > 1 || col_offset >= LINE_WIDTH {
            return None;
        }
        Some(Self::encode_at_offset_unchecked(text, line, col_offset))
    }

    fn encode_at_offset_unchecked(text: &str, line: u8, col_offset: usize) -> MidiMessage {
        let start = line * (LINE_WIDTH as u8) + (col_offset as u8);
        let mut payload = Vec::with_capacity(MACKIE_LCD_HEADER.len() + 1 + text.len());
        payload.extend_from_slice(&MACKIE_LCD_HEADER);
        payload.push(start);
        for ch in to_printable_ascii(text)
            .bytes()
            .take(LINE_WIDTH - col_offset)
        {
            payload.push(ch & 0x7F);
        }
        MidiMessage::SysEx(payload)
    }
}

fn to_printable_ascii(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii() && !c.is_ascii_control() {
                c
            } else {
                ' '
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use olc_show::{Fader, FaderFlags, FaderType};

    use crate::midi::message::encode_midi;

    use super::*;

    #[test]
    fn encodes_strip_matching_mackie_sysex_wire_format() {
        let msg = MackieLcd::encode_strip("Main", 0, 1).expect("strip");
        let wire = encode_midi(&msg);
        assert_eq!(
            wire,
            vec![
                0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, 7, b'M', b'a', b'i', b'n', b' ', b' ', b'|',
                0xF7
            ]
        );
        assert!(MackieLcd::encode_strip("Bad", 2, 0).is_none());
        assert!(MackieLcd::encode_strip("Bad", 0, 8).is_none());
    }

    #[test]
    fn encodes_fader_bank_strips_and_centered_page_number() {
        let mut bank = FaderBank {
            active_page: 3,
            ..Default::default()
        };
        bank.set_fader(
            3,
            Fader {
                index: 0,
                fader_type: FaderType::Sequence,
                target_id: Some(1),
                text: "Front".into(),
                level: 1.0,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
        let msgs = MackieLcd::encode_fader_bank(&bank);
        assert_eq!(msgs.len(), 10);
        if let MidiMessage::SysEx(last) = &msgs[9] {
            let text = std::str::from_utf8(&last[6..]).expect("ascii");
            assert_eq!(text, "Page 3");
        } else {
            panic!("expected SysEx");
        }
    }
}
