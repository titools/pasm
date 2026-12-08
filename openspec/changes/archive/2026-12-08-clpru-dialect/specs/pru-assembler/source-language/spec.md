# pru-assembler/source-language Delta

## ADDED Requirements

### Requirement: TI clpru directives

The assembler SHALL accept the `clpru` declarations `.global`, `.def`, `.ref`,
`.text`, `.data`, `.sect`, `.retain`, `.retainrefs`, `.clink`, `.list` and
`.nolist` as declarations with no effect on the image: operands are parsed
loosely (comma-separated names, or one quoted section name for `.sect`) and
ignored. They SHALL be case-sensitive reserved dot commands like the pasm
ones. The pasm dialect's existing acceptance SHALL NOT change.

#### Scenario: Declarations are accepted at file level

- **WHEN** a program contains `.global main`, `.def main`, `.ref helper`,
  `.text`, `.data`, `.sect ".text:main"`, `.retain`, `.retainrefs` and `.clink`
- **THEN** every line assembles without a diagnostic and none of them emits a
  word

#### Scenario: Empty operand list

- **WHEN** `.global` is written with no operands
- **THEN** the line assembles without a diagnostic

### Requirement: Set and asg equates

`name .set value` SHALL create the equate `name` with `value` as its
replacement text — the label of the line names the equate, not a program
label, and no word is emitted. `.asg replacement, name` SHALL create the
equate `name` with `replacement` as its replacement text. Both SHALL be
re-created every pass, participate in `CheckName` (a duplicate is an error),
and their names SHALL be usable as operands and as register names.

#### Scenario: A numeric set

- **WHEN** `x .set 1` is followed by `ldi r20, x`
- **THEN** the `ldi` encodes immediate 1

#### Scenario: A register set

- **WHEN** `x_register .set r20` is followed by `ldi x_register, 3`
- **THEN** the `ldi` encodes register r20

#### Scenario: An asg substitution

- **WHEN** `.asg R2, TEMP_REG` precedes `mov TEMP_REG, r3`
- **THEN** the line assembles as `mov r2, r3`

#### Scenario: A duplicate set is an error

- **WHEN** `x .set 1` appears twice
- **THEN** the second line reports a duplicate-name error and the run exits 1

### Requirement: Word data emission

`.word v1[, v2 …]` SHALL emit one word per operand at consecutive addresses,
each `v` evaluated by the full expression evaluator with the oracle's pass
semantics (pass 1 unknown labels read 0). A label on the same line SHALL bind
to the first emitted word.

#### Scenario: Two literal words

- **WHEN** `.word 1, 0xFF` follows `.origin 0`
- **THEN** the image contains words 1 and 255 at addresses 0 and 1

#### Scenario: Word with a label

- **WHEN** `tbl: .word 5, 6` is assembled
- **THEN** the label `tbl` resolves to the address of the word 5

### Requirement: ldi32 pseudo-instruction

`ldi32 rX, imm` SHALL assemble as one `LDI rX, imm` when `imm` fits 16 bits,
and as two words — `LDI rX.w2, imm[31:16]` first, then `LDI rX.w0,
imm[15:0]` — when it does not, mirroring the clpru pseudo-instruction.

#### Scenario: Small immediate

- **WHEN** `ldi32 r5, 1234` is assembled
- **THEN** exactly one word is emitted, encoding `ldi r5, 1234`

#### Scenario: Wide immediate

- **WHEN** `ldi32 r5, 0x00123456` is assembled
- **THEN** two words are emitted, loading the upper half first
