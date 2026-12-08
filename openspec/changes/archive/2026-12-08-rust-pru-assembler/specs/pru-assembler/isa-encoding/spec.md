# Spec Delta: pru-assembler/isa-encoding

## Purpose

Defines which instructions the assembler accepts per PRU core version (V0–V3)
and how instructions and their register, constant-table and immediate operands
encode into 32-bit words, as pasm 0.87 actually does it. pasm 0.87 has no
encoding table: its only table is the mnemonic list `OpText[]`, and every word
is built by hand per opcode inside `ProcessOp` (`pasmop.c`). The TI reference
documentation is a cross-check, not the source of the layout.

## ADDED Requirements

### Requirement: Mnemonic lookup

The first term of a line SHALL be matched case-insensitively against the 72 mnemonics of the pasm 0.87 list `OpText[]` (entry 0 is the sentinel `$ERROR$`). A first term that is not a mnemonic MUST be reported as `Invalid opcode` and SHALL take the failed-instruction placeholder. There is no `NOP` mnemonic on any core version.

#### Scenario: Typo in mnemonic

- **WHEN** the source contains `MOUV r1, 100`
- **THEN** the assembler SHALL report `<file>:<line>: Error: Invalid opcode`, count one error for the line and emit the placeholder word `0xFFFFFFFF`

#### Scenario: No plain NOP

- **WHEN** `NOP` is assembled with `-V0`, `-V1`, `-V2` or `-V3`
- **THEN** the assembler SHALL report `Invalid opcode`
- **AND** the only NOP mnemonics SHALL be `NOP0`–`NOPF`, available on V3 only

#### Scenario: Mnemonic comes first

- **WHEN** a line reads `r1 MOV`
- **THEN** the assembler SHALL report `Invalid opcode`

#### Scenario: Mnemonic letter case

- **WHEN** `add r1, r2, r3` is written in any mix of letter cases
- **THEN** it SHALL encode exactly like `ADD r1, r2, r3`

### Requirement: Core version selects the accepted mnemonics

`-V0`, `-V1`, `-V2` and `-V3` (`-x` = `-V0`, `-X` = `-V2`; default `-V1`) SHALL select the core version, and the assembler SHALL accept exactly the mnemonics available on that version: 39 on V0, 45 on V1, 48 on V2 and 69 on V3. A mnemonic that exists but is not available on the selected version MUST be rejected with `Instruction illegal with specified core version`.

#### Scenario: Default core version

- **WHEN** no `-V#`, `-x` or `-X` flag is given
- **THEN** the core version SHALL be V1

#### Scenario: V0 accepts 39 mnemonics

- **WHEN** the core version is V0
- **THEN** `LMBD`, `SCAN`, `MVIB`, `MVIW`, `MVID`, `HALT`, `SLP`, `ZERO`, `FILL`, `XIN`, `XOUT`, `XCHG`, `SXIN`, `SXOUT`, `SXCHG`, `LOOP`, `ILOOP` and `NOP0`–`NOPF` SHALL each be rejected with `Instruction illegal with specified core version`

#### Scenario: V1 accepts 45 mnemonics

- **WHEN** the core version is V1
- **THEN** `LFC`, `STC`, `FILL`, `XIN`, `XOUT`, `XCHG`, `SXIN`, `SXOUT`, `SXCHG`, `LOOP`, `ILOOP` and `NOP0`–`NOPF` SHALL each be rejected with `Instruction illegal with specified core version`

#### Scenario: V2 accepts 48 mnemonics

- **WHEN** the core version is V2
- **THEN** `LFC`, `STC`, `SCAN`, `SXIN`, `SXOUT`, `SXCHG`, `LOOP`, `ILOOP` and `NOP0`–`NOPF` SHALL each be rejected with `Instruction illegal with specified core version`

#### Scenario: V3 accepts 69 mnemonics

- **WHEN** the core version is V3
- **THEN** only `LFC`, `STC` and `SCAN` SHALL be rejected, each with `Instruction illegal with specified core version`

### Requirement: Mnemonic availability by core version

The assembler SHALL gate mnemonics by the first version supporting them: `LFC` and `STC` on V0 only; `SCAN` on V1 only; `LMBD`, `MVIB`, `MVIW`, `MVID` (register form), `HALT`, `SLP`, `ZERO` from V1; `XIN`, `XOUT`, `XCHG`, `FILL` and the indirect `*` form of `MVIB`/`MVIW`/`MVID` from V2; `NOP0`–`NOPF`, `SXIN`, `SXOUT`, `SXCHG`, `LOOP`, `ILOOP` from V3. Every other mnemonic SHALL be accepted on all four versions.

#### Scenario: LFC and STC exist on V0 only

- **WHEN** `LFC r1, 5` is assembled with `-V1`, `-V2` or `-V3`
- **THEN** the assembler SHALL report `Instruction illegal with specified core version`
- **AND** with `-V0` it SHALL encode to `0xb10005e1`

#### Scenario: SCAN exists on V1 only

- **WHEN** `SCAN r1, 100` is assembled with `-V0`, `-V2` or `-V3`
- **THEN** the assembler SHALL report `Instruction illegal with specified core version`
- **AND** with `-V1` it SHALL encode to `0x2964e1e1`

#### Scenario: Indirect MVIx exists from V2 only

- **WHEN** `MVIB *r1.b0++, *r1.b3` is assembled with `-V0` or `-V1`
- **THEN** the assembler SHALL report `This form of MVIx illegal with specified core version`

