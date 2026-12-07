# Porting notes: pasmmacro.c — macros

Line numbers refer to upstream pasm_source/pasmmacro.c (master). The C source is authoritative; these notes only index it.

Cross-file citations use `file:line`: `pasm.c` (driver, line parser, `Report`), `pasmdot.c` (dot-command dispatch), `pasmpp.c` (preprocessor), `pasm.h`. Anything marked **[oracle]** was confirmed by running `pasm.mac` 0.87.

## Summary

- Exactly three macro directives exist: `.macro Name` (begin), `.mparam p[, q=default]...` (declare parameters, inside the body), `.endm` (end). Table: `pasmdot.c:91-94`, indices `DOTCMD_MACRO=16`, `DOTCMD_MPARAM=17`, `DOTCMD_ENDM=18` (`pasmdot.c:86-88`).
- `.macro` → `DotCommand` (`pasmdot.c:386-390`) → `MacroEnter` (`:125`), which reads the body itself line by line through `GetSourceLine` (`:152`). `.mparam`/`.endm` at file level → `"%s can not be used outside of macro"` (`pasmdot.c:392-393`).
- A macro record stores the post-preprocessor text of every body line, its source line number, the parameter names/defaults, and the list of labels that appear in the body (`:80-96`).
- A macro is invoked by writing its name as the first term of a line (`pasm.c:860-864`). `ProcessMacro` (`:215`) rewrites one stored line at a time — identifier tokens naming a parameter or a body label are replaced by text — and hands the result to the ordinary `ProcessSourceLine` (`:320`).
- Substitution is lexical, whole-token, case-sensitive, and not aware of strings or syntax (`:250-303`). Labels become `_<label>_<macroId>_<expandCount>_` (`:295`).
- No nested definitions, no recursion (direct or indirect). A macro may call _other_ macros (`:227-228`, `:183-184`).
- The macro table lives for one pass: `MacroCleanup` runs after every pass (`pasm.c:441-442` → `pasmdot.c:440-443`), so pass 2 re-reads every definition and reports definition errors a second time.
- Every diagnostic in this file is `REP_ERROR` on stderr. There are no warnings.

## Globals and state

| Item                | Value                 | Lines           | Notes                                                                                        |
| ------------------- | --------------------- | --------------- | -------------------------------------------------------------------------------------------- |
| `MACRO_NAME_LEN`    | `TOKEN_MAX_LEN` = 128 | 72, `pasm.h:65` | name ≤ 127 chars                                                                             |
| `MACRO_MAX_ARGS`    | 8                     | 73              | parameters per macro                                                                         |
| `MACRO_MAX_LINES`   | 128                   | 74              | stored body lines per macro                                                                  |
| `MACRO_LINE_LENGTH` | 256                   | 75              | per stored body line                                                                         |
| `MACRO_MAX_LABELS`  | 32                    | 76              | labels per macro                                                                             |
| `MAX_SOURCE_LINE`   | 256                   | 77              | **local redefinition** — `pasm.c:758` uses 8192 for file lines. Macro code is limited to 256 |
| `MacroId`           | 0                     | 109             | counter for label mangling; reset in `MacroCleanup` (`:352`)                                 |
| `pMacroList`        | 0                     | 110             | singly linked list, newest at head (`:456-458`); `MacroFind` scans head→tail (`:412-416`)    |
| `pMacroCurrent`     | 0                     | 111             | declared, never referenced                                                                   |
| `struct _MACRO`     |                       | 80-96           | heap record, never zeroed (`malloc`, `:442`); every used field is initialised at `:446-453`  |

`MACRO` fields: `pPrev/pNext` (81-82), `Name[128]` (83), `InUse` (84; 1 while being defined or expanded), `Id` (85; `MacroId++` at `:448`), `Arguments` (86), `Required` (87), `Labels` (88), `Expands` (89), `CodeLines` (90), `ArgName[8][128]` (91), `ArgDefault[8][128]` (92), `LableName[32][128]` (93, sic), `Code[128][256]` (94), `LineNumbers[128]` (95), `SourceName[64]` (96). `ArgDefault[i]` is `""` when there is no default (`:539`).

