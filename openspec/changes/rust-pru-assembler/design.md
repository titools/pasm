# Design: rust-pru-assembler

## Context

TI pasm 0.87 is the reference implementation and the compatibility target. Its C sources
live upstream at
<https://github.com/beagleboard/am335x_pru_package/tree/master/pru_sw/utils/pasm_source>
— 8,864 lines across `pasm.c` (driver, two passes, line parsing, encoding, output writers),
`pasmpp.c` (preprocessor), `pasmexp.c` (expressions), `pasmop.c` (mnemonics and encoding),
`pasmdot.c` (dot commands), `pasmmacro.c` (macros), `pasmstruct.c` (structs), `path_utils.c`,
and the headers `pasm.h`, `pasmdbg.h`, `pru_ins.h`. The `macbuild` script compiles it into
`pasm.mac`, the oracle. Every behaviour this design relies on is indexed with line references
in `porting-notes/`.

Our only production use today is `-V3 -b` assembly of the scan-engine sources (see
`debugger/docs/design.md` §8.2).

This is a **port, governed by the `port-to-rust` skill**: a behaviour-preserving move and
nothing else. `PARITY-CONTRACT.md` is the definition of done.

## Goals / Non-Goals

**Goals:**

- Drop-in CLI (`pasm`) with pasm 0.87 flag and behaviour compatibility
- Library crate usable in-process from `build.rs` (no subprocess)
- Byte-identical stdout, stderr, exit code and artifacts against the recorded expectations,
  except for the acceptable differences and the documented divergences in `PARITY-CONTRACT.md`
- Cross-platform: macOS arm64, Linux x86_64, Linux aarch64
- A conformance suite that runs under `cargo test` with no oracle present, plus a
  side-by-side harness while the oracle is available
- Rust edition 2024, MSRV 1.88, latest stable dependency versions, no `unsafe`
- Published on crates.io

**Non-Goals:**

- Instructions pasm 0.87 itself does not support (ICSSG zero-overhead loops) — use TI `clpru`
- A linker, a richer C preprocessor than pasm's own, or `clpru` `.asm` syntax
- pView GUI compatibility beyond the `.dbg` byte format
- Interactive or incremental assembly
- **Any improvement to pasm's behaviour beyond errors that contradict TI documentation.**
  Friendlier messages, relaxed limits, `#if` — all go to the follow-up list in `PORTING.md`
  and ship only after parity is proven
- Switching the consumer's build to this crate: that is a separate change in the consumer's
  own repository

## Port decisions

### End state and seam

**End state A — replacement.** Nothing calls the result from C afterwards. The seam is a
process boundary: both implementations are invoked with identical `argv` in identical working
directories, and stdout, stderr, exit code and the resulting files are compared. No FFI, no
bindings, at any phase. Strategy: **whole-unit replacement** — the unit (one CLI tool) is
small enough to port and validate as one, with the differential harness running from the first
ported module.

### Phase sequence

| Phase                  | What it produces here                                                                                 | Ends when                                                                         |
| ---------------------- | ----------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| 1. Inventory and seam  | The porting notes, the parity contract, the audit of the oracle against TI documentation, this design | Done — the seam is a process invocation and the call sites are the corpus entries |
| 2. Characterize        | The recorded corpus: inputs and expectations from running `pasm.mac`                                  | Every behaviour class in the notes has a recorded entry, error paths included     |
| 3. Port leaf-first     | Rust modules in dependency order (below), each green on the corpus slice it serves                    | All modules ported                                                                |
| 4. Run both            | Side-by-side and property harnesses over the corpus                                                   | Every difference triaged; zero unacceptable differences                           |
| 5. Cut over and delete | The crate is published; the oracle remains only as a test-time generator                              | CI is green on the three targets and the change is archived                       |

Phase 2 comes **before** phase 3: expected values are recorded by running the oracle, never
read from its code. Phase 5 does not delete the upstream C — it is not ours — but it is never
shipped, linked, or kept as a runtime fallback.

### Two passes, exactly as pasm runs them

pasm processes every source file twice, and **both passes do the full work**: preprocessing,
expression evaluation, instruction encoding, and error reporting. They are not "layout then
emit". What differs:

- Pass 1 creates labels (pass 2 only looks them up), evaluates unknown labels as `0`, and is
  the only pass that prints `WARN1` and `INFO` diagnostics.
- Pass 2 alone writes artifacts and listings, enforces branch-range checks, and **stops the
  file at its first error**; it then reports `Offset changed between pass 1 and pass 2` unless
  the error fell on the last word.
- Error and warning counters are **cumulative**; exactly one `Pass 2 :` line is printed on a
  successful run.
