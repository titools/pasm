# clpru eval fragments

## Why

The roadmap kept the remaining `clpru` substitution fragments — `.var`/`.eval`,
`$symcmp`/`$symlen`, and the logical `&&`/`||` operators in `.if` — as unscheduled
follow-ups, and the README listed them under Non-goals. The owner asked to close the gap:
the dialect itself is supported, these are its last documented pieces, and each one is
small.

## What Changes

- `.var name[, name …]` (clpru): declares substitution symbols with empty values.
  Collisions with reserved words, labels, equates, structs/scopes and macros report and
  skip that name; the remaining names still declare.
- `.eval name = expression` (clpru): evaluates immediately (numeric through the expression
  evaluator, or a quoted-string concatenation around `+`) and defines or reassigns `name`.
  A repeat assignment overwrites in place (unlike `.set`'s duplicate error); the classic
  counter `.eval i = i + 1` works — the target name does not substitute on its own line and
  resolves symbolically in the evaluator.
- `$symcmp(a, b)` and `$symlen(x)` in conditional expressions: rewritten to their numeric
  results at evaluation time — strcmp's −1/0/1 (compared on the u32 domain, so the idiom is
  `= 0`) and the string length.
- `&&` and `||` in conditional expressions: the logical tier (non-zero is true, result 1/0,
  precedences 8 and 9, after the comparisons), clpru dialect only.
- Tokenizer support: the expression parameter of `.if`/`.elseif`/`.eval` runs to end of
  line, so `$symcmp("a", "b")` keeps its comma (the byte-level parameter split is
  comma-delimited).
- Target protection: `.eval`/`.asg`/`.var` hold their assigned names busy during the line's
  substitution scan, so `.eval count = 2` no longer expands the LHS to its old value.

## Capabilities

- New Capabilities: none.
- Modified Capabilities:
  - `pru-assembler/source-language` — `Conditional assembly` gains the logical operators
    and the `$symcmp`/`$symlen` functions; new `Var and eval substitution symbols`
    requirement; `Set and asg equates` notes the target protection.

## Impact

- `src/isa.rs` (`DOT_CMDS` +2), `src/dot.rs` (arms 40/41, `DotRequest::DeclareVars`,
  `DotEnv::equate_lookup`), `src/preprocess.rs` (`declare_vars`, the redefinable `define`
  path, `$symcmp`/`$symlen` rewriting, target hold), `src/expr.rs` (the `&&`/`||` scanner
  tier), `src/srcline.rs` (expression-to-EOL parameter).
- Tests: dot/preprocess/expr unit tests, two library-level end-to-end tests (a guarded
  program and the counter idiom).
