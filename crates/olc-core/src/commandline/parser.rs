//! Recursive-descent parser for Eos-style lighting commands.

use std::collections::BTreeSet;

use olc_show::{PaletteCategory, PaletteMode};
use thiserror::Error;

use crate::commandline::lexer::{LexerError, normalize_label_command, tokenize};
use crate::commandline::tokens::{ExpectedTokenKind, Token, TokenKind};

/// Error produced while parsing command tokens.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseError {
    #[error("empty command")]
    EmptyInput,
    #[error("lex error: {0}")]
    Lex(#[from] LexerError),
    #[error("expected {expected}, found {found} at position {pos}")]
    UnexpectedToken {
        expected: String,
        found: String,
        pos: usize,
    },
    #[error("unexpected end of command, expected {expected}")]
    UnexpectedEnd { expected: String },
    #[error("invalid value ({message}) at position {pos}")]
    InvalidValue { message: String, pos: usize },
}

/// Optional parity filter applied to a channel selection expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionFilter {
    Odd,
    Even,
}

/// Atomic term inside a [`SelectionExpr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionTerm {
    Single(u32),
    Range(u32, u32),
    Group(u32),
    All,
}

/// Add or subtract term in a [`SelectionExpr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionOp {
    Add(SelectionTerm),
    Subtract(SelectionTerm),
}

/// Channel selection expression (`1 THRU 5 - 3 ODD`, `GROUP 1 + 10`, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionExpr {
    pub ops: Vec<SelectionOp>,
    pub filter: Option<SelectionFilter>,
}

/// Intensity target specification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LevelSpec {
    Percent(f32),
    Full,
    Out,
    Plus(f32),
    Minus(f32),
}

/// Target object for a `LABEL` command.
#[derive(Debug, Clone, PartialEq)]
pub enum LabelTargetKind {
    Cue { sequence: Option<u32>, cue: f64 },
    Sequence(u32),
    Group(u32),
}

/// Parsed lighting console command AST.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Select(SelectionExpr),
    SetLevel {
        selection: Option<SelectionExpr>,
        level: LevelSpec,
    },
    SetAttribute {
        selection: Option<SelectionExpr>,
        attr: String,
        value: f32,
    },
    RecordCue {
        sequence: Option<u32>,
        cue: f64,
        part: Option<u16>,
        time_in: Option<f32>,
        time_out: Option<f32>,
        delay_in: Option<f32>,
        follow: Option<f32>,
        wait: Option<f32>,
        link: Option<f64>,
        cue_only: bool,
        label: Option<String>,
    },
    UpdateCue {
        sequence: Option<u32>,
        cue: Option<f64>,
        cue_only: bool,
    },
    DeleteCue {
        sequence: Option<u32>,
        cue: f64,
    },
    BlockCue {
        sequence: Option<u32>,
        cue: f64,
        blocked: bool,
    },
    RecordGroup {
        group: u32,
        label: Option<String>,
    },
    LabelTarget {
        target: LabelTargetKind,
        text: String,
    },
    Go {
        sequence: Option<u32>,
    },
    Back {
        sequence: Option<u32>,
    },
    Pause {
        sequence: Option<u32>,
    },
    Goto {
        sequence: Option<u32>,
        cue: f64,
    },
    Park {
        selection: Option<SelectionExpr>,
        level: Option<LevelSpec>,
    },
    Unpark {
        selection: Option<SelectionExpr>,
    },
    Sneak {
        selection: Option<SelectionExpr>,
        time: Option<f32>,
    },
    Live,
    Blind {
        sequence: Option<u32>,
        cue: Option<f64>,
    },
    CheckChannel {
        channel: u32,
        level: Option<f32>,
    },
    CheckAddress {
        universe: u16,
        address: u16,
        level: Option<f32>,
    },
    Next,
    Last,
    Highlight,
    RemDim,
    SetMib {
        enabled: Option<bool>,
    },
    Clear,
    Patch {
        channel: u32,
        universe: u16,
        address: u16,
    },
    Unpatch {
        channel: u32,
    },
    StartEffect {
        selection: Option<SelectionExpr>,
        effect: u32,
        rate: Option<f32>,
        size: Option<f32>,
        groups: Option<u32>,
        blocks: Option<u32>,
        wings: Option<u32>,
    },
    StopEffect {
        effect: Option<u32>,
    },
    DeletePalette {
        category: PaletteCategory,
        number: f64,
    },
    DeleteCuePart {
        sequence: Option<u32>,
        cue: f64,
        part: u16,
    },
    AddressLevel {
        universe: u16,
        address: u16,
        level: LevelSpec,
    },
    AddressPark {
        universe: u16,
        address: u16,
        level: Option<LevelSpec>,
    },
    AddressUnpark {
        universe: u16,
        address: u16,
    },
    ParkAll,
    UnparkAll,
    RecordOnlyCue {
        sequence: Option<u32>,
        cue: f64,
        time_in: Option<f32>,
        time_out: Option<f32>,
        label: Option<String>,
    },
    CopyCue {
        from: f64,
        to: f64,
    },
    MoveCue {
        from: f64,
        to: f64,
    },
    CopyGroup {
        from: u32,
        to: u32,
    },
    MoveGroup {
        from: u32,
        to: u32,
    },
    CopyPalette {
        category: PaletteCategory,
        from: f64,
        to: f64,
    },
    MovePalette {
        category: PaletteCategory,
        from: f64,
        to: f64,
    },
    FullFull {
        selection: Option<SelectionExpr>,
    },
    OutOut {
        selection: Option<SelectionExpr>,
    },
    RecordPalette {
        category: PaletteCategory,
        number: f64,
        mode: PaletteMode,
        label: Option<String>,
    },
    RecallPalette {
        selection: Option<SelectionExpr>,
        category: PaletteCategory,
        number: f64,
    },
    SubLevel {
        number: u16,
        level: LevelSpec,
    },
    AssignCurve {
        selection: Option<SelectionExpr>,
        curve_id: u32,
    },
    IndependentLevel {
        index: u32,
        level: LevelSpec,
    },
}

/// Normalize, tokenize, and parse `input` into a [`Command`].
pub fn parse_command(input: &str) -> Result<Command, ParseError> {
    let normalized = normalize_label_command(input);
    let tokens = tokenize(&normalized)?;
    parse_tokens(&tokens)
}