## Function inventory

| Lines   | Function                            | Purpose                                                     | Calls                                                                      | Diagnostics emitted (exact strings)  |
| ------- | ----------------------------------- | ----------------------------------------------------------- | -------------------------------------------------------------------------- | ------------------------------------ |
| 125-201 | `MacroEnter(ps, Name)`              | Define a macro: read body lines until `.endm`. 0 / -1       | `MacroCreate`, `GetSourceLine`, `ParseSourceLine`, `MacroAddArg`, `Report` | D1–D6                                |
| 215-339 | `ProcessMacro(ps, TermCnt, pTerms)` | Expand one invocation. 1 / 0                                | `MacroFind`, `_strncat`, `ProcessSourceLine`, `Report`                     | D7–D11                               |
| 347-353 | `MacroCleanup()`                    | Free all records, `MacroId=0`                               | `MacroDestroy`                                                             | —                                    |
| 361-366 | `CheckMacro(name)`                  | 1 if a macro with this exact name exists                    | `MacroFind`                                                                | —                                    |
| 376-397 | `_strncat(dst, len, src)`           | Bounded append; new length or -1. Caller ignores the result | —                                                                          | —                                    |
| 407-419 | `MacroFind(Name)`                   | List lookup, `strcmp` (case-sensitive, `:413`)              | —                                                                          | —                                    |
| 429-465 | `MacroCreate(ps, Name)`             | Validate name, allocate, init, push front                   | `CheckName`, `Report`                                                      | D12, D13, D14 (+ `CheckName` errors) |
| 475-553 | `MacroAddArg(ps, pm, ArgText)`      | Parse one `.mparam` operand. 0 / -1                         | `Report`                                                                   | D15–D21                              |
| 564-576 | `MacroDestroy(pm)`                  | Unlink and free                                             | —                                                                          | —                                    |

Callers outside this file: `MacroEnter` ← `pasmdot.c:390`; `ProcessMacro` ← `pasm.c:863`; `CheckMacro` ← `pasm.c:837`, `pasm.c:860`, `pasm.c:1236`; `MacroCleanup` ← `pasmdot.c:443`.

## Defining a macro

- Syntax `.macro Name`: exactly 2 terms, else `"Expected 1 operand"` (`pasmdot.c:387-388`). Directive matching is case-insensitive (`stricmp`, `pasmdot.c:145`); the name is **case-sensitive** (`strcmp`, `:413`) **[oracle]**: `m R7` for macro `M` → `Invalid opcode`.
- `-V0` rejects it before anything else: D1 (`:133`).
- `MacroCreate`: `CheckName` (`:433-435`; `pasm.c:1225-1240`) rejects reserved words, existing labels, equates, structs/scopes and existing macros (`"'%s' is already a macro"`, `pasm.c:1236-1237`); then `strlen(Name) >= 128` → D13 (`:438-439`).
- The record is pushed with `InUse=1` **before** the body is read (`:447`, `:456-458`).
- `pm->SourceName` is copied from the defining file (`:142`, `strncpy` of 64 bytes, no explicit terminator).
- Body loop (`:145-200`), per line:
  1. `FatalError || Errors >= 25` → return -1, no message (`:148`); the driver then prints `Aborting...` (`pasm.c:767-768`).
  2. `GetSourceLine(ps, src, 256)` (`:152`). Result 0 (EOF) → D2, return -1 (`:153`). Result <0 → skip (`:154-155`; already reported by the preprocessor).
  3. `ParseSourceLine` fails → skip (`:157-158`; already reported).
  4. Leading label (`SRC_FLG_LABEL`) is recorded in `LableName` (`:161-170`). At 32 labels → D4 **and the label is dropped, but the rest of the line is still processed** (no `continue`, `:163-168`).
  5. If the line has terms and starts with `.` (`SRC_FLG_DOTCMD1`, `:173`): `.mparam` → declare parameters, `continue` (`:175-181`); `.macro` → D5, `continue` (`:183-184`); `.endm` → `InUse=0`, return 0 (`:185-189`). **Every other dot command falls through all three branches and is silently discarded** — the `else` that stores lines is not taken (`:173-199`). `.origin`, `.entrypoint`, `.struct`, unknown `.foo`… inside a body have no effect and no diagnostic **[oracle]** (`.origin 0` in a body: no error, no effect).
  6. Otherwise the line is stored verbatim with `ps->CurrentLine` (`:194-198`). Beyond 128 lines → D6 per line.
