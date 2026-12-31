//! Syntax highlighting spans for the Eos-style command line.

use crate::commandline::lexer::tokenize;
use crate::commandline::tokens::TokenKind;

/// Semantic highlight category for a command-line token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HighlightKind {
    Verb,
    Target,
    Number,
    Modifier,
    Operator,
    Text,
    Error,
}

/// Byte span and highlight category within a command input string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: HighlightKind,
}

/// Classify tokens in `input` into [`HighlightSpan`]s for UI syntax coloring.
pub fn highlight_command(input: &str) -> Vec<HighlightSpan> {
    let Ok(tokens) = tokenize(input) else {
        if input.is_empty() {
            return Vec::new();
        }
        return vec![HighlightSpan {
            start: 0,
            end: input.len(),
            kind: HighlightKind::Error,
        }];
    };

    tokens
        .into_iter()
        .map(|tok| {
            let kind = match tok.kind {
                TokenKind::Number(_) | TokenKind::HexColor(_) => HighlightKind::Number,
                TokenKind::StringLit(_) => HighlightKind::Text,
                TokenKind::Plus | TokenKind::Minus | TokenKind::Slash | TokenKind::At => {
                    HighlightKind::Operator
                }
                TokenKind::Record
                | TokenKind::Update
                | TokenKind::Delete
                | TokenKind::Label
                | TokenKind::Go
                | TokenKind::Back
                | TokenKind::Pause
                | TokenKind::Goto
                | TokenKind::Release
                | TokenKind::Sneak
                | TokenKind::Park
                | TokenKind::Unpark
                | TokenKind::Patch
                | TokenKind::Unpatch
                | TokenKind::Clear
                | TokenKind::Live
                | TokenKind::Blind
                | TokenKind::Check
                | TokenKind::Highlight
                | TokenKind::RemDim
                | TokenKind::Next
                | TokenKind::Last
                | TokenKind::Copy
                | TokenKind::Move => HighlightKind::Verb,
                TokenKind::Channel
                | TokenKind::Address
                | TokenKind::Group
                | TokenKind::Cue
                | TokenKind::Sequence
                | TokenKind::Effect
                | TokenKind::Palette
                | TokenKind::Preset
                | TokenKind::Ip
                | TokenKind::Fp
                | TokenKind::Cp
                | TokenKind::Bp
                | TokenKind::Part
                | TokenKind::Sub
                | TokenKind::Curve
                | TokenKind::Independent => HighlightKind::Target,
                TokenKind::Ident(_) => HighlightKind::Error,
                _ => HighlightKind::Modifier,
            };
            HighlightSpan {
                start: tok.start,
                end: tok.end,
                kind,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_eos_command_tokens() {
        let spans = highlight_command("1 THRU 4 AT 75");
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[0].kind, HighlightKind::Number);
        assert_eq!(spans[1].kind, HighlightKind::Modifier);
        assert_eq!(spans[2].kind, HighlightKind::Number);
        assert_eq!(spans[3].kind, HighlightKind::Operator);
        assert_eq!(spans[4].kind, HighlightKind::Number);
    }
}
