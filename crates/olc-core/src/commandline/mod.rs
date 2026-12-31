//! Eos-style lighting command line lexer, parser, highlighter, completer, and executor.

pub mod completer;
pub mod executor;
pub mod highlighter;
pub mod lexer;
pub mod parser;
pub mod tokens;

pub use completer::{complete_command, complete_command_for_show};
pub use executor::{CommandError, CommandOutcome, execute_command};
pub use highlighter::{HighlightKind, HighlightSpan, highlight_command};
pub use lexer::{LexerError, format_channels_for_commandline, normalize_label_command, tokenize};
pub use parser::{
    Command, LabelTargetKind, LevelSpec, ParseError, SelectionExpr, SelectionFilter, SelectionOp,
    SelectionTerm, expected_tokens_for_input, parse_command, parse_tokens,
};
pub use tokens::{ExpectedTokenKind, Token, TokenKind};
