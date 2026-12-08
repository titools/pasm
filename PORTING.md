# PORTING

The parity contract is [`PARITY-CONTRACT.md`](openspec/changes/archive/2026-12-08-rust-pru-assembler/PARITY-CONTRACT.md).
Unit of parity: one process invocation — `argv` in, stdout, stderr, exit code and files out.
Acceptable and unacceptable differences, the documented divergences and what is not reproduced
are all defined there; this file does not restate them.

It holds only what a reviewer of the port needs.

## Item correspondence

Each C item and the Rust item that replaces it. The C source is indexed by the notes in
[`porting-notes/`](openspec/changes/archive/2026-12-08-rust-pru-assembler/porting-notes/).

| C item                                                                                                                                        | Rust item                                                                                                | Notes                                                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Report()` (pasm.c 1057–1117), report levels and counters                                                                                     | `src/diag.rs`: `Level`, `Diagnostic`, `Diagnostics`                                                      | Per-pass dropping happens at render time; the oracle drops before printing — same observable result                                                                                 |
| `ReadCharacter` (pasmpp.c 502–527), `GetTextLine` (534–643)                                                                                   | `src/source.rs`: `SourceReader`, `LogicalLine`, `GetLine`                                                | Bytes, not chars; `0xFF` as EOF; NUL line-splitting; the three comment forms; continuation; last-physical-line attribution                                                          |
| `LoadInclude` (pasmpp.c 773–854), `InitSourceFile` path part, `path_utils.c`                                                                  | `src/include.rs`: `parse_include_operand`, `resolve_source`, `IncludeDirs`                               | Quoted = base dir only, angle = `-I` search; drive-letter rule ported as is; POSIX dirname/basename pinned; empty `-I` defined (contract row)                                       |
| `#` dispatch (pasmpp.c 314–394), `EquateProcess` (863–957), conditionals (1061–1197), `ParseSource` (657–765), `CheckName` (pasm.c 1225–1239) | `src/preprocess.rs`: `Preprocessor`, `dispatch`, `define`/`undef`/`ifdef`/`else`/`endif`, `parse_source` | Ten `#` commands, closed sets; case-insensitive dispatch; equates are case-sensitive text with Busy-guarded expansion; the global conditional stack; every redefinition is an error |
| `Expression`/`EXP_getValue`/`EXP_getOperation`/`GetRegisterOffset` (pasmexp.c)                                                                | `src/expr.rs`: `expression`, `Op`, `Endianness`                                                          | Flat scan + left-most reduction; u32 wrapping; shifts masked to 5 bits; pass-1 divide-by-zero → 0 silently; `Not found` ends the scan; parenthesised sub-expressions report unlocated |
| `ParseSourceLine` (pasm.c 888–1017), `SRCLINE` flags, `LabelChar`                                                                              | `src/srcline.rs`: `parse_source_line`, `SrcLine`, `MAX_TOKENS`                                            | Labels first, dot-command flag by the first byte, 12-term cap, every message ported                                                                                                                                  |
| `ProcessSourceFile`/`ProcessSourceLine`/`GenOp`/`ValidateOffset`/`LabelCreate`, the two-pass loop (pasm.c 417–459, 759–878, 1019–1049, 1141–1291) | `src/assemble.rs`: `Assembler`, `CodeEntry`, `Label`, `RunSummary`                                        | Two full passes; labels persist, equates/structs/macros rebuilt; the 25-error abort; pass-2 file stop; `Offset changed`; file registry and `FileIndex`                                     |
| `CheckOpcode`/`CheckTokenType`/`OpText[]`/dot table, operand parsers, `ProcessOp` (pasmop.c, `pru_ins.h`)                                      | `src/isa.rs`, `src/encode.rs`: `check_opcode`, `TokenType`, `get_register`, `get_im_value`, `process_op` | Per-version gates before operand counts; words built by hand; D1 shift range divergence                                                                                                                                 |
| `DotCommand`/`DotInitialize`/`DotCleanup` (pasmdot.c)                                                                                         | `src/dot.rs`: `dot_command`, `DotState`, `DotRequest`                                                     | Twenty commands; `.proc`/`.ret` line replacement; delegates returned to the engine; listing text from the re-parsed line                                                                                                 |
| `MacroEnter`/`ProcessMacro`/`MacroCreate`/`MacroAddArg` (pasmmacro.c)                                                                         | `src/macro.rs`: `Macros`, `macro_start`, `macro_body_line`, `expansion_*`                                 | Engine-driven body reading through the caller's reader; whole-token substitution; mangled body labels; D1–D21 messages                                                                                                 |
| `StructInit`/`StructNew`/`AddElement`/`Assign`/`Enter`/`Leave`/`Using`/`StructParamProcess` (pasmstruct.c)                                   | `src/structs.rs`: `Structs`, `NameFlags`, `param_process`                                                 | Template/instance/scope tables; element ordering; register and SIZE/OFFSET operands                                                                                                                                     |
| `InitSourceFile` file registry, `GetSourceLine`, `LoadInclude` (pasmpp.c)                                                                     | `src/assemble.rs`: `SourceRecord`, `FileCtx`, `do_include`; `src/source.rs`                               | `FileIndex` reuse across passes; nested `ProcessSourceFile`; `OpenFiles` warning and cap                                                                                                                                 |
| Output writers and `ListFile`/`PrintLine`/`GetInfoFromAddr` (pasm.c 469–739, 1299–1411)                                                       | `src/artifacts.rs`: eight writers, `write_artifacts`, `listing_bytes`                                     | Fixed write order; `_bin.h`/`.bi` punctuation; `.txt` phantom count and over-run; `.dbg` 36-byte header, reversed labels, LE always                                                                                       |
| `main()` flag scans, banner, usage, default output, exit rule (pasm.c 150–467, 745)                                                            | `src/main.rs`: `parse`, `usage`, `main`; `src/api.rs`: `Options`, `assemble`                              | Two scans, attached values only, exact messages; `.lst` opened before the passes; `Writing Code Image`; exit 1 on errors or zero words                                                                                    |

