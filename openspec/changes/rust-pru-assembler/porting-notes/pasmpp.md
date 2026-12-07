# Porting notes: pasmpp.c — preprocessor

Line numbers refer to upstream pasm_source/pasmpp.c (master). The C source is authoritative; these notes only index it.

Claims marked **[verified]** were reproduced against a `pasm.mac` 0.87 built from the pristine sources
(`gcc -D_UNIX_` on macOS arm64); everything else follows from the code. `path_utils.c` is cited as `pu:<line>`,
`pasm.c` as `pasm.c:<line>`.

## Summary

`pasmpp.c` is everything between the files on disk and the line parser in `pasm.c`:

- Opening/closing source files and the source-file registry (`sfArray`) that feeds the `.dbg` file table and the `-L` listing.
- A character-level reader that drops CR, counts lines, and assembles _logical_ lines by discarding blank and
  comment-only lines, stripping `;` `//` `/* */` comments, and joining backslash continuations.
- A hand-rolled `#` directive processor. The complete set is `#ifdef #ifndef #else #endif #error #warn #note #include #define #undef`.
- Textual equate substitution (`ParseSource`) on each surviving line.

It runs **twice** (pasm.c:425–441): before each pass `main` re-creates the `-D` equates with `EquateCreate`, after each
pass it calls `ppCleanup()`, which resets `ccDepth` and destroys every equate. Nothing preprocessor-side survives from
pass 1 into pass 2. Pass 2 only runs when pass 1 had zero errors (`while(!Errors && Pass<2)`).

## Globals and state

| Line         | Symbol                                         | Type / init                  | Meaning                                                                                                                                      |
| ------------ | ---------------------------------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| 79–86        | `EQUATE` (local typedef)                       | struct                       | `pPrev`, `pNext`, `Busy`, `name[128]`, `data_len`, `data*`. `data` starts at 256 bytes.                                                      |
| 126          | `OpenFiles`                                    | `int = 0`                    | Number of currently open files (250, 269). Never reset between passes.                                                                       |
| 127          | `pEqList`                                      | `EQUATE * = 0`               | Doubly linked list of equates; new records go at the head.                                                                                   |
| 129–130      | `sfArray[64]`, `sfIndex`                       | `SOURCEFILE`, `unsigned = 0` | Registry of every distinct (dir, name) source file ever opened. `sfIndex` only grows.                                                        |
| 132–135      | `CC_MAX_DEPTH 8`, `ccDepth`, `ccStateFlags[8]` | `uint`                       | Conditional stack, shared by all files. `CCSTATEFLG_TRUE = 1`, `CCSTATEFLG_ELSE = 2`.                                                        |
| pasm.h:79–90 | `SOURCEFILE`                                   | struct                       | `pParent`, `FilePtr`, `InUse`, `FileIndex`, `CurrentLine`, `CurrentColumn`, `ccDepthIn`, `LastChar`, `SourceName[64]`, `SourceBaseDir[256]`. |

## Function inventory

