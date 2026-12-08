# Porting notes: pasmdot.c — dot commands

Line numbers refer to upstream pasm_source/pasmdot.c (master). The C source is authoritative; these notes only index it.
Unless a line is given as `pasm.c:NNN` etc., it is in pasmdot.c. Claims marked **(oracle)** were reproduced with pasm 0.87.

## Summary

- The file is small: a 20-entry name table `DotCmds[]` (91–94), a case-insensitive lookup `CheckDotCommand` (109–120),
  one big handler `DotCommand` (139–416), and two per-pass hooks `DotInitialize` / `DotCleanup` (426–444).
- `DotCommand` is a linear `stricmp` scan over the table (143–147) followed by an `if/else` ladder on the index (154–412).
  It never parses characters itself except for `.main`; it works on the already tokenised terms (`pTerms[0]` = command,
  `TermCnt` = terms including the command).
- Commands fall in six classes: compatibility no-ops (`.main`, `.end`), text re-writers that hand a new source line back
  to the dispatcher (`.proc`, `.ret`), state changers (`.origin`, `.entrypoint`, `.setcallreg`), one direct code emitter
  (`.codeword`), pure delegators (`.struct .ends .u32 .u16 .u8 .assign .enter .leave .using .macro`), and two that are
  always errors here because they are consumed by the macro reader (`.mparam`, `.endm`).
- The file writes **no listing output and no `-z` output** of its own. Everything listed comes from the dispatcher
  (labels, pasm.c:820–824) or `GenOp` (code, pasm.c:1026–1042).
- Return contract (135–137): `>=0` = length of the replacement line written into `Src` (0 = nothing to re-process),
  `<0` = command failed. Only `.proc` and `.ret` return non-zero.
- Report levels used: `REP_ERROR` (counts in both passes) and `REP_WARN1` (**printed and counted in pass 1 only**,
  pasm.c:1061–1064). `Errors`/`Warnings` are cumulative over both passes (pasm.c:417–418) and printed once at the end
  (pasm.c:462), so a pass-1 warning appears above a `Pass 2 :` summary line.

## Dot-command table

`#define DOTCMD_*` at 70–89, `DOTCMD_MAX 19` at 90, `char *DotCmds[]` at 91–94 (exactly 20 entries, index 0–19).

| Idx | Name          | Handler                        | Lines   | `TermCnt` required | Operand-count diagnostic                    |
| --- | ------------- | ------------------------------ | ------- | ------------------ | ------------------------------------------- |
| 0   | `.main`       | inline                         | 154–200 | 2                  | `Expected 1 operand` (166)                  |
| 1   | `.end`        | inline                         | 201–211 | 1                  | `Expected no operands` (209)                |
| 2   | `.proc`       | inline                         | 212–224 | 2                  | `Expected 1 operand` (221)                  |
| 3   | `.ret`        | inline                         | 225–243 | 1                  | `Expected no operands` (236)                |
| 4   | `.origin`     | inline                         | 244–271 | 2                  | `Expected 1 operand` (255)                  |
| 5   | `.entrypoint` | inline                         | 272–298 | 2                  | `Expected 1 operand` (283)                  |
| 6   | `.struct`     | `StructNew(ps, pTerms[1])`     | 299–305 | 2                  | `Expected 1 operand` (302)                  |
| 7   | `.ends`       | `StructEnd(ps)`                | 306–311 | 1                  | `Expected no operands` (309)                |
| 8   | `.u32`        | `StructAddElement(ps, t1, 4)`  | 312–317 | 2                  | `Expected 1 operand` (315)                  |
| 9   | `.u16`        | `StructAddElement(ps, t1, 2)`  | 318–323 | 2                  | `Expected 1 operand` (321)                  |
| 10  | `.u8`         | `StructAddElement(ps, t1, 1)`  | 324–329 | 2                  | `Expected 1 operand` (327)                  |
| 11  | `.assign`     | `StructAssign(ps,t1,t2,t3,t4)` | 330–335 | 5                  | `Expected 4 operands` (333)                 |
| 12  | `.setcallreg` | inline                         | 336–367 | 2                  | `Expected 1 operand` (341)                  |
| 13  | `.enter`      | `ScopeEnter(ps, pTerms[1])`    | 368–373 | 2                  | `Expected 1 operand` (371)                  |
| 14  | `.leave`      | `ScopeLeave(ps, pTerms[1])`    | 374–379 | 2                  | `Expected 1 operand` (377)                  |
| 15  | `.using`      | `ScopeUsing(ps, pTerms[1])`    | 380–385 | 2                  | `Expected 1 operand` (383)                  |
| 16  | `.macro`      | `MacroEnter(ps, pTerms[1])`    | 386–391 | 2                  | `Expected 1 operand` (389)                  |
| 17  | `.mparam`     | inline, always error           | 392–393 | any                | — (see below)                               |
| 18  | `.endm`       | inline, always error           | 392–393 | any                | — (see below)                               |
| 19  | `.codeword`   | inline → `GenOp`               | 394–412 | 2                  | `Expected 1 operand` (404)                  |
| —   | anything else | —                              | 148–152 | —                  | `Unrecognized dot command` (150), return −1 |

