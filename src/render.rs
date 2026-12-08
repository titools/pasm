//! The rustc-style diagnostic renderer — the CLI edge of `diagnostics-rework`.
//!
//! One format: the level and message, a `-->` line naming `basename:line`,
//! the source line, and a caret span over the trimmed line, with colors only
//! when the sink is a terminal. Driver-level diagnostics render without a
//! snippet. Rendering never touches artifacts, counters, or exit codes.

#![forbid(unsafe_code)]

use ariadne::{Color, Config, Label, Report, ReportKind, Source};

use crate::diag::{Diagnostic, Diagnostics, Level};

/// Colors on or off — derived from `io::IsTerminal`, never guessed.
#[expect(
    clippy::exhaustive_enums,
    reason = "the two states are fixed: a terminal either wants ANSI or not"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// Emit ANSI escapes.
    On,
    /// Plain text.
    Off,
}

/// Renders `diagnostics` for `pass` in the rustc-style format into two sinks:
/// stdout bytes (notes) and stderr bytes (everything else). `color` controls
/// ANSI escapes; pass it `io::stderr().is_terminal()`.
pub fn render_for_pass(
    diagnostics: &Diagnostics,
    pass: u8,
    colors: Colors,
    stdout: &mut Vec<u8>,
    stderr: &mut Vec<u8>,
) {
    for item in diagnostics.items() {
        if item.pass != pass || !printed_in(item.level, pass) {
            continue;
        }
        if item.level.to_stderr() {
            stderr.extend(rendered(item, diagnostics, colors));
        } else {
            stdout.extend(rendered(item, diagnostics, colors));
        }
    }
}

/// Does `Report()` print this level in `pass`? (Diagnostics dropped by the
/// pass gate never reach the renderer.)
fn printed_in(level: Level, pass: u8) -> bool {
    match level {
        Level::Warn2 => pass == 2,
        Level::Info | Level::Warn1 => pass <= 1,
        Level::Error | Level::Fatal | Level::Abort => true,
    }
}

/// One rendered diagnostic as exact bytes, with the trailing framing.
fn rendered(item: &Diagnostic, diagnostics: &Diagnostics, colors: Colors) -> Vec<u8> {
    // Raw lines (`Aborting...`, the offset-changed check) carry their own
    // formatting: one newline, nothing else.
    if item.raw {
        let mut out = item.message.clone().into_bytes();
        out.push(b'\n');
        return out;
    }

    let snippet = item
        .location
        .as_ref()
        .and_then(|loc| diagnostics.source_line(&loc.file, loc.line));

    // Driver-level: level + message, then a blank line — no snippet.
    let Some((location, line)) = item.location.as_ref().zip(snippet) else {
        return format!("{}: {}\n\n", plain_kind(item.level), item.message).into_bytes();
    };

    // One-line source: the trimmed logical line. The span is the diagnostic's
    // token range (byte offsets in the raw line) mapped into the trimmed
    // snippet as char offsets; without one it covers the whole line. The id
    // doubles as the `-->` label (`basename:line`).
    let text = String::from_utf8_lossy(line);
    let trimmed = text.trim_start();
    let source_text = trimmed.trim_end().to_owned();
    let char_at = |byte: usize| text[..byte.min(text.len())].chars().count();
    let (span_start, span_end) = item.span.map_or_else(
        || (0, source_text.chars().count()),
        |(s, e)| (char_at(s as usize), char_at(e as usize)),
    );
    let span = span_start..span_end.max(span_start);
    let id = location.file.clone();

    let kind = report_kind(item.level);
    let report = Report::build(kind, (id.clone(), span.clone()))
        .with_message(item.message.clone())
        .with_config(Config::default().with_color(colors == Colors::On))
        .with_label(
            Label::new((id.clone(), span))
                .with_message(plain_kind(item.level))
                .with_color(label_color(item.level, colors).unwrap_or(Color::Fixed(245))),
        )
        .finish();

    // The snippet is one physical line, so the row inside it is always 1:
    // `display_line_offset` makes ariadne print the file's real line instead.
    let source = Source::from(source_text)
        .with_display_line_offset((location.line as usize).saturating_sub(1));
    let mut out = Vec::new();
    if report.write((id, &source), &mut out).is_err() {
        // The renderer must never take the tool down: fall back to the plain
        // one-line form, which is still exact about location and level.
        out.extend_from_slice(
            format!(
                "{}:{}: {}: {}\n\n",
                location.file,
                location.line,
                plain_kind(item.level),
                item.message
            )
            .as_bytes(),
        );
    }
    out
}

/// The plain-text kind prefix for the fallback and driver-level forms.
fn plain_kind(level: Level) -> &'static str {
    match level {
        Level::Info => "Note",
        Level::Warn1 | Level::Warn2 => "Warning",
        Level::Error => "Error",
        Level::Fatal => "Fatal Error",
        Level::Abort => "",
    }
}

/// The ariadne report kind for a level.
fn report_kind(level: Level) -> ReportKind<'static> {
    match level {
        Level::Info => ReportKind::Custom("Note", Color::Blue),
        Level::Warn1 | Level::Warn2 => ReportKind::Warning,
        Level::Error | Level::Fatal | Level::Abort => ReportKind::Error,
    }
}

/// The label color for a level, or no color when colors are off.
fn label_color(level: Level, colors: Colors) -> Option<Color> {
    if colors == Colors::Off {
        return None;
    }
    match level {
        Level::Info => Some(Color::Blue),
        Level::Warn1 | Level::Warn2 => Some(Color::Yellow),
        Level::Error | Level::Fatal | Level::Abort => Some(Color::Red),
    }
}
