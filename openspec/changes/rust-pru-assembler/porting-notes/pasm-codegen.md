# Porting notes: pasm.c — line parsing and instruction encoding

Line numbers refer to upstream pasm_source/ (master). The C source is authoritative; these notes only index it.
Every encoding and every diagnostic marked "verified" was reproduced on an oracle built from `/tmp/pasm-src`
with `gcc -D_UNIX_` (binary left at `/tmp/pasm-probe/pasm.mac`).

## Summary

- `ParseSourceLine` (pasm.c:888-1006) only splits a preprocessed line into at most 12 NUL-terminated terms
  (`SRCLINE.Term[]`, pasm.h:97-101). It does **not** classify operands, dispatch dot commands, or call code
  generation — that is its only non-macro caller, `ProcessSourceLine` (pasm.c:796-878).
- There is **no encoding table**. `pasmop.c` holds one table, the mnemonic list `OpText[]` (pasmop.c:73-78).
  The 32-bit words are built by hand-written shift/or expressions inside `ProcessOp` (pasmop.c:250-1618),
  one `switch` over the mnemonic index with `goto` shared tails. `pru_ins.h` defines only the operand model
  (`PRU_ARG`, `ARGTYPE_*`, `FIELDTYPE_*`, `OP_*`), not bit fields.
- Brief corrections: `ParseSourceLine` is 888-1006, not 888-1018; no table named `pasmcdetab` exists in this
  source (the dot-command table is `DotCmds[]`, pasmdot.c:91-94).
- The mnemonic always comes first: `r1 MOV` is `Invalid opcode`. Operands are comma-separated after one
  blank/tab delimiter. Mnemonics, dot commands and register/field letters are case-insensitive.
- One instruction = one `GenOp` call per word. Only `SLP` (<V3), `ZERO` (<V2) and `MOV Rn, #imm` with a
  32-bit destination and `imm > 0xFFFF` produce more than one word.
- Branch offsets (`QBxx`, `QBA`, `WBC`, `WBS`, `LOOP`, `ILOOP`) are **relative to the instruction's own
  word address**, `(int)value - CodeOffset`. `JMP`/`CALL`/`JAL` take **absolute** word addresses.

## Function inventory