**Case rules.** Lookup is `stricmp` (145), i.e. `strcasecmp` (pasm.h:157–161). pasm never calls `setlocale`, so the
"C" locale applies: ASCII-only case folding. `.ORIGIN`, `.CODEWORD`, `.MAIN`, `.Endm` all dispatch (oracle f13, d11,
m14, d20). First match wins (143–147); the 20 names are distinct so order is irrelevant.

**Reserved words.** `CheckDotCommand(word)` (109–120) is the same scan; its only caller is `CheckTokenType`
(pasmop.c:129–130), which returns `TOKENTYPE_FLG_DIRECTIVE`. `CheckName` (pasm.c:1228–1229) therefore rejects the 20
names as labels, struct/scope/macro names, struct elements and equates with `Illegal use of reserved word '%s'`
(oracle: `.end:` label, `.enter .end`, `.u32 .main`).

### Dispatch (`ProcessSourceLine`, pasm.c:796–878)

1. `REPEAT:` (802) → `ParseSourceLine` (803). It sets `SRC_FLG_DOTCMD1` iff `Term[0][0]=='.'` (pasm.c:1002–1003), so
   **every** dotted word reaches `DotCommand`, never `ProcessOp` (`.orig` → `Unrecognized dot command`, oracle d22).
2. A label is processed **before** the command (807–825): `ValidateOffset` (810, may default the origin to 8 and warn),
   `LabelCreate` in pass 1 only (814–817), listing line in pass 2 only (820–824).
3. If `sl.Terms` (828): terms are copied to `pParams` (831–834); unless term 0 is a macro name (837), **every term,
   including the command word**, goes through `StructParamProcess` (838–840). A failure there reports
   `Error in struct parsing parameter %d` and aborts the line before the command runs.
4. If `SRC_FLG_DOTCMD1` (843): `src[0]=0` (845); `rc = DotCommand(ps, sl.Terms, pParams, src, MaxLen)` (847).
   `rc<0` → `return 0` (848–849; in pass 2 `ProcessSourceFile` then stops reading the file, pasm.c:780–784; in pass 1
   it continues). `rc==0` → `return 1` (850–851). `rc>0` → `goto REPEAT` (855): `Src` is re-parsed as a brand-new
   source line with the same `ps`, hence the same `file:line` in diagnostics and listing.
5. `Src` is the caller's 8192-byte line buffer (pasm.c:758–762). `MaxSrc` is **never read** in pasmdot.c.

## Function inventory

