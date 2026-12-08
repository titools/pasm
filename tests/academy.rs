//! The academy corpus: every vendored `TexasInstruments/open-pru` academy lab
//! assembled by the port, gated for acceptance and determinism.
//!
//! Sources: `github.com/TexasInstruments/open-pru` (`academy/`), licence
//! BSD-3-Clause — the files keep their original SPDX headers. The samples are
//! snapshots; refreshing them is a corpus change (see `clpru-dialect` /
//! `academy-corpus`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code asserts with unwrap/expect"
)]
#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the samples live.
const ACADEMY_DIR: &str = "tests/fixtures/academy";
/// The binary under test, as Cargo hands it to integration tests.
const PASM_BIN: &str = env!("CARGO_BIN_EXE_pasm");
/// Samples that assemble cleanly: exit 0.
const CLEAN: [&str; 8] = [
    "assm_add",
    "assm_add_solution",
    "assembly_main_solution",
    "gpio_toggle",
    "mac",
    "mac_multiply",
    "crc",
    "intc_mcu",
];

fn academy_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(ACADEMY_DIR)
}

/// Runs the binary once over `sample` in a fresh directory; returns the exit
/// code and every file the run left. The vendored `icss_*.inc` companions are
/// copied next to the sample — quoted includes resolve through the source's
/// own directory, never through `-I` (the include resolution rule).
fn run_once(exe: &str, sample: &str) -> (i32, Vec<(String, Vec<u8>)>) {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    let source = academy_dir().join(format!("{sample}.asm"));
    fs::copy(&source, dir.path().join(format!("{sample}.asm")))
        .unwrap_or_else(|e| panic!("copy {sample}: {e}"));
    for entry in fs::read_dir(academy_dir()).expect("academy dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|ext| ext == "inc") {
            let name = path.file_name().expect("file name").to_owned();
            fs::copy(&path, dir.path().join(&name)).expect("copy inc");
        }
    }
    let output = Command::new(exe)
        .args(["-V3", format!("{sample}.asm").as_str(), sample])
        .current_dir(dir.path())
        .output()
        .unwrap_or_else(|e| panic!("run {exe} on {sample}: {e}"));
    let mut files = Vec::new();
    collect_files(dir.path(), &mut files);
    files.sort();
    (output.status.code().unwrap_or(-1), files)
}

/// Recursively collects `relative path -> bytes` for every file under `dir`.
fn collect_files(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            let relative = path
                .strip_prefix(dir)
                .expect("strip prefix")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&path).expect("read file");
            out.push((relative, bytes));
        }
    }
}

#[test]
fn academy_samples_assemble_deterministically() {
    let exe = PASM_BIN;
    let mut checked = 0usize;
    for sample in CLEAN {
        let (first_exit, first_files) = run_once(exe, sample);
        let (second_exit, second_files) = run_once(exe, sample);
        assert_eq!(first_exit, second_exit, "{sample}: exit code drifts");
        assert_eq!(first_files, second_files, "{sample}: artifacts drift");
        assert!(
            first_exit == 0 || first_exit == 1,
            "{sample}: exit {first_exit} outside {{0, 1}}"
        );
        checked += 1;
    }
    assert_eq!(checked, CLEAN.len());
}

#[test]
fn clean_samples_assemble_without_errors() {
    let exe = PASM_BIN;
    for sample in CLEAN {
        let (exit, _) = run_once(exe, sample);
        assert_eq!(exit, 0, "{sample}: expected a clean assembly");
    }
}
