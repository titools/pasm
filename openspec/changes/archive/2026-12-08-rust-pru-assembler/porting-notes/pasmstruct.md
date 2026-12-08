# Porting notes: pasmstruct.c — structs

Line numbers refer to upstream pasm_source/pasmstruct.c (master). The C source is authoritative; these notes only index it.

## Summary

"Structs" in pasm 0.87 are **not memory data layouts**. They are a compile-time name-substitution
mechanism layered on the PRU register file:

- `.struct NAME … .ends` defines a **template**: an ordered list of named elements of size 4/2/1
  (`.u32`/`.u16`/`.u8`); byte offsets are the running sum of sizes (305–309). No alignment, no
  padding, no nesting, no arrays, no unions, no bit fields, no element types beyond size.
- `.assign TEMPLATE, Rstart, Rend, INSTANCE` (328–511) binds a template to a contiguous register
  range and records, per element, the register+field text that addresses it (`MappedReg`, `R6.b2`).
- From then on **every term of every line is textually rewritten** by `StructParamProcess`
  (527–660) before the operand parser sees it: `INSTANCE` → base register, `INSTANCE.ELEM` →
  `R6.b2`, `SIZE(X)`/`OFFSET(X)` → decimal number. Listings and `-z` show the rewritten text
  (oracle: `ldi h.f1.b0, 11` is listed as `ldi R6.b3.b0, 11`; `#SIZE(a.y)` as `# 1`).
- Scopes (`.enter`/`.leave`/`.using`, 154–203) only decide **where assignments are visible**.
- All state is per pass: `DotInitialize`→`StructInit`, `DotCleanup`→`StructCleanup` run once per
  pass (pasmdot.c:428, 442), so pass 2 rebuilds everything. No forward references to templates or
  assignments (oracle-verified).

## Function inventory

| Function                                                    | Lines                                         | Callers / purpose                                                    |
| ----------------------------------------------------------- | --------------------------------------------- | -------------------------------------------------------------------- |
| `ScopeEnter(ps,Name)`                                       | 154–161                                       | `.enter` (pasmdot.c:372); V0 check, `ScopeCreate`                    |
| `ScopeLeave(ps,Name)`                                       | 171–182                                       | `.leave` (pasmdot.c:378)                                             |
| `ScopeUsing(ps,Name)`                                       | 192–204                                       | `.using` (pasmdot.c:384); sets `pScopeCurrent`                       |
| `StructInit()`                                              | 212–215                                       | `ScopeCreate(0,"_ROOT_")`; from `DotInitialize` each pass            |
| `StructCleanup()`                                           | 223–229                                       | destroy all scopes, then templates; `DotCleanup` (pasmdot.c:442)     |
| `StructNew(ps,Name)`                                        | 239–249                                       | `.struct` (pasmdot.c:303)                                            |
| `StructEnd(ps)`                                             | 259–267                                       | `.ends` (pasmdot.c:310)                                              |
| `StructAddElement(ps,Name,size)`                            | 277–318                                       | `.u32`→4, `.u16`→2, `.u8`→1 (pasmdot.c:316/322/328)                  |
| `StructAssign(ps,structName,rs,re,def)`                     | 328–511                                       | `.assign`, exactly 4 operands (pasmdot.c:334)                        |
| `StructParamProcess(ps,ParamIdx,source)`                    | 527–660                                       | every term of every non-macro line (pasm.c:836–840), term 0 included |
| `CheckStruct(name)`                                         | 670–675                                       | used by `CheckName` (pasm.c:1234)                                    |
| `StructFind` / `StructCreate` / `StructDestroy`             | 691–703 / 713–744 / 754–765                   | template list (push-front, `strcmp`)                                 |
| `GetRegname(ps,element,str,off,size)`                       | 776–807                                       | alignment check + register/field text for byte `off`, size 4/2/1     |
| `AssignFind` / `AssignCreate` / `AssignDestroy`             | 816–837 / 847–876 / 886–897                   | assignments, **open scopes only**                                    |
| `StructNameCheck(source)`                                   | 906–952                                       | `INSTANCE`→`BaseReg`, `INSTANCE.ELEM`→`MappedReg[i]`, else NULL      |
| `StructValueOperand(source,Cmd,pValue)`                     | 961–1075                                      | `SIZE`/`OFFSET` on template/assignment, optional `.B#`/`.W#`         |
| `RegisterOperand(ps,source,Cmd,pValue)`                     | 1078–1111                                     | `SIZE`/`OFFSET` fallback: field **size** of a register               |
| `GetFinalSize` / `GetFinalOffset`                           | 1119–1142 / 1149–1176                         | `.B#`→1, `.W#`→2 with bounds check; BE-aware offset                  |
| `ScopeCreate` / `ScopeDestroy` / `ScopeClose` / `ScopeFind` | 1186–1222 / 1232–1249 / 1259–1265 / 1275–1287 | scope list                                                           |

