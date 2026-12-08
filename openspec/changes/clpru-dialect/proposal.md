# clpru dialect

## Why

Real PRU sources — including every `TexasInstruments/open-pru` academy lab (`academy/*/firmware/*.asm`, BSD-3-Clause) — are written for TI's `clpru` toolchain, not for pasm. Assembling them with pasm today fails on `;`-comments (already supported), `.set`-equates, `.asg` text substitution, `.sect`/`.global`/`.retain`-style directives, and the `ldi32` pseudo-instruction. The owner asked for the `clpru` dialect (README roadmap): assembly written for TI's toolchain must assemble without hand edits.

## What Changes

- New dot commands, accepted unconditionally (the pasm dialect keeps working unchanged):
  - No-op declarations, matching the clpru forms: `.global`, `.def`, `.ref` (comma-separated name lists), `.text`, `.data`, `.sect "name"`, `.retain`, `.retainrefs`, `.clink`, `.list`, `.nolist`.
  - `.set` in the clpru orientation `name .set value`: the line's label becomes an equate with `value` as its replacement text (registers allowed, exactly like `#define name value`); the equate is re-created every pass.
  - `.asg text, name`: the second operand becomes an equate named by the first operand's *swap* — precisely `.asg replacement, name` — also re-created per pass.
  - `.word v1[, v2 …]`: one word per operand at the current offset, values from the full expression evaluator with pass-1/pass-2 label semantics.
- New opcode `ldi32 rX, imm`: one `LDI` when the immediate fits 16 bits, two words (upper half first) otherwise — the clpru pseudo-instruction, mirroring `MOV`'s split.
- NOT changed: the pasm dialect's existing acceptance, encodings, artifacts, exit codes.

## Capabilities

- New Capabilities: none.
- Modified Capabilities:
  - `pru-assembler/source-language` — new requirements: `TI clpru directives`, `Set and asg equates`, `Word data emission`, `ldi32 pseudo-instruction`.

## Impact

- `src/isa.rs` (`DOT_CMDS`, `OP_TEXT`, token types), `src/dot.rs` (handlers, new `DotRequest`s), `src/assemble.rs` (dispatch of the new requests, equate creation via the preprocessor), `src/encode.rs` (`ldi32` coding).
- Tests: unit tests per directive family, UI cases, academy-sample assembly test (with the `academy-corpus` change vendoring the sources next).