| Lines     | Function                                              | Purpose                                                                                                          | Calls                                                                                                                       | Diagnostics emitted (exact strings)                                                                                                                                                                                                                                                                     |
| --------- | ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 153–258   | `InitSourceFile(pParent, filename, use_include_path)` | Depth cap, `-I` lookup, split dir/name, reuse or allocate an `sfArray` slot, `fopen(filename,"rb")`              | `get_absolute`, `get_dirname`, `get_basename`                                                                               | FATAL `Too many open files`, `Could not find '%s' in include paths`, `Absolute pathname too long in [include-dirs]/'%s'`, `Dirname too long in '%s'`, `base filename too long in '%s'`, `Max source files exceeded`, `Can't open source file '%s'`; WARN1 `%d open files - possible #include recursion` |
| 267–272   | `CloseSourceFile(ps)`                                 | `OpenFiles--`, `InUse=0`, `fclose`                                                                               | —                                                                                                                           | —                                                                                                                                                                                                                                                                                                       |
| 289–409   | `GetSourceLine(ps, Dst, MaxLen)`                      | Next logical line: `#` directives, conditional skipping, equate expansion. Returns length, 0 on EOF, −1 on error | `GetTextLine`, `IfDefProcess`, `ElseProcess`, `EndifProcess`, `LoadInclude`, `EquateProcess`, `UndefProcess`, `ParseSource` | ERROR `#endif mismatch in file`, `Expected {a-z} after #`, `Unknown # directive`; `%s` for `#error` (ERROR), `#warn` (WARN1), `#note` (INFO)                                                                                                                                                            |
| 420–425   | `ppCleanup()`                                         | `ccDepth=0`, destroy all equates                                                                                 | `EquateDestroy`                                                                                                             | —                                                                                                                                                                                                                                                                                                       |
| 435–473   | `EquateCreate(ps, Name, Value)`                       | Create an equate. Only caller is `main` for `-D` (pasm.c:431)                                                    | `CheckName`                                                                                                                 | ERROR `Equate name '%s' too long`, `Equate data '%s' too long`, `Memory allocation failed`                                                                                                                                                                                                              |
| 481–486   | `CheckEquate(name)`                                   | 1 if the name is an equate                                                                                       | `EquateFind`                                                                                                                | —                                                                                                                                                                                                                                                                                                       |
| 502–527   | `ReadCharacter(ps)`                                   | `fread` one byte, drop `\r`, track line and column                                                               | —                                                                                                                           | —                                                                                                                                                                                                                                                                                                       |
| 534–643   | `GetTextLine(ps, Dst, MaxLen, pLength, pEOF)`         | Build one logical line: skip blanks, strip comments, join continuations, trim                                    | `ReadCharacter`                                                                                                             | ERROR `Line too long`, `Open Quotes`                                                                                                                                                                                                                                                                    |
| 657–765   | `ParseSource(ps, Src, Dst, pIdx, MaxLen)`             | Copy `Src` to `Dst` at `*pIdx`, substituting equates recursively                                                 | `LabelChar`, `EquateFind`, itself                                                                                           | ERROR `Line too long` (728, 758), `Non-terminated string`                                                                                                                                                                                                                                               |
| 773–854   | `LoadInclude(ps, Src)`                                | Parse the file name, open, recursively assemble the file                                                         | `InitSourceFile`, `ProcessSourceFile`, `CloseSourceFile`                                                                    | ERROR `Expected " or < after #include`, `Bad filename in #include`, `Filename too long in #include`, `Expected EOL after '%s'`, `Null filename in #include`                                                                                                                                             |
| 863–957   | `EquateProcess(ps, Src)`                              | `#define`                                                                                                        | `CheckName`, `EquateFind`, `EquateDestroy`                                                                                  | ERROR `Memory allocation failed`, `Illegal label`, `Illegal #define`, `Label too long`; WARN1 `Redefinition of equate '%s'` (unreachable)                                                                                                                                                               |
| 962–1008  | `UndefProcess(ps, Src)`                               | `#undef`                                                                                                         | `EquateFind`, `EquateDestroy`                                                                                               | ERROR `Illegal label`, `Unexpected additional characters on line`, `Illegal name`, `Label too long`; WARN1 `Undef attempt on undfined '%s'`                                                                                                                                                             |
| 1018–1031 | `EquateFind(name)`                                    | Linear, case-**sensitive** `strcmp` search from the list head                                                    | —                                                                                                                           | —                                                                                                                                                                                                                                                                                                       |
| 1040–1054 | `EquateDestroy(peq)`                                  | Unlink and free                                                                                                  | `freeEQUATE`                                                                                                                | —                                                                                                                                                                                                                                                                                                       |
| 1061–1137 | `IfDefProcess(ps, Src, fTrue)`                        | `#ifdef` (`fTrue=1`) and `#ifndef` (`fTrue=0`)                                                                   | `EquateFind`                                                                                                                | ERROR `Conditional nesting limit exceeded`, `Illegal label`, `Unexpected additional characters on line`, `Illegal name`, `Label too long`                                                                                                                                                               |
| 1143–1175 | `ElseProcess(ps, Src)`                                | `#else`                                                                                                          | —                                                                                                                           | ERROR `Unexpected additional characters on line`, `Multiple #else or use without corresponding #if`                                                                                                                                                                                                     |
| 1180–1197 | `EndifProcess(ps, Src)`                               | `#endif`                                                                                                         | —                                                                                                                           | ERROR `Unexpected additional characters on line`, `#endif without corresponding #if`                                                                                                                                                                                                                    |

Helpers `allocEQUATE` (89), `freeEQUATE` (98), `reallocEQUATE` (104, grow-only) have no diagnostics.

## Source file model

**Registry.** `InitSourceFile` splits `filename` with `get_dirname` into `SourceBaseDir` and `get_basename` into `SourceName`,
then scans `sfArray[0..sfIndex)` for a slot with `!InUse` and both strings equal (205–212). A match is reused; otherwise
the next slot is allocated. `sfIndex==64` → FATAL `Max source files exceeded` (216). Each (re)open `memset`s the slot (224),
so `CurrentLine=1`, `LastChar=0`, `FileIndex=i` (232–236), `ccDepthIn=ccDepth` (235).

- `FileIndex` is the slot number. It is what `CODEGEN.FileIndex` and the `.dbg` file table refer to. Slots are reused by name
  and both passes visit files in the same order, so indices are stable across passes.
- `SourceBaseDir` is **not normalized**; no `.` or `..` collapsing. `pasm n/m.p` gives dir `n`; a nested `#include "s/a.p"`
  gives `n/s`; `#include "../n2/b.p"` inside that gives `n/s/../n2` **[verified]**. These strings are written verbatim into
  the `.dbg` file table (pasm.c:615–624: bare `SourceName` when the dir is `.` or `./.` or the joined path is too long,
  otherwise `dir + "/" + name`) and into the `-L` listing header (pasm.c:665–668).
- A file that includes itself never matches its own slot (it is still `InUse`), so each recursion level takes a new slot.

**Opening.** `fopen(filename,"rb")` (243). Binary mode, so no newline translation; `\r` is dropped in `ReadCharacter`
(516). Failure → FATAL `Can't open source file '%s'` with the **constructed** path (for example `./x.p`).

**Bounds.** All of these are reported against `pParent`, the file containing the `#include`. `pParent` is 0 for the main file.

| Condition                                           | Line   | Result                                                                                                                              |
| --------------------------------------------------- | ------ | ----------------------------------------------------------------------------------------------------------------------------------- |
| `OpenFiles==15` on entry (16th nested open)         | 162    | FATAL `Too many open files`                                                                                                         |
| `OpenFiles>10` after the increment (opens 11 to 15) | 251    | WARN1 `%d open files - possible #include recursion`, so `11 open files - possible #include recursion` up to `15 …` **[verified]**   |
| `sfIndex==64` (65th distinct file)                  | 216    | FATAL `Max source files exceeded` **[verified]**                                                                                    |
| `strlen(filename) >= 256`                           | pu:128 | FATAL `Dirname too long in '%s'`                                                                                                    |
| `strlen(basename) >= 64`                            | pu:170 | FATAL `base filename too long in '%s'`. A 200-character include name gives this, not `Filename too long in #include` **[verified]** |