Used from outside: `Report` (pasm.c:1057), `CheckName` (pasm.c:1225), `CheckTokenType`
(pasmop.c:118), `GetRegister` (pasmop.c:1644), `LabelChar` (pasm.c:1118), `Options`, `Core`, `Pass`.

Structures (73–111): `STRUCT {Name[128], Elements, TotalSize, Offset[64], Size[64], ElemName[64][128]}`;
`ASSIGN {Name[128], BaseReg[128], Elements, TotalSize, ElemName[64][128], MappedReg[64][128], Offset[64], Size[64]}`;
`SCOPE {Flags, Name[128], pParent, pAssignList}`. Globals `pStructList`, `pStructCurrent`,
`pScopeList`, `pScopeCurrent` (134–137).

## Defining a struct

Commands (pasmdot.c:299–384; command names matched case-insensitively, pasmdot.c:112):

| Command                                       | TermCnt | Effect                    |
| --------------------------------------------- | ------- | ------------------------- |
| `.struct NAME`                                | 2       | `StructNew`               |
| `.ends`                                       | 1       | `StructEnd`               |
| `.u32 NAME` / `.u16 NAME` / `.u8 NAME`        | 2       | element of size 4 / 2 / 1 |
| `.assign T, Rs, Re, I`                        | 5       | bind (below)              |
| `.enter NAME` / `.leave NAME` / `.using NAME` | 2       | scopes                    |

A wrong `TermCnt` is reported by pasmdot.c first (`Expected 1 operand`, `Expected no operands`,
`Expected 4 operands`) and stops pass 1.

Rules in evaluation order:

1. `.struct` while one is open → `"Structure can not be nested"` (241–242); `pStructCurrent` unchanged.
2. `Core == CORE_V0` → `".struct illegal with specified core version"` (243–244); `.enter` likewise
   (156–157). `.u32/.u16/.u8/.assign/.leave/.using` are **not** version-gated.
3. `StructCreate` (713–744): `CheckName` (pasm.c:1225–1239 messages: reserved word / already a
   label / equate / structure or scope / macro), then `"Structure name too long"` if ≥ 128 chars
   (unreachable: terms are ≤ 127 chars). A second `.struct NAME` fails via `CheckName`:
   `'NAME' is already a structure or scope`.
4. Elements (277–318):
   - nothing open → `"Can not add element - missing .struct"`, return −1 (282–283);
   - `"Element name too long"` (286–287, unreachable);
   - `CheckTokenType(Name) != TOKENTYPE_UNRESERVED` → `"Illegal use of reserved word '%s'"` and
     **return 0** (290–291): the element is skipped, the line is not an error for the caller.
     Rejects `b0`, `b1`, `w1`, `c0`, `c1`, `r5`, `r1.b2`, opcodes, dot commands, `SIZE`, `OFFSET`
     and any `[BCRTW]##[.…]`-shaped token (pasmop.c:135–233). Oracle-verified for `b0 b1 c0 c1`.
   - `Elements == 64` → `"Max element count (%d) exceeded"` (64), return −1 (294–295). 64 OK, 65th fails.
   - duplicate name (case-sensitive) → `"Duplicate element name"`, return −1 (298–302);
   - append `Offset[n]=TotalSize; Size[n]=size; TotalSize+=size` (305–309).
