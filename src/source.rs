//! Reading source bytes and assembling logical lines: the port of
//! `ReadCharacter` and `GetTextLine` (`pasmpp.c` 502–643).
//!
//! Every observable quirk of the oracle is preserved:
//!
//! - `\r` is invisible: dropped before line tracking, so CRLF files count
//!   correctly.
//! - `CurrentLine` starts at 1 and increments lazily, on the first character
//!   read after a `\n` — so a diagnostic reports the **last** physical line
//!   that contributed to the logical line.
//! - A `0xFF` byte is end of file: `ReadCharacter` returns a signed `char`,
//!   so the byte reads back as −1 and every caller treats that as EOF
//!   (`PARITY-CONTRACT.md`, "Not reproduced").
//! - A bare NUL ends the logical line; the rest of the physical line becomes
//!   the next logical line with the same line number.
//! - Comments: `;` and `//` eat through the newline; `/* … */` spans lines and
//!   joins tokens across itself. Inside `"…"` all comment starts are inert.
//!   There is no escape character. Block comments do not nest.
//! - `\` at the end of a physical line joins the next line; the stored `\` is
//!   removed and the next line's leading whitespace is kept. Inside a comment
//!   the newline is already eaten, so no continuation happens. A `\` as the
//!   last byte of the file is an ordinary last character.
//! - Trailing spaces and tabs are trimmed; internal whitespace is preserved.
//! - Reaching the raw length limit reports `Line too long` and **drops** the
//!   line; reading resumes inside the same line, so a long line yields a
//!   `Dropped` per its remaining characters. A line that ends with an open
//!   quote reports `Open Quotes` and **is** returned.
//! - An unterminated `/*` would loop forever in the oracle; the port reports
//!   `Unterminated comment` on the line where the comment opened and stops
//!   reading (`PARITY-CONTRACT.md`, "Not reproduced").

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor};
use std::path::Path;

use crate::diag::{Diagnostics, Level, Location};
use std::fmt;

/// The raw logical-line limit (`pasmpp.c` 287). Reaching it reports
/// `Line too long` and drops the line. The caller's own 8192/255 limit
/// applies later, when equates are expanded (the preprocessor).
pub const RAW_SOURCE_MAX: usize = 16384;

/// One assembled logical line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalLine {
    /// The line's bytes: comments stripped, continuations joined, leading and
    /// trailing spaces/tabs trimmed, internal whitespace preserved.
    pub text: Vec<u8>,
    /// The last physical line that contributed to it — the number every
    /// diagnostic, listing entry and `.dbg` record reports.
    pub line: u32,
}

/// The result of one `GetTextLine` attempt. The set is closed, like `Level`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the outcome set is fixed by the oracle and must stay closed"
)]
pub enum GetLine {
    /// A logical line was assembled.
    Line(LogicalLine),
    /// The line was reported (`Line too long`) and dropped; reading resumes
    /// inside the same line, so the same line can be dropped again.
    Dropped,
    /// End of input (the `0xFF`-as-EOF rule included).
    Eof,
}

/// Which stream of bytes the reader has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Reading,
    Eof,
}

/// The outcome of one pass through the `GetTextLine` main loop.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Inner {
    /// `Line too long` was reported: the oracle's `GetTextLine` returned 0 and
    /// `GetSourceLine` returned −1 immediately — the rest of the physical line
    /// is abandoned.
    TooLong,
    /// The loop ended normally on `stream`.
    Done(Stream, LogicalLine),
}

/// A source file: the byte reader behind `ReadCharacter`. Reading is lazy —
/// the file variant pulls through a `BufReader` instead of buffering the
/// whole input (`diagnostics-rework`, task 5.1).
pub struct SourceReader {
    /// The basename as diagnostics report it.
    basename: String,
    input: Box<dyn BufRead>,
    /// The next byte, if it has been pulled but not consumed.
    pending: Option<u8>,
    current_line: u32,
    /// The previously returned byte; `0` until the first read. The lazy line
    /// increment fires when this is `\n`.
    last_char: u8,
    /// Set once a read hits end of input (a `0xFF` byte included).
    eof_hit: bool,
}

impl fmt::Debug for SourceReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceReader")
            .field("basename", &self.basename)
            .field("current_line", &self.current_line)
            .field("eof_hit", &self.eof_hit)
            .finish_non_exhaustive()
    }
}