## Test correspondence

Each recorded corpus entry and the Rust test that covers the same case.

| Corpus entry | Rust test | Notes |
| ------------ | --------- | ----- |
| All 99 manifest entries | `tests/conformance/main.rs` | Byte-compare of stdout, stderr, exit code and every file; `expected-port/` gates the D1 and long-label divergences |
| Every decoder entry | Unit tests in `src/isa.rs`, `src/encode.rs`, `src/expr.rs`, `src/dot.rs`, `src/structs.rs`, `src/macro.rs`, `src/preprocess.rs` | Exact words and messages recorded from the oracle |
| Library contract | `tests/library.rs` | Writes recorded artifacts in-process; warnings survive success; `NoCode`; failed run leaves the `.lst` |
| Side-by-side and properties | `tests/differential.rs` | Oracle comparison when `PASM_ORACLE` is set; generated programs otherwise |

## Intended divergences

What behaves differently from the oracle on purpose, and why. Every row points at the contract.

| Divergence                            | Reason                                                              | Contract reference                             |
| ------------------------------------- | ------------------------------------------------------------------- | ---------------------------------------------- |
| The banner                            | The utility is not TI's and prints no TI copyright                  | Acceptable differences — the banner            |
| `-z` trace                            | Rendered through `tracing` in its own format                        | Acceptable differences — `-z` trace output     |
| `LSL`/`LSR` shift immediates above 31 | The oracle accepts 0–255 and encodes garbage; the guide is `OP(31)` | Documentation over the oracle — D1             |

Rows for behaviour the oracle cannot deliver are in the contract's "Not reproduced" table;
rows for errors of the C implementation are in its "Documentation over the oracle" table.

## Quirks kept intact

Oddities retained deliberately, so a later cleanup does not erase them.

| Quirk | Where | Why kept |
| ----- | ----- | -------- |
| Default origin 8, with a warning off V0, and the V0 legacy `JMP #0x9` word | `assemble.rs` `validate_offset` | The oracle's lazy origin, and its listing |
| Labels and `.origin` move the address the next word gets | `assemble.rs`, `.lst` | Listings and `.dbg` label offsets depend on it |
| Pass-1 unknown labels read 0; pass 2 reports `Not found` | `expr.rs` | Forward references need the asymmetry |
| `.txt` counts the phantom record at address 0 and over-runs by one line | `artifacts.rs` `list_source` | `GetInfoFromAddr`'s `AddrOffset == address` test and `PrintLine`'s EOF |
| `.dbg` labels in reverse creation order; gap words keep `AddrOffset = 0` | `artifacts.rs` `write_debug` | The oracle walks its prepended list and copies the zeroed array |
| Dot commands inside a `.macro` body are silently dropped | `macro.rs` `macro_body_line` | The oracle stores only non-dot lines |
| A repeated `-C` overwrites in place, keeping the earlier tail | `main.rs` `parse` | The oracle copies into a zeroed global without clearing it |
| `-I` with nothing attached registers an empty directory | `main.rs`, `include.rs` | The oracle's `new_dir[strlen-1]` reads before its buffer |
| `#include` opens nested files inline; `OpenFiles` warns above 10 | `assemble.rs` `do_include` | Recursion and file indices are observable in `.dbg` and warnings |

