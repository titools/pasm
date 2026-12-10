# AGENTS.md

Guidance for AI coding agents working in this repository. Read this before making changes.

## What this project is

`pasm` is a Rust reimplementation of **TI pasm 0.87**, the last standalone assembler for the
PRU (Programmable Real-time Unit) cores of TI Sitara processors. It targets PRU core versions
V0–V3 and is a single crate with two targets:

- **Library** — `pasm::Options::new(..)..assemble() -> Result<Assembly, AssembleError>` (a
  `cc`-style builder), which writes the artifact files, so a consumer's `build.rs` assembles
  `.p` sources in-process (no subprocess, no `PATH` lookup).
- **Binary** — the `pasm` CLI, a drop-in replacement for the TI binary: same flags, same input
  language, same output artifacts.

The bar is exact compatibility, not "close enough": for every corpus entry, every artifact,
the exit code, the file set and the pinned console lines (banner, `Pass N :` summary,
writing line) MUST be byte-identical to what pasm 0.87 produces, except where TI's
documentation says otherwise. Console **diagnostic text** is no longer gated byte-for-byte —
the owner relaxed it on 2026-08-12 and `diagnostics-rework` implemented the new gating; the
diagnostics are owned by pasm and rendered rustc-style. The definition of done is
[`PARITY-CONTRACT.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/PARITY-CONTRACT.md).

The motivating consumer is the PB2 scan-engine firmware, which is assembled with the original
pasm 0.87 binary today.

## Current status

Implementation is complete and the first change is archived.

- Eight changes are implemented and archived: the port itself, then
  [`diagnostics-rework`](openspec/changes/archive/2026-12-08-diagnostics-rework/),
  `elf-output`, `lexer-rework`, `clpru-dialect`, `academy-corpus`, `clpru-include-bss`,
  [`clpru-conditional`](openspec/changes/archive/2026-12-08-clpru-conditional/),
  [`clap-cli`](openspec/changes/archive/2026-12-08-clap-cli/) and
  [`clpru-eval-fragments`](openspec/changes/archive/2026-12-09-clpru-eval-fragments/) — rustc-style
  diagnostics, ELF objects (`-e`), the logos tokenizer, the TI `clpru` dialect with
  conditional assembly, substitution symbols and string functions, the academy corpus, and the
  clap-based CLI. Console gating is reduced
  to artifacts/exit/file set; oracle harnesses are removed; `tests/ui/` pins every diagnostic.
- All 39 tasks in
  [`tasks.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/tasks.md) are done; the
  99-entry recorded corpus passes byte for byte through the binary (artifacts, exit codes,
  file sets), the open-pru academy labs assemble cleanly, and `cargo test` passes with no TI
  toolchain installed.
- `openspec/specs/pru-assembler/` holds the five capability specs, merged on archive.
- The planning artifacts, the parity contract, the porting notes and `AUDIT.md` are under
  [`openspec/changes/archive/2026-12-08-rust-pru-assembler/`](openspec/changes/archive/2026-12-08-rust-pru-assembler/).
- The crate is at **0.6.1**; 0.4.0 shipped in 2026-12, 0.1.0 was published on crates.io on 2026-12-08. A change that
  alters the package bumps the version; registry publishing stays the owner's step.
- New behavior goes through a new OpenSpec change.

## Repository layout

```text
.
├── openspec/
│   ├── config.yaml                   # schema: spec-driven; all artifacts in English
│   ├── changes/
│   │   └── archive/
│   │       └── 2026-12-08-rust-pru-assembler/  # planning, contract, notes, audit
│   │           ├── proposal.md
│   │           ├── design.md
│   │           ├── tasks.md          # 39 tasks, all done
│   │           ├── PARITY-CONTRACT.md
│   │           ├── dependencies.md
│   │           ├── AUDIT.md
│   │           └── porting-notes/
│   └── specs/
│       └── pru-assembler/            # the capability specs, merged on archive
│           ├── cli/spec.md
│           ├── source-language/spec.md
│           ├── isa-encoding/spec.md
│           ├── output-artifacts/spec.md
│           └── pasm-compat/spec.md
├── Cargo.toml                        # the pasm package: lib + bin, 0.6.1
├── src/                              # lib.rs, main.rs (thin wrapper)
├── docs/                             # diagnostics.md — the generated code catalog
├── tests/                            # conformance, property, library, ui
├── examples/                         # record.rs — records corpus expectations
├── .github/workflows/                # ci.yml, release.yml
├── AGENTS.md
├── LICENSE                           # MIT
└── README.md
```