| Function                                   | Lines   | Notes                                                                                                  |
| ------------------------------------------ | ------- | ------------------------------------------------------------------------------------------------------ |
| `CheckDotCommand(word)`                    | 109–120 | 1 if `word` matches any table entry (case-insensitive), else 0. Loop bound `i<=DOTCMD_MAX`.            |
| `DotCommand(ps,TermCnt,pTerms,Src,MaxSrc)` | 139–416 | Table scan (143–147); unknown → error (148–152); ladder (154–412); unreachable tail (414–415).         |
| `DotInitialize(pass)`                      | 426–429 | Ignores `pass`. `StructInit()` only (creates `_ROOT_` scope, pasmstruct.c:212–215). Called pasm.c:432. |
| `DotCleanup(pass)`                         | 440–444 | Ignores `pass`. `StructCleanup()` then `MacroCleanup()`. Called pasm.c:442, end of every pass.         |

Neither hook touches labels or equates: labels are destroyed only after all output is written (pasm.c:741–743).

## Per-command reference

Common conventions: the operand-count check is always first; each failing check does
`{ Report(...); return(-1); }`. "Delegates" are documented in `pasmstruct.md` / `pasmmacro.md`.

### `.main NAME` (154–200) — compatibility, pass-1 warning only

- `TermCnt!=2` → `Expected 1 operand` (166).
- Compares the operand against `ps->SourceName` = **basename of the file being read** (pasmpp.c:190, 239), e.g. `foo.p`.
  If the operand starts with `"` that one quote is skipped (169–173). Characters are compared with `toupper` until the
  operand ends or hits `"` (174–187); afterwards the remaining `SourceName` must be empty or start with `.`
  (188–189). The operand must be a prefix of the basename that ends at the extension: `.main foo`, `.main foo.p`,
  `.main "foo.p"`, `.main FOO` pass (oracle m1–m5); `.main foo.c`, `.main foobar`, `.main foo.` warn (oracle m13, m7x,
  and oracle probe `foo.` vs `foo.p`).
- Diagnostics, in order: `.main name '%s' doesn't match '%s'` `REP_WARN1` (181–182; operands printed raw, quotes
  included); `Trailing characters on name` `REP_ERROR` if anything follows the closing quote (195–196);
  `Unbalanced quotes on name` `REP_ERROR` if the opening quote was never closed (197–198).
- No state change, return 0. Example (oracle c2): `c2.p:1: Warning: .main name 'c1' doesn't match 'c2.p'`.

### `.end` (201–211) — no-op

- `TermCnt!=1` → `Expected no operands` (209). Otherwise return 0. No state, no diagnostics.

### `.proc NAME` (212–224) — synthesises a label `.NAME:`

- `TermCnt!=2` → `Expected 1 operand` (221).
- `sprintf(Src, ".%s:", pTerms[1])` (222) and returns its length (223) → dispatcher re-parses it (pasm.c:855) as a
  label line: `ValidateOffset`, `LabelCreate` in pass 1, listing `Label      : .NAME:` in pass 2.
- The name is **not** validated here; `LabelCreate`/`CheckName` do it on the re-parsed line. A user label on the same
  line (`mylabel: .proc x`) yields two labels with the same offset (oracle d3). Works on all cores.
- A name with characters the parser rejects (`.proc a#b`, `.proc a&b`) fails on the re-parse with
  `Syntax error in Cmd/Opcode` at the same `file:line` (pasm.c:901–904; oracle k2, k3).

### `.ret` (225–243) — synthesises `jmp     r30.w0`

- Checks in order: `TermCnt!=1` → `Expected no operands` (236); `Options & OPTION_RETREGSET` →
  `.ret incompatible with .setcallreg, use ret` (238); `Core > CORE_V1` →
  `.ret illegal with specified core version, use ret` (240). All `REP_ERROR`.
- Writes the literal `"jmp     r30.w0"` (241, five spaces) and returns its length (242). The word is
  `0x209e0000`; it ignores `RetRegValue`. **Legal on V0** (only `> CORE_V1` is rejected, oracle f8 on V0).
