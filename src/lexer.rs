//! The `logos` line tokenizer (`lexer-rework`): labels every byte range of a
//! logical line so diagnostics can span the offending token instead of the
//! whole line, and so term splitting has offsets to work with.
//!
//! The grammar mirrors the oracle's scanner: identifiers are the `LabelChar`
//! alphabet, dotted words open with `.` (dot commands and clpru names),
//! numbers carry the documented radix forms, and anything unmatched becomes
//! an [`TokenKind::Other`] run — the tokenizer never rejects, it only labels.
//! Byte ranges are relative to the start of the line.

#![forbid(unsafe_code)]

use logos::Logos;

/// One classified byte range of a logical line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The token kind, or `None` for an unmatched byte run.
    pub kind: Option<TokenKind>,
    /// The byte range within the line.
    pub range: std::ops::Range<u32>,
}

/// The token kinds of the pasm/clpru line grammar.
#[expect(
    clippy::exhaustive_enums,
    reason = "the token set is closed: logos errors surface as kind-less tokens"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Logos)]
pub enum TokenKind {
    /// Whitespace: a separator between tokens, never part of a term except
    /// inside the first-term `.` quirk, which the splitter handles.
    #[regex(r"[ \t]+")]
    Whitespace,

    /// A comma: the parameter separator.
    #[regex(",")]
    Comma,

    /// A colon: ends a label.
    #[regex(":")]
    Colon,

    /// An identifier: `LabelChar` runs (`[A-Za-z_][A-Za-z0-9_]*`).
    #[regex("[A-Za-z_][A-Za-z0-9_]*")]
    Identifier,

    /// A dotted word: dot commands (`.origin`), clpru names (`.set`), and the
    /// leading-dot forms.
    #[regex(r"\.[A-Za-z0-9_]+")]
    Dotted,

    /// A number: decimal, `0x` hex, `0b` binary, or a leading-zero octal.
    #[regex(r"([0-9]|0[xX][0-9a-fA-F]+|0[bB][01]+)[0-9a-fA-F]*")]
    Number,

    /// A register-and-field form: `r5`, `R31.W2`, `r1.b0.t1`.
    #[regex(r"(?i)r[0-9]+(\.[wWbBtT][0-9])*")]
    Register,

    /// `&` — the register-address / pointer prefix.
    #[regex(r"&")]
    Ampersand,

    /// `#` — the immediate prefix.
    #[regex(r"#")]
    Hash,

    /// `*` — the pointer-deref prefix.
    #[regex(r"\*")]
    Star,

    /// An operator or punctuation run: `+ - / % ~ ( ) < > | ^ ! ?` and the
    /// two-char shifts.
    #[regex(r"[+\-/%~<>\|^!\?]+")]
    Operator,

    /// A paren.
    #[regex(r"[()]")]
    Paren,

    /// A quoted string run (quotes included; escapes are upstream).
    #[regex(r#""[^"\u{0}]*""#)]
    String,
}

/// Tokenizes `line` into classified byte ranges, in order. Never fails:
/// unmatched bytes come back as [`TokenKind::Other`].
#[must_use]
pub fn tokenize(line: &str) -> Vec<Token> {
    let mut lexer = TokenKind::lexer(line);
    let mut tokens = Vec::new();
    while let Some(outcome) = lexer.next() {
        let span = lexer.span();
        // Unrecognized bytes come back as `Err`, advanced by one: they become
        // kind-less single-byte tokens so nothing is lost from the line.
        tokens.push(Token {
            kind: outcome.ok(),
            range: span.start as u32..span.end as u32,
        });
    }
    tokens
}

/// The byte range of the trimmed content of `line`: leading whitespace
/// dropped, trailing whitespace dropped.
#[must_use]
pub fn trimmed_range(line: &[u8]) -> (u32, u32) {
    let start = line
        .iter()
        .position(|b| *b != b' ' && *b != b'\t')
        .unwrap_or(line.len());
    let end = line
        .len()
        .saturating_sub(
            line.iter()
                .rev()
                .take_while(|b| **b == b' ' || **b == b'\t')
                .count(),
        )
        .max(start);
    (start as u32, end as u32)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;

    fn kinds(line: &str) -> Vec<Option<TokenKind>> {
        tokenize(line).into_iter().map(|t| t.kind).collect()
    }

    fn text<'a>(line: &'a str, token: &Token) -> &'a str {
        &line[token.range.start as usize..token.range.end as usize]
    }

    #[test]
    fn identifiers_numbers_and_operators_are_classified() {
        let line = "add r1, 0x1234, r2.b0";
        let tokens = tokenize(line);
        let rendered: Vec<&str> = tokens.iter().map(|t| text(line, t)).collect();
        assert_eq!(
            rendered,
            vec!["add", " ", "r1", ",", " ", "0x1234", ",", " ", "r2.b0"]
        );
        assert_eq!(kinds(line)[0], Some(TokenKind::Identifier));
    }

    #[test]
    fn dotted_words_open_the_line() {
        assert_eq!(
            kinds(".origin 8"),
            vec![
                Some(TokenKind::Dotted),
                Some(TokenKind::Whitespace),
                Some(TokenKind::Number)
            ]
        );
    }

    #[test]
    fn registers_carry_field_suffixes_case_insensitively() {
        assert_eq!(kinds("R31.W2"), vec![Some(TokenKind::Register)]);
        assert_eq!(kinds("r1.b0.t1"), vec![Some(TokenKind::Register)]);
    }

    #[test]
    fn pointers_and_immediates_get_their_prefixes() {
        let line = "*&r0 #5";
        let tokens = tokenize(line);
        assert_eq!(
            tokens.iter().map(|t| t.kind).collect::<Vec<_>>(),
            vec![
                Some(TokenKind::Star),
                Some(TokenKind::Ampersand),
                Some(TokenKind::Register),
                Some(TokenKind::Whitespace),
                Some(TokenKind::Hash),
                Some(TokenKind::Number)
            ]
        );
    }

    #[test]
    fn quoted_strings_stay_one_token() {
        let line = r#".sect ".text:main""#;
        let tokens = tokenize(line);
        assert_eq!(text(line, &tokens[2]), r#"".text:main""#);
        assert_eq!(tokens[2].kind, Some(TokenKind::String));
    }

    #[test]
    fn unmatched_bytes_come_back_kindless() {
        let line = "a \u{7} b";
        let tokens = tokenize(line);
        assert!(tokens.iter().any(|t| t.kind.is_none()));
        // Nothing is lost: the byte range still covers the line.
        assert_eq!(tokens.last().unwrap().range.end as usize, line.len());
    }

    #[test]
    fn ranges_are_byte_offsets_into_the_line() {
        let line = "mov r1, r2";
        let tokens = tokenize(line);
        let number = tokens
            .iter()
            .find(|t| t.kind == Some(TokenKind::Identifier))
            .unwrap();
        assert_eq!(number.range, 0..3);
    }

    #[test]
    fn trimmed_range_drops_the_edges() {
        assert_eq!(trimmed_range(b"  hello world  "), (2, 13));
        assert_eq!(trimmed_range(b"   "), (3, 3));
        assert_eq!(trimmed_range(b"x"), (0, 1));
    }
}
