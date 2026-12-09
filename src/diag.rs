//! Structured diagnostics: the port of pasm's `Report()`.
//!
//! Every diagnostic carries its report level and, when known, the source
//! location. Whether a diagnostic is *printed* depends on the pass it happened
//! in (`porting-notes/pasm-driver.md`, "Diagnostics: Report()"):
//!
//! | pass   | `Warn2`  | `Info`, `Warn1` | `Error`, `Fatal` |
//! | ------ | -------- | --------------- | ---------------- |
//! | 0 or 1 | dropped  | printed         | printed          |
//! | 2      | printed  | dropped         | printed          |
//!
//! Streams: `Fatal`, `Error`, `Warn1`, `Warn2` go to stderr; `Info` goes to
//! stdout. A located diagnostic is exactly one line `file.p:12: Error: msg`;
//! an unlocated one is `Error: msg\n\n` — the blank line is part of the
//! message framing. Counters only ever increase.

#![forbid(unsafe_code)]
use std::collections::HashMap;
use std::fmt::Write as _;

/// The report levels. `Info` is the `Note:` prefix and
/// goes to stdout; everything else goes to stderr. The set is fixed by the
/// reference, which is why it is deliberately exhaustive: a new level is a
/// behaviour change, not a compatible extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// `Note: `, stdout, no counter.
    Info,
    /// `Warning: `, stderr, counted, printed in pass 1 only.
    Warn1,
    /// `Warning: `, stderr, counted, printed in pass 2 only.
    Warn2,
    /// `Error: `, stderr, counted.
    Error,
    /// `Fatal Error: `, stderr, counted, and sets the abort flag.
    Fatal,
    /// A raw stderr line with no prefix and no counter — the driver's
    /// plain `Aborting...` line on stderr.
    Abort,
}

impl Level {
    /// The prefix `Report()` writes after the optional location.
    fn prefix(self) -> &'static str {
        match self {
            Self::Info => "Note: ",
            Self::Warn1 | Self::Warn2 => "Warning: ",
            Self::Error => "Error: ",
            Self::Fatal => "Fatal Error: ",
            Self::Abort => "",
        }
    }

    /// Which stream the level goes to.
    pub fn to_stderr(self) -> bool {
        !matches!(self, Self::Info)
    }

    /// Does the level skip every prefix and framing? (`Aborting...`)
    #[must_use]
    pub const fn is_raw(self) -> bool {
        matches!(self, Self::Abort)
    }

    /// Does `Report()` print this level in `pass`?
    fn printed_in(self, pass: u8) -> bool {
        match self {
            Self::Warn2 => pass == 2,
            Self::Info | Self::Warn1 => pass <= 1,
            Self::Error | Self::Fatal | Self::Abort => true,
        }
    }

    /// Effect on the cumulative counters.
    fn counts(self) -> Option<Counter> {
        match self {
            Self::Info | Self::Abort => None,
            Self::Warn1 | Self::Warn2 => Some(Counter::Warnings),
            Self::Error | Self::Fatal => Some(Counter::Errors),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Counter {
    Errors,
    Warnings,
}

/// Where a diagnostic happened. `file` is the basename as it is reported
/// it; pasm prints `[CommandLine]:0:` for `-D` failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The basename as it is reported.
    pub file: String,
    /// The 1-based physical line (`CurrentLine`).
    pub line: u32,
}

/// One diagnostic, as `Report()` received it.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    /// The report level.
    pub level: Level,
    /// The diagnostic code (`"E012"`, `"W[default_origin]"`); `None` for
    /// the driver-level raw lines.
    pub code: Option<&'static str>,
    /// `Some` for source-level diagnostics; `None` prints the framing with the
    /// trailing blank line.
    pub location: Option<Location>,
    /// The formatted message text.
    pub message: String,
    /// The pass the diagnostic happened in; 0 for driver-level diagnostics
    /// raised before the passes start.
    pub pass: u8,
    /// A raw line with no framing: no location prefix even when one is
    /// present, no trailing blank line. The driver's plain `fprintf`s
    /// (`Aborting...`) set this.
    pub raw: bool,
    /// The token span within the location's line: the renderer underlines
    /// exactly this range (`lexer-rework`). `None` = the whole line.
    pub span: Option<(u32, u32)>,
    /// The under-span explanation: what exactly is wrong at the marked
    /// range. `None` renders the bare carets with the level word.
    pub label: Option<String>,
    /// A follow-up suggestion, rendered as `= help:` after the snippet.
    pub help: Option<String>,
}

