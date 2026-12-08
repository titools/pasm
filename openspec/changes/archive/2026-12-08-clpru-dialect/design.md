# Design: clpru dialect

## Context

`TexasInstruments/open-pru` academy labs (BSD-3-Clause, verified in the repo headers) are
written in the `clpru` dialect: `.set`-equates in the `name .set value` orientation, `.asg`
text substitutions, declaration directives (`.global`/`.sect`/`.retain`…), the `ldi32`
pseudo-instruction, and `;` comments. `;` comments are already accepted; everything else
fails today.

## Decisions

### 1. Acceptance widens, semantics stay minimal

The directives are accepted unconditionally — no dialect flag. A flag would force every
academy file's build script to pass it, defeating the "assembles without hand edits" goal.
Acceptance is additive: pasm-dialect programs behave exactly as before, because none of the
new dot commands collide with pasm's twenty.

### 2. Directive table

`DOT_CMDS` grows by eleven entries (`.global .def .ref .text .data .sect .retain
.retainrefs .clink .list .nolist`), making them reserved names like every dot command.
Handlers in `dot.rs` parse operands loosely and return `Done`: name lists are split on
commas and ignored, `.sect` accepts one quoted string. `.end` already exists in pasm.

### 3. `.set`: the label becomes the equate name

clpru writes `name .set value` — the name sits in the label slot. The dot handler cannot
create equates (they live in the preprocessor), so it returns a new
`DotRequest::Define { name, value }`, and the engine's `run_dot_request` calls the
preprocessor's define path (the same one `-D` uses), re-created every pass exactly like
command-line equates. Rules: a line without a label reports an error; `CheckName`
duplicates are errors; the value is raw replacement text (registers allowed). The label is
deliberately *not* added to the label table.

`.asg replacement, name` maps to the same request with the operands swapped; one caveat is
documented: replacement text longer than the equate limit reports the equate error.

### 4. `.word`: full expression semantics, engine emission

Values are evaluated in `dot.rs` with the shared `Expression` path (pass-1 unknown labels
read 0, pass 2 reports `Not found`), collected into `DotRequest::EmitWords(Vec<u32>)`; the
engine emits each through the same `GenOp` path as `.codeword`, so listing lines, file
attribution and `ValidateOffset` behave identically. A label on the line binds before the
first word because label processing precedes the dispatch — verified by a unit test.

### 5. `ldi32`: a real opcode entry

`OP_TEXT` gains `LDI32` (making it reserved, so a stray `ldi32` never parses as a label),
and `ProcessOp` handles it: 0–0xFFFF → single `LDI`; wider → two `LDI`s, upper half first
(the same split `MOV` uses). `.set`-defined register names work because equate expansion
precedes operand parsing.

## Risks

- Widening acceptance: a pasm program that used `name .set value` as an error now
  assembles. That is the requested capability; recorded in the spec delta.
- `.asg` with text exceeding the equate length limit degrades to an equate error rather
  than a dedicated message; acceptable for the academy corpus, documented.

## Migration plan

Table and handlers first, then `.set`/`.asg`, then `.word`, then `ldi32` — each with unit
tests; the academy-sample assembly test lands with the `academy-corpus` change that vendors
the sources.
