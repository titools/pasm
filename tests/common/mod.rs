//! Shared by the test binaries: the manifest, the expectation tree, and the
//! artifacts/exit/file-set gate. Console output is pasm's own and is not
//! compared (contract change log, 2026-12-08).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code asserts with unwrap/expect"
)]
#![forbid(unsafe_code)]
// Shared by the conformance, differential and property binaries; each uses a
// different subset.
#![allow(dead_code, reason = "each test binary uses a subset of the harness")]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Deserialize;

pub(crate) const CORPUS_DIR: &str = "tests/fixtures/corpus";
pub(crate) const MANIFEST: &str = "tests/fixtures/corpus/manifest.toml";

/// The binary under test, as Cargo hands it to integration tests. The name is
/// Cargo's: `CARGO_BIN_EXE_<bin target name>`, case-sensitive.
pub(crate) const PASM_BIN: &str = env!("CARGO_BIN_EXE_pasm");

/// One corpus entry, as recorded in `manifest.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    /// Source files copied into the run directory, relative to the entry dir.
    pub(crate) sources: Vec<String>,
    /// Documented divergences (contract, "Documentation over the reference"): the
    /// port's gate is `expected-port/` — the hand-recorded expectation the
    /// documentation requires — while `expected/` keeps the reference output for
    /// the record.
    #[serde(default)]
    pub(crate) port_expected: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    #[serde(default)]
    pub(crate) entry: Vec<Entry>,
}

/// Reads and strictly parses `manifest.toml`.
pub(crate) fn read_manifest() -> Manifest {
    let text = fs::read_to_string(MANIFEST)
        .unwrap_or_else(|e| panic!("manifest readable at {MANIFEST}: {e}"));
    toml::from_str(&text)
        .unwrap_or_else(|e| panic!("manifest parses strictly (deny_unknown_fields): {e}"))
}

/// Which expectation tree gates an entry.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ExpectationSource {
    /// The recorded reference output (`expected/`).
    Reference,
    /// The hand-recorded expectation the documentation requires
    /// (`expected-port/`), for documented divergences.
    Port,
}

impl ExpectationSource {
    pub(crate) fn dir_name(self) -> &'static str {
        match self {
            Self::Reference => "expected",
            Self::Port => "expected-port",
        }
    }
}

impl From<&Entry> for ExpectationSource {
    fn from(entry: &Entry) -> Self {
        if entry.port_expected {
            Self::Port
        } else {
            Self::Reference
        }
    }
}

/// One side of a comparison: the exit code and every file in the run directory
/// (sources included — a stray file is a difference too). Console output is
/// pasm's own and is not part of the gate (contract change log, 2026-12-08).
#[derive(Debug, Clone)]
pub(crate) struct RunOutput {
    pub(crate) exit_code: i32,
    pub(crate) files: Vec<(String, Vec<u8>)>,
}

/// Copies the entry's sources into a fresh directory.
pub(crate) fn stage_sources(entry_dir: &Path, entry: &Entry, run_dir: &Path) {
    for source in &entry.sources {
        let from = entry_dir.join(source);
        let to = run_dir.join(source);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .unwrap_or_else(|e| panic!("mkdir {}: {e}", parent.display()));
        }
        fs::copy(&from, &to).unwrap_or_else(|e| panic!("copy {source}: {e}"));
    }
}

/// Recursively collects `relative path -> bytes` for every file under `dir`.
pub(crate) fn collect_files(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap_or_else(|e| panic!("dir entry: {e}")).path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            let relative = path
                .strip_prefix(dir)
                .unwrap_or_else(|e| panic!("strip prefix: {e}"))
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            out.push((relative, bytes));
        }
    }
}

/// Reads an expectation tree: `exit` and `files/`. The recorded console files
/// (`stdout.txt`, `stderr.txt`) are kept in the tree for the record but are
/// not read by the gate.
pub(crate) fn read_expectation(entry_dir: &Path, source: ExpectationSource) -> RunOutput {
    let expected = entry_dir.join(source.dir_name());
    let exit_code = fs::read_to_string(expected.join("exit"))
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap_or(-1);

    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(expected.join("files")) {
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("expected entry: {e}"))
                .path();
            let name = path
                .file_name()
                .unwrap_or_else(|| panic!("expected file name"))
                .to_string_lossy()
                .to_string();
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            files.push((name, bytes));
        }
    }
    files.sort();
    RunOutput { exit_code, files }
}

/// Runs `exe` with `args` in `cwd` (which must already hold the sources) and
/// collects everything it produced.
pub(crate) fn run_process(exe: &str, args: &[String], cwd: &Path) -> RunOutput {
    let output = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run {exe}: {e}"));

    let mut files = Vec::new();
    collect_files(cwd, &mut files);
    files.sort();
    RunOutput {
        exit_code: output.status.code().unwrap_or(-1),
        files,
    }
}

/// Compares the two sides and returns a human-readable report of every
/// difference. Empty means identical. Only the exit code and the file set are
/// gated; console output is pasm's own (contract change log, 2026-12-08).
pub(crate) fn compare(expected: &RunOutput, actual: &RunOutput) -> String {
    use std::fmt::Write as _;

    let mut report = String::new();

    if expected.exit_code != actual.exit_code {
        let _ = writeln!(
            report,
            "exit code: expected {}, got {}",
            expected.exit_code, actual.exit_code
        );
    }

    for (name, expected_bytes) in &expected.files {
        let Some(actual_bytes) = actual.files.iter().find(|(n, _)| n == name).map(|(_, b)| b)
        else {
            let _ = writeln!(report, "missing file: {name}");
            continue;
        };
        if expected_bytes != actual_bytes {
            let _ = writeln!(
                report,
                "file {name}: expected {:?}, got {:?}",
                String::from_utf8_lossy(expected_bytes),
                String::from_utf8_lossy(actual_bytes)
            );
        }
    }
    for (name, _) in &actual.files {
        if !expected.files.iter().any(|(n, _)| n == name) {
            let _ = writeln!(report, "unexpected file: {name}");
        }
    }

    report
}