- Example (oracle d8): listing `0x0008 = 0x209e0000 :     jmp      r30.w0`.

### `.origin EXPR` (244–271)

- Checks in order: `TermCnt!=2` → `Expected 1 operand` (255); `Expression(...)<0` →
  `Error in processing .origin value` (258–259; `Expression` reports its own message first);
  `Core == CORE_V0` → `.origin illegal with specified core version` (261);
  `val<CodeOffset` → `.origin value is less than current offset` (263);
  `CodeOffset>=0` → `Resetting .origin value after use` `REP_WARN1` (264–265). All others `REP_ERROR`.
- Effect: `if (EntryPoint<0) EntryPoint = val` (266–267); `CodeOffset = val` (269). Return 0.
- `val` is an `int` filled through a `uint*` (246, 258); the comparison at 262 is signed (see Fragile C behavior).
- Pass 1 vs 2: an unresolved symbol in `EXPR` is silently 0 in pass 1 (pasmexp.c:294–295) and
  `Not found: '%s'` + the `.origin` error in pass 2 (pasmexp.c:297) — the two passes then end with different
  `CodeOffset`, so pasm adds `Error: Offset changed between pass 1 and pass 2` (pasm.c:455–459, oracle b9).
- Examples (oracle): `.origin 0` → image of 1 word, entry 0; `.origin 9` after one word at 8 → warning; `.origin 8`
  after one word at 8 → error.

### `.entrypoint EXPR` (272–298)

- Checks in order: `TermCnt!=2` → `Expected 1 operand` (283); `Expression(...)<0` →
  `Error in processing .entrypoint value` (286–287); `Core == CORE_V0` →
  `.entrypoint illegal with specified core version` (289–290); `HaveEntry` →
  `Multiple .entrypoint declarations` (292–293). All `REP_ERROR`.
- Effect: `EntryPoint = val; HaveEntry = 1` (295–296). Return 0. No `CodeOffset` change, no warning.
- `HaveEntry` is set **only** here — neither the default origin (pasm.c:1262–1263) nor `.origin` (267) sets it —
  so `.entrypoint` after code is fine (oracle b7) and `.origin 16` after `.entrypoint 8` keeps 8 (oracle b5).
- Same pass-1/pass-2 unresolved-symbol behaviour as `.origin` (oracle b10).

### `.struct NAME` (299–305) → `StructNew`

- `TermCnt!=2` → `Expected 1 operand` (302). Returns the delegate's value (0/-1) unchanged (303).
- Delegate errors (pasmstruct.c:241–247): `Structure can not be nested`, `.struct illegal with specified core version`,
  then `CheckName`/length messages via `StructCreate`.

### `.ends` (306–311) → `StructEnd`

- `TermCnt!=1` → `Expected no operands` (309). Returns the delegate's value (310).
- Delegate errors (pasmstruct.c:261–264): `Structure .struct/.ends mismatch`, `Structure must have at least 1 element`.

### `.u32 NAME` / `.u16 NAME` / `.u8 NAME` (312–329) → `StructAddElement(ps, NAME, 4|2|1)`

- Each requires `TermCnt==2` (`Expected 1 operand`, 315 / 321 / 327). Returns the delegate's value (316 / 322 / 328).
- Delegate diagnostics live in pasmstruct.c:282–302; the only size difference is the third argument.

### `.assign TEMPLATE, Rstart, Rend, INSTANCE` (330–335) → `StructAssign`

- `TermCnt!=5` → `Expected 4 operands` (333). Terms 1–4 are passed positionally (334); return value passed through.
- All further diagnostics are in pasmstruct.c:338–489 (`Cannot assign while defining a structure`,
  `Cannot assign outside of a scope`, `Structure '%s' not defined`, `Range error, parameter 3 should be '%s'`, ...).

### `.setcallreg REG.FIELD` (336–367)

