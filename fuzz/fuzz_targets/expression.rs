#![no_main]

use libfuzzer_sys::fuzz_target;

// The expression evaluator: pass 2 with an empty label table, both
// dialects. Every byte sequence must evaluate or fail with a reason —
// never panic or hang.
fuzz_target!(|data: &[u8]| {
    use pasm::expr;

    let text = String::from_utf8_lossy(data);
    let lookup = &|_: &str| Err(());

    let _ = expr::expression(&text, 2, lookup, expr::Endianness::Little);
    let _ = expr::expression_clpru(&text, 2, lookup, expr::Endianness::Big);
});