- What "verbatim" means: the text as returned by `GetSourceLine` — comments stripped, `#define` equates already expanded (`pasmpp.c:707-713`), leading and trailing whitespace stripped (`pasmpp.c:541-544`, `:622-623`), backslash continuations joined. Blank and comment-only lines are never returned (`pasmpp.c:297-302`, `:636-639`), so they never become body lines. **[oracle]**: source `  BADOP R1` is stored as `BADOP R1`.
- A body line is at most 255 chars: `GetSourceLine` is called with 256, longer lines give `"Line too long"` (`pasmpp.c:616`, `:728`) and are skipped via step 3.
- `.mparam` may appear anywhere in the body (before or after code lines), any number of times; parameters accumulate. Its return value is ignored (`:179-180`).
- Nesting: a nested `.macro` line is reported and skipped, so the inner body's lines land in the **outer** macro; the inner `.endm` closes the outer macro; the outer `.endm` is then seen at file level → `".endm can not be used outside of macro"` (`pasmdot.c:392-393`).
- Duplicate names are impossible: `CheckName` consults the macro list at creation (`pasm.c:1236`), and the record is already in the list.
- Limits: 128 body lines, 32 labels, 8 parameters, 255 chars per body line.

## Macro parameters

- Declared only by `.mparam` inside the body. No operands → D3 (`:176-178`). Operands are the comma-separated terms from `ParseSourceLine` (`pasm.c:943-996`): leading/trailing spaces and tabs trimmed, ≤127 chars, and **a comma can never be part of an operand**.
- Operand grammar (`MacroAddArg`, `:487-545`): `name` or `name=default`, spaces/tabs allowed around `=`.
  - Name: first char `LabelChar(c,1)` (letter or `_`), then `LabelChar(c,0)` (letter, digit, `_`) — `pasm.c:1118-1131`. Terminated by space, tab, `=` or NUL (`:490`).
  - Default: scanned after `=` (`:518-535`); every char must be `LabelChar(c,0)` or `.` (`:528-529`); terminated by space, tab, `=` or NUL (`:524`). A default therefore cannot contain spaces, commas, `#`, `&`, `-`, quotes…; `a=1=2` is a syntax error (D21 at character 4).
  - Empty name or empty default → D21 (`:501-502`, `:533-534`).
- A parameter with `=` is optional; `Arguments` counts all, `Required` those without default (`:535-543`).
- An optional parameter followed by a required one → D20 (`:540-541`); that operand is **not** added (`Arguments`/`Required` unchanged), the remaining operands of the line are still processed. **[oracle]**: `.mparam a, b=5, c` → one error at the `.mparam` line; afterwards `Arguments=2`, `Required=1`, so invocations report `Expected at least 1 arguments on 'M'` / `Expected no more than 2 arguments on 'M'`.
- More than 8 → D15 (`:483-484`). Duplicate name (case-sensitive) → D18 (`:505-511`).
- `"Macro argument name too long"` / `"Macro argument value too long"` (`:494`, `:527`) are unreachable from source: the operand is at most 127 chars, so `i` never reaches 128.
- On any error `Arguments` is not incremented; whatever was written into slot `Arguments` is overwritten by the next operand.