A FATAL sets `FatalError`. `LoadInclude` returns 0, `GetSourceLine` returns −1, and `ProcessSourceFile` prints `Aborting...`
to stderr on its next iteration (pasm.c:766).

**Line counting** (`ReadCharacter`, 502–527). `CurrentLine` starts at 1 and is incremented **lazily, on the first character
read after a `\n`** (519–523). `\r` is discarded before that check, so CRLF files count correctly. A failed `fread` returns −1
without bumping.

- `CurrentLine` is the **last physical line** that contributed to the logical line. A statement continued over lines 3–5
  is reported as `:5` by preprocessor errors, downstream errors, the listing and the `.dbg` **[verified]**.
- A block comment spanning lines behaves the same way: `x /* c⏎c⏎c */ y` is reported at the line of the `*/` **[verified]**.
- At EOF, `CurrentLine` is the file's last line number, and `#endif mismatch in file` is reported there.
- The diagnostic prefix is `SourceName:CurrentLine` (pasm.c:1085). The base directory is never printed.
- `CurrentColumn` is maintained but unused.

## Line processing pipeline

`ProcessSourceFile` (pasm.c:759) loops `GetSourceLine(ps, src, 8192)`. A −1 return `continue`s: the line is dropped and
assembly goes on. 0 is EOF. `ProcessSourceLine` only sees non-empty results.

Each `GetSourceLine` call:

1. **`GetTextLine`** (534) builds the raw logical line `Src`, or reports EOF. Leading spaces, tabs and newlines are skipped
   (547–550), which is how blank lines and comment-only lines disappear. The `do…while(!len && !eof)` at 297–301 skips
   everything that is still empty afterwards.
2. **`#` dispatch** (314–394), only when `Src[0]=='#'`. Leading whitespace is already gone, so `  #define` works.
3. **Conditional skip** for non-directive lines (400–402).
4. **`ParseSource`** (405) copies `Src` to `Dst` with equates substituted. On failure it returns 0, which the caller treats
   as **EOF**: `Line too long` and `Non-terminated string` silently end the file at that line.
5. The length is returned and `Dst` is NUL-terminated (408).

**No case folding and no whitespace normalization happen here.** Internal runs of spaces and tabs are preserved; only
the leading and trailing whitespace of the line is trimmed (547–550, 636–637).

**Labels are not handled here.** `pasmpp.c` has no notion of a `:` label; `LabelChar` is only an identifier-character
predicate. A label whose whole name equals an equate name _is_ expanded: `#define A 1` then `A:` becomes `1:` and fails
with `Syntax error in Cmd/Opcode` **[verified]**. `FOO:` with `#define F 1` is untouched.

**`MaxLen` comes from the caller.** 8192 from `ProcessSourceFile`, but `MacroEnter` (pasmmacro.c:151) passes its own
`MAX_SOURCE_LINE` = **256**, so inside a `.macro` body the limit is 255 characters. `#` directives are still executed while a
macro body is read: `#define`, `#error` and `#include` run once at definition time, and a `.endm` inside a false
conditional is skipped **[verified]**.

## Comments

| Form                | Lines   | Behavior                                                                                                                                                                                                                                                                             |
| ------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `;` to end of line  | 559–565 | Ignored inside `"…"`. Reads through the `\n`.                                                                                                                                                                                                                                        |
| `//` to end of line | 559–565 | Needs the previous char `/` (`commentFlag`) and the current `/`. The already stored first `/` is removed with `idx--`. Ignored inside `"…"`.                                                                                                                                         |
| `/* … */`           | 566–581 | Previous `/` and current `*`. Removes the stored `/`, reads until `*` followed by `/`. The character after `*/` becomes the next input char (`continue`). May span lines. Tokens are joined across it: `#def/*x*/ine A 1` is a valid `#define` **[verified]**. Ignored inside `"…"`. |

Quote tracking (562–565): every `"` toggles `quoteFlag`. While it is set, `commentFlag` is forced to 0, which protects
`;`, `//` and `/*` inside strings. There is **no escape character**; `\"` protects nothing. Block comments do not nest.

| Case                           | Diagnostic                                                                                                   |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------ |
| Line ends with `quoteFlag` set | ERROR `Open Quotes` (629). The line is still returned and also yields `Non-terminated string` **[verified]** |

## Line continuation

A `\` is stored like any other character (613) and sets `continueFlag` (620–623). When the next char is `\n` (582–589),
the stored `\` is dropped, the `\n` is consumed, the next character is read, and the same logical line continues.

- The `\` must be the last character before the newline. `ldi r0, 1 \` ⏎ ` + 2` gives `ldi r0, 1  + 2` **[verified]**.
- Leading whitespace of the continued line is **kept**: `1 +` ⏎ `   2` gives `1 +    2` **[verified]**.
- A `\` inside a `//` or `;` comment does not continue, because the comment reader eats through the `\n` first **[verified]**.
- Continuation applies to `#` directive lines too: `#define A 1 + \` ⏎ `   2` defines `A = 1 +    2` **[verified]**.
- Diagnostics for a joined line report the last physical line **[verified]**.
- **There is no diagnostic for an unterminated continuation.** A `\` as the last byte of the file is just the last
  character of the last line **[verified]**.
- A `\` not followed by a newline is kept literally.

## '#' commands

A directive line has `Src[0]=='#'`. The next char must be a letter (316–318). The command word runs to the first space,
tab or NUL, at most 127 characters (319–330), and is matched **case-insensitively** (`stricmp`, ASCII). The argument text
`Src+idx` starts right after that single delimiter; if the word ended at NUL, `idx` is stepped back onto the terminator
(332–333).

Dispatch order (334–394):

1. `ifdef`, `ifndef`, `else`, `endif` are **always** processed, even inside a false conditional.
2. If the innermost conditional is false, every other directive is skipped (359–360), **including unknown ones**.
   `#if`, `#elif`, `#foo` inside `#ifdef UNDEFINED` produce no error **[verified]**.
