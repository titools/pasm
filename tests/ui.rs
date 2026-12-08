//! UI tests, rustc-style: one source file per diagnostic case under
//! `tests/ui/`, with the exact expected stderr checked in next to it as
//! `<case>.stderr`. A message that outlives its checked-in expectation is a
//! failing test; `BLESS=1 cargo test --test ui` re-records deliberately.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the cases live.
const UI_DIR: &str = "tests/ui";
/// The env variable that re-records expectations.
const BLESS: &str = "BLESS";

#[test]
fn ui_cases_match_the_checked_in_output() {
    let pasm_exe = env!("CARGO_BIN_EXE_pasm");
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(UI_DIR);
    let mut cases: Vec<PathBuf> = fs::read_dir(&ui_dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", ui_dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "p"))
        .collect();
    cases.sort();
    assert!(
        !cases.is_empty(),
        "no UI cases under {UI_DIR}: the diagnostics lost their pin"
    );

    let bless = std::env::var_os(BLESS).is_some();
    for case in &cases {
        let actual = run_case(pasm_exe, case, &ui_dir);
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
fn run_case(exe: &str, case: &Path, ui_dir: &Path) -> Vec<u8> {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    let file_name = case.file_name().expect("case has a file name");
    fs::copy(case, run_dir.path().join(file_name))
        .unwrap_or_else(|e| panic!("copy {}: {e}", case.display()));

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
    // The input file is always the case source, staged into the run dir.
    // Case-sensitive on purpose: pasm's own grammar is case-sensitive and the
    // corpus files are lowercase.
    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "case files are lowercase `.p` by convention"
    )]
    if let Some(input) = args.iter().position(|arg| arg.ends_with(".p")) {
        args[input] = file_name.to_string_lossy().into_owned();
    } else {
        args.push(file_name.to_string_lossy().into_owned());
    }

    let output = Command::new(exe)
        .args(&args)
        .current_dir(run_dir.path())
        .output()
        .unwrap_or_else(|e| panic!("run {exe}: {e}"));
    let _ = ui_dir;
    output.stderr
}
