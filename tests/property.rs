//! Property harness: generated, valid PRU programs, checked for
//! implementation invariants without a reference tool.
//!
//! The seed is fixed, so a failure is reproducible. For every generated
//! program the port must assemble twice with byte-identical artifacts and an
//! exit code of 0 or 1. A second property feeds arbitrary byte garbage to the
//! binary under a hard timeout: no panic, no hang, exit 0 or 1.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "test code asserts with unwrap/expect and reports with println"
)]
#![forbid(unsafe_code)]

/// The binary under test, as Cargo hands it to integration tests.
const PASM_BIN: &str = env!("CARGO_BIN_EXE_pasm");

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use proptest::prelude::*;
use proptest::test_runner::{Config as PropConfig, RngSeed, TestRunner};

/// Hard cap for one binary run; a hang is a failure, not something to wait out.
const RUN_TIMEOUT: Duration = Duration::from_secs(15);
/// The fixed seed: the same programs on every run.
const SEED: u64 = 0x5EED_0001;
/// Successful cases per run for each property.
const CASES: u32 = 40;

fn reg() -> impl Strategy<Value = u8> {
    0u8..32
}

fn byte_imm() -> impl Strategy<Value = u32> {
    0u32..256
}

fn word_imm() -> impl Strategy<Value = u32> {
    0u32..65536
}

/// One straight-line instruction.
fn instruction() -> impl Strategy<Value = String> {
    prop_oneof![
        (reg(), reg(), reg()).prop_map(|(d, s, t)| format!("add r{d}, r{s}, r{t}")),
        (reg(), reg(), byte_imm()).prop_map(|(d, s, i)| format!("add r{d}, r{s}, {i}")),
        (reg(), reg(), reg()).prop_map(|(d, s, t)| format!("sub r{d}, r{s}, r{t}")),
        (reg(), reg(), byte_imm()).prop_map(|(d, s, i)| format!("and r{d}, r{s}, {i}")),
        (reg(), reg(), reg()).prop_map(|(d, s, t)| format!("xor r{d}, r{s}, r{t}")),
        (reg(), reg(), 0u32..32).prop_map(|(d, s, i)| format!("lsl r{d}, r{s}, {i}")),
        (reg(), reg(), 0u32..32).prop_map(|(d, s, i)| format!("lsr r{d}, r{s}, {i}")),
        (reg(), word_imm()).prop_map(|(d, i)| format!("ldi r{d}, {i}")),
        (reg(), word_imm()).prop_map(|(d, i)| format!("mov r{d}, {i}")),
        (reg(), reg()).prop_map(|(d, s)| format!("not r{d}, r{s}")),
        (reg(), 0u32..32).prop_map(|(b, i)| format!("qbbs l1, r{b}.b0, {i}")),
        reg().prop_map(|d| format!("qbbs l1, r{d}, r{}", (d + 1) % 32)),
        Just("qba l1".to_owned()),
        Just("jmp l1".to_owned()),
    ]
}

/// A nested expression for `.codeword`, without division or shifts.
// The tuple strategies need one clone per `prop_oneof!` arm.
#[expect(
    clippy::redundant_clone,
    reason = "each prop_oneof arm owns its clone of the inner strategy"
)]
fn expression(depth: u32) -> BoxedStrategy<String> {
    if depth == 0 {
        prop_oneof![
            (0u32..1000).prop_map(|n| n.to_string()),
            reg().prop_map(|r| format!("&r{r}")),
        ]
        .boxed()
    } else {
        let inner = expression(depth - 1);
        let pair = (inner.clone(), inner.clone());
        prop_oneof![
            inner.clone(),
            reg().prop_map(|r| format!("-&r{r}")),
            (inner.clone(), inner.clone()).prop_map(|(a, b)| format!("({a}+{b})")),
            pair.clone().prop_map(|(a, b)| format!("({a}*{b})")),
            pair.clone().prop_map(|(a, b)| format!("({a}&{b})")),
            pair.clone().prop_map(|(a, b)| format!("({a}^{b})")),
            pair.prop_map(|(a, b)| format!("({a}|{b})")),
        ]
        .boxed()
    }
}

fn body(count: usize) -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(instruction(), count)
}

/// A complete `.p` source: a label, straight-line code, a forward jump, an
/// optional conditional, an optional macro and an optional `.codeword`.
fn program() -> impl Strategy<Value = String> {
    (
        0usize..8,
        prop::option::of(expression(2)),
        any::<bool>(),
        any::<bool>(),
        prop::option::of(0u8..4),
    )
        .prop_flat_map(|(count, expr, conditional, macro_def, origin)| {
            body(count)
                .prop_map(move |first| build(expr.clone(), conditional, macro_def, origin, first))
        })
}

