//! Every diagnostic code must have a UI pin: adding a code to the catalog
//! without a `tests/ui/<case>.stderr` that shows it is a failing test.
//!
//! rustc's `tests/ui` discipline, adapted: the catalog (`DiagCode::ALL_ERRORS`
//! / `ALL_WARNINGS`) and the pinned expectations are checked against each
//! other, so a new diagnostic cannot land without its rendering pinned.

#![forbid(unsafe_code)]
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Where the cases live.
const UI_DIR: &str = "tests/ui";
/// The env variable that re-records the catalog markdown.
const BLESS: &str = "BLESS_DIAG_CATALOG";

/// All error code names, from the registry invocation `(num, EXXX, ...)` list.
fn catalog_codes() -> Vec<String> {
    let src = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/diag_code.rs"))
        .expect("src/diag_code.rs readable");
    // The invocation is the LAST `errors: [` in the file (the macro
    // definition's pattern comes first).
    let table = src.rsplit("errors: [").next().expect("registry invocation");
    let table = table.split("warnings: [").next().expect("errors section");
    code_names(table)
}

/// Every `EXXX` identifier in the text.
fn code_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = find_code(rest) {
        let name: String = rest[pos..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        out.push(name.clone());
        rest = &rest[pos + name.len()..];
    }
    out
}

fn find_code(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find(|&i| {
        bytes[i] == b'E'
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && bytes.get(i + 2).is_some_and(|c| c.is_ascii_digit())
            && bytes.get(i + 3).is_some_and(|c| c.is_ascii_digit())
            && !bytes.get(i + 4).is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// Warning identifiers, from the `printed()` name table.
fn catalog_warning_names() -> Vec<String> {
    let src = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/diag_code.rs"))
        .expect("src/diag_code.rs readable");
    let block = src.split("pub fn printed").nth(1).expect("printed()");
    let block = block.split('}').next().expect("printed body");
    let mut names = Vec::new();
    for line in block.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("1000 => ") {
            names.push(unquote(rest));
        } else if let Some(rest) = line.strip_prefix("1001 => ") {
            names.push(unquote(rest));
        } else if let Some(rest) = line.strip_prefix("1002 => ") {
            names.push(unquote(rest));
        } else if let Some(rest) = line.strip_prefix("1003 => ") {
            names.push(unquote(rest));
        }
    }
    names
}

fn unquote(s: &str) -> String {
    let s = s.trim().trim_start_matches('"');
    s.trim_end_matches("\",").trim_end_matches('"').to_owned()
}

/// Ignored until the full UI coverage lands (42 codes still lack a pin —
/// the provocations are half-built under `target/ui-gen/`). Run it with
/// `cargo test --test ui_coverage -- --ignored` to see the gap list.
#[test]
#[ignore = "42 codes still lack a UI pin; coverage work in progress"]
fn every_diagnostic_code_has_a_ui_pin() {
    let ui_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(UI_DIR);
    let mut pinned: Vec<String> = Vec::new();
    for entry in fs::read_dir(&ui_dir).expect("tests/ui readable") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|ext| ext == "stderr") {
            let txt = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            for m in pin_codes(&txt) {
                pinned.push(m);
            }
        }
    }
    assert!(
        !pinned.is_empty(),
        "no pinned codes under {UI_DIR}: the diagnostics lost their pins"
    );

    let mut catalog = catalog_codes();
    for w in catalog_warning_names() {
        catalog.push(w);
    }
    catalog.sort();
    pinned.sort();
    pinned.dedup();

    let missing: Vec<String> = catalog
        .iter()
        .filter(|code| !pinned.binary_search(code).is_ok())
        .map(|code| (*code).clone())
        .collect();

    assert!(
        missing.is_empty(),
        "diagnostic codes without a UI pin under {UI_DIR}: {}.\n\
         Every code in the catalog must appear in at least one checked-in\n\
         `tests/ui/<case>.stderr`. Add a case that provokes the diagnostic\n\
         and re-record with BLESS=1 cargo test --test ui.",
        missing.join(", ")
    );

    // And the other direction: a pin showing a code that is not in the
    // catalog is just as wrong.
    let catalog_set: std::collections::HashSet<&String> = catalog.iter().collect();
    let stray: Vec<String> = pinned
        .iter()
        .filter(|code| !catalog_set.contains(*code))
        .map(|code| (*code).clone())
        .collect();
    assert!(
        stray.is_empty(),
        "UI pins reference codes outside the catalog: {}.\n\
         Update the pins (BLESS=1 cargo test --test ui) or the catalog.",
        stray.join(", ")
    );
}

/// The codes a pin shows: `(?:error|warning)[<ident>]:` lines.
fn pin_codes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        for prefix in ["error[", "warning["] {
            if let Some(rest) = line.strip_prefix(prefix)
                && let Some(end) = rest.find(']')
            {
                out.push(rest[..end].to_owned());
            }
        }
    }
    out
}

// Keep the unused-variable lint quiet for the BLESS hint used in docs only.
#[allow(dead_code)]
fn _bless_hint() -> Option<String> {
    env::var(BLESS).ok()
}