/// Parse a pre-tokenized slice into a [`Command`].
pub fn parse_tokens(tokens: &[Token]) -> Result<Command, ParseError> {
    if tokens.is_empty() {
        return Err(ParseError::EmptyInput);
    }
    let mut p = Parser { tokens, pos: 0 };
    let cmd = p.parse_root()?;
    if let Some(tok) = p.peek() {
        return Err(ParseError::UnexpectedToken {
            expected: "end of command".into(),
            found: format!("{:?}", tok.kind),
            pos: tok.start,
        });
    }
    Ok(cmd)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn peek_kind(&self) -> Option<&'a TokenKind> {
        self.peek().map(|t| &t.kind)
    }

    fn next(&mut self) -> Option<&'a Token> {
        let tok = self.tokens.get(self.pos);
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn expect_number(&mut self, expected: &str) -> Result<(f64, usize), ParseError> {
        match self.next() {
            Some(tok) => match tok.kind {
                TokenKind::Number(n) => Ok((n, tok.start)),
                _ => Err(ParseError::UnexpectedToken {
                    expected: expected.into(),
                    found: format!("{:?}", tok.kind),
                    pos: tok.start,
                }),
            },
            None => Err(ParseError::UnexpectedEnd {
                expected: expected.into(),
            }),
        }
    }

    fn expect_u32(&mut self, expected: &str) -> Result<u32, ParseError> {
        let (n, pos) = self.expect_number(expected)?;
        if n < 0.0 || n.fract() != 0.0 || n > f64::from(u32::MAX) {
            return Err(ParseError::InvalidValue {
                message: format!("expected positive integer for {expected}"),
                pos,
            });
        }
        Ok(n as u32)
    }

    fn expect_u16(&mut self, expected: &str) -> Result<u16, ParseError> {
        let (n, pos) = self.expect_number(expected)?;
        if n < 0.0 || n.fract() != 0.0 || n > f64::from(u16::MAX) {
            return Err(ParseError::InvalidValue {
                message: format!("expected u16 integer for {expected}"),
                pos,
            });
        }
        Ok(n as u16)
    }

    fn expect_string(&mut self, expected: &str) -> Result<String, ParseError> {
        match self.next() {
            Some(tok) => match &tok.kind {
                TokenKind::StringLit(s) => Ok(s.clone()),
                TokenKind::Ident(s) => Ok(s.clone()),
                _ => Err(ParseError::UnexpectedToken {
                    expected: expected.into(),
                    found: format!("{:?}", tok.kind),
                    pos: tok.start,
                }),
            },
            None => Err(ParseError::UnexpectedEnd {
                expected: expected.into(),
            }),
        }
    }

    fn parse_root(&mut self) -> Result<Command, ParseError> {
        let Some(kind) = self.peek_kind() else {
            return Err(ParseError::EmptyInput);
        };

        match kind {
            TokenKind::Clear => {
                self.next();
                Ok(Command::Clear)
            }
            TokenKind::Go => {
                self.next();
                let sequence = self.parse_optional_sequence_ref()?;
                Ok(Command::Go { sequence })
            }
            TokenKind::Back => {
                self.next();
                let sequence = self.parse_optional_sequence_ref()?;
                Ok(Command::Back { sequence })
            }
            TokenKind::Pause => {
                self.next();
                let sequence = self.parse_optional_sequence_ref()?;
                Ok(Command::Pause { sequence })
            }
            TokenKind::Goto => {
                self.next();
                let sequence = self.parse_optional_sequence_ref()?;
                if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
                    self.next();
                }
                let (cue, _) = self.expect_number("cue number")?;
                Ok(Command::Goto { sequence, cue })
            }
            TokenKind::Record => self.parse_record(),
            TokenKind::Update => self.parse_update(),
            TokenKind::Delete => self.parse_delete(),
            TokenKind::Block => self.parse_block(true),
            TokenKind::Unblock => self.parse_block(false),
            TokenKind::Label => self.parse_verb_label(),
            TokenKind::Cue => self.parse_cue_noun_command(),
            TokenKind::Sequence => self.parse_sequence_noun_command(),
            TokenKind::At => {
                self.next();
                let level = self.parse_level_spec()?;
                Ok(Command::SetLevel {
                    selection: None,
                    level,
                })
            }
            TokenKind::Full => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Full)) {
                    self.next();
                    Ok(Command::FullFull { selection: None })
                } else {
                    Ok(Command::SetLevel {
                        selection: None,
                        level: LevelSpec::Full,
                    })
                }
            }
            TokenKind::Out => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Out)) {
                    self.next();
                    Ok(Command::OutOut { selection: None })
                } else {
                    Ok(Command::SetLevel {
                        selection: None,
                        level: LevelSpec::Out,
                    })
                }
            }
            TokenKind::Sub => {
                self.next();
                let number = self.expect_u16("submaster number")?;
                self.expect_at()?;
                let level = self.parse_level_spec()?;
                Ok(Command::SubLevel { number, level })
            }
            TokenKind::Curve => {
                self.next();
                let curve_id = self.expect_u32("curve id")?;
                Ok(Command::AssignCurve {
                    selection: None,
                    curve_id,
                })
            }
            TokenKind::Independent => {
                self.next();
                let index = self.expect_u32("independent number")?;
                self.expect_at()?;
                let level = self.parse_level_spec()?;
                Ok(Command::IndependentLevel { index, level })
            }
            TokenKind::Ip | TokenKind::Fp | TokenKind::Cp | TokenKind::Bp | TokenKind::Preset => {
                let category = self.parse_palette_category()?;
                let (number, _) = self.expect_number("palette number")?;
                match self.peek_kind() {
                    Some(TokenKind::Copy) => {
                        self.next();
                        self.expect_to()?;
                        let (to, _) = self.expect_number("target palette number")?;
                        Ok(Command::CopyPalette {
                            category,
                            from: number,
                            to,
                        })
                    }
                    Some(TokenKind::Move) => {
                        self.next();
                        self.expect_to()?;
                        let (to, _) = self.expect_number("target palette number")?;
                        Ok(Command::MovePalette {
                            category,
                            from: number,
                            to,
                        })
                    }
                    _ => Ok(Command::RecallPalette {
                        selection: None,
                        category,
                        number,
                    }),
                }
            }
            TokenKind::Park => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::All)) {
                    self.next();
                    return Ok(Command::ParkAll);
                }
                let level = self.parse_optional_park_level()?;
                Ok(Command::Park {
                    selection: None,
                    level,
                })
            }
            TokenKind::Unpark => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::All)) {
                    self.next();
                    return Ok(Command::UnparkAll);
                }
                Ok(Command::Unpark { selection: None })
            }
            TokenKind::Sneak => {
                self.next();
                let time = self.parse_optional_time()?;
                Ok(Command::Sneak {
                    selection: None,
                    time,
                })
            }
            TokenKind::Live => {
                self.next();
                Ok(Command::Live)
            }
            TokenKind::Blind => {
                self.next();
                let sequence = self.parse_optional_sequence_ref()?;
                let cue = if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
                    self.next();
                    Some(self.expect_number("cue number")?.0)
                } else if matches!(self.peek_kind(), Some(TokenKind::Number(_))) {
                    Some(self.expect_number("cue number")?.0)
                } else {
                    None
                };
                Ok(Command::Blind { sequence, cue })
            }
            TokenKind::Check => {
                self.next();
                let ch = if matches!(self.peek_kind(), Some(TokenKind::Number(_))) {
                    self.expect_u32("channel number")?
                } else {
                    1
                };
                let level = if matches!(self.peek_kind(), Some(TokenKind::At)) {
                    self.next();
                    let (raw, _) = self.expect_number("check level")?;
                    Some((raw as f32 / 100.0).clamp(0.0, 1.0))
                } else {
                    None
                };
                Ok(Command::CheckChannel { channel: ch, level })
            }
            TokenKind::Channel => {
                if matches!(
                    self.tokens.get(self.pos + 1).map(|t| &t.kind),
                    Some(TokenKind::Check)
                ) {
                    self.next();
                    self.next();
                    let ch = if matches!(self.peek_kind(), Some(TokenKind::Number(_))) {
                        self.expect_u32("channel number")?
                    } else {
                        1
                    };
                    let level = if matches!(self.peek_kind(), Some(TokenKind::At)) {
                        self.next();
                        let (raw, _) = self.expect_number("check level")?;
                        Some((raw as f32 / 100.0).clamp(0.0, 1.0))
                    } else {
                        None
                    };
                    return Ok(Command::CheckChannel { channel: ch, level });
                }
                self.parse_selection_prefixed()
            }
            TokenKind::Address => {
                self.next();
                let explicit_check = if matches!(self.peek_kind(), Some(TokenKind::Check)) {
                    self.next();
                    true
                } else {
                    false
                };
                let first = self.expect_u16("universe or address")?;
                let (universe, address) = if matches!(self.peek_kind(), Some(TokenKind::Slash)) {
                    self.next();
                    (first, self.expect_u16("DMX address")?)
                } else {
                    (1, first)
                };
                if explicit_check {
                    let level = if matches!(self.peek_kind(), Some(TokenKind::At)) {
                        self.next();
                        let (raw, _) = self.expect_number("check level")?;
                        Some((raw as f32 / 100.0).clamp(0.0, 1.0))
                    } else {
                        None
                    };
                    return Ok(Command::CheckAddress {
                        universe,
                        address,
                        level,
                    });
                }
                match self.peek_kind() {
                    Some(TokenKind::At) => {
                        self.next();
                        let level = self.parse_level_spec()?;
                        Ok(Command::AddressLevel {
                            universe,
                            address,
                            level,
                        })
                    }
                    Some(TokenKind::Park) => {
                        self.next();
                        let level = self.parse_optional_park_level()?;
                        Ok(Command::AddressPark {
                            universe,
                            address,
                            level,
                        })
                    }
                    Some(TokenKind::Unpark) => {
                        self.next();
                        Ok(Command::AddressUnpark { universe, address })
                    }
                    _ => Ok(Command::CheckAddress {
                        universe,
                        address,
                        level: None,
                    }),
                }
            }
            TokenKind::Next => {
                self.next();
                Ok(Command::Next)
            }
            TokenKind::Last => {
                self.next();
                Ok(Command::Last)
            }
            TokenKind::Highlight => {
                self.next();
                Ok(Command::Highlight)
            }
            TokenKind::RemDim => {
                self.next();
                Ok(Command::RemDim)
            }
            TokenKind::Mib => {
                self.next();
                let enabled = match self.peek_kind() {
                    Some(TokenKind::Ident(s)) if s.eq_ignore_ascii_case("ON") => {
                        self.next();
                        Some(true)
                    }
                    Some(TokenKind::Ident(s)) if s.eq_ignore_ascii_case("OFF") => {
                        self.next();
                        Some(false)
                    }
                    Some(TokenKind::Full) => {
                        self.next();
                        Some(true)
                    }
                    Some(TokenKind::Out) => {
                        self.next();
                        Some(false)
                    }
                    _ => None,
                };
                Ok(Command::SetMib { enabled })
            }
            TokenKind::Effect => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Release)) {
                    self.next();
                    return Ok(Command::StopEffect { effect: None });
                }
                let effect = self.expect_u32("effect number")?;
                self.parse_effect_modifiers(None, effect)
            }
            TokenKind::Release => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Effect)) {
                    self.next();
                }
                let effect = if matches!(self.peek_kind(), Some(TokenKind::Number(_))) {
                    Some(self.expect_u32("effect number")?)
                } else {
                    None
                };
                Ok(Command::StopEffect { effect })
            }
            kind if is_attr_token(kind) => {
                let attr = self.parse_attr_name()?;
                let (raw, _) = self.expect_number("attribute value")?;
                Ok(Command::SetAttribute {
                    selection: None,
                    attr,
                    value: normalize_attr_value(raw),
                })
            }
            _ => self.parse_selection_prefixed(),
        }
    }

    fn parse_optional_sequence_ref(&mut self) -> Result<Option<u32>, ParseError> {
        if matches!(self.peek_kind(), Some(TokenKind::Sequence)) {
            self.next();
            Ok(Some(self.expect_u32("sequence number")?))
        } else {
            Ok(None)
        }
    }

    fn parse_palette_category(&mut self) -> Result<PaletteCategory, ParseError> {
        let cat = match self.peek_kind() {
            Some(TokenKind::Ip) => PaletteCategory::Intensity,
            Some(TokenKind::Fp) => PaletteCategory::Focus,
            Some(TokenKind::Cp) => PaletteCategory::Color,
            Some(TokenKind::Bp) => PaletteCategory::Beam,
            Some(TokenKind::Preset) => PaletteCategory::Preset,
            other => {
                return Err(ParseError::UnexpectedToken {
                    expected: "IP, FP, CP, BP, or PRESET".into(),
                    found: format!("{other:?}"),
                    pos: self.peek().map_or(0, |t| t.start),
                });
            }
        };
        self.next();
        Ok(cat)
    }

    fn expect_at(&mut self) -> Result<(), ParseError> {
        if matches!(self.peek_kind(), Some(TokenKind::At)) {
            self.next();
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken {
                expected: "AT".into(),
                found: format!("{:?}", self.peek_kind()),
                pos: self.peek().map_or(0, |t| t.start),
            })
        }
    }

    fn expect_to(&mut self) -> Result<(), ParseError> {
        if matches!(self.peek_kind(), Some(TokenKind::To)) {
            self.next();
            Ok(())
        } else {
            Err(ParseError::UnexpectedToken {
                expected: "TO".into(),
                found: format!("{:?}", self.peek_kind()),
                pos: self.peek().map_or(0, |t| t.start),
            })
        }
    }

    fn parse_record(&mut self) -> Result<Command, ParseError> {
        self.next();
        if matches!(self.peek_kind(), Some(TokenKind::Only)) {
            self.next();
            let sequence = self.parse_optional_sequence_ref()?;
            if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
                self.next();
            }
            let (cue, _) = self.expect_number("cue number")?;
            let mut time_in = None;
            let mut time_out = None;
            let mut label = None;
            loop {
                match self.peek_kind() {
                    Some(TokenKind::Time) => {
                        self.next();
                        let (t1, _) = self.expect_number("up time")?;
                        time_in = Some(t1 as f32);
                        if matches!(self.peek_kind(), Some(TokenKind::Slash)) {
                            self.next();
                            let (t2, _) = self.expect_number("down time")?;
                            time_out = Some(t2 as f32);
                        }
                    }
                    Some(TokenKind::Label) => {
                        self.next();
                        label = Some(self.expect_string("cue label")?);
                    }
                    _ => break,
                }
            }
            return Ok(Command::RecordOnlyCue {
                sequence,
                cue,
                time_in,
                time_out,
                label,
            });
        }

        if matches!(
            self.peek_kind(),
            Some(TokenKind::Ip | TokenKind::Fp | TokenKind::Cp | TokenKind::Bp | TokenKind::Preset)
        ) {
            let category = self.parse_palette_category()?;
            let (number, _) = self.expect_number("palette number")?;
            let mut mode = PaletteMode::Selective;
            let mut label = None;
            loop {
                match self.peek_kind() {
                    Some(TokenKind::By) => {
                        self.next();
                        if matches!(self.peek_kind(), Some(TokenKind::Type)) {
                            self.next();
                        }
                        mode = PaletteMode::ByType;
                    }
                    Some(TokenKind::Selective) => {
                        self.next();
                        mode = PaletteMode::Selective;
                    }
                    Some(TokenKind::Universal) => {
                        self.next();
                        mode = PaletteMode::Universal;
                    }
                    Some(TokenKind::Label) => {
                        self.next();
                        label = Some(self.expect_string("palette label")?);
                    }
                    _ => break,
                }
            }
            return Ok(Command::RecordPalette {
                category,
                number,
                mode,
                label,
            });
        }

        if matches!(self.peek_kind(), Some(TokenKind::Group)) {
            self.next();
            let group = self.expect_u32("group number")?;
            let label = if matches!(self.peek_kind(), Some(TokenKind::Label)) {
                self.next();
                Some(self.expect_string("group label")?)
            } else {
                None
            };
            return Ok(Command::RecordGroup { group, label });
        }

        let sequence = self.parse_optional_sequence_ref()?;
        if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
            self.next();
        }
        let (cue, _) = self.expect_number("cue number")?;

        let mut part = None;
        let mut time_in = None;
        let mut time_out = None;
        let mut delay_in = None;
        let mut follow = None;
        let mut wait = None;
        let mut link = None;
        let mut cue_only = false;
        let mut label = None;

        while let Some(kind) = self.peek_kind() {
            match kind {
                TokenKind::Part => {
                    self.next();
                    part = Some(self.expect_u16("part number")?);
                }
                TokenKind::Time => {
                    self.next();
                    let (t_in, _) = self.expect_number("time in")?;
                    time_in = Some(t_in.max(0.0) as f32);
                    if matches!(self.peek_kind(), Some(TokenKind::Slash)) {
                        self.next();
                        let (t_out, _) = self.expect_number("time out")?;
                        time_out = Some(t_out.max(0.0) as f32);
                    }
                }
                TokenKind::Delay => {
                    self.next();
                    let (d_in, _) = self.expect_number("delay in")?;
                    delay_in = Some(d_in.max(0.0) as f32);
                }
                TokenKind::Follow => {
                    self.next();
                    let (f, _) = self.expect_number("follow seconds")?;
                    follow = Some(f.max(0.0) as f32);
                }
                TokenKind::Wait => {
                    self.next();
                    let (w, _) = self.expect_number("wait seconds")?;
                    wait = Some(w.max(0.0) as f32);
                }
                TokenKind::Link => {
                    self.next();
                    let (l, _) = self.expect_number("link cue")?;
                    link = Some(l);
                }
                TokenKind::CueOnly => {
                    self.next();
                    cue_only = true;
                }
                TokenKind::Label => {
                    self.next();
                    label = Some(self.expect_string("cue label")?);
                }
                _ => break,
            }
        }

        Ok(Command::RecordCue {
            sequence,
            cue,
            part,
            time_in,
            time_out,
            delay_in,
            follow,
            wait,
            link,
            cue_only,
            label,
        })
    }

    fn parse_optional_time(&mut self) -> Result<Option<f32>, ParseError> {
        if matches!(self.peek_kind(), Some(TokenKind::Time)) {
            self.next();
            let (t, _) = self.expect_number("sneak time")?;
            Ok(Some(t.max(0.0) as f32))
        } else {
            Ok(None)
        }
    }

    fn parse_update(&mut self) -> Result<Command, ParseError> {
        self.next();
        let sequence = self.parse_optional_sequence_ref()?;
        let cue = if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
            self.next();
            Some(self.expect_number("cue number")?.0)
        } else if matches!(self.peek_kind(), Some(TokenKind::Number(_))) {
            Some(self.expect_number("cue number")?.0)
        } else {
            None
        };
        let cue_only = if matches!(self.peek_kind(), Some(TokenKind::CueOnly)) {
            self.next();
            true
        } else {
            false
        };
        Ok(Command::UpdateCue {
            sequence,
            cue,
            cue_only,
        })
    }

    fn parse_effect_modifiers(
        &mut self,
        selection: Option<SelectionExpr>,
        effect: u32,
    ) -> Result<Command, ParseError> {
        let mut rate = None;
        let mut size = None;
        let mut groups = None;
        let mut blocks = None;
        let mut wings = None;
        while let Some(kind) = self.peek_kind() {
            match kind {
                TokenKind::Rate => {
                    self.next();
                    let (v, _) = self.expect_number("rate")?;
                    rate = Some(v as f32);
                }
                TokenKind::Size => {
                    self.next();
                    let (v, _) = self.expect_number("size")?;
                    size = Some(v as f32);
                }
                TokenKind::Groups => {
                    self.next();
                    groups = Some(self.expect_u32("groups")?);
                }
                TokenKind::Blocks => {
                    self.next();
                    blocks = Some(self.expect_u32("blocks")?);
                }
                TokenKind::Wings => {
                    self.next();
                    wings = Some(self.expect_u32("wings")?);
                }
                _ => break,
            }
        }
        Ok(Command::StartEffect {
            selection,
            effect,
            rate,
            size,
            groups,
            blocks,
            wings,
        })
    }

    fn parse_delete(&mut self) -> Result<Command, ParseError> {
        self.next();
        if matches!(
            self.peek_kind(),
            Some(TokenKind::Ip | TokenKind::Fp | TokenKind::Cp | TokenKind::Bp | TokenKind::Preset)
        ) {
            let category = self.parse_palette_category()?;
            let (number, _) = self.expect_number("palette number")?;
            return Ok(Command::DeletePalette { category, number });
        }
        let sequence = self.parse_optional_sequence_ref()?;
        if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
            self.next();
        }
        let (cue, _) = self.expect_number("cue number")?;
        if matches!(self.peek_kind(), Some(TokenKind::Part)) {
            self.next();
            let part = self.expect_u16("part number")?;
            return Ok(Command::DeleteCuePart {
                sequence,
                cue,
                part,
            });
        }
        Ok(Command::DeleteCue { sequence, cue })
    }

    fn parse_block(&mut self, blocked: bool) -> Result<Command, ParseError> {
        self.next();
        let sequence = self.parse_optional_sequence_ref()?;
        if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
            self.next();
        }
        let (cue, _) = self.expect_number("cue number")?;
        Ok(Command::BlockCue {
            sequence,
            cue,
            blocked,
        })
    }

    fn parse_verb_label(&mut self) -> Result<Command, ParseError> {
        self.next();
        let target = match self.peek_kind() {
            Some(TokenKind::Group) => {
                self.next();
                LabelTargetKind::Group(self.expect_u32("group number")?)
            }
            Some(TokenKind::Sequence) => {
                self.next();
                let seq = self.expect_u32("sequence number")?;
                if matches!(self.peek_kind(), Some(TokenKind::Cue)) {
                    self.next();
                    let (cue, _) = self.expect_number("cue number")?;
                    LabelTargetKind::Cue {
                        sequence: Some(seq),
                        cue,
                    }
                } else {
                    LabelTargetKind::Sequence(seq)
                }
            }
            Some(TokenKind::Cue) => {
                self.next();
                let (cue, _) = self.expect_number("cue number")?;
                LabelTargetKind::Cue {
                    sequence: None,
                    cue,
                }
            }
            Some(tok) => {
                return Err(ParseError::UnexpectedToken {
                    expected: "CUE, SEQUENCE, or GROUP".into(),
                    found: format!("{tok:?}"),
                    pos: self.peek().map_or(0, |t| t.start),
                });
            }
            None => {
                return Err(ParseError::UnexpectedEnd {
                    expected: "label target".into(),
                });
            }
        };
        let text = self.expect_string("label text")?;
        Ok(Command::LabelTarget { target, text })
    }

    fn parse_cue_noun_command(&mut self) -> Result<Command, ParseError> {
        self.next();
        let (cue, _) = self.expect_number("cue number")?;
        match self.peek_kind() {
            Some(TokenKind::Label) => {
                self.next();
                let text = self.expect_string("cue label")?;
                Ok(Command::LabelTarget {
                    target: LabelTargetKind::Cue {
                        sequence: None,
                        cue,
                    },
                    text,
                })
            }
            Some(TokenKind::Block) => {
                self.next();
                Ok(Command::BlockCue {
                    sequence: None,
                    cue,
                    blocked: true,
                })
            }
            Some(TokenKind::Unblock) => {
                self.next();
                Ok(Command::BlockCue {
                    sequence: None,
                    cue,
                    blocked: false,
                })
            }
            Some(TokenKind::Copy) => {
                self.next();
                self.expect_to()?;
                let (to, _) = self.expect_number("target cue number")?;
                Ok(Command::CopyCue { from: cue, to })
            }
            Some(TokenKind::Move) => {
                self.next();
                self.expect_to()?;
                let (to, _) = self.expect_number("target cue number")?;
                Ok(Command::MoveCue { from: cue, to })
            }
            Some(tok) => Err(ParseError::UnexpectedToken {
                expected: "LABEL, BLOCK, or UNBLOCK".into(),
                found: format!("{tok:?}"),
                pos: self.peek().map_or(0, |t| t.start),
            }),
            None => Err(ParseError::UnexpectedEnd {
                expected: "cue action".into(),
            }),
        }
    }

    fn parse_sequence_noun_command(&mut self) -> Result<Command, ParseError> {
        self.next();
        let seq = self.expect_u32("sequence number")?;
        match self.peek_kind() {
            Some(TokenKind::Label) => {
                self.next();
                let text = self.expect_string("sequence label")?;
                Ok(Command::LabelTarget {
                    target: LabelTargetKind::Sequence(seq),
                    text,
                })
            }
            Some(TokenKind::Cue) => {
                self.next();
                let (cue, _) = self.expect_number("cue number")?;
                if matches!(self.peek_kind(), Some(TokenKind::Label)) {
                    self.next();
                    let text = self.expect_string("cue label")?;
                    Ok(Command::LabelTarget {
                        target: LabelTargetKind::Cue {
                            sequence: Some(seq),
                            cue,
                        },
                        text,
                    })
                } else {
                    Err(ParseError::UnexpectedToken {
                        expected: "LABEL".into(),
                        found: format!("{:?}", self.peek_kind()),
                        pos: self.peek().map_or(0, |t| t.start),
                    })
                }
            }
            Some(tok) => Err(ParseError::UnexpectedToken {
                expected: "LABEL or CUE".into(),
                found: format!("{tok:?}"),
                pos: self.peek().map_or(0, |t| t.start),
            }),
            None => Err(ParseError::UnexpectedEnd {
                expected: "sequence action".into(),
            }),
        }
    }

    fn parse_selection_prefixed(&mut self) -> Result<Command, ParseError> {
        // Handle `GROUP <n> LABEL "..."` / `COPY TO` / `MOVE TO` before general selection parsing.
        if matches!(self.peek_kind(), Some(TokenKind::Group))
            && matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(TokenKind::Number(_))
            )
        {
            match self.tokens.get(self.pos + 2).map(|t| &t.kind) {
                Some(TokenKind::Label) => {
                    self.next();
                    let group = self.expect_u32("group number")?;
                    self.next();
                    let text = self.expect_string("group label")?;
                    return Ok(Command::LabelTarget {
                        target: LabelTargetKind::Group(group),
                        text,
                    });
                }
                Some(TokenKind::Copy) => {
                    self.next();
                    let from = self.expect_u32("source group")?;
                    self.next();
                    self.expect_to()?;
                    let to = self.expect_u32("target group")?;
                    return Ok(Command::CopyGroup { from, to });
                }
                Some(TokenKind::Move) => {
                    self.next();
                    let from = self.expect_u32("source group")?;
                    self.next();
                    self.expect_to()?;
                    let to = self.expect_u32("target group")?;
                    return Ok(Command::MoveGroup { from, to });
                }
                _ => {}
            }
        }

        let selection = self.parse_selection_expr()?;
        match self.peek_kind() {
            None => Ok(Command::Select(selection)),
            Some(TokenKind::At) => {
                self.next();
                let level = self.parse_level_spec()?;
                Ok(Command::SetLevel {
                    selection: Some(selection),
                    level,
                })
            }
            Some(TokenKind::Full) => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Full)) {
                    self.next();
                    Ok(Command::FullFull {
                        selection: Some(selection),
                    })
                } else {
                    Ok(Command::SetLevel {
                        selection: Some(selection),
                        level: LevelSpec::Full,
                    })
                }
            }
            Some(TokenKind::Out) => {
                self.next();
                if matches!(self.peek_kind(), Some(TokenKind::Out)) {
                    self.next();
                    Ok(Command::OutOut {
                        selection: Some(selection),
                    })
                } else {
                    Ok(Command::SetLevel {
                        selection: Some(selection),
                        level: LevelSpec::Out,
                    })
                }
            }
            Some(
                TokenKind::Ip | TokenKind::Fp | TokenKind::Cp | TokenKind::Bp | TokenKind::Preset,
            ) => {
                let category = self.parse_palette_category()?;
                let (number, _) = self.expect_number("palette number")?;
                Ok(Command::RecallPalette {
                    selection: Some(selection),
                    category,
                    number,
                })
            }
            Some(TokenKind::Curve) => {
                self.next();
                let curve_id = self.expect_u32("curve id")?;
                Ok(Command::AssignCurve {
                    selection: Some(selection),
                    curve_id,
                })
            }
            Some(TokenKind::Park) => {
                self.next();
                let level = self.parse_optional_park_level()?;
                Ok(Command::Park {
                    selection: Some(selection),
                    level,
                })
            }
            Some(TokenKind::Unpark) => {
                self.next();
                Ok(Command::Unpark {
                    selection: Some(selection),
                })
            }
            Some(TokenKind::Sneak) => {
                self.next();
                let time = self.parse_optional_time()?;
                Ok(Command::Sneak {
                    selection: Some(selection),
                    time,
                })
            }
            Some(TokenKind::Patch) => {
                let channel = single_channel_from_selection(&selection).ok_or_else(|| {
                    ParseError::InvalidValue {
                        message: "PATCH requires a single channel number".into(),
                        pos: self.peek().map_or(0, |t| t.start),
                    }
                })?;
                self.next();
                let first = self.expect_u16("universe or DMX address")?;
                let (universe, address) = if matches!(self.peek_kind(), Some(TokenKind::Slash)) {
                    self.next();
                    let addr = self.expect_u16("DMX address")?;
                    (first, addr)
                } else {
                    (1, first)
                };
                Ok(Command::Patch {
                    channel,
                    universe,
                    address,
                })
            }
            Some(TokenKind::Unpatch) => {
                let channel = single_channel_from_selection(&selection).ok_or_else(|| {
                    ParseError::InvalidValue {
                        message: "UNPATCH requires a single channel number".into(),
                        pos: self.peek().map_or(0, |t| t.start),
                    }
                })?;
                self.next();
                Ok(Command::Unpatch { channel })
            }
            Some(TokenKind::Effect) => {
                self.next();
                let effect = self.expect_u32("effect number")?;
                self.parse_effect_modifiers(Some(selection), effect)
            }
            Some(kind) if is_attr_token(kind) => {
                let attr = self.parse_attr_name()?;
                let (raw, _) = self.expect_number("attribute value")?;
                Ok(Command::SetAttribute {
                    selection: Some(selection),
                    attr,
                    value: normalize_attr_value(raw),
                })
            }
            Some(tok) => Err(ParseError::UnexpectedToken {
                expected: "AT, FULL, OUT, PARK, SNEAK, PATCH, or attribute".into(),
                found: format!("{tok:?}"),
                pos: self.peek().map_or(0, |t| t.start),
            }),
        }
    }

    fn parse_selection_expr(&mut self) -> Result<SelectionExpr, ParseError> {
        if matches!(self.peek_kind(), Some(TokenKind::Channel)) {
            self.next();
        }
        let first = self.parse_selection_term()?;
        let mut ops = vec![SelectionOp::Add(first)];

        loop {
            match self.peek_kind() {
                Some(TokenKind::Plus) => {
                    self.next();
                    ops.push(SelectionOp::Add(self.parse_selection_term()?));
                }
                Some(TokenKind::Minus) => {
                    self.next();
                    ops.push(SelectionOp::Subtract(self.parse_selection_term()?));
                }
                _ => break,
            }
        }

        let filter = match self.peek_kind() {
            Some(TokenKind::Odd) => {
                self.next();
                Some(SelectionFilter::Odd)
            }
            Some(TokenKind::Even) => {
                self.next();
                Some(SelectionFilter::Even)
            }
            _ => None,
        };

        Ok(SelectionExpr { ops, filter })
    }

    fn parse_selection_term(&mut self) -> Result<SelectionTerm, ParseError> {
        match self.peek_kind() {
            Some(TokenKind::All) => {
                self.next();
                Ok(SelectionTerm::All)
            }
            Some(TokenKind::Group) => {
                self.next();
                Ok(SelectionTerm::Group(self.expect_u32("group number")?))
            }
            Some(TokenKind::Number(_)) => {
                let start = self.expect_u32("channel number")?;
                if matches!(self.peek_kind(), Some(TokenKind::Thru)) {
                    self.next();
                    let end = self.expect_u32("end channel number")?;
                    Ok(SelectionTerm::Range(start, end))
                } else {
                    Ok(SelectionTerm::Single(start))
                }
            }
            Some(tok) => Err(ParseError::UnexpectedToken {
                expected: "channel number, GROUP, or ALL".into(),
                found: format!("{tok:?}"),
                pos: self.peek().map_or(0, |t| t.start),
            }),
            None => Err(ParseError::UnexpectedEnd {
                expected: "selection term".into(),
            }),
        }
    }

    fn parse_level_spec(&mut self) -> Result<LevelSpec, ParseError> {
        match self.peek_kind() {
            Some(TokenKind::Full) => {
                self.next();
                Ok(LevelSpec::Full)
            }
            Some(TokenKind::Out) => {
                self.next();
                Ok(LevelSpec::Out)
            }
            Some(TokenKind::Plus) => {
                self.next();
                let (val, _) = self.expect_number("level delta")?;
                Ok(LevelSpec::Plus(val as f32))
            }
            Some(TokenKind::Minus) => {
                self.next();
                let (val, _) = self.expect_number("level delta")?;
                Ok(LevelSpec::Minus(val as f32))
            }
            Some(TokenKind::Number(_)) => {
                let (val, _) = self.expect_number("level percentage")?;
                Ok(LevelSpec::Percent(val as f32))
            }
            Some(tok) => Err(ParseError::UnexpectedToken {
                expected: "level percentage, FULL, or OUT".into(),
                found: format!("{tok:?}"),
                pos: self.peek().map_or(0, |t| t.start),
            }),
            None => Err(ParseError::UnexpectedEnd {
                expected: "level specification".into(),
            }),
        }
    }

    fn parse_optional_park_level(&mut self) -> Result<Option<LevelSpec>, ParseError> {
        match self.peek_kind() {
            Some(TokenKind::At) => {
                self.next();
                Ok(Some(self.parse_level_spec()?))
            }
            Some(TokenKind::Full) => {
                self.next();
                Ok(Some(LevelSpec::Full))
            }
            Some(TokenKind::Out) => {
                self.next();
                Ok(Some(LevelSpec::Out))
            }
            _ => Ok(None),
        }
    }

    fn parse_attr_name(&mut self) -> Result<String, ParseError> {
        let Some(tok) = self.next() else {
            return Err(ParseError::UnexpectedEnd {
                expected: "attribute name".into(),
            });
        };
        let name = match &tok.kind {
            TokenKind::Pan => "pan",
            TokenKind::Tilt => "tilt",
            TokenKind::Color => "color",
            TokenKind::Zoom => "zoom",
            TokenKind::Focus => "focus",
            TokenKind::Iris => "iris",
            TokenKind::Strobe => "strobe",
            TokenKind::Gobo => "gobo",
            TokenKind::Cct => "cct",
            TokenKind::Prism => "prism",
            TokenKind::ColorWheel => "color_wheel",
            TokenKind::GoboWheel => "gobo_wheel",
            _ => {
                return Err(ParseError::UnexpectedToken {
                    expected: "attribute name".into(),
                    found: format!("{:?}", tok.kind),
                    pos: tok.start,
                });
            }
        };
        Ok(name.to_string())
    }
}