### Requirement: Check order inside an instruction case

For every mnemonic the assembler SHALL test in this order: core version, operand count, each operand from left to right, instruction-specific semantic checks, then encode. The version check MUST precede the operand-count check; the one late gate is the V2 check on the indirect form of `MVIB`/`MVIW`/`MVID`, reached only after the count check and after an operand fails register-only classification.

#### Scenario: Same line, different message per core version

- **WHEN** `MVIB r1, *r2, 2` is assembled with `-V0`
- **THEN** the assembler SHALL report `Instruction illegal with specified core version`
- **AND** with `-V1`, `-V2` or `-V3` it SHALL report `3 operand mode not supported on this core`

#### Scenario: First failing check wins

- **WHEN** an instruction has several invalid operands
- **THEN** only the first failure SHALL be reported and no word of the instruction SHALL be encoded

### Requirement: Instruction words are built by hand per opcode

pasm 0.87 has no encoding table: `OpText[]` is its only table and `pru_ins.h` defines no bit-field layout. The assembler SHALL build each word by OR-ing the mnemonic's opcode constant with the shifted value and field of each parsed operand, after rewriting the operands to a canonical form. No value SHALL be masked before it is shifted into place; the operand range checks alone keep the fields apart.

#### Scenario: HALT is a fixed word

- **WHEN** `HALT` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit the single word `0x2a000000` (`0x15<<25`)

#### Scenario: HALT takes no operands

- **WHEN** the source contains `HALT r1`
- **THEN** the assembler SHALL report `Expected no operands`

### Requirement: Arithmetic instruction encoding

`ADD`, `ADC`, `SUB`, `SUC`, `LSL`, `LSR`, `RSB`, `RSC`, `AND`, `OR`, `XOR`, `NOT`, `MIN`, `MAX`, `CLR` and `SET` SHALL encode as `opcode<<25 | immflag<<24 | op3.field<<21 | op3.reg<<16 | op2.field<<13 | op2.reg<<8 | op1.field<<5 | op1.reg`, where the arithmetic opcode is the mnemonic's `OpText` index minus 1 (ADD `0x00` … SET `0x0F`). An immediate third operand SHALL sit in bits 23:16 with bit 24 set.

#### Scenario: ADD with three full registers

- **WHEN** `ADD r1, r2, r3` is assembled on any core version
- **THEN** the assembler SHALL emit `0x00e3e2e1`

#### Scenario: ADD with byte and word fields

- **WHEN** `add r1.b2, r2.w1, r3.b1` is assembled
- **THEN** the assembler SHALL emit `0x0023a241`
- **AND** `add r1, r2, r3.w0` SHALL encode to `0x0083e2e1`

#### Scenario: ADD with an immediate third operand

- **WHEN** `add r1.w0.b1, r2, 3` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x0103e221`

#### Scenario: Negative immediate

- **WHEN** `add r1, r2, -1` is assembled
- **THEN** the assembler SHALL report `Operand 3 immediate value out of range (0-255)`

#### Scenario: Wrong operand count

- **WHEN** the source contains `ADD r1, r2` or `ADD r1 r2 r3`
- **THEN** the assembler SHALL report `Expected 3 operands`

#### Scenario: Other mnemonics on the arithmetic layout

- **WHEN** `LMBD`, `SCAN`, `NOP0`–`NOPF`, `MOV` or a register-form `MVIB`/`MVIW`/`MVID` is encoded
- **THEN** the arithmetic layout SHALL be used with the opcode `0x13`, `0x14`, `0x50 + n`, or `0x08` (the `AND` opcode) respectively

#### Scenario: NOP0 on V3

- **WHEN** `NOP0 r1, r2, r3` is assembled with `-V3`
- **THEN** the assembler SHALL emit `0xa0e3e2e1`

### Requirement: LDI encoding

`LDI` SHALL take exactly two operands, the second an immediate in 0–65535, and encode as `0x24<<24 | field<<5 | reg | imm16<<8`.

#### Scenario: LDI with a 16-bit immediate

- **WHEN** `LDI r1, 0x1234` is assembled
- **THEN** the assembler SHALL emit `0x241234e1`

#### Scenario: Immediate range

- **WHEN** `LDI r1, 0x10000` is assembled
- **THEN** the assembler SHALL report `Operand 2 immediate value out of range (0-65535)`

#### Scenario: Wrong operand count

- **WHEN** the source contains `LDI r1` or `LDI r1, 1, 2`
- **THEN** the assembler SHALL report `Expected 2 operands`

### Requirement: MOV encoding

`MOV Rn, Rs` SHALL encode as `AND Rn, Rs, Rs`. `MOV` to a byte or word field with an immediate SHALL encode as `LDI`, the immediate range following the destination field (0–255 or 0–65535). `MOV` to a full register with an immediate above `0xFFFF` SHALL emit two `LDI` words, high half first: `LDI Rn.w2, imm>>16`, then `LDI Rn.w0, imm&0xFFFF`.

#### Scenario: Register to register

- **WHEN** `MOV r1, r2` is assembled
- **THEN** the emitted word SHALL equal the word for `AND r1, r2, r2`

#### Scenario: 32-bit immediate

- **WHEN** `mov r1, 0x12345678` is assembled
- **THEN** the assembler SHALL emit the two words `0x241234c1 24567881`

#### Scenario: Immediate range follows the field

- **WHEN** `MOV r1.b0, 0x100` is assembled
- **THEN** the assembler SHALL report `Operand 2 immediate value out of range (0-255)`
- **AND** `MOV r1.w0, 0x100` SHALL be accepted as an `LDI`

### Requirement: MVIx encoding

`MVIB`, `MVIW`, `MVID` without `*` (V1 and later) SHALL encode as `AND` with the source field clipped to the move size. With `*` (V2 and later) they SHALL encode as `0x16<<25 | itype<<21 | (size/2)<<16 | op2.field<<13 | op2.reg<<8 | op1.field<<5 | op1.reg`. On V1 and later, three operands MUST be rejected with `3 operand mode not supported on this core`.

#### Scenario: Register form narrows the source

- **WHEN** `MVIB r1.w0, r2` is assembled
- **THEN** the source field SHALL be `r2.b0`
- **AND** `MVIB` SHALL map `.w0`/`.w1`/`.w2` to `.b0`/`.b1`/`.b2` and a full register to `.b0`; `MVIW` a full register to `.w0`; `MVID` SHALL not narrow

#### Scenario: Register form word

- **WHEN** `mvib r1.b0, r2.b1` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x10222201`

