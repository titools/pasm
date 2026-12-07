# Documentation audit — pasm 0.87 against the AM335x PRU-ICSS Reference Guide

Method. TI SPRUHF8A (AM335x PRU-ICSS Reference Guide, `ref.txt` lines 1835–4133, sections 5.3.1–5.3.4) was
compared against the recorded behaviour of pasm 0.87 (porting notes + C source) and, for every candidate
divergence, against live runs of the oracle `/tmp/pasm-probe/pasm.mac`. ~190 probe files under
`/tmp/pasm-audit/probes/` (spec `run.sh`, one candidate per file, boundaries probed below-minimum / maximum /
above-maximum); each oracle run was bounded by a 15 s timeout and no probe contained an unterminated `/*`.
Every "Divergences" row quotes the probe input and the oracle's actual output; "agree" verdicts in the
coverage table may additionally rest on the porting notes and the C source. The guide covers ISA v3 only:
V0–V2 behaviour was not audited (per contract, the oracle is their only reference). Scope note: the
PARITY-CONTRACT defines "documentation" narrowly (instruction acceptance, operand ranges, encodings); this
audit additionally covers the assembler-syntax sections 5.3.1–5.3.3 as the task requires — rows D6/D7 and
T6/T7 touch what the contract would call tool behaviour, and are flagged for the owner to re-shelve if the
narrow reading is applied. Only a macOS arm64 oracle was available; Linux cross-checks remain open.

## Summary

| What                                          | Count |
| --------------------------------------------- | ----- |
| Instruction sub-sections checked (5.3.4)      | 47 (69 mnemonics; all of `OpText[]` accounted for) |
| Syntax/directive/CLI rules checked (5.3.1–3)  | 70 (15 dot commands, 10 hash commands, 45 lexical/syntax/CLI/output rules) |
| Proven divergences (port follows the guide)   | 7 — five instruction-level (D1–D5), two syntax-level (D6–D7) |
| To resolve (unclear which side is wrong)      | 8 (T1–T8) |
| Guide errors found (examples that cannot assemble) | 4, recorded inside T8 |
| New undefined oracle behaviour for "Not reproduced" | none found beyond the contract's existing rows |

## Divergences — the port follows the documentation