## Invoking a macro

- Recognition: `ProcessSourceLine`, after an optional label, when term 0 is not a dot command: `CheckMacro(pParams[0])` → `ProcessMacro(ps, sl.Terms, pParams)` (`pasm.c:857-865`). A macro name in any other position is an ordinary term. Struct parameter processing is skipped for macro lines (`pasm.c:837-840`).
- Arguments = the remaining terms as tokenized by `ParseSourceLine`: comma-delimited, outer whitespace trimmed, inner text verbatim, first char must be a label char or one of `. #-("&*` (`pasm.c:956-958`). No quote processing — `"` is just an allowed character. Inherited quirk: if the **first** argument starts with `.`, it also ends at whitespace (`pasm.c:960-974`), so `M .x R1` passes two arguments.
- Count checks, in this order, each aborts the invocation (`:230-234`):
  - `Required >= TermCnt` → D8. `TermCnt` includes the macro name, so `M` alone with one required parameter fails.
  - `Arguments < TermCnt-1` → D9.
  - `MAX_TOKENS` 12 (`pasm.h:93`) caps arguments at 11; beyond, `ParseSourceLine` reports `"Too many parameters on line"` (`pasm.c:949-950`) before the macro is even consulted.
- On success `Expands++` and `InUse=1` (`:237-238`). `InUse` is cleared on every exit (`:265`, `:309`, `:332`, `:337`).
- Recursion: `InUse` on entry → D7 (`:227-228`). This catches direct recursion and indirect recursion (A→B→A), because the nested invocation runs inside the outer `ProcessMacro`. Calling a different macro is allowed (`ProcessSourceLine` → `ProcessMacro` re-entrantly, `:320`); there is **no depth limit and no depth diagnostic**. The callee must already be defined (textually earlier), otherwise the name is treated as an opcode.
- A failing expanded line aborts the whole invocation (`:320-334`): the remaining body lines are not expanded. The 0 propagates to the caller's `ProcessSourceLine`; a nested caller then fails too, cascading one `(While expanding …)` error per macro level. In pass 1 the driver continues with the next source line, in pass 2 it stops reading the file (`pasm.c:780-784`).
- Diagnostic attribution for expanded lines:
  - The expanded line is processed with the **invocation site's** `ps` (`:320`). Every error the assembler raises for it (invalid opcode, bad register, undefined label…) is therefore reported at `invocation_file:invocation_line`.
  - `ProcessMacro` then adds one error of its own, D10, naming the body line's original number and the expanded text. When the macro is defined in the same file it is reported with `ps` (`:331`), i.e. also at the invocation line. When it is defined in another file, only this message carries the defining `file:line` (`:322-328`).
  - **[oracle]** `p1.p:12: Error: Invalid opcode` then `p1.p:12: Error: (While expanding line 5 in macro 'FOO': ``BADOP R1'')` for a body error; the same pair again for the second invocation at line 13.
  - **[oracle]** nested macros, invocation at line 12: `Error: (While expanding line 2 in macro 'B': ``NOP'')` then `Error: (While expanding line 5 in macro 'A': ``B'')`, both `p2.p:12`, innermost first.

## Expansion output

- One line at a time: build a new string (`:242-316`), and if non-empty (`:318`) call `ProcessSourceLine(ps, strlen(src), src, 256)` (`:320`). The rest of the assembler cannot tell an expanded line from a file line, except `MaxLen` is 256 rather than 8192 (passed on to `DotCommand`, `pasm.c:847`) and `ps->CurrentLine` is the invocation's.
- Rewriting scanner (`:248-313`), byte by byte:
  1. A name starts on `LabelChar(c,1)` (`:251-256`) and continues over `LabelChar(c,0)` (`:259-267`); those bytes are buffered, not yet emitted.
  2. When any other byte ends the name (including the terminating NUL), the finished name is looked up: equals a parameter name (`strcmp`, case-sensitive, `:274-276`) → emit `pTerms[i+1]`, or `ArgDefault[i]` if that argument was not supplied (`:278-283`); else equals a stored label (`:288-291`) → emit `_<label>_<Id>_<Expands>_` (`:295`); else emit the name unchanged (`:302`).
  3. The terminating byte is then appended (`:311-312`).