| Function            | Lines                       | Purpose                                                                  | Calls (hand-off points)                                                                                                                                                                 |
| ------------------- | --------------------------- | ------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ProcessSourceFile` | pasm.c:759-786              | line loop; aborts on `FatalError \|\| Errors >= 25` (767-768)            | `GetSourceLine` (pasmpp.c), `ProcessSourceLine`                                                                                                                                         |
| `ProcessSourceLine` | pasm.c:796-878              | parse, label, dispatch, error placeholder                                | `ParseSourceLine`, `ValidateOffset`, `LabelCreate`, `CheckMacro`, `StructParamProcess` (pasmstruct.c), `DotCommand` (pasmdot.c:139), `ProcessMacro` (pasmmacro.c), `ProcessOp`, `GenOp` |
| `ParseSourceLine`   | pasm.c:888-1006             | split `src` into `SRCLINE`                                               | `LabelChar` (pasm.c:1118), `Report`                                                                                                                                                     |
| `GenOp`             | pasm.c:1019-1049            | append one word at `ProgramImage[CodeOffset++]`, optional listing line   | `ValidateOffset`                                                                                                                                                                        |
| `ValidateOffset`    | pasm.c:1255-1291            | lazy default origin 8 or V0 legacy word; size check                      | `Report`                                                                                                                                                                                |
| `Report`            | pasm.c:1057-1108            | diagnostic format and counters                                           | —                                                                                                                                                                                       |
| `CheckOpcode`       | pasmop.c:98-111             | `stricmp` scan of `OpText[1..72]`, returns `OP_` index or 0              | —                                                                                                                                                                                       |
| `CheckTokenType`    | pasmop.c:118-247            | operand classification flags (see Term model)                            | `CheckOpcode`, `CheckDotCommand`                                                                                                                                                        |
| `ProcessOp`         | pasmop.c:250-1618           | **the encoder**                                                          | `GetRegister` (1644), `GetImValue` (1799), `GetConstant` (1856), `GetR0offset` (1910), `GetJmpOffset` (1964), `GetLoopOffset` (2010), `Offset2Reg` (2055), `GenOp`                      |
| `Expression`        | pasmexp.c (decl pasm.h:527) | `int Expression(ps, char *s, uint *pResult, int *pIndex)`, `<0` on error | not analyzed here                                                                                                                                                                       |

`ParseSourceLine` is also called from pasmmacro.c:157 (macro body scan) — out of region.

## Term model

Input contract: `src` is a preprocessed line with **no leading white space, no comment, no newline**
(verified: indented source lines assemble). The `length` parameter is unused.

| Step                    | Lines    | Rule                                                                                                                                                                        |
| ----------------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Reset                   | 894-896  | `Flags = 0`, `Terms = 0` (once; the label `goto` at 932 skips it)                                                                                                           |
| First char              | 900-905  | `LabelChar(c,1)` (`[A-Za-z_]`) or `.`; else `Syntax error in Cmd/Opcode`                                                                                                    |
| Term 0                  | 909-916  | run of `LabelChar(c,0)` (`[A-Za-z0-9_]`) or `.`; max 127 chars (911)                                                                                                        |
| Label                   | 919-935  | terminator `:` → copy Term 0 to `Label`, set `SRC_FLG_LABEL`; a second label → error (921); skip blanks; anything left → `goto PROCESS_LINE`, else return with `Terms == 0` |
| Delimiter               | 937-941  | must be `' '`, tab or NUL, else `Syntax error in Cmd/Opcode`                                                                                                                |
| Operands                | 945-996  | while `c != 0`: `parmCnt++`; 12th operand → `Too many parameters on line` (949); skip blanks; scan to `,` or NUL; strip trailing blanks/tabs (988-989)                      |
| First char of operand   | 956-958  | `[A-Za-z0-9_.#-(\"&*]`; anything else (`,`, `+`, `/`, `~`, empty operand) → `Syntax error in parameter %d`                                                                  |
| `.dotted` first operand | 960-974  | if operand 1 starts with `.`, it ends at blank/tab **and the blank becomes a comma** (970-971); sets `SRC_FLG_DOTCMD2`, which nothing reads                                 |
| Result                  | 998-1003 | `Terms = operands + 1`; `SRC_FLG_DOTCMD1` iff `Term[0][0] == '.'`                                                                                                           |

Verified quirks:

- `ADD r1, r2, r3,` (trailing comma) **assembles** — the loop ends on NUL with 3 operands.
- `ADD r1 r2 r3` → `Expected 3 operands` (one operand containing blanks). `ADD r1,,r3` → `Syntax error in parameter 2`.
- 11 operands parse (12 terms); the 12th triggers `Too many parameters on line`.
- `L: ADD r1, r2` works; `L2: L3:` → `Two labels found on the same line`.
- Blanks inside an operand are kept except at its ends.
- `LabelChar` is ASCII-only (pasm.c:1118-1136).

Operand kinds (`ARGTYPE_*`, pru_ins.h:71-77) are assigned by the `Get*` helpers, never by `ParseSourceLine`:

| Kind              | Set by                                                                         | Meaning                                     |
| ----------------- | ------------------------------------------------------------------------------ | ------------------------------------------- |
| `REGISTER` (1)    | `GetRegister`                                                                  | `Value` = reg 0-31, `Field` = `FIELDTYPE_*` |
| `IMMEDIATE` (2)   | `GetImValue`; implicit 0 for 2-operand `NOT` (pasmop.c:331-334)                | `Value` = expression result                 |
| `COUNT` (3)       | never set                                                                      | unused                                      |
| `R0BYTE` (4)      | `GetR0offset`                                                                  | `b0`..`b3`, byte count in R0                |
| `CONSTANT` (5)    | `GetConstant`                                                                  | `c0`..`c31`                                 |
| `OFFSET` (6)      | `GetJmpOffset`, `GetLoopOffset`; forced 0 for `WBC`/`WBS` (pasmop.c:1379-1381) | signed value stored in `uint`               |
| `REGISTERBIT` (7) | `GetRegister` with `fBitOk`                                                    | as `REGISTER` plus `Bit`                    |

`CheckTokenType` (pasmop.c:118-247) classifies a whole token string; the encoder only tests bit masks:

| Token shape                                      | Flags                                         | Example                           |
| ------------------------------------------------ | --------------------------------------------- | --------------------------------- |
| mnemonic / dot command / `SIZE` / `OFFSET`       | `OPCODE` (1) / `DIRECTIVE` (2)                | `add`, `.origin`                  |
| `[BCTR W]` + 1-2 digits, `.field` chains allowed | `REG_BASE` (4)                                | `r1`, `r31.t5`, `c24`, `b3`, `w2` |
| `&` + same                                       | `REG_ADDR` (8)                                | `&r10`, `&100`                    |
| `*` + register form, optional `--` / `++`        | `PTR\|BASE` (+`PREDEC` 0x40 / `POSTINC` 0x20) | `*r1.b0`, `*--r1`, `*r1.b0++`     |
| `*&` + number                                    | `PTR\|ADDR` (0x18)                            | `*&r10`, `*&100`                  |
| 3+ digit number, unknown letter, bad suffix      | `UNRESERVED` (0)                              | `r100`, `r001`, `r1.x`, `r1+`     |

A 3-digit register number is _unreserved_, so `&r120` reaches `Expression` as a label and fails with
`Not found: '&r120'` (pasmexp.c:297); `&r0`..`&r31` fold to `4*N` (pasmexp.c:284-291).

## Dot-command dispatch

Dispatch is in `ProcessSourceLine` (pasm.c:843-856), not in `ParseSourceLine`: `src[0] = 0`, then
`rc = DotCommand(ps, sl.Terms, pParams, src, MaxLen)`. `rc < 0` → error; `rc == 0` → done; `rc > 0` → `rc`
is the length of a replacement assembly line in `src`, re-parsed by `goto REPEAT` (855).

`DotCommand` (pasmdot.c:139-416) finds `pTerms[0]` in `DotCmds[]` with `stricmp` (143-147): **names are
case-insensitive, otherwise exact**. Index constants are pasmdot.c:70-90.

| Idx      | Name                           | Hand-off (pasmdot.c line)                                | Generated line / note                        |
| -------- | ------------------------------ | -------------------------------------------------------- | -------------------------------------------- |
| 0        | `.main`                        | inline (154)                                             | compatibility warning only; 1 operand        |
| 1        | `.end`                         | inline (201)                                             | no-op                                        |
| 2        | `.proc`                        | inline (212)                                             | writes `.<name>:` → re-parsed as a **label** |
| 3        | `.ret`                         | inline (225)                                             | writes `jmp     r30.w0` (V0/V1 only)         |
| 4        | `.origin`                      | `Expression` (244)                                       | sets `CodeOffset`                            |
| 5        | `.entrypoint`                  | `Expression` (272)                                       | sets `EntryPoint`                            |
| 6        | `.struct`                      | `StructNew` (299)                                        | pasmstruct.c                                 |
| 7        | `.ends`                        | `StructEnd` (306)                                        |                                              |
| 8/9/10   | `.u32` / `.u16` / `.u8`        | `StructAddElement` size 4/2/1 (312/318/324)              |                                              |
| 11       | `.assign`                      | `StructAssign` (330)                                     | 4 operands                                   |
| 12       | `.setcallreg`                  | `GetRegister` (336)                                      | sets `RetRegValue`/`RetRegField`             |
| 13/14/15 | `.enter` / `.leave` / `.using` | `ScopeEnter` / `ScopeLeave` / `ScopeUsing` (368/374/380) |                                              |
| 16       | `.macro`                       | `MacroEnter` (386)                                       |                                              |
| 17/18    | `.mparam` / `.endm`            | inline (392)                                             | `%s can not be used outside of macro`        |
| 19       | `.codeword`                    | `Expression`, then `GenOp` (394-410)                     | one word                                     |

Unrecognized command: `Report(ps,REP_ERROR,"Unrecognized dot command"); return(-1);` (pasmdot.c:150).
Verified for `.foo`, `.FOO` and a lone `.`. A dot command is any Term 0 starting with `.`
(pasm.c:1002), so `.codeword -1` is legal and its `0xFFFFFFFF` word is listed with `// *** ERROR ***`.

Per-line precedence (pasm.c:830-875): label → `StructParamProcess` on every term unless Term 0 is a macro
name (837-840; failure → `Error in struct parsing parameter %d` with the **0-based term index**) → dot
command → macro (`CheckMacro`, then `ProcessMacro`) → opcode.

## Instruction encoding algorithm

`ProcessOp(ps, TermCnt, pTerms)`: `inst.Op = CheckOpcode(pTerms[0])` (257); 0 → `Invalid opcode` (260).
Then one `case` per mnemonic with shared `goto` tails. The check order inside each case is
**version gate → operand count → operand parse → semantic checks → encode**; it fixes diagnostic parity.

1. Operand parse. Each operand position goes to exactly one helper:
   - Register positions: `GetRegister` (1644-1779). `R##` (`val > 31` → invalid), then `.Wn|.Bn|.Tn`
     chains. `W` needs `n*8+16 <= width`, `B` needs `n*8+8 <= width`, `T` needs `n < width` and must end the
     string. `Field` is derived from final width/offset (1746-1772). `.T` with `fBitOk == 0` →
     `Operand %d use of .T field not allowed here` (1730), before any range check. On V0 a third level
     (`.W2.B1`) is rejected (1738).
   - `CheckTokenType(x) & REG_BASE` decides register vs immediate for every optional position (320, 401, 464,
     536, 781, 803, 813, 937, 949, 1062, 1118, 1163, 1214, 1268, 1350, 1404). Only the `REG_BASE` bit
     matters: `&r3` (`ADDR`) and `*&r10` (`PTR|ADDR`) are immediates.
   - Immediates: `GetImValue` (1799-1837). Reserved tokens other than `REG_ADDR` are rejected (1806-1810);
     one leading `#` is stripped (1814-1815); the rest goes to `Expression` on a copy (1816-1817);
     `val < min || val > max`, unsigned (1831).
   - `GetConstant` (1856-1891): `C##`, `val <= 31`, no suffix. `GetR0offset` (1910-1944): `B0`..`B3`.
   - `GetJmpOffset` (1964-1990): no `#` stripping; `jmpoff = (int)val - CodeOffset` (1981); range `-512..511`
     checked **only in pass 2** (1982). `GetLoopOffset` (2010-2036): same, range `2..255` (2028).
   - `Offset2Reg` (2055-2132): byte address 0-127 + size 1/2/4 → `{Value = addr/4, Field}`, endian-dependent;
     `addr+size > 128` or misaligned → error (2061-2066).
2. Field packing (tails `CODE_ARITHMETIC` 336-359, `BURST_OPCODE` 773-895, `CODE_XFR` 925-1020, `CODE_JAL`
   1129-1144, `CODE_JMP` 1182-1195, `CODE_LOOP` 1203-1237, `CODE_QB` 1279-1295): `opcode = <group>`, then
   `|=` per argument. A register argument puts `Value` in its register field and `Field` in its field field;
   an immediate argument puts `Value` in the immediate field with the immediate flag bit set. Nothing is
   masked before shifting — upstream range checks are what keep the bits apart.
3. Emission: one `GenOp` per word, only after **all** operands parsed. A failing multi-word instruction
   never emits part of itself.

Pseudo-ops and multi-word instructions:

| Mnemonic                            | Core                          | Words (verified)                                                                                                |
| ----------------------------------- | ----------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `MOV Rn, Rs`                        | all                           | 1, encoded as `AND Rn, Rs, Rs` (517-519)                                                                        |
| `MOV Rn.b/w, #imm`                  | all                           | 1, `LDI`; range by destination field: 0-255 / 0-65535 (472-486)                                                 |
| `MOV Rn, #imm` (32-bit destination) | all                           | 2 iff `imm > 0xFFFF` (491): `LDI Rn.w2, imm>>16` **then** `LDI Rn.w0, imm&0xFFFF` (493-509)                     |
| `MVIx` without `*`                  | ≥V1                           | 1, `AND` with the **source** field clipped to the move size (601-625); `MVIB r1.w0, r2` uses `r2.b0`            |
| `MVIx` with `*`                     | ≥V2                           | 1, group `0x16`; pointers must be `r1.b0`..`r1.b3` (712-715)                                                    |
| `MVIB r1, *r2, b2` (3 operands)     | any                           | rejected: `3 operand mode not supported on this core` (571-572); the 4-term code at 705-708 and 721-725 is dead |
| `SLP n`                             | V0: illegal; V1/V2: 2; V3: 1  | V1/V2: `0x1F<<25 \| n<<23`, then `0x8<<25` (749-758)                                                            |
| `ZERO &a, len`                      | V0: illegal; V1: 1..N; ≥V2: 1 | V1: `LDI 0` over the widest fitting field until done (1483-1613); ≥V2: `XIN` form with `255<<15` (1470-1479)    |
| `FILL &a, len`                      | ≥V2                           | 1: `XIN` form with `254<<15` (1440-1446)                                                                        |
| `CALL` / `RET`                      | all                           | `JAL` / `JMP` with the return register (`RetRegValue`/`RetRegField`, default `r30.w0`) (1146-1152, 1174-1180)   |
| `CLR`/`SET` 1- and 2-operand forms  | all                           | rewritten to the 3-operand arithmetic form (378-426)                                                            |
| `WBC`/`WBS`                         | all                           | `QBBS`/`QBBC` words with offset 0 (1379-1381)                                                                   |

Instruction-specific range checks (verified): `SCAN` needs a 32-bit destination (534); `SBBO`/`LBBO` base
register must be 32-bit (796); `XIN`/`XOUT`/`XCHG` operand 2 register may not be `r31` (942); `ZERO`/`FILL`
need `start + len <= 124` and `len != 0` (1434-1437, 1465-1468); `LOOP` immediate count is 0..256 with 0
rejected (1221-1224); `XFR` thread number is 0..253 despite the comment `IM(511)` (935).

## Instruction word layout

**Correction (verified against the recorded words).** In the `SBBO`/`XIN` rows below, treat
the `cnt` placement as approximate. For the burst row the whole `cnt` value lands in bits
13:11 (checked: `SBBO r1.b1,r2,3,4` = `0xe10322a1` has bits 13:11 = `100` = 4), and for the
`XIN` row bits 14:7 hold `cnt − 1`, not `cnt` (checked: `XIN 253,r1,124` = `0x2efebd81` has
bits 14:7 = 123). The shift expressions in `pasmop.md` are the authoritative form; the spec
uses those.

Derived from the shift expressions; `F` = 3-bit field selector (`FIELDTYPE_*`: 0=`7_0`, 1=`15_8`, 2=`23_16`,
3=`31_24`, 4=`15_0`, 5=`23_8`, 6=`31_16`, 7=`31_0`), `R` = 5-bit register, `I` = immediate flag bit 24.

| Group                                       | Lines                | Word = …                                                                                                                | Verified example                                              |
| ------------------------------------------- | -------------------- | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------- |
| ALU `ADD`..`SET`, `NOT`, `MIN`, `MAX`       | 338-357              | `(OP-1)<<25 \| I<<24 \| F2<<21 \| R2<<16 \| F1<<13 \| R1<<8 \| F0<<5 \| R0`; immediate: `imm8<<16 \| 1<<24`             | `ADD r1,r2,r3` = `0x00e3e2e1`                                 |
| `LMBD`, `SCAN`                              | 340-342              | same, opcode `0x13` / `0x14`; `SCAN` copies R0 to R1 (535)                                                              | `SCAN r1,100` = `0x2964e1e1`                                  |
| `NOP0`..`NOPF`                              | 338                  | same, opcode `(0x50+n)<<25`                                                                                             | `NOP0 r1,r2,r3` = `0xa0e3e2e1`                                |
| `LDI`, `MOV #imm`, V1 `ZERO`                | 446-449, 1608-1610   | `0x24<<24 \| F0<<5 \| R0 \| imm16<<8`                                                                                   | `LDI r1,0x1234` = `0x241234e1`                                |
| `MVIx` `*` form                             | 719-730              | `0x16<<25 \| itype<<21 \| (size/2)<<16 \| F1<<13 \| R1<<8 \| F0<<5 \| R0`                                               | `MVIB *r1.b0++,*r1.b1++` = `0x2d402101`                       |
| `HALT`                                      | 740                  | `0x15<<25`                                                                                                              | `0x2a000000`                                                  |
| `SLP n`                                     | 749-752              | `0x1F<<25 \| n<<23`                                                                                                     | `SLP 1` = `0x3e800000`                                        |
| `SBBO`/`LBBO`/`SBCO`/`LBCO`                 | 762-771, 826-894     | `g<<28 \| cnt[6:4]<<25 \| I<<24 \| F2<<21 \| R2<<16 \| cnt[3:1]<<12 \| num<<8 \| cnt[0]<<7 \| bo<<5 \| R0`; g = E/F/8/9 | `SBBO r1.b1,r2,3,4` = `0xe10322a1`                            |
| `XIN`/`XOUT`/`XCHG`, `SXIN`/`SXOUT`/`SXCHG` | 899-919, 962-1018    | `(0x5D/0x5E/0x5F)<<23 [\| 1<<14] \| thread<<15 \| cnt<<7 \| bo<<5 \| R0`                                                | `XIN 253,r1,124` = `0x2efebd81`; `SXIN 3,r1,2` = `0x2e81c081` |
| `LFC`                                       | 1037-1041            | `0xB<<28 \| 1<<24 \| imm8<<8 \| F0<<5 \| R0`                                                                            | `LFC r1,5` = `0xb10005e1`                                     |
| `STC`                                       | 1074-1101            | `0xA<<28 \| src2 \| imm8<<8 \| F0<<5 \| R0`; src2 = 3rd operand, or (32-bit `R0`) `R0<<16 \| 3<<21`, else `1<<24`       | `STC r1,5` = `0xa06105e1`; `STC r1.w0,5` = `0xa1000581`       |
| `JMP`, `RET`                                | 1183-1192            | `0x10<<25 \| (register: F1<<21 \| R1<<16) or (immediate: imm16<<8 \| 1<<24)`                                            | `JMP #65535` = `0x21ffff00`; `JMP r5.w2` = `0x20c50000`       |
| `JAL`, `CALL`                               | 1130-1141            | `0x11<<25 \| (register: F2<<21 \| R2<<16) or (imm16<<8 \| 1<<24) \| F0<<5 \| R0`                                        | `JAL r3,r4.w0` = `0x228400e3`; `JAL r3,65535` = `0x23ffffe3`  |
| `LOOP`, `ILOOP`                             | 1198-1235            | `0x3<<28 [\| 1<<15] \| (register: F1<<21 \| R1<<16) or ((cnt-1)<<16 \| 1<<24) \| off8`                                  | `ILOOP l,r2` = `0x30e28005`                                   |
| `QBLT`/`QBEQ`/`QBGT`/`QBNE`/`QBLE`/`QBGE`   | 1241-1256, 1280-1293 | `g<<27 \| off[9:8]<<25 \| I<<24 \| F2<<21 \| R2<<16 \| F1<<13 \| R1<<8 \| off[7:0]`; g = 9/A/C/D/B/E                    | `QBNE l,r1,r2` = `0x68e2e108`                                 |
| `QBA`                                       | 1306-1309            | `0xF<<27 \| off[9:8]<<25 \| 1<<24 \| off[7:0]`                                                                          | `0x7f0000fd` (offset −3)                                      |
| `QBBS`/`QBBC`, `WBC`/`WBS`                  | 1315-1318, 1366-1369 | QBxx layout with g = `0x1A` / `0x19`; `WBC`/`WBS` force offset 0                                                        | `QBBS lbl,r1.t5` = `0xd705e1fc`; `WBS r1.t3` = `0xc903e100`   |

`off` is the 10-bit two's-complement branch offset (relative to the instruction's own address).