| #  | Area | What the guide says (section + quoted text) | What the oracle does (note + C line; probe result) | What the port SHALL do |
| -- | ---- | -------------------------------------------- | --------------------------------------------------- | ----------------------- |
| D1 | LSL/LSR shift immediate range | 5.3.4.1.7/5.3.4.1.8: `LSL REG1, REG2, OP(31)` / `LSR REG1, REG2, OP(31)`; per 5.3.2.5.6 `OP(n)` admits immediates 0–n. (The Operation's `& 0x1f` mask exists for the register form.) | Accepts 0–255: one `GetImValue(ps, …, 0, 255)` for the whole arithmetic group (pasmop.md; pasmop.c:327). Probe `lsl r3, r3, 32`: **accepted**, `Pass 2 : 0 Error(s)`, word `0920e3e3` (imm field = 32). `lsl r3, r3, 255` and `lsr r3, r3, 32` likewise accepted (a10, a11); `lsl r3, r3, 31` accepted (a08). | Reject shift immediates above 31 with a range diagnostic. Note: no oracle message exists for this input (the oracle accepts it), so the wording is a new decision and the corpus entry carries port-side expectations as a documented divergence. Inputs using 0–31 are unaffected. |
| D2 | CLR/SET Format 2 bit number | 5.3.4.1.15 Format 2: `CLR REG1, OP(255)` (same for SET 5.3.4.1.16) — immediates up to 255. | The two-operand path restricts the immediate to 0–31: `GetImValue(ps, 2, …, 0, 31)` (pasmop.c:442). Probe `clr r3, 40`: **`ss8.p:1: Error: Operand 2 immediate value out of range (0-31)`**. Contrast Format 1 `clr r3, r1, 32` and `set r3, r1, 255`, which take the arithmetic path and are **accepted** (f7, f8) — matching their OP(255) Definition. | Accept 0–255 in the Format 2 immediate; encode the bit number as today (hardware masks to 5 bits). Same new-diagnostic caveat as D1 applies to whatever the port rejects (>255). |
| D3 | QBBS/QBBC Format 1 bit number | 5.3.4.3.12/5.3.4.3.13 Format 1: `QBBS LABEL, REG1, OP(255)` (Operation masks `OP(31) & 0x1f`, relevant to the register form). | Three-operand path: `GetImValue(ps, 3, …, 0, 31)` (pasmop.c:1357). Probe `qbbs lbl, r1.b1, 32`: **`pf14.p:2: Error: Operand 3 immediate value out of range (0-31)`**. Register bit number `qbbs lbl, r3, r1` accepted (f12). | Accept 0–255 for the Format 1 immediate. |
| D4 | WBS/WBC Format 1 bit number | 5.3.4.3.14/5.3.4.3.15 Format 1: `WBS REG1, OP(255)` / `WBC REG1, OP(255)`. | Same 0–31 check via the shared bit-test tail (pasmop.c:1411). Probe `wbs r31.b1, 32`: **`pf20.p:2: Error: Operand 2 immediate value out of range (0-31)`**. Format 2 `.T` forms accepted (f21, f22). | Accept 0–255. |
| D5 | MOV immediate vs destination width | 5.3.4.2.1: `MOV REG1, OP(0xFFFFFFFF)` — REG1 is *any* register field 8–32 bits; the prose says MOV "is similar to the LDI instruction" (which is `LDI REG1, IM(65535)` for any REG1). | The immediate cap follows the *destination field*: 0–255 for `.b`, 0–65535 for `.w`, 0–0xFFFFFFFF for 32 bits (pasmop.c:472–491). Probe `mov r1.b0, 256`: **`pa35.p:1: Error: Operand 2 immediate value out of range (0-255)`**; `mov r1.w0, 65536` → `(0-65535)` (a37). Yet `ldi r1.b0, 0x1234` is **accepted** (a33) and `mov r1.b0, 255` accepted (a34) — the byte cap is not an encoding limit. | Accept 0–65535 for byte-field destinations (code via LDI, as the guide's LDI allows). Values above the 16-bit LDI immediate field cannot be encoded into a narrow destination by any documented expansion; keep rejecting those with the oracle's bound as reference. Word-field and 32-bit behaviour already agree. |
| D6 | Comment syntax | 5.3.2.4: "Comments must be preceded by '//'." and "Comments are always the last field to appear on a line." | Also accepts `;` to end of line and `/* … */` blocks, anywhere in the line (pasmpp.c:559–581). Probes: `ldi r0, 1 ; trailing semi comment` **accepted** (g01); `ldi r0, 1 /* trailing block comment */` **accepted** (g02); `//` accepted (g03). The `-L` listing even reproduces the `;` text (`lbbo r2, r1, 5, 8 ; semi`, probe y5). | Treat only `//` as a comment; `;` and unterminated/terminated `/* … */` become syntax errors. **Risk flag for the owner:** the oracle's behaviour is long-standing pasm syntax; if the PB2 scan-engine sources use `;` or `/* */`, this divergence would make the port unable to assemble the motivating firmware. Verify against the consumer corpus before porting; otherwise consider re-shelving under the contract's "tool behaviour keeps the oracle" clause. |
| D7 | `#include` quote vs bracket forms | 5.3.2.2.2: "Specifying quotes is functionally equivalent to specifying brackets." | They are not: quoted paths resolve against the including file's directory and never consult `-I`; bracket paths are used as given and consult `-I` (pasmpp.c:786–803, path_utils). Probe with `-Iinc` and `inc/inc2.p`: `#include <inc2.p>` **assembles** (g39), `#include "inc2.p"` → **`pg40.p:1: Fatal Error: Can't open source file './inc2.p'`** (g40). | Make both spellings resolve through the same search rules. Proposed unification (needs owner ratification): includer-relative first, then `-I`, for both forms — this keeps the guide's own quoted examples (`#include "localInclude.h"`) working while honouring "functionally equivalent". |

## To resolve — unclear which side is wrong

| # | Area | Guide says | Oracle does (probe) | Why it is unclear |
| - | ---- | ---------- | ------------------- | ------------------ |
| T1 | Count fields admit 0? | 5.3.2.5.6: `IM(n)` = "An immediate value from 0 to n". So `IM(124)` (LBBO/SBBO/LBCO/SBCO count, XIN family count, ZERO/FILL length) and `OP(256)` (LOOP/ILOOP count) all include 0. | Rejects 0 on exactly the fields whose hardware encoding is *count − 1*: `lbbo r1, r2, 0, 0` → `Operand 4 immediate value out of range (1-124)` (c06); `xin 0, r2, 0` → `(1-124)` (e06); `zero 0, 0` → `Zero length clear` (d07); `fill 0, 0` → `Zero length fill` (d11); `loop t, 0` → `Null loop count` (lp0). Elsewhere 0 is accepted: `ldi r1, 0`, `add r1, r2, 0` (s1, s2). Encoding: `utmp = n − 1` (pasmop.c:889–894, 1015–1018, 1236). | The guide's range notation includes 0, but a count−1 field cannot represent 0 iterations; the oracle's rejection prevents encoding garbage. Documentation-letter vs hardware-encoding; owner must pick. (Default until resolved: port the oracle.) |
| T2 | ZERO/FILL span check | 5.3.4.2.8/5.3.4.2.9: `ZERO IM(123), IM(124)` — each parameter in range; no joint constraint stated. | Enforces `start + len ≤ 124`: `zero 120, 8` → **`Clear length exceeds register file length`** (d08); `fill 120, 8` → `Length exceeds register file length` (d12). In-range examples accepted: `zero 123, 1` (d03), `zero 0, 124` (d05). | By the letter, `zero 120, 8` is legal; by the guide's own hardware facts (5.3.4.2.11.2: the XFR bus "consists of 124 bytes", and ZERO/FILL are XFR pseudo-ops) the transfer is impossible, so the oracle's check matches the documentation read as a whole. Letter vs spirit; owner decides. |
| T3 | XIN/XOUT/XCHG operand 2 = r31 | 5.3.4.2.10: `XIN IM(253), REG, IM(124)`; 5.3.2.5.6: `REG` = "Any register field from 8 to 32 bits" — r31 included. | Rejects it: `xin 0, r31, 4` → **`Operand 2 R31 is illegal`** (pasmop.c:942; probe e04). The same guide states the transfer bus carries 124 bytes = R0–R30 (5.3.4.2.11.2), so r31 cannot be transferred. | The guide's REG grammar admits r31; the guide's bus description (and the hardware) excludes it. Both readings defensible; owner decides whether the port keeps the rejection. |
| T4 | MVIx operand notation | 5.3.4.2.3 Definition: `MVIB [*][&][--]REG1[++], [*][&][--]REG2[++]` — read literally, `&REG` without `*` and `++`/`--` without `*` are admitted forms. | Accepts `REG`, `*R1.bN`, `*R1.bN++`, `*--R1.bN`, `*&Rn` (b01–b07); rejects `mvib &r2, r3` → `Operand 1 '&r2' invalid register or register mode` (b08), `mvib r3, &r2` (b09), `mvib r1.b0++, r2` → `Operand 1 'r1.b0++' invalid register or register mode` (b10). The prose names only direct registers and pointers restricted to R1.b0–R1.b3 (b11 agrees). | The bracket notation is loose (the same guide uses `&REG1` for bursts); whether `&REG`-alone / bare `++` are documented syntax or notation artefacts is unclear. Note `--REG` without `*` is rejected at the token level (UNRESERVED), unlike bare `++`. |
| T5 | Burst operand 1 "register pointer" | 5.3.4.2.4 prose: "The destination in the register file can be specified as a direct register, or indirectly through a register pointer." (repeated for SBBO/LBCO/SBCO). | Rejects pointers: `lbbo *r1.b0, r2, 0, 4` → **`Operand 1 '*r1.b0' invalid register or register mode`** (c11). The burst encoding has no pointer mode (bits 4:0/7:5 = register+field, or a byte address — pasmop.c:781–795), and the same section's Note names only "direct register syntax or … register address offset syntax" (which works: c02, c19). | Suspected documentation error (prose copied from MVIx); the Definition (`REG1`) and the encoding both support the oracle. Owner confirms before recording as a doc bug rather than a port change. |
| T6 | `-D` vs source `#define` | 5.3.1.1.2.2: "Note that constants defined on the command line do not override constants defined in the source code." — implies a source redefinition of a `-D` constant is legal and wins. | Any `#define` of an existing equate name is an error, identical or not: `-DX=1` + `#define X 2` → **`x32.p:1: Error: 'X' is already an equate'`** (g44/x32); even `#define X 1` twice → same error (x31). A `-D` name unused in source is fine (x33). | The guide sentence describes value precedence; the oracle turns the clash into an error. Both behaviours are defensible readings of "do not override". |
| T7 | Label sharing a line with a dot command | 5.3.2.3: "Only instructions and/or comments can occupy the same source line as a label."; 5.3.2.1.1 (dot commands): "Must be the only assembly type on the line". | Accepts `lbl: .end` → clean, label created and command executed (g10); the porting notes record `mylabel: .proc x` working (pasmdot.md, oracle d3). Label + instruction is accepted as documented (g10b). | The oracle accepts a combination the guide's rules exclude; a harmless superset, but "must be the only assembly type" is explicit. Owner decides strict-reject vs keep-oracle. |
| T8 | Guide examples that cannot assemble | 5.3.4.3.18 Example 1 uses `mvi r2, *r1.b0` / `mvi *r1.b0++, r1`; 5.3.4.3.12/13 Example 1 reads `qbbs myLabel r3, r1` (comma missing); 5.3.4.3.9 (QBEQ) Definition reads `QBGT LABEL, REG1, OP(255)` (copy-paste); 5.3.3.2.3 example reads `.assign struct_init        R9, R12, init` (comma missing after the template name). | `mvi r2, *r1.b0` → **`Invalid opcode`** (g62) — no `MVI` mnemonic exists (OpText has MVIB/MVIW/MVID only); `qbbs lbl r3, r1` → `Operand 1 error in expression` (blank kept inside operand 1); `qbeq lbl, r1, 5` itself works (g63); `.assign struct_init R9, R12, init` → **`Expected 4 operands`** (g57, blanks survive inside operand 1). | Presumed documentation bugs: the guide's own instruction inventory (5.3.4) defines no `MVI`, and its QBxx definitions define the comma syntax. Recommended resolution: record as documentation errors, port nothing. Owner signs off. |

## Documented quirks that agree with the guide

Verified on the oracle — nobody should "fix" these later:

- Leading `0` without `0x`/`0b` is octal (5.3.2.5.5): `ldi r1, 010` → word `240008e1` (g11). `0X`/`0B` uppercase prefixes and `08` are errors (g12, g13) — case sensitivity of the prefixes is undocumented (see below).
- `#` on immediates is optional (5.3.2.5.5): `add r1, r2, #255`, `slp #1`, `xin #0, r2, #8`, `qbbs lbl, r1.b1, #5` all accepted (a47, x20–x23); `LDI R1, #0x25` encodes 0x25 (zz5).
- `(LABEL)` legacy parenthesis syntax (5.3.2.5.4): `qbne (mylbl), r1, #8`, `jmp (mylbl)`, `add r1, r2, (lbl)` accepted (g50, z9, a07).
- Labels may contain dots (5.3.2.3): `a.b:` and `label_with_dots.x.y:` work (g08, x17); a label may not begin with a digit — `1abc:` → `Syntax error in Cmd/Opcode` (g07); label + instruction on one line works (g10b).
- Image semantics (5.3.1.1.1): images start at address 0; `.origin 8` yields 8 zero words then code (g14: 9 words, first 8 `00000000`); `.origin 0` → 1 word (g15); `.origin 4` → 4 zeros + code (g16).
- Default `-c` output with the `Note:` line (5.3.1.1): `pasm -V3 x.p` writes `x_bin.h` and prints `Note: Using default output '-c' (C array *_bin.h)` (outcli3).
- Options may be grouped and mixed with filenames (5.3.1.1): `pasm -V3 x.p -cdl` (outcli1) and `-cdlDMYVAL=1` (outcli2) both work; `-D` default value is 1 (5.3.1.1.2.2, CLI table).
- Multiple `.origin` commands allowed, inserting space (5.3.2.1.2): a second `.origin` warns `Resetting .origin value after use` but works (pasmdot.md oracle b5/b9; `.origin` below the current offset is an error).
- `.entrypoint` default is the first generated instruction (5.3.2.1.3): backward and forward label forms both assemble (g17, g18); `.entrypoint 0` accepted.
- `.setcallreg` before any code, 16-bit field, default R30.w0 (5.3.2.1.4): `.setcallreg r15.w2` + `call`/`ret` assembles (g19); non-16-bit or r31 rejected (g20, g21); after code → error, as documented ("must appear … prior to any program instructions").
- Macro rules (5.3.2.1.5–7, 5.3.3.1): the guide's `mov32` example assembles verbatim and expands to two LDIs, high half first — `24567880`, `241234c0` (g55); `qbir` with local labels assembles (g56 modulo a forward-label pass-2 error inherent to macros, not to the guide text); `.mparam dst=r0, src=5` defaults and "optional parameters must come last" behave as documented (pasmmacro.md D20/D21); nested `.macro` is rejected; body labels are mangled local; dot commands other than `.mparam` inside a body are dropped without diagnostic (the guide only says they "may not appear").
- Structures (5.3.3.2): the PktDesc example maps exactly as the guide's table — `ADD r20, RxDesc.pBuffer, RxDesc.Offset` encodes identically to `add r20, r5, r6.w0` (g54: `0086e5f4`); `SIZE`/`OFFSET` values `16, 2, 4, 14, 16` match the guide's tables (g54b image); `.assign` range and alignment errors exist as documented (h01 vs guide "PASM will generate an error…"); `*` wildcard end register accepted (notes); endian-adjusted mapping per 5.3.3.2.1.2 (BE values in pasmstruct.md).
- Scope rules (5.3.3.2.3): references to assignments in closed scopes produce assembly errors, as documented (pasmstruct.md; probe family h02/f2).
- `#define` recursion (5.3.2.2.3): `#define B A` / `#define A 1` / `ldi r1, B` → 1 (g42 image `240001e1`); `BUFFER_ADDRESS & 0xFFFF` → `0x1000`, `>> 16` → `0x0800` (g43 images).
- `#include` (5.3.2.2.2): duplicate inclusion is not an error; recursion ends in a fatal error — self-include → `Too many open files`, exit 1 (g41), matching "including files recursively will result in an error".
- `#error` / `#warn` / `#note` (5.3.2.2.5–7): exact messages `Mode not specified` as an error (g46), warning pass-1 only (g47), `Note:` on stdout, not counted (g48).
- `#ifdef`/`#ifndef`/`#else`/`#endif` (5.3.2.2.8–11): both branches selected correctly in one file (f3: `ldi 11` + `ldi 44` assembled); after `#undef`, `#ifndef` branch taken (f4).
- Register suffix grammar (5.3.2.5.2): `R5.w1` = bits 8–23, chained `R5.w1.b1` = bits 16–23, `.t` must end the chain; illegal combos rejected — `r5.t0.b0`, `r5.w2.b2`, `r5.b0.t8`, `r5.w0.w1` error, `r5.w1.w0` accepted exactly as the guide's table notes (z1–z6).
- `bn` byte counts = R0.b0–R0.b3 (5.3.2.5.3): `lbbo r3, r1, r2.w0, b0` accepted (c07); `b4` → `invalid byte count 'b4'` (c08).
- WBS/WBC are QBBC/QBBS self-loops (5.3.4.3.14/15): offset field encodes 0 (`wbs r31.b1.t5` → `c903e100`-family words; `qba` self-loop control `79000000` w5).
- MOV >16-bit constants expand to two LDIs, high half first (5.3.4.2.1 prose "automatically inserting two LDI instructions"): `mov r1, 0x12345678` → `241234c1`, `24567881` (a39); `mov r1, 65536` → two words (a38).
- ZERO/FILL on V3 are single XFR words, as the guide says ("always completes in a single clock cycle" — V3 is the guide's core) (d01/d10; the V1 LDI-loop is a V1-only behaviour, out of audit scope).

## Not documented

The guide is silent; **the oracle is the reference** and the port keeps these behaviours (no audit verdict):

- Mnemonics absent from the guide's ISA: `LFC` (V0-only gate), `STC` (V0-only), `SCAN` (V1-only; mentioned only in prose at 5.3.3.3.1.3 and Table 26). On V3 the oracle rejects all three, consistent with the guide's V3 coverage. `QBEA`, `SPR`, `MBC`, `MBS` exist in neither the guide nor the oracle (`Invalid opcode`).
- Dot commands present in the oracle but unspecified in the guide: `.main`, `.end`, `.proc`, `.ret` (named "deprecated" in 5.3.4.3.3 without syntax; V2/V3 reject it), `.codeword`.
- CLI flags absent from the guide: `-E`, `-B`, `-f`, `-x`, `-X` aliases (the guide's `[bcmldz]` group and option table omit them; all exist and work — outcli4–outcli7). `-L` is documented in the option table but missing from the `[bcmldz]` notation. Usage text, banner and diagnostics wording are tool behaviour (contract keeps the oracle).
- Default code origin 8 with the `Using default code origin of 8` warning, and the V0 legacy `JMP #0x9` word — the guide never states a default origin (5.3.2.1.2 says only "typically a single origin statement is specified").
- Quick-branch and QBA relative-offset window −512…+511, checked in pass 2 only (pf30–pf33b: ±511/−512 accepted, +512/−513 rejected with `Operand 1 relative jump out of range`).
- LOOP/ILOOP target window +2…+255, pass 2 only (pl1–pl4: offset 1 and 256 → `Operand 1 invalid loop termination point`); the guide gives only the count range OP(256), whose upper bound 256 the oracle honours (`loop t, 257` rejected, `loop t, 256` accepted).
- XIN/XOUT/XCHG operand 2 given as a byte address (number 0–123 or `&reg`) — accepted (e07, e08) though the Definition names only `REG`; and no `start + len` check exists for the register form (`xin 0, r30, 124` accepted, e09) unlike ZERO/FILL (T2).
- Undocumented three-operand `NOT` (`not r3, r3, 5` → `1705e3e3`, a14); the guide defines only `NOT REG1, REG2`, which works (a13, a15).
- Register-address (`&reg`) operands inside `OP(n)`/`IM(n)` positions resolve to byte offsets (`add r1, r2, &r3` → imm 12, a05) — consistent with 5.3.2.5.6's "register addresses are all acceptable", but the folding rules live only in the C source.
- Identifier classes rejected as reserved: labels, struct/scope/instance/element names shaped like registers or count tokens (`add:`, `r5:`, `b0:` → `Illegal use of reserved word` g04–g06; `.struct T1` → same, pgB/f2). The guide's label rules list only the character alphabet. Also: labels may *begin* with a dot and then resolve (`.foo:` + `jmp .foo`, g09/g09b) — outside the guide's stated alphabet reading; two identical label definitions on successive lines are fine, a true duplicate errors (`'x' is already a label`, d1/d2).
- Case rules: mnemonics/directives/registers case-insensitive (`MVIB R1.B0, R2` ≡ `mvib *r1.b0, …`, x25/x26), labels and equates case-sensitive (`UPPER:` ≠ `upper`, x18/x19). Numeric prefixes `0X`/`0B` rejected; only lowercase accepted (g12).
- Struct references rewrite to register tokens and are therefore usable only where a register is accepted; in immediate positions they fail (`ldi r1, myI` → `Operand 2 reserved word 'R2' not legal here`, h02/h03/f2) while register positions work (`mov myI, r5`, h06). The guide's equivalency tables never show an immediate use, so this is undocumented limitation, not contradiction.
- `SIZE()`/`OFFSET()` applied to plain registers return the field size regardless of the operator (`OFFSET(r9)` = 4, `SIZE(r9.w1)` = 2 — h04/h05); the guide defines the operators for structures only.
- Pass structure details: two full passes, pass-2-only label/offset diagnostics, `Offset changed between pass 1 and pass 2`, error placeholder words, 25-error abort, listing/`.dbg` formats, exit codes — all oracle-reference per the contract (guide says only "non-linking two pass assembler", 5.3.2).
- Core versions V0–V2: no TI documentation; oracle is the only reference (default `-V1`, version gates, V0 legacy origin word).
- Big-endian (`-E`) operand-field remapping and BE struct arithmetic: the guide documents BE *register mapping* concepts (5.3.3.3.1.4/Tables 21–24 are LE; BE tables exist in the notes) but no assembler switch; `-E` itself is undocumented. Verified only against the macOS oracle (see Method).

## Coverage

One row per instruction sub-section in 5.3.4. "agree" = the oracle accepts exactly the documented operand
forms and ranges at the probed boundaries; "see Dn/Tn" = divergent or unresolved as row n.

| Guide § | Mnemonic(s) | Guide Definition | Verdict |
| ------- | ----------- | ---------------- | ------- |
| 5.3.4.1.1 | ADD | `ADD REG1, REG2, OP(255)` | agree (255 ok / 256 rejected / r31, label, `(label)`, `&r3` ok: a01–a07) |
| 5.3.4.1.2 | ADC | `ADC REG1, REG2, OP(255)` | agree (shared arithmetic path) |
| 5.3.4.1.3 | SUB | `SUB REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.4 | SUC | `SUC REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.5 | RSB | `RSB REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.6 | RSC | `RSC REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.7 | LSL | `LSL REG1, REG2, OP(31)` | diverge — see D1 |
| 5.3.4.1.8 | LSR | `LSR REG1, REG2, OP(31)` | diverge — see D1 |
| 5.3.4.1.9 | AND | `AND REG1, REG2, OP(255)` | agree (g64/zz6) |
| 5.3.4.1.10 | OR | `OR REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.11 | XOR | `XOR REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.12 | NOT | `NOT REG1, REG2` | agree for 2 operands (a13/a15); undocumented 3-operand superset (Not documented) |
| 5.3.4.1.13 | MIN | `MIN REG1, REG2, OP(255)` | agree (a16) |
| 5.3.4.1.14 | MAX | `MAX REG1, REG2, OP(255)` | agree (shared) |
| 5.3.4.1.15 | CLR | Formats 1–4 | F1 agree (f7/a23); F2 diverge — see D2 (ss8); F3/F4 agree (a26–a28) |
| 5.3.4.1.16 | SET | Formats 1–4 | F1 agree (ss7/f8); F2 see D2 (shared CLR case); F3/F4 agree (a29) |
| 5.3.4.1.17 | LMBD | `LMBD REG1, REG2, OP(255)` | agree (a17; V1+ gate is oracle-reference) |
| 5.3.4.1.18 | NOP0–NOPF | `NOPn REG1, REG2, OP(255)` | agree (a18, ss14: NOP1/NOPF with imm 255) |
| 5.3.4.2.1 | MOV | `MOV REG1, OP(0xFFFFFFFF)` | diverge — see D5; two-LDI expansion agrees (a38/a39) |
| 5.3.4.2.2 | LDI | `LDI REG1, IM(65535)` | agree (65535 ok / 65536 rejected / fielded dest ok / `#` / label / `&r2`: a31–a33, pg44, a40) |
| 5.3.4.2.3 | MVIB/MVIW/MVID | `[*][&][--]REG1[++], [*][&][--]REG2[++]` | see T4; pointer restriction R1.b0–b3 agrees (b11/b16); 2-operand-only agrees (b12); `*&Rn` form agrees (b06/b07) |
| 5.3.4.2.4 | LBBO | `LBBO REG1, Rn2, OP(255), IM(124)` / `…, bn` | see T1 (count 0), T5 (pointer prose); otherwise agree (c01–c13, c19) |
| 5.3.4.2.5 | SBBO | `SBBO REG1, Rn2, OP(255), IM(124)` / `…, bn` | see T1; otherwise agree (c14) |
| 5.3.4.2.6 | LBCO | `LBCO REG1, Cn2, OP(255), IM(124)` / `…, bn` | see T1; Cn2 grammar agrees (c15–c17) |
| 5.3.4.2.7 | SBCO | `SBCO REG1, Cn2, OP(255), IM(124)` / `…, bn` | see T1; agree (c18) |
| 5.3.4.2.8 | ZERO | `ZERO IM(123), IM(124)` / `ZERO &REG1, IM(124)` | see T1 (len 0), T2 (start+len); otherwise agree (d01–d06, h01) |
| 5.3.4.2.9 | FILL | `FILL IM(123), IM(124)` / `FILL &REG1, IM(124)` | see T1, T2; otherwise agree (d10, d12) |
| 5.3.4.2.10 | XIN/XOUT/XCHG | `XIN IM(253), REG, IM(124)` / `…, bn` | see T1 (count 0), T3 (r31); IM(253) bounds agree (e02/e03/v7/v8); bn agrees (e05) |
| 5.3.4.2.11 | SXIN/SXOUT/SXCHG | same shapes as XIN family | see T1, T3 (shared code path; e11, ss12) |
| 5.3.4.3.1 | JMP | `JMP OP(65535)` | agree (register/label/`(label)`/65535 ok, 65536 rejected: f01–f05) |
| 5.3.4.3.2 | JAL | `JAL REG1, OP(65535)` | agree (f06) |
| 5.3.4.3.3 | CALL | `CALL OP(65535)` | agree (f07; call register via `.setcallreg` g19) |
| 5.3.4.3.4 | RET | `RET` | agree (f08) |
| 5.3.4.3.5 | QBGT | `QBGT LABEL, REG1, OP(255)` | agree (f09) |
| 5.3.4.3.6 | QBGE | `QBGE LABEL, REG1, OP(255)` | agree (shared) |
| 5.3.4.3.7 | QBLT | `QBLT LABEL, REG1, OP(255)` | agree (shared) |
| 5.3.4.3.8 | QBLE | `QBLE LABEL, REG1, OP(255)` | agree (shared) |
| 5.3.4.3.9 | QBEQ | Definition misprinted as `QBGT …` (see T8) | agree (g63: standard QB grammar) |
| 5.3.4.3.10 | QBNE | `QBNE LABEL, REG1, OP(255)` | agree (255 ok / 256 rejected: f10/f11; offset window Not documented) |
| 5.3.4.3.11 | QBA | `QBA LABEL` | agree (f29; offset window Not documented) |
| 5.3.4.3.12 | QBBS | F1 `QBBS LABEL, REG1, OP(255)`; F2 `QBBS LABEL, Rn.tx` | F1 diverge — see D3 (f14); F2 agree (f15/f16; f17 illegal `.t8`) |
| 5.3.4.3.13 | QBBC | as QBBS | F1 see D3; F2 agree |
| 5.3.4.3.14 | WBS | F1 `WBS REG1, OP(255)`; F2 `WBS Rn.tx` | F1 diverge — see D4 (f20); F2 agree (f21); self-loop semantics agree |
| 5.3.4.3.15 | WBC | as WBS | F1 see D4; F2 agree (f22) |
| 5.3.4.3.16 | HALT | `HALT` | agree (f23) |
| 5.3.4.3.17 | SLP | `SLP IM(1)` | agree (0/1 ok, 2 rejected: f24–f26) |
| 5.3.4.3.18 | LOOP/ILOOP | `LOOP LABEL, OP(256)` / `ILOOP LABEL, OP(256)` | see T1 (count 0); upper bound 256 agrees (L-probes); register count agrees (f5/f6); target window Not documented |

Syntax/directive rules checked outside 5.3.4 (verdicts referenced from the sections above): 15 documented dot
commands — all accepted and behave as documented (`.origin` g14–g16, `.entrypoint` g17/g18, `.setcallreg`
g19–g21, `.macro`/`.mparam`/`.endm` g55/g56, `.struct`/`.ends`/`.u32`/`.u16`/`.u8` g54, `.assign` g54/h01,
`.enter`/`.leave`/`.using` f2 family); 10 documented hash commands — all accepted (g38–g48, f3/f4); dot or
hash commands the guide does not document are absent from the oracle too (`.align`, `.if`, `.loop`, `.eval`,
`.dword`, `.word`, `.half`, `.byte`, `.string`, `.code`, `.data`, `.datasync`, `.define`, `.undef`,
`.include`, `.while`, `.break`, `.continue` → `Unrecognized dot command`, g27–g37) — no divergence, nothing
to port. Guide-documented lexical rules (labels, comments, instruction lines, immediates, expressions) are
covered in the sections above; expression examples from 5.3.2.5.5 all evaluate as printed (`0b10 + 020/2` =
10 → `24000ae1`, `(6*(5-3)/2) << 2` = 24 → `0118e3e2`, `0x12345678 & 0xFFFF` / `>> 16` → `24567881` /
`241234c1`, zz1–zz6).