- Consequences — substitution is purely lexical over the whole line:
  - no string awareness: `"b"` → `"<arg>"` **[oracle]**;
  - no syntax awareness: `R1.b` → `R1.<arg>` **[oracle]**: body `ADD R1.b, b, "b"` with `b=R7` expands to `ADD R1.R7, R7, "R7"`;
  - a name embedded after non-label chars is still found: `1b` → `1<arg>` **[oracle]**;
  - digits extend a name, so `b1` is not `b`; case matters, `B` is not `b` **[oracle]**;
  - argument text is inserted as-is and is **not** rescanned (no nested substitution, no equate expansion — equates were resolved before storage).
- Labels are unique per macro and per invocation. **[oracle]** `-z` trace for two invocations of macro 0: `'_loop_0_1_' = 00000`, `'_loop_0_2_' = 00003`. They are created by the normal path in pass 1 (`pasm.c:805-815`); mangled names must stay ≤127 chars or `"Label too long"` (`pasm.c:1145-1146`) is reported at the invocation line.
- A body line that is only a label (`x:`) is stored and expands to `_x_<id>_<n>_:`.
- A name longer than 127 bytes in a body line → D11 (`:264-265`).
- Expanded line reaching 255 chars → D12 (`:308-309`); see Fragile C behavior.
- Comments never reach expansion (stripped before storage). Dot commands never reach expansion (dropped at definition). Only instructions, labels, and whatever `ProcessSourceLine` accepts can be emitted.

## Built-in / special symbols

There are **none**. In particular there is no `\@`, no `exitm` / `.mexit` / `.mexit`, no `.mset`, `.mend`, `.irp`, `.rept`, `.loop`, no argument-count symbol, no variadic `...` parameter, no alternate/`EXITM`-style early termination, no local-scope directive. The only "magic" is the label mangling at `:295`, and it applies **only** to labels that appear as a syntactic label (`name:`) on some body line at definition time (`:161-170`). A name used as an operand but never defined with `:` inside the body is left untouched and refers to the enclosing scope.

## Interaction with passes

- `MacroCleanup` runs after every pass (`pasm.c:441-442` → `pasmdot.c:440-443`): all records are freed and `MacroId` reset (`:347-352`). Pass 2 therefore re-executes every `.macro`/`.mparam`.
- `Id`s are reassigned in definition order and are the same in both passes, so mangled label names computed in pass 1 and pass 2 agree. `Expands` restarts at 1 in pass 2.
- Every definition-time error (D1–D6, D12–D21) is printed once in pass 1 and, if pass 2 runs, once more in pass 2 — hence equal per-pass counts. Pass 2 does not run when pass 1 had errors (`while( !Errors && Pass<2 )`, `pasm.c:423`).
- `ps->CurrentLine` counts physical lines and is bumped by `ReadCharacter` (`pasmpp.c:514-516`); it is never changed while a macro expands, so every diagnostic and every listing/`.dbg` entry for expanded code carries the invocation line (`pm->LineNumbers`, `:95`, is used only for D10).
- `InUse` is within-pass state only. A definition aborted by D1/D2 or by the 25-error bail-out (`:133`, `:153`, `:148`) leaves the record in the list with `InUse=1`, so the half-defined macro cannot be invoked; it is discarded at end of pass.
- Code from expansions goes through the ordinary path: labels are created in pass 1, code is emitted in pass 2, and `.dbg`/listing records carry the invocation's `FileIndex`/`CurrentLine` (`pasm.c:1026-1046`), never the body's.
- `-z` (`OPTION_DEBUG`, `pasm.h:124`): two `printf` traces to stdout, pass 1 only — `"%s(%5d) : DOTCMD : Macro '%s' declared\n"` (`:460-462`) and `"%s(%5d) : DOTCMD : Macro Parameter '%s' declared\n"` (`:479-481`). The latter is printed **before** validation, so it also appears for an operand that then fails. **[oracle]** format: `p1.p(    1) : DOTCMD : Macro 'FOO' declared`.