5. `.ends` (259–267): nothing open → `"Structure .struct/.ends mismatch"`; zero elements →
   `"Structure must have at least 1 element"` **and the empty template stays registered** (size 0;
   263–264 clears only `pStructCurrent`). An empty template can be `.assign`ed only with `*` as
   `Re`: any explicit `Re` adds ≥ 1 byte and fails the range check (oracle: `r1, r1` → `Range error,
parameter 3 should be 'R0'`).

Offsets are packed (`{u8 a; u16 b}` puts `b` at 1); misalignment is detected only at `.assign`.
`-z` + pass 1 debug lines: element `"%s(%5d) : DOTCMD : Element '%s' declared, offset=%d, size=%d\n"`
(310–313), template `"%s(%5d) : DOTCMD : Structure '%s' declared\n"` (739–741),
assignment `"%s(%5d) : DOTCMD : Assignment '%s' declared\n"` (871–873),
scope `"%s(%5d) : DOTCMD : Scope '%s' declared\n"` (1214–1220, prefix omitted for `_ROOT_`).

### `.assign` in detail (328–511)

First failing check wins:

1. inside a `.struct` → `"Cannot assign while defining a structure"` (338–339).
2. `pScopeCurrent == NULL` → `"Cannot assign outside of a scope"` (340–341). Reachable only after
   `.leave _ROOT_` (legal, oracle-verified).
3. `rangeCheck = strcmp(reName,"*") != 0` (343–347).
4. `GetRegister(ps,2,rsName,&rs,0,0)`; failure prints `GetRegister`'s own message
   (`Operand 2 '<src>' invalid register or register mode` / `Operand 2 use of .T field not allowed
here`) and returns −1 (349–350). Same for `reName` as operand 3 when `rangeCheck` (351–352).
5. template not found → `"Structure '%s' not defined"` (356–357).
6. `startOff = rs.Value*4 + <field byte>` (367–381 LE, 427–439 BE; tables below).
7. If `rangeCheck`: `endOff = re.Value*4 + <field byte>` (385–403 LE, 443–461 BE);
   `tmp = startOff + TotalSize`; `tmp != endOff` → `"Range error, parameter 3 should be '%s'"`
   (414 LE / 473 BE), return −1. The suggestion names the **last register/field containing struct
   data**: `GetRegname(ps,0,buf, tmp-4,4)` if `!(tmp&3)`, else `tmp-2,2` if `!(tmp&1)`, else `tmp-1,1`
   (407–415 / 466–474). Oracle: 64 bytes at `r0` → `'R15'`, not `R16`.
8. Alignment pass (480–486): each element at `startOff + Σ previous sizes`;
   `((off%4)+size) > 4` → `"Register alignment error on element %d"` (1-based, `i+1`), return −1.
   Endianness-independent.
9. `AssignCreate(ps,&pScopeCurrent->pAssignList,defName)` (488–489): `CheckName` messages, then
   `"Structure name too long"` (857, unreachable). Range/alignment run **before** the name check.
10. Fill (491–508): copy `Elements`, `TotalSize`; for `i==0` set `Name=defName`,
    `BaseReg=GetRegname(startOff,Size[0])`; for all `i` copy `Offset[i]`, `Size[i]`, `ElemName[i]`
    and set `MappedReg[i]=GetRegname(ps,i+1,buf,off,Size[i])`, `off += Size[i]`.

Start-offset addend by `rs.Field`:

| Field             | LE (370–380) | BE (428–438) |
| ----------------- | ------------ | ------------ |
| `FIELDTYPE_7_0`   | 0            | 3            |
| `FIELDTYPE_15_8`  | 1            | 2            |
| `FIELDTYPE_23_16` | 2            | 1            |
| `FIELDTYPE_31_24` | 3            | 0            |
| `FIELDTYPE_15_0`  | 0            | 2            |
| `FIELDTYPE_23_8`  | 1            | 1            |
| `FIELDTYPE_31_16` | 2            | 0            |
| `FIELDTYPE_31_0`  | 0            | 0            |

End-offset addend by `re.Field`:

| Field             | LE (386–400) | BE (444–460) |
| ----------------- | ------------ | ------------ |
| `FIELDTYPE_7_0`   | 1            | 4            |
| `FIELDTYPE_15_8`  | 2            | 3            |
| `FIELDTYPE_23_16` | 3            | 2            |
| `FIELDTYPE_31_24` | 4            | 1            |
| `FIELDTYPE_15_0`  | 2            | 4            |
| `FIELDTYPE_23_8`  | 3            | 3            |
| `FIELDTYPE_31_16` | 4            | 2            |
| `FIELDTYPE_31_0`  | 4            | 4            |

