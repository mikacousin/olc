//! Token definitions for the Eos-style lighting command line.

/// Lexical token kinds supported by the command line parser.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals
    Number(f64),
    HexColor(String),
    StringLit(String),

    // Operators and punctuation
    Plus,
    Minus,
    Slash,
    At,

    // Selection keywords
    Channel,
    Address,
    Thru,
    Group,
    All,
    Odd,
    Even,

    // Intensity keywords
    Intensity,
    Full,
    Out,

    // Palette, preset, and attribute keywords
    Palette,
    Preset,
    Ip,
    Fp,
    Cp,
    Bp,
    Home,
    Locate,
    Pan,
    Tilt,
    Color,
    Zoom,
    Focus,
    Iris,
    Strobe,
    Gobo,
    Cct,
    Prism,
    ColorWheel,
    GoboWheel,

    // Palette mode & effect modifiers
    By,
    Type,
    Selective,
    Universal,
    Rate,
    Size,
    Groups,
    Blocks,
    Wings,

    // Playback, cue, and console keywords
    Record,
    Update,
    Cue,
    Sequence,
    Time,
    Delay,
    Goto,
    Go,
    Back,
    Pause,
    Release,
    Assert,
    Block,
    Unblock,
    Delete,
    Sneak,
    Park,
    Unpark,
    Patch,
    Unpatch,
    Effect,
    Label,
    Clear,
    Live,
    Blind,
    Follow,
    Wait,
    Link,
    Part,
    Check,
    Highlight,
    RemDim,
    CueOnly,
    Mib,
    Next,
    Last,
    Only,
    Copy,
    Move,
    To,
    Sub,
    Curve,
    Independent,

    // Unrecognized identifier
    Ident(String),
}

/// Single lexical token with byte span `[start, end)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
}
