#![no_main]

use libfuzzer_sys::fuzz_target;

// The line tokenizer: every byte sequence must parse (or diagnose) without
// panicking or hanging.
fuzz_target!(|data: &[u8]| {
    let mut diags = pasm::diag::Diagnostics::new();
    let _ = pasm::srcline::parse_source_line(
        data,
        2,
        &pasm::diag::Location {
            file: "fuzz".to_owned(),
            line: 1,
        },
        &mut diags,
    );
});
