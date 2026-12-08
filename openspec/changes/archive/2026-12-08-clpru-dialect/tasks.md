# Tasks: clpru dialect

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Declarations

- [x] 1.1 `DOT_CMDS` gains `.global .def .ref .text .data .sect .retain .retainrefs .clink
      .list .nolist` (reserved names); `dot.rs` handles them as no-op declarations with
      loose operand parsing. …and verify: unit tests for the file-level and empty-operand
      scenarios of the spec, and no word is emitted for any of them.

## 2. Equates

- [x] 2.1 `.set` in the `name .set value` orientation: a new `DotRequest::Define` consumed
      by the engine through the preprocessor's define path, re-created per pass; a missing
      label and duplicate names are errors. …and verify: unit tests for the numeric-set,
      register-set and duplicate scenarios of the spec.
- [x] 2.2 `.asg replacement, name` maps to the same request with swapped operands.
      …and verify: the asg-substitution scenario test passes.

## 3. Data and pseudo-instruction

- [x] 3.1 `.word v1, …`: expression evaluation in `dot.rs`,
      `DotRequest::EmitWords` consumed by the engine through the `GenOp` path. …and
      verify: the two-literal, label-binding and listing-content scenarios pass.
- [x] 3.2 `ldi32` in `OP_TEXT` + `ProcessOp`: single `LDI` for 16-bit immediates, two
      words (upper first) otherwise. …and verify: unit tests pin the exact words for the
      small- and wide-immediate scenarios.

## 4. Docs and exit

- [x] 4.1 README dialect section (supported subset), AGENTS roadmap note, PORTING
      catalogue rows and verification. …and verify: all relative links resolve.
- [x] 4.2 Archive the change with `openspec archive clpru-dialect` and update the links in
      `AGENTS.md`. …and verify: `openspec validate --specs` passes and `openspec list` is
      empty.