/// Lays the generated pieces out as one source file.
fn build(
    expr: Option<String>,
    conditional: bool,
    macro_def: bool,
    origin: Option<u8>,
    first: Vec<String>,
) -> String {
    let mut out = String::new();
    if let Some(origin) = origin {
        let _ = writeln!(out, ".origin {}", u32::from(origin) * 8);
    }
    out.push_str("l0:\n");
    for line in first {
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str("jmp l1\n");
    out.push_str("l1:\n");
    if conditional {
        out.push_str("#define A\n#ifdef A\n");
        for line in ["add r1, r2, r3", "sub r4, r5, r6"].iter().take(2) {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("#else\n");
        for line in ["and r7, r8, 9", "xor r10, r11, r12"].iter().take(2) {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("#endif\n");
    }
    if macro_def {
        out.push_str(".macro m\n.mparam x\nmov r1, x\nmov r2, x\n.endm\nm r3\n");
    }
    if let Some(expr) = expr {
        let _ = writeln!(out, ".codeword {expr}");
    }
    out
}

#[test]
fn generated_programs_assemble_deterministically() {
    let pasm_exe = PASM_BIN;
    let config = PropConfig {
        cases: CASES,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..PropConfig::default()
    };
    let mut runner = TestRunner::new(config);

    runner
        .run(&program(), |source| {
            let first = run_binary(Path::new(pasm_exe), &source)?;
            let second = run_binary(Path::new(pasm_exe), &source)?;
            prop_assert_eq!(first.exit, second.exit);
            prop_assert_eq!(first.files, second.files);
            prop_assert!(
                first.exit == 0 || first.exit == 1,
                "exit code {} outside {{0, 1}} on:\n{source}",
                first.exit
            );
            Ok(())
        })
        .unwrap();
    println!("property: {CASES} generated programs checked (seed {SEED})");
}

/// Structured garbage: `#` lines, unbalanced comments, long tokens, invalid
/// UTF-8 — the binary must neither panic nor hang and must exit 0 or 1.
#[test]
fn byte_soup_never_panics_or_hangs() {
    let pasm_exe = PASM_BIN;
    let config = PropConfig {
        cases: CASES,
        rng_seed: RngSeed::Fixed(SEED ^ 0xB00B),
        failure_persistence: None,
        ..PropConfig::default()
    };
    let mut runner = TestRunner::new(config);

    let chunks = prop::collection::vec(
        prop_oneof![
            Just("#ifdef\n".to_owned()),
            Just("/* unterminated\n".to_owned()),
            Just("*/\n".to_owned()),
            Just("#endif extra\n".to_owned()),
            Just(".macro m\n.mparam x\n.endm\nm\n".to_owned()),
            Just("#define\n".to_owned()),
            Just("l:\n".to_owned()),
            Just("bogus 1, 2, 3\n".to_owned()),
            (0usize..300).prop_map(|n| format!("{}:\n", "L".repeat(n))),
            prop::collection::vec(any::<u8>(), 1..80).prop_map(|mut bytes| {
                bytes.push(b'\n');
                String::from_utf8_lossy(&bytes).into_owned()
            }),
        ],
        1..12,
    );
    runner
        .run(&chunks, |garbage| {
            let garbage = garbage.concat();
            let out = run_binary(Path::new(pasm_exe), &garbage)?;
            prop_assert!(
                out.exit == 0 || out.exit == 1,
                "exit code {} on garbage input:\n{garbage}",
                out.exit
            );
            Ok(())
        })
        .unwrap();
    println!(
        "property: {CASES} byte-soup inputs checked (seed {})",
        SEED ^ 0xB00B
    );
}

/// The collected result of one binary run.
struct RunOutcome {
    exit: i32,
    files: Vec<(String, Vec<u8>)>,
}

/// Writes `source` into a fresh directory, runs the binary with the fixed
/// argument list, and collects everything the run left behind.
fn run_binary(exe: &Path, source: &str) -> Result<RunOutcome, TestCaseError> {
    let dir = tempfile::tempdir().map_err(|e| TestCaseError::fail(format!("temp dir: {e}")))?;
    fs::write(dir.path().join("m.p"), source)
        .map_err(|e| TestCaseError::fail(format!("write m.p: {e}")))?;
    let args = ["-V3", "-b", "-c", "-l", "-d", "m.p", "out"];
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| TestCaseError::fail(format!("spawn {}: {e}", exe.display())))?;

    let deadline = Instant::now() + RUN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = child.wait_with_output();
                let mut files = Vec::new();
                collect_files(dir.path(), &mut files);
                files.sort();
                return Ok(RunOutcome {
                    exit: status.code().unwrap_or(-1),
                    files,
                });
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TestCaseError::fail(format!(
                    "{} did not finish within {RUN_TIMEOUT:?}",
                    exe.display()
                )));
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(TestCaseError::fail(format!("wait: {e}"))),
        }
    }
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
