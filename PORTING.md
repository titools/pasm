# PORTING

The parity contract is [`PARITY-CONTRACT.md`](openspec/changes/rust-pru-assembler/PARITY-CONTRACT.md).
Unit of parity: one process invocation — `argv` in, stdout, stderr, exit code and files out.
Acceptable and unacceptable differences, the documented divergences and what is not reproduced
are all defined there; this file does not restate them.

It holds only what a reviewer of the port needs.

## Item correspondence

Each C item and the Rust item that replaces it. The C source is indexed by the notes in
[`porting-notes/`](openspec/changes/rust-pru-assembler/porting-notes/).

| C item                                                                                                                                        | Rust item                                                                                                | Notes                                                                                                                                                                               |
| --------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Report()` (pasm.c 1057–1117), report levels and counters                                                                                     | `src/diag.rs`: `Level`, `Diagnostic`, `Diagnostics`                                                      | Per-pass dropping happens at render time; the oracle drops before printing — same observable result                                                                                 |
| `ReadCharacter` (pasmpp.c 502–527), `GetTextLine` (534–643)                                                                                   | `src/source.rs`: `SourceReader`, `LogicalLine`, `GetLine`                                                | Bytes, not chars; `0xFF` as EOF; NUL line-splitting; the three comment forms; continuation; last-physical-line attribution                                                          |
| `LoadInclude` (pasmpp.c 773–854), `InitSourceFile` path part, `path_utils.c`                                                                  | `src/include.rs`: `parse_include_operand`, `resolve_source`, `IncludeDirs`                               | Quoted = base dir only, angle = `-I` search; drive-letter rule ported as is; POSIX dirname/basename pinned; empty `-I` defined (contract row)                                       |
| `#` dispatch (pasmpp.c 314–394), `EquateProcess` (863–957), conditionals (1061–1197), `ParseSource` (657–765), `CheckName` (pasm.c 1225–1239) | `src/preprocess.rs`: `Preprocessor`, `dispatch`, `define`/`undef`/`ifdef`/`else`/`endif`, `parse_source` | Ten `#` commands, closed sets; case-insensitive dispatch; equates are case-sensitive text with Busy-guarded expansion; the global conditional stack; every redefinition is an error |
| `Expression`/`EXP_getValue`/`EXP_getOperation`/`GetRegisterOffset` (pasmexp.c)                                                                | `src/expr.rs`: `expression`, `Op`, `Endianness`                                                          | Flat scan + left-most reduction; u32 wrapping; shifts masked to 5 bits; pass-1 divide-by-zero → 0 silently; `Not found` ends the scan; `&rN` byte addresses, LE/BE                  |
| —                                                                                                                                             | —                                                                                                        | Remaining rows filled as each module is ported (tasks 3.6–3.16)                                                                                                                     |

## Test correspondence

Each recorded corpus entry and the Rust test that covers the same case.

| Corpus entry | Rust test | Notes                                       |
| ------------ | --------- | ------------------------------------------- |
| —            | —         | Filled by the conformance runner (task 2.7) |

## Intended divergences

What behaves differently from the oracle on purpose, and why. Every row points at the contract.

| Divergence                            | Reason                                                              | Contract reference                             |
| ------------------------------------- | ------------------------------------------------------------------- | ---------------------------------------------- |
| The banner                            | The utility is not TI's and prints no TI copyright                  | Acceptable differences — the banner            |
| `-z` trace                            | Rendered through `tracing` in its own format                        | Acceptable differences — `-z` trace output     |
| Three malformed invocations           | `clap` accepts slightly more than pasm                              | Acceptable differences — malformed invocations |
| `LSL`/`LSR` shift immediates above 31 | The oracle accepts 0–255 and encodes garbage; the guide is `OP(31)` | Documentation over the oracle — D1             |

Rows for behaviour the oracle cannot deliver are in the contract's "Not reproduced" table;
rows for errors of the C implementation are in its "Documentation over the oracle" table.

## Quirks kept intact

Oddities retained deliberately, so a later cleanup does not erase them.

| Quirk | Where | Why kept                    |
| ----- | ----- | --------------------------- |
| —     | —     | Filled as quirks are ported |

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
| —         | —        |

## Verification

Commands run for the port as a whole, and what they returned. Updated at phase exits.

| Task | Command                      | Result                                        |
| ---- | ---------------------------- | --------------------------------------------- |
| 1.3  | `cargo +1.88.0 build`        | Pass — MSRV 1.88 verified, not only declared  |
| 1.3  | `cargo clippy --all-targets` | No unknown lints; no unfulfilled expectations |