#### Scenario: Indirect form words

- **WHEN** `mvib *r1.b0++, *r1.b3` is assembled with `-V2` or later
- **THEN** the assembler SHALL emit `0x2d206101`
- **AND** `MVIB *r1.b0++,*r1.b1++` SHALL encode to `0x2d402101`

#### Scenario: Three operands

- **WHEN** `MVIB r1, *r2, b2` is assembled with `-V1` or later
- **THEN** the assembler SHALL report `3 operand mode not supported on this core`

#### Scenario: Unreserved but valid register name

- **WHEN** `MVIB r001, r2` is assembled with `-V1` or later
- **THEN** the assembler SHALL report `No indirection specified (use MOV)`

#### Scenario: Wrong operand count

- **WHEN** the source contains `MVID r1`
- **THEN** the assembler SHALL report `Expected 2 operands`

### Requirement: CLR, SET and NOT operand rewrites

`CLR` and `SET` SHALL keep opcodes 14 and 15 on the arithmetic layout; their one- and two-operand forms SHALL be rewritten to the three-operand form, an `Rn.Tn` operand becoming `Rn, #n`. `NOT` with two operands SHALL get an implicit third operand `#0` with the immediate flag set.

#### Scenario: CLR with a bit operand

- **WHEN** `clr r1, r2.t5` is assembled
- **THEN** the assembler SHALL emit `0x1d05e2e1`, the word for `CLR r1, r2, #5`

#### Scenario: CLR with a bit number

- **WHEN** `clr r1, 5` is assembled
- **THEN** the assembler SHALL emit `0x1d05e1e1`

#### Scenario: NOT with two operands

- **WHEN** `NOT r1, r2` is assembled
- **THEN** the assembler SHALL emit `0x1700e2e1`

#### Scenario: Operand counts

- **WHEN** the source contains `CLR r1, r2, r3, r4`
- **THEN** the assembler SHALL report `Expected 1 to 3 operands`
- **AND** `CLR r1` SHALL give `Single operand mode must specify .T field`, and `NOT r1` SHALL give `Expected 2 or 3 operands on NOT`

### Requirement: Register operand form

A register operand SHALL be `Rn` (n ≤ 31) optionally followed by `.b0`–`.b3` and `.w0`–`.w2` selectors; selector letters are case-insensitive, so `.W1` is silently accepted. Each `.Wn` MUST satisfy `n*8+16 <= width` and each `.Bn` `n*8+8 <= width`, width starting at 32; the final field code derives from the resulting width and offset. Any other spelling MUST be reported as `Operand %d '%s' invalid register or register mode`.

#### Scenario: Field codes

- **WHEN** a register operand carries selectors
- **THEN** the field code SHALL be `7_0`=0, `15_8`=1, `23_16`=2, `31_24`=3, `15_0`=4, `23_8`=5, `31_16`=6, `31_0`=7
- **AND** the register number SHALL go to bits 4:0, 12:8, 20:16 and the field to bits 7:5, 15:13, 23:21 for operands 1, 2 and 3

#### Scenario: Byte and word selectors

- **WHEN** `mvib r1.b0, r2.b1` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x10222201`
- **AND** `.w2` SHALL be a legal selector

#### Scenario: Selector letter case

- **WHEN** `ADD r1, R2.W1, r3` is assembled
- **THEN** it SHALL be accepted and encode exactly like `ADD r1, r2.w1, r3`

#### Scenario: Chained selectors

- **WHEN** `add r1.w0.b1, r2, 3` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x0103e221`
- **AND** with `-V0` it SHALL report `Operand 1 'r1.w0.b1' invalid register or register mode`

#### Scenario: Repeated same-width selectors

- **WHEN** an operand reads `r2.w0.w0` or `r2.b0.b0`
- **THEN** it SHALL carry the same field as `r2.w0` or `r2.b0`

#### Scenario: Out-of-range register

- **WHEN** `ADD r32, r2, r3` is assembled
- **THEN** the assembler SHALL report `Operand 1 'r32' invalid register or register mode`

#### Scenario: Leading zeros

- **WHEN** `r0001` is used as a register operand
- **THEN** it SHALL parse as `r1`

### Requirement: Bit-field operand form

