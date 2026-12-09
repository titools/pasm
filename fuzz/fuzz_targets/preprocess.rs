#![no_main]

use libfuzzer_sys::fuzz_target;

// The preprocessor: equate substitution over the raw line, plus the `#`
// directive dispatch when the line starts with `#`. Every byte sequence
// must pass through without panicking or hanging.
fuzz_target!(|data: &[u8]| {
    use pasm::preprocess::{NameChecks, Preprocessor};

    let mut pp = Preprocessor::new();
    let location = pasm::diag::Location {
        file: "fuzz".to_owned(),
        line: 1,
    };
    let no = |_: &str| false;
    let checks = NameChecks {
        reserved: &no,
        is_label: &no,
        is_struct_or_scope: &no,
        is_macro: &no,
    };
    let mut diags = pasm::diag::Diagnostics::new();

    let _ = pp.parse_source(data, 8192, &location, 2, &mut diags);

    // The `#` dispatch on the same line: it reads the directive word and
    // its argument, and may touch the equate table.
    if data.first() == Some(&b'#') {
        let _ = pp.dispatch(data, "", &location, 2, &mut diags, &checks);
    }
});
