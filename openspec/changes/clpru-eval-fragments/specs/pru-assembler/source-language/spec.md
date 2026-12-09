# pru-assembler/source-language Delta

## MODIFIED Requirements

### Requirement: Conditional assembly

`.if expr`, `.elseif expr`, `.else` and `.endif` SHALL control assembly
conditionally, with a nesting stack independent of the `#ifdef` one. `expr` is
evaluated by the full expression evaluator over the current equates; a
non-zero result enables the block. Lines inside a false block except the
directives of this family SHALL be skipped without creating anything.
`.elseif` SHALL re-test only when no earlier branch of the same level was
taken; `.else` SHALL enable the remaining branch once. In the clpru dialect
`expr` SHALL additionally accept the comparison tier (`=`, `==`, `!=`, `<`,
`<=`, `>`, `>=`), the logical operators `&&` and `||` (non-zero operands are
true, the result is 1 or 0, after the comparisons), a leading logical `!`,
`$defined("N")` / `$isdefed`, and the string functions `$symcmp(a, b)` (the
signed three-way comparison of two strings) and `$symlen(x)` (the length of
the expanded operand). The expression operand of `.if`/`.elseif` SHALL run to
end of line, so function arguments may contain commas.

#### Scenario: A defined guard includes once

- **WHEN** a program wraps its body in
  `.if !$defined("G")` … `.endif` and defines `G` with `.set` right before the
  `.if`
- **THEN** the block assembles exactly once and a second inclusion with the
  same guard is skipped

#### Scenario: Macro parameter comparison

- **WHEN** a macro body contains `.if sections > 0 … .endif` and the macro is
  invoked with `sections` = 3
- **THEN** the block assembles (the parameter substitutes to 3)

#### Scenario: Else picks the other branch

- **WHEN** `.if 0` … `.else` … `.endif` guards a `.word 7`
- **THEN** `.word 7` assembles (the `.else` branch is taken)

#### Scenario: Nesting

- **WHEN** `.if 1` contains `.if 0 … .endif` and then a `.word 9`
- **THEN** only `.word 9` assembles

#### Scenario: Defined predicate and logical not

- **WHEN** `.if !$defined("G")` guards a block and `.set` defines `G` inside
  it
- **THEN** the block assembles once; a second inclusion with the same guard is
  skipped because `$defined("G")` now evaluates to 1

#### Scenario: Logical and and or

- **WHEN** `.if 1 = 1 && 2 = 2` guards a word and `.if 1 = 2 || 1 = 1` guards
  another
- **THEN** both blocks assemble

#### Scenario: Logical precedence follows the comparisons

- **WHEN** `.if 1 = 2 || 2 = 2 && 3 = 3` guards a word
- **THEN** the block assembles — the `&&` binds before the `||`

#### Scenario: String comparison function

- **WHEN** `.if $symcmp("a", "a") = 0` guards a word
- **THEN** the block assembles

#### Scenario: String length function

- **WHEN** `.if $symlen("ab") = 2` guards a word
- **THEN** the block assembles

### Requirement: Set and asg equates

`name .set value` SHALL create the equate `name` with `value` as its
replacement text — the label of the line names the equate, not a program
label, and no word is emitted. `.asg replacement, name` SHALL create the
equate `name` with `replacement` as its replacement text. Both SHALL be
re-created every pass, participate in `CheckName` (a duplicate is an error),
and their names SHALL be usable as operands and as register names. The
assigned name SHALL NOT substitute on its own line: `.asg "R2", TEMP_REG`
defines `TEMP_REG` even when an earlier `TEMP_REG` exists as text on the line.

#### Scenario: A numeric set

- **WHEN** `x .set 1` is followed by `ldi r20, x`
- **THEN** the `ldi` encodes immediate 1

#### Scenario: A register set

- **WHEN** `x_register .set r20` is followed by `ldi x_register, 3`
- **THEN** the `ldi` encodes register r20

#### Scenario: An asg substitution

- **WHEN** `.asg R2, TEMP_REG` precedes `mov TEMP_REG, r3`
- **THEN** the line assembles as `mov r2, r3`

#### Scenario: A set name is expanded on later lines

- **WHEN** `x .set 1` appears twice
- **THEN** the second line reads `1 .set 1` (the equate expands before
  parsing, exactly as `#define` does) and reports `Syntax error in
  Cmd/Opcode`; the run exits 1

#### Scenario: The asg target does not substitute on its line

- **WHEN** `.asg R2, TEMP_REG` follows an earlier `.asg R1, TEMP_REG`
- **THEN** the second line defines `TEMP_REG` as `R2` (the target name stays
  verbatim instead of expanding to the old target)

## ADDED Requirements

### Requirement: Var and eval substitution symbols

`.var name[, name …]` SHALL declare substitution symbols with empty values:
the names join the equate table and substitute to nothing until assigned.
Collisions — reserved words, existing labels, equates, structures, scopes or
macros — SHALL report per name and skip it; the remaining names still declare.
`.eval name = expression` SHALL evaluate immediately and define or reassign
`name`: a numeric expression through the evaluator (a held self-reference
resolves symbolically, so `.eval i = i + 1` works), or a concatenation of
quoted strings and expanded symbols around `+`. A repeat `.eval` assignment
SHALL overwrite in place, unlike `.set`'s duplicate error. The expression
operand SHALL run to end of line.

#### Scenario: Var declares empty symbols

- **WHEN** `.var i` is followed by `.eval i = 5` and `ldi32 r5, i`
- **THEN** the `ldi32` encodes immediate 5

#### Scenario: Var collision reports and continues

- **WHEN** `.var x` follows `x .set 1`
- **THEN** the line reports `'x' is already an equate` and the run exits 1

#### Scenario: Eval computes immediately

- **WHEN** `.eval i = 2*3` is followed by `.if i = 6` guarding a word
- **THEN** the block assembles

#### Scenario: Eval reassigns in place

- **WHEN** `.eval i = 1` is followed by `.eval i = 2`
- **THEN** no diagnostic is reported and `i` reads 2 afterwards

#### Scenario: Eval self-reference counts

- **WHEN** `.var i`, `.eval i = 1`, `.eval i = i + 1`, `.eval i = i + 1` run
  and `.if i = 3` guards a word
- **THEN** the block assembles

#### Scenario: Eval concatenates strings

- **WHEN** `.eval s = "ab" + "c"` is followed by `.if $symlen(s) = 3` guarding
  a word
- **THEN** the block assembles

#### Scenario: Eval without an assignment is an error

- **WHEN** `.eval i 5` is assembled
- **THEN** the line reports the expected `name = expression` shape and the run
  exits 1
