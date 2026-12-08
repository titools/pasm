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

## MODIFIED Requirements

### Requirement: Line structure

A logical line SHALL be split into an optional label and at most 15
operands, comma-separated, with outer blanks removed and inner blanks
kept. Term 0 SHALL be a run of letters, digits, `_`, `?` and `.` that
starts with a letter, `_`, `?` or `.`; any other first character SHALL
report `Syntax error in Cmd/Opcode`. The 16-operand cap and `?` in names
are raised for the TI `icss_*.inc` macros (`clpru-conditional`); pasm 0.87
allowed 11 operands and no `?`.

#### Scenario: Label with instruction

- **WHEN** a line is `L: ADD r1, r2`
- **THEN** the label `L` is defined and `ADD r1, r2` is assembled

#### Scenario: Two labels on one line

- **WHEN** a line is `L2: L3:`
- **THEN** the error `Two labels found on the same line` is reported

#### Scenario: Trailing comma

- **WHEN** a line is `ADD r1, r2, r3,`
- **THEN** it assembles exactly as `ADD r1, r2, r3`

#### Scenario: Missing commas

- **WHEN** a line is `ADD r1 r2 r3`
- **THEN** it is parsed as one operand and reports `Expected 3 operands`

#### Scenario: Empty operand

- **WHEN** a line is `ADD r1,,r3`
- **THEN** the error `Syntax error in parameter 2` is reported

#### Scenario: Too many operands

- **WHEN** a line has 16 operands
- **THEN** the error `Too many parameters on line` is reported

### Requirement: Macro parameter limits

A macro SHALL have at most 16 parameters; a 17th SHALL report
`Too many macro arguments`. Duplicate and out-of-order parameter names and
per-operand recovery keep the oracle's rules and messages. The 16 cap is
raised for the TI `icss_*.inc` macros (`clpru-conditional`); pasm 0.87
allowed 8.

#### Scenario: Optional parameter first

- **WHEN** a line is `.mparam a, b=5, c`
- **THEN** `Optional macro arguments must be listed last` is reported once
  and the macro keeps two parameters, one of them required

#### Scenario: Duplicate parameter name

- **WHEN** a line is `.mparam a, a`
- **THEN** `Duplicate macro argument name 'a'` is reported

#### Scenario: Too many parameters

- **WHEN** a `.mparam` line declares 17 parameters
- **THEN** `Too many macro arguments` is reported

### Requirement: Operand start characters

An operand SHALL start with a letter, a digit or one of `_ . # - ( " & *
?`. Any other first character, including `+`, `,` and `~`, SHALL report
the error `Syntax error in parameter %d` with the 1-based operand number.
The `?` is raised for the TI local-label convention
(`clpru-conditional`); pasm 0.87 rejected it.

#### Scenario: Operand starting with a plus

- **WHEN** a line is `ADD r1, r2, +1`
- **THEN** the error `Syntax error in parameter 3` is reported

### Requirement: Macro argument count checks

The assembler SHALL check the argument count: more arguments than
parameters SHALL report `Expected no more than %d arguments on '%s'` and
abort the invocation. Fewer arguments than parameters SHALL NOT be an
error: a parameter without a supplied argument expands to its default or,
without one, to an empty string — the TI `icss_*.inc` macros are invoked
with fewer arguments than they declare (`clpru-conditional`); pasm 0.87
reported `Expected at least %d arguments on '%s'`.

#### Scenario: Too few arguments

- **WHEN** a macro with two parameters is invoked with one argument
- **THEN** the second parameter expands to an empty string and no
  diagnostic is reported

#### Scenario: Too many arguments

- **WHEN** a macro with two parameters is invoked with three arguments
- **THEN** `Expected no more than 2 arguments on 'M'` is reported