impl SourceReader {
    /// A reader over `bytes`, reporting diagnostics under `basename`.
    pub fn new(basename: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            basename: basename.into(),
            input: Box::new(Cursor::new(bytes)),
            pending: None,
            current_line: 1,
            last_char: 0,
            eof_hit: false,
        }
    }

    /// A lazy reader over the file at `path`, reporting diagnostics under
    /// `basename`.
    ///
    /// # Errors
    /// The file cannot be opened.
    pub fn from_path(basename: impl Into<String>, path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self {
            basename: basename.into(),
            input: Box::new(BufReader::new(file)),
            pending: None,
            current_line: 1,
            last_char: 0,
            eof_hit: false,
        })
    }

    /// The basename as diagnostics report it.
    pub fn basename(&self) -> &str {
        &self.basename
    }

    /// `CurrentLine`: the line number the next diagnostic reports.
    pub fn current_line(&self) -> u32 {
        self.current_line
    }

    /// `ReadCharacter`: one byte; `\r` skipped before line tracking; the line
    /// increments lazily after a returned `\n`; `0xFF` reads back as EOF.
    fn read_char(&mut self) -> Option<u8> {
        loop {
            let b = match self.pending.take() {
                Some(pending) => pending,
                None => match self.input.fill_buf() {
                    Ok(buf) if !buf.is_empty() => {
                        let b = buf[0];
                        self.input.consume(1);
                        b
                    }
                    _ => return None,
                },
            };
            if b == 0x0d {
                continue;
            }
            if self.last_char == 0x0a {
                self.current_line += 1;
            }
            self.last_char = b;
            if b == 0xff {
                self.eof_hit = true;
                return None;
            }
            return Some(b);
        }
    }

    fn loc(&self) -> Location {
        Location {
            file: self.basename.clone(),
            line: self.current_line,
        }
    }

    fn loc_at(&self, line: u32) -> Location {
        Location {
            file: self.basename.clone(),
            line,
        }
    }

    /// `GetTextLine`: assembles one logical line.
    ///
    /// `max_len` is the raw limit (`RAW_SOURCE_MAX` from the driver; a macro
    /// body passes its own). Diagnostics are reported against this file's
    /// basename at the line they happen on.
    pub fn get_text_line(&mut self, max_len: usize, pass: u8, diags: &mut Diagnostics) -> GetLine {
        loop {
            match self.get_text_line_inner(max_len, pass, diags) {
                // `Line too long` reported: GetTextLine returned 0, GetSourceLine
                // returned -1, and the rest of the physical line is abandoned
                // (its next character would have been lost in the oracle too).
                Inner::TooLong => return GetLine::Dropped,
                // An empty logical line that did not end at end of input makes
                // the caller read again (`while (!len && !eof)`).
                Inner::Done(Stream::Reading, line) if line.text.is_empty() => {}
                Inner::Done(Stream::Eof, line) if line.text.is_empty() => return GetLine::Eof,
                Inner::Done(_, line) => return GetLine::Line(line),
            }
        }
    }

    // The body mirrors the C control flow of `GetTextLine` (534–643); splitting
    // it would hide the oracle's exact fall-through order.
    #[expect(clippy::too_many_lines, reason = "one-to-one with the C function")]
    fn get_text_line_inner(&mut self, max_len: usize, pass: u8, diags: &mut Diagnostics) -> Inner {
        // Remove leading white space — no EOF check here, matching the oracle:
        // an EOF byte (-1) leaves the loop and breaks the main loop below with
        // an empty line, which the caller reads as end of input.
        let Some(mut c) = self.read_char() else {
            return Inner::Done(Stream::Eof, self.empty_line());
        };
        while c == b' ' || c == 0x09 || c == 0x0a {
            c = match self.read_char() {
                Some(c) => c,
                None => return Inner::Done(Stream::Eof, self.empty_line()),
            };
        }

        let mut out: Vec<u8> = Vec::new();
        let mut comment_flag = false;
        let mut quote_flag = false;
        let mut continue_flag = false;

        let (stream, mut assembled) = loop {
            // Process quotes and comments — in the oracle's exact order.
            if c == b'"' {
                quote_flag = !quote_flag;
            }
            if quote_flag {
                comment_flag = false;
            }

            if (comment_flag && c == b'/') || (!quote_flag && c == b';') {
                // `//` or `;`: eat through the newline (a NUL stops it first,
                // and its remainder becomes the next line).
                if c == b'/' && !out.is_empty() {
                    out.pop();
                }
                let mut stream = Stream::Reading;
                loop {
                    c = if let Some(c) = self.read_char() {
                        c
                    } else {
                        stream = Stream::Eof;
                        break;
                    };
                    if c == 0 || c == 0x0a {
                        break;
                    }
                }
                let line = LogicalLine {
                    text: out,
                    line: self.current_line,
                };
                break (stream, line);
            } else if comment_flag && c == b'*' {
                // `/* … */`: may span lines; tokens join across it. The oracle
                // loops forever at EOF — the port reports and stops instead
                // (`PARITY-CONTRACT.md`, "Not reproduced"), on the line where
                // the comment opened.
                if !out.is_empty() {
                    out.pop();
                }
                let opened_at = self.current_line;
                loop {
                    while let Some(next) = self.read_char() {
                        if next == b'*' {
                            break;
                        }
                    }
                    // EOF inside the comment: the oracle never returns.
                    let Some(closing) = self.read_char() else {
                        diags.report(
                            pass,
                            Level::Error,
                            Some(self.loc_at(opened_at)),
                            "Unterminated comment".to_owned(),
                        );
                        return Inner::Done(Stream::Eof, self.empty_line());
                    };
                    if closing == b'/' {
                        break;
                    }
                }
                // The character after `*/` becomes the next input character.
                c = if let Some(c) = self.read_char() {
                    c
                } else {
                    let line = LogicalLine {
                        text: out,
                        line: self.current_line,
                    };
                    break (Stream::Eof, line);
                };
                comment_flag = false;
                continue;
            } else if continue_flag && c == 0x0a {
                // Line continuation: drop the stored `\` and go on. The next
                // line's leading whitespace is kept by the main loop.
                out.pop();
                continue_flag = false;
                c = if let Some(c) = self.read_char() {
                    c
                } else {
                    let line = LogicalLine {
                        text: out,
                        line: self.current_line,
                    };
                    break (Stream::Eof, line);
                };
                continue;
            }

            comment_flag = c == b'/';

            continue_flag = c == b'\\';

            // If this character terminated the line, break now.
            if c == 0 || c == 0x0a {
                let line = LogicalLine {
                    text: out,
                    line: self.current_line,
                };
                break (Stream::Reading, line);
            }

            // The oracle's dead condition (`!(continueFlag && c=='\n')`) is
            // not replicated: a `\n` never reaches this point.
            if out.len() < max_len.saturating_sub(1) {
                out.push(c);
            } else {
                diags.report(
                    pass,
                    Level::Error,
                    Some(self.loc()),
                    "Line too long".to_owned(),
                );
                return Inner::TooLong;
            }

            c = if let Some(c) = self.read_char() {
                c
            } else {
                let line = LogicalLine {
                    text: out,
                    line: self.current_line,
                };
                break (Stream::Eof, line);
            };
        };

        // The oracle's tail of `GetTextLine`: trim trailing spaces and tabs,
        // then report open quotes (the line stands).
        while matches!(assembled.text.last(), Some(b' ' | 0x09)) {
            assembled.text.pop();
        }
        if quote_flag {
            diags.report(
                pass,
                Level::Error,
                Some(self.loc()),
                "Open Quotes".to_owned(),
            );
        }

        Inner::Done(stream, assembled)
    }

    fn empty_line(&self) -> LogicalLine {
        LogicalLine {
            text: Vec::new(),
            line: self.current_line,
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::type_complexity,
    reason = "test helper tuple is local to this module"
)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use crate::diag::Level;

    /// Runs one source through the reader, returning `(text, line)` pairs and
    /// the collected diagnostics.
    fn lines(bytes: &[u8]) -> (Vec<(String, u32)>, Vec<(Level, String)>) {
        let mut reader = SourceReader::new("t.p", bytes.to_vec());
        let mut diags = Diagnostics::new();
        let mut out = Vec::new();
        loop {
            match reader.get_text_line(RAW_SOURCE_MAX, 1, &mut diags) {
                GetLine::Line(l) => {
                    out.push((String::from_utf8_lossy(&l.text).into_owned(), l.line));
                }
                GetLine::Dropped => {}
                GetLine::Eof => break,
            }
        }
        let diags = diags
            .items()
            .iter()
            .map(|d| (d.level, d.message.clone()))
            .collect();
        (out, diags)
    }

    #[test]
    fn plain_lines() {
        let (lines, _) = lines(b"a\nb\n");
        assert_eq!(lines, [("a".to_owned(), 1), ("b".to_owned(), 2)]);
    }

    #[test]
    fn blank_and_comment_only_lines_vanish() {
        let (lines, _) = lines(b"\n   \n; only a comment\n\t\nreal\n");
        assert_eq!(lines, [("real".to_owned(), 5)]);
    }

    #[test]
    fn comments_are_stripped_in_all_three_forms() {
        let (lines, _) = lines(b"a ; tail\nb // tail\nc /* mid */ d\ne\n");
        assert_eq!(
            lines,
            [
                ("a".to_owned(), 1),
                ("b".to_owned(), 2),
                ("c  d".to_owned(), 3),
                ("e".to_owned(), 4),
            ]
        );
    }

    #[test]
    fn block_comment_joins_tokens_across_itself() {
        let (lines, _) = lines(b"#def/*x*/ine A 1\n");
        assert_eq!(lines, [("#define A 1".to_owned(), 1)]);
    }

    #[test]
    fn quotes_protect_comment_starts() {
        let (lines, _) = lines(b"msg \"; not a comment\"\nmsg2 // \"still open\"\n");
        assert_eq!(
            lines,
            [
                ("msg \"; not a comment\"".to_owned(), 1),
                ("msg2".to_owned(), 2),
            ]
        );
    }

    #[test]
    fn continuation_joins_and_keeps_leading_whitespace() {
        let (lines, _) = lines(b"ldi r0, 1 \\\n   + 2\n");
        assert_eq!(lines, [("ldi r0, 1    + 2".to_owned(), 2)]);
    }

    #[test]
    fn diagnostics_report_the_last_physical_line() {
        let (lines, _) = lines(b"x /* c\nc\nc */ y\n");
        assert_eq!(lines, [("x  y".to_owned(), 3)]);
    }

    #[test]
    fn nul_ends_the_line_and_the_rest_comes_back_same_line() {
        let (lines, _) = lines(b"ldi r0, 1\0 junk\n");
        assert_eq!(lines, [("ldi r0, 1".to_owned(), 1), ("junk".to_owned(), 1)]);
    }

    #[test]
    fn ff_byte_cuts_the_line_but_not_the_file() {
        // `ReadCharacter` returns -1 for the 0xFF byte, which terminates the
        // current logical line; a later `GetTextLine` call keeps reading after
        // it, because `fread` never rewinds. Verified against the oracle
        // contract row: byte 0xFF is end of *that* read.
        let (lines, _) = lines(b"one\ntwo\xFFfive\n");
        assert_eq!(
            lines,
            [
                ("one".to_owned(), 1),
                ("two".to_owned(), 2),
                ("five".to_owned(), 2),
            ]
        );
    }

    #[test]
    fn crlf_counts_correctly() {
        let (lines, _) = lines(b"a\r\nb\r\n");
        assert_eq!(lines, [("a".to_owned(), 1), ("b".to_owned(), 2)]);
    }

    #[test]
    fn open_quotes_reports_and_returns_the_line() {
        let (lines, diags) = lines(b"msg \"oops\n");
        assert_eq!(lines, [("msg \"oops".to_owned(), 1)]);
        assert_eq!(diags, vec![(Level::Error, "Open Quotes".to_owned())]);
    }

    #[test]
    fn trailing_whitespace_is_trimmed_but_not_internal() {
        let (lines, _) = lines(b"  a  b\t \n");
        assert_eq!(lines, [("a  b".to_owned(), 1)]);
    }

    #[test]
    fn raw_limit_drops_and_reading_resumes_inside_the_line() {
        let mut reader = SourceReader::new("t.p", b"aaaa\n".to_vec());
        let mut diags = Diagnostics::new();
        let first = reader.get_text_line(4, 1, &mut diags);
        assert_eq!(first, GetLine::Dropped);
        let reported = &diags.items()[0];
        assert_eq!(reported.message, "Line too long");
        assert_eq!(reported.location.as_ref().unwrap().line, 1);
        // The 4th `a` was sitting in `c` when the error fired, so it is lost
        // in the oracle too; the next call reads `\n`, which the leading-skip
        // eats, and finds end of input.
        let second = reader.get_text_line(4, 1, &mut diags);
        assert_eq!(second, GetLine::Eof);
    }

    #[test]
    fn unterminated_block_comment_reports_on_the_opening_line_and_stops() {
        let mut reader = SourceReader::new("t.p", b"ok\nstart: /* never closed\nmore".to_vec());
        let mut diags = Diagnostics::new();
        let mut seen = Vec::new();
        loop {
            match reader.get_text_line(RAW_SOURCE_MAX, 1, &mut diags) {
                GetLine::Line(l) => seen.push(String::from_utf8_lossy(&l.text).into_owned()),
                GetLine::Dropped => {}
                GetLine::Eof => break,
            }
        }
        assert_eq!(seen, ["ok".to_owned()]);
        let d = &diags.items()[0];
        assert_eq!(d.message, "Unterminated comment");
        assert_eq!(d.level, Level::Error);
        assert_eq!(d.location.as_ref().unwrap().line, 2);
    }
}