- Checks in order: `TermCnt!=2` → `Expected 1 operand` (341); `Core == CORE_V0` →
  `.setcallreg illegal with specified core version` (343); `Pass==1 && (Options & OPTION_RETREGSET)` →
  `.setcallreg redefinition` (344–345); `CodeOffset>=0` → `Can not use .setcallreg after code generation` (346–347).
  All `REP_ERROR`.
- `GetRegister(ps, 1, pTerms[1], &r, 0, 0)` (348) — `fBitOk=0`, so `.T` fields give
  `Operand 1 use of .T field not allowed here` (pasmop.c:1730) and malformed text gives
  `Operand 1 '%s' invalid register or register mode` (pasmop.c:1777); on failure return −1 with no extra message (349).
- Field filter (351–363): `r.Field` must be `FIELDTYPE_15_0`, `FIELDTYPE_23_8` or `FIELDTYPE_31_16` (i.e. `.w0/.w1/.w2`,
  pru_ins.h:83–85) **and** `r.Value<31` (register r0–r30). Then `RetRegValue = r.Value` (358),
  `RetRegField = r.Field` (359), `Options |= OPTION_RETREGSET` (360), return 0.
- Anything else → `Register field must be r0 to r30 and 16 bits wide` `REP_ERROR` (365), return −1. Bare `r30`
  (`FIELDTYPE_31_0`), `r30.b0`, `r31.w0` all fail (oracle a1, a5, a3); `r0.w2` passes (oracle a4).
- Effect on encoding: `CALL` uses `RetRegValue/RetRegField` as its return-address register and `RET` as its jump
  target (pasmop.c:1149–1151, 1176–1178). Defaults `30` / `FIELDTYPE_15_0` (pasm.h:149–150, set once at pasm.c:420–421).
- Pass note: the redefinition check is pass-1 only (344), and `OPTION_RETREGSET` is never cleared between passes.

### `.enter NAME` (368–373) → `ScopeEnter`; `.leave NAME` (374–379) → `ScopeLeave`; `.using NAME` (380–385) → `ScopeUsing`

- Each requires `TermCnt==2` (`Expected 1 operand`, 371 / 377 / 383); return value passed through (372 / 378 / 384).
- `.enter`: also illegal on V0 (`.enter illegal with specified core version`, pasmstruct.c:157).
- `.leave`: `Scope name undefined`, `Scope is not open` (pasmstruct.c:177–179).
- `.using`: `Scope name undefined`, `Scope is already open` (pasmstruct.c:198–200); sets `pScopeCurrent` (pasmstruct.c:202).

### `.macro NAME` (386–391) → `MacroEnter`

- `TermCnt!=2` → `Expected 1 operand` (389). Return value passed through (390). `MacroEnter` **reads source lines
  itself until `.endm`** (pasmmacro.c:144–200); its own V0 check is `.macro illegal with specified core version`
  (pasmmacro.c:133).

### `.mparam …` / `.endm …` (392–393) — always an error here

- No `TermCnt` check. Reports `REP_ERROR` `"%s can not be used outside of macro"` with `pTerms[0]` **verbatim**, so the
  case the user typed is preserved: `.Endm can not be used outside of macro`, `.MPARAM can not be used outside of macro`
  (oracle d19, d20). Return −1.
- Inside a macro body both are consumed by `MacroEnter` (pasmmacro.c:175–189) and never reach `DotCommand`.

### `.codeword EXPR` (394–412)

- Checks in order: `TermCnt!=2` → `Expected 1 operand` (404); `Expression(...)<0` →
  `Error in processing .codeword value` (407–408). Both `REP_ERROR`.
- On success `GenOp(ps, TermCnt, pTerms, opcode)` (410) and return 0. `GenOp` (pasm.c:1019–1049): `ValidateOffset`
  (1023; may default origin to 8 with a warning, or on V0 emit the legacy `JMP #0x9` word at offset 8 first,
  pasm.c:1264–1282), listing line in pass 2 (1026–1042), then one word into `ProgramImage[CodeOffset++]` (1044–1048).