`Rn.t0`–`Rn.t31` SHALL be accepted only where a bit operand is allowed: operand 2 of `CLR`/`SET` and of `QBBS`/`QBBC`/`WBC`/`WBS`. `.Tn` MUST end the operand and MUST satisfy `n < width`; used elsewhere it MUST be reported as `Operand %d use of .T field not allowed here` before any range check.

#### Scenario: Bit operand where allowed

- **WHEN** `clr r1, r2.t5` or `QBBS lbl, r1.t5` is assembled
- **THEN** the assembler SHALL emit `0x1d05e2e1` or `0xd705e1fc` respectively

#### Scenario: Bit operand elsewhere

- **WHEN** `ADD r1, r2.t3, r3` is assembled
- **THEN** the assembler SHALL report `Operand 2 use of .T field not allowed here`

#### Scenario: Bit number against the width

- **WHEN** an operand reads `r2.b3.t7` or `r2.w1.t15`
- **THEN** it SHALL be accepted
- **AND** `r2.b3.t8` and `r2.w1.t16` SHALL be reported as `Operand %d '%s' invalid register or register mode`

### Requirement: Constant-table and byte-count operands

A constant-table operand SHALL be `C0`–`C31` with no field suffix; anything else MUST be reported as `Operand %d invalid constant table entry '%s'`. A byte-count operand SHALL be `B0`–`B3`, else `Operand %d invalid byte count '%s'`, and SHALL be encoded as the count code `124 + b`.

#### Scenario: Constant-table operand

- **WHEN** `lbco r1, c31, 0, 4` is assembled
- **THEN** the assembler SHALL emit `0x91003f81`
- **AND** `lbco r1, c32, 0, 4` SHALL be reported as `Operand 2 invalid constant table entry 'c32'`

#### Scenario: Byte-count operand

- **WHEN** `lbbo r1.b3, r2, 0, b0` is assembled
- **THEN** the assembler SHALL emit `0xff00c261`
- **AND** `lbbo r1, r2, 0, b4` SHALL be reported as `Operand 4 invalid byte count 'b4'`

### Requirement: Immediate operand parsing

An immediate operand SHALL be parsed by stripping one leading `#` and evaluating the rest as an expression; `#` MUST be stripped only here. The result is unsigned 32-bit and MUST satisfy `min <= val <= max`. A reserved token other than an `&` address MUST be reported as `Operand %d reserved word '%s' not legal here`; a failed expression yields the expression's own diagnostic plus `Operand %d error in expression`.

#### Scenario: Hash prefix is stripped only for immediates

- **WHEN** `JMP #16` is assembled
- **THEN** the word SHALL equal the word for `JMP 16`
- **AND** `QBA #16` SHALL be reported as `Operand 1 error in expression`

#### Scenario: Negative value

- **WHEN** `add r1, r2, -1` or `add r1, r2, #-1` is assembled
- **THEN** the assembler SHALL report `Operand 3 immediate value out of range (0-255)`

#### Scenario: Register address as an immediate

- **WHEN** `add r1, r2, &r3` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x010ce2e1`, the word for `ADD r1, r2, #12`

#### Scenario: Reserved token

- **WHEN** an operand that must be an immediate is a register or constant-table name
- **THEN** the assembler SHALL report `Operand %d reserved word '%s' not legal here`

#### Scenario: Failed expression

- **WHEN** an immediate expression names an unknown label
- **THEN** pass 1 SHALL evaluate it to 0 without a diagnostic
- **AND** pass 2 SHALL report `Not found: '<name>'` followed by `Operand %d error in expression`

### Requirement: Immediate ranges for ALU, MOV and jump operands

The assembler SHALL check every immediate against the range of its operand position: 0–255 for arithmetic operand 3, `MOV` to a byte field, `SCAN`, `LFC`/`STC` operand 2, `STC` operand 3 and quick-branch operand 3; 0–31 for a `CLR`/`SET` bit number and bit-test operand 3; 0–65535 for `MOV` to a 16-bit field and `JAL`/`JMP`/`CALL` targets; 0–`0xFFFFFFFF` for `MOV` to a full register. A violation MUST be reported as `Operand %d immediate value out of range (%d-%d)`.

#### Scenario: Arithmetic third operand

- **WHEN** `add r1, r2, -1` is assembled
- **THEN** the assembler SHALL report `Operand 3 immediate value out of range (0-255)`

#### Scenario: Bit number

- **WHEN** `clr r1, 32` is assembled
- **THEN** the assembler SHALL report `Operand 2 immediate value out of range (0-31)`

#### Scenario: Jump target

- **WHEN** `JMP 65535` is assembled
- **THEN** the assembler SHALL emit `0x21ffff00`
- **AND** `JMP 65536` SHALL be reported as `Operand 1 immediate value out of range (0-65535)`

#### Scenario: MOV to a full register

- **WHEN** `MOV r1, 0xFFFFFFFF` is assembled
- **THEN** the immediate SHALL be accepted and encode as two `LDI` words

### Requirement: Immediate ranges for burst, exchange, ZERO, FILL, LOOP and SLP

The assembler SHALL check: burst length and `XIN`/`XOUT`/`XCHG` length 1–124; `XIN`-family operand 2 as an address and `ZERO`/`FILL` start 0–123; `ZERO`/`FILL` length 0–124; burst operand 1 as an address and `MVIx` `*&` addresses 0–127; `XIN`-family operand 1 (thread) 0–253; `LOOP` count 1–256; `SLP` operand 0–1. A violation MUST be reported as `Operand %d immediate value out of range (%d-%d)`.