- Equates, structs, macros and scopes are rebuilt from scratch in each pass; labels are not.

A single-pass design with fixups is rejected: it cannot reproduce the diagnostics or the
pass-2 abort, and the contract requires both.

### Port the behaviour, not the file layout

Parity is defined on observable behaviour, so the Rust structure follows Rust's ownership and
type rules rather than the C files. The notes are organised by C file only because that is
where the line references point. The Rust module map:

| Rust module  | Behaviour it owns                                                            | Source it ports                       |
| ------------ | ---------------------------------------------------------------------------- | ------------------------------------- |
| `source`     | reading bytes, logical lines, `file:line` attribution, include depth         | `pasmpp.c` file model, `path_utils.c` |
| `preprocess` | comments, continuation, `#` commands, equate substitution, conditional stack | `pasmpp.c`                            |
| `expr`       | the 10-operator, u32-wrapping evaluator and its pass asymmetry               | `pasmexp.c`                           |
| `r#struct`   | templates, `.assign`, scopes, `SIZE`/`OFFSET`, term rewriting                | `pasmstruct.c`                        |
| `r#macro`    | definition, parameters, substitution, expansion                              | `pasmmacro.c`                         |
| `isa`        | mnemonic lookup, version gating, operand encoding, word construction         | `pasmop.c`                            |
| `dot`        | the 20 dot commands                                                          | `pasmdot.c`                           |
| `assemble`   | the two passes, labels, dot-command dispatch, line assembly                  | `pasm.c` driver                       |
| `artifacts`  | the eight writers                                                            | `pasm.c` writers, `pasmdbg.h`         |
| `diag`       | `Diagnostic`, the report levels, cumulative counters, pasm rendering         | `Report()`                            |
| `cli`        | `clap` parsing, usage text, banner, exit code                                | `main()`                              |

