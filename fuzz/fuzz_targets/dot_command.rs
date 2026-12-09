#![no_main]

use libfuzzer_sys::fuzz_target;

// The dot-command ladder: the input splits into terms the way the engine's
// line reader would (whitespace and commas), and every command runs in a
// throw-away environment with a failing lookup — the pass-2 behavior.
fuzz_target!(|data: &[u8]| {
    use pasm::diag::{Diagnostics, Location};
    use pasm::dot::{DotEnv, DotState, dot_command};
    use pasm::expr::Endianness;

    let text = String::from_utf8_lossy(data);
    let terms: Vec<Vec<u8>> = text
        .split(|c| c == ' ' || c == ',' || c == '\t')
        .filter(|t| !t.is_empty())
        .map(str::as_bytes)
        .map(<[u8]>::to_vec)
        .collect();
    if terms.is_empty() {
        return;
    }

    let mut state = DotState::default();
    let location = Location {
        file: "fuzz".to_owned(),
        line: 1,
    };
    let lookup = &|_: &str| Err(());
    let env = DotEnv {
        core: 3,
        pass: 2,
        endianness: Endianness::Little,
        lookup,
        equate_lookup: &|_: &str| Err(()),
        source_name: "fuzz.p",
        base_dir: "",
        spans: &[],
    };
    let mut diags = Diagnostics::new();
    let _ = dot_command(&mut state, &env, &terms, None, &location, &mut diags);
});