Burst/XFR byte-offset field `bo` (bits 6:5), selected from the destination field (838-873, 973-1008):

| Destination field       | `31_0` / `7_0`      | `15_8` / `23_8` | `23_16` / `31_16` | `31_24` | `15_0` |
| ----------------------- | ------------------- | --------------- | ----------------- | ------- | ------ |
| little endian (default) | 0                   | 1               | 2                 | 3       | —      |
| big endian (`-E`)       | `31_0`: 0, `7_0`: 3 | 2               | 1                 | 0       | 2      |

With a numeric or `&rN` address the same bits are `(addr>>2)&0x1F` in 4:0 and `addr&3` in 6:5 (826-827).
Burst count `n` (1..124): `utmp = n-1`, or `124+b` for `bn`; bits 6:4 → 27:25, 3:1 → 14:12, bit 0 → 7
(889-894). XFR count: `(n-1)<<7` or `(124+b)<<7` (1015-1018). `itype`: destination pointer 4, destination
predec 12, destination postinc 8; +1 source pointer, +1 source postinc, +2 source predec (646-702).

## Core version gating

`Core` is `CORE_NONE/V0/V1/V2/V3` = 0..4 (pasm.h:130-134), set once from `-V#`/`-x`/`-X` (pasm.c:297-320),
default `CORE_V1` (352-353). Gates are comparisons at the top of each case. All use the single message
`Instruction illegal with specified core version` (REP_ERROR) except the two noted.