#### Scenario: Burst length

- **WHEN** `LBBO r1, r2, 0, 125` is assembled
- **THEN** the assembler SHALL report `Operand 4 immediate value out of range (1-124)`

#### Scenario: SLP operand

- **WHEN** `SLP 2` is assembled with `-V1` or later
- **THEN** the assembler SHALL report `Operand 1 immediate value out of range (0-1)`

#### Scenario: ZERO start

- **WHEN** `ZERO 124, 1` is assembled with `-V1` or later
- **THEN** the assembler SHALL report `Operand 1 immediate value out of range (0-123)`

### Requirement: Pointer operands for indirect MVIx

The operands of an indirect `MVIB`/`MVIW`/`MVID` SHALL have the form `*R1.bN`, `*R1.bN++` or `*--R1.bN` with N in 0–3; any other register MUST be reported as `RegFile pointers must be R1.b0 through R1.b3`. The operand modes SHALL be packed into `itype` as destination mode × 4 + source mode, with 0 = register, 1 = `*R`, 2 = `*R++`, 3 = `*--R`.

#### Scenario: Pointer modes

- **WHEN** `mvib *r1.b0++, *r1.b3` is assembled with `-V2` or later
- **THEN** the assembler SHALL emit `0x2d206101` (`itype` 9)
- **AND** `MVIB *r1.b0++,*r1.b1++` SHALL encode to `0x2d402101` (`itype` 10)

#### Scenario: Pointer on the wrong register

- **WHEN** `MVIB *r2.b0, r1` is assembled with `-V2` or later
- **THEN** the assembler SHALL report `RegFile pointers must be R1.b0 through R1.b3`

#### Scenario: Pointer without a byte field

- **WHEN** `MVIB *r1, r2` is assembled with `-V2` or later
- **THEN** the assembler SHALL report `RegFile pointers must be R1.b0 through R1.b3`

### Requirement: Register-address operands

In an immediate position, `&rN` optionally followed by `.Wn`/`.Bn` selectors SHALL evaluate to the register-file byte address `reg*4 + offset` on a little-endian core, so `&r0`–`&r31` give 0–124. On V0 the form MUST NOT be recognised and falls to label lookup. A `&rN` token SHALL never be taken as a register operand.

#### Scenario: Little-endian values

- **WHEN** `&r5`, `&r5.w1`, `&r5.w2`, `&r1.b2`, `&r5.b3`, `&r5.w1.b1`, `&r5.w2.b1` or `&r31` appears in an expression
- **THEN** the value SHALL be 20, 21, 22, 6, 23, 22, 23 or 124 respectively

#### Scenario: Rejected spellings fall to label lookup

- **WHEN** `&r32`, `&r5.w3`, `&r5.b4`, `&r5.t3`, `&r5.x1`, `&r` or `&r120` appears in an expression
- **THEN** the token SHALL be looked up as a label, and pass 2 SHALL report `Not found: '&r32'` for the first of them

#### Scenario: On V0

- **WHEN** `&r5` is used in an expression with `-V0`
- **THEN** it SHALL not be treated as a register address and SHALL fall to label lookup

#### Scenario: As an indirect-form address

- **WHEN** `mvid *&r4, r2` is assembled with `-V1` or later
- **THEN** the assembler SHALL emit `0x10e2e2e4`

#### Scenario: Address and alignment limits

- **WHEN** the address plus the access size exceeds 128
- **THEN** the assembler SHALL report `Operand %d, field extends past register file`
- **AND** a 4-byte access at `addr & 3 != 0`, or a 2-byte access at `addr & 3 == 3`, SHALL be reported as `Operand %d, this field alignment not supported`

### Requirement: Burst instruction encoding

`SBBO`, `LBBO`, `SBCO` and `LBCO` SHALL take exactly four operands and encode as `g<<28 | cnt[6:4]<<25 | immflag<<24 | op3.field<<21 | op3.reg<<16 | cnt[3:1]<<13 | op2<<8 | cnt[0]<<7 | bo<<5 | op1.reg` with g = E, F, 8, 9 respectively. The burst count n (1–124) SHALL be encoded as n−1, or as `124 + b` for a `Bb` operand.

#### Scenario: SBBO

- **WHEN** `SBBO r1.b1,r2,3,4` is assembled on a little-endian core
- **THEN** the assembler SHALL emit `0xe10322a1`

#### Scenario: LBCO with a constant-table base

- **WHEN** `lbco r1, c31, 0, 4` is assembled
- **THEN** the assembler SHALL emit `0x91003f81`

#### Scenario: Byte-count length

- **WHEN** `lbbo r1.b3, r2, 0, b0` is assembled
- **THEN** the assembler SHALL emit `0xff00c261`

#### Scenario: Base register must be 32-bit

- **WHEN** `SBBO r1, r2.b0, 0, 4` is assembled
- **THEN** the assembler SHALL report `Register fields not allowed on operand 2`

#### Scenario: Wrong operand count

- **WHEN** the source contains `SBBO r1, r2, 0`
- **THEN** the assembler SHALL report `Expected 4 operands`

### Requirement: Exchange instruction encoding

`XIN`, `XOUT`, `XCHG` (V2 and later) and `SXIN`, `SXOUT`, `SXCHG` (V3) SHALL encode as `(0x5D/0x5E/0x5F)<<23 [| 1<<14] | thread<<15 | count<<7 | bo<<5 | reg`, where `count` is `length − 1` or `124 + b`, and operand 2 is a register (`reg` in bits 4:0, field in 7:5) or an address (`addr>>2` in 4:0, `addr&3` in 7:5).