## Diagnostics

All calls are `Report(ps, REP_ERROR, …)`: stderr, prefix `"%s:%d: "` with `ps->SourceName`/`ps->CurrentLine`, then `"Error: "`, `Errors++` (`pasm.c:1078-1091`); printed in both passes (`pasm.c:1061-1064`).

| #   | Line      | Exact format string                                         | Level | Condition                                                                                               |
| --- | --------- | ----------------------------------------------------------- | ----- | ------------------------------------------------------------------------------------------------------- |
| D1  | 133       | `".macro illegal with specified core version"`              | error | `.macro` with `-V0` (`Core == CORE_V0`)                                                                 |
| D2  | 153       | `"Missing .endm on macro"`                                  | error | EOF while reading a body                                                                                |
| D3  | 178       | `"Expected at least 1 parameter on .mparam"`                | error | `.mparam` with no operands                                                                              |
| D4  | 164       | `"Macro contains too many labels"`                          | error | 33rd+ label in a body; per label                                                                        |
| D5  | 184       | `"Macro definitions may not be nested"`                     | error | `.macro` inside a body                                                                                  |
| D6  | 195       | `"Macro line count exceeded"`                               | error | 129th+ stored line; per line                                                                            |
| D7  | 228       | `"Illegal recursive use of macro '%s'"`                     | error | `InUse` on entry; `%s` = term 0 as written                                                              |
| D8  | 231       | `"Expected at least %d arguments on '%s'"`                  | error | `Required >= TermCnt`; `%d` = `Required`                                                                |
| D9  | 234       | `"Expected no more than %d arguments on '%s'"`              | error | `Arguments < TermCnt-1`; `%d` = `Arguments`                                                             |
| D10 | 328 / 331 | `"(While expanding line %d in macro '%s': ``%s'')"`         | error | `ProcessSourceLine` failed for an expanded line; `%d` = body line no., `%s` = macro name, expanded text |
| D11 | 265       | `"Term too long in macro assembly text"`                    | error | a name in a body line reaches 128 bytes                                                                 |
| D12 | 309       | `"Macro expansion too long"`                                | error | expanded line reaches 255 chars                                                                         |
| D13 | 439       | `"Macro name too long"`                                     | error | `strlen(Name) >= 128`                                                                                   |
| D14 | 444       | `"Memory allocation failed"`                                | error | `malloc` failure                                                                                        |
| D15 | 484       | `"Too many macro arguments"`                                | error | 9th parameter                                                                                           |
| D16 | 494       | `"Macro argument name too long"`                            | error | unreachable from source                                                                                 |
| D17 | 497       | `"Illegal character in macro argument name"`                | error | name char not `LabelChar`                                                                               |
| D18 | 509       | `"Duplicate macro argument name '%s'"`                      | error | name equals an earlier parameter; `%s` = the earlier name                                               |
| D19 | 527       | `"Macro argument value too long"`                           | error | unreachable from source                                                                                 |
| D20 | 541       | `"Optional macro arguments must be listed last"`            | error | required operand after an optional one                                                                  |
| D21 | 549       | `"Syntax error in macro argument '%s' around character %d"` | error | empty name/default, bad default char, or trailing text; `%s` = full operand, `%d` = `sidx+1` (1-based)  |

Indirect, from `CheckName` (`pasm.c:1225-1240`, all `REP_ERROR`, at the `.macro` line): `"Illegal use of reserved word '%s'"`, `"'%s' is already a label"`, `"'%s' is already an equate"`, `"'%s' is already a structure or scope"`, `"'%s' is already a macro"`. From the dispatcher (`pasmdot.c`): `"Expected 1 operand"` (388-389), `"%s can not be used outside of macro"` (392-393).

