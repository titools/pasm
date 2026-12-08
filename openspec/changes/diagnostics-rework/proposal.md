# Diagnostics rework

## Why

The owner has relaxed the parity policy on 2026-12-08 (see `PARITY-CONTRACT.md`, change
log), twice: console **diagnostic text** is no longer compared against the oracle at all,
and the oracle side-by-side harnesses are gone — the gate is artifacts, exit codes and the
created-file set. The oracle's one-line `file:line: Error: message` form carries no source
context and cannot show which operand or token failed, so error quality is now the poorest
part of the tool. This change converts that freedom into rustc-style diagnostics, a leaner
test tree, and a set of style and I/O cleanups — without touching anything the gate still
pins.

## What Changes

- Console gating shrinks to artifacts + exit code + created-file set. Console output —
  banner, summary, diagnostics — is pasm's own and is not compared. The recorded
  `expected/` trees keep the oracle's console text for the record; the harness stops
  reading it.
- **BREAKING** (console only): diagnostics render in one rustc-style format — the source
  line, a caret span, the level and message as a label, notes grouped, colors on a terminal,
  no colors when piped. The previous one-line form and the `PASM_ERROR_FORMAT` override are
  removed. Exit codes, artifacts and the CLI grammar are unchanged.
- Message wording is fully owned by pasm; there is no oracle wording catalogue to keep.
  Every message is pinned by a UI test (`tests/ui/`), rustc-style.
- The differential harness (`tests/differential.rs`, `PASM_ORACLE`) and the oracle
  comparisons in the property harness are removed. The property harness becomes oracle-free:
  generated-program invariants (determinism, well-formed artifacts, exit domain) plus a
  byte-soup robustness fuzzer. `examples/record.rs` stays — artifact expectations still come
  from the oracle.
- Style sweeps per the owner's conventions: imports (types by name, functions through their
  module), no redundant type annotations, no magic numbers, `rstest` `#[case]` where it
  beats hand-written loops, and primitive numeric conversions via `as` (lints updated).
- Lazy I/O: source files are read incrementally and artifacts are written incrementally
  instead of buffering whole files.
- NOT changed: artifacts, exit codes, file sets, acceptance of valid and invalid programs,
  the two-pass structure, the CLI grammar.

## Capabilities

- New Capabilities: none.
- Modified Capabilities:
  - `pru-assembler/cli` — `Diagnostic rendering` rewritten: one rustc-style format, message
    text owned by pasm, streams and stop behaviour unchanged.
  - `pru-assembler/pasm-compat` — `Byte-identical process behaviour` rewritten (artifacts +
    exit + files only); `Differential harness in three shapes` REMOVED and replaced by
    `Property harness`; `Normalizations are enumerated` REMOVED (console is not compared, so
    there are no normalizations).

## Impact

- `src/diag.rs` (spans, rendering), `src/main.rs` (output), `src/source.rs` (streaming
  reads), `src/artifacts.rs` (streaming writes), `tests/` (conformance gating, property
  rewrite, new `tests/ui/`), `Cargo.toml` (add `ariadne`, `rstest`; drop nothing required),
  lint configuration (`as` conversions allowed).
- The two `port_expected` corpus entries (`div_doc_d1_lsl_shift`, `syn_labels_long`) gate on
  artifacts + exit code; their recorded console text stays in the tree for the record.