fn is_attr_token(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Pan
            | TokenKind::Tilt
            | TokenKind::Color
            | TokenKind::Zoom
            | TokenKind::Focus
            | TokenKind::Iris
            | TokenKind::Strobe
            | TokenKind::Gobo
            | TokenKind::Cct
            | TokenKind::Prism
            | TokenKind::ColorWheel
            | TokenKind::GoboWheel
    )
}

fn normalize_attr_value(raw: f64) -> f32 {
    let val = if raw > 1.0 { raw / 100.0 } else { raw };
    (val as f32).clamp(0.0, 1.0)
}

fn single_channel_from_selection(sel: &SelectionExpr) -> Option<u32> {
    if sel.filter.is_none()
        && sel.ops.len() == 1
        && let SelectionOp::Add(SelectionTerm::Single(ch)) = sel.ops[0]
    {
        return Some(ch);
    }
    None
}

/// Compute the set of [`ExpectedTokenKind`]s valid as the next token for `input`.
///
/// This function is the single source of truth shared by CLI autocompletion and
/// Virtual Console button sensitivity.
pub fn expected_tokens_for_input(input: &str) -> BTreeSet<ExpectedTokenKind> {
    use ExpectedTokenKind as E;

    let trimmed = input.trim_start();
    if trimmed.is_empty() {
        return BTreeSet::from([
            E::Number,
            E::Channel,
            E::Address,
            E::Group,
            E::Cue,
            E::Sequence,
            E::Independent,
            E::Sub,
            E::Effect,
            E::Curve,
            E::Ip,
            E::Fp,
            E::Cp,
            E::Bp,
            E::Preset,
            E::Palette,
            E::Record,
            E::Update,
            E::Goto,
            E::Delete,
            E::Sneak,
            E::Park,
            E::Unpark,
            E::Patch,
            E::Check,
            E::Block,
            E::Unblock,
            E::Assert,
            E::Release,
            E::Stop,
            E::Label,
            E::Highlight,
            E::RemDim,
            E::Mib,
            E::Live,
            E::Blind,
            E::Copy,
            E::Move,
            E::Full,
            E::Out,
            E::All,
            E::Odd,
            E::Even,
            E::Last,
            E::Next,
            E::Invert,
            E::Home,
            E::Locate,
            E::Clear,
        ]);
    }

    let trailing_ws = input.ends_with(char::is_whitespace);
    let tokens: Vec<Token> = match tokenize(trimmed) {
        Ok(toks) => {
            if !trailing_ws && matches!(toks.last().map(|t| &t.kind), Some(TokenKind::Ident(_))) {
                toks[..toks.len().saturating_sub(1)].to_vec()
            } else {
                toks
            }
        }
        Err(_) => {
            let prefix = trimmed
                .rsplit_once(char::is_whitespace)
                .map_or("", |(p, _)| p);
            tokenize(prefix).unwrap_or_default()
        }
    };

    if tokens.is_empty() {
        return expected_tokens_for_input("");
    }

    let last_kind = &tokens[tokens.len() - 1].kind;
    let prev_kind = tokens.len().checked_sub(2).map(|i| &tokens[i].kind);

    match last_kind {
        TokenKind::At => BTreeSet::from([
            E::Number,
            E::Full,
            E::Out,
            E::Ip,
            E::Fp,
            E::Cp,
            E::Bp,
            E::Preset,
            E::Palette,
            E::Intensity,
            E::Position,
            E::Focus,
            E::Color,
            E::Beam,
            E::Home,
            E::Locate,
            E::Clear,
        ]),
        TokenKind::Channel
        | TokenKind::Address
        | TokenKind::Group
        | TokenKind::Thru
        | TokenKind::Plus
        | TokenKind::Minus
        | TokenKind::Slash
        | TokenKind::Part
        | TokenKind::Sequence
        | TokenKind::Independent
        | TokenKind::Sub
        | TokenKind::Curve
        | TokenKind::Ip
        | TokenKind::Fp
        | TokenKind::Cp
        | TokenKind::Bp
        | TokenKind::Preset
        | TokenKind::Palette
        | TokenKind::Goto
        | TokenKind::Time
        | TokenKind::Delay
        | TokenKind::Wait
        | TokenKind::Follow
        | TokenKind::Link => BTreeSet::from([E::Number, E::Clear]),
        TokenKind::Cue => BTreeSet::from([
            E::Number,
            E::Time,
            E::Delay,
            E::Wait,
            E::Follow,
            E::Link,
            E::Part,
            E::Label,
            E::Clear,
        ]),
        TokenKind::Park | TokenKind::Unpark | TokenKind::Check => {
            BTreeSet::from([E::Number, E::All, E::Clear])
        }
        TokenKind::Record | TokenKind::Update | TokenKind::Delete => BTreeSet::from([
            E::Cue,
            E::Group,
            E::Sub,
            E::Effect,
            E::Curve,
            E::Ip,
            E::Fp,
            E::Cp,
            E::Bp,
            E::Preset,
            E::Palette,
            E::Part,
            E::CueOnly,
            E::Number,
            E::Clear,
        ]),
        TokenKind::Release => BTreeSet::from([E::Effect, E::Sequence, E::Cue, E::Number, E::Clear]),
        TokenKind::Effect => BTreeSet::from([E::Number, E::Clear]),
        TokenKind::Sneak => BTreeSet::from([E::Time, E::Number, E::Clear]),
        TokenKind::Blind => {
            BTreeSet::from([E::Cue, E::Ip, E::Fp, E::Cp, E::Bp, E::Preset, E::Clear])
        }
        TokenKind::Number(_) if matches!(prev_kind, Some(TokenKind::Cue)) => BTreeSet::from([
            E::Number,
            E::Plus,
            E::Minus,
            E::Thru,
            E::Slash,
            E::Time,
            E::Delay,
            E::Wait,
            E::Follow,
            E::Link,
            E::Part,
            E::Label,
            E::Block,
            E::Unblock,
            E::Assert,
            E::Release,
            E::CueOnly,
            E::Mib,
            E::Curve,
            E::Delete,
            E::Copy,
            E::Move,
            E::Clear,
        ]),
        _ => BTreeSet::from([
            E::Number,
            E::Thru,
            E::Plus,
            E::Minus,
            E::Slash,
            E::At,
            E::Full,
            E::Out,
            E::Sneak,
            E::Park,
            E::Unpark,
            E::Patch,
            E::Record,
            E::Update,
            E::Copy,
            E::Move,
            E::Curve,
            E::Effect,
            E::Ip,
            E::Fp,
            E::Cp,
            E::Bp,
            E::Preset,
            E::Palette,
            E::Intensity,
            E::Position,
            E::Focus,
            E::Color,
            E::Beam,
            E::Odd,
            E::Even,
            E::Invert,
            E::Home,
            E::Locate,
            E::Label,
            E::Time,
            E::Delay,
            E::Wait,
            E::Follow,
            E::Link,
            E::Part,
            E::CueOnly,
            E::Mib,
            E::Block,
            E::Unblock,
            E::Assert,
            E::Release,
            E::Highlight,
            E::RemDim,
            E::Clear,
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_selection_levels_and_attributes() {
        assert_eq!(
            parse_command("1 THRU 5 - 3 ODD @ 75").expect("parse"),
            Command::SetLevel {
                selection: Some(SelectionExpr {
                    ops: vec![
                        SelectionOp::Add(SelectionTerm::Range(1, 5)),
                        SelectionOp::Subtract(SelectionTerm::Single(3)),
                    ],
                    filter: Some(SelectionFilter::Odd),
                }),
                level: LevelSpec::Percent(75.0),
            }
        );

        assert_eq!(
            parse_command("AT FULL").expect("parse"),
            Command::SetLevel {
                selection: None,
                level: LevelSpec::Full,
            }
        );

        assert_eq!(
            parse_command("10 PAN 50").expect("parse"),
            Command::SetAttribute {
                selection: Some(SelectionExpr {
                    ops: vec![SelectionOp::Add(SelectionTerm::Single(10))],
                    filter: None,
                }),
                attr: "pan".into(),
                value: 0.5,
            }
        );
    }

    #[test]
    fn parses_cues_groups_labels_playback_and_patch() {
        assert_eq!(
            parse_command("RECORD CUE 1.5 TIME 3 / 5 LABEL Intro").expect("parse"),
            Command::RecordCue {
                sequence: None,
                cue: 1.5,
                part: None,
                time_in: Some(3.0),
                time_out: Some(5.0),
                delay_in: None,
                follow: None,
                wait: None,
                link: None,
                cue_only: false,
                label: Some("Intro".into()),
            }
        );

        assert_eq!(
            parse_command("GROUP 2 LABEL Front Wash").expect("parse"),
            Command::LabelTarget {
                target: LabelTargetKind::Group(2),
                text: "Front Wash".into(),
            }
        );

        assert_eq!(
            parse_command("GOTO CUE 2.5").expect("parse"),
            Command::Goto {
                sequence: None,
                cue: 2.5,
            }
        );

        assert_eq!(
            parse_command("1 PATCH 2 / 15").expect("parse"),
            Command::Patch {
                channel: 1,
                universe: 2,
                address: 15,
            }
        );
    }

    #[test]
    fn expected_tokens_single_source_of_truth_matches_eos_grammar() {
        let empty = expected_tokens_for_input("");
        assert!(empty.contains(&ExpectedTokenKind::Number));
        assert!(empty.contains(&ExpectedTokenKind::Cue));
        assert!(empty.contains(&ExpectedTokenKind::Record));
        assert!(empty.contains(&ExpectedTokenKind::Stop));
        assert!(!empty.contains(&ExpectedTokenKind::Thru));
        assert!(!empty.contains(&ExpectedTokenKind::At));

        let sel = expected_tokens_for_input("1 THRU 4");
        assert!(sel.contains(&ExpectedTokenKind::At));
        assert!(sel.contains(&ExpectedTokenKind::Thru));
        assert!(sel.contains(&ExpectedTokenKind::Full));
        assert!(sel.contains(&ExpectedTokenKind::Out));
        assert!(sel.contains(&ExpectedTokenKind::Record));

        let after_at = expected_tokens_for_input("1 @");
        assert!(after_at.contains(&ExpectedTokenKind::Number));
        assert!(after_at.contains(&ExpectedTokenKind::Full));
        assert!(after_at.contains(&ExpectedTokenKind::Out));
        assert!(!after_at.contains(&ExpectedTokenKind::Thru));

        let after_cue = expected_tokens_for_input("CUE 1 ");
        assert!(after_cue.contains(&ExpectedTokenKind::Time));
        assert!(after_cue.contains(&ExpectedTokenKind::Delay));
        assert!(after_cue.contains(&ExpectedTokenKind::Follow));
        assert!(after_cue.contains(&ExpectedTokenKind::Wait));
        assert!(after_cue.contains(&ExpectedTokenKind::Block));

        let after_rec = expected_tokens_for_input("RECORD ");
        assert!(after_rec.contains(&ExpectedTokenKind::Cue));
        assert!(after_rec.contains(&ExpectedTokenKind::Group));
        assert!(after_rec.contains(&ExpectedTokenKind::CueOnly));

        let after_stop = expected_tokens_for_input("STOP ");
        assert!(after_stop.contains(&ExpectedTokenKind::Effect));
        assert!(after_stop.contains(&ExpectedTokenKind::Sequence));
    }
}
