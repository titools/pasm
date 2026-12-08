# Parity contract — pasm 0.87 → Rust port

This file is the standing agreement the differential harness enforces. It is edited
deliberately, in one place, with a line saying what changed and why. It takes precedence over
any default a skill would otherwise assume. The reviewer-facing companion is `PORTING.md`;
the methodology is the `port-to-rust` skill.

The decisions below are the owner's, recorded on 2026-12-07.

## End state

**A — replacement.** A standalone Rust binary (`pasm`) and library crate. No C code calls into
it after the port, so there are no bindings at any point. The C implementation stays upstream,
untouched, only as the oracle that produces recorded expectations; it is never linked, shipped,
or kept as a runtime fallback.

## The four questions

### 1. Unit of parity

One **process invocation**: `argv` in; `stdout`, `stderr`, exit code, and every output file out.
A corpus entry is one `(source files, argv)` pair; its recorded expectation is all four outputs.

For the library, the unit is `pasm::assemble`, which writes the same files the CLI would and
returns the same diagnostics the CLI would render.

### 2. Acceptable differences

A closed list. Nothing else is acceptable without a dated change to this file.

| Difference                                                                                                                                                       | Why it is acceptable                                                                                                                                                                                                                |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Wall-clock time, peak memory                                                                                                                                     | Not observable in any output                                                                                                                                                                                                        |
| The program name in the usage line (`Usage: pasm.mac …`)                                                                                                         | Comes from `argv[0]`; normalized on both sides                                                                                                                                                                                      |
| The banner                                                                                                                                                       | The oracle prints `Copyright (C) 2005-2013 by Texas Instruments Inc.`; this utility is not TI's and prints `pasm <version>` with no copyright line. The banner block is normalized on both sides and tested separately (2026-12-07) |
| The path of the checkout inside `.dbg` file records and `-L` headers                                                                                             | pasm records `dirname()` of what it was given; both implementations are invoked with identical relative paths, so nothing is normalized in practice                                                                                 |
| `-z` trace output: the wording, format and position of trace lines                                                                                               | `-z` is a debugging aid; the trace is emitted through `tracing` in its own format. Artifacts, exit code and the non-trace output are unaffected (2026-12-07)                                                                        |
| Three malformed invocations where `clap` accepts more than pasm: a value separated by a space (`-I dir`), a leading `=` (`-I=dir`), and `-V34` read as one value | Only input nobody types deliberately; the flags are documented in the README with hints (2026-12-07)                                                                                                                                |
| Behaviour on input where the oracle is undefined                                                                                                                 | See "Not reproduced" below                                                                                                                                                                                                          |

### 3. Unacceptable differences

Anything a caller or a build script can observe or branch on — with one exception, the rows of
"Documentation over the oracle" below:

- The **exit code** (0 on success, 1 on any error, including a zero-word program).
- Every byte of **stdout** and **stderr** for every corpus entry after the banner, including
  blank lines, the cumulative `Pass 2 :` summary, `Note:` lines, and the exact diagnostic
  wording with its `basename.p:12:` location prefix. For a `-z` entry, stdout is not compared.
- Every byte of every **artifact**: `.bin`, `.bib`, `.img`, `_bin.h`, `.bi`, `.lst`, `.txt`,
  `.dbg`.
- **Which files exist** after the run, including the `.lst` left behind by a failed assembly.
- The **set of accepted source constructs** — pasm's quirks are the contract (trailing commas,
  case rules, equate redefinition as an error, the drive-letter rule in includes, and so on).
- Silently narrowed input acceptance: an edge case the oracle handled must not become a
  rejection, and a documented invocation must never change meaning.

### 4. How parity is measured

- **Recorded corpus** (the baseline, runs in CI forever, needs no oracle): every `.p` example
  in upstream `am335x_pru_package/pru_sw/example_apps/` and `old_example/` — 20 files — plus
  synthetic entries, one per behaviour class in the porting notes, including error paths.
  Expectations are produced by running the oracle, never by reading its code.
- **Side-by-side** (while the oracle is runnable; retires with it): the same corpus through
  both implementations in one test run.
- **Property-driven** (`proptest` over a generator of valid programs): where the corpus is
  thin — operand forms, expression edge cases, nested conditionals.
- **Reported with a denominator**: "N inputs compared, M differences". A pass/fail without
  the count is not a parity report.

**Done** means zero unacceptable differences across the recorded corpus, and the only
normalizations the harness applies are the two listed in section 2: the program name in the
usage line, and the banner block — the leading empty lines plus the lines up to the first empty
line.

## Documentation over the oracle

Where the C implementation contradicts TI's published documentation, the port follows the
**documentation**: an error of the C implementation is not ported. The rule is narrow, so it
cannot become a licence to "improve".