## Deliberately not ported

| C item                                                                                    | Reason                                                              |
| ----------------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| File-scope mutable globals                                                                | Become fields of an `Assembler` context threaded through the passes |
| `PRU_INST.Flags`, `ArgCnt`, `PA_FLG_*`, `ARGTYPE_COUNT`, `FIELDTYPE_OFF_*`, `FieldText[]` | Dead in the C source (`porting-notes/pasmop.md`)                    |
| The `, bn` third operand of `MVIB`/`MVIW`/`MVID`                                          | Unreachable on every core (`porting-notes/pasmop.md`)               |

## Follow-ups

Improvements found while porting. None ships before parity is proven.

| Follow-up | Found in |
| --------- | -------- |
| Confirm the oracle's shift-count masking on Linux x86_64/aarch64 with a real oracle run (the recorded expectations were produced on macOS arm64) | 4.4 |
| Compare macOS, Linux x86_64 and Linux aarch64 artifact bytes directly once the CI matrix has run; the shared recorded corpus already makes this a byte gate | 4.4 |
| Decide the public API surface before 0.1.0: the internal modules (`include`, `isa`, `encode`, `dot`, `structs`, `macro`, `preprocess`, `source`, `srcline`, `assemble`, `artifacts`) are `pub` because the binary and tests use them; hide or make them crate-private where possible | 4.5 |
| `-z` emits a subset of the oracle's trace points (output base, labels, operand decisions); the contract accepts trace differences, but the remaining driver/PP points could be added | 4.5 |

## Diagnostic catalogue