| Instruction                                     | V0          | V1   | V2   | V3   | Gate line                                 | Message                                                 |
| ----------------------------------------------- | ----------- | ---- | ---- | ---- | ----------------------------------------- | ------------------------------------------------------- |
| `LFC`, `STC`                                    | yes         | no   | no   | no   | `Core!=CORE_V0` (1028, 1052)              | `Instruction illegal…`                                  |
| `SCAN`                                          | no          | yes  | no   | no   | `Core!=CORE_V1` (527)                     | `Instruction illegal…`                                  |
| `LMBD`, `HALT`, `SLP`, `ZERO`, `MVIB/MVIW/MVID` | no          | yes  | yes  | yes  | `Core<CORE_V1` (307, 569, 736, 745, 1456) | `Instruction illegal…`                                  |
| `MVIB/MVIW/MVID` with `*`                       | no          | no   | yes  | yes  | `Core<CORE_V2` (631)                      | `This form of MVIx illegal with specified core version` |
| `FILL`, `XIN`, `XOUT`, `XCHG`                   | no          | no   | yes  | yes  | `Core<CORE_V2` (931, 1425)                | `Instruction illegal…`                                  |
| `SXIN`, `SXOUT`, `SXCHG`                        | no          | no   | no   | yes  | `Core<CORE_V3` (923)                      | `Instruction illegal…`                                  |
| `LOOP`, `ILOOP`, `NOP0`..`NOPF`                 | no          | no   | no   | yes  | `Core<CORE_V3` (309, 1208)                | `Instruction illegal…`                                  |
| 3-level field `r1.w2.b1`                        | no          | yes  | yes  | yes  | `Core==CORE_V0` (1738)                    | `Operand %d '%s' invalid register or register mode`     |
| default origin                                  | legacy word | warn | warn | warn | `Core != CORE_V0` (1264)                  | —                                                       |

