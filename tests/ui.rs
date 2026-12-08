//! UI tests, rustc-style: one source file per diagnostic case under
//! `tests/ui/`, with the exact expected stderr checked in next to it as
//! `<case>.stderr`. A message that outlives its checked-in expectation is a
//! failing test; `BLESS=1 cargo test --test ui` re-records deliberately.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "test code asserts with unwrap/expect and reports with println"
)]
#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Where the cases live.
const UI_DIR: &str = "tests/ui";
/// The env variable that re-records expectations.
const BLESS: &str = "BLESS";
/// The binary under test, as Cargo hands it to integration tests.
const PASM_BIN: &str = env!("CARGO_BIN_EXE_pasm");

#[test]
fn ui_cases_match_the_checked_in_output() {
    let pasm_exe = PASM_BIN;
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(UI_DIR);
    let mut cases: Vec<_> = fs::read_dir(&ui_dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", ui_dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "p"))
        .collect();
    cases.sort();
    assert!(
        !cases.is_empty(),
        "no UI cases under {UI_DIR}: the diagnostics lost their pin"
    );

    let bless = env::var_os(BLESS).is_some();
    for case in &cases {
        let actual = run_case(pasm_exe, case);
        let expected_path = case.with_extension("stderr");
        if bless {
            fs::write(&expected_path, &actual)
                .unwrap_or_else(|e| panic!("write {}: {e}", expected_path.display()));
            continue;
        }
        let expected = fs::read(&expected_path).unwrap_or_else(|e| {
            panic!(
                "read {}: {e} (run with {BLESS}=1 to record the expectation)",
                expected_path.display()
            )
        });
        assert_eq!(
            actual,
            expected,
            "{}: stderr drifted from the checked-in expectation",
            case.display()
        );
    }
    println!("ui: {} cases checked", cases.len());
}

/// Runs one case: stage the source into a fresh directory, invoke the binary
/// with the case's arguments, return the raw stderr.
fn run_case(exe: &str, case: &Path) -> Vec<u8> {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    let file_name = case.file_name().expect("case has a file name");
    fs::copy(case, run_dir.path().join(file_name))
        .unwrap_or_else(|e| panic!("copy {}: {e}", case.display()));
    // The case's data directory (`<case>.d/`, e.g. `.inc` includes) is staged
    // under its own names; `.args`/`.stderr` stay out of the run directory.
    let data_dir = case.with_extension("d");
    if data_dir.is_dir() {
        for entry in
            fs::read_dir(&data_dir).unwrap_or_else(|e| panic!("read {}: {e}", data_dir.display()))
        {
            let from = entry.expect("data entry").path();
            let name = from.file_name().expect("data name").to_owned();
            fs::copy(&from, run_dir.path().join(&name))
                .unwrap_or_else(|e| panic!("copy {}: {e}", from.display()));
        }
    }

    let args_path = case.with_extension("args");
    let mut args: Vec<String> = if args_path.exists() {
        fs::read_to_string(&args_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", args_path.display()))
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        vec!["-V3".to_owned()]
    };
    // The case source is staged into the run dir as `<case>.p`. An argument
    // naming any `.p` file stays as written — `missing.p` in the driver-level
    // case must genuinely not exist. With no `.p` argument at all the staged
    // source becomes the input.
    let staged = file_name.to_string_lossy().into_owned();
    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "case files are lowercase `.p` by convention"
    )]
    if !args.iter().any(|arg| arg.ends_with(".p")) {
        args.push(staged);
    }

    let output = Command::new(exe)
        .args(&args)
        .current_dir(run_dir.path())
        .output()
        .unwrap_or_else(|e| panic!("run {exe}: {e}"));
    output.stderr
}
