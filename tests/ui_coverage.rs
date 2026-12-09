//! Every diagnostic code must have a pin: adding a code to the catalog
//! without a pin that shows it is a failing test. A UI case under
//! `tests/ui/<case>.stderr` is the primary pin; a `#[cfg(test)]` unit test
//! that asserts the code counts too — some codes are only reachable through
//! library internals.

#![forbid(unsafe_code)]
use std::collections::HashSet;
use std::fs;
use std::path::Path;

use pasm::diag_code::DiagCode;

/// Every error and warning code from the compiled catalog.
fn catalog_codes() -> Vec<String> {
    let mut codes: Vec<String> = DiagCode::ALL_ERRORS
        .iter()
        .chain(DiagCode::ALL_WARNINGS.iter())
        .map(DiagCode::printed)
        .collect();
    codes.sort();
    codes
}

/// Codes shown by checked-in UI pins (`error[E011]:` / `warning[name]:`).
fn pinned_codes() -> HashSet<String> {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ui");
    let mut seen = HashSet::new();
    for entry in fs::read_dir(&ui).expect("tests/ui readable") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|ext| ext == "stderr") {
            let text = fs::read_to_string(&path).expect("pin readable");
            for line in text.lines() {
                let line = line.trim_start();
                for prefix in ["error[", "warning["] {
                    if let Some(rest) = line.strip_prefix(prefix)
                        && let Some(end) = rest.find(']')
                    {
                        seen.insert(rest[..end].to_owned());
                    }
                }
            }
        }
    }
    seen
}

/// Codes referenced from `#[cfg(test)]` modules in `src/` — a unit test
/// asserting the code is coverage, same as a UI pin.
fn unit_tested_codes() -> HashSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut seen = HashSet::new();
    let printed: Vec<String> = DiagCode::ALL_ERRORS
        .iter()
        .chain(DiagCode::ALL_WARNINGS.iter())
        .map(DiagCode::printed)
        .collect();
    for entry in fs::read_dir(&root).expect("src readable") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            let text = fs::read_to_string(&path).expect("src readable");
            for block in test_blocks(&text) {
                let mut rest = &block[..];
                while let Some(pos) = rest.find("DiagCode::") {
                    let after = &rest[pos + "DiagCode::".len()..];
                    let name: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                        .collect();
                    if printed.iter().any(|p| p == &name) {
                        seen.insert(name.clone());
                    }
                    rest = after;
                }
            }
        }
    }
    seen
}

/// The texts of every `#[cfg(test)] mod ... { ... }` block (brace-balanced).
fn test_blocks(src: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(marker) = src[from..].find("#[cfg(test)]") {
        let Some(open) = src[from + marker..].find('{') else {
            break;
        };
        let open = from + marker + open;
        let bytes = src.as_bytes();
        let mut depth = 0;
        let mut i = open;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        blocks.push(src[open..=i].to_owned());
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        from = open + 1;
    }
    blocks
}

#[test]
fn every_diagnostic_code_has_a_pin() {
    let catalog = catalog_codes();
    let pinned = pinned_codes();
    let unit = unit_tested_codes();

    let missing: Vec<String> = catalog
        .iter()
        .filter(|code| !pinned.contains(*code) && !unit.contains(*code))
        .cloned()
        .collect();

    assert!(
        missing.is_empty(),
        "diagnostic codes without a pin: {missing:?}; add a tests/ui case \
         that provokes the diagnostic (BLESS=1 cargo test --test ui records \
         the pin), or a unit test asserting it"
    );
}