impl Diagnostic {
    /// The exact bytes `Report()` would print.
    pub fn rendered(&self) -> String {
        let mut out = String::new();
        if self.raw {
            // Raw lines carry their own formatting: one newline, nothing
            // else.
            out.push_str(&self.message);
            out.push('\n');
            return out;
        }
        if let Some(loc) = &self.location {
            let _ = write!(out, "{}:{}: ", loc.file, loc.line);
        }
        // rustc-style: `error[E014]:` for the error codes. The warning
        // codes are yara-x-style names (`warning[default_origin]:`), but the
        // legacy plain prefix (`Warning: `) stays here: this one-line form
        // feeds the smoke-library API, where warnings keep the reference
        // framing.
        let level_word = self.level.prefix().trim_end_matches(": ");
        match &self.code {
            Some(code) if code.starts_with('E') => {
                let _ = write!(out, "{level_word}[{code}]: ");
            }
            _ => {
                let _ = write!(out, "{}", self.level.prefix());
            }
        }
        out.push_str(&self.message);
        out.push('\n');
        if self.location.is_none() {
            out.push('\n');
        }
        out
    }
}

/// The error count that makes the next source line abort the pass
/// (the file loop checks it each iteration).
pub const ERROR_CAP: u32 = 25;

/// The accumulator behind the passes: keeps every diagnostic, the cumulative
/// `Errors` / `Warnings` counters, and the source lines the diagnostics refer
/// to. `fatal` is not a counter — it is the flag the engine reads to stop.
#[derive(Debug, Default)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
    errors: u32,
    warnings: u32,
    fatal: bool,
    /// The expanded source lines seen so far, keyed by `file:line`; the
    /// renderer looks a diagnostic's snippet up here.
    lines: HashMap<(String, u32), Vec<u8>>,
}

impl Diagnostics {
    /// A fresh accumulator with zero counters.
    pub fn new() -> Self {
        Self::default()
    }

    /// `Report(ps, level, fmt)`: records the diagnostic and updates the
    /// cumulative counters. A level suppressed in this pass is dropped before
    /// it is counted, exactly as the report gate does.
    /// 1060–1064).
    pub fn report(
        &mut self,
        code: crate::diag_code::DiagCode,
        pass: u8,
        level: Level,
        location: Option<Location>,
        message: impl Into<String>,
    ) {
        let message = message.into();
        if !level.printed_in(pass) {
            return;
        }
        match level.counts() {
            Some(Counter::Errors) => self.errors += 1,
            Some(Counter::Warnings) => self.warnings += 1,
            None => {}
        }
        if level == Level::Fatal {
            self.fatal = true;
        }
        self.items.push(Diagnostic {
            level,
            code: Some(code.code),
            location,
            message,
            pass,
            raw: level.is_raw(),
            span: None,
            label: None,
            help: None,
        });
    }

    /// A raw stderr line the driver prints with a plain `fprintf` — no
    /// prefix, no framing, no counter.
    pub fn report_raw(&mut self, pass: u8, message: impl Into<String>) {
        self.items.push(Diagnostic {
            level: Level::Abort,
            code: None,
            location: None,
            message: message.into(),
            pass,
            raw: true,
            span: None,
            label: None,
            help: None,
        });
    }

    /// A raw, counted stderr line: the "Offset changed" check prints the
    /// `Error: ` itself and still bumps the error count.
    pub fn report_raw_counted(&mut self, pass: u8, message: impl Into<String>) {
        self.items.push(Diagnostic {
            level: Level::Error,
            code: None,
            location: None,
            message: message.into(),
            pass,
            raw: true,
            span: None,
            label: None,
            help: None,
        });
        self.errors += 1;
    }