`GetRegister` suffix → Field (pasmop.c:1747–1763): `.w0`→`15_0`, `.w1`→`23_8`, `.w2`→`31_16`;
`.b0`→`7_0`, `.b1`→`15_8`, `.b2`→`23_16`, `.b3`→`31_24`; none → `31_0`. Hence in LE `Re` is the
field that **ends** the struct: 3 bytes at `r1` → `Re = r1.b2`; 3 bytes at `r1.b1` → `r1.w1`
(oracle suggestions `'R1.b2'`, `'R1.w0'`, `'R2.b0'` match these tables).

`GetRegname` text (781–805), lowercase `w`/`b`, uppercase `R`:

| size  | LE                           | BE                             |
| ----- | ---------------------------- | ------------------------------ |
| 4     | `R%d` (`off/4`)              | same                           |
| 2     | `R%d.w%d` (`off/4`, `off%4`) | `R%d.w%d` (`off/4`, `2-off%4`) |
| 1     | `R%d.b%d` (`off/4`, `off%4`) | `R%d.b%d` (`off/4`, `3-off%4`) |
| other | `b` branch (never passed)    |                                |

## Using a struct

`StructParamProcess` (527–660) runs on each term (skipped for macro lines via `CheckMacro`,
pasm.c:838). `ParamIdx` = 0-based term index, used in messages only. Scan loop (536–653):

1. **Digit start** (539–546): copy the digit and following `LabelChar(c,0)` run — keeps `0x1F`,
   `0b101`, `1abc` intact; a digit-led token is never a struct name.
2. **Non label-start char** (547–548): copy one char (`#`, `&`, `*`, `(`, `)`, `+`, space, `,`, `.` …).
3. **Label-start char** (549–652): collect `tmpname` = `NAME` or `NAME.ELEM` (stops at a non-label
   char that is not `.`, or at a **second `.`**, 553–567). Length ≥ 128 → `"Parameter %d: Name too
long"`, return −1 (568–569; unreachable).
   - `tmpname` is exactly `"SIZE"` or `"OFFSET"` (**case-sensitive**, 573): skip `' '`/tab; require
     `(` else `"Missing '(' on SIZE/OFFSET"` (589–590); skip ws; read label chars and `.` (597–601);
     empty → `"Malformed SIZE/OFFSET operand"` (603–604); skip ws; require `)` else `"Missing ')' on
SIZE/OFFSET"` (612–613). Then
     `StructValueOperand(name,cmd,&v) < 0 && RegisterOperand(ps,name,cmd,&v) < 0` →
     `"Illegal SIZE/OFFSET operand '%s'"`, return −1 (616–619). Success: append `" %d "` — **with
     surrounding spaces** (621–624), visible in listings (`ldi r2, # 1`) and `-z` (`EXP : ' 1 ' = 1`).
     Lower-case `size(x)`/`offset(x)` is an ordinary name, not rewritten.
   - Else `StructNameCheck`: NULL → copy original (631–635); non-NULL → copy replacement (637–641).
     Then a following `.`-suffix run is copied verbatim (644–650), so `INSTANCE.ELEM.B0` /
     `INSTANCE.ELEM.W1` are validated later by `GetRegister`.

End: `substr[subidx++]=0`; `if (subidx >= TOKEN_MAX_LEN) return -1;` (654–656) — silent here; the
caller prints `"Error in struct parsing parameter %d"` (pasm.c:840). `strcpy(source,substr)` (657).
`substr` is 256 bytes (528), so the copy cannot overflow.

`StructNameCheck` (906–952): split at the first `.`; `AssignFind(name)`; no `.` → `BaseReg`;
with `.` → split remainder at `.`, linear search `ElemName` → `MappedReg[i]`; unknown element →
NULL, term left unchanged (then `Operand 1 'h.nope' invalid register or register mode`).
**Templates are not substituted in operands**; only `SIZE(T…)`/`OFFSET(T…)` accept them.