- `opcode` is `uint`: the value is truncated to 32 bits (`.codeword 0x100000000` → `0x00000000`, oracle d23).
- Listing shows `pTerms[0]` as typed (`%-8s`) followed by the **post-`StructParamProcess`** operands
  (`.CODEWORD -1  // *** ERROR ***` for `0xFFFFFFFF`, oracle d11; `.codeword  4` for `SIZE(x.a)`, oracle g7).
- Pass 1 vs 2: identical except for the listing; unresolved symbols → 0 in pass 1, error in pass 2 (oracle d15, then
  `Offset changed between pass 1 and pass 2`).

### Unreachable tail (414–415)

- `Dot command - Internal Error` `REP_ERROR`, return −1. Every index 0–19 is handled, so this can never execute; port
  it anyway for a total match, or make it a debug assert.

## State affected

Initial values per pass (pasm.c:424–427): `CodeOffset=-1`, `HaveEntry=0`, `EntryPoint=-1`. Before the pass loop
(pasm.c:420–421): `RetRegValue=30`, `RetRegField=FIELDTYPE_15_0` — **not** reset between passes.

| Global                         | Written at           | Read at       | Notes                                                         |
| ------------------------------ | -------------------- | ------------- | ------------------------------------------------------------- |
| `CodeOffset` (int)             | `.origin` (269)      | 262, 264, 346 | Also advanced by `.codeword`→`GenOp` and by `ValidateOffset`. |
| `EntryPoint` (int)             | 267, 295             | 266           | Read at end for the `.dbg` header (pasm.c:572).               |
| `HaveEntry` (int)              | 296                  | 292           | Per pass.                                                     |
| `RetRegValue`, `RetRegField`   | 358–359              | —             | Consumed by `CALL`/`RET` (pasmop.c:1150–1151, 1177–1178).     |
| `Options \|= OPTION_RETREGSET` | 360                  | 237, 344      | Survives across passes (never cleared).                       |
| `Errors`, `Warnings`           | via `Report`         | —             | pasm.c:1081–1096.                                             |
| `ProgramImage[]`               | `.codeword`→`GenOp`  | —             | pasm.c:1044–1048; V0 legacy word pasm.c:1278–1282.            |
| Label list                     | `.proc` via re-parse | —             | Pass 1 only (pasm.c:814–817).                                 |
| Struct / scope / macro tables  | via delegates        | —             | Rebuilt every pass by `DotInitialize`/`DotCleanup`.           |

Not touched by this file: `Core`, `Pass`, `ListingFile`, `CArrayFile`, `sfArray`.

## Diagnostics

Every `Report` call in pasmdot.c. Level `E` = `REP_ERROR`, `W1` = `REP_WARN1` (pass 1 only). All strings verbatim.

