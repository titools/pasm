//! The rustc-style diagnostic renderer — the CLI edge of `diagnostics-rework`.
//!
//! One format, hand-rolled to rustc's layout: the level and message, a `-->`
//! line naming `basename:line:col`, the gutter, the source line, and a caret
//! span over the trimmed line with the level word as the inline label, with
//! colors only when the sink is a terminal. Driver-level diagnostics render
//! without a snippet. Rendering never touches artifacts, counters, or exit
//! codes.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostic, Diagnostics, Level};

/// Colors on or off — derived from `io::IsTerminal`, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    /// Emit ANSI escapes.
    On,
    /// Plain text.
    Off,
}

/// Renders `diagnostics` for `pass` into two sinks: stdout bytes (notes) and
/// stderr bytes (everything else). `color` controls ANSI escapes; pass it
/// `io::stderr().is_terminal()`.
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
        Level::Info | Level::Warning => pass <= 1,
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

    // Driver-level: level + message, optional help, then a blank line — no
    // snippet.
    let Some((location, line)) = item.location.as_ref().zip(snippet) else {
        let kind = if colors == Colors::On {
            format!(
                "{}{}{}",
                ansi_color(item.level),
                plain_kind(item.level),
                "\x1b[0m"
            )
        } else {
            plain_kind(item.level).to_owned()
        };
        let code_suffix = item
            .code
            .as_ref()
            .map_or_else(String::new, |code| format!("[{}]", code.printed()));
        let mut out = format!("{kind}{code_suffix}: {}\n\n", item.message).into_bytes();
        if let Some(help) = &item.help {
            let head = if colors == Colors::On {
                format!("{}{}{}", "\x1b[1;32m", "help", "\x1b[0m")
            } else {
                "help".to_owned()
            };
            out.extend_from_slice(format!("{head}: {help}\n\n").as_bytes());
        }
        return out;
    };

    // One-line source: the trimmed logical line. The span is the diagnostic's
    // token range (byte offsets in the raw line) mapped into the trimmed
    // snippet as char offsets; without one it covers the whole line.
    let text = String::from_utf8_lossy(line);
    let trimmed_chars = text.len() - text.trim_start().len();
    let source_text = text.trim().to_owned();
    // Byte → char offset over the raw line. A span end can land inside a
    // multi-byte character (the byte-soup fuzzer feeds U+FFFD replacements):
    // snap it to the next char boundary first.
    let boundary = |mut byte: usize| {
        byte = byte.min(text.len());
        while byte > 0 && !text.is_char_boundary(byte) {
            byte += 1;
        }
        byte.min(text.len())
    };
    let char_at = |byte: usize| text[..boundary(byte)].chars().count();
    let (span_start, span_end) = item.span.map_or_else(
        || (0, source_text.chars().count()),
        |(s, e)| {
            (
                char_at(s as usize).saturating_sub(trimmed_chars),
                char_at(e as usize).saturating_sub(trimmed_chars),
            )
        },
    );
    let span_start = span_start.min(source_text.chars().count());
    let span_end = span_end.clamp(span_start, source_text.chars().count());

    let mut out = Vec::new();
    let kind = if colors == Colors::On {
        format!(
            "{}{}{}",
            ansi_color(item.level),
            plain_kind(item.level),
            "\x1b[0m"
        )
    } else {
        plain_kind(item.level).to_owned()
    };
    // The header: `error[E011]:` for the numbered error codes,
    // `warning[default_origin]:` for the named warning codes, and the bare
    // level word when the diagnostic carries none.
    let code_suffix = item
        .code
        .as_ref()
        .map_or_else(String::new, |code| format!("[{}]", code.printed()));
    out.extend_from_slice(format!("{kind}{code_suffix}: {}\n", item.message).as_bytes());

    // The gutter width follows the line number; every block line aligns.
    let width = location.line.to_string().len();
    let margin_bar = format!("{:>width$} |", "", width = width + 1);
    let arrow = format!(
        "{:>width$}--> {}:{}:{}",
        "",
        location.file,
        location.line,
        span_start + 1,
        width = width + 1
    );

    let (arrow, margin_bar) = if colors == Colors::On {
        (
            format!("{}{}{}", "\x1b[1;34m", arrow, "\x1b[0m"),
            format!("{}{}{}", "\x1b[1;34m", margin_bar, "\x1b[0m"),
        )
    } else {
        (arrow, margin_bar)
    };

    out.extend_from_slice(format!("{arrow}\n{margin_bar}\n").as_bytes());
    out.extend_from_slice(
        format!(
            " {:>width$} | {source_text}\n",
            location.line,
            width = width
        )
        .as_bytes(),
    );

    // The underline: carets over the span, the label text — the explanation
    // of what is wrong at that exact range. Without an annotated label the
    // carets stand alone — rustc does not repeat the level word here.
    let carets = "^".repeat((span_end - span_start).max(1));
    let pad = " ".repeat(span_start);
    // Without an annotated label the code's catalog line (`about`) stands
    // in — one description, reused, so the underline always explains the
    // range.
    let fallback_label = item
        .code
        .as_ref()
        .map_or(String::new(), |code| code.about.to_owned());
    let (carets, label) = if colors == Colors::On {
        let color = ansi_color(item.level);
        (
            format!("{}{carets}{}", color, "\x1b[0m"),
            match &item.label {
                Some(label) => format!("{}{}{}", "\x1b[1m", label, "\x1b[0m"),
                None if fallback_label.is_empty() => String::new(),
                None => format!("{}{}{}", "\x1b[1m", fallback_label, "\x1b[0m"),
            },
        )
    } else {
        match &item.label {
            Some(label) => (carets, label.clone()),
            None => (carets, fallback_label),
        }
    };
    let underline = match label.is_empty() {
        true => format!("{margin_bar} {pad}{carets}\n"),
        false => format!("{margin_bar} {pad}{carets} {label}\n"),
    };
    out.extend_from_slice(underline.as_bytes());

    // A follow-up suggestion: the closing bar line, then `= help:` — with
    // the `=` on the bar's column, exactly the rustc footer layout.
    if let Some(help) = &item.help {
        let head = if colors == Colors::On {
            format!("{}{}{}", "\x1b[1;32m", "help", "\x1b[0m")
        } else {
            "help".to_owned()
        };
        out.extend_from_slice(format!("{margin_bar}\n").as_bytes());
        out.extend_from_slice(
            format!("{:>width$}= {head}: {help}\n", "", width = width + 2).as_bytes(),
        );
    }
    out.push(b'\n');
    out
}

/// The plain-text kind word, as the header prefix and the inline label.
fn plain_kind(level: Level) -> &'static str {
    match level {
        Level::Info => "note",
        Level::Warning => "warning",
        Level::Error | Level::Fatal | Level::Abort => "error",
    }
}

/// The ANSI color for a level's carets: rustc's error/warning/note scheme.
fn ansi_color(level: Level) -> &'static str {
    match level {
        Level::Info => "\x1b[1;34m",
        Level::Warning => "\x1b[1;33m",
        Level::Error | Level::Fatal | Level::Abort => "\x1b[1;31m",
    }
}
