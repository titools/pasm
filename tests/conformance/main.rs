//! Conformance suite: replay the recorded corpus through the `pasm` binary and
//! compare the exit code and every produced file byte-for-byte against the
//! recorded expectation. Console output is pasm's own and is not gated
//! (contract change log, 2026-12-08).
//!
//! The corpus lives in `tests/fixtures/corpus/`: one directory per entry
//! (sources + manifest entry) plus the recorded `expected/` trees produced by
//! the reference assembler via `examples/record.rs`. See `PARITY-CONTRACT.md` for what may
//! differ. Shared manifest/normalization code: `tests/common/mod.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "test code asserts with unwrap/expect and reports with println"
)]
#![forbid(unsafe_code)]

#[path = "../common/mod.rs"]
mod common;

use std::path::Path;

use common::{ExpectationSource, compare, read_expectation, run_process};

/// The acceptance gate: every corpus entry replays through the binary and must
/// match the recorded expectation exactly, modulo the contract's rules.
/// Red until the port lands (tasks 3.x) — that is the design, not a defect.
#[test]
fn corpus_matches_reference_expectations() {
    let manifest = common::read_manifest();
    let pasm_exe = env!("CARGO_BIN_EXE_pasm");

    let mut compared = 0usize;
    let mut differences = 0usize;
    let mut first_difference: Option<String> = None;

    for entry in &manifest.entry {
        let entry_dir = Path::new(common::CORPUS_DIR).join(&entry.name);
        let expectation = read_expectation(&entry_dir, ExpectationSource::from(entry));

        let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
        common::stage_sources(&entry_dir, entry, run_dir.path());
        let actual = run_process(pasm_exe, &entry.args, run_dir.path());

        let report = compare(&expectation, &actual);
        compared += 1;
        if !report.is_empty() {
            differences += 1;
            if first_difference.is_none() {
                first_difference =
                    Some(format!("first difference on `{}`:\n{}", entry.name, report));
            }
        }
    }

    println!("conformance: {compared} inputs compared, {differences} with differences");

    if let Some(first) = first_difference {
        panic!("{first}");
    }
    assert!(
        compared != 0,
        "the manifest listed no entries: nothing was compared"
    );
}

/// Determinism: the same input and flags produce the same artifacts and exit
/// code on every run. The cross-platform half is exercised by CI on Linux and
/// macOS.
#[test]
fn repeated_runs_are_byte_identical() {
    let manifest = common::read_manifest();
    let pasm_exe = env!("CARGO_BIN_EXE_pasm");

    for entry in &manifest.entry {
        let entry_dir = Path::new(common::CORPUS_DIR).join(&entry.name);
        let first = run_once(pasm_exe, &entry_dir, entry);
        let second = run_once(pasm_exe, &entry_dir, entry);
        assert_eq!(
            first.exit_code, second.exit_code,
            "{}: exit code differs",
            entry.name
        );
        assert_eq!(first.files, second.files, "{}: files differ", entry.name);
    }
}

/// One fresh run of `entry` through the port.
fn run_once(exe: &str, entry_dir: &Path, entry: &common::Entry) -> common::RunOutput {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    common::stage_sources(entry_dir, entry, run_dir.path());
    common::run_process(exe, &entry.args, run_dir.path())
}