Behavior differences without a diagnostic: `SLP` trailing NOP below V3 (754); `ZERO` via `LDI` below V2 (1470).
There is no plain `NOP` mnemonic on any core (`Invalid opcode`). The version check precedes the operand-count
check: `MVIB r1, *r2, 2` reports the core message on V0 and `3 operand mode…` on V1+.

## Diagnostics

All are `REP_ERROR` unless marked. Format (pasm.c:1079-1098): `<SourceName>:<CurrentLine>: Error: <msg>\n`
on stderr, with `Errors++`/`Warnings++`. `REP_WARN1` prints in pass 1 only, `REP_WARN2` in pass 2 only
(1061-1064).

pasm.c, line parsing and emission:

| Line     | Message                                                                      | Condition                                            |
| -------- | ---------------------------------------------------------------------------- | ---------------------------------------------------- |
| 840      | `Error in struct parsing parameter %d`                                       | `StructParamProcess` < 0; `%d` = 0-based term index  |
| 903      | `Syntax error in Cmd/Opcode`                                                 | first char not `[A-Za-z_.]`                          |
| 912      | `Cmd/Opcode too long`                                                        | Term 0 reaches 127 chars                             |
| 922      | `Two labels found on the same line`                                          | second `:` label                                     |
| 939      | `Syntax error in Cmd/Opcode`                                                 | char after Term 0 not blank/tab/NUL                  |
| 950      | `Too many parameters on line`                                                | 12th operand                                         |
| 958      | `Syntax error in parameter %d`                                               | illegal first char of operand                        |
| 965, 980 | `Parameter %d too long`                                                      | operand reaches 127 chars                            |
| 995      | `Syntax error in parameter %d`                                               | unreachable (loop exits only on NUL/comma)           |
| 1265     | `Using default code origin of 8` (**REP_WARN1**)                             | first emission with no `.origin`, non-V0             |
| 1287     | `Max program size exceeded` (**REP_FATAL**)                                  | `CodeOffset >= 16384`                                |
| 457      | `Error: Offset changed between pass 1 and pass 2` (raw `fprintf`, no prefix) | final `CodeOffset` differs from pass 1               |
| 768      | `Aborting...` (raw `fprintf`)                                                | `FatalError \|\| Errors >= 25` before reading a line |

