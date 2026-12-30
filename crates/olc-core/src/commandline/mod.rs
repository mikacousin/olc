//! Eos-style lighting command line lexer, parser, and executor.

pub mod executor;
pub mod lexer;
pub mod parser;
pub mod tokens;

pub use executor::{CommandError, CommandOutcome, execute_command};
pub use lexer::{LexerError, format_channels_for_commandline, normalize_label_command, tokenize};
pub use parser::{
    Command, LabelTargetKind, LevelSpec, ParseError, SelectionExpr, SelectionFilter, SelectionOp,
    SelectionTerm, parse_command, parse_tokens,
};
pub use tokens::{Token, TokenKind};