### `SIZE` / `OFFSET` semantics

`StructValueOperand` (961–1075): `name[.elem[.ext]]`, split at the first `.`, remainder split at a
`.` to isolate `ext` (985–999). `AssignFind(name)` first, else `StructFind(name)`, else −1 (silent).

| Form             | `SIZE` (`SVO_SIZEOF`=0)        | `OFFSET` (`SVO_OFFSET`=1)                      | Lines                 |
| ---------------- | ------------------------------ | ---------------------------------------------- | --------------------- |
| `X`              | `TotalSize`                    | **0**                                          | 1006–1013 / 1042–1049 |
| `X.ELEM`         | `Size[i]`                      | `Offset[i]`                                    | 1024–1035             |
| `X.ELEM.B#`      | 1 if `#+1 <= Size[i]`, else −1 | `Offset[i]+#` (LE) / `Offset[i]+Size-#-1` (BE) | 1129–1134 / 1160–1166 |
| `X.ELEM.W#`      | 2 if `#+2 <= Size[i]`, else −1 | `Offset[i]+#` (LE) / `Offset[i]+Size-#-2` (BE) | 1135–1139 / 1167–1173 |
| `X.ELEM.<other>` | −1                             | −1                                             | 1124–1125, 1141       |

`ext` rules (1124–1128 / 1154–1158): `strlen(ext) > 2` → −1 (so `b12`, `b0x`, `w01`, `b0.w0` fail);
first char after `toupper` must be `B`/`W` (so `b`, `w`, `xx` fail); `val = ext[1]-'0'` unchecked,
but the bound test rejects everything except digits that fit (oracle: `b9`, `w3` fail; `b0..b3`,
`w0..w2` pass as the size allows).

`RegisterOperand` (1078–1111): fallback for register names. `GetRegister(ps,1,source,&rs,0,0)` —
on failure it has **already printed** `Operand 1 '<name>' invalid register or register mode` (or
the `.T` message), which is why a bad `SIZE()` yields three diagnostics. On success returns the
field **size** (`.b#`→1, `.w#`→2, full→4) **ignoring `CmdType`**: `OFFSET(r9)` = 4,
`OFFSET(r9.w1)` = 2 (oracle). `-z` pass-1 line `"Register SIZE(%s) = %d\n"` (1104–1105).

Oracle values, `HDR = {u32 len; u16 flag; u8 f0; u8 f1}` at `r5..r6` as `h` (LE): `SIZE(HDR)`=8,
`OFFSET(HDR)`=0, `SIZE(HDR.flag)`=2, `OFFSET(HDR.flag)`=4, `OFFSET(HDR.flag.w0)`=4,
`OFFSET(HDR.flag.b0)`=4, `OFFSET(HDR.flag.b1)`=5, `OFFSET(HDR.len.b3)`=3,
`SIZE(HDR.len.w1)`=2, `SIZE(HDR.len.b3)`=1; `SIZE(h)`=8, `OFFSET(h.flag.b1)`=5. `OFFSET(HDR.flag.w1)`
errors — the W bound test is the same as SIZE's (`val+2 > Size`), so `w1` on a 2-byte element
fails (oracle-verified 2026-12-08: three diagnostics, headed by `Operand 1 'HDR.flag.w1'
invalid register or register mode`). Earlier revisions of this note claimed `OFFSET(HDR.flag.w1)`=5;
that was wrong. Errors:
`SIZE(HDR.len.b4)`, `SIZE(HDR.flag.w1)`, `SIZE(HDR.flag.b2)`, `SIZE(HDR.x)`, `SIZE(h.x)`, `SIZE(&r9)`,
`SIZE(*r9)` (Malformed), `SIZE()` (Malformed), `SIZE(S1)`, `SIZE(r9.t3)`, `SIZE(r32)`. Registers as
operands: `SIZE(r9)`=4, `SIZE(r9.w1)`=2, `SIZE(r9.b2)`=1, `SIZE(r0.b3)`=1, `OFFSET(r9.w1.b1)`=1.
BE (`-E`): `OFFSET(h.flag.b0)`=5, `OFFSET(h.flag.b1)`=4, `OFFSET(h.flag.w0)`=4, `OFFSET(h.f0)`=6,
`OFFSET(h.f1)`=7; `h.flag`→`R6.w2`, `h.f0`→`R6.b1`, `h.f1`→`R6.b0`; `SIZE(h.flag.w1)` fails.
Composition works because rewriting precedes `Expression`: `SIZE(HDR)+1`=9, `2+SIZE(HDR)*3`=26.

