#![no_main]

use libfuzzer_sys::fuzz_target;

// The diagnostic renderer: the input bytes drive the source line, the
// message and the span (byte offsets, taken modulo the line length). This
// is the surface where a multi-byte character once broke the caret
// mapping — the corpus keeps covering it.
fuzz_target!(|data: &[u8]| {
    use pasm::diag::{Diagnostics, Level, Location};
    use pasm::diag_code::DiagCode;
    use pasm::render::{Colors, render_for_pass};

    if data.is_empty() {
        return;
    }
    let line = String::from_utf8_lossy(&data[1..]).into_owned();
    let line_len = line.len() as u32;
    let span_start = u32::from(data[0]) % (line_len + 1);
    let span_end = span_start.saturating_add(u32::from(data[data.len() / 2]) % 8 + 1);

    let mut diags = Diagnostics::new();
    diags.note_source_line("fuzz.p", 7, line.as_bytes());
    diags.report(
        DiagCode::E001,
        2,
        Level::Error,
        Some(Location {
            file: "fuzz.p".to_owned(),
            line: 7,
        }),
        "fuzz".to_owned(),
    );
    diags.annotate_last_span((span_start, span_end));
    diags.annotate_last_label(format!("the span was {span_start}..{span_end}"));
    diags.annotate_last_help("a fuzz-generated suggestion");

    let mut out = Vec::new();
    let mut err = Vec::new();
    render_for_pass(&diags, 2, Colors::Off, &mut out, &mut err);
});