pasmop.c (`ProcessOp` and helpers). `%d` is the 1-based operand number.

| Line                                                                 | Message                                                 | Condition                                                                                                                       |
| -------------------------------------------------------------------- | ------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| 260                                                                  | `Invalid opcode`                                        | Term 0 not in `OpText`                                                                                                          |
| 271                                                                  | `Expected 2 or 3 operands on NOT`                       | `NOT` with `TermCnt` ∉ {3,4}                                                                                                    |
| 308, 310, 528, 570, 737, 746, 924, 932, 1029, 1053, 1209, 1426, 1457 | `Instruction illegal with specified core version`       | see Core version gating                                                                                                         |
| 312, 934, 1263                                                       | `Expected 3 operands`                                   | ALU / XFR / `QBxx` with `TermCnt` ≠ 4                                                                                           |
| 373                                                                  | `Expected 1 to 3 operands`                              | `CLR`/`SET`, `TermCnt` ∉ 2..4                                                                                                   |
| 386                                                                  | `Single operand mode must specify .T field`             | `CLR`/`SET` 1-operand without `.T`                                                                                              |
| 437, 462, 530, 574, 1031, 1115, 1428, 1459                           | `Expected 2 operands`                                   | `LDI`/`MOV`/`SCAN`/`MVIx`/`LFC`/`JAL`/`FILL`/`ZERO` wrong count                                                                 |
| 780                                                                  | `Expected 4 operands`                                   | burst wrong count                                                                                                               |
| 534                                                                  | `Register fields not allowed on operand 1`              | `SCAN` destination not 32-bit                                                                                                   |
| 572                                                                  | `3 operand mode not supported on this core`             | `MVIx` with 4 terms, any core                                                                                                   |
| 632                                                                  | `This form of MVIx illegal with specified core version` | `MVIx` with `*`, `Core<CORE_V2`                                                                                                 |
| 714                                                                  | `RegFile pointers must be R1.b0 through R1.b3`          | pointer operand not `r1.b0`..`r1.b3`                                                                                            |
| 717                                                                  | `No indirection specified (use MOV)`                    | `MVIx` reached the `*` tail with `itype == 0`; reachable only via unreserved-but-valid names such as `MVIB r001, r2` (verified) |
| 739, 1148                                                            | `Expected no operands`                                  | `HALT`/`RET` with operands                                                                                                      |
| 748, 1162, 1303                                                      | `Expected 1 operand`                                    | `SLP`/`JMP`/`CALL`/`QBA` wrong count                                                                                            |
| 796                                                                  | `Register fields not allowed on operand 2`              | `SBBO`/`LBBO` base not 32-bit                                                                                                   |
| 942                                                                  | `Operand 2 R31 is illegal`                              | `XIN`/`XOUT`/`XCHG` destination `r31`                                                                                           |
| 1055                                                                 | `Expected 2 or 3 operands`                              | `STC` wrong count                                                                                                               |
| 1224                                                                 | `Null loop count`                                       | `LOOP` immediate count 0                                                                                                        |
| 1326                                                                 | `Expected 2 to 3 operands`                              | `QBBS`/`QBBC` wrong count                                                                                                       |
| 1337, 1391                                                           | `Two operand mode must specify .T field`                | 3-term bit test without `.T`                                                                                                    |
| 1349, 1403                                                           | `Three operand mode may not use .T field`               | 4-term bit test with `.T`                                                                                                       |
| 1377                                                                 | `Expected 1 to 2 operands`                              | `WBC`/`WBS` wrong count                                                                                                         |
| 1435                                                                 | `Length exceeds register file length`                   | `FILL` start+len > 124                                                                                                          |
| 1437                                                                 | `Zero length fill`                                      | `FILL` len 0                                                                                                                    |
| 1466                                                                 | `Clear length exceeds register file length`             | `ZERO` start+len > 124                                                                                                          |
| 1468                                                                 | `Zero length clear`                                     | `ZERO` len 0                                                                                                                    |
| 1616                                                                 | `Invalid opcode`                                        | unreachable (every `OP_` has a case)                                                                                            |
| 1730                                                                 | `Operand %d use of .T field not allowed here`           | `.T` where `fBitOk == 0`                                                                                                        |
| 1777                                                                 | `Operand %d '%s' invalid register or register mode`     | any register syntax/range failure                                                                                               |
| 1809                                                                 | `Operand %d reserved word '%s' not legal here`          | immediate position holds a reserved token                                                                                       |
| 1819, 1974, 2020                                                     | `Operand %d error in expression`                        | `Expression` < 0                                                                                                                |
| 1833                                                                 | `Operand %d immediate value out of range (%d-%d)`       | unsigned `val` outside `[min,max]`                                                                                              |
| 1889                                                                 | `Operand %d invalid constant table entry '%s'`          | not `C0`..`C31`                                                                                                                 |
| 1943                                                                 | `Operand %d invalid byte count '%s'`                    | not `B0`..`B3`                                                                                                                  |
| 1983                                                                 | `Operand %d relative jump out of range`                 | pass 2 only, `jmpoff` ∉ [-512,511]                                                                                              |
| 2029                                                                 | `Operand %d invalid loop termination point`             | pass 2 only, `jmpoff` ∉ [2,255]                                                                                                 |
| 2062                                                                 | `Operand %d, field extends past register file`          | `addr+size > 128`                                                                                                               |
| 2066                                                                 | `Operand %d, this field alignment not supported`        | size 2 at offset 3, or size 4 misaligned                                                                                        |