#### Scenario: XIN

- **WHEN** `XIN 253,r1,124` is assembled with `-V2` or later
- **THEN** the assembler SHALL emit `0x2efebd81`

#### Scenario: SXIN

- **WHEN** `SXIN 3,r1,2` is assembled with `-V3`
- **THEN** the assembler SHALL emit `0x2e81c081`

#### Scenario: Used by ZERO and FILL

- **WHEN** `ZERO` or `FILL` is assembled with `-V2` or later
- **THEN** one word of this form SHALL be emitted, with thread 255 for `ZERO` and 254 for `FILL`

### Requirement: LFC and STC encoding

`LFC Rn, #imm` (V0 only) SHALL encode as `0xB<<28 | 1<<24 | imm8<<8 | field<<5 | reg`. `STC` SHALL encode as `0xA<<28 | src2 | imm8<<8 | field<<5 | reg`, where `src2` is operand 3: a register as `field<<21 | reg<<16`, an immediate as `imm<<16 | 1<<24`; with two operands it defaults to operand 1 `.b3` when operand 1 is a full register, otherwise to `#0`.

#### Scenario: LFC

- **WHEN** `LFC r1,5` is assembled with `-V0`
- **THEN** the assembler SHALL emit `0xb10005e1`

#### Scenario: STC with a default operand 3

- **WHEN** `STC r1,5` is assembled with `-V0`
- **THEN** the assembler SHALL emit `0xa06105e1`
- **AND** `STC r1.w0,5` SHALL encode to `0xa1000581`

#### Scenario: Operand counts

- **WHEN** the source contains `STC r1`
- **THEN** the assembler SHALL report `Expected 2 or 3 operands`
- **AND** `LFC r1, 5, 6` SHALL be reported as `Expected 2 operands`

### Requirement: JMP, JAL, CALL and RET encoding

`JMP` and `RET` SHALL encode as `0x10<<25 | target`, `JAL` and `CALL` as `0x11<<25 | target | op1.field<<5 | op1.reg`, where `target` is `field<<21 | reg<<16` for a register and `imm16<<8 | 1<<24` for an immediate. `CALL` and `RET` SHALL use the return register (default `r30.w0`, set by `.setcallreg`) in place of operand 1.

#### Scenario: Absolute immediate target

- **WHEN** `jmp 10` is assembled at any code offset
- **THEN** the assembler SHALL emit `0x21000a00`
- **AND** `JMP #65535` SHALL encode to `0x21ffff00`

#### Scenario: Register target

- **WHEN** `JMP r5.w2` or `JAL r3,r4.w0` is assembled
- **THEN** the assembler SHALL emit `0x20c50000` or `0x228400e3` respectively
- **AND** `JAL r3,65535` SHALL encode to `0x23ffffe3`

#### Scenario: CALL and RET

- **WHEN** `CALL 10` or `RET` is assembled with the default return register
- **THEN** a `JAL` word with operand 1 `r30.w0`, or a `JMP` word to `r30.w0`, SHALL be emitted

#### Scenario: Operand counts

- **WHEN** the source contains a bare `JMP`
- **THEN** the assembler SHALL report `Expected 1 operand`
- **AND** `RET r1` SHALL give `Expected no operands` and `JAL r3` SHALL give `Expected 2 operands`

#### Scenario: Legacy V0 default origin

- **WHEN** no `.origin` is given and the core version is V0
- **THEN** the word `0x21000900` (`JMP #0x9`) SHALL be written at word 8 and code SHALL start at word 9

### Requirement: Quick branch encoding

`QBLT`, `QBEQ`, `QBGT`, `QBNE`, `QBLE` and `QBGE` SHALL encode as `g<<27 | off[9:8]<<25 | immflag<<24 | op3.field<<21 | op3.reg<<16 | op2.field<<13 | op2.reg<<8 | off[7:0]` with g = 9, A, C, D, B, E; `QBBS` and `QBBC` use the same layout with g = `0x1A` and `0x19`. `WBC`/`WBS` SHALL emit `QBBS`/`QBBC` words with offset 0. `QBA` SHALL encode as `0xF<<27 | off[9:8]<<25 | 1<<24 | off[7:0]`.

#### Scenario: Conditional quick branch

- **WHEN** `QBNE l,r1,r2` is assembled
- **THEN** the assembler SHALL emit `0x68e2e108`

#### Scenario: Bit test branches

- **WHEN** `QBBS lbl,r1.t5` or `WBS r1.t3` is assembled
- **THEN** the assembler SHALL emit `0xd705e1fc` or `0xc903e100` respectively

#### Scenario: QBA

- **WHEN** the two lines `qba 10` and `qba 10` are assembled at words 0 and 1
- **THEN** the assembler SHALL emit `0x7900000a 0x79000009`

#### Scenario: Operand counts

- **WHEN** the source contains `QBNE l, r1`
- **THEN** the assembler SHALL report `Expected 3 operands`
- **AND** `QBBS lbl` SHALL give `Expected 2 to 3 operands`, `QBBS lbl, r1` SHALL give `Two operand mode must specify .T field` and `QBBS lbl, r1.t5, 5` SHALL give `Three operand mode may not use .T field`

#### Scenario: WBC and QBA counts

