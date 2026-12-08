//! Records the conformance corpus: runs the reference assembler (pasm 0.87)
//! manifest entry in a fresh directory and stores stdout, stderr, the exit code
//! and every produced file under `tests/fixtures/corpus/<name>/expected/`.
//!
//! over every corpus entry and writes the expected artifacts next to it.
//! The reference binary is never rebuilt here and never committed. Point
//! `PASM_ORACLE` points at the reference build (see
//! `macbuild`), e.g.:
//!
//! ```sh
//! PASM_ORACLE=/path/to/pasm.mac cargo run --example record
//! ```
//!
//! The recorded bytes are the definition of done; they are committed and never
//! regenerated on CI. Never feed the reference an input with an unterminated
//! `/*` comment — it loops forever (see `PARITY-CONTRACT.md`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code asserts with unwrap/expect"
)]
#![forbid(unsafe_code)]
#![expect(clippy::print_stdout, reason = "progress reporting for the maintainer")]
#![expect(clippy::print_stderr, reason = "usage errors go to stderr")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

const CORPUS_DIR: &str = "tests/fixtures/corpus";
const MANIFEST: &str = "tests/fixtures/corpus/manifest.toml";
const REFERENCE_TIMEOUT: Duration = Duration::from_secs(15);

/// One corpus entry; must stay in sync with the runner in
/// `tests/conformance/main.rs`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    args: Vec<String>,
    sources: Vec<String>,
    /// `-z` entries: the runner does not compare stdout. The recorder ignores
    /// it (it records stdout anyway), but the field must parse here too so the
    /// manifest stays one format for both tools.
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "the runner reads this field; the recorder only parses it"
    )]
    no_stdout_compare: bool,
    /// Documented divergences: the recorder still records the reference output
    /// into `expected/` (for the record); the hand-written gate lives in
    /// `expected-port/` and is read by the runner only.
    #[serde(default)]
    #[expect(
        dead_code,
        reason = "the runner reads this field; the recorder only parses it"
    )]
    port_expected: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    entry: Vec<Entry>,
}

struct RunOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_code: i32,
    files: Vec<(PathBuf, Vec<u8>)>,
}

// A maintainer tool, not a test: it prints its progress and installs no
// subscriber, so the printing lints are expected on the whole file.

// A maintainer tool, not a test: it prints its progress and installs no
// subscriber, so the printing lints are expected on the whole file.
fn main() {
    let Some(reference) = std::env::var_os("PASM_ORACLE").map(PathBuf::from) else {
        eprintln!("set PASM_ORACLE to the reference pasm 0.87 binary");
        std::process::exit(2);
    };
    if !reference.is_file() {
        eprintln!("PASM_ORACLE={} is not a file", reference.display());
        std::process::exit(2);
    }

    let manifest_text = fs::read_to_string(MANIFEST)
        .unwrap_or_else(|e| panic!("manifest readable at {MANIFEST}: {e}"));
    let manifest: Manifest =
        toml::from_str(&manifest_text).unwrap_or_else(|e| panic!("manifest parses strictly: {e}"));

    let mut recorded = 0usize;
    for entry in &manifest.entry {
        record_entry(&reference, entry);
        recorded += 1;
        println!("recorded {}", entry.name);
    }
    println!("done: {recorded} entries recorded into {CORPUS_DIR}/<name>/expected/");
    if recorded == 0 {
        eprintln!("the manifest lists no entries");
        std::process::exit(2);
    }
}

fn record_entry(reference: &Path, entry: &Entry) {
    let run_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    for source in &entry.sources {
        let from = Path::new(CORPUS_DIR).join(&entry.name).join(source);
        let to = run_dir.path().join(source);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .unwrap_or_else(|e| panic!("mkdir {}: {e}", parent.display()));
        }
        fs::copy(&from, &to).unwrap_or_else(|e| panic!("copy {source}: {e}"));
    }

    let output = run_reference(reference, &entry.args, run_dir.path(), &entry.name);

    let expected = Path::new(CORPUS_DIR).join(&entry.name).join("expected");
    fs::create_dir_all(expected.join("files"))
        .unwrap_or_else(|e| panic!("mkdir {}: {e}", expected.join("files").display()));
    fs::write(expected.join("stdout.txt"), &output.stdout)
        .unwrap_or_else(|e| panic!("write stdout.txt: {e}"));
    fs::write(expected.join("stderr.txt"), &output.stderr)
        .unwrap_or_else(|e| panic!("write stderr.txt: {e}"));
    fs::write(expected.join("exit"), format!("{}\n", output.exit_code))
        .unwrap_or_else(|e| panic!("write exit: {e}"));
    for (path, bytes) in &output.files {
        let to = expected.join("files").join(path);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .unwrap_or_else(|e| panic!("mkdir {}: {e}", parent.display()));
        }
        fs::write(&to, bytes).unwrap_or_else(|e| panic!("write {}: {e}", to.display()));
    }
}

/// Runs the reference binary with a hard timeout. It loops forever on malformed
/// input, so a run without a timeout is a bug in this recorder.
fn run_reference(reference: &Path, args: &[String], cwd: &Path, name: &str) -> RunOutput {
    let mut child = Command::new(reference)
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn the reference for {name}: {e}"));

    let deadline = Instant::now() + REFERENCE_TIMEOUT;
    loop {
        match child
            .try_wait()
            .unwrap_or_else(|e| panic!("wait for the reference on {name}: {e}"))
        {
            Some(status) => {
                let output = child
                    .wait_with_output()
                    .unwrap_or_else(|e| panic!("collect reference output for {name}: {e}"));
                let mut files = Vec::new();
                collect_files(cwd, &mut files);
                files.sort();
                return RunOutput {
                    stdout: output.stdout,
                    stderr: output.stderr,
                    exit_code: status.code().unwrap_or(-1),
                    files,
                };
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "the reference on {name} did not finish within {REFERENCE_TIMEOUT:?}: killed"
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn collect_files(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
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
                .to_path_buf();
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            out.push((relative, bytes));
        }
    }
}