### Register operands

`INSTANCE` → `BaseReg` (`R5`); `INSTANCE.ELEM` → `MappedReg`; a trailing `.B#`/`.W#` is appended
and checked by `GetRegister`: `h.f1.b0` → `R6.b3.b0` (valid), `h.flag.w1` → `R6.w0.w1`
(`Operand 1 'R6.w0.w1' invalid register or register mode`). Field offsets accumulate across the
suffixes — `r5.w1.b0` is byte 1 again, i.e. B1: `mov r5.w1.b0, r6` encodes byte-identically to
`mov r5.b1, r6` (oracle-verified 2026-12-08, `0x10e6e625`). `&INSTANCE.ELEM` works inside
expressions (`#&h.len+1` → `#&R5+1` → 21); oracle: every `h.*` operand encodes byte-identically to
the hand-written register form. `&h` as a plain register operand is rejected by `GetRegister`.

## Scope and tables

| Item          | Value                                                                                                              | Lines                       |
| ------------- | ------------------------------------------------------------------------------------------------------------------ | --------------------------- |
| Name lengths  | `STRUCT_NAME_LEN` = `SCOPE_NAME_LEN` = `TOKEN_MAX_LEN` = 128 (incl. NUL)                                           | 73, 101                     |
| Max elements  | `STRUCT_MAX_ELEM` = 64                                                                                             | 74                          |
| Scope flag    | `SCOPE_FLG_OPEN` = `1<<0`                                                                                          | 106                         |
| Storage       | singly linked, push-front, linear case-sensitive `strcmp`                                                          | 735–737, 867–869, 1209–1211 |
| Initial state | one **open** scope `_ROOT_`, `pScopeCurrent = _ROOT_`, no templates, `pStructCurrent = NULL`                       | 212–215                     |
| Lifetime      | created on demand, destroyed only in `StructCleanup` at end of pass                                                | 223–229                     |
| Names         | anything that is a label, equate, struct, assignment, scope or macro is rejected by `CheckName` (pasm.c:1225–1239) | 718, 852, 1191              |

Scope semantics:

- `.enter S` always **creates** a scope (`pParent = pScopeCurrent`, made current, 1203–1211).
  Re-`.enter` of an existing name fails in `CheckName`: `'S' is already a structure or scope`
  (oracle). Return to a closed scope with `.using`.
- `.leave S`: must exist (`"Scope name undefined"`) and be open (`"Scope is not open"`), then
  `ScopeClose`: clear OPEN and while `pScopeCurrent` is non-null and closed walk to `pParent`
  (1259–1265). `_ROOT_` may be left; `pScopeCurrent` becomes NULL.
- `.using S`: must exist and be **closed** (`"Scope is already open"`); sets OPEN, makes it current (199–202).
- `AssignFind` walks `pScopeList` (newest first) and inspects **open** scopes only, each list
  newest-first (822–835). An assignment is visible from every scope open at the time of use and
  invisible while its scope is closed (oracle-verified); `.assign` stores into
  `pScopeCurrent->pAssignList` (488).
- `CheckStruct` (670–675) is true for templates, assignments (open scopes only) and scopes; it
  feeds `CheckName`, which `LabelCreate`/`EquateCreate` also call.

## Diagnostics

All `REP_ERROR` (both passes, `<file>:<line>: Error: ` prefix, pasm.c:1077–1090).