Check order in `ProcessMacro`: D7 → D8 → D9 (`:227-234`); then per body line D11 → D12, then D10. `MacroAddArg` order: D15 → D16/D17 → empty → D18 → D19/bad char/empty → D20 → D21 (`:483-550`).

## Fragile C behavior

- **`temp_ps` is uninitialized** (`:325-327`): a stack `SOURCEFILE` where only `SourceName` and `CurrentLine` are set. Works only because `Report` reads nothing else (`pasm.c:1078-1079`). In Rust build a `Diagnostic` location directly.
- **`SourceName` is a `char[64]` filled with `strncpy`** (`:96`, `:142`, `:326`): a source path of 64+ chars is not NUL-terminated and `strcmp`/`fprintf` read into the following struct members. Undefined in C; not reproducible. Rust: keep the full name.
- **Expansion length check uses `==`, not `>=`** (`:308`). `_strncat` (`:376-397`) appends argument/default/label text in one go, clamps at index 255, and in the clamping branch writes `dst[len]` — one byte past the 256-byte buffer (`dst` is `src[MAX_SOURCE_LINE]`, `:243`). Only reachable when a substitution pushes an already long line past 255. Rust: treat "would exceed 255" as D12 and stop; flag as unverifiable.
- **`labeltext[TOKEN_MAX_LEN+32]`** (`:289`) is sized for the worst case `_` + 127 + `_` + two `int`s + `_` + NUL; fine in C, no bound needed in Rust.
- **`char c` is signed** on all three target platforms (`:243`); bytes ≥ 0x80 become negative and simply fail `LabelChar`, i.e. pass through as non-name bytes. Iterate over bytes, not `char`s, in Rust.
- **`_strncat` truncation is silent**: when the default/argument text does not fit, the line is cut at 255 chars and no error is raised by `_strncat`; D12 fires only if `strlen(src)` happens to be exactly 255 at the next check.
- **Return value of `MacroAddArg` ignored** (`:179-180`): one bad operand does not stop the rest of the `.mparam` line.
- **Nested expansions multiply the size pressure**: a macro body line is ≤255 chars (`:194-198`), an argument is ≤127 chars (`pasm.c:964-965`), and each may contain several parameters, so D12 is reachable with ordinary-length source; the Rust port must count bytes of the _expanded_ line, not of the stored one.
- **Error paths leave partial state**: D20 sets `ArgDefault[Arguments]=""` before failing (`:539-541`); name errors leave a partial `ArgName[Arguments]`. Harmless because `Arguments` is not incremented.
- `pMacroList` is LIFO and `MacroFind` returns the first match (`:412-416`); irrelevant while `CheckName` prevents duplicates, but keep insertion order for `Id` assignment.
- `MAX_SOURCE_LINE` means 8192 in `pasm.c:758` and 256 here (`:77`): macro code is parsed with the small limit (`:320`).

## Open questions

- Source paths ≥ 64 characters in D10's cross-file branch (`:326`): does the oracle's `strncpy` run on into `InUse`/`Id` and print garbage, or stop at a zero byte? Needs a probe with a long include path; decide whether Rust truncates to 63 or keeps the full name.
- D12's overflow path: construct a body line whose single substitution pushes it past 255 chars and record what the oracle actually prints (garbage tail vs. error) — only if such a case is ever worth encoding; the golden corpus should not contain one.
- Whether any upstream example uses a dot command inside a macro body (silently dropped, `:173-199`) — the drop must be replicated exactly, including for `.codeword`.
- Body lines containing a body label as an operand of a `.struct`-style parameter: struct processing is skipped for macro lines (`pasm.c:837-840`) but runs for the expanded line, since the expanded line goes through `ProcessSourceLine` again — confirm with a struct-using example.
