# Design: diagnostics rework

## Context

The owner relaxed the parity policy on 2026-12-08, in two steps: console **diagnostic text**
is no longer compared against the oracle, and the oracle side-by-side harnesses are removed —
the gate is artifacts, exit codes and the created-file set (`PARITY-CONTRACT.md`, change
log). Everything the gate still pins stays byte-exact, and the suite must still fail on a
wrong encoding word. This change converts the freedom into rustc-style diagnostics, a leaner
test tree, and style/I/O cleanups.

## Goals and non-goals

Goals: one rustc-style rendering with spans; message wording owned by pasm; UI tests per
message; oracle-free property harness with robustness fuzzing; style sweeps (imports,
annotations, magic numbers, `rstest`, `as` casts); streaming I/O.

Non-goals: token-granular spans (later `logos` rework); any new CLI flag; changes to
artifacts, exit codes, file sets, acceptance of programs, the two-pass structure, or the CLI
grammar; removing the oracle as the source of artifact expectations (`examples/record.rs`
stays).

## Decisions

### 1. The gate, after the removals

`tests/conformance/` compares artifacts, exit code and the created-file set. Recorded
`stdout.txt`/`stderr.txt` stay in `expected/` for the record but are not read. The banner,
`Pass N :` summary and writing line move from "pinned" to "owned" — their semantics are
covered by unit tests on `Diagnostics` instead of process-level gating. The two
`port_expected` entries keep gating artifacts + exit.

### 2. Rendering: rustc-style, single format

- `ariadne` renders: level + message, a `--> basename:line:column` line, the source line,
  a caret span (line-granular), notes grouped under the primary diagnostic. Colors via
  `std::io::stderr().is_terminal()`; no escapes into pipes or files.
- The one-line `gnu` form and `PASM_ERROR_FORMAT` are removed — they existed to mirror the
  oracle, and we live our own life now. Scripts that parse console text break; that is the
  documented **breaking** change (console only). Machine-readable facts remain parseable
  from the `-->` line.
- The previous two-format + env-var design from the first draft of this change is dropped.

### 3. Spans: line-granular now, via a source-line registry

Threading spans through every parser is the lexer rework's job. Instead, `Diagnostics`
keeps a small registry: the engine registers each expanded logical line
(`file`, `line`, `bytes`) before parsing it, and a diagnostic with a location looks its line
up at render time. The span covers the trimmed line. Driver-level and `[CommandLine]`
diagnostics render without a snippet. Registry memory is bounded by the line count; the
16 K-word program bound keeps it trivial.

### 4. Messages: owned, pinned by UI tests

No oracle catalogue is kept for wording. Wording changes follow one rule: a message may
change only together with its UI test (`tests/ui/<case>.p` + checked-in expected stderr,
colorless). `porting-notes/` stays as the historical reference for what the oracle printed;
it no longer constrains us.

### 5. Harness removals

- `tests/differential.rs` deleted; `PASM_ORACLE` machinery deleted with it.
- `tests/property.rs` rewritten oracle-free: seeded generator of valid programs asserting
  determinism (two runs byte-identical), well-formed artifacts (`.bin` length = `4 × words`,
  `.img` line count = words), exit ∈ {0, 1}; plus a byte-soup fuzzer with a hard timeout.
- `examples/record.rs` stays: artifact expectations still come from running the oracle.
- `tests/common/mod.rs` shrinks to manifest/expectation/file-set reading plus the
  artifacts+exit+files comparison. The recorded console files are no longer read.

### 6. Style sweeps (owner conventions, 2026-12-08)

- Imports: types imported by name, functions called through their module
  (`use crate::dot;` → `dot::dot_command(..)`); traits as `use … as _;`.
- No type annotations the compiler infers; public signatures stay annotated.
- No magic numbers: domain constants (`const ERROR_CAP: u32 = 25;` and friends).
- `rstest` `#[case]` replaces hand-written case loops where it wins (operand tables, parser
  cases, CLI cases).
- Primitive numeric conversions use `as` (`u32 as u16`, `byte as char`); the
  `as_conversions`/`cast_*` lints move to allow in `[lints.clippy]`. `From`/`Into` remain
  for non-primitive conversions. Sweep: replace numeric `from`/`try_from` call sites.

### 7. Lazy I/O

- Reads: `SourceReader` gains a `BufReader`-based path constructor; `api::assemble` and
  include handling stop buffering whole files. The byte semantics (`0xFF` EOF, `\r`
  skipping, lazy line counting) are preserved and pinned by the existing source tests,
  adapted to the streaming constructor.
- Writes: artifact writers write to a `BufWriter<File>` as they generate instead of building
  a whole `String`/`Vec<u8>`; `.txt` re-reads sources through a streaming cursor. Sizes are
  small (≤ 64 KiB images), so this is hygiene and consistency, not a performance fix.

## Risks

- UI tests make wording changes cheap but noisy: every reword must update its snapshot.
  Mitigation: a runner that prints a diff and a make-target style command
  (`UPDATE_EXPECTED=1`-style env) to bless new snapshots deliberately.
- `ariadne` output depends on char widths; tests fix the char count and disable wrapping
  differences; non-UTF-8 source bytes render through lossy conversion (documented).
- Removing console gating weakens the `Report()`-semantics net. Mitigation: the summary
  counters keep unit tests on `Diagnostics` (per-pass drop-before-count, abort cap),
  unchanged in this change.

## Migration plan

Order: gating shrink → harness removals → sweeps (`as`, imports, annotations, magic
numbers, `rstest`) → spans → renderer → UI tests → lazy I/O → docs. The corpus stays green
throughout because the gate never looks at console bytes.

## Open questions

- A `--error-format`-style flag is unnecessary while there is only one format; revisit only
  if a machine-readable mode is ever needed.
