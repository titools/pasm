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

### Requirement: Include directive

`.include "file"` / `.include <file>` SHALL include the named file at the
point of the directive, with the resolution rules of `#include`: quoted forms
resolve against the including file's directory first and never through the
`-I` search; angle forms resolve through the `-I` search. The included file is
processed in full (directives, equates, macros, conditionals) at the point of
inclusion; failures inside it are reported against its own basename.

#### Scenario: Include resolves quoted against the including directory

- **WHEN** `dir/main.asm` contains `.include "defs.inc"` and `dir/defs.inc`
  exists
- **THEN** the included file's lines are assembled at the point of the
  directive

#### Scenario: Include failure is fatal against the included basename

- **WHEN** a program contains `.include "gone.inc"` and the file does not
  exist
- **THEN** the run reports a fatal error naming the resolved path, prints
  `Aborting...` and exits 1
