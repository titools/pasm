# Tasks: clpru conditional assembly

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Conditional stack

- [x] 1.1 `.if`/`.elseif`/`.else`/`.endif` in `DOT_CMDS`; handlers evaluate `expr` via
      `Expression` over the current lookup and drive a clpru level stack in the
      preprocessor; the reader skips lines inside false blocks (the four directives stay
      processed). …and verify: unit tests for the else-pick, nesting and macro-parameter
      comparison scenarios of the spec.
- [x] 1.2 `$defined("N")` / `$isdefed("N")` / `$isdefed(N)` → 1/0 and logical `!` on a
      parenthesised expression. …and verify: the defined-guard scenario test passes.

## 2. Macro orientation

- [x] 2.1 `name .macro p1, p2` routes to the macro machinery with a synthesized
      `.mparam` prelude. …and verify: the clpru-macro-with-two-parameters scenario test
      passes.

## 3. Academy flip

- [x] 3.1 Vendor `icss_constant_defines.inc` and `icss_program_flow_macros.inc` (BSD-style
      TI notice headers preserved), restore the two `.include` lines in
      `intc_mcu.asm`, and move it from `PARTIAL` to `CLEAN` in `tests/academy.rs`.
      …and verify: `cargo test --test academy` passes with `intc_mcu` in the clean set.

## 4. Docs and exit

- [x] 4.1 README dialect section, AGENTS roadmap note; `PORTING.md` removed by owner
      decision, so no catalogue rows are added.
      …and verify: all relative links resolve.
- [x] 4.2 Archive the change with `openspec archive clpru-conditional` and update the
      links in `AGENTS.md`. …and verify: `openspec validate --specs` passes and
      `openspec list` is empty.
