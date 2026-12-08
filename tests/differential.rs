//! Side-by-side differential harness: the same corpus inputs through the
//! oracle and the Rust port in one run, the outputs compared. This is the
//! bridge that catches what the recorded corpus missed; it retires with the
//! oracle (see `PARITY-CONTRACT.md`, "How parity is measured").
//!
//! Without `PASM_ORACLE` set, the check reports that it did not run instead of
//! failing for a reason the code cannot fix and instead of skipping silently:
//!
//! ```sh
//! PASM_ORACLE=/path/to/pasm.mac cargo test --test differential -- --nocapture
//! ```
//!
//! Documented divergences (contract, "Documentation over the oracle") compare
//! the port against its `expected-port/` gate, not against the oracle.

#![forbid(unsafe_code)]

#[path = "common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{ExpectationSource, compare, read_expectation, run_process};

/// Hard cap for one oracle run; the oracle loops forever on malformed input.
const ORACLE_TIMEOUT: Duration = Duration::from_secs(15);

#[test]
fn side_by_side_matches_the_oracle() {
    let Some(oracle) = std::env::var_os("PASM_ORACLE").map(std::path::PathBuf::from) else {
        let total = common::read_manifest().entry.len();
        println!(
            "side-by-side: PASM_ORACLE is not set, so the oracle could not be invoked: \
             {total} checks did not run (the recorded corpus still runs via `--test conformance`)"
        );
        return;
    };

    let manifest = common::read_manifest();
    let pasm_exe = env!("CARGO_BIN_EXE_pasm");

    let mut compared = 0usize;
    let mut differences = 0usize;
    let mut first_difference: Option<String> = None;

    for entry in &manifest.entry {
        let entry_dir = Path::new(common::CORPUS_DIR).join(&entry.name);

        // Documented divergences gate the port on `expected-port/`; the oracle
        // is always checked against its own recording, so a stale recording is
        // still caught on this machine.
        let oracle_expected = read_expectation(&entry_dir, ExpectationSource::Oracle);
        let port_expected = read_expectation(&entry_dir, ExpectationSource::from(entry));

        let oracle_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
        common::stage_sources(&entry_dir, entry, oracle_dir.path());
        let oracle_out = run_oracle(&oracle, &entry.args, oracle_dir.path(), &entry.name);

        let port_dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
        common::stage_sources(&entry_dir, entry, port_dir.path());
        let port_out = run_process(pasm_exe, &entry.args, port_dir.path());

        // The oracle against its own recording proves the recording is still
        // valid on this machine before the port is blamed for a difference.
        let oracle_report = compare(entry, &oracle_expected, &oracle_out);
        let port_report = compare(entry, &port_expected, &port_out);

        let mut report = String::new();
        if !oracle_report.is_empty() {
            let _ = writeln!(
                report,
                "note: the oracle no longer matches its own recording on `{}`:\n{oracle_report}",
                entry.name
            );
        }
        report.push_str(&port_report);

        compared += 1;
        if !report.is_empty() {
            differences += 1;
            if first_difference.is_none() {
                first_difference =
                    Some(format!("first difference on `{}`:\n{}", entry.name, report));
            }
        }
    }

    println!("side-by-side: {compared} inputs compared, {differences} with differences");

    if let Some(first) = first_difference {
        panic!("{first}");
    }
    assert!(
        compared != 0,
        "the manifest listed no entries: nothing was compared"
    );
}

/// Runs the oracle with a hard timeout: it loops forever on malformed input.
fn run_oracle(oracle: &Path, args: &[String], cwd: &Path, name: &str) -> common::RunOutput {
    let mut child = Command::new(oracle)
        .args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn oracle for {name}: {e}"));

    let deadline = Instant::now() + ORACLE_TIMEOUT;
    loop {
        match child
            .try_wait()
            .unwrap_or_else(|e| panic!("wait oracle for {name}: {e}"))
        {
            Some(status) => {
                let output = child
                    .wait_with_output()
                    .unwrap_or_else(|e| panic!("collect oracle output for {name}: {e}"));
                let mut files = Vec::new();
                common::collect_files(cwd, &mut files);
                files.sort();
                return common::RunOutput {
                    stdout: output.stdout,
                    stderr: output.stderr,
                    exit_code: status.code().unwrap_or(-1),
                    files,
                };
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("oracle for {name} did not finish within {ORACLE_TIMEOUT:?}: killed");
            }
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
}