3. `error`, `warn`, `note`, `include`, `define`, `undef`.
4. Anything else → ERROR `Unknown # directive`, return −1 **[verified]**.

**Commands that do NOT exist**: `#if`, `#elif`, `#warning`, `#pragma`, `#line`, `#include_next`. The warning directive is
`#warn`; the informational one is `#note`. There is no expression evaluation anywhere in the preprocessor.

| Command    | Syntax accepted                         | Notes                                 |
| ---------- | --------------------------------------- | ------------------------------------- |
| `#include` | `#include "name"` or `#include <name>`  | See [Includes](#includes).            |
| `#define`  | `#define name` or `#define name value…` | See [Equate](#equates-define).        |
| `#undef`   | `#undef name`                           | Name only, terminated by end of line. |
| `#ifdef`   | `#ifdef name`                           | Name only, terminated by end of line. |
| `#ifndef`  | `#ifndef name`                          | Same, result inverted.                |
| `#else`    | `#else`                                 | Nothing may follow.                   |
| `#endif`   | `#endif`                                | Nothing may follow.                   |
| `#error`   | `#error text…`                          | The remainder is the message.         |
| `#warn`    | `#warn text…`                           | The remainder is the message.         |
| `#note`    | `#note text…`                           | The remainder is the message.         |

**Name grammar** shared by `#undef`, `#ifdef`, `#ifndef` (978–993, 1091–1106): optional spaces/tabs, then a letter or `_`
(`LabelChar(c,1)`), then letters, digits or `_` (`LabelChar(c,0)`). The name ends at NUL. Checks run in this order for each
character after the first:

| Case                              | Diagnostic                                       | Return |
| --------------------------------- | ------------------------------------------------ | ------ |
| First char is not a letter or `_` | ERROR `Illegal label`                            | 0      |
| Space or tab before end of line   | ERROR `Unexpected additional characters on line` | 0      |
| Other non-identifier character    | ERROR `Illegal name`                             | 0      |
| Name reaches 128 characters       | ERROR `Label too long`                           | 0      |

Trailing whitespace is already trimmed, so `#undef A` followed by spaces is fine. `#undef A x` and `#ifdef FOO bar`
error **[verified]**.

**`#error`, `#warn`, `#note`** (362–375): the message is `Src+idx` with no parsing. `Report(ps,REP_ERROR,"%s",Src+idx)`
at 364, `REP_WARN1` at 369, `REP_INFO` at 374. `#error` with no text prints `Error: ` with an empty message
**[verified]**. `#error  two spaces` keeps the second space **[verified]**. `#note` goes to **stdout**, after a possible
reordering relative to stderr **[verified]**.

### Per-command details

| Command    | Accepted                              | Effect                                                                   | Errors (in check order)                                                                                                                                                                 |
| ---------- | ------------------------------------- | ------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `#include` | `#include "name"`, `#include <name>`  | Opens and assembles the file inline                                      | `Expected " or < after #include`; `Bad filename in #include`; `Filename too long in #include`; `Expected EOL after '%s'`; `Null filename in #include`; then the `InitSourceFile` fatals |
| `#define`  | `#define name`, `#define name value…` | Installs a text equate; no value means `1`                               | `Illegal label`; `Illegal #define`; `Label too long`; `CheckName` errors; `Memory allocation failed`                                                                                    |
| `#undef`   | `#undef name`                         | Removes the equate                                                       | name grammar; WARN1 `Undef attempt on undfined '%s'` (returns 1)                                                                                                                        |
| `#ifdef`   | `#ifdef name`                         | Pushes a level, `TRUE` if the name is defined                            | `Conditional nesting limit exceeded`; name grammar. Name is not even scanned inside a false block                                                                                       |
| `#ifndef`  | `#ifndef name`                        | Pushes a level, `TRUE` if the name is **not** defined                    | same as `#ifdef`                                                                                                                                                                        |
| `#else`    | `#else`                               | Toggles `TRUE`, records `ELSE`, forces false if any outer level is false | `Unexpected additional characters on line`; `Multiple #else or use without corresponding #if`                                                                                           |
| `#endif`   | `#endif`                              | Pops a level                                                             | `Unexpected additional characters on line` (level stays open); `#endif without corresponding #if`                                                                                       |
| `#error`   | `#error text…`                        | ERROR with the text                                                      | —                                                                                                                                                                                       |
| `#warn`    | `#warn text…`                         | WARN1 with the text, pass 1 only                                         | —                                                                                                                                                                                       |
| `#note`    | `#note text…`                         | INFO with the text, pass 1 only, stdout                                  | —                                                                                                                                                                                       |

## Includes

`LoadInclude` (773–854) receives the text after `#include` and one delimiter.

1. Spaces and tabs are skipped (786–790). The next char must be `"` or `<`, else ERROR `Expected " or < after #include` (803).
2. **Quoted form**: the path is `SourceBaseDir + "/" + name` (795–800) and the file is opened **without** the `-I` search
   (`use_include_path` is `term=='>'`, which is 0). **Quoted includes never consult `-I`.** With `-Ilib`,
   `#include "ang.p"` in the main file gives `Can't open source file './ang.p'` **[verified]**.
3. **Angle form**: the name is used as given. `-I` is consulted only if the name is not "definite".
4. The name is copied up to the closing `"` or `>` (817–830):
   - If the first char after the opener is `/` or `\`, the base-dir prefix is discarded (809–811), so an absolute path
     works in both forms.
   - A `:` with `idx>0` is treated as a drive letter: `NewFileName[0]=NewFileName[idx-1]; idx=1; oldidx=1` (820–825).
     Only the character before the colon is kept. On POSIX `#include <a:b.p>` looks for `ab.p` **[verified]**.
   - `idx>=255` → ERROR `Filename too long in #include` (827).
   - NUL before the closer → ERROR `Bad filename in #include` (825).
5. The line must end right after the closer, else ERROR `Expected EOL after '%s'` (833). `NewFileName` is not yet
   terminated at `idx` there, so the printed text can carry garbage (see [Fragile C behavior](#fragile-c-behavior)).
6. An empty name gives ERROR `Null filename in #include` (838). This includes `#include ""` and `#include <>` **[verified]**.
7. `InitSourceFile(ps, NewFileName, term=='>')`, then the child is assembled **immediately and recursively**
   (`ProcessSourceFile`, 845), then closed (848).

**`-I` lookup** (`InitSourceFile` 166–183, `get_absolute` pu:100–131). It runs only for an angle include whose name is not
"definite". `is_definite` (pu:136–141) is true when the first char is `/` or `.`, so `#include <./x.p>` needs no `-I` and
resolves against the **process CWD**, not the including file's directory **[verified]**.

- Dirs are tried in option order; `add_include_dir` is called by the flag scanner in `argv` order (pasm.c:238). The first
  `dir + "/" + name` for which `access(…, R_OK)` succeeds wins and the name is rewritten to it.
- No fallback to the including file's directory and no bare-name retry. With `-Ilib`, `#include <sub/s.p>` fails unless
  `lib/sub/s.p` exists **[verified]**.
- Not found → FATAL `Could not find '%s' in include paths` (174).
- `dlen + flen >= 256` → FATAL `Absolute pathname too long in [include-dirs]/'%s'` (178). The loop **breaks** at the
  first dir where this happens, so a long dir listed first hides shorter dirs listed after it **[verified]**. The check
  is `>=`: a 250-char dir with a 4-char name passes, 254 + 4 fails.
- Trailing `/` is stripped from each `-I` dir (pu:76–79); `-Ishort///` equals `-Ishort` **[verified]**.
- `-I` as the last argument calls `add_include_dir("")`; the strip loop then reads `new_dir[-1]` (out of bounds).
  The resulting path is `/name` **[verified]**.
- `-I` consumes the rest of its `argv` element (pasm.c:236–240), so `-Ishort` and `-I short` are different: the second
  makes the dir empty and treats `short` as the input file.

**Duplicates.** No `#pragma once`, no include guards, no duplicate suppression of any kind. Including the same file twice
re-executes it **[verified]**. `sfArray` slot reuse is only an index optimization.

**Recursion.** `OpenFiles` 15 with a warning from 11, `sfIndex` 64. See [Source file model](#source-file-model).

## Equates (#define)

**Definition** (`EquateProcess`, 863–957).

- Name: `[A-Za-z_][A-Za-z0-9_]*`, max 127 characters, **case sensitive** (`EquateFind` uses `strcmp`).
- The name ends at the first space or tab (891). There is no parametrized or function-like form: `#define F(x) x` gives
  ERROR `Illegal #define`.

| Case                                | Diagnostic                    |
| ----------------------------------- | ----------------------------- |
| First char is not a letter or `_`   | ERROR `Illegal label` (884)   |
| Non-identifier char inside the name | ERROR `Illegal #define` (896) |
| Name reaches 128 characters         | ERROR `Label too long` (898)  |

- Value: everything after the name and the following spaces/tabs, **verbatim to end of line**, stored as text (918–931).
  It is never parsed by the preprocessor. `#define A    7` equals `#define A 7` **[verified]**.
- `#define A` with no value stores `"1"` (926) **[verified]**.
- Comments are stripped before the directive runs, so `#define A 1 ; five` stores `1` **[verified]**.
- The value buffer grows to fit (929), so **`#define` values are not limited to 255 characters**.

**Redefinition** (934–937) is written to ignore an identical redefinition and otherwise replace the old equate with
WARN1 `Redefinition of equate '%s'`. **`CheckName` runs first (905) and rejects any name that is already an equate**
(ERROR `'%s' is already an equate`, pasm.c:1233), so in practice **every redefinition through `#define` is an error**,
identical or not, including a collision with a `-D` equate **[verified]**. The warning at 936 is dead code.
`EquateCreate` has no duplicate check.

`CheckName` (pasm.c:1225–1239) order: reserved word, label, equate, struct or scope, macro.

**Table and scope.** A doubly linked list with linear search and no count limit. Scope is global and order-sensitive:
visible from the `#define` to the end of the pass or the matching `#undef`, across `#include` boundaries in both
directions. Labels, equates, structs and macros share one namespace.

**Evaluation.** Never in the preprocessor. The value is text, substituted at each use, and evaluated by the expression
evaluator in the consumer's context. Both passes expand identically.

**Substitution** (`ParseSource`, 657–765) is a four-state scanner:

| State         | Entered when                          | Behavior                                                                                           |
| ------------- | ------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `WF_READY`    | start, or after a non-identifier char | `"` → quoted. Letter or `_` → label. Digit → non-label.                                            |
| `WF_NONLABEL` | a token that started with a digit     | Stays while the char is an identifier char. **No substitution ever.**                              |
| `WF_LABEL`    | an identifier started                 | Collects the word. On the first non-identifier char, or at 127 chars, the whole word is looked up. |
| `WF_QUOTED`   | a `"` was seen                        | No substitution until the closing `"` **[verified]**.                                              |

- Only a word that **entirely** matches an equate name is replaced. `A1` is left alone **[verified]**.
- A token that starts with a digit is never touched: `1A` stays `1A` **[verified]**.
- Nested equates resolve: `#define A 1`, `#define B A+2`, then `B` gives `1+2` **[verified]**.
- Self-reference expands once, literally: `#define C C+1`, then `C` gives `C+1`. `Busy` blocks the inner expansion
  **[verified]**. Mutual recursion stops the same way.
- Internal whitespace is preserved: `A  +  D` gives `1  +  5` **[verified]**.
- The terminating character is copied verbatim after the expansion.

## Conditional assembly

State is `ccDepth` and `ccStateFlags[8]`, global across all files, reset only by `ppCleanup`.

- The only conditions are defined and undefined. **There is no `#if` and no `#elif`.**
- Skipped: every non-directive line (401) and every directive except `ifdef`, `ifndef`, `else`, `endif` (359–360).
- Skipped lines are still read by `GetTextLine` first, so `Open Quotes` and `Line too long` **can** fire inside a false
  block.
- `#ifdef` inside a false block pushes flag 0 without looking at its name, so a malformed name there is not diagnosed
  (1073–1080) **[verified]**.
- `#else` sets `ELSE`, toggles `TRUE`, then clears `TRUE` if any outer level is false (1160–1161). A level opened inside
  a false block can never become true **[verified]**.
- The depth limit is 8. The 9th `#ifdef` gives ERROR `Conditional nesting limit exceeded` and pushes nothing. The limit is
  checked before the false-block shortcut, so it fires inside skipped blocks too **[verified]**.

**`#else`** (1143–1175):

| Case                                              | Diagnostic                                              | Effect |
| ------------------------------------------------- | ------------------------------------------------------- | ------ |
| Text after `#else`                                | ERROR `Unexpected additional characters on line`        | none   |
| `ccDepth==0`, or `ELSE` already set at this level | ERROR `Multiple #else or use without corresponding #if` | none   |

**`#endif`** (1180–1197):

| Case                | Diagnostic                                       | Effect                                                                           |
| ------------------- | ------------------------------------------------ | -------------------------------------------------------------------------------- |
| Text after `#endif` | ERROR `Unexpected additional characters on line` | **The level stays open**, giving `#endif mismatch in file` at EOF **[verified]** |
| `ccDepth==0`        | ERROR `#endif without corresponding #if`         | none                                                                             |
| OK                  | —                                                | `ccDepth--`                                                                      |

**The stack is shared across files.** A file records `ccDepthIn` when opened (235). At EOF, `ccDepth != ccDepthIn` gives
ERROR `#endif mismatch in file` (306) and `GetSourceLine` returns **0, which is EOF**. The include counts as finished, the
stack is **not** unwound, and the parent continues with the stale state.

- An include that leaves an `#ifdef` open: the error is reported at the include's last line, the parent's remaining lines
  are governed by the leftover level, and the parent ends with a second `#endif mismatch in file` **[verified]**.
- A bare `#endif` inside an include closes the **parent's** `#if`: error at the include's EOF, then the parent's own
  `#endif` gives `#endif without corresponding #if` **[verified]**.

## Diagnostics

Every `Report` call in the file. Rendering is in `Report` (pasm.c:1057–1112): INFO → **stdout**, `Note: `, pass 1 only;
WARN1 → stderr, `Warning: `, pass 1 only; ERROR → stderr, `Error: `; FATAL → stderr, `Fatal Error: `, sets `FatalError`.
Each is prefixed with `SourceName:CurrentLine` and followed by a newline. With `ps==0` (main-file open failures) an extra
blank line is printed first and there is no prefix. `Warnings` accumulates across both passes.

| Line | Level | Exact string                                        | Condition                                                        | `ps`      |
| ---- | ----- | --------------------------------------------------- | ---------------------------------------------------------------- | --------- |
| 164  | FATAL | `Too many open files`                               | `OpenFiles==15` on entry to `InitSourceFile`                     | parent    |
| 174  | FATAL | `Could not find '%s' in include paths`              | angle include, not definite, `get_absolute` returned −1          | parent    |
| 178  | FATAL | `Absolute pathname too long in [include-dirs]/'%s'` | same, `get_absolute` returned 1                                  | parent    |
| 187  | FATAL | `Dirname too long in '%s'`                          | `get_dirname` failed                                             | parent    |
| 192  | FATAL | `base filename too long in '%s'`                    | `get_basename` failed                                            | parent    |
| 216  | FATAL | `Max source files exceeded`                         | `sfIndex==64`                                                    | parent    |
| 247  | FATAL | `Can't open source file '%s'`                       | `fopen` failed                                                   | parent    |
| 252  | WARN1 | `%d open files - possible #include recursion`       | after the increment, `OpenFiles>10`                              | parent    |
| 306  | ERROR | `#endif mismatch in file`                           | EOF with `ccDepthIn != ccDepth`                                  | current   |
| 318  | ERROR | `Expected {a-z} after #`                            | char after `#` is not A–Z / a–z                                  | current   |
| 364  | ERROR | `%s`                                                | `#error` text                                                    | current   |
| 369  | WARN1 | `%s`                                                | `#warn` text                                                     | current   |
| 374  | INFO  | `%s`                                                | `#note` text                                                     | current   |
| 393  | ERROR | `Unknown # directive`                               | word is none of the ten                                          | current   |
| 445  | ERROR | `Equate name '%s' too long`                         | `EquateCreate`, name ≥128 chars                                  | `cmdLine` |
| 447  | ERROR | `Equate data '%s' too long`                         | `EquateCreate`, value ≥256 chars                                 | `cmdLine` |
| 452  | ERROR | `Memory allocation failed`                          | `EquateCreate`, `malloc` failed                                  | `cmdLine` |
| 616  | ERROR | `Line too long`                                     | raw logical line reached `MaxLen-1` chars                        | current   |
| 629  | ERROR | `Open Quotes`                                       | line ended with `quoteFlag` set                                  | current   |
| 728  | ERROR | `Line too long`                                     | unexpanded word overflowed `Dst`                                 | current   |
| 750  | ERROR | `Non-terminated string`                             | line ended inside `"…"`. Line is still returned                  | current   |
| 758  | ERROR | `Line too long`                                     | char copy overflowed `Dst`                                       | current   |
| 803  | ERROR | `Expected " or < after #include`                    | first non-space char is not `"` or `<`                           | current   |
| 825  | ERROR | `Bad filename in #include`                          | NUL before the closing quote or `>`                              | current   |
| 827  | ERROR | `Filename too long in #include`                     | name reached 255 chars                                           | current   |
| 833  | ERROR | `Expected EOL after '%s'`                           | text after the closing quote or `>`                              | current   |
| 838  | ERROR | `Null filename in #include`                         | empty name                                                       | current   |
| 872  | ERROR | `Memory allocation failed`                          | `EquateProcess`, `malloc` failed                                 | current   |
| 884  | ERROR | `Illegal label`                                     | `#define` name does not start with a letter or `_`               | current   |
| 896  | ERROR | `Illegal #define`                                   | non-identifier char in the `#define` name                        | current   |
| 898  | ERROR | `Label too long`                                    | `#define` name ≥128 chars                                        | current   |
| 936  | WARN1 | `Redefinition of equate '%s'`                       | **unreachable**: `CheckName` at 905 rejects first                | current   |
| 978  | ERROR | `Illegal label`                                     | `#undef` name start                                              | current   |
| 989  | ERROR | `Unexpected additional characters on line`          | space or tab after the `#undef` name                             | current   |
| 991  | ERROR | `Illegal name`                                      | `#undef` name char                                               | current   |
| 993  | ERROR | `Label too long`                                    | `#undef` name ≥128 chars                                         | current   |
| 999  | WARN1 | `Undef attempt on undfined '%s'`                    | `#undef` of an undefined name. Returns 1. `undfined` is verbatim | current   |
| 1068 | ERROR | `Conditional nesting limit exceeded`                | `#ifdef`/`#ifndef` with `ccDepth==8`                             | current   |
| 1091 | ERROR | `Illegal label`                                     | `#ifdef`/`#ifndef` name start                                    | current   |
| 1102 | ERROR | `Unexpected additional characters on line`          | space or tab after the `#ifdef`/`#ifndef` name                   | current   |
| 1104 | ERROR | `Illegal name`                                      | `#ifdef`/`#ifndef` name char                                     | current   |
| 1106 | ERROR | `Label too long`                                    | `#ifdef`/`#ifndef` name ≥128 chars                               | current   |
| 1148 | ERROR | `Unexpected additional characters on line`          | text after `#else`                                               | current   |
| 1152 | ERROR | `Multiple #else or use without corresponding #if`   | `#else` with `ccDepth==0` or `ELSE` already set                  | current   |
| 1183 | ERROR | `Unexpected additional characters on line`          | text after `#endif`                                              | current   |
| 1187 | ERROR | `#endif without corresponding #if`                  | `#endif` with `ccDepth==0`                                       | current   |

Errors that `CheckName` emits on behalf of this file (445-area caller at 905, and `EquateCreate`) come from pasm.c:
`Illegal use of reserved word '%s'`, `'%s' is already a label`, `'%s' is already an equate`,
`'%s' is already a structure or scope`, `'%s' is already a macro`.

`-z` traces go to stdout, pass 1 only: `Base source directory: '%s'\n` (197), `New source file: '%s'\n` (228),
`%s(%5d) : DEFINE : '%s' = '%s'\n` (467, 948), `%s(%5d) : UNDEF  : '%s'\n` (1004),
`%s(%5d) : IFDEF  : '%s' (Result=%d)\n` / `IFNDEF` (1125, 1128), `%s(%5d) : IFDEF  : <skipped>\n` (1076),
`%s(%5d) : ELSE   : (Result=%d)\n` (1166), `%s(%5d) : ENDIF  :\n` (1192).

## Limits

| Bound                                  | Value                                                 | Fires                                                                                            |
| -------------------------------------- | ----------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| Nested open files                      | 15                                                    | FATAL `Too many open files` (164); warning from 11 (252)                                         |
| Distinct source files per run          | 64                                                    | FATAL `Max source files exceeded` (216)                                                          |
| Conditional nesting                    | 8                                                     | ERROR `Conditional nesting limit exceeded` (1068)                                                |
| Path length handed to `InitSourceFile` | 255 chars                                             | FATAL `Dirname too long in '%s'` (187)                                                           |
| Base file name                         | 63 chars                                              | FATAL `base filename too long in '%s'` (192)                                                     |
| `#include` name as copied              | 254 chars                                             | ERROR `Filename too long in #include` (827)                                                      |
| `dir + name` in the `-I` search        | 255 chars                                             | FATAL `Absolute pathname too long in [include-dirs]/'%s'` (178)                                  |
| Raw logical line                       | `MaxLen-1` chars, 16383 in `GetTextLine`'s own buffer | ERROR `Line too long` (616). Unreachable from `ProcessSourceFile`, whose 8192 bound is hit first |
| Expanded line                          | `MaxLen-1` chars: 8191 normally, 255 in a macro body  | ERROR `Line too long` (728, 758) **[verified]**                                                  |
| Equate name                            | 127 chars                                             | ERROR `Label too long` (898, 993, 1106)                                                          |
| Equate value via `#define`             | unbounded (buffer grows)                              | —                                                                                                |
| Equate name / value via `-D`           | 127 / 255 chars, max 8 equates                        | CLI usage text, no pass summary (pasm.c:242–279) **[verified]**                                  |
| Directive word                         | 127 chars                                             | Falls through to `Unknown # directive`                                                           |
| Substituted word                       | 127 chars                                             | Word is cut there; the next char is copied raw                                                   |

Downstream, `ParseSourceLine` limits each parameter to 127 chars (`Parameter %d too long`), which is what a long
line usually hits first **[verified]**.

## Fragile C behavior

| Line           | Issue                                                                                                                                                                                                                                                                                                                                                                                 | What a Rust port must pin down                                                                             |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| 502–527        | `ReadCharacter` returns a **`char`** as `int`. On signed-char platforms a `0xFF` byte in the source becomes −1, which every caller treats as **EOF**. The rest of the file is silently dropped **[verified]**.                                                                                                                                                                        | Treat byte `0xFF` as EOF (`i8 as i32 == -1`). Decide explicitly; unsigned-char hosts differ.               |
| 571–580        | Unterminated `/*` at EOF is an **infinite loop**: `ReadCharacter` keeps returning −1 and the loop never exits. The oracle hangs **[verified]**.                                                                                                                                                                                                                                       | Cannot be matched. Emit a clear error and record it as a deliberate deviation.                             |
| 833            | `NewFileName` is printed before it is terminated at `idx`. For `<…>` the whole buffer is uninitialized stack, so the message carries random bytes **[verified]**: `Expected EOL after 'c2.p^A'`.                                                                                                                                                                                      | Print the name only. Non-reproducible in the oracle, so the corpus cannot depend on it.                    |
| 611            | A bare NUL byte ends the logical line. The remainder of the physical line is read as a new line with the same `CurrentLine` **[verified]**: `ldi r0, 1\0 junk` becomes `ldi r0, 1` plus a bogus line ` junk`. Inside `/* … */` a NUL is just a skipped byte **[verified]**. Inside a `;`/`//` comment it stops the comment reader early (`c!=0`), leaving the rest for the next line. | Process bytes, not UTF-8 `char`s; keep NUL as a terminator.                                                |
| 820–825        | The drive-letter rule mangles any `:` in an include name on POSIX.                                                                                                                                                                                                                                                                                                                    | Port the rule as is.                                                                                       |
| pu:76–79       | `add_include_dir` reads `new_dir[-1]` for an empty dir. `-I` strips only `/`, never `\`.                                                                                                                                                                                                                                                                                              | Define: an empty dir is allowed and yields `/name`.                                                        |
| pu:125–133     | `get_dirname` relies on POSIX `dirname`. glibc may modify its argument in place; macOS uses a static buffer. Same result for ordinary paths; `//` and trailing-slash inputs are implementation-defined.                                                                                                                                                                               | Pin to POSIX `dirname`/`basename` semantics: trailing slashes stripped, no slash → `.`, all slashes → `/`. |
| 224, 241       | `strcpy` of `SourceName` and `SourceBaseDir` is bounded only by the earlier length checks.                                                                                                                                                                                                                                                                                            | Keep the exact 64 / 256 checks before copying.                                                             |
| 984–993        | In the name loops the store `name[idx++]=c` happens _before_ the `idx >= 127` test, so the 128th char is written to `name[127]` and only then errors. In bounds, but enforced one char late.                                                                                                                                                                                          | Max name 127 chars; the 128th triggers `Label too long`.                                                   |
| 698            | A 127-char word is terminated even if the next char is an identifier char; that char is copied raw and the state becomes `WF_READY` without re-examination.                                                                                                                                                                                                                           | Port literally.                                                                                            |
| 306, 405       | `#endif mismatch` and a `ParseSource` failure both return 0, which `ProcessSourceFile` reads as EOF. The rest of the file is skipped without further diagnostics.                                                                                                                                                                                                                     | Return an EOF-like result from these error paths.                                                          |
| 1090, 1114     | `ccStateFlags[ccDepth] ^= CCSTATEFLG_TRUE` relies on the flag being exactly 1.                                                                                                                                                                                                                                                                                                        | Keep `TRUE = 1`.                                                                                           |
| pasm.c:666–668 | The `-L` writer rebuilds `dir + "/" + name` into `FullPath[SOURCE_BASE_DIR+SOURCE_NAME]` with unbounded `strcat`.                                                                                                                                                                                                                                                                     | Buffer is 320 bytes; paths near the limit overflow in the oracle.                                          |

## Open questions

- `0xFF` handling: confirm no golden-corpus source contains a `0xFF` byte before choosing EOF-on-`0xFF` as the ported behavior.
- Unterminated `/*`: the oracle hangs, so no corpus entry can exist. The Rust behavior is a spec decision.
- The garbage after `Expected EOL after '…'` is undefined; confirm no golden entry triggers it.
- The `-L` header and `.dbg` file table depend on `SourceBaseDir` being un-normalized (`./s/../n2/b.p`). Confirm with a corpus entry that uses `..` in a quoted include.
- Linux x86_64 and aarch64 have signed `char` like macOS arm64, so `0xFF` behavior should match. Verify on both.
- `SourceBaseDir` for a main file given with a trailing slash (`pasm dir/`) depends on `dirname` behavior for implementation-defined input; check whether any example invokes pasm this way.
- `#include` name length: the `Filename too long in #include` bound (255) could not be reached through a real file on macOS (255-byte file name limit); it is derived from the code only.
