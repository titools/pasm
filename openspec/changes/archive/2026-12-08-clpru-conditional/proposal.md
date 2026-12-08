# clpru conditional assembly

## Why

The last blocker for the vendored `open-pru` academy `intc_mcu` lab (and for TI's shipped
`icss_program_flow_macros.inc` / `icss_constant_defines.inc`) is clpru conditional
assembly: `.if expr` / `.elseif expr` / `.else` / `.endif` with `$defined("name")` /
`$isdefed("name")` predicates, logical `!`, and the clpru macro orientation
`name .macro arg1, arg2` (name and parameters on the directive line). The owner listed
conditional assembly as the remaining follow-up of the clpru dialect work.

## What Changes

- New directives, evaluated by the full expression evaluator over equates and macro
  parameters: `.if expr`, `.elseif expr`, `.else`, `.endif`. A nesting stack in the
  preprocessor (parallel to the `#ifdef` one): lines inside a false block are skipped;
  `.elseif` re-tests only if no earlier branch was taken; `.else` inverts once.
- `$defined("name")` / `$isdefed("name")` / `$isdefed(name)` predicates resolve to 1/0
  (equate known?); logical `!` on a parenthesised expression is supported as `1 - (expr)`.
- clpru macro orientation: `name .macro a, b, …` opens a macro named `name` with those
  parameters — implemented by synthesizing a `.mparam a, b` body prelude for the existing
  `MacroEnter` machinery.
- The `intc_mcu` academy sample moves to the clean set once its two `.inc` dependencies
  are vendored (BSD-style TI notice headers preserved); their `m_…` macros use `.if
  sections > N` over macro parameters, which works through text substitution.
- NOT changed: pasm `#ifdef`/`#ifndef`/`#else`/`#endif` semantics, encodings, artifacts.

## Capabilities

- Modified Capabilities:
  - `pru-assembler/source-language` — `TI clpru directives` gains the conditional family;
    new requirements `Conditional assembly` and `Macro directive orientation`.

## Impact

- `src/preprocess.rs` (clpru stack + `$defined` preprocessing), `src/isa.rs` (4 new
  `DOT_CMDS`), `src/dot.rs` (handlers returning skip-control requests), `src/assemble.rs`
  (clpru macro orientation), `tests/fixtures/academy/` (+2 `.inc` files, intc_mcu moves
  gates), `tests/academy.rs` (intc_mcu joins the clean set).
