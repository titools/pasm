# Porting notes: pasmop.c — opcode tables and encoding

Line numbers refer to upstream pasm_source/pasmop.c (master). The C source is authoritative; these notes only index it.

Local reference copy: `/tmp/pasm-src/` (2132 lines; `sha256 226847c6c9572916c84bf2d2f28b4efd56ba31038abad0aa810996bce7044381`).
Companion headers: `pru_ins.h` (176 lines), `pasm.h` (648 lines). Every encoding below was reproduced with an
oracle built from that copy (`cc -D_UNIX_` over all eight `.c` files); the "verified" cells show the oracle's
word for the stated source line at code offset 0, little-endian core unless marked BE.

## Summary

`pasmop.c` is **not a table-driven encoder**. It holds exactly one data table — `OpText[]`, 73 strings — and
one hand-written `switch( inst.Op )` (`ProcessOp`, 250–1618) in which every opcode constant, field shift and
range check is spelled out inline. "Port the tables verbatim" therefore means three things:

1. `OpText[]` (73–81) plus the `OP_*` indices (`pru_ins.h` 101–173) — the only real table.
2. The per-instruction constants scattered through `ProcessOp`, collected under
   [Instruction word layout](#instruction-word-layout).
3. The control flow itself: operand parsing, the rewrites (`MOV`→`AND`, `ZERO`→`XIN` or `LDI`s, `FILL`→`XIN`,
   `SLP`→`SLP`+`NOP`) and the exact order of diagnostics.

Counts (commands under [Table inventory](#table-inventory)): 73 `OpText` strings (1 sentinel + 72 mnemonics),
72 `case OP_*` labels covering 72 distinct opcodes, 68 `Report()` calls (all `REP_ERROR`), 20 `GenOp()` calls.

**`pru_ins.h` contains no bit-field layout.** Despite its header comment (51–53) it defines only the
`PRU_ARG`/`PRU_INST` records and `#define`s. The word layout exists solely as shift constants in `pasmop.c`;
the layout table below is derived from those shifts and checked against the oracle.

## Table data model

`PRU_ARG` (`pru_ins.h` 60–69) — one parsed operand:

| Field   | Type | Meaning                                                                  | Used by the encoder as                                      |
| ------- | ---- | ------------------------------------------------------------------------ | ----------------------------------------------------------- |
| `Type`  | uint | `ARGTYPE_*` discriminant (71–77)                                         | selects register-vs-immediate packing in nearly every case  |
| `Flags` | uint | `PA_FLG_REGPOINTER/POSTINC/PREDEC` (63–65)                               | **never written or read in any file** — omit from the port  |
| `Value` | uint | register number, immediate, constant index, byte count, or branch offset | shifted into the word; validated by range, **never masked** |
| `Field` | uint | `FIELDTYPE_*` (79–86): which slice of the register (0–7)                 | shifted into field bits (5, 13, 21) or remapped for bursts  |
| `Bit`   | uint | bit number of `Rn.Tn` when `Type == ARGTYPE_REGISTERBIT`                 | copied into `Arg[2].Value` before encoding                  |

`PRU_INST` (`pru_ins.h` 95–99): `Op` (1–72), `ArgCnt` (**never referenced in any file**), `Arg[4]`.
`ProcessOp` declares `PRU_INST inst;` **uninitialised** (252) and never zeroes it; only slots a case writes
are read. In Rust, model `Arg` as default-filled and do not depend on slots a case does not set.

`ARGTYPE_*` values, producer and consumers:

| Value | Name        | Produced by                           | Read at                                     | Note                                                  |
| ----- | ----------- | ------------------------------------- | ------------------------------------------- | ----------------------------------------------------- |
| 1     | REGISTER    | `GetRegister` 1743, `Offset2Reg` 2069 | almost every case                           |                                                       |
| 2     | IMMEDIATE   | `GetImValue` 1827                     | vs `REGISTER`                               |                                                       |
| 3     | COUNT       | —                                     | —                                           | **dead**                                              |
| 4     | R0BYTE      | `GetR0offset` 1936                    | 888, 1014                                   | `b0`–`b3` → count code 124–127                        |
| 5     | CONSTANT    | `GetConstant` 1882                    | **never read** (bursts branch on `Op`, 794) |                                                       |
| 6     | OFFSET      | 1986, 2032, inline 1379               | never compared; only `Value` is used        | `WBC`/`WBS` fake a zero offset (1379–1381)            |
| 7     | REGISTERBIT | `GetRegister` 1770                    | 385, 413, 1336, 1348, 1390, 1402            | `.T` form; always rewritten to REGISTER before coding |

`FIELDTYPE_*` (`pru_ins.h` 79–86): `7_0=0, 15_8=1, 23_16=2, 31_24=3, 15_0=4, 23_8=5, 31_16=6, 31_0=7`.
`FIELDTYPE_OFF_*` (88–91) and `extern char *FieldText[]` (93) are unused; `FieldText` is defined nowhere.

## Table inventory

| Table             | Lines               | Rows                                   | Indexes                                          | Lookup                                       |
| ----------------- | ------------------- | -------------------------------------- | ------------------------------------------------ | -------------------------------------------- |
| `OpText[]`        | 73–81               | 73 strings: `[0]="$ERROR$"`, `[1..72]` | mnemonic → opcode index (`OP_*`, 1-based)        | linear, `i=1..OP_MAXIDX`, `stricmp` (98–112) |
| `OP_*`            | `pru_ins.h` 101–173 | 72 opcodes + `OP_MAXIDX 72`            | index → mnemonic                                 | compile-time constants                       |
| `ARGTYPE_*`       | `pru_ins.h` 71–77   | 7                                      |                                                  |                                              |
| `FIELDTYPE_*`     | `pru_ins.h` 79–91   | 8 used + 4 unused                      |                                                  |                                              |
| `TOKENTYPE_FLG_*` | `pasm.h` 188–195    | `UNRESERVED 0` + 7 flags               | token → operand class (`CheckTokenType` 118–235) | hand-written state machine                   |
| `CORE_V*`         | `pasm.h` 130–134    | `NONE 0, V0 1, V1 2, V2 3, V3 4`       |                                                  |                                              |

Count commands (run in `/tmp/pasm-src`):

```sh
sed -n '73,81p' pasmop.c | grep -o '"[^"]*"' | wc -l                           # 73
sed -n '73,81p' pasmop.c | grep -o '"[^"]*"' | grep -vc '"\$ERROR\$"'           # 72
grep -c '^ *case OP_' pasmop.c                                                   # 72
grep -o '^ *case OP_[A-Z0-9]*' pasmop.c | sed 's/ *case //' | sort -u | wc -l   # 72 distinct
grep -c '^#define OP_' pru_ins.h                                                 # 73 (72 + OP_MAXIDX)
grep -o 'Report(ps,REP_[A-Z0-9]*' pasmop.c | sort | uniq -c                      # 68 × REP_ERROR
grep -c 'GenOp( ps' pasmop.c                                                     # 20
```

`OpText[0]` is a sentinel so that `CheckOpcode` can return 0 for "not an opcode"; the array index **is** the
`OP_*` value. There is no hash, no sort and no operand-form table: operand forms are nested `if`s per case.

## Mnemonic inventory

"Accepted" = assembles with a legal operand form and no version diagnostic (all 72 mnemonics were assembled
under each `-V`).

| Core | Accepted | Excluded by version gate                                                                                              |
| ---- | -------- | --------------------------------------------------------------------------------------------------------------------- |
| V0   | **39**   | LMBD, SCAN, MVIB, MVIW, MVID, HALT, SLP, ZERO, FILL, XIN, XOUT, XCHG, SXIN, SXOUT, SXCHG, LOOP, ILOOP, NOP0–NOPF (33) |
| V1   | **45**   | LFC, STC, FILL, XIN, XOUT, XCHG, SXIN, SXOUT, SXCHG, LOOP, ILOOP, NOP0–NOPF (27)                                      |
| V2   | **48**   | LFC, STC, SCAN, SXIN, SXOUT, SXCHG, LOOP, ILOOP, NOP0–NOPF (24)                                                       |
| V3   | **69**   | LFC, STC, SCAN (3)                                                                                                    |

Version-gated mnemonics by first supporting version (line of the check):

| Gate    | Mnemonics                                                                             | Count       | Lines                    |
| ------- | ------------------------------------------------------------------------------------- | ----------- | ------------------------ |
| V0 only | LFC, STC (`Core != CORE_V0`)                                                          | 2           | 1028, 1052               |
| V1 only | SCAN (`Core != CORE_V1`)                                                              | 1           | 527                      |
| V1+     | LMBD, MVIB, MVIW, MVID (register form), HALT, SLP, ZERO                               | 7           | 307, 569, 736, 745, 1456 |
| V2+     | XIN, XOUT, XCHG, FILL; plus the _indirect_ form of MVIB/MVIW/MVID (different message) | 4 + 3 forms | 931, 1425, 631           |
| V3+     | NOP0–NOPF (16), SXIN, SXOUT, SXCHG, LOOP, ILOOP                                       | 21          | 309, 923, 1208           |

Check: V1 = 39 − 2 + 7 + 1; V2 = 45 − 1 + 4; V3 = 48 + 21. The other 39 mnemonics (ADD…MOV, RET) are accepted
on every version. A second gate lives in `GetRegister`: chained register fields (`Rn.Wb.Bc`, `Rn.Bc.Tgg`, …)
are rejected on V0 only (1738).

## Encoding algorithm

Entry: `ProcessSourceLine` (`pasm.c` 869) calls `ProcessOp(ps, TermCnt, pTerms)`. `TermCnt` counts the
mnemonic itself; `pTerms[i]` are raw token strings.

1. **Mnemonic lookup** (257–260): `inst.Op = CheckOpcode(pTerms[0])`, a case-insensitive linear scan over
   `OpText[1..72]`. 0 → `Report("Invalid opcode")`, return 0.
2. **Dispatch** (262): `switch (inst.Op)`. Mnemonics share code through fall-through and `goto` labels:
   `PARSE_ARITHMETIC` 313, `CODE_ARITHMETIC` 336, `CODE_MVI` 568, `CODE_MVI_PLUS` 630, `BURST_OPCODE` 773,
   `CODE_XFR_V3` 922, `CODE_XFR` 925, `CODE_JAL` 1129, `CODE_JMP` 1182, `CODE_LOOP` 1203, `QB_OPCODE` 1257,
   `CODE_QB` 1279, `BITTEST_OPCODE` 1319, `WAITBIT_OPCODE` 1370.
3. **Version gate, then operand count.** In every case the `Core` test precedes the `TermCnt` test. The one
   late gate is the V2 check for indirect MVIx (631), reached only after the count check (571–574) and after
   an operand failed register-only classification.
4. **Parse operands left to right**: classify with `CheckTokenType` (118–235), then `GetRegister` /
   `GetImValue` / `GetConstant` / `GetR0offset` / `GetJmpOffset` / `GetLoopOffset`. The first failure
   returns 0 at once.
5. **Rewrite** the operand tuple into a canonical form (e.g. `CLR R1, R2.T5` → `CLR R1, R2, #5`, 413–419).
6. **Pack**: OR the opcode constant with shifted `Value`/`Field`. Nothing is masked; correctness rests
   entirely on the range checks of step 4.
7. **Emit**: `GenOp(ps, TermCnt, pTerms, opcode)` (`pasm.c` 1019) stores the word at `ProgramImage[CodeOffset]`
   with `(FileIndex, Line)`, increments `CodeOffset`, and writes one listing line in pass 2. Multi-word
   expansions call `GenOp` once per word (20 call sites).

Words emitted per instruction:

| Words | Instructions                                                                                                                    |
| ----- | ------------------------------------------------------------------------------------------------------------------------------- |
| 1     | everything not listed below                                                                                                     |
| 2     | `SLP n` on V1/V2 (`0x1F<<25`, then `0x8<<25`; 749–758). On V3: one word                                                         |
| 2     | `MOV Rn, #imm` with a 32-bit destination and value > `0xFFFF`: high half first (487–501)                                        |
| 1–33  | `ZERO` on V1 only: a loop of `LDI Rn, #0` (1483–1612); max at `zero 1, 122`, same LE and BE. On V2+: one `XIN` word (1470–1480) |
| 1     | a failed instruction in pass 1: caller emits filler `0xFFFFFFFF` (`pasm.c` 871) so later offsets stay put                       |

Branch targets: quick branches and `LOOP` store `target − CodeOffset`, where `CodeOffset` is the address of
the **branch instruction itself** (`GetJmpOffset` 1981, `GetLoopOffset` 2027). `JMP`/`JAL`/`CALL` immediates
are **absolute** 16-bit (`jmp 10` → `21000a00` at any offset).

## Operand encoding

| Operand                          | Parser (line)                                | Bits and validation                                                                                                                                                      | Verified                                                                                   |
| -------------------------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| `Rn`                             | `GetRegister` 1644                           | `Value` in 4:0, `Field` in 7:5 (operand 1), 12:8 / 15:13 (operand 2), 20:16 / 23:21 (operand 3)                                                                          | `add r1.b2, r2.w1, r3.b1` → `0023a241`                                                     |
| `Rn.b0`–`Rn.b3`                  | 1665–1722                                    | `Field` 0–3                                                                                                                                                              | `mvib r1.b0, r2.b1` → `10222201`                                                           |
| `Rn.w0`–`Rn.w2`                  | 1665–1722                                    | `Field` 4–6. `.w2` **is** legal; rule per selector: `.Wn` needs `n*8+16 <= width`, `.Bn` needs `n*8+8 <= width`, `.Tn` needs `n < width`                                 | `add r1, r2, r3.w0` → `0083e2e1`                                                           |
| `Rn.t0`–`Rn.t31`                 | 1727–1734                                    | only where `fBitOk` (operand 2 of `CLR`/`SET`, `QBBS`/`QBBC`, `WBC`/`WBS`); otherwise `Operand %d use of .T field not allowed here`                                      | `clr r1, r2.t5` → `1d05e2e1`; `r2.b3.t7` ok, `.t8` invalid; `r2.w1.t15` ok, `.t16` invalid |
| Chained fields                   | 1713–1741                                    | each `.Bn` adds `n` to `offset` and sets `width = 8`, each `.Wn` adds `n` and sets `width = 16`; final `Field` from `(width, offset)` (1746–1768); rejected on V0 (1738) | `add r1.w0.b1, r2, 3` → `0103e221` (V1+)                                                   |
| `Cn`                             | `GetConstant` 1856                           | `n <= 31`, no field; else `Operand %d invalid constant table entry '%s'`                                                                                                 | `lbco r1, c31, 0, 4` → `91003f81`                                                          |
| `Bn` (burst length)              | `GetR0offset` 1910                           | `n <= 3`; encoded as count code `n + 124` (889, 1015)                                                                                                                    | `lbbo r1.b3, r2, 0, b0` → `ff00c261`                                                       |
| `*R1.bN`, `*R1.bN++`, `*--R1.bN` | `CheckTokenType` 148–181 + `GetRegister`     | MVIx pointer: register must be **R1** with `.b0`–`.b3` (712–713); else `RegFile pointers must be R1.b0 through R1.b3`                                                    | `mvib *r1.b0++, *r1.b3` → `2d206101`                                                       |
| `*&Rn[.field]`                   | `GetImValue` 586/662/694 + `Offset2Reg` 2055 | byte address from `GetRegisterOffset` (`pasmexp.c` 491–583; V0 excluded at 497–498), `<= 127`; 4-byte needs `addr & 3 == 0`, 2-byte needs `addr & 3 != 3` (2061–2066)    | `mvid *&r4, r2` → `10e2e2e4`                                                               |
| Immediate                        | `GetImValue` 1799                            | optional `#`, then an expression; range test `val<min \|\| val>max` on `uint` (1831) — negatives wrap and fail                                                           | `add r1, r2, -1` → `Operand 3 immediate value out of range (0-255)`                        |
| Label / branch target            | `GetJmpOffset` 1964                          | expression − `CodeOffset`; −512…511, **checked in pass 2 only** (1982)                                                                                                   | `qba 10; qba 10` → `7900000a 79000009`                                                     |

Immediate ranges by call site (every `GetImValue` in the file):

| Range          | Used for                                                                                                            | Lines                                      |
| -------------- | ------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| 0–255          | arithmetic operand 3; `MOV` to a byte field; `SCAN`; `LFC`/`STC` operand 2; `STC` operand 3; quick-branch operand 3 | 327, 442, 478, 543, 1034, 1058, 1069, 1275 |
| 0–65535        | `LDI` (verified: `LDI r1,0x1234` = `0x241234e1`; range is `0, 65535` at pasmop.c:446)                               | 446                                        |
| 0–31           | `CLR`/`SET` operand 2 as bit number; `QBBS`/`QBBC`/`WBC`/`WBS` operand 3                                            | 408, 1357, 1411                            |
| 0–65535        | `MOV` to a 16-bit field; `JAL`/`JMP`/`CALL` target                                                                  | 484, 1125, 1170                            |
| 0–`0xFFFFFFFF` | `MOV` to a 32-bit register                                                                                          | 488                                        |
| 0–127          | burst operand 1 as register-file address; MVIx `*&` address                                                         | 788, 586, 662, 694                         |
| 1–124          | burst length; `XIN`/`XOUT`/`XCHG` length                                                                            | 820, 956                                   |
| 0–123          | `XIN`/`XOUT`/`XCHG` operand 2 as address; `ZERO`/`FILL` start                                                       | 946, 1429, 1460                            |
| 0–124          | `ZERO`/`FILL` length (0 rejected afterwards)                                                                        | 1431, 1462                                 |
| 0–253          | `XIN`/`XOUT`/`XCHG`/`SXIN`/`SXOUT`/`SXCHG` operand 1                                                                | 935                                        |
| 0–256          | `LOOP` count; 0 → `Null loop count`; encoded as `count − 1`                                                         | 1221–1224                                  |
| 0–1            | `SLP` operand                                                                                                       | 750                                        |

## Instruction word layout

Derived from the shift constants (`pru_ins.h` gives no bit ranges). "Arithmetic" = ADD, ADC, SUB, SUC, LSL,
LSR, RSB, RSC, AND, OR, XOR, NOT, MIN, MAX, CLR, SET, LMBD, SCAN, NOP0–NOPF, plus `MOV` and the register
form of MVIB/MVIW/MVID (all rewritten to AND).

| Format             | 31:25 (or as noted)    | Other fields                                                                                                                                                                                                                                                    | Lines                |
| ------------------ | ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------- |
| Arithmetic         | opcode, 7 bits         | op3.field 23:21 · op3.reg 20:16 · op2.field 15:13 · op2.reg 12:8 · op1.field 7:5 · op1.reg 4:0 · imm-flag 24 (op3 is `#imm`)                                                                                                                                    | 344–357              |
| LDI                | `0x24 << 24`           | imm 23:8 · field 7:5 · reg 4:0                                                                                                                                                                                                                                  | 446–449              |
| MVIx indirect      | `0x16 << 25`           | mode 24:21 · size 17:16 · op2.field 15:13 · op2.reg 12:8 · op1.field 7:5 · op1.reg 4:0 (bit 20 and 19:18 are dead)                                                                                                                                              | 719–731              |
| Burst              | opcode 31:28           | count[6:4] 27:25 · op3-imm-flag 24 · op3.field 23:21 · op3.reg 20:16 · count[3:1] 15:13 · op2 (rnum/cnum) 12:8 · op1.field 7:5 · op1.reg 4:0 · count[0] 7                                                                                                       | 762–771, 824–894     |
| XIN family         | `0x5D/0x5E/0x5F << 23` | id 22:15 · sx-flag 14 · length−1 or `b+124` in 13:7 · op2: reg 4:0 + field 7:5, or `addr>>2` in 4:0 + `addr&3` in 7:5                                                                                                                                           | 899–919, 958–1018    |
| LFC / STC          | `0xB` / `0xA << 28`    | imm 15:8 (shift 8, **not** 16) · field 7:5 · reg 4:0 · bit 24 always set · `STC` only, operand 3 in 23:16 (+field 23:21 for a register, or bit 24 already set for `#imm`); `STC` 2-operand defaults operand 3 to op1 `.b3` if op1 is a full register, else `#0` | 1037–1041, 1074–1102 |
| JAL                | `0x11 << 25`           | op2.field 23:21 · op2.reg 20:16 · imm 23:8 · imm-flag 24 · op1.field 7:5 · op1.reg 4:0                                                                                                                                                                          | 1130–1142            |
| JMP                | `0x10 << 25`           | same as JAL without op1                                                                                                                                                                                                                                         | 1183–1193            |
| LOOP / ILOOP       | `3 << 28` (+ bit 15)   | op2.field 23:21 · op2.reg 20:16 · count−1 23:16 · imm-flag 24 · loop offset 7:0                                                                                                                                                                                 | 1198–1236            |
| Quick branch       | opcode 31:27           | offset[9:8] 26:25 · op3-imm-flag 24 · op3.field 23:21 · op3.reg 20:16 · op2.field 15:13 · op2.reg 12:8 · offset[7:0] 7:0                                                                                                                                        | 1241–1256, 1280–1293 |
| QBA                | `0xF << 27`            | offset[9:8] 26:25 · imm-flag 24 · offset[7:0] 7:0                                                                                                                                                                                                               | 1306–1309            |
| QBBS/QBBC, WBC/WBS | `0x1A` / `0x19 << 27`  | quick-branch layout with a forced zero offset (`WBC`/`WBS`)                                                                                                                                                                                                     | 1315–1318, 1366–1379 |
| SLP                | `0x1F << 25`           | operand 23 · (V1/V2 only) second word `0x8 << 25`                                                                                                                                                                                                               | 749–758              |
| HALT               | `0x15 << 25`           | —                                                                                                                                                                                                                                                               | 740                  |

Arithmetic opcode values in bits 31:25 (`Op − OP_ADD`, line 344):

| ADD  | ADC  | SUB  | SUC  | LSL  | LSR  | RSB  | RSC  | AND  | OR   | XOR  | NOT  | MIN  | MAX  | CLR  | SET  |
| ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ---- |
| 0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x05 | 0x06 | 0x07 | 0x08 | 0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x0E | 0x0F |

Remaining constants exactly as written in the source:

| Mnemonic | Constant                      | Line       | Mnemonic | Constant                | Line |
| -------- | ----------------------------- | ---------- | -------- | ----------------------- | ---- |
| LMBD     | `0x13 << 25`                  | 340        | SBBO     | `0xE << 28`             | 762  |
| SCAN     | `0x14 << 25`                  | 342        | LBBO     | `0xF << 28`             | 765  |
| HALT     | `0x15 << 25`                  | 740        | SBCO     | `0x8 << 28`             | 768  |
| MVIx     | `0x16 << 25`                  | 719        | LBCO     | `0x9 << 28`             | 771  |
| NOP0–F   | `(0x50 + Op − OP_NOP0) << 25` | 338        | XIN      | `0x5D << 23`            | 911  |
| LDI      | `0x24 << 24`                  | 446        | XOUT     | `0x5E << 23`            | 915  |
| JMP      | `0x10 << 25`                  | 1183       | XCHG     | `0x5F << 23`            | 919  |
| JAL      | `0x11 << 25`                  | 1130       | SXIN     | `(0x5D<<23) \| (1<<14)` | 899  |
| SLP      | `0x1F << 25`                  | 749        | SXOUT    | `(0x5E<<23) \| (1<<14)` | 903  |
| LFC      | `0xb << 28`                   | 1037       | SXCHG    | `(0x5F<<23) \| (1<<14)` | 907  |
| STC      | `0xa << 28`                   | 1074       | QBGT     | `0xC << 27`             | 1241 |
| LOOP     | `3 << 28`                     | 1202       | QBGE     | `0xE << 27`             | 1250 |
| ILOOP    | `(3<<28) \| (1<<15)`          | 1198       | QBLT     | `0x9 << 27`             | 1244 |
| QBA      | `0xF << 27`                   | 1306       | QBLE     | `0xB << 27`             | 1253 |
| QBBS/WBC | `0x1a << 27`                  | 1315, 1366 | QBEQ     | `0xA << 27`             | 1247 |
| QBBC/WBS | `0x19 << 27`                  | 1318, 1369 | QBNE     | `0xD << 27`             | 1255 |

Endianness (`-E`, `OPTION_BIGENDIAN`) changes the encoding in exactly four places, each a remap of the
register `Field` value: burst operand 1 (833–875), XIN operand 2 (969–1008), `ZERO` on V1 (1489–1548) and
`Offset2Reg` (2073–2131). Arithmetic, LDI and JAL field bits are **not** remapped.
Example: `lbbo r1.b0, r2, 0, 4` → `f1002281` (LE) / `f10022e1` (BE).

## Version gating

No table row carries a version. The gate is a hand-written `if` in the case (lines under
[Mnemonic inventory](#mnemonic-inventory)); `Core` is `extern unsigned int` (`pasm.h` 129) compared with
`<` or `!=` against `CORE_V0..V3`.

Exact diagnostics (all `REP_ERROR`; `Report`, `pasm.c` 1057, renders `<file>:<line>: Error: <msg>`):

| Message                                                 | When                   | Lines                                                                |
| ------------------------------------------------------- | ---------------------- | -------------------------------------------------------------------- |
| `Instruction illegal with specified core version`       | every mnemonic gate    | 308, 310, 527, 569, 736, 745, 923, 931, 1028, 1052, 1208, 1425, 1456 |
| `This form of MVIx illegal with specified core version` | indirect MVIx on V0/V1 | 632                                                                  |

`ZERO` and `SLP` also change their _encoding_ by version without any diagnostic (V1 vs V2+ for `ZERO`,
V1/V2 vs V3 for `SLP`).

## Porting recommendation

1. **Transcribe `OpText` mechanically.** A one-off script (not committed) that extracts the 73 quoted strings
   from lines 73–81 and emits `pub const OP_TEXT: [&str; 73]` is safer than hand copying. Assert that
   `OP_TEXT[0] == "$ERROR$"` and that `OP_TEXT[i]` equals, case-insensitively, the mnemonic of `OP_* = i`.
2. **Do not try to generate the rest.** The constants live in control flow. Transcribe case by case into one
   Rust `match op` with the same fall-through groups and one function per `goto` label (`code_arithmetic`,
   `code_qb`, `code_jal`, `code_jmp`, `code_loop`, `code_xfr`, `code_burst`, `code_mvi_plus`).
   (`AGENTS.md` asks for the opcode tables verbatim; in this file they are literal constants, not tables.)
3. **Pin every encoding.** One unit test per "verified" cell above with the exact `u32`, both endiannesses
   for the four `-E`-sensitive sites. These came from the oracle and double as the mutation guard the
   conformance suite requires.
4. **Assert the counts** in a test: 72 mnemonics, 39/45/48/69 accepted per version, 68 diagnostic sites.
5. Record provenance: the `sha256` of the reference `pasmop.c` above (and of `pru_ins.h`,
   `6839e94d19eb52de013c1bd6d36292619c337a308b9a897a9cd52ee2c17353e6`) as a comment next to the transcribed
   table, so a future re-sync against upstream can tell whether line numbers still apply.

## Fragile C behavior

- **Uninitialised `inst`** (252): only written slots are read. `RET` (1146) fills `Arg[1]` only and jumps
  into `CODE_JMP`; `CALL` (1174–1179) fills both. Do not reorder reads.
- **`MOV` immediate range follows the destination field** (472–491): 0–255 for `.b`, 0–65535 for `.w`,
  0–`0xFFFFFFFF` for a full register, and a value > `0xFFFF` emits two `LDI`s, high half first.
  `mov r1, 0x12345678` → `241234c1 24567881`.
- **MVIB/MVIW narrow the source** (600–622): for MVIB `.w0/.w1/.w2` → `.b0/.b1/.b2` and full → `.b0`; for
  MVIW full → `.w0`; MVID does not narrow. Applied to `Arg[1]` only, before the AND rewrite.
- **The `, bn` third operand of MVIB/MVIW/MVID is dead** (571–573): four terms are rejected on **every**
  core with `3 operand mode not supported on this core`; the `bn` packing at 721–724 is unreachable.
- **A register as immediate**: `&Rn` has token flags `ADDR` only (175–178), so it is not `REG_BASE` and is
  parsed as an expression: `add r1, r2, &r3` → `ADD r1, r2, #12` (`010ce2e1`).
- **`CLR`/`SET` keep their own opcode** (14/15 via `Op − OP_ADD`), not AND; only the operand _layout_ is
  "arithmetic". `clr r1, 5` → `1d05e1e1`.
- **`NOT` with two operands** gets an implicit `#0` third operand with the imm flag set (332–334) → `1700e2e1`.
- **Range tests are on `uint`**: a negative expression result wraps and always fails.
- **Pass-2-only range checks** for branch/loop offsets (1982, 2028): silent in pass 1, one error in pass 2,
  where it aborts the source file (`pasm.c` 779–783) and makes the driver add a prefix-less
  `Error: Offset changed between pass 1 and pass 2` (`pasm.c` 455–459) — two errors for one bad operand.
- **Filler word**: when `ProcessOp` returns 0 the caller emits `0xFFFFFFFF` (`pasm.c` 871) so `CodeOffset`
  advances by one. No artifact is written on error, so it is observable only through later diagnostics.
- **Two errors for one bad expression**: `Expression()` reports (`Not found: 'x'`) and the caller adds
  `Operand %d error in expression` (1818–1820, 1973–1975, 2019–2021).
- **`Errors >= 25` aborts** the whole file (`pasm.c` 767–768) with `Aborting...` — caps per-pass counts.
- **`CheckTokenType` allows at most three digits per number** (205–209): `*&r100` falls through to
  `GetRegister` and fails; `r0001` falls through and _parses_ (as `r1`), which is the only known way to
  reach `No indirection specified (use MOV)` (716).
- **`itype` is a packed nibble** (641–687, 712–713): high two bits = destination mode, low two bits =
  source mode (0 reg, 1 `*R`, 2 `*R++`, 3 `*--R`); `itype>=4` and `itype%4` mean "that operand is a pointer".
- **Repeated same-width selectors collapse** (1713–1741): `r2.w0.w0` ≡ `r2.w0`, `r2.b0.b0` ≡ `r2.b0`.
- **`&Rn` inside an expression needs `Core != CORE_V0`** (`pasmexp.c` 497–498).
- **`-z` trace lines** (`EXP    :`, 1823 / 1978 / 2024) go to stdout; artifacts unchanged.
- **`char` passed to `isdigit`/`toupper` uncast** (185–186, 1666–1672): a byte ≥ 0x80 is undefined
  behaviour. The port should treat non-ASCII as "not a digit / not a letter".
- **Default origin**: with no `.origin`, `CodeOffset` becomes 8 and on V0 only a legacy `JMP #0x9`
  (`0x21000900`) is auto-emitted there (`pasm.c` 1255–1282). Jump offsets are relative to that.
- **`SLP`'s second word is listed as `slp 1`** too — each `GenOp` call reprints the source terms.

## Open questions

- `PRU_INST.ArgCnt`, `PRU_ARG.Flags`, `PA_FLG_*`, `ARGTYPE_COUNT`, `FIELDTYPE_OFF_*` and
  `extern char *FieldText[]` are unused everywhere. Can the Rust port drop them, or does the consumer's
  library API expect them? _(Assumption: drop.)_
- `SCAN` is rejected on V2/V3 (`Core != CORE_V1`, 527). Confirm no golden-corpus source uses `SCAN`
  under `-V2`/`-V3`; otherwise relaxing the gate needs an OpenSpec change.
- The `bn` form of MVIB/MVIW/MVID described in the comments (549–554, 576) is unreachable. Confirm no
  corpus source uses it before treating `3 operand mode not supported on this core` as the spec.
- `WBC`/`WBS` set `Arg[0].Type = ARGTYPE_OFFSET`, `Value = 0` (1379–1381) only so the shared `CODE_QB`
  packs a zero offset; confirm nothing else keys on `ARGTYPE_OFFSET`.
- `RET`/`CALL` read `RetRegValue`/`RetRegField` (default `30` / `15_0`, `pasm.h` 149–150) as of the
  instruction's position. `.setcallreg` must precede any code generation (`pasmdot.c` 346–347), and a
  redefinition is reported in pass 1 only (`pasmdot.c` 345), so it always stops the run before pass 2.
  Resolve with the `pasmdot.c` porting note so both encoders agree on when the register is captured.
- `LOOP`'s immediate range is 0–256 (1221) with 0 rejected at 1223–1224; encoded as `count − 1`, so the
  effective range is 1–256. The spec should say 1–256; check TI's reference guide wording.
- `MVIB` narrows the source to 8 bits regardless of `-E`. Confirm on a big-endian core that TI documents
  this (taking `.b0` of the source) rather than `.b3`.