## Where the truth lives

| Need to know                                                                              | Read                                                                                                                  |
| ----------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| Why the project exists, what is in scope                                                  | [`proposal.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/proposal.md)                                   |
| Architecture decisions, risks, migration plan                                             | [`design.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/design.md)                                       |
| What was built, in which order, and how it was verified                                   | [`tasks.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/tasks.md)                                         |
| Flags, file naming, diagnostics, exit codes                                               | [`cli/spec.md`](openspec/specs/pru-assembler/cli/spec.md)                                                             |
| Preprocessor, labels, dot commands, expressions, macros, operand syntax                   | [`source-language/spec.md`](openspec/specs/pru-assembler/source-language/spec.md)                                     |
| Core versions V0–V3, instruction and operand encoding                                     | [`isa-encoding/spec.md`](openspec/specs/pru-assembler/isa-encoding/spec.md)                                           |
| `.bin`, `.img`, `_bin.h`, `.bi`, listings, `.dbg` formats                                 | [`output-artifacts/spec.md`](openspec/specs/pru-assembler/output-artifacts/spec.md)                                   |
| Golden corpus, harness gating, triage rules                                               | [`pasm-compat/spec.md`](openspec/specs/pru-assembler/pasm-compat/spec.md)                                             |
| What "done" means; differences that are and are not acceptable; what the oracle cannot do | [`PARITY-CONTRACT.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/PARITY-CONTRACT.md)                     |
| How TI pasm 0.87 actually behaves                                                         | [`porting-notes/`](openspec/changes/archive/2026-12-08-rust-pru-assembler/porting-notes/), then the upstream C source |
| Where the oracle contradicts TI's documentation                                           | [`AUDIT.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/AUDIT.md) — divergence and to-resolve tables      |
| Which third-party crates, at which version, and why                                       | [`dependencies.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/dependencies.md)                           |
| Edition, MSRV, unsafe policy, lint levels, commands                                       | the Rust posture section below                                                                                        |

If this file and a spec disagree, the spec wins — fix this file.

## This is a port, not a rewrite

The work follows the `port-to-rust` skill (installed globally, with `port-from-c`,
`rust-testing` and `rust-code-review`). Its rules bind every session here:

- **The parity contract is the definition of done.** `PARITY-CONTRACT.md` is edited only by its
  owner, in one place, with a dated change-log line.
- **A port changes no behaviour — with one exception.** Where the C implementation
  contradicts TI's ISA documentation, the documentation wins: the error is not ported. Every
  such divergence is a dated row in the contract's divergence table with a citation. Any
  other improvement goes to the follow-up list in the Roadmap below, never into the same
  commit. Since the owner's 2026-12-08 decisions, this discipline applies to **flags and
  output artifacts only**: console output is pasm's own (see Compatibility).
- **Expected artifact expectations come from running the oracle** (`examples/record.rs`),
  never from reading its code. Every new test is seen failing before it is accepted.
- **Parity is about behaviour, not structure.** A Rust module that mirrors a C file one-to-one
  is a warning sign; port the behaviour and let Rust's types carry it.
- Every difference report states its denominator: inputs compared, differences found, checks
  that did not run.

## Workflow: OpenSpec (spec-driven)

Development is spec-first with the OpenSpec CLI.

1. **Implement the active change.** `openspec list` shows it;
   `openspec instructions apply --change <name>` prints the context files and the task list.
   Read them, then work through `tasks.md` top to bottom. Each task ends with a verification
   clause ("…and verify: …") — that clause is the task's acceptance test; add it as a test
   alongside the code, and mark the task `[x]` only once it has been seen failing and then
   passing. Pause and ask when blocked.
2. **Propose new behavior as a change, not as a drive-by edit.**
   `openspec new change <name>`, then author the artifacts in schema order — `proposal` →
   `specs` → `design` → `tasks` — loading per-artifact guidance with
   `openspec instructions <artifact> --change <name>`. Run `openspec list --specs` to see the
   existing capability inventory before naming a capability, and
   `openspec validate <name> --strict` before implementing.
3. **Archive when every task is complete.**
   `openspec instructions archive --change <name>` first, then
   `openspec archive <name>`, which merges the spec deltas into
   `openspec/specs/pru-assembler/*/spec.md`.

Writing rules from `openspec/config.yaml`:

- All artifacts are written in English. Keep OpenSpec structural headings and the `SHALL` /
  `MUST` keywords in English.
- Proposals reference `debugger/docs/design.md` for project context instead of restating it.

## Commands

```sh
# OpenSpec
openspec list                                   # active changes (--specs: main specs)
openspec status --change <name>                 # artifact and task progress
openspec show <name>                            # print a change or spec
openspec validate <name> --strict               # validate (--all, --changes, --specs)
openspec instructions apply --change <name>

# Publishing

cargo publish # NEVER run this — publishing to crates.io is the owner's step; agents stop at `cargo publish --dry-run`

# Rust
cargo build
cargo test                                      # must pass with no TI toolchain installed
cargo clippy --all-targets --all-features
cargo fmt --check
```

Always run commands with a timeout (`timeout_ms` in the terminal tool), never unbounded.
In particular the oracle binary `pasm.mac` **loops forever** on malformed input — an
unterminated `/*` comment at end of file is enough (`pasmpp.c:571–580`) — and a corpus-wide
`cargo test` can take minutes. The timeout is a tool parameter, so set it on every call.

## Rust posture

This section is authoritative for this repo: every agent working here reads it before running
a verification step, and it takes precedence over any default a skill would otherwise assume.
It replaces the `docs/agents/rust.md` that `setup-rust-skills` expects — posture changes are
recorded here, never in a second file.

| Fact          | Value              | Source                                          |
| ------------- | ------------------ | ----------------------------------------------- |
| Edition       | 2024               | `Cargo.toml`                                    |
| MSRV          | 1.88               | `Cargo.toml` `rust-version` (clippy reads it)   |
| Toolchain     | current stable     | no pin file; CI installs a fixed version        |
| Async runtime | none               | an assembler is batch and single-threaded       |
| `no_std`      | no — std is linked | `src/lib.rs`                                    |
| Unsafe policy | forbidden          | `#![forbid(unsafe_code)]` in `src/lib.rs`       |
| Numeric casts | `as` on primitives | owner decision, 2026-12-08; see Lint and format |

MSRV 1.88 is verified, not only declared: `cargo +1.88.0 build` passes. `--all-features` is
meaningful: no — the only feature, `cli`, adds the binary's
dependencies and does not change the library's public API.

Tooling: `cargo audit` — run in CI. `cargo hack --feature-powerset check` — not needed, no
feature matrix. `cargo udeps` — not installed. `cargo miri test` — not applicable, no `unsafe`.

**Lint and format.** There is no lint configuration: no `[lints]` in `Cargo.toml`, no
`clippy.toml`, no `rustfmt.toml` (the rustfmt defaults already match this repo, and the
edition rides `Cargo.toml`). Clippy runs at its default lint set with `-D warnings` in CI,
and the code carries no `#[allow]`/`#[expect]` suppression attributes — when a default lint
fires, fix the code. Test code may use `unwrap`/`expect` and `println!` freely: those lints
are not enabled.

**Numeric casts.** Owner decision (2026-12-08): primitive conversions use `as`
(`u32 as u16`, `byte as char`), never `from`/`try_from`/`Into` on primitive pairs; silent
narrowing is accepted. `From`/`Into`/`TryFrom` remain the tools for non-primitive
conversions (domain types, strings).

**Shape.** The library never prints: debug output goes through `tracing` events, and only the
binary installs a subscriber (`-z`). Raw bytes are handled with `[u8; N]`, `Vec<u8>` and
wrapping arithmetic, never pointer casts.

**Skills.** Work with the `rewrite-rs/skills` set: `port-to-rust` runs first and stays running,
`port-from-c` maps the constructs, `rust-testing` owns the test design,
`rust-observability` governs the `tracing` events, `rust-code-review` runs before merge. Run
`rust-skills-map` when unsure which skill owns a decision.

## Hard constraints

These come from the spec deltas and `design.md`. They are requirements, not preferences.

### Compatibility

- For every corpus entry, every artifact (`.bin`, `.bib`, `.img`, `_bin.h`, `.bi`, `.lst`,
  `.txt`, `.dbg`), the exit code and the set of created files MUST be byte-identical to the
  recorded expectation, except for the acceptable differences and documented divergences in
  `PARITY-CONTRACT.md`. Console output — banner, summary, diagnostics — is owned by pasm and
  is not compared (owner decisions of 2026-12-08; `diagnostics-rework` implements the
  gating).
- Diagnostic **streams** stay as they are: errors, warnings and fatal errors on stderr,
  notes on stdout, the same stop-on-abort behaviour. Message wording and rendering are
  rustc-style and fully owned by pasm (no oracle catalogue); every message needs a UI test.
- Listings are compared byte-for-byte; column layout and header text do not differ.
- Output MUST be deterministic: the same input, flags and assembler version give byte-identical
  results across runs and across macOS arm64, Linux x86_64 and Linux aarch64.
- A failed assembly leaves exactly the files pasm leaves: with `-l`, an empty or partial
  `.lst`; never any other artifact. The exit code is 1, also for a zero-word program.
- Behaviour the oracle cannot deliver (it hangs or corrupts memory) is listed in the contract's
  "Not reproduced" table with a dated decision. That table is the only place a deviation lives.

### Fidelity over elegance

Where pasm 0.87 is quirky, the quirk is the spec — unless TI documents otherwise.

- **Two full passes, like pasm.** Both passes preprocess, evaluate, encode and report. Pass 1
  creates labels and treats unknown labels as 0; pass 2 alone writes output, enforces branch
  ranges, and stops the file at its first error. Counters are cumulative and one `Pass 2 :`
  line is printed. Do not replace this with single-pass plus fixups. A one-pass rewrite was
  considered and rejected (owner decision, 2026-12-09, deviation permitted only if simpler):
  the language evaluates full expressions over labels, and pass-2-wins re-evaluation of
  conditionals and equates is unobservable to a fixup pass, so the fixup machinery would cost
  more than the pass loop it replaces.
- **Port the behaviour, not the file layout.** `pasmop.c` has no encoding tables — one mnemonic
  list, `OpText[]`, and words built by hand. The notes are indexed by C file only so line
  references resolve.
- **Hand-rolled preprocessor, parser and evaluator.** Port `pasmpp.c` and `pasmexp.c` logic
  rather than using regexes or a parser crate. Third-party crates are acceptable for
  infrastructure, never for semantics.
- **Expressions** are u32 wrapping arithmetic with exactly ten binary operators, evaluated in
  both passes; shift counts are masked to their low five bits. The clpru conditional path
  adds the comparison tier (`expression_clpru`); the pasm dialect keeps its ten.
- **Under-documented formats** (`.dbg`): port the writer from the C source and copy the oracle
  bit-for-bit. It is deterministic per invocation.
- **Quirks kept intact**, so a later cleanup does not erase them:

  | Quirk                                                                      | Where                           | Why kept                                                               |
  | -------------------------------------------------------------------------- | ------------------------------- | ---------------------------------------------------------------------- |
  | Default origin 8, with a warning off V0, and the V0 legacy `JMP #0x9` word | `assemble.rs` `validate_offset` | The oracle's lazy origin, and its listing                              |
  | Labels and `.origin` move the address the next word gets                   | `assemble.rs`, `.lst`           | Listings and `.dbg` label offsets depend on it                         |
  | Pass-1 unknown labels read 0; pass 2 reports `Not found`                   | `expr.rs`                       | Forward references need the asymmetry                                  |
  | `.txt` counts the phantom record at address 0 and over-runs by one line    | `artifacts.rs` `list_source`    | `GetInfoFromAddr`'s `AddrOffset == address` test and `PrintLine`'s EOF |
  | `.dbg` labels in reverse creation order; gap words keep `AddrOffset = 0`   | `artifacts.rs` `write_debug`    | The oracle walks its prepended list and copies the zeroed array        |
  | Dot commands inside a `.macro` body are silently dropped                   | `macro.rs` `macro_body_line`    | The oracle stores only non-dot lines                                   |
  | A repeated `-C` overwrites in place, keeping the earlier tail              | `main.rs` `parse`               | The oracle copies into a zeroed global without clearing it             |
  | `-I` with nothing attached registers an empty directory                    | `main.rs`, `include.rs`         | The oracle's `new_dir[strlen-1]` reads before its buffer               |
  | `#include` opens nested files inline; `OpenFiles` warns above 10           | `assemble.rs` `do_include`      | Recursion and file indices are observable in `.dbg` and warnings       |

### Conformance suite

- The recorded corpus runs under plain `cargo test` and passes with no TI toolchain installed.
  Expectations are committed, never generated on CI.
- The harness gates artifacts, the exit code and the created-file set — nothing else.
  There is no side-by-side oracle harness and no console comparison: pasm owns its console
  output (owner decisions of 2026-12-08; the oracle is invoked only by
  `examples/record.rs` to record artifact expectations).
- The suite must fail when one instruction encodes a wrong word. Never weaken the runner, add
  an undocumented normalization, or exclude an input to get a green build.
- Changing the corpus, an expectation, or the contract is a spec-level change: it needs an
  OpenSpec change that records the regeneration steps.
- Diagnostics are covered rustc-style: `tests/ui/` holds one source file per diagnostic with
  the exact expected output checked in; a reworded message that outlives its UI file is a
  failing test.

### Scope

- Do not modify the upstream pasm 0.87 source; it remains untouched as the oracle.
- Out of scope: mnemonics outside the pasm 0.87 opcode table and ISA V3 — ICSSG PRU cores
  use the same V3 set, zero-overhead loops included; plus a linker, a richer C preprocessor
  than pasm's own, pView GUI support beyond the `.dbg` bytes, interactive or incremental
  assembly.

## Reference implementation: TI pasm 0.87 (the oracle)

This port is based on the original C implementation, kept upstream at
<https://github.com/beagleboard/am335x_pru_package/tree/master/pru_sw/utils/pasm_source>.
It is not vendored into this repository and is never modified: it is the reference, not a
dependency.

| File           | Covers                                                                         |
| -------------- | ------------------------------------------------------------------------------ |
| `pasm.c`       | driver, two passes, line parsing, instruction encoding, output writers, labels |
| `pasm.h`       | types and every size limit                                                     |
| `pasmpp.c`     | preprocessor, source file model, `#` commands                                  |
| `pasmexp.c`    | expressions                                                                    |
| `pasmop.c`     | mnemonic list `OpText[]` and the per-opcode encoding (`switch`)                |
| `pasmdot.c`    | dot commands and their table `DotCmds[]`                                       |
| `pasmmacro.c`  | macros                                                                         |
| `pasmstruct.c` | structs and scopes                                                             |
| `path_utils.c` | include directories, `dirname`/`basename`                                      |
| `pasmdbg.h`    | `.dbg` record layouts                                                          |
| `pru_ins.h`    | operand model (it defines no bit fields)                                       |

Build scripts sit next to the sources (`macbuild`, `linuxbuild`, `dosbuild.bat`,
`vsbuild.bat`). `macbuild` compiles the eight `.c` files with gcc into `pru_sw/utils/pasm.mac` —
that binary is the oracle generator for the golden-corpus artifacts. `pasm.c` pins the version
(`VERSION_STRING` `0.87`).

Documentation that goes with it:

- `am335xPruReferenceGuide.pdf` — in the root of the same upstream repository.
- TRM SPRUIV7D (ICSSG chapter, ISA v3) — a separate TI document, not part of the package.

When a behavior is unclear, look it up in `porting-notes/` first, then in the C source, then
resolve it empirically against the oracle — pasm 0.87's behavior is the answer unless TI's ISA
documentation says otherwise. Do not guess. The notes are indexed by C file and carry line
references.

No attribution to TI is required and nothing printed names TI: this repository stores no TI
source code and the utility is not TI's (owner's decision, 2026-12-07). The banner is
`pasm <version>`; the generated files keep the oracle's exact wording.

## CLI contract quick reference

Full details and scenarios: [`cli/spec.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/specs/pru-assembler/cli/spec.md)
and [`output-artifacts/spec.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/specs/pru-assembler/output-artifacts/spec.md).

```text
pasm [-V#] [-E] [-B] [-b] [-c] [-m] [-L] [-l] [-d] [-f] [-z] [-Idir] [-Dname[=value]] [-Cname] InFile [OutFileBase]
```

| Flag             | Effect                                                                 |
| ---------------- | ---------------------------------------------------------------------- |
| `-V0` … `-V3`    | PRU core version / instruction set (default `-V1`)                     |
| `-x` / `-X`      | aliases for `-V0` / `-V2`; conflict with each other and with `-V#`     |
| `-E`             | big-endian core                                                        |
| `-b` / `-B`      | `<base>.bin` / `<base>.bib` — words in little- / big-endian byte order |
| `-m`             | `<base>.img` — text, one `%08x` word per line, no header               |
| `-c`             | `<base>_bin.h` — C array, symbol `PRUcode` unless `-C` given           |
| `-f`             | `<base>.bi` — FreeBasic array                                          |
| `-l` / `-L`      | `<base>.lst` raw listing / `<base>.txt` annotated listing              |
| `-d`             | `<base>.dbg` — pView debug file                                        |
| `-Idir`          | add an include search directory (repeatable, searched in option order) |
| `-Dname[=value]` | predefine an equate (value defaults to 1)                              |
| `-Cname`         | name the C-array output symbol                                         |
| `-z`             | debug trace on stdout through `tracing`; artifacts unchanged           |

- **Attached values**: `-Idir`, `-Dname[=value]`, `-Cname` and `-V#` take their value in the
  same argument; the space forms (`-I dir`, `-V 3`) name the value too (a deliberate
  deviation — see the deviations table in the README).
- **Default output**: with none of `-b -B -c -m -d -f -e`, `-c` is selected and a `Note:` line
  is printed on stdout.
- **Output base**: `OutFileBase` when given (no single `.`; `..` allowed), otherwise the input's
  basename up to its first dot, written to the current directory.
- **Banner**: `pasm <version>` on stdout at the start of every run, successful or not. No TI
  copyright.
- **Diagnostics**: rustc-style rendering on the exact streams; on success a single
  `Pass 2 : N Error(s), M Warning(s)` line with cumulative counters, then
  `Writing Code Image of N word(s)`.
- **Unknown flags**: rejected by clap with its own message and the short usage line; exit 1.
  `-h`/`--help` print real help and exit 0.
- **Exit code**: 0 only on success; 1 on any error and on a zero-word program.

## Repository boundaries

This is a dedicated repository for the `pasm` assembler: one crate, no workspace. The crate
lives here at the repository root (`Cargo.toml`, `src/`), with the binary as its second target.
The conformance suite is integration tests, not a separate crate: `tests/conformance.rs` replays
the recorded corpus through the binary (artifacts, exit codes, file sets), `tests/property.rs`
checks generated-program invariants, `tests/ui/` holds one source per diagnostic with its
expected output, the corpus lives under `tests/fixtures/corpus/`, and `examples/record.rs`
records artifact expectations from the oracle. Nothing in this repository is built from, or
depends on, another workspace.

The specs do mention a few things that live elsewhere. They are references, not missing files:

| Reference in the specs    | What it is                                                                                |
| ------------------------- | ----------------------------------------------------------------------------------------- |
| `debugger/docs/design.md` | design doc of the consumer project; §8.2 covers the scan-engine                           |
| `sbc-pru` `build.rs`      | the consumer's build script; switching it to this crate is a change in its own repository |
| `am335x_pru_package`      | the upstream TI PRU package — reference source, examples, reference guide                 |

Third-party crates are infrastructure only, at their latest stable versions. The full list,
with versions and rationale, is in
[`dependencies.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/dependencies.md).

## Roadmap

All four planned changes landed in 0.2 (`elf-output`, `lexer-rework`, `clpru-dialect`,
`academy-corpus`), plus the follow-ups `clpru-include-bss` and `clpru-conditional` (clpru
conditional assembly: `.if`/`$defined`/comparisons, `name .macro params`, `?` labels, the
limits the TI `icss_*.inc` macros need), and `clpru-eval-fragments` (`.var`/`.eval`,
`$symcmp`/`$symlen`, `&&`/`||` — the clpru dialect is now complete). The remaining ideas,
none scheduled:

| Change | What                                           | Notes                                                                                                                                        |
| ------ | ---------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| —      | Token-view rewrite of the deep operand parsers | The lexer-rework candidate that only landed at the line level; recorded in README as a follow-up                                             |
| —      | Richer symbol model for the ELF object         | Recorded in README                                                                                                                           |
| —      | `lasso` (name interning)                       | Rejected: names are materialized into every message and rewritten into source text by struct parameter processing, so interning buys nothing |

`proptest` stays: extend the generators whenever behaviour changes (the byte-soup fuzzer is
part of `diagnostics-rework`).

## Open questions

None. The owner's decisions of 2026-12-07 are recorded in `PARITY-CONTRACT.md`. Cases where the
oracle and TI's documentation disagree, and it is unclear which is wrong, are listed in that
contract under "To resolve" as the audit (task 1.5) finds them.

## Conventions

- Third-party crates are infrastructure only and are kept at their latest stable versions
  (`openspec/changes/archive/2026-12-08-rust-pru-assembler/dependencies.md`).
- **Dependency requirements use major.minor only** (`logos = "0.16"`, `serde = "1.0"`) — no
  patch segment. The lock file pins the exact patch.
- One crate, two targets. All logic lives in the library; keep `src/main.rs` a thin wrapper
  over the library API.
- Diagnostics are structured internally and rendered rustc-style only at the CLI edge.
- Encodings are pinned by unit tests with exact expected `u32` words recorded from the oracle.
- **Imports.** Types (structs, enums, traits) are imported by name; functions are called
  through their module — `use std::env;` then `env::var(..)`, `use crate::dot;` then
  `dot::dot_command(..)`. Never call a function through a fully qualified path inline
  (`std::env::var(..)` in expression position is a violation, tests included). Never write a
  fully-qualified type path inline either: `crate::diag_code::DiagCode` in a signature, a
  `std::cmp::Ordering::Less` variant or a `crate::isa::Field::W0` in expression position are
  violations — import the type and write `DiagCode`, `Ordering::Less`, `Field::W0`. Traits
  needed only for their methods are imported as `use std::fmt::Write as _;`. Imports from one
  module are merged into a single `use` — `use crate::isa::{self, ArgType, Field};`, never a
  bare module import plus separate items from the same module. Import groups run std →
  external crates → `crate`/`super`, separated by one blank line; the same order applies in
  test modules (global to local).
- **Consts carry no `&'static`.** A `const` reference is already `'static` — write
  `pub const ALL_ERRORS: &[Self]`, not `&'static [Self]`.
- **No redundant annotations.** Do not write type annotations the compiler infers (`let x =
Vec::new();` followed by a push needs none). Annotate public signatures, and the spots
  where inference fails or the annotation carries meaning.
- **No magic numbers.** A number with domain meaning gets a named, documented constant
  (`const ERROR_CAP: u32 = 25;`), not an inline literal; loop bounds over indices are fine
  inline.
- **Tests mirror rustc.** Diagnostics are pinned by UI tests — `tests/ui/<case>.p` with the
  exact expected output checked in next to it; artifacts by golden files; parametrized cases
  use `rstest` `#[case]` where it beats a hand-written loop.
- English only.
- Code comments are in English, as brief as possible, and only where genuinely necessary —
  to explain what the code cannot say itself (a pasm 0.87 quirk being ported, a constraint, a
  trade-off). Never restate what the code already says.

## Commits

- Use [Conventional Commits](https://www.conventionalcommits.org/):
  `<type>[optional scope]: <description>`, e.g.
  `feat(preprocessor): resolve #include through -I search paths`.
- Commit messages are strictly subject-only: the single subject line is the entire message —
  no body, no blank line, no trailer lines such as `Co-Authored-By`.