    /// The `"Aborting..."` condition: a fatal error, or `ERROR_CAP`+ errors.
    pub fn must_abort(&self) -> bool {
        self.fatal || self.errors >= ERROR_CAP
    }

    /// Registers the expanded logical line the next diagnostics refer to. The
    /// renderer reads snippets from this registry; line-granular spans are the
    /// contract for this change (`diagnostics-rework`, design §3).
    pub fn note_source_line(&mut self, file: &str, line: u32, text: &[u8]) {
        self.lines
            .entry((file.to_owned(), line))
            .or_insert_with(|| text.to_vec());
    }

    /// The registered source line for a location, if any.
    #[must_use]
    pub fn source_line(&self, file: &str, line: u32) -> Option<&[u8]> {
        self.lines.get(&(file.to_owned(), line)).map(Vec::as_slice)
    }

    /// Cumulative error count (both passes).
    pub fn errors(&self) -> u32 {
        self.errors
    }

    /// Cumulative warning count (both passes).
    pub fn warnings(&self) -> u32 {
        self.warnings
    }

    /// Did any error happen so far?
    pub fn has_errors(&self) -> bool {
        self.errors > 0
    }

    /// Attaches a token span to the most recent diagnostic — the renderer
    /// underlines exactly that range instead of the whole line.
    pub fn annotate_last_span(&mut self, span: (u32, u32)) {
        if let Some(last) = self.items.last_mut() {
            last.span = Some(span);
        }
    }

    /// Attaches the under-span explanation to the most recent diagnostic:
    /// what exactly is wrong at the marked range, rendered after the carets
    /// in place of the bare level word.
    pub fn annotate_last_label(&mut self, label: impl Into<String>) {
        if let Some(last) = self.items.last_mut() {
            last.label = Some(label.into());
        }
    }

    /// Attaches a follow-up suggestion to the most recent diagnostic,
    /// rendered as `= help:` after the snippet.
    pub fn annotate_last_help(&mut self, help: impl Into<String>) {
        if let Some(last) = self.items.last_mut() {
            last.help = Some(help.into());
        }
    }

    /// Every recorded diagnostic, in order (for tests and the final report).
    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    /// The diagnostics that `Report()` prints for `pass`, in order, as the
    /// exact stdout and stderr byte streams.
    pub fn rendered_for_pass(&self, pass: u8) -> (Vec<u8>, Vec<u8>) {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        for item in &self.items {
            if item.pass != pass || !item.level.printed_in(pass) {
                continue;
            }
            let bytes = item.rendered().into_bytes();
            if item.level.to_stderr() {
                stderr.extend_from_slice(&bytes);
            } else {
                stdout.extend_from_slice(&bytes);
            }
        }
        (stdout, stderr)
    }