- **WHEN** the source contains `WBC r1.t3, r2` or a bare `QBA`
- **THEN** the assembler SHALL report `Expected 1 to 2 operands` or `Expected 1 operand` respectively

### Requirement: LOOP and ILOOP encoding

`LOOP` and `ILOOP` (V3) SHALL encode as `0x3<<28 [| 1<<15] | counter | off8`, where `counter` is `field<<21 | reg<<16` for a register and `(count−1)<<16 | 1<<24` for an immediate count. The count MUST be 1–256; an immediate count of 0 SHALL be reported as `Null loop count`.

#### Scenario: ILOOP with a register count

- **WHEN** `ILOOP l,r2` is assembled with `-V3`
- **THEN** the assembler SHALL emit `0x30e28005`

#### Scenario: Zero count

- **WHEN** `LOOP 0, l` is assembled with `-V3`
- **THEN** the assembler SHALL report `Null loop count`

### Requirement: Branch target encoding

Quick branches (`QBxx`, `QBA`, `WBC`, `WBS`) and `LOOP`/`ILOOP` SHALL encode `target − CodeOffset`, where `CodeOffset` is the word address of the branch instruction itself, as a 10-bit two's-complement offset (8 bits for `LOOP`). `JMP`, `JAL` and `CALL` with an immediate SHALL encode the absolute 16-bit word address instead.

#### Scenario: Quick branch is relative to its own address

- **WHEN** the two lines `qba 10` and `qba 10` are assembled at words 0 and 1
- **THEN** the assembler SHALL emit `0x7900000a 0x79000009`

#### Scenario: JMP is absolute

- **WHEN** `jmp 10` is assembled at any code offset
- **THEN** the assembler SHALL emit `0x21000a00`

#### Scenario: Negative offset

- **WHEN** `QBA` targets a label 3 words before the branch
- **THEN** the assembler SHALL emit `0x7f0000fd`

### Requirement: Branch range checks happen in pass 2 only

A quick-branch offset MUST lie in −512…511 and a `LOOP`/`ILOOP` offset in 2…255. The assembler SHALL skip both checks in pass 1 and report `Operand %d relative jump out of range` or `Operand %d invalid loop termination point` only in pass 2.

#### Scenario: Branch out of range

- **WHEN** a quick branch targets a label more than 511 words ahead or 512 words back
- **THEN** pass 1 SHALL report nothing and pass 2 SHALL report `Operand %d relative jump out of range`

#### Scenario: Loop termination out of range

- **WHEN** a `LOOP` or `ILOOP` offset is below 2 or above 255
- **THEN** pass 1 SHALL report nothing and pass 2 SHALL report `Operand %d invalid loop termination point`

### Requirement: Multi-word instructions

`SLP n` SHALL emit two words on V1 and V2 (`0x1F<<25 | n<<23`, then `0x8<<25`) and one word on V3. `ZERO` SHALL emit a loop of `LDI Rn, #0` words on V1 (1 to 33 words) and a single `XIN`-form word on V2 and later. Words SHALL be emitted only after all operands parse; a failing multi-word instruction MUST NOT emit part of itself.

#### Scenario: SLP per core version

- **WHEN** `SLP 1` is assembled with `-V3`
- **THEN** the assembler SHALL emit the single word `0x3e800000`
- **AND** with `-V1` or `-V2` it SHALL emit `0x3e800000` followed by `0x8<<25`, the second word listed as `slp 1` too

#### Scenario: ZERO per core version

- **WHEN** `zero 1, 122` is assembled with `-V1`
- **THEN** the assembler SHALL emit 33 `LDI` words, the same on little- and big-endian cores
- **AND** `zero 1, 100` with `-V2` or later SHALL emit one `XIN`-form word

#### Scenario: Size may change between passes

- **WHEN** the word count of a V1 `ZERO` or of a `MOV` with a large immediate depends on a forward label
- **THEN** pass 1 (label value 0) and pass 2 MAY lay out the program differently, and the driver SHALL report the offset change

### Requirement: Instruction-specific semantic checks

The assembler SHALL enforce: `SCAN` operand 1 is a full register (`Register fields not allowed on operand 1`); `SBBO`/`LBBO` operand 2 is a full register (`Register fields not allowed on operand 2`); `XIN`/`XOUT`/`XCHG` operand 2 is not `r31` (`Operand 2 R31 is illegal`); `ZERO` and `FILL` satisfy `start + len <= 124` and `len != 0`.

#### Scenario: SCAN destination

- **WHEN** `SCAN r1.b0, 100` is assembled with `-V1`
- **THEN** the assembler SHALL report `Register fields not allowed on operand 1`

#### Scenario: XIN destination

- **WHEN** `XOUT 0, r31, 10` is assembled with `-V2` or later
- **THEN** the assembler SHALL report `Operand 2 R31 is illegal`

#### Scenario: FILL lengths

- **WHEN** `FILL &r0, 125` or `FILL &r0, 0` is assembled with `-V2` or later
- **THEN** the assembler SHALL report `Length exceeds register file length` or `Zero length fill` respectively

#### Scenario: ZERO lengths

- **WHEN** `ZERO 1, 124` or `ZERO 1, 0` is assembled with `-V1` or later
- **THEN** the assembler SHALL report `Clear length exceeds register file length` or `Zero length clear` respectively

### Requirement: Failed instruction placeholder