pasmdot.c: `Unrecognized dot command` (150). A failed `Expression` emits its own message first (e.g.
`Not found: '%s'`), so one bad operand yields two errors in pass 2.

## Fragile C behavior

- **Error placeholder.** When `ProcessOp` returns 0 the caller runs `GenOp(…, 0xFFFFFFFF)` (pasm.c:871) in
  **both** passes: the bad instruction still occupies one word and later labels shift by 1. `ParseSourceLine`
  errors return before that (804) and occupy nothing.
- **Pass 2 stops at the first error.** `ProcessSourceFile` returns 0 (780-784) and an `#include` propagates it
  (pasmpp.c:849-853). Later lines are never diagnosed in pass 2, and unless the error was on the last word
  the final `CodeOffset` is smaller than in pass 1 → the extra prefix-less `Offset changed` error (457).
  Verified: one bad line among 12 gives `Pass 1 : 1 Error(s)` and `Pass 2 : 2 Error(s)`.
- **Pass 1 uses 0 for unknown labels** (pasmexp.c:294-295), so anything whose _word count_ depends on operand
  values — V1 `ZERO`, `MOV #imm>0xFFFF` — can change size between passes. Checks that pass 1 skips: jump and
  loop offsets, `Not found`.
- **Counters are per pass.** Errors go to stderr, the `Pass N : …` summary to stdout.
- `0xFFFFFFFF` doubles as the listing error marker (1046), so a legitimate `.codeword -1` is flagged too.
- **Unsigned immediates.** `val` is `uint`; `-1` and `#-1` are out of range everywhere. `%d` prints `uint`
  arguments (1833).