| Line | Lvl | Message                                             | Condition                                                                |
| ---- | --- | --------------------------------------------------- | ------------------------------------------------------------------------ |
| 150  | E   | `Unrecognized dot command`                          | `pTerms[0]` matches no table entry                                       |
| 166  | E   | `Expected 1 operand`                                | `.main` with `TermCnt!=2`                                                |
| 181  | W1  | `.main name '%s' doesn't match '%s'`                | operand ≠ basename (prefix compare), args: `pTerms[1]`, `ps->SourceName` |
| 196  | E   | `Trailing characters on name`                       | text after the closing `"` in `.main`                                    |
| 198  | E   | `Unbalanced quotes on name`                         | `.main` operand opened a `"` but never closed it                         |
| 209  | E   | `Expected no operands`                              | `.end` with `TermCnt!=1`                                                 |
| 221  | E   | `Expected 1 operand`                                | `.proc` with `TermCnt!=2`                                                |
| 236  | E   | `Expected no operands`                              | `.ret` with `TermCnt!=1`                                                 |
| 238  | E   | `.ret incompatible with .setcallreg, use ret`       | `Options & OPTION_RETREGSET`                                             |
| 240  | E   | `.ret illegal with specified core version, use ret` | `Core > CORE_V1`                                                         |
| 255  | E   | `Expected 1 operand`                                | `.origin` with `TermCnt!=2`                                              |
| 259  | E   | `Error in processing .origin value`                 | `Expression` returned `<0`                                               |
| 261  | E   | `.origin illegal with specified core version`       | `Core == CORE_V0` (checked **after** the expression)                     |
| 263  | E   | `.origin value is less than current offset`         | `val < CodeOffset` (signed)                                              |
| 265  | W1  | `Resetting .origin value after use`                 | `CodeOffset >= 0`                                                        |
| 283  | E   | `Expected 1 operand`                                | `.entrypoint` with `TermCnt!=2`                                          |
| 287  | E   | `Error in processing .entrypoint value`             | `Expression` returned `<0`                                               |
| 290  | E   | `.entrypoint illegal with specified core version`   | `Core == CORE_V0`                                                        |
| 293  | E   | `Multiple .entrypoint declarations`                 | `HaveEntry` already set this pass                                        |
| 302  | E   | `Expected 1 operand`                                | `.struct` with `TermCnt!=2`                                              |
| 309  | E   | `Expected no operands`                              | `.ends` with `TermCnt!=1`                                                |
| 315  | E   | `Expected 1 operand`                                | `.u32` with `TermCnt!=2`                                                 |
| 321  | E   | `Expected 1 operand`                                | `.u16` with `TermCnt!=2`                                                 |
| 327  | E   | `Expected 1 operand`                                | `.u8` with `TermCnt!=2`                                                  |
| 333  | E   | `Expected 4 operands`                               | `.assign` with `TermCnt!=5`                                              |
| 341  | E   | `Expected 1 operand`                                | `.setcallreg` with `TermCnt!=2`                                          |
| 343  | E   | `.setcallreg illegal with specified core version`   | `Core == CORE_V0`                                                        |
| 345  | E   | `.setcallreg redefinition`                          | `Pass==1 && OPTION_RETREGSET`                                            |
| 347  | E   | `Can not use .setcallreg after code generation`     | `CodeOffset >= 0`                                                        |
| 365  | E   | `Register field must be r0 to r30 and 16 bits wide` | field not `.w0/.w1/.w2` or register number > 30                          |
| 371  | E   | `Expected 1 operand`                                | `.enter` with `TermCnt!=2`                                               |
| 377  | E   | `Expected 1 operand`                                | `.leave` with `TermCnt!=2`                                               |
| 383  | E   | `Expected 1 operand`                                | `.using` with `TermCnt!=2`                                               |
| 389  | E   | `Expected 1 operand`                                | `.macro` with `TermCnt!=2`                                               |
| 393  | E   | `%s can not be used outside of macro`               | `.mparam` / `.endm` reached here; arg `pTerms[0]` as typed               |
| 404  | E   | `Expected 1 operand`                                | `.codeword` with `TermCnt!=2`                                            |
| 408  | E   | `Error in processing .codeword value`               | `Expression` returned `<0`                                               |
| 414  | E   | `Dot command - Internal Error`                      | unreachable                                                              |

`Expression` (pasmexp.c) emits its own message before 259 / 287 / 408, e.g. `Not found: '%s'` (pasmexp.c:297).

## Fragile C behavior

1. **Signed origin.** `val` is `int` (246) written through `(uint*)&val`. `.origin -1` / `.origin 0xFFFFFFFF` gives
   `val=-1`: `-1 < -1` is false, no warning, `EntryPoint` stays −1, and `CodeOffset` is reset to −1 — the next code line
   re-triggers the default origin 8 plus its warning (oracle b13, h2). Every other value with bit 31 set is a negative
   `int` below −1 and fails with `less than current offset` (oracle h1 `0x80000000`, k1 `0x80000001`).