| Line              | Exact format string                                         | Condition                                                | Return |
| ----------------- | ----------------------------------------------------------- | -------------------------------------------------------- | ------ |
| 157               | `".enter illegal with specified core version"`              | `.enter` on V0                                           | −1     |
| 177, 198          | `"Scope name undefined"`                                    | `.leave`/`.using` name not found                         | −1     |
| 179               | `"Scope is not open"`                                       | `.leave` on closed scope                                 | −1     |
| 200               | `"Scope is already open"`                                   | `.using` on open scope                                   | −1     |
| 242               | `"Structure can not be nested"`                             | `.struct` inside `.struct`                               | −1     |
| 244               | `".struct illegal with specified core version"`             | `.struct` on V0                                          | −1     |
| 262               | `"Structure .struct/.ends mismatch"`                        | `.ends` with nothing open                                | −1     |
| 264               | `"Structure must have at least 1 element"`                  | `.ends` with 0 elements (template kept)                  | −1     |
| 283               | `"Can not add element - missing .struct"`                   | `.u32/.u16/.u8` with nothing open                        | −1     |
| 287               | `"Element name too long"`                                   | ≥ 128 chars (unreachable)                                | −1     |
| 291               | `"Illegal use of reserved word '%s'"` (Name)                | element name is reserved                                 | **0**  |
| 295               | `"Max element count (%d) exceeded"` (64)                    | 65th element                                             | −1     |
| 302               | `"Duplicate element name"`                                  | repeated element name                                    | −1     |
| 339               | `"Cannot assign while defining a structure"`                | `.assign` inside `.struct`                               | −1     |
| 341               | `"Cannot assign outside of a scope"`                        | `pScopeCurrent == NULL`                                  | −1     |
| 357               | `"Structure '%s' not defined"` (structName)                 | template not found                                       | −1     |
| 414 / 473         | `"Range error, parameter 3 should be '%s'"` (suggested reg) | LE / BE end mismatch                                     | −1     |
| 779 (via 483/497) | `"Register alignment error on element %d"` (1-based)        | `(off%4)+size > 4`                                       | −1     |
| 569               | `"Parameter %d: Name too long"` (ParamIdx)                  | candidate ≥ 128 (unreachable)                            | −1     |
| 590               | `"Missing '(' on SIZE/OFFSET"`                              | no `(` after `SIZE`/`OFFSET`                             | −1     |
| 604               | `"Malformed SIZE/OFFSET operand"`                           | empty name in `( )` (`SIZE()`, `SIZE(&r9)`, `SIZE(*r9)`) | −1     |
| 613               | `"Missing ')' on SIZE/OFFSET"`                              | no `)` after the name                                    | −1     |
| 619               | `"Illegal SIZE/OFFSET operand '%s'"` (tmpname)              | both lookups failed                                      | −1     |
| 723, 857          | `"Structure name too long"`                                 | ≥ 128 (unreachable)                                      | 0      |
| 1196              | `"Scope name too long"`                                     | ≥ 128 (unreachable)                                      | 0      |
| 728, 862, 1201    | `"Memory allocation failed"`                                | `malloc` NULL                                            | 0      |

Indirect diagnostics on these paths: `CheckName` (pasm.c:1225–1239) at 718/852/1191 —
`Illegal use of reserved word '%s'`, `'%s' is already a label`, `'%s' is already an equate`,
`'%s' is already a structure or scope`, `'%s' is already a macro`; `GetRegister` (pasmop.c:1644)
at 349/351/1082 — `Operand %d '%s' invalid register or register mode`,
`Operand %d use of .T field not allowed here` (num 2, 3, 1); wrapper pasm.c:840
`Error in struct parsing parameter %d` (0-based index); pasmdot.c operand-count checks.

Oracle example, one line `.codeword SIZE(HDR.x)` → three errors: `Operand 1 'HDR.x' invalid
register or register mode`, `Illegal SIZE/OFFSET operand 'HDR.x'`, `Error in struct parsing
parameter 1`; then `Pass 1 : 3 Error(s), 0 Warning(s)` and exit 1.

## Interaction with other modules