- **Two's-complement offsets.** `pa->Value = (uint)jmpoff` (1987, 2033); the encoder masks `&0xFF`/`&0x300`.
- **No masking before `|=`.** Correct bits rely on upstream range checks; keep the same checks in the same
  order rather than adding saturating logic.
- **Case folding** is `stricmp` → `strcasecmp` (pasm.h:160) and `toupper` on `char` (signed on x86/arm64),
  undefined for bytes ≥ 0x80. Use ASCII-only comparisons in Rust.
- **Two classification grammars.** `CheckTokenType` allows 1-2 digits; `GetRegister` allows any digit count
  with leading zeros. `r001` is unreserved but a valid register.
- **Fixed buffers.** `strcpy` into `Label[128]` (924) and `tstr[128]` (1816); operands are capped at 127
  chars by the parser; `StructParamProcess` may rewrite a term in place up to `TOKEN_MAX_LEN`.
- **Struct copies.** `inst.Arg[2] = inst.Arg[1]` copies all six fields including `Bit`; `PRU_ARG.Flags` and
  `PA_FLG_*` (pru_ins.h:62-65) are never used. `inst.Arg[0]` is never written for `RET` and never read.
- **Dead code to keep dead:** 705-708 and 721-725 (`MVIx` `bn` operand), 995, 1616, the `MOV`
  `default: return(0)` at 502-503 (silent failure, no diagnostic), `FieldText[]` (declared pru_ins.h:93,
  never defined).
- **Reserved names.** `LabelCreate` refuses a label equal to any reserved token: `Illegal use of reserved
word '%s'` (1229), e.g. `t0:` or `add:`.
- **`#` handling differs by helper:** stripped only in `GetImValue`. `JMP #16` ≡ `JMP 16`; `QBA #16` →
  `Operand 1 error in expression`.
- **`.dotted` first operand** is blank-delimited (960-974), unlike every other operand.
- **Legacy V0 origin.** With no `.origin`, V0 silently writes `0x21000900` at word 8 and starts code at 9;
  the listing line is the literal `JMP      #0x9 // Legacy Mode` (1268-1282). That record lacks
  `CODEGEN_FLG_CANMAP`.
- **Default-origin warning location.** It is reported on whichever line first triggers `ValidateOffset`
  (label, instruction or `.codeword`), once per pass.

## Open questions

- Exact `Expression` grammar and precedence (pasmexp.c); only the `&r0`..`&r31` → 0..124 folding and the
  `Not found` path were verified here.
- Whether the pasmmacro.c:157 re-parse of macro bodies can produce a `SRCLINE` that differs from the main path.
- `.origin` above 16384 and negative `.origin` values (`ValidateOffset` only checks the upper bound).
- Listing files are opened before the passes (pasm.c:404-408), so a failed assembly can leave an empty `.lst`;
  whether the spec's "no artifacts on failure" covers that belongs to the driver note.