A one-to-one file correspondence is a warning sign, not a goal. Not ported: file-scope
mutable globals (they become fields of an `Assembler` context threaded through the passes),
the dead code the notes identify (`Flags`, `ArgCnt`, `PA_FLG_*`, the unused `, bn` form),
workarounds for C's lack of arrays with a length, and every error of the C implementation that
contradicts TI documentation (the rows of the contract's "Documentation over the oracle").

### Documentation over the oracle

The oracle is the reference for behaviour that TI documents nowhere. Where TI's ISA
documentation and the oracle disagree, **the documentation wins**: the error of the C
implementation is not ported. The rule is deliberately narrow — instruction acceptance, operand
ranges and encodings, in `am335xPruReferenceGuide.pdf` and the TRM's ICSSG chapter. Everything
undocumented keeps the oracle as its reference, and a case where it is unclear which side is
wrong is recorded for joint review while the oracle's behaviour is ported. The audit is task
1.5; its output is the contract's divergence table.

### Encoding has no tables

`pasmop.c` holds one data table, the 72-entry mnemonic list `OpText[]`; instruction words are
built by hand per opcode. So the old decision "port the opcode tables verbatim" has nothing to
port. What is ported verbatim is the **algorithm** — version gate, then operand count, then
operand parsing, then OR of shifted unmasked fields — wherever it agrees with the documentation.
The mnemonic list and the per-version acceptance counts (V0 39, V1 45, V2 48, V3 69) are pinned
by unit tests against the oracle, adjusted by any documented divergence.

### Diagnostics are structured, rendered once

Internally a `Diagnostic { file, line, kind, message }` list with pasm's report levels as an
enum (`Error`, `Warn1`, `Warn2`, `Fatal`, `Info`, `Note`). Only `cli` renders, in pasm's exact
format (`basename:12: Error: …`, the blank-line framing of unlocated reports, stderr vs
stdout). The library returns `Diagnostics`; it never prints. Message wording is `MUST` match —
the strings are ported verbatim from the notes.

### Library API

```rust,ignore
pub fn assemble(opts: &Options) -> Result<Assembly, AssembleError>
```

`assemble` **writes the artifact files** next to `opts.output_base`, exactly as the CLI would,
so a `build.rs` consumer gets files it can use directly. `Assembly` carries the paths written
(in pasm's write order), the word count, and the warnings: pasm succeeds with warnings and
still writes its output, so warnings must survive a successful run — a plain
`Result<Artifacts, Diagnostics>` would lose them. `AssembleError` has two variants:
`Diagnostics`, when the run reported at least one error (I/O failures are among them, with
pasm's wording, because pasm reports a failed artifact open and continues), and `NoCode`, when
the source assembles to zero words — pasm exits 1 for that without printing anything.

The public surface is this function and its option, assembly and diagnostic types plus the
conventional derives — nothing more (`rust-api-design`: no grown API; `rust-errors`: no
`unwrap`, a real error type; `type-driven-design`: core version, report level and operand kind
are enums, not integers). Invalid states are unrepresentable where cheap: a `Diagnostic`
carries its level in the type.

### Debug output goes through `tracing`

Where pasm prints under `-z`, the library emits a `tracing` event — structured, with named
fields, at `debug` level — and never prints. Only the binary installs a subscriber: `-z` installs
one that writes to stdout, and without `-z` nothing is installed, so the default output is
byte-identical to the oracle's. The trace follows `tracing`'s own idioms (`rust-observability`):
its wording, format and position are an acceptable difference in the contract. Byte-for-byte
copying of pasm's trace lines is kept only where it costs no extra complexity.

### CLI on `clap`

`clap` is infrastructure. The compatibility target is the CLI contract, not the parsing
technique: clap's own help and error output is never printed. Guardrails and the three
accepted deviations on malformed invocations are in `dependencies.md`.

### One crate; the harness lives in its integration tests

`pasm` is a single package — library, binary, tests — with no Cargo workspace. The conformance
suite is integration tests, not a separate crate. This is deliberate: the unit of parity is one
process invocation, and `CARGO_BIN_EXE_pasm` (the path to the built binary) is available only
to integration tests of the package that defines the binary. From a second crate the harness
would have to locate the binary by hand.

| Piece                                            | Home                                                             |
| ------------------------------------------------ | ---------------------------------------------------------------- |
| Recorded-corpus runner                           | `tests/conformance/`                                             |
| Side-by-side and property harness                | `tests/differential.rs`                                          |
| Corpus: sources, manifest, recorded expectations | `tests/fixtures/corpus/`                                         |
| Recorder that runs the oracle                    | `examples/record.rs` — compiled by `cargo test`, never run by it |

The two process-level test targets declare `required-features = ["cli"]`, so
`cargo test --no-default-features` skips them instead of failing to compile. The package's
`include` allow-list (`src/`, `README.md`, `LICENSE`) keeps the documentation and the corpus
out of the published crate.

### Dependencies

Latest stable versions, infrastructure only. The library depends on `tracing` alone. `clap` and
`tracing-subscriber` belong to the binary, behind the default-on `cli` feature that the `[[bin]]`
requires. The harness crates — `serde`, `toml`, `tempfile`, `similar`, and `proptest` for the
property harness — are `[dev-dependencies]`, so a consumer of the library never builds them.
No third-party crate touches assembler semantics — the preprocessor, parser, evaluator,
encoding and artifact formats are hand-rolled. Rationale, versions and the parity guardrails:
`dependencies.md`.

### Publishing

The crate is published on crates.io. A `0.0.0` placeholder reserves the name; the first real
release is `0.1.0`, cut only when the recorded corpus is green. MSRV is 1.88 — a promise to
consumers, raised deliberately — while the toolchain pin tracks current stable for reproducible
development. The corpus is excluded from the package.

### Recorded posture

The `Rust posture` section of `AGENTS.md` is authoritative for edition, MSRV, the unsafe policy
(forbidden), the commands and the lint configuration; it wins over any skill default. This
repository deliberately keeps no separate `docs/agents/rust.md`.

## Risks / Trade-offs

- **Undefined behaviour in the oracle** (hang on unterminated `/*`, stack garbage in one
  message, stack overflow on a 64-character label) → cannot be matched; each is a dated row in
  the contract's "Not reproduced" table, never a silent narrowing.
- **The oracle contradicting TI documentation** → found only by the audit (task 1.5); a
  divergence missed there ships as a ported C error. The audit is done before `isa` is ported.
- **Pass asymmetries** (range checks only in pass 2, unknown labels evaluate to `0` in pass 1,
  the pass-2 abort) → the most likely source of silent drift; the corpus has one entry per
  asymmetry and the two-pass structure is not simplified.
- **Diagnostic attribution** (macro bodies report the invocation site; nested parentheses
  report without `file:line`) → pinned by corpus entries per case.
- **Platform-dependent C** (`char` signedness, shift counts ≥ 32, `dirname` on odd paths) →
  our three targets share signed `char`; shifts are masked to 5 bits and confirmed on Linux in
  task 4.4.
- **Oracle quirks mistaken for errors** → the contract's rule: documented ISA only, one row
  per divergence with a citation, unclear cases recorded rather than decided.

## Migration Plan

1. Land `pasm` with the recorded corpus green: zero unacceptable differences.
2. Publish `0.1.0` on crates.io.
3. The consumer switches its build to the library in a separate change, in its own repository.

## Open Questions

None open. The cases where the documentation and the oracle disagree are tracked in the
contract's "Documentation over the oracle" tables as task 1.5 fills them.