- "Documentation" means TI's ISA documentation — `am335xPruReferenceGuide.pdf` and the ICSSG
  chapter of the TRM — for instruction acceptance, operand ranges and encodings. Undocumented
  tool behaviour (CLI quirks, diagnostics, listings, limits) keeps the oracle as its reference.
  Core versions V0–V2 have no TI documentation in the package; unless one is supplied, the
  oracle is their only reference.
- Every divergence is one row of the table below: what the oracle does, what the documentation
  says (document and section), what the port does, and the corpus entry that pins it. A
  divergence that is not a row does not exist.
- When it is unclear whether the oracle or the documentation is wrong, the oracle's behaviour is
  ported for now and the case is listed under "To resolve" for joint review.

### Divergences

Found by the audit (task 1.5); evidence, probe inputs and the guide citations live in
[`AUDIT.md`](AUDIT.md). A corpus entry pins each row (task 2.6).

| #   | Oracle behaviour                                                                                 | Documentation (SPRUHF8A)                                                      | Port behaviour                    | Corpus entry |
| --- | ------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------- | --------------------------------- | ------------ |
| D1  | `LSL`/`LSR` accept shift immediates 0–255 and encode garbage above 31 (`lsl r3,r3,32` assembles) | 5.3.4.1.7 / 5.3.4.1.8: `LSL REG1, REG2, OP(31)` — the shift immediate is 0–31 | Reject a shift immediate above 31 | task 2.6     |

### To resolve

Unclear which side is wrong: the oracle's behaviour is ported for now, and each case is decided
jointly with the owner. Evidence and probes: [`AUDIT.md`](AUDIT.md).

| #     | Area                                                                                                                                                                                      | Guide says                              | Oracle does                                                              | Why unclear                                                                                                     |
| ----- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- | ------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------- |
| D2–D4 | `CLR`/`SET` Format 2, `QBBS`/`QBBC` Format 1, `WBS`/`WBC` Format 1 bit number                                                                                                             | `OP(255)` — immediates up to 255        | Rejects above 31 (`out of range (0-31)`)                                 | 255 cannot be encoded in the 5-bit field, so the guide is likely wrong; rejecting matches hardware              |
| D5    | `MOV` immediate vs destination width                                                                                                                                                      | `MOV REG1, OP(0xFFFFFFFF)` for any REG1 | Caps the immediate by the destination field width                        | The cap matches the hardware encoding; the guide's blanket range is likely wrong                                |
| D6    | Comment syntax                                                                                                                                                                            | 5.3.2.4: comments are `//` only         | Also accepts `;` to end of line and `/* … */` blocks                     | Following the guide would reject existing sources that use `;` — consumer impact (PB2)                          |
| D7    | `#include` quotes vs brackets                                                                                                                                                             | 5.3.2.2.2: "functionally equivalent"    | Quoted: relative to the including file, never `-I`; bracket: `-I` search | The guide's claim is ambiguous; the oracle's split matches C-preprocessor conventions that real sources rely on |
| T1–T7 | Count fields admitting 0; `ZERO`/`FILL` span; `XIN` operand 2 = r31; MVIx bracket notation; burst "register pointer"; `-D` vs `#define` override; label sharing a line with a dot command | See `AUDIT.md` "To resolve"             | See `AUDIT.md`                                                           | Ambiguous guide wording, or both readings defensible                                                            |

### Documentation errors confirmed

Guide examples that cannot assemble (found by the audit, recorded so nobody ports them as
behaviour): `mvi r2, *r1.b0` examples (5.3.4.3.18); `qbbs myLabel r3, r1` missing a comma
(5.3.4.3.12/13); `QBGT` in the QBEQ Definition (5.3.4.3.9); a missing comma in a scope
`.assign` (5.3.3). Nothing to port — the oracle's behaviour stands.

## Not reproduced: undefined behaviour of the oracle

These are behaviours of the C source that no Rust port can or should match byte-for-byte. The
Rust port itself never has undefined behaviour. Each row is a deliberate, dated decision; none
of them can appear in a corpus entry, because no stable expectation exists.

