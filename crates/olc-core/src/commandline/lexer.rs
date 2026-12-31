//! Lexical scanner and formatting helpers for the lighting command line.

use thiserror::Error;

use crate::commandline::tokens::{Token, TokenKind};

/// Error produced when scanning a command string.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LexerError {
    #[error("unexpected character '{ch}' at position {pos}")]
    UnexpectedChar { ch: char, pos: usize },
    #[error("unterminated string literal at position {pos}")]
    UnterminatedString { pos: usize },
    #[error("invalid number '{text}' at position {pos}")]
    InvalidNumber { text: String, pos: usize },
}

/// Tokenize `input` into a sequence of [`Token`]s.
pub fn tokenize(input: &str) -> Result<Vec<Token>, LexerError> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap_or('\0');
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }

        let start = i;
        match ch {
            '+' => {
                tokens.push(Token {
                    kind: TokenKind::Plus,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            '-' => {
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            '/' => {
                tokens.push(Token {
                    kind: TokenKind::Slash,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            '@' => {
                tokens.push(Token {
                    kind: TokenKind::At,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            '"' => {
                i += 1;
                let mut text = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let c = input[i..].chars().next().unwrap_or('\0');
                    if c == '\\' && i + 1 < bytes.len() {
                        let next_c = input[i + 1..].chars().next().unwrap_or('\0');
                        text.push(next_c);
                        i += 1 + next_c.len_utf8();
                    } else if c == '"' {
                        i += 1;
                        closed = true;
                        break;
                    } else {
                        text.push(c);
                        i += c.len_utf8();
                    }
                }
                if !closed {
                    return Err(LexerError::UnterminatedString { pos: start });
                }
                tokens.push(Token {
                    kind: TokenKind::StringLit(text),
                    start,
                    end: i,
                });
            }
            '#' => {
                i += 1;
                let hex_start = i;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let hex_len = i - hex_start;
                if hex_len != 3 && hex_len != 6 {
                    return Err(LexerError::UnexpectedChar {
                        ch: '#',
                        pos: start,
                    });
                }
                tokens.push(Token {
                    kind: TokenKind::HexColor(input[start..i].to_ascii_uppercase()),
                    start,
                    end: i,
                });
            }
            c if c.is_ascii_digit() || c == '.' => {
                let mut has_dot = c == '.';
                i += 1;
                while i < bytes.len() {
                    let b = bytes[i];
                    if b.is_ascii_digit() {
                        i += 1;
                    } else if b == b'.' && !has_dot {
                        has_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                let slice = &input[start..i];
                let num: f64 = slice.parse().map_err(|_| LexerError::InvalidNumber {
                    text: slice.to_string(),
                    pos: start,
                })?;
                tokens.push(Token {
                    kind: TokenKind::Number(num),
                    start,
                    end: i,
                });
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &input[start..i];
                tokens.push(Token {
                    kind: keyword_or_ident(word),
                    start,
                    end: i,
                });
            }
            other => {
                return Err(LexerError::UnexpectedChar {
                    ch: other,
                    pos: start,
                });
            }
        }
    }

    Ok(tokens)
}

fn keyword_or_ident(word: &str) -> TokenKind {
    match word.to_ascii_uppercase().as_str() {
        "CHANNEL" | "CHAN" => TokenKind::Channel,
        "ADDRESS" | "ADDR" => TokenKind::Address,
        "THRU" => TokenKind::Thru,
        "GROUP" => TokenKind::Group,
        "ALL" => TokenKind::All,
        "ODD" => TokenKind::Odd,
        "EVEN" => TokenKind::Even,
        "INTENSITY" | "INTENS" => TokenKind::Intensity,
        "FULL" => TokenKind::Full,
        "OUT" => TokenKind::Out,
        "AT" => TokenKind::At,
        "PALETTE" | "PAL" => TokenKind::Palette,
        "PRESET" | "PR" => TokenKind::Preset,
        "IP" => TokenKind::Ip,
        "FP" => TokenKind::Fp,
        "CP" => TokenKind::Cp,
        "BP" => TokenKind::Bp,
        "HOME" => TokenKind::Home,
        "LOCATE" => TokenKind::Locate,
        "PAN" => TokenKind::Pan,
        "TILT" => TokenKind::Tilt,
        "COLOR" | "COLOUR" => TokenKind::Color,
        "ZOOM" => TokenKind::Zoom,
        "FOCUS" => TokenKind::Focus,
        "IRIS" => TokenKind::Iris,
        "STROBE" => TokenKind::Strobe,
        "GOBO" => TokenKind::Gobo,
        "CCT" => TokenKind::Cct,
        "PRISM" => TokenKind::Prism,
        "COLOR_WHEEL" | "C_WHEEL" => TokenKind::ColorWheel,
        "GOBO_WHEEL" | "G_WHEEL" => TokenKind::GoboWheel,
        "BY" => TokenKind::By,
        "TYPE" => TokenKind::Type,
        "SELECTIVE" => TokenKind::Selective,
        "UNIVERSAL" => TokenKind::Universal,
        "RATE" => TokenKind::Rate,
        "SIZE" => TokenKind::Size,
        "GROUPS" => TokenKind::Groups,
        "BLOCKS" => TokenKind::Blocks,
        "WINGS" => TokenKind::Wings,
        "RECORD" | "REC" => TokenKind::Record,
        "UPDATE" => TokenKind::Update,
        "CUE" => TokenKind::Cue,
        "SEQUENCE" | "SEQ" => TokenKind::Sequence,
        "TIME" => TokenKind::Time,
        "DELAY" => TokenKind::Delay,
        "GOTO" => TokenKind::Goto,
        "GO" => TokenKind::Go,
        "BACK" => TokenKind::Back,
        "PAUSE" => TokenKind::Pause,
        "RELEASE" | "STOP" | "STOMP" => TokenKind::Release,
        "ASSERT" => TokenKind::Assert,
        "BLOCK" => TokenKind::Block,
        "UNBLOCK" => TokenKind::Unblock,
        "DELETE" => TokenKind::Delete,
        "SNEAK" | "SNK" => TokenKind::Sneak,
        "PARK" => TokenKind::Park,
        "UNPARK" => TokenKind::Unpark,
        "PATCH" => TokenKind::Patch,
        "UNPATCH" => TokenKind::Unpatch,
        "EFFECT" | "FX" => TokenKind::Effect,
        "LABEL" => TokenKind::Label,
        "CLEAR" => TokenKind::Clear,
        "LIVE" => TokenKind::Live,
        "BLIND" => TokenKind::Blind,
        "FOLLOW" => TokenKind::Follow,
        "WAIT" => TokenKind::Wait,
        "LINK" => TokenKind::Link,
        "PART" => TokenKind::Part,
        "CHECK" => TokenKind::Check,
        "HIGHLIGHT" | "HL" => TokenKind::Highlight,
        "REMDIM" => TokenKind::RemDim,
        "CUEONLY" | "QONLY" => TokenKind::CueOnly,
        "MIB" => TokenKind::Mib,
        "NEXT" => TokenKind::Next,
        "LAST" => TokenKind::Last,
        "ONLY" => TokenKind::Only,
        "COPY" => TokenKind::Copy,
        "MOVE" => TokenKind::Move,
        "TO" => TokenKind::To,
        "SUB" | "SUBMASTER" => TokenKind::Sub,
        "CURVE" => TokenKind::Curve,
        "INDEPENDENT" | "INDEP" => TokenKind::Independent,
        _ => TokenKind::Ident(word.to_string()),
    }
}

/// Auto-close unclosed quotes and wrap unquoted trailing text after `LABEL` in quotes.
pub fn normalize_label_command(raw_cmd: &str) -> String {
    let mut cmd = raw_cmd.trim().to_string();
    if cmd.is_empty() {
        return cmd;
    }
    if cmd.matches('"').count() % 2 == 1 {
        cmd.push('"');
    }

    let upper = cmd.to_ascii_uppercase();
    if let Some(label_idx) = find_word(&upper, "LABEL") {
        let after_label_start = label_idx + "LABEL".len();
        let prefix = &cmd[..after_label_start];
        let tail = cmd[after_label_start..].trim();
        if !tail.is_empty() && !(tail.starts_with('"') && tail.ends_with('"')) {
            // Only auto-quote if LABEL is preceded by a target (noun-first) or if LABEL
            // is at the start and already has a target + number before the tail.
            if label_idx > 0 {
                let escaped = tail.replace('"', "\\\"");
                return format!("{prefix} \"{escaped}\"");
            }
        }
    }
    cmd
}

fn find_word(upper: &str, word: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(pos) = upper[offset..].find(word) {
        let abs = offset + pos;
        let before_ok = abs == 0 || !upper.as_bytes()[abs - 1].is_ascii_alphanumeric();
        let after_idx = abs + word.len();
        let after_ok =
            after_idx >= upper.len() || !upper.as_bytes()[after_idx].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return Some(abs);
        }
        offset = abs + word.len();
    }
    None
}

/// Format sorted unique channel numbers into a compact Eos-style `CHANNEL ...` string.
pub fn format_channels_for_commandline(channels: &[u32]) -> String {
    let mut unique: Vec<u32> = channels.iter().copied().filter(|&c| c > 0).collect();
    unique.sort_unstable();
    unique.dedup();
    if unique.is_empty() {
        return String::new();
    }

    let mut parts = Vec::new();
    let mut start = unique[0];
    let mut end = unique[0];
    for &ch in &unique[1..] {
        if ch == end + 1 {
            end = ch;
        } else {
            parts.push(format_range(start, end));
            start = ch;
            end = ch;
        }
    }
    parts.push(format_range(start, end));

    format!("CHANNEL {} ", parts.join(" + "))
}

fn format_range(start: u32, end: u32) -> String {
    if end - start >= 2 {
        format!("{start} THRU {end}")
    } else if end == start + 1 {
        format!("{start} + {end}")
    } else {
        start.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_keywords_aliases_numbers_and_strings() {
        let tokens = tokenize(r#"chan 1 thru 4 @ 75.5 + "Opening Scene" #ff8800"#).expect("lex");
        assert_eq!(tokens[0].kind, TokenKind::Channel);
        assert_eq!(tokens[1].kind, TokenKind::Number(1.0));
        assert_eq!(tokens[2].kind, TokenKind::Thru);
        assert_eq!(tokens[3].kind, TokenKind::Number(4.0));
        assert_eq!(tokens[4].kind, TokenKind::At);
        assert_eq!(tokens[5].kind, TokenKind::Number(75.5));
        assert_eq!(tokens[6].kind, TokenKind::Plus);
        assert_eq!(tokens[7].kind, TokenKind::StringLit("Opening Scene".into()));
        assert_eq!(tokens[8].kind, TokenKind::HexColor("#FF8800".into()));
    }

    #[test]
    fn normalizes_label_and_formats_channel_ranges() {
        assert_eq!(
            normalize_label_command("cue 1 label Opening Scene"),
            "cue 1 label \"Opening Scene\""
        );
        assert_eq!(
            format_channels_for_commandline(&[7, 1, 2, 3, 2]),
            "CHANNEL 1 THRU 3 + 7 "
        );
        assert_eq!(format_channels_for_commandline(&[1, 2]), "CHANNEL 1 + 2 ");
        assert_eq!(format_channels_for_commandline(&[]), "");
    }
}