| Need                                                                   | Source        | Used for                                                                                                                                                               |
| ---------------------------------------------------------------------- | ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Report(ps,level,fmt,…)`                                               | pasm.c:1057   | diagnostics                                                                                                                                                            |
| `CheckName(ps,name)`                                                   | pasm.c:1225   | name uniqueness (calls back into `CheckStruct`)                                                                                                                        |
| `CheckTokenType(word)`                                                 | pasmop.c:118  | element names must be exactly `TOKENTYPE_UNRESERVED`                                                                                                                   |
| `GetRegister(ps,num,src,pa,fBitOk,termC)`                              | pasmop.c:1644 | `.assign` `Rs`/`Re` (num 2/3) and `SIZE`/`OFFSET` fallback (num 1); all with `fBitOk=0`, `termC=0`; supplies `PRU_ARG.Value`/`.Field` (`FIELDTYPE_*`, pru_ins.h:79–86) |
| `LabelChar(c,first)`                                                   | pasm.c:1118   | scan rules of `StructParamProcess`                                                                                                                                     |
| `Options & OPTION_BIGENDIAN`, `Core`, `Pass`, `Options & OPTION_DEBUG` | globals       | endianness, V0 gating, `-z`                                                                                                                                            |
| `EQUATE_DATA_LEN` = 256                                                | pasm.h:589    | `tmpData` size in `StructAssign`                                                                                                                                       |
| `SRCLINE.Term[i][TOKEN_MAX_LEN]` = 128 bytes                           | pasm.h:101    | in-place rewrite target (contract pasm.h:390)                                                                                                                          |

Output: the rewritten term is consumed by `GetImValue`/`GetRegister`/`Expression` as if typed;
`GenOp` listings and the `-z` `EXP` line see the rewritten text.

## Fragile C behavior

1. **In-place, lossy rewrite** (`strcpy(source,substr)`, 657): listings show `R6.b3.b0`, `-z`
   shows `' 1 '`. Rewrite before operand parsing and list the rewritten form.
2. **Number emitted with surrounding spaces** (`sprintf(tmpname," %d ",value)`, 621); `%d` on a
   `uint` (negative text for ≥ 2^31, not reachable with real sizes). Spaces make `SIZE(a)+1`
   three tokens for `Expression`.
3. **Candidate scan allows one `.`** (553–567): `a.b.c` → `a.b` looked up, `.c` copied verbatim.
4. **`&&` order at 616–617**: `RegisterOperand` runs only if `StructValueOperand` failed, and it
   prints `GetRegister`'s error first. Keep the order.
5. **`CmdType` ignored by `RegisterOperand`** (1078–1111): `OFFSET(r9)` = 4. Do not "fix".
6. **Range check precedes name check** in `.assign`: a wrong range masks an illegal instance name.
7. **`GetRegister` with `termC = 0`** (349, 351, 1082): trailing chars (`r5+1`) make it invalid.
8. **Alignment check is endianness-independent** (running byte offset, 480–486); the suggestion
   text and `MappedReg` are BE-aware via `GetRegname`.
9. **BE sub-field arithmetic** `val = Size-val-1` / `Size-val-2` (1163, 1170) on `uint`; the
   preceding bound check guarantees no underflow. `val = ext[1]-'0'` is `char - int`; replicate as
   `u32` (`wrapping`) so a non-digit behaves identically.
10. **Empty template is kept** (264); only `.assign … , *` accepts it.
11. **Error paths do not reset `.struct` state** except where listed: a reserved-word element is
    skipped and `pStructCurrent` stays; a failed nested `.struct` leaves the outer open, so the
    next `.ends` closes the outer template (oracle-verified).
12. **Scopes live until end of pass**: `.enter` twice is an error; `pParent` chains may contain
    closed scopes (walk in `ScopeClose`).
13. **Term 0 is rewritten too** (pasm.c:838); harmless because mnemonics are reserved words and
    can never be assignment names. Macro lines are skipped entirely.
14. **Name scan copies the NUL** into `tmpname[i]` before `tmpname[i]=0` (554–567) — harmless; use
    byte slices in Rust.

## Open questions

- Confirm on the Linux oracles that `-z` DOTCMD lines and the listing's rewritten operands match
  byte-for-byte (only macOS arm64 was probed).
- Does the golden corpus use `.leave _ROOT_`, empty templates, or `.assign` with `*`? If so add
  regression cases for `"Cannot assign outside of a scope"` and the zero-size suggestion text.
- Is the silent `subidx >= TOKEN_MAX_LEN` path (655–656) reachable? Replacements are never longer
  than `NAME.ELEM` (max 127 chars) plus a `SIZE()` → `" n "` shrink, so probably not; mirror the
  silent path (caller prints the wrapper) rather than asserting.
