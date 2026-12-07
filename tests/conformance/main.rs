//! Conformance suite: replay the recorded corpus through the `pasm` binary and
//! compare stdout, stderr, exit code and every produced file byte-for-byte
//! against the recorded expectation.
//!
//! The corpus lives in `tests/fixtures/corpus/`: one directory per entry
//! (sources + `entry.toml`) plus the recorded `expected/` trees produced by the
//! oracle via `examples/record.rs`. See `PARITY-CONTRACT.md` for what may
//! differ.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Deserialize;

const CORPUS_DIR: &str = "tests/fixtures/corpus";
const MANIFEST: &str = "tests/fixtures/corpus/manifest.toml";

/// One corpus entry, as recorded in `manifest.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    args: Vec<String>,
    /// Source files copied into the run directory, relative to the entry dir.
    sources: Vec<String>,
    /// `-z` runs: stdout is not compared (see `PARITY-CONTRACT.md`).
    #[serde(default)]
    no_stdout_compare: bool,
    /// Documented divergences (contract, "Documentation over the oracle"): the
    /// port's gate is `expected-port/` — the hand-recorded expectation the
    /// documentation requires — while `expected/` keeps the oracle's output for
    /// the record.
    #[serde(default)]
    port_expected: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    entry: Vec<Entry>,
}

/// Which expectation tree gates an entry.
#[derive(Debug, Clone, Copy)]
enum ExpectationSource {
    /// The oracle's recorded output (`expected/`).
    Oracle,
    /// The hand-recorded expectation the documentation requires
    /// (`expected-port/`), for documented divergences.
    Port,
}

impl ExpectationSource {
    fn dir_name(self) -> &'static str {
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

/// The recorded expectation for one entry.
struct Expectation {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_code: i32,
    files: Vec<(String, Vec<u8>)>,
}

/// The acceptance gate: every corpus entry replays through the binary and must
/// match the recorded expectation exactly, modulo the contract's normalizations.
/// Red until the port lands (tasks 3.x) — that is the design, not a defect.
#[test]
fn corpus_matches_oracle_expectations() {
    let manifest_text = fs::read_to_string(MANIFEST)
        .unwrap_or_else(|e| panic!("manifest readable at {MANIFEST}: {e}"));
    let manifest: Manifest = toml::from_str(&manifest_text)
        .unwrap_or_else(|e| panic!("manifest parses strictly (deny_unknown_fields): {e}"));

    let pasm_exe = env!("CARGO_BIN_EXE_pasm");

    let mut compared = 0usize;
    let mut differences = 0usize;
    let mut first_difference: Option<String> = None;

    for entry in &manifest.entry {
        let entry_dir = Path::new(CORPUS_DIR).join(&entry.name);
        let expectation = read_expectation(&entry_dir, ExpectationSource::from(entry));
        let actual = run_entry(pasm_exe, &entry_dir, entry);

        let report = compare(entry, &expectation, &actual);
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

/// Runs the pasm binary on a fresh copy of the entry's sources.
fn run_entry(pasm_exe: &str, entry_dir: &Path, entry: &Entry) -> Expectation {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    for source in &entry.sources {
        let from = entry_dir.join(source);
        let to = run_dir.path().join(source);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .unwrap_or_else(|e| panic!("mkdir {}: {e}", parent.display()));
        }
        fs::copy(&from, &to).unwrap_or_else(|e| panic!("copy {source}: {e}"));
    }

    let output = Command::new(pasm_exe)
        .args(&entry.args)
        .current_dir(run_dir.path())
        .output()
        .unwrap_or_else(|e| panic!("run pasm for {}: {e}", entry.name));

    let mut files = Vec::new();
    collect_files(run_dir.path(), &mut files);
    files.sort();
    Expectation {
        stdout: output.stdout,
        stderr: output.stderr,
        exit_code: output.status.code().unwrap_or(-1),
        files,
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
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

/// Reads the expectation tree for an entry: `expected/`, or `expected-port/`
/// for documented divergences. Files under `files/` are the artifacts the run
/// produced; `expected-port/` may record none.
fn read_expectation(entry_dir: &Path, source: ExpectationSource) -> Expectation {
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
    Expectation {
        stdout,
        stderr,
        exit_code,
        files,
    }
}

/// Compares one entry and returns a human-readable report of every difference.
///
/// The normalizations below are the only ones in the whole suite; each one is an
/// acceptable difference listed in `PARITY-CONTRACT.md`.
fn compare(entry: &Entry, expected: &Expectation, actual: &Expectation) -> String {
    let mut report = String::new();

    // Normalization 1: the banner block — the oracle's banner carries the TI
    // copyright; ours is `pasm <version>`. Both are reduced to `<banner>\n`.
    let expected_stdout = normalize_banner(&expected.stdout);
    let actual_stdout = normalize_banner(&actual.stdout);

    if !entry.no_stdout_compare && expected_stdout != actual_stdout {
        report.push_str(&bytes_diff("stdout", &expected_stdout, &actual_stdout));
    }
    // Normalization 2: the program name in the usage line comes from argv[0].
    if normalize_usage(&expected.stderr) != normalize_usage(&actual.stderr) {
        report.push_str(&bytes_diff("stderr", &expected.stderr, &actual.stderr));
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
            report.push_str(&bytes_diff(name, expected_bytes, actual_bytes));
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

fn bytes_diff(what: &str, expected: &[u8], actual: &[u8]) -> String {
    let expected = String::from_utf8_lossy(expected);
    let actual = String::from_utf8_lossy(actual);
    let mut out = String::new();
    let _ = writeln!(out, "{what}: expected {expected:?}, got {actual:?}");
    for (line_no, (e, a)) in expected.lines().zip(actual.lines()).enumerate() {
        if e != a {
            let _ = writeln!(
                out,
                "  {what} line {}: expected {e:?}, got {a:?}",
                line_no + 1
            );
        }
    }
    out
}