    /// One `Pass N : E Error(s), W Warning(s)` line with the cumulative
    /// counters, framed exactly as the driver prints it.
    pub fn pass_summary(&self, pass: u8) -> Vec<u8> {
        format!(
            "\nPass {pass} : {} Error(s), {} Warning(s)\n\n",
            self.errors, self.warnings
        )
        .into_bytes()
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::diag_code::DiagCode;

    fn located(file: &str, line: u32, level: Level, message: &str) -> Diagnostic {
        Diagnostic {
            level,
            location: Some(Location {
                file: file.to_owned(),
                line,
            }),
            code: Some(DiagCode::OPERAND_FIELD.code),
            message: message.to_owned(),
            pass: 1,
            raw: false,
            span: None,
            label: None,
            help: None,
        }
    }

    #[test]
    fn located_diagnostic_is_one_line() {
        let d = located(
            "prog.p",
            12,
            Level::Error,
            "Illegal use of reserved word 'LOOP'",
        );
        assert_eq!(
            d.rendered(),
            "prog.p:12: Error[E014]: Illegal use of reserved word 'LOOP'\n"
        );
    }

    #[test]
    fn unlocated_diagnostic_carries_the_blank_line() {
        let d = Diagnostic {
            level: Level::Error,
            location: None,
            code: None,
            message: "Unable to open output file: x.img".to_owned(),
            pass: 0,
            raw: false,
            span: None,
            label: None,
            help: None,
        };
        assert_eq!(d.rendered(), "Error: Unable to open output file: x.img\n\n");
    }

    #[test]
    fn level_prefixes_match_the_reference() {
        for (level, prefix) in [
            (Level::Info, "Note: "),
            (Level::Warn1, "Warning: "),
            (Level::Warn2, "Warning: "),
            (Level::Error, "Error: "),
            (Level::Fatal, "Fatal Error: "),
        ] {
            let d = Diagnostic {
                level,
                code: None,
                location: None,
                message: "m".to_owned(),
                pass: 1,
                raw: false,
                span: None,
                label: None,
                help: None,
            };
            let rendered = d.rendered();
            assert!(rendered.starts_with(prefix), "{prefix:?} -> {rendered:?}");
        }
    }

    #[test]
    fn counters_are_cumulative_and_fatal_sets_the_flag() {
        let mut d = Diagnostics::new();
        d.report(DiagCode::W_LISTING, 1, Level::Warn1, None, "w");
        d.report(DiagCode::OPERAND_FIELD, 1, Level::Error, None, "e");
        d.report(DiagCode::FILE_OPEN, 2, Level::Fatal, None, "f");
        assert_eq!(d.errors(), 2);
        assert_eq!(d.warnings(), 1);
        assert!(d.fatal);
        assert!(d.must_abort());
    }

    #[test]
    fn twenty_five_errors_trigger_the_abort() {
        let mut d = Diagnostics::new();
        for _ in 0..24 {
            d.report(DiagCode::OPERAND_FIELD, 1, Level::Error, None, "e");
        }
        assert!(!d.must_abort());
        d.report(DiagCode::OPERAND_FIELD, 1, Level::Error, None, "e");
        assert!(d.must_abort());
    }

    #[test]
    fn info_goes_to_stdout_and_warn_to_stderr() {
        let mut d = Diagnostics::new();
        d.report(DiagCode::W_LISTING, 1, Level::Info, None, "note text");
        d.report(DiagCode::W_LISTING, 1, Level::Warn1, None, "warn text");
        let (stdout, stderr) = d.rendered_for_pass(1);
        assert_eq!(String::from_utf8(stdout).unwrap(), "Note: note text\n\n");
        assert_eq!(String::from_utf8(stderr).unwrap(), "Warning: warn text\n\n");
    }

    #[test]
    fn pass_filtering_follows_the_reference_table() {
        let mut d = Diagnostics::new();
        d.report(DiagCode::W_LISTING, 1, Level::Warn1, None, "w1");
        d.report(DiagCode::W_LISTING, 2, Level::Warn1, None, "w1-in-2");
        d.report(DiagCode::W_LISTING, 1, Level::Warn2, None, "w2-in-1");
        d.report(DiagCode::W_LISTING, 2, Level::Warn2, None, "w2");

        // Pass 1: Info/Warn1 printed, Warn2 dropped.
        let (out1, err1) = d.rendered_for_pass(1);
        assert_eq!(String::from_utf8(out1).unwrap(), "");
        assert_eq!(String::from_utf8(err1).unwrap(), "Warning: w1\n\n");
        // Pass 2: Warn2 printed, Info/Warn1 dropped.
        let (_out2, err2) = d.rendered_for_pass(2);
        assert_eq!(String::from_utf8(err2).unwrap(), "Warning: w2\n\n");
    }

    #[test]
    fn summary_line_matches_the_reference_framing() {
        let mut d = Diagnostics::new();
        d.report(DiagCode::OPERAND_FIELD, 1, Level::Error, None, "e");
        assert_eq!(
            String::from_utf8(d.pass_summary(1)).unwrap(),
            "\nPass 1 : 1 Error(s), 0 Warning(s)\n\n"
        );
        assert_eq!(
            String::from_utf8(d.pass_summary(2)).unwrap(),
            "\nPass 2 : 1 Error(s), 0 Warning(s)\n\n"
        );
    }
}
