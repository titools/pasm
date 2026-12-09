# pasm

A Rust reimplementation of **TI pasm 0.87**, the assembler for the PRU (Programmable Real-time
Unit) subsystem of TI Sitara processors — shipped as a drop-in command-line tool and as an
embeddable library. Published on [crates.io](https://crates.io/crates/pasm), documented on
[docs.rs](https://docs.rs/pasm).

## Why

TI pasm 0.87 (2013) is the last standalone PRU assembler. It is unmaintained C, has no official
arm64 macOS binaries, and — being an external tool — it does not compose with a Rust build: a
`build.rs` has to shell out to it.

`pasm` reimplements the assembler in Rust so that PRU firmware can be assembled **in process,
from a library, as a plain `cargo` artifact** — while remaining a drop-in replacement for the
original binary.

## Goals

- **Drop-in CLI.** Same flags, same input language, same output artifacts as pasm 0.87,
  with a few deliberate, documented deviations:

  | Invocation      | pasm 0.87                                          | this `pasm`                    |
  | --------------- | -------------------------------------------------- | ------------------------------ |
  | `-h` / `--help` | `Unknown flag`                                     | real help, exit 0              |
  | `-I dir`        | `-I` takes an empty value; `dir` is the input file | `dir` is the include directory |
  | `-I=dir`        | the include directory is literally `=dir`          | the leading `=` is stripped    |
  | `-Cabc -CX`     | the zeroed-buffer quirk keeps the tail: `Xbc`      | the last `-C` wins: `X`        |
  | `-V34`          | `Unknown flag '4'` (two-token split)               | one invalid-value error        |

  Correct invocations assemble identically; artifacts, exit codes and the created-file set
  stay byte-exact.

- **Library API.** `pasm::Options::new(..)..assemble()` — a `cc`-style builder — writes the
  artifact files and returns their paths and the warnings, for use from `build.rs` — no
  subprocess, no `PATH` lookup.
- **Byte-identical output.** Artifacts match pasm 0.87 exactly on a committed golden corpus,
  except where pasm contradicts TI's documentation — there the documentation wins.
- **Cross-platform.** macOS arm64, Linux x86_64 and Linux aarch64, with deterministic output on
  all of them.
- **Full ISA V3.** Zero-overhead loops (`LOOP`/`ILOOP`), the XFR exchange family
  (`XIN`/`XOUT`/`XCHG`/`SX*`), `LDI32`, `SLP`, `ZERO`/`FILL` — everything ICSSG PRU cores
  execute, with per-version gates from V0.
- **Testable.** The conformance suite is plain `cargo test`; CI needs no TI toolchain.

### Non-goals

- A linker and a richer C preprocessor than pasm's own
- pView GUI compatibility beyond the `.dbg` byte format
- Interactive or incremental assembly

## Usage

```text
pasm [-V#] [-E] [-B] [-b] [-c] [-m] [-L] [-l] [-d] [-f] [-e] [-z] [-Idir] [-Dname[=value]] [-Cname] InFile [OutFileBase]
```

```sh
pasm -V3 -b program.p out     # writes out.bin
pasm -V3 -b program.p         # writes program.bin
```

Install the CLI with `cargo install pasm`; use the library with `cargo add pasm`.

| Flag | Artifact       | Content                                                    |
| ---- | -------------- | ---------------------------------------------------------- |
| `-b` | `<base>.bin`   | little-endian image of 32-bit instruction words            |
| `-B` | `<base>.bib`   | big-endian image                                           |
| `-m` | `<base>.img`   | text, one `%08x` word per line, no header                  |
| `-c` | `<base>_bin.h` | C array, symbol `PRUcode` (`-Cname` sets the array symbol) |
| `-f` | `<base>.bi`    | FreeBasic array                                            |
| `-l` | `<base>.lst`   | raw listing                                                |
| `-L` | `<base>.txt`   | annotated source listing                                   |
| `-d` | `<base>.dbg`   | pView debug file                                           |
| `-e` | `<base>.elf`   | ELF relocatable object (`EM_TI_PRU`), linkable by `pru-ld` |

`-V0` … `-V3` selects the PRU core version (default `-V1`; `-x` and `-X` are aliases for `-V0`
and `-V2`), `-E` selects a big-endian core, `-Idir` adds an include search directory, and
`-Dname[=value]` predefines a preprocessor symbol. With none of `-b -B -c -m -d -f -e`, the
C array is selected.

The run is reported the way pasm 0.87 reports it:

```text
Pass 2 : 0 Error(s), 0 Warning(s)
Writing Code Image of 5 word(s)
```

Diagnostics are rustc-style: the level and message, a `-->` location line, the source line
with a caret span and an explanation of what exactly is wrong at that range, a `help:`
suggestion where one applies, and colors on a terminal (plain when piped):

```text
error[E011]: Operand 1 'zz' invalid register or register mode
  --> demo.p:2:5
   |
 2 | add zz, r2, 1
   |     ^^ expected a register, optionally with a field
   |
   = help: registers are `r0`–`r31`, optionally followed by `.wN`, `.bN` or `.T`
```

Unknown names suggest the closest real one, and a failed operand names the reason right
under the span:

```text
error[E019]: Invalid opcode
  --> demo.p:3:1
   |
 3 | mvo r2, r3
   | ^^^ this mnemonic is not in the instruction table
   |
   = help: a mnemonic with a similar name exists: `MOV`

error[E053]: Error in processing .codeword value
  --> demo.p:4:11
   |
 4 | .codeword nosuch
   |           ^^^^^^ Not found: 'nosuch'
   |
   = help: labels are case-sensitive; define it before or after this line
```

Every diagnostic carries a stable code — errors are numbered (`E001`…), warnings carry
readable names (`default_origin`) — and the catalog lives in
[`docs/diagnostics.md`](docs/diagnostics.md).

The exit code is 0 only on success, and a failed assembly leaves behind exactly what pasm
leaves: with `-l`, an empty or partial `.lst`.

## Dialects

The pasm 0.87 dialect is the native one. The TI `clpru` dialect is accepted where the two
meet: `.set`/`.asg` equates (including register names), the declaration directives
(`.global`, `.def`, `.ref`, `.text`, `.data`, `.sect`, `.retain`, `.retainrefs`, `.clink`,
`.list`, `.nolist`, `.bss`), the `.include` file inclusion, the `.word` data directive, the
`ldi32`/`NOP` pseudo-instructions and the conditional-assembly family `.if`/`.elseif`/
`.else`/`.endif` with `$defined`/`$isdefed` predicates, logical `!`, the comparison
operators (`.if sections > 0`, `.if iep_inst = 0`), the logical `&&`/`||`, the string
functions `$symcmp`/`$symlen` and the substitution symbols `.var`/`.eval` (including the
`.eval i = i + 1` counter idiom) — plus the `name .macro p1, p2`
parameter orientation and `?` local labels. This is enough to assemble the open-pru
academy labs and the TI `icss_*.inc` include files unmodified.

## Compatibility

`pasm` covers PRU core versions V0–V3: the pasm 0.87 source language (preprocessing, labels,
dot commands, expressions, macros, operand syntax) and the corresponding instruction encodings.

Compatibility is enforced, not assumed. A committed **golden corpus** contains every `.p`
example in TI's `am335x_pru_package` plus synthetic programs for each ISA V3 mnemonic, macros,
expression precedence, `#include` / `#define` and struct usage, and sources with representative
errors. For each entry, the expected artifacts were produced by the original pasm 0.87 and are
compared byte-for-byte; stdout, stderr, the exit code and their locations have to match as
well. Where pasm 0.87 contradicts TI's documentation, `pasm` follows the documentation, and
every such divergence is recorded in the
[parity contract](openspec/changes/archive/2026-12-08-rust-pru-assembler/PARITY-CONTRACT.md).

### Library

The same assembler is available in process, so a `build.rs` needs no subprocess:

```rust,no_run
let assembly = pasm::Options::new("firmware.p")
    .output_base(std::path::PathBuf::from(
        std::env::var("OUT_DIR").expect("OUT_DIR"),
    ).join("firmware"))
    .assemble()
    .expect("assemble");
println!("{} word(s)", assembly.word_count);
```

`assemble` writes the files and returns their paths, the word count and the diagnostics; it
never prints. The builder follows the `cc` crate: chain the setters, then call
`assemble()`. See `pasm::Options` for flags, core versions and include directories. MSRV is
Rust 1.88 (edition 2024).

## Roadmap

Compatibility stays strict where it matters: artifacts, exit codes and the created-file set
remain byte-exact against pasm 0.87, and the golden corpus keeps gating every instruction
word. The CLI is a drop-in replacement: same flags, same input language. Everything else —
console text and rendering — is pasm's own (owner decisions of 2026-12-08): the oracle
harnesses are gone, and diagnostics are rustc-style.

Landed in 0.2–0.5:

| Change                 | What                                                                                                                                      | Why                                                                                                                                    |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `diagnostics-rework`   | rustc-style diagnostics — source line, caret span, colors on a terminal; oracle side-by-side harnesses removed; streaming I/O             | The oracle's bare `file:line: Error: text` cannot show which operand failed; spans and context cut debugging time                      |
| `elf-output`           | `-e` emits ELF objects (`EM_TI_PRU`) next to the classic artifacts                                                                        | Lets PRU firmware link with the GNU toolchain instead of raw `.bin` + custom loaders; machine number verified against the ELF registry |
| `clpru-dialect`        | Accept the TI `clpru` dialect: `.set`/`.asg`, declarations, `.word`, `ldi32`, bare `NOP`                                                  | Assembly written for TI's toolchain assembles without hand-edits                                                                       |
| `academy-corpus`       | The open-pru academy labs vendored under `tests/fixtures/academy/` as an acceptance + determinism gate (BSD-3-Clause, headers preserved)  | Wider real-world coverage of the assembler, checked into the repo                                                                      |
| `lexer-rework`         | A `logos` line tokenizer; token-granular caret spans                                                                                      | Errors underline the offending token, not the whole line                                                                               |
| `clpru-include-bss`    | clpru `.include` and `.bss`                                                                                                               | The TI include files `#include` their companions and reserve RAM outside the image                                                     |
| `clpru-conditional`    | clpru conditional assembly: `.if`/`.elseif`/`.else`/`.endif`, `$defined`/`$isdefed`, `!`, comparisons, `name .macro params`, `?` labels   | The TI `icss_*.inc` include files are built from guarded blocks and parameter-gated macros                                             |
| `clpru-eval-fragments` | Substitution symbols and string functions: `.var`/`.eval` (the counter idiom included), `$symcmp`/`$symlen`, logical `&&`/`\|\|` in `.if` | The last documented `clpru` pieces; loop counters and string guards assemble without hand-edits                                        |
| `elf-global-symbols`   | `.global`/`.def` bind the named label `STB_GLOBAL` in the `-e` object; the symtab keeps its order, `sh_info` follows the globals          | The declared interface is visible to `pru-ld` and debuggers; also fixes a pre-existing `.text`→`.symtab` padding gap                   |

Considered and rejected: `lasso` (name interning) — names are materialized into every
message and rewritten into source text by struct parameter processing, so interning buys
nothing at this scale.

Possible follow-ups (not scheduled): a token-view rewrite of the deep operand parsers.

See [`AGENTS.md`](AGENTS.md) for the contributor and agent guide, including the project's
hard constraints and the location of the reference implementation.

The project is developed spec-first with [OpenSpec](https://github.com/Fission-AI/OpenSpec).

```sh
openspec list                                   # active changes
openspec validate --specs                       # validate the main specs
cargo build
cargo test                                      # unit tests + conformance suite
cargo clippy --all-targets --all-features
cargo fmt --check
```

The behavior is specified under
[`openspec/specs/pru-assembler/`](openspec/specs/pru-assembler/); the planning artifacts, the
parity contract and the porting notes live in the archived change
[`openspec/changes/archive/2026-12-08-rust-pru-assembler/`](openspec/changes/archive/2026-12-08-rust-pru-assembler/):

| Document                                                                                          | Content                                      |
| ------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| [`proposal.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/proposal.md)               | why the project exists, what changes, impact |
| [`design.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/design.md)                   | goals, decisions, risks, migration plan      |
| [`tasks.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/tasks.md)                     | implementation checklist, all done           |
| [`PARITY-CONTRACT.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/PARITY-CONTRACT.md) | the definition of done                       |

The spec is split into five capabilities:

| Capability                                                                  | Covers                                                                                     |
| --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| [`cli`](openspec/specs/pru-assembler/cli/spec.md)                           | flags, file resolution, diagnostics rendering, exit codes, determinism                     |
| [`source-language`](openspec/specs/pru-assembler/source-language/spec.md)   | preprocessing, labels, dot commands, expressions, macros, operand syntax                   |
| [`isa-encoding`](openspec/specs/pru-assembler/isa-encoding/spec.md)         | core versions V0–V3, instruction encodings, register / constant-table / bit-field operands |
| [`output-artifacts`](openspec/specs/pru-assembler/output-artifacts/spec.md) | `.bin`, `.img`, C-array header, FreeBasic array, listings, pView debug file                |
| [`pasm-compat`](openspec/specs/pru-assembler/pasm-compat/spec.md)           | golden corpus, byte-identical artifacts and pinned console lines                           |

## License

[MIT](LICENSE)
