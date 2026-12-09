# Design: clpru eval fragments

## Context

`clpru-dialect` and `clpru-conditional` landed the declaration directives, `.set`/`.asg`,
`.word`, `ldi32`, conditional assembly (`.if` family, `$defined`/`$isdefed`, `!`,
comparisons) and `name .macro params`. Four documented pieces stayed out because the
vendored `icss_*.inc` files do not use them: `.var`, `.eval`, `$symcmp`/`$symlen`, and the
logical `&&`/`||`. This change closes them.

## Decisions

### 1. Substitution symbols live in the equate table

`.var` declares equates with empty values; `.eval` stores the computed number as the
replacement text (or the concatenated string). Textual substitution — the existing
`ParseSource` scan — then works everywhere an equate already does: operands, `.if`
expressions, macro bodies. No second symbol table, no new lookup path.

### 2. Assignment targets do not substitute on their own line

`.eval count = 2` used to expand `count` (to its old value, empty after `.var`) before the
line reached the handler, turning the parameter into `= 2`. The preprocessor now detects
`.eval`/`.asg`/`.var` lines and holds the assigned names busy for the scan — the same
mechanism the self-reference guard uses — so the line arrives intact. `.eval`'s RHS keeps
expanding; a held self-reference (`i = i + 1`) resolves symbolically: the handler
evaluates with a lookup that falls back to the equate's numeric value. Non-numeric equate
values stay unknown, preserving the pass-1-reads-0 / pass-2-reports asymmetry of labels.

### 3. The expression parameter runs to end of line

The byte-level parameter split is comma-delimited (an inherited quirk), so
`.if $symcmp("a", "b") = 0` split into three parameters. For `.if`/`.elseif`/`.eval` — the
three commands whose operand is an expression — parameter 1 now consumes to end of line and
skips the operand-start check (an expression may begin with `(`, `!`, `$`, `-`…). `.var`
keeps the comma split: its operands are comma-separated names.

### 4. Logical operators and string functions in the clpru tier

`&&`/`||` join `exp_get_operation` behind the `Dialect::Clpru` gate, before the single-char
bitwise `&`/`|` forms, with precedences 8 and 9 (after the comparisons at 7); `apply` maps
non-zero operands to 1/0. `$symcmp(a, b)` and `$symlen(x)` rewrite to their numeric results
in `preprocess_clpru_expr` — the same place `$defined` and `!` already rewrite — so the
evaluator sees plain arithmetic. `$symcmp` compares on the u32 domain: −1 surfaces as
`0xFFFF_FFFF`, so the documented idiom is `= 0`.

## Risks

- The to-EOL parameter changes the tokenizer for three commands; the pasm dialect uses
  none of them, and no corpus entry does either.
- The busy-hold runs on every `.eval`/`.asg`/`.var` line; the held names are exactly the
  assignment targets, so unrelated substitution on those lines is unaffected.
