# pru-assembler/source-language Delta

## MODIFIED Requirements

### Requirement: TI clpru directives

The assembler SHALL accept the `clpru` declarations `.global`, `.def`, `.ref`,
`.text`, `.data`, `.sect`, `.retain`, `.retainrefs`, `.clink`, `.list`,
`.nolist` and `.bss` as declarations with no effect on the image: operands are
parsed loosely and ignored. They SHALL be case-sensitive reserved dot commands
like the pasm ones; the pasm dialect's acceptance SHALL NOT change.

#### Scenario: Declarations are accepted at file level

- **WHEN** a program contains `.global main`, `.def main`, `.ref helper`,
  `.text`, `.data`, `.sect ".text:main"`, `.retain`, `.retainrefs`, `.clink`
  and `.bss table, 64`
- **THEN** every line assembles without a diagnostic and none of them emits a
  word

#### Scenario: Empty operand list

- **WHEN** `.global` is written with no operands
- **THEN** the line assembles without a diagnostic

## ADDED Requirements

### Requirement: Conditional assembly

`.if expr`, `.elseif expr`, `.else` and `.endif` SHALL control assembly
conditionally, with a nesting stack independent of the `#ifdef` one. `expr` is
evaluated by the full expression evaluator over the current equates; a
non-zero result enables the block. Lines inside a false block except the
directives of this family SHALL be skipped without creating anything.
`.elseif` SHALL re-test only when no earlier branch of the same level was
taken; `.else` SHALL enable the remaining branch once.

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

### Requirement: Macro directive orientation

`name .macro p1[, p2 …]` SHALL open a macro named `name` with the listed
parameters, equivalent to a pasm `.macro name` whose body starts with
`.mparam p1[, p2 …]`. The macro SHALL end at `.endm` as usual and expand the
same way.

#### Scenario: clpru macro with two parameters

- **WHEN** `m_add .macro a, b` with a body using `a` and `b` is invoked as
  `m_add r10, r11`
- **THEN** the body assembles with `a` → `r10` and `b` → `r11`
