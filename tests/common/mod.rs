//! Shared by the conformance and differential harnesses: the manifest, the
//! expectation tree, and the two normalizations of `PARITY-CONTRACT.md` (the
//! usage-line program name and the banner block). Every normalization lives
//! here, in one reviewed place.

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

/// One corpus entry, as recorded in `manifest.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    /// Source files copied into the run directory, relative to the entry dir.
    pub(crate) sources: Vec<String>,
    /// `-z` runs: stdout is not compared (see `PARITY-CONTRACT.md`).
    #[serde(default)]
    pub(crate) no_stdout_compare: bool,
    /// Documented divergences (contract, "Documentation over the oracle"): the
    /// port's gate is `expected-port/` — the hand-recorded expectation the
    /// documentation requires — while `expected/` keeps the oracle's output for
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
    /// The oracle's recorded output (`expected/`).
    Oracle,
    /// The hand-recorded expectation the documentation requires
    /// (`expected-port/`), for documented divergences.
    Port,
}

impl ExpectationSource {
    pub(crate) fn dir_name(self) -> &'static str {
        match self {
            Self::Oracle => "expected",
            Self::Port => "expected-port",
        }
    }
}

impl From<&Entry> for ExpectationSource {
    fn from(entry: &Entry) -> Self {
        if entry.port_expected {
            Self::Port
        } else {
            Self::Oracle
        }
    }
}

/// One side of a comparison: the console output, the exit code, and every file
/// in the run directory (sources included — a stray file is a difference too).
#[derive(Debug, Clone)]
pub(crate) struct RunOutput {
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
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

/// Reads an expectation tree: `stdout.txt`, `stderr.txt`, `exit` and `files/`.
pub(crate) fn read_expectation(entry_dir: &Path, source: ExpectationSource) -> RunOutput {
    let expected = entry_dir.join(source.dir_name());
    let stdout = fs::read(expected.join("stdout.txt")).unwrap_or_default();
    let stderr = fs::read(expected.join("stderr.txt")).unwrap_or_default();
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
    RunOutput {
        stdout,
        stderr,
        exit_code,
        files,
    }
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
        stdout: output.stdout,
        stderr: output.stderr,
        exit_code: output.status.code().unwrap_or(-1),
        files,
    }
}

/// Compares the two sides and returns a human-readable report of every
/// difference. Empty means identical.
pub(crate) fn compare(entry: &Entry, expected: &RunOutput, actual: &RunOutput) -> String {
    use std::fmt::Write as _;

    let mut report = String::new();

    // Normalization 1: the banner block — the oracle's banner carries the TI
    // copyright; ours is `pasm <version>`. Both are reduced to `<banner>\n`.
    let expected_stdout = normalize_banner(&expected.stdout);
    let actual_stdout = normalize_banner(&actual.stdout);

    if !entry.no_stdout_compare && expected_stdout != actual_stdout {
        let _ = writeln!(
            report,
            "stdout: expected {:?}, got {:?}",
            String::from_utf8_lossy(&expected_stdout),
            String::from_utf8_lossy(&actual_stdout)
        );
    }
    // Normalization 2: the program name in the usage line comes from argv[0].
    if normalize_usage(&expected.stderr) != normalize_usage(&actual.stderr) {
        let _ = writeln!(
            report,
            "stderr: expected {:?}, got {:?}",
            String::from_utf8_lossy(&expected.stderr),
            String::from_utf8_lossy(&actual.stderr)
        );
    }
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

/// Replaces the banner block (the leading empty lines plus the lines up to the
/// first empty line) with a single marker line.
fn normalize_banner(stdout: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(stdout);
    let body = match text.find("\n\n") {
        Some(0) => match text[2..].find("\n\n") {
            Some(end) => &text[2 + end + 2..],
            None => "",
        },
        _ => &text[..],
    };
    let mut out = b"<banner>\n".to_vec();
    out.extend_from_slice(body.as_bytes());
    out
}

/// Replaces the program name in the `Usage: …` line with `<program>`.
fn normalize_usage(stderr: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(stderr);
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("Usage: ")
            && let Some((_, tail)) = rest.split_once(' ')
        {
            out.push_str("Usage: <program> ");
            out.push_str(tail);
            continue;
        }
        out.push_str(line);
    }
    out.into_bytes()
}