2. **`.main` compare** uses `toupper` on `char` (174–178) — undefined in C for bytes > 127 when `char` is signed. Port as
   ASCII case folding. The loop stops at the first difference, so `.main foo` matches `foo.p` but `.main foo.` does not
   (`cs=='p'` after the operand ended, 188–189). `SourceName` is the basename of the **current** file, so `.main` inside
   an `#include`d file compares against the include's name and warns (oracle f10j).
3. **`.codeword 0xFFFFFFFF` is not an error** — it is emitted as data — but `GenOp` prints `  // *** ERROR ***` in the
   listing because `0xFFFFFFFF` doubles as GenOp's own failure sentinel (pasm.c:1038–1039) (oracle d11).
4. **`MaxSrc` unused.** `.proc` uses `sprintf` without a bound (222). Safe only because `pTerms[1]` is at most
   `TOKEN_MAX_LEN-1` = 127 bytes (pasm.h:65; enforced at pasm.c:964–965 and 979–980) and the buffer is 8192 bytes.
5. **Return 0 vs −1 from delegates.** All delegates return 0/-1 except one path: `StructAddElement` reports
   `Illegal use of reserved word '%s'` and returns **0** (pasmstruct.c:291). The dispatcher treats 0 as "line OK",
   −1 as "line failed"; the difference is only observable in pass 2, where a failed line stops the file
   (pasm.c:780–784).
6. **Expression before core check.** For `.origin`/`.entrypoint` the expression is evaluated (and may report) before the
   V0 check (258–261, 286–290); for `.ret` the `.setcallreg` check precedes the core check (237–240).
7. **Command word is rewritten too.** `StructParamProcess` runs on `pTerms[0]` (pasm.c:838–839). A struct instance named
   like a command suffix (e.g. `end`) turns `.end` into `.R2`, and the line fails with `Unrecognized dot command`
   (oracle g1). `SRC_FLG_DOTCMD1` was computed on the original text, so the line still goes to `DotCommand`.
8. **Dot commands inside `.macro` bodies are silently dropped** (pasmmacro.c:173–199) except `.mparam`/`.macro`/`.endm`;
   `.codeword`, `.origin`, `.ret` there never execute and never warn (oracle f9).
9. **A label is enough to "use" the origin.** Label processing calls `ValidateOffset` (pasm.c:810), so `lbl:` on a
   preceding line makes a following `.setcallreg` fail with `after code generation` (oracle h3) and a following
   `.origin` warn `Resetting .origin value after use`.
10. **Dead code:** line 414–415 is unreachable; `SRC_FLG_DOTCMD2` (pasm.h:96, set at pasm.c:973) is never read by
    anything.
11. **Cross-pass residue:** `Options & OPTION_RETREGSET` and `RetRegValue/Field` persist into pass 2, while
    `CodeOffset`/`EntryPoint`/`HaveEntry` are reset per pass. The redefinition check (344) is pass-1 only, so in pass 2 a
    repeated `.setcallreg` would be silently accepted — but that input always errors in pass 1, and a pass-1 error
    prevents pass 2 from running (pasm.c:422), so the path is never reached.

## Open questions

- `.main` with non-ASCII bytes in the operand or file name: behaviour depends on the C library's `toupper`/`strcasecmp`
  on the build host; not probed. Decide on ASCII-only semantics and record it in the conformance spec.
- Whether a failed line in pass 2 (dispatcher returns 0, pasm.c:848–849 → 780–784) also stops the files up the
  `#include` chain or only the current one: depends on `GetSourceLine` (pasmpp.c), not analysed here.
- `.assign` operand semantics beyond the count (the `*` wildcard for `Rend`, big-endian range arithmetic) are owned by
  `StructAssign`; see `pasmstruct.md`.