| Oracle behaviour                                                                            | Cause                                                                         | Rust behaviour                                                                                          | Decision   |
| ------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | ---------- |
| Hangs forever on an unterminated `/*` at end of file                                        | `ReadCharacter` returns −1 forever (`pasmpp.c:571–580`)                       | Report `Unterminated comment` as an error on the line where the comment opens, and stop                 | 2026-12-07 |
| Prints uninitialized stack bytes after `Expected EOL after '…'`                             | `NewFileName` printed before termination (`pasmpp.c:833`)                     | Print the name only, terminated                                                                         | 2026-12-07 |
| Hangs (stack overflow) on a label of 64–127 characters when writing `.dbg`                  | `strcpy` into `char[64]` (`pasm.c:603`)                                       | Reject the label with `Label too long`, with or without `-d`                                            | 2026-12-07 |
| Reads before its buffer on `-I` with nothing attached                                       | `new_dir[strlen(new_dir) - 1]` on an empty string (`path_utils.c:87–88`)      | Register the empty directory; an angle-bracket include then resolves as `/name`                         | 2026-12-07 |
| Writes one byte past the buffer when one substitution pushes a macro line to 255 characters | Length check uses `==`, not `>=` (`pasmmacro.c:308`, `:376–397`)              | Report `Macro expansion too long` and stop                                                              | 2026-12-07 |
| May read past `SourceName` for a source base name at the 64-byte limit                      | `char[64]` filled with `strncpy` (`pasmmacro.c:96`, `:142`, `:326`)           | Keep the full name; every message prints it complete                                                    | 2026-12-07 |
| Shift counts ≥ 32 differ per platform                                                       | Undefined in C; the oracle on arm64 masks to 5 bits                           | Mask to the low five bits (`count & 31`); matches arm64, to be confirmed on Linux                       | 2026-12-07 |
| Bytes ≥ 0x80 in character classification are undefined                                      | `char` passed to `isdigit`/`toupper` uncast (`pasmop.c:185`, `pasmdot.c:174`) | ASCII-only semantics: bytes ≥ 0x80 are neither digits nor letters, and compare equal only to themselves | 2026-12-07 |

Reproducible and therefore part of the contract, not a deviation: a `0xFF` byte in the source
is end of file (`char` is signed on all three targets), and a `.dbg` file-table entry of
exactly 63 characters is written as 64 bytes with no terminator (`pasm.c:618–623`).

## Triage when the two disagree

Three outcomes:

1. **The oracle is the contract and the port is wrong.** Fix the port; keep the corpus entry
   that found it as a regression.
2. **The oracle contradicts TI documentation.** Add a row to "Documentation over the oracle"
   with the citation, and make the port follow the documentation. If it is unclear which side
   is wrong, port the oracle's behaviour and list the case under "To resolve".
3. **The difference is out of scope.** It becomes a row of "Not reproduced", with a reason.

An agent running the port never adds a row to 2 or 3 silently: a clear case is recorded with
its evidence in the same change, and an unclear one is recorded only. Rows are never removed
without the owner.

## Improvements are not part of the port

Apart from the rows of "Documentation over the oracle", anything that would make pasm "better"
— friendlier messages, relaxed limits, accepting `#if` — is written to the follow-up list in
`PORTING.md` and shipped only after parity is proven, as a separate change with its own spec.

## Change log

- 2026-12-07 — Initial contract.
- 2026-12-07 — Owner's decisions: documentation over the oracle; `-z` trace and the three
  `clap` deviations accepted; "Not reproduced" completed and ratified; labels of 64+ characters
  rejected always; no attribution required (no TI source is stored in this repository).
- 2026-12-07 — Owner's decision: the banner carries no TI copyright. The utility prints
  `pasm <version>`, and the banner block becomes the second normalization.
- 2026-12-07 — Owner's decision: the generated-by line of `_bin.h` and `.bi` reads
  `This file is generated by the PASM.` instead of `the PRU assembler`; it becomes the third
  normalization.
- 2026-12-08 — Owner's decision, reversing the row above: the artifacts keep the oracle's
  exact line, `This file is generated by the PRU assembler.` The third normalization is
  removed; `_bin.h` and `.bi` are compared byte-for-byte again.
- 2026-12-07 — Task 1.5 audit: D1 recorded as a divergence; D2–D7 and T1–T7 recorded as to
  resolve; four guide example errors confirmed as documentation bugs. Source:
  [`AUDIT.md`](AUDIT.md).
- 2026-12-08 — Owner's decision: console **diagnostic text** is no longer compared
  byte-for-byte against the oracle. Still pinned byte-for-byte: every artifact, the exit
  code, the set of created files, the banner (normalized), the `Pass N : E Error(s),
  W Warning(s)` summary line, the `Writing Code Image` line, and the CLI grammar. Message
  wording and rendering become owned by pasm; the oracle's wording stays the meaning
  catalogue. The harness compares the pinned projection; the work is planned in the
  `diagnostics-rework` change (`openspec/changes/diagnostics-rework/`).
- 2026-12-08 — Owner's decision, second step: the oracle side-by-side harnesses are removed.
  The gate is the recorded corpus (artifacts, exit code, created-file set); the property
  harness runs without an oracle; `examples/record.rs` stays as the artifact-expectation
  source. Console output — banner, summary, diagnostics — is owned by pasm and is not
  compared. Implementation: `diagnostics-rework`.