When an instruction fails to encode, in either pass, the assembler SHALL emit the word `0xFFFFFFFF` in its place so the code offset advances by one; later labels shift by one word. Errors raised before opcode dispatch SHALL occupy no word. `0xFFFFFFFF` doubles as the listing error marker, so a legitimate `.codeword -1` is flagged too.

#### Scenario: Failed operand check

- **WHEN** `add r1, r2, -1` is assembled
- **THEN** the assembler SHALL report `Operand 3 immediate value out of range (0-255)` and SHALL emit `0xFFFFFFFF` at that word

#### Scenario: Parse error before dispatch

- **WHEN** the source contains `ADD r1,,r3`
- **THEN** the assembler SHALL report `Syntax error in parameter 2` and SHALL emit no word for the line

#### Scenario: Listing marker

- **WHEN** `.codeword -1` is assembled
- **THEN** its `0xFFFFFFFF` word SHALL be flagged as an error in the listing

### Requirement: Pass structure and pass-2 abort

The assembler SHALL run pass 1 (layout and labels; unknown labels evaluate to 0; line errors do not stop the pass) and, only when pass 1 has no errors, pass 2 (listing output; stops at the first failed line of a file, propagated through `#include`). If the final code offset then differs from pass 1, the driver MUST print the prefix-less `Error: Offset changed between pass 1 and pass 2`.

#### Scenario: One bad line among twelve

- **WHEN** one line among twelve fails in both passes and is not the last word
- **THEN** the summary SHALL read `Pass 1 : 1 Error(s)` and `Pass 2 : 2 Error(s)`, the second being `Error: Offset changed between pass 1 and pass 2` without a `file:line` prefix

#### Scenario: Error on the last word

- **WHEN** the only failing line produces the last word of the program
- **THEN** pass 2 SHALL stop there and no `Offset changed` error SHALL be added

#### Scenario: Error cap

- **WHEN** the error count reaches 25 in either pass
- **THEN** the assembler SHALL print `Aborting...` and abandon the file

#### Scenario: Program size

- **WHEN** the code offset reaches 16384
- **THEN** the assembler SHALL report the fatal `Max program size exceeded`

### Requirement: Big-endian core field remap

`-E` SHALL change the encoding in exactly four places, each a remap of the register field value: burst operand 1, `XIN`-family operand 2, `ZERO` on V1 and the `&rN` address conversion. Arithmetic, `LDI` and `JAL` field bits MUST NOT be remapped.

#### Scenario: Burst byte offset

- **WHEN** `lbbo r1.b0, r2, 0, 4` is assembled with `-V0`
- **THEN** the word SHALL be `0xf1002281` on a little-endian core and `0xf10022e1` with `-E`

#### Scenario: Byte-offset values

- **WHEN** the burst or `XIN`-family byte-offset field is derived from the destination field
- **THEN** it SHALL be 0, 1, 2, 3 for `7_0`, `15_8`, `23_16`, `31_24` on a little-endian core
- **AND** with `-E` it SHALL be 0 for `31_0`, 3 for `7_0`, 2 for `15_8`/`23_8`, 1 for `23_16`/`31_16`, 0 for `31_24` and 2 for `15_0`

#### Scenario: Register addresses on a big-endian core

- **WHEN** `&r5.w1`, `&r5.w2`, `&r5.b1`, `&r5.b3`, `&r5.w1.b1` or `&r0.b3` appears in an expression with `-E`
- **THEN** the value SHALL be 20, 20, 22, 20, 21 or 0 respectively

### Requirement: Operand splitting before encoding

Operands SHALL be comma-separated after one blank or tab following the mnemonic, at most 11 of them; a trailing comma MUST be accepted. An operand whose first character is not a letter, digit, `_`, `.`, `#`, `-`, `(`, `"`, `&` or `*`, or an empty operand, SHALL be reported as `Syntax error in parameter %d`; the 12th operand as `Too many parameters on line`.

#### Scenario: Trailing comma

- **WHEN** the source contains `ADD r1, r2, r3,`
- **THEN** the line SHALL assemble exactly like `ADD r1, r2, r3`

#### Scenario: Empty operand

- **WHEN** the source contains `ADD r1,,r3`
- **THEN** the assembler SHALL report `Syntax error in parameter 2`

#### Scenario: Missing commas

- **WHEN** the source contains `ADD r1 r2 r3`
- **THEN** the line SHALL be read as one operand and MUST fail with `Expected 3 operands`

#### Scenario: Too many operands

- **WHEN** a line has 11 operands
- **THEN** all SHALL be parsed
- **AND** a 12th operand SHALL be reported as `Too many parameters on line`

#### Scenario: Term length

- **WHEN** an operand reaches 127 characters, or the mnemonic does
- **THEN** the assembler SHALL report `Parameter %d too long` or `Cmd/Opcode too long`

### Requirement: Instruction diagnostic format

Every instruction diagnostic SHALL be printed on stderr as `<file>:<line>: Error: <message>` and counted in the current pass; `%d` in an operand message SHALL be the 1-based operand number. The assembler MUST use the exact pasm 0.87 wording given in this delta.

#### Scenario: Located message

- **WHEN** `add r1, r2, -1` is on line 3 of `a.p`
- **THEN** the assembler SHALL print `a.p:3: Error: Operand 3 immediate value out of range (0-255)` on stderr

#### Scenario: No message after a failed gate

- **WHEN** a line fails its core-version gate
- **THEN** no operand diagnostic SHALL be added for that line
