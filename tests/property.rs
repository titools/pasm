//! Property harness: generated, valid PRU programs assembled by both the
//! oracle and the port, compared byte for byte.
//!
//! The seed is fixed, so a failure is reproducible. The generator stays inside
//! behaviour both implementations agree on: D1 shift immediates are kept in
//! 0–31, `CLR`/`SET`/bit-branch immediates stay in the oracle's 0–31 range,
//! comments are `//` only, and includes are not generated.
//!
//! Without `PASM_ORACLE` the property reports that it did not run.

#![forbid(unsafe_code)]

#[path = "common/mod.rs"]
mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use proptest::prelude::*;
use proptest::test_runner::{Config as PropConfig, RngSeed, TestRunner};

/// Hard cap for one oracle run; the oracle loops forever on malformed input.
const ORACLE_TIMEOUT: Duration = Duration::from_secs(15);
/// The fixed seed: the same programs on every run.
const SEED: u64 = 0x5EED_0001;
/// Successful cases per run. Each case invokes both implementations.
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

/// One straight-line instruction both implementations encode identically.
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
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "one flag per optional generated section"
)]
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
fn generated_programs_match_the_oracle() {
    let Some(oracle) = std::env::var_os("PASM_ORACLE").map(std::path::PathBuf::from) else {
        println!(
            "property: PASM_ORACLE is not set, so {CASES} generated programs were not compared"
        );
        return;
    };
    let pasm_exe = env!("CARGO_BIN_EXE_pasm");
    let config = PropConfig {
        cases: CASES,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..PropConfig::default()
    };
    let mut runner = TestRunner::new(config);

    runner
        .run(&program(), |source| {
            let oracle_out = run_one(&oracle, &source);
            let port_out = run_one(Path::new(pasm_exe), &source);
            let entry = common::Entry {
                name: "property".to_owned(),
                args: Vec::new(),
                sources: Vec::new(),
                no_stdout_compare: false,
                port_expected: false,
            };
            let report = common::compare(&entry, &oracle_out, &port_out);
            prop_assert!(
                report.is_empty(),
                "the port differs on:\n{}\n{report}",
                source
            );
            Ok(())
        })
        .unwrap();
}

/// Writes `source` into a fresh directory, runs `exe` with the fixed argument
/// list, and collects everything the run left behind.
fn run_one(exe: &Path, source: &str) -> common::RunOutput {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir: {e}"));
    std::fs::write(dir.path().join("m.p"), source).unwrap_or_else(|e| panic!("write m.p: {e}"));
    let args = ["-V3", "-b", "-c", "-l", "-d", "m.p", "out"];
    let mut child = Command::new(exe)
        .args(args)
        .current_dir(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {}: {e}", exe.display()));

    let deadline = Instant::now() + ORACLE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child
                    .wait_with_output()
                    .unwrap_or_else(|e| panic!("output: {e}"));
                let mut files = Vec::new();
                common::collect_files(dir.path(), &mut files);
                files.sort();
                return common::RunOutput {
                    stdout: output.stdout,
                    stderr: output.stderr,
                    exit_code: status.code().unwrap_or(-1),
                    files,
                };
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "{} did not finish within {ORACLE_TIMEOUT:?}: killed",
                    exe.display()
                );
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("wait: {e}"),
        }
    }
}