Every diagnostic site, its current wording (owned by pasm since the 2026-12-08 policy
change; the oracle's wording in `porting-notes/` is the meaning reference, not a gate), and
the UI case pinning it. Rendering is rustc-style for all of them (`tests/ui.rs`).

| Site (module) | Message | UI case |
| ------------- | ------- | ------- |
| `isa.rs` | `Invalid opcode` | `tests/ui/unknown_opcode.p` |
| `isa.rs` | `Operand N immediate value out of range (min-max)` | `tests/ui/imm_range.p` |
| `expr.rs` | `Not found: '<label>'` | `tests/ui/unknown_label.p` |
| `preprocess.rs` | `#endif without corresponding #if` | `tests/ui/endif_without_if.p` |
| `preprocess.rs` | `Expected {a-z} after #` | `tests/ui/bad_directive_char.p` |
| `preprocess.rs` | `Unknown # directive` | `tests/ui/unknown_directive.p` |
| `dot.rs` | `.include` resolution/failure | `tests/ui/clpru_include.p` (clean) / `tests/ui/clpru_include_missing.p` (fatal) |
| `preprocess.rs` | `Illegal name` (on `#define`) | `tests/ui/define_illegal_name.p` |
| `assemble.rs` | `Label too long` | `tests/ui/label_too_long.p` |
| `dot.rs` | `Unrecognized dot command` | `tests/ui/unrecognized_dot.p` |
| `macro.rs` | `Expected at least N arguments on 'M'` / `Expected no more than …` | `tests/ui/macro_args.p` |
| `macro.rs` | `Missing .endm on macro` | `tests/ui/macro_missing_endm.p` |
| `include.rs` | `Can't open source file '<path>'` | `tests/ui/include_missing.p` |
| `api.rs` | `Can't open source file '<input>'` (driver level) | `tests/ui/driver_missing_input.p` |
| `assemble.rs` | `Aborting...` (25-error cap) | covered by unit tests (`diag.rs`, `assemble.rs`) |
| — | zero-word program (exit 1, no artifacts) | `tests/ui/zero_words.p` / `tests/ui/empty.p` |

## Verification

Commands run for the port as a whole, and what they returned. Updated at phase exits.

| Task | Command                      | Result                                        |
| ---- | ---------------------------- | --------------------------------------------- |
| 1.3  | `cargo +1.88.0 build`        | Pass — MSRV 1.88 verified, not only declared  |
| 1.3  | `cargo clippy --all-targets` | No unknown lints; no unfulfilled expectations |
| 3.16 | `cargo test --test conformance` | Pass — 99 inputs compared, 0 with differences |
| 3.16 | `cargo test`                 | Pass — unit, doc, conformance, differential, library |
| 3.16 | `cargo clippy --all-targets` | Pass — no warnings outside the stale-dependency manifest note |
| 4.1  | `PASM_ORACLE=/tmp/pasm-oracle/pasm.mac cargo test --test differential` | Pass — 99 inputs compared, 0 with differences |
| 4.2  | `PASM_ORACLE=… cargo test --test property` | Pass — 40 seeded generated programs, 0 differences; a planted `.bin` byte-order flip failed and proptest reported the shrunk program |
| 4.3  | Corpus additions | None — 4.1 and 4.2 found no difference to pin |
| 4.4  | `cargo test --test conformance repeated_runs_are_byte_identical` | Pass — 99 entries run twice, identical streams and files |
| 4.4  | Linux x86_64 / aarch64 | Not run locally; the CI matrix (5.1) runs the byte-gated corpus on both |
| 4.4  | Oracle shift mask on Linux | Pending a Linux oracle run; see Follow-ups |
| 4.5  | `rust-code-review` (standards + spec passes) | Approve — 0 blocking; 2 panic-safety findings fixed (`encode::term`, `argv[1..]`); API-surface notes go to Follow-ups |
| 4.6  | `cargo audit` (0.23.0), `cargo tree -d` | Pass — 61 crates, 0 advisories, exit 0; no duplicates; licences permissive |
| dr-1 | `cargo test --test conformance` | Pass — the gate compares artifacts + exit + file set only; a planted reworded message is green, a planted `.bin` byte is red |
| dr-1 | Oracle harness removal | `tests/differential.rs` deleted; `PASM_ORACLE` appears only in `examples/record.rs` |
| dr-1 | `cargo test --test property` | Pass — seeded generated programs: determinism, well-formed artifacts, exit ∈ {0,1}; byte-soup fuzzer: no panic, no hang |
| dr-3 | `cargo test --test ui` | Pass — 15 cases; a planted reword fails the runner, `BLESS=1` re-records |
| dr-5 | `cargo test --all-features` | Pass — sources stream through `BufReader`, artifacts write through `BufWriter` |
| inc | `cargo test --test ui clpru_include` | Pass — `.include` includes at the directive point; missing include is fatal with `Aborting...` |
| lex | `cargo test --lib lexer` + `tests/ui.rs` | Pass — logos tokenizer (8 tests), token spans in `tests/ui/` snapshots, the caret marks the failing operand; corpus artifacts byte-identical |
| elf | `cargo test --lib elf` + `tests/library.rs` | Pass — exact header bytes (`EM_TI_PRU` = 164), `.text` = image, labels LOCAL + `__start` GLOBAL, deterministic; `-e` suppresses the `-c` default |
| 5.1  | `.github/workflows/ci.yml` — fmt, clippy `-D warnings`, tests on macOS arm64 / Linux x86_64 / Linux arm64, MSRV 1.88, weekly audit | Written; the first run is the push that carries it |
| 5.1  | Planted `unwrap()` + `cargo clippy -- -D warnings` | CI step is red — clippy exit 101 |
| 5.1  | One changed byte in a recorded artifact + conformance | CI step is red — `first difference on syn_art_all_flags` |
| 5.2  | `cargo package --list` | Only `src/`, `README.md`, `LICENSE`, manifest and lock — no corpus, tests or examples |
| 5.2  | `cargo publish --dry-run` | Pass — 22 files, 110.6 KiB compressed, verification build succeeded |
| 5.2  | `cargo publish` (owner) | Published `pasm 0.1.0` on crates.io, 2026-12-08 |
| 5.3  | `openspec archive rust-pru-assembler` | Archived as `2026-12-08-rust-pru-assembler`; five capability specs merged into `openspec/specs/pru-assembler/` and validated |
