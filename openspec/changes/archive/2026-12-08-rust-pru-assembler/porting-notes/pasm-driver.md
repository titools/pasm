# Porting notes: pasm.c — driver, CLI, passes, labels

Line numbers refer to upstream pasm_source/pasm.c (master). The C source is authoritative; these notes only index it.

Local reference copy: `/tmp/pasm-src/`. All eight `.c` files are built with `gcc -Wall -D_UNIX_`
(`macbuild` / `linuxbuild`), so every `_UNIX_` branch in `path_utils.c` is the live one.
`main()` spans lines 158–748 (the comment block introducing it starts at 150).

## Summary

`pasm` is a two-pass assembler driven entirely from `main()`. The driver prints a banner, parses the
command line by hand (two scans of `argv`: positionals first, then flag clusters), test-opens the input
file, optionally opens the raw listing, runs pass 1 and pass 2 in a `while( !Errors && Pass<2 )` loop,
prints exactly ONE `Pass %d : …` summary line, then writes the requested artifacts in a fixed order.
Labels live for the whole run (created in pass 1 only); equates, structs and macros are wiped and rebuilt
every pass. Diagnostics go through `Report()`: errors/warnings to **stderr**, notes to **stdout**, with a
`<basename>:<line>: ` prefix when a source context is supplied.

Two facts contradict the quick reference in `AGENTS.md` and must be settled against the oracle:

- **Only one `Pass N : …` line is ever printed** (line 462 is the only such `printf` in the code base).
  A clean run prints `Pass 2 : 0 Error(s), 0 Warning(s)` and never a `Pass 1` line.
- **`-l` leaves a `.lst` file behind even when assembly fails**, because the file is opened _before_ the
  passes (404–410) and is never removed. On a pass-1 failure it is a 0-byte file.

## Globals and configuration state

| Global                                                         | Type / init                    | Lines    | Notes                                                                                                                                         |
| -------------------------------------------------------------- | ------------------------------ | -------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `Options`                                                      | `unsigned int = 0`             | 125      | Bit set of `OPTION_*` (pasm.h 118–128). Zeroed wholesale at 464 when the run fails.                                                           |
| `Core`                                                         | `unsigned int = CORE_NONE (0)` | 126      | `CORE_V0..V3 = 1..4` (pasm.h 130–134). Default `CORE_V1` set at 352–353.                                                                      |
| `ListingFile`                                                  | `FILE * = 0`                   | 127      | The `-l` `.lst` handle; only non-NULL between 408 and 452.                                                                                    |
| `Pass`                                                         | `int`                          | 132      | 0 during CLI processing; 1 or 2 inside the loop. `Report()` keys off it.                                                                      |
| `HaveEntry`                                                    | `int`                          | 133      | Reset to 0 each pass (426). Set by `.entrypoint` (pasmdot.c 296).                                                                             |
| `EntryPoint`                                                   | `int`                          | 134      | Reset to −1 each pass (427). Written into the `.dbg` header (572).                                                                            |
| `CodeOffset`                                                   | `int`                          | 135      | Reset to −1 each pass (425). Next free word index; −1 means "origin not yet set".                                                             |
| `Errors` / `Warnings`                                          | `int`                          | 136, 138 | Zeroed once at 417/418, **not** between passes → cumulative across both passes.                                                               |
| `FatalError`                                                   | `int`                          | 137      | Zeroed at 419. Set only by `Report(…, REP_FATAL, …)` (1084).                                                                                  |
| `RetRegValue` / `RetRegField`                                  | `uint`                         | 139–140  | Set at 420–421 to `DEFAULT_RETREGVAL` (30) / `DEFAULT_RETREGFLD` (`FIELDTYPE_15_0`).                                                          |
| `pLabelList` / `LabelCount`                                    | `LABEL * = 0` / `int = 0`      | 142–143  | Singly ordered, doubly linked list; head = most recently created. Destroyed only at 742–743.                                                  |
| `ProgramImage[MAX_PROGRAM]`                                    | `CODEGEN[16384]`               | 145      | Zeroed at 413 before the passes; **not** re-zeroed between passes.                                                                            |
| `cmdLine`                                                      | `SOURCEFILE`                   | 147      | `{0,…, "[CommandLine]", ""}` → `CurrentLine == 0`, `SourceName == "[CommandLine]"`, `SourceBaseDir == ""`. Used as the `ps` for `-D` equates. |
| `cmdLineName[8][128]`, `cmdLineData[8][256]`, `cmdLineEquates` | `char[][]`, `int = 0`          | 148–150  | Static storage, hence zero-initialised (this is what NUL-terminates the copied names).                                                        |
| `nameCArray[256]`, `nameCArraySet`                             | `char[]`, `int = 0`            | 152–153  | `-C` value. Not cleared between uses (see fragile behavior).                                                                                  |
| `CodeOffsetPass1`                                              | `int = 0` (auto)               | 161      | `CodeOffset` snapshot at end of pass 1 (446).                                                                                                 |
| `outbase[256]`, `outfilename[256]`                             | `char[MAXFILE]` (auto)         | 164      | Output base and the per-artifact name.                                                                                                        |
| `sfArray[64]`, `sfIndex`                                       | in pasmpp.c 129–130            | —        | File table. `sfIndex` is never reset; main file is always index 0.                                                                            |

`SOURCEFILE` (pasm.h 79–90): `pParent`, `FilePtr`, `InUse`, `FileIndex`, `CurrentLine`, `CurrentColumn`,
`ccDepthIn` (all `unsigned int` except the first two), `LastChar` (`char`), `SourceName[64]`,
`SourceBaseDir[256]`. `SourceName` is a **basename only** — the directory lives in `SourceBaseDir`.
`CODEGEN` (pasm.h 105–114): `Flags:u8`, `Resv8:u8`, `FileIndex:u16`, `Line:u32`, `AddrOffset:u32`, `CodeWord:u32`.

## Limits and constants (from pasm.h)

| Name                                   | Value                   | Bounds                                 | Diagnostic when exceeded                                                                        |
| -------------------------------------- | ----------------------- | -------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `MAXFILE` (pasm.c 110)                 | 256                     | `outbase`, `outfilename` buffers       | `Report(0,REP_ERROR,"Outfile name too long")` if `strlen(OutFileBase) > 251` (362–363)          |
| `MAX_PROGRAM` (pasm.c 111)             | 16384                   | Words in `ProgramImage`                | `Report(ps,REP_FATAL,"Max program size exceeded")` when `CodeOffset >= 16384` (1286–1287)       |
| `MAX_CMD_EQUATE` (pasm.c 112)          | 8                       | `-D` on one command line               | `stderr` `"\nToo many command line equates\n\n"` + usage (245–248)                              |
| `MAX_SOURCE_LINE` (pasm.c 758)         | 8192                    | Line buffer of `ProcessSourceFile`     | none here (PP reports `"Line too long"`, pasmpp.c 616/728/758)                                  |
| `TOKEN_MAX_LEN` (pasm.h 65)            | 128                     | Token, label, equate-name size         | see rows below                                                                                  |
| `LABEL_NAME_LEN` (pasm.h 68)           | `= TOKEN_MAX_LEN` (128) | Label name **including NUL**           | `Report(ps,REP_ERROR,"Label too long")` when `strlen >= 128` (1145–1146)                        |
| `EQUATE_NAME_LEN` (pasm.h 588)         | `= TOKEN_MAX_LEN` (128) | `-D` name                              | `stderr` `"\nCommand line equate name too long\n\n"` (253–256)                                  |
| `EQUATE_DATA_LEN` (pasm.h 589)         | 256                     | `-D` value and `-C` name               | `"\nCommand line equate data too long\n\n"` (267–270); `"\nCArray name too long\n\n"` (281–284) |
| `SOURCE_NAME` (pasm.h 77)              | 64                      | `SourceName` incl. NUL                 | `Report(pParent,REP_FATAL,"base filename too long in '%s'")` (pasmpp.c 190–193)                 |
| `SOURCE_BASE_DIR` (pasm.h 78)          | 256                     | `SourceBaseDir` incl. NUL              | `REP_FATAL,"Dirname too long in '%s'"` (pasmpp.c 185–188)                                       |
| `SOURCEFILE_MAX` (pasm.h 152)          | 64                      | Distinct source-file records           | `REP_FATAL,"Max source files exceeded"` (pasmpp.c 215–216)                                      |
| `MAX_TOKENS` (pasm.h 93)               | 12                      | Terms per line (`pParams`, pasm.c 798) | none here                                                                                       |
| `DBGFILE_NAMELEN_SHORT` (pasmdbg.h 61) | 64                      | Name fields in `.dbg`                  | none — silently falls back to basename (617–618)                                                |
| (literal)                              | `OpenFiles == 15`       | Include depth                          | `REP_FATAL,"Too many open files"` (pasmpp.c 162–165)                                            |
| (literal)                              | `Errors >= 25`          | Errors per run                         | none — `stderr` `"Aborting...\n"` (767–768)                                                     |
| `RET_ERROR` / `RET_SUCCESS`            | 1 / 0                   | Exit codes                             | —                                                                                               |

`.dbg` record sizes (all fields naturally aligned, no padding): `DBGFILE_HEADER` 36 bytes,
`DBGFILE_LABEL` 68, `DBGFILE_FILE` 64, `DBGFILE_CODE` 16 (pasmdbg.h 63–95). `DBGFILE_FILEID_VER3`
= `0x10150003`; `DBGHDR_FLAGS_BIGENDIAN` = `0x00000001`.

## Path utilities (path_utils.c)

| Function                           | Lines   | Exact behavior                                                                                                                                                                                                                                                                                                                               |
| ---------------------------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `add_include_dir(dir)`             | 78–95   | `malloc`+`strcpy` a copy, then strips **all trailing `/`** (not `\`). Appends to a grow-only array; search order = option order. Returns −1 only on `malloc` failure (unchecked by caller). No existence check, no normalisation. An empty string reads `new_dir[-1]` (UB, see below).                                                       |
| `get_absolute(filename, sz)`       | 98–125  | `flen = strnlen(filename, sz-1)`. For each include dir in order: if `dlen + flen >= sz` → return 1 (stop searching, no rewrite). Else build `dir + "/" + filename` and test with `access(path, R_OK)`. First hit rewrites `filename` in place and returns 0. Returns −1 if none matched. The original filename is left untouched on failure. |
| `is_definite(filename)`            | 128–137 | `_UNIX_`: `filename[0] == '/' \|\| filename[0] == '.'`. Anything else is "indefinite" and goes through the include path.                                                                                                                                                                                                                     |
| `get_dirname(filename, dir, sz)`   | 141–184 | Returns −1 if `strlen(filename) >= sz`. Else `strcpy(dir, filename)` and POSIX `dirname(dir)`; if `dirname` returns NULL → −1; if it returned a different pointer, copy the result back into `dir`. Result: everything before the last `/`, or `"."` for a bare name.                                                                        |
| `get_basename(filename, base, sz)` | 186–217 | Copies `filename` to a heap buffer, POSIX `basename()`; returns −1 if NULL or `strlen(result) >= sz`, else `strcpy(base, result)`. Result: component after the last `/`.                                                                                                                                                                     |

Neither function is called with a Windows branch in the oracle builds. Exact `dirname`/`basename`
results for degenerate inputs (`/`, `//`, trailing slashes, `.`) are libc behavior — see Open questions.

## Function inventory

| Lines     | Function            | Purpose                 | Calls                                                                                                                                      | Diagnostics emitted (exact strings)                                                   |
| --------- | ------------------- | ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------- |
| 158–748   | `main`              | CLI, passes, output     | everything below                                                                                                                           | see sections below                                                                    |
| 759–786   | `ProcessSourceFile` | Line loop for one file  | `GetSourceLine`, `ProcessSourceLine`                                                                                                       | `stderr` `"Aborting...\n"` (768)                                                      |
| 796–878   | `ProcessSourceLine` | Parse + act on one line | `ParseSourceLine`, `ValidateOffset`, `LabelCreate`, `CheckMacro`, `StructParamProcess`, `DotCommand`, `ProcessMacro`, `ProcessOp`, `GenOp` | `Report(ps,REP_ERROR,"Error in struct parsing parameter %d",i)` (840)                 |
| 1057–1107 | `Report`            | Diagnostic printer      | —                                                                                                                                          | (is the printer)                                                                      |
| 1118–1131 | `LabelChar`         | Legal label characters  | —                                                                                                                                          | none                                                                                  |
| 1141–1172 | `LabelCreate`       | Insert label            | `CheckName`                                                                                                                                | `"Label too long"` (REP_ERROR); `REP_FATAL,"Memory allocation failed"`                |
| 1182–1194 | `LabelFind`         | Case-sensitive lookup   | —                                                                                                                                          | none                                                                                  |
| 1204–1217 | `LabelDestroy`      | Unlink + free           | —                                                                                                                                          | none                                                                                  |
| 1225–1239 | `CheckName`         | Name-collision check    | `CheckTokenType`, `LabelFind`, `CheckEquate`, `CheckStruct`, `CheckMacro`                                                                  | five REP_ERROR strings, see Labels                                                    |
| 1255–1290 | `ValidateOffset`    | Default origin + bounds | —                                                                                                                                          | `REP_WARN1,"Using default code origin of 8"`; `REP_FATAL,"Max program size exceeded"` |

`Report(0, …)` call sites in `main` (all with `ps == 0`, hence no `file:line` prefix and a blank line
after): 363, 372, 409 (each followed by `return RET_ERROR`); 476, 501, 526, 549, 658, 693, 720
(`"Unable to open output file: %s"`, execution continues); 592, 607, 626, 646 (`"File write error"`);
599 (`"Fatal label tracking error"`).

## Command-line parsing

Banner first, unconditionally, to **stdout** (166–167):

```
\n\nPRU Assembler Version 0.87\n
Copyright (C) 2005-2013 by Texas Instruments Inc.\n\n
```

Then `argv[0]` is shortened to the text after the last `/` or `\` (170–179); the result is the `%s`
in the usage line.

**Scan 1 — positionals (214–226).** For `i = 1..argc-1`, any `argv[i]` whose first byte is not `-`
becomes `infile` (first), `outfile` (second), or triggers `goto USAGE` (third). An empty-string
argument counts as positional. A bare `-` is neither (skipped by both scans).

**Scan 2 — flag clusters (228–350).** For each `argv[i]` starting with `-`, walk the rest byte by byte:

| Char                                    | Behavior                                                                                                             | Lines   | Error path                                                                                                                                                                     |
| --------------------------------------- | -------------------------------------------------------------------------------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `I`                                     | `add_include_dir(++flags)`; rest of cluster is the dir; `break`                                                      | 236–240 | none (value must be attached: `-Idir`)                                                                                                                                         |
| `D`                                     | Copy name up to `=` (max 128); default value `"1"`; after `=`, copy value (max 256); `break`                         | 241–272 | 8th equate: `"\nToo many command line equates\n\n"`; 128-char name: `"\nCommand line equate name too long\n\n"`; 256-char value: `"\nCommand line equate data too long\n\n"`   |
| `C`                                     | Copy rest of cluster into `nameCArray` (max 256); `nameCArraySet = 1`; `break`                                       | 273–288 | `"\nCArray name too long\n\n"`                                                                                                                                                 |
| `V`                                     | Next byte must be `'0'`..`'3'`; then `Core = CORE_V0 + digit`                                                        | 289–303 | non-digit (incl. end of cluster): `"\nExpected a number (0-3) after option 'V'\n\n"`; already set: `"\nDo not specify more than one core version or use -V with -X or -x\n\n"` |
| `x`                                     | `Core = CORE_V0`                                                                                                     | 304–312 | `"\nDo not use -x with -X or -V\n\n"`                                                                                                                                          |
| `X`                                     | `Core = CORE_V2`                                                                                                     | 313–321 | `"\nDo not use -X with -x or -V\n\n"`                                                                                                                                          |
| `E` `b` `B` `c` `m` `l` `L` `d` `f` `z` | set `OPTION_BIGENDIAN` `BINARY` `BINARYBIG` `CARRAY` `IMGFILE` `LISTING` `SOURCELISTING` `DBGFILE` `FBARRAY` `DEBUG` | 322–341 | —                                                                                                                                                                              |
| other                                   | —                                                                                                                    | 342–346 | `"\nUnknown flag '%c'\n\n"`                                                                                                                                                    |

Rules worth pinning:

- Every flag error goes to **stderr** as `\n<message>\n\n`, then `goto USAGE`, then exit 1.
- For `V`, the digit check precedes the duplicate-core check. Repeating a _set_ flag (`-cc`) is harmless.
- `-D`/`-C` consume the rest of the cluster; `-D` never validates characters of the name (only length).
- Too many positionals is detected in scan 1, **before** any flag is validated.

**USAGE block (190–210), all to stderr, verbatim** (`%s` = stripped `argv[0]`):

```
Usage: %s [-V#EBbcmLldfz] [-Idir] [-Dname=value] [-Cname] InFile [OutFileBase]\n\n
    V# - Specify core version (V0,V1,V2,V3). (Default is V1)\n
    E  - Assemble for big endian core\n
    B  - Create big endian binary output (*.bib)\n
    b  - Create little endian binary output (*.bin)\n
    c  - Create 'C array' binary output (*_bin.h)\n
    m  - Create 'image' binary output (*.img)\n
    L  - Create annotated source file style listing (*.txt)\n
    l  - Create raw listing file (*.lst)\n
    d  - Create pView debug file (*.dbg)\n
    f  - Create 'FreeBasic array' binary output (*.bi)\n
    z  - Enable debug messages\n
    I  - Add the directory dir to search path for \n
         #include <filename> type of directives (where \n
         angled brackets are used instead of quotes).\n
\n    D  - Set equate 'name' to 1 using '-Dname', or to any\n
         value using '-Dname=value'\n
    C  - Name the C array in 'C array' binary output\n
         to 'name' using '-Cname'\n
\n
```

USAGE is reached when `argc < 2` (187–188) or when no positional was given (356–357); exit 1.

**After the scans**, in order:

1. `Core == CORE_NONE` → `CORE_V1` (352–353).
2. No `infile` → USAGE.
3. `outfile` given: `strlen > 251` → `Report(0,REP_ERROR,"Outfile name too long")`, exit 1 (362–363).
   Then scan for `.` (364–375): a `.` followed by another `.` is skipped (`..` is legal, e.g.
   `../out`); any other `.` → `Report(0,REP_ERROR,"Outfile should be basename only - no '.'")`, exit 1.
   So `./out` and `.` are rejected, `../dir/out` and `..` are accepted. `outbase = outfile`.
4. `InitSourceFile(0, infile, 0)` (380–381). On failure → exit 1. Diagnostics come from the PP:
   `REP_FATAL,"Can't open source file '%s'"` (pasmpp.c 247), `"base filename too long in '%s'"`,
   `"Dirname too long in '%s'"`, `"Max source files exceeded"`. With `ps == NULL` these print as
   `Fatal Error: <msg>\n\n` on stderr.
5. Default output base if no `outfile` (384–389): copy `mainsource->SourceName` **up to the first
   `.`**. That is the basename, not the typed path.
6. `-z`: stdout `"Output base filename: '%s'\n"` (390–391).
7. `CloseSourceFile(mainsource)` (394).
8. If none of `-b -B -c -m -d -f` is set: stdout `"Note: Using default output '-c' (C array *_bin.h)\n\n"`
   and set `OPTION_CARRAY` (397–401). `-l -L -E -z` alone do **not** suppress the default.
9. `-l`: open `outbase + ".lst"` in `"wb"` (404–410). Failure → `Report(0,REP_ERROR,"Unable to
open output file: %s")`, exit 1.

## Console output

All normal output is **stdout**; all `Error:`/`Warning:`/`Fatal Error:` lines and the usage are **stderr**.
There is no explicit `fflush`; stdout is block-buffered when redirected, stderr unbuffered — so the
interleaving seen on a terminal is not a property of the program.

Successful run (bytes on stdout, in order):

```
<banner: 2 lines, blank line before and after>
[Output base filename: '<outbase>'\n]                      (only with -z)
[Note: Using default output '-c' (C array *_bin.h)\n\n]     (only when defaulted)
[<REP_INFO / pass-1 REP_WARN1 lines, each "…: Warning: …\n"]
[\nPass 2 : %d Error(s), %d Warning(s)\n\n]
Writing Code Image of %d word(s)\n\n
```

Failing runs:

| Situation                             | stdout                                                           | stderr                                               | Exit |
| ------------------------------------- | ---------------------------------------------------------------- | ---------------------------------------------------- | ---- |
| Flag error / no args / 3rd positional | banner                                                           | `\n<msg>\n\n` + usage                                | 1    |
| Bad `OutFileBase`                     | banner                                                           | `Error: <msg>\n\n`                                   | 1    |
| Can't open input                      | banner                                                           | `Fatal Error: Can't open source file '<infile>'\n\n` | 1    |
| Can't open `.lst`                     | banner (+Note/-z lines)                                          | `Error: Unable to open output file: <name>.lst\n\n`  | 1    |
| Errors in pass 1                      | banner, diagnostics, `\nPass 1 : %d Error(s), %d Warning(s)\n\n` | diagnostics                                          | 1    |
| Errors in pass 2                      | banner, diagnostics, `\nPass 2 : %d Error(s), %d Warning(s)\n\n` | diagnostics (+`Aborting...\n`)                       | 1    |
| No errors, `CodeOffset <= 0`          | banner, `\nPass 2 : 0 Error(s), %d Warning(s)\n\n`               | —                                                    | 1    |
| Output file can't be opened           | `…Writing Code Image…\n\n` already printed                       | `Error: Unable to open output file: <name>\n\n`      | 1    |

Details that are easy to get wrong:

- The summary line (462) is printed once, after the loop, with `Pass` = the last pass that **ran**.
  `Errors`/`Warnings` are cumulative: pass-1 `REP_WARN1` warnings are counted in the `Pass 2` line.
- `"Writing Code Image of %d word(s)\n\n"` (466) is printed **before** any artifact is written and
  uses `CodeOffset` = highest written index + 1, i.e. the array length including the zero-filled gap.
- It is suppressed, and all `Options` cleared, when `Errors != 0 || CodeOffset <= 0` (463–464).
- `"Error: Offset changed between pass 1 and pass 2\n"` goes to stderr with a plain `fprintf` (457):
  single `\n`, no blank line, no `file:line` prefix. It runs at 455–459, **before** the summary at 462,
  so its `Errors++` is counted in the `Pass` line, and it forces exit 1 via 745.
- `"Aborting...\n"` (768) is stderr, plain `fprintf`, single newline.
- If pass 2 never runs, no `Pass 2` line exists. An assembly that fails in pass 1 shows `Pass 1`.

## Output-file selection and sequencing

Timeline:

1. Before passes: `.lst` opened if `-l` (404–410). This is the only artifact touched before assembly.
2. During pass 2 only: `.lst` receives lines from `ProcessSourceLine` (822) and `GenOp` (1028).
3. After the loop: `.lst` closed (451–452), then summary, then the artifacts below in this fixed order
   (independent of flag order). Each is opened with `fopen(name,"wb")`; on failure one `Report(0,…)`
   is emitted and the **next** artifact is still attempted.

| Order | Flag | Name            | Lines   | Content in one line                                                                                                     |
| ----- | ---- | --------------- | ------- | ----------------------------------------------------------------------------------------------------------------------- |
| 1     | `-c` | `outbase_bin.h` | 469–493 | 3 comment lines, `const unsigned int <name>[] =  {`, all `CodeOffset` words as `     0x%08x,`, last as `     0x%08x };` |
| 2     | `-f` | `outbase.bi`    | 494–518 | same shape, `STATIC SHARED AS UINTEGER <name>(...) = { _`, `  &H%08x, _`, `  &H%08x }`                                  |
| 3     | `-m` | `outbase.img`   | 519–533 | `CodeOffset` lines of `%08x\n`, index 0 upward (gap included, **no header**)                                            |
| 4     | `-d` | `outbase.dbg`   | 534–650 | header, labels, files, code records (below)                                                                             |
| 5     | `-L` | `outbase.txt`   | 651–685 | per file: `Source File %d : '%s' `, listing, `\n\n`                                                                     |
| 6     | `-b` | `outbase.bin`   | 686–712 | `CodeOffset` × 4 bytes, little-endian                                                                                   |
| 7     | `-B` | `outbase.bib`   | 713–739 | `CodeOffset` × 4 bytes, big-endian                                                                                      |

Default symbol for `-c`/`-f`: `"PRUcode"` (`%scode` with `PROCESSOR_NAME_STRING`); with `-Cname`, `name`.
`-L` re-opens each source as `SourceBaseDir + "/" + SourceName` relative to the current directory;
if that fails it writes `"(File Not Found '%s')\n\n"` instead of a listing (680). The annotated listing
is therefore independent of `-l`.

`.dbg` layout (561–647): header fields `FileID=0x10150003`, `LabelCount`, `LabelOffset=36`,
`FileCount=sfIndex`, `FileOffset=36+68*LabelCount`, `CodeCount=CodeOffset`,
`CodeOffset=FileOffset+64*sfIndex`, `EntryPoint`, `Flags` (`|1` if `-E`). Then labels in **list order
= reverse creation order**, then one record per `sfArray[i]` (`i < sfIndex`, main file first), then
`CodeOffset` code records. File names: basename only if `SourceBaseDir` is `"."` or `"./."` or the
joined length would be ≥ 64, else `SourceBaseDir + "/" + SourceName` (615–624). Byte order is always
little-endian (host-endianness swap at 577–590, 604–605, 638–644); `-E` only sets the header flag.

All files are opened in `"wb"` → line endings are `\n` on every platform.

## Pass structure

Loop (422–448): `while( !Errors && Pass<2 ) { Pass++; … }`.

Per pass:

| Step                                                               | Lines   | What it means for the port                                                                           |
| ------------------------------------------------------------------ | ------- | ---------------------------------------------------------------------------------------------------- |
| `CodeOffset=-1; HaveEntry=0; EntryPoint=-1`                        | 425–427 | Origin state is rebuilt every pass.                                                                  |
| Recreate `-D` equates via `EquateCreate(&cmdLine,…)`               | 430–431 | Equate list was emptied at the end of the previous pass. Errors here report as `[CommandLine]:0: …`. |
| `DotInitialize(Pass)` → `StructInit()` → `ScopeCreate(0,"_ROOT_")` | 432     | Scope/struct/macro tables are rebuilt every pass.                                                    |
| `InitSourceFile(0,infile,0)`                                       | 435–436 | Reuses `sfArray[0]` (matched by name + dir, `InUse==0`). On failure `break` **without** cleanup.     |
| `ProcessSourceFile(mainsource)`                                    | 437     | Return value ignored; only the counters matter.                                                      |
| `CloseSourceFile`, `ppCleanup`, `DotCleanup`                       | 438–442 | Equates/structs/macros freed.                                                                        |
| `CodeOffsetPass1 = CodeOffset`                                     | 444–447 | Only after pass 1.                                                                                   |

What differs between the passes:

- **Labels are created in pass 1 only** (`Pass==1` guard at 814–817) and are **never destroyed
  between passes**; `LabelDestroy` is called only from `main` at the very end (742–743). `LabelCreate`
  has exactly one caller (816). Hence the `.dbg` label table is the pass-1 table.
- **Forward references** work because expressions return 0 for an unknown label in pass 1 and report
  `REP_ERROR,"Not found: '%s'"` only in pass 2 (pasmexp.c 293–297). This is the reason `CodeOffsetPass1`
  is compared against `CodeOffset` (455–459).
- **Pass 1 tolerates line errors**; `ProcessSourceFile` only stops on a failed line when `Pass==2`
  (780–784). Same for includes (pasmpp.c 850–853).
- **Listing output is pass 2 only** (820, 1026, 1271).
- `ProgramImage` is written in both passes (pass 1 values are overwritten or left as placeholders);
  the implicit V0 `JMP` at offset 8 is emitted in both passes (1268–1282).

`ProcessSourceFile` (759–786): at the top of **every** iteration, before reading, `FatalError ||
Errors >= 25` → stderr `"Aborting...\n"`, return 0. `GetSourceLine` returning 0 = EOF → return 1;
negative → skip the line (`continue`). `ProcessSourceFile` is also called for every `#include`
(pasmpp.c 845), so the 25-error cap is global and "Aborting..." can originate from an included file.

`ProcessSourceLine` (796–878), one iteration:

1. `ParseSourceLine` fails → return 0.
2. If the line has a label: `ValidateOffset` (return 0 on failure), `LabelCreate` in pass 1
   (return value ignored), and in pass 2 with `-l` write
   `"%s(%5d) : 0x%04x = Label      : %s:\n"` to the listing.
3. If the line has terms: `pParams[0..Terms-1]` point at the terms, the rest are NULL. Unless the
   first term is a macro, every term goes through `StructParamProcess`; a negative result adds
   `Report(ps,REP_ERROR,"Error in struct parsing parameter %d",i)` on top of the struct module's own
   message and returns 0.
4. Dot command: `src[0]=0`, then `DotCommand(ps,Terms,pParams,src,MaxLen)`. `<0` → return 0;
   `0` → return 1; `>0` → the command produced an assembly line in `src`; `goto REPEAT` re-parses it
   under the same `ps`/line number (a generated line may itself carry a label).
5. Macro → `ProcessMacro`. Opcode → `ProcessOp`; on failure `GenOp(…,0xFFFFFFFF)` emits a
   placeholder word (so offsets match pass 1) and returns 0.

## Diagnostics: Report()

Signature `void Report( SOURCEFILE *ps, int Level, char *fmt, ... )` (1057). Levels (pasm.h 447–451):
`REP_INFO=0`, `REP_WARN1=1`, `REP_WARN2=2`, `REP_ERROR=3`, `REP_FATAL=4`.

Suppression (1061–1064), evaluated before anything is printed or counted:

| `Pass` | `REP_WARN2` | `REP_INFO`, `REP_WARN1` | `REP_ERROR`, `REP_FATAL` |
| ------ | ----------- | ----------------------- | ------------------------ |
| 0 or 1 | dropped     | printed                 | printed                  |
| 2      | printed     | dropped                 | printed                  |

Stream (1066–1070): `REP_FATAL`, `REP_ERROR`, `REP_WARN1`, `REP_WARN2` → `stderr`; `REP_INFO` → `stdout`.

Output format, built from separate `fprintf` calls (1078–1106):

```
[<SourceName>:<CurrentLine>: ]          (only when ps != NULL; SourceName is the basename; line is %d)
Fatal Error: | Error: | Warning: | Note:
<formatted fmt>
[\n]                                     (only when ps == NULL)
\n
```

So a located diagnostic is exactly one line `file.p:12: Error: msg\n`; an unlocated one is
`Error: msg\n\n` (hence the blank line after every driver-level error). `Report` never emits
continuation lines and never indents; multi-line text can only come from inside `fmt`.

Counter effects: `REP_FATAL` → `FatalError = 1` **and** `Errors++`; `REP_ERROR` → `Errors++`;
`REP_WARN1`/`REP_WARN2` → `Warnings++`; `REP_INFO` → nothing. Counters only ever increase (until the
one reset at 417–418). Nothing is thrown or exited: a fatal error is observed by the caller's return
value and by `ProcessSourceFile` at the top of its next iteration (`"Aborting..."`).

For `-D` equates `ps = &cmdLine`, so failures print as `[CommandLine]:0: Error: …`.

## Labels

- **`LabelChar(c, FlagFirstChar)`** (1118–1131): first character ∈ `[A-Za-z_]`; other characters ∈
  `[A-Za-z0-9_]`. No `.`, `$`, `@`, or non-ASCII. Comparisons are on a plain `char`.
- **Storage**: `LABEL { pPrev, pNext, int Offset, char Name[128] }` (pasm.h 69–74). `Offset` is a
  signed `int` copy of the `int value` argument, which is always `CodeOffset` at the label's line
  (816). Labels on the same line as a later `.origin` therefore take the _current_ offset, because
  `ValidateOffset` runs before the command.
- **Creation** (`LabelCreate`, 1141–1172), in order: `strlen(label) >= 128` →
  `Report(ps,REP_ERROR,"Label too long")`, return 0. `CheckName` fails → return 0. `malloc` fails →
  `Report(ps,REP_FATAL,"Memory allocation failed")`. Otherwise insert at the list head, `LabelCount++`.
  With `-z`, stdout `"%s(%5d) : LABEL  : '%s' = %05d\n"` (two spaces after `LABEL`, value width 5).
- **Uniqueness / duplicates** — `CheckName` (1225–1239) stops at the first hit, all `REP_ERROR`:
  1. reserved word → `"Illegal use of reserved word '%s'"` (opcodes, dot commands, `SIZE`, `OFFSET`, register forms)
  2. existing label → `"'%s' is already a label"`
  3. existing equate → `"'%s' is already an equate"`
  4. existing struct/scope → `"'%s' is already a structure or scope"`
  5. existing macro → `"'%s' is already a macro"`
- **Lookup** (`LabelFind`, 1182–1194): linear walk from the head, exact `strcmp` — **case-sensitive**,
  first match wins. With duplicates impossible, order only matters for the `.dbg` output.
- **Count**: no maximum on `LabelCount` itself; `LabelCount` is written to the `.dbg` header as an
  `unsigned int`. Name limit: 127 characters + NUL.
- `LabelDestroy` (1204–1217) unlinks and decrements `LabelCount`; used only for final teardown.

`ValidateOffset` (1255–1290), called before any label is created and before any word is emitted:

- `CodeOffset == -1` → `CodeOffset = 8`; `EntryPoint = 8` if still negative. For `Core != CORE_V0`:
  `Report(ps,REP_WARN1,"Using default code origin of 8")` (pass 1 only, attributed to the current
  line). For `CORE_V0`: emit word `0x21000900` at offset 8 with `Flags = CODEGEN_FLG_FILEINFO`
  (no `CANMAP`), listing line `"%s(%5d) : 0x%04x = 0x%08x :     JMP      #0x9 // Legacy Mode\n"`,
  `CodeOffset` becomes 9, **no warning**.
- `CodeOffset >= 16384` → `Report(ps,REP_FATAL,"Max program size exceeded")`, return 0.
- The warning fires once per pass at most (on the first label/opcode that needs an offset).

## Fragile or platform-dependent C behavior

| Where                     | Issue                                                                                                                                                                                       | What the Rust port must do                                           |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| 87–88 (`add_include_dir`) | `new_dir[strlen(new_dir)-1]` on an empty string reads before the allocation (UB). `-I` with nothing attached hits this.                                                                     | Decide behavior explicitly (oracle probe needed); do not panic.      |
| 92 (`realloc`)            | Return value unchecked.                                                                                                                                                                     | Not observable.                                                      |
| 236–239                   | `-I` must be attached. `-I dir` makes `dir` the **input or output file**.                                                                                                                   | Keep two-scan ordering; do not "fix" it.                             |
| 274–286 (`-C`)            | `nameCArray` is never cleared between uses: `-Cabc -CX` yields `Xbc`.                                                                                                                       | Reproduce (copy from index 0 without clearing).                      |
| 253–258 (`-D`)            | Name is NUL-terminated only because the storage is static and never reused.                                                                                                                 | Same effect; no stale data is possible since each slot is used once. |
| 376, 387, 406, 473, …     | `strcpy`/`strcat` into `char[256]` with no bounds check. `outbase` is ≤ 251 or ≤ 63 bytes, so suffixes (≤ 6 chars) always fit.                                                              | Enforce the same limits; no truncation exists in the C.              |
| 386–388                   | Copy of `SourceName` into `outbase` stops at the first `.`; a leading `.` gives an empty base (files named `_bin.h`).                                                                       | Reproduce.                                                           |
| 462, 466                  | `%d` with `int` counters — plain signed decimal, no padding.                                                                                                                                | Format as signed decimal.                                            |
| 462, 822, 1169            | `%5d` pads line numbers with spaces to width 5; `0x%04x` pads offsets to 4 hex digits (wider values are not truncated).                                                                     | Use width-5 / width-4 zero-padded formatting.                        |
| 603, 618–623              | `strcpy` into 64-byte `.dbg` fields; guarded by the length test at 617 for file names, but `pLabel->Name` is ≤ 127 bytes copied into `Name[64]` → overflow for labels of 64–127 characters. | Define the behavior (truncate or error) after probing the oracle.    |
| 661–668                   | `FullPath[SOURCE_BASE_DIR+SOURCE_NAME]` = 320 bytes holds at most 255+1+63+1 = 320. Exactly fits.                                                                                           | Keep the same limits.                                                |
| 1079                      | `%d` prints an `unsigned int` line number as signed.                                                                                                                                        | Store as `u32`, print as `i32`.                                      |
| 1122–1127                 | `char c` may be signed: bytes ≥ 0x80 are negative and simply fail every range test.                                                                                                         | Treat input as bytes, compare by ASCII range.                        |
| 540–544                   | Host-endian detection; output is always little-endian.                                                                                                                                      | Write little-endian unconditionally.                                 |
| 413, 1286                 | `ProgramImage` is zeroed once; a failed pass-1 write of a word is visible in later artifacts if that index is below the final `CodeOffset`.                                                 | Zero once, not per pass.                                             |
| 767                       | The abort check precedes the read: "Aborting..." is printed even if the 25th error was on the last line of the file.                                                                        | Check before fetching each line, including after the last one.       |
| 435–436                   | `break` on failure skips `ppCleanup`/`DotCleanup`.                                                                                                                                          | Not observable in output.                                            |

## Open questions

1. **Empirical confirmation of the single `Pass` line.** The code prints one summary; `AGENTS.md`
   shows both `Pass 1` and `Pass 2`. Confirm on the oracle for: clean run, pass-1 failure, pass-2-only
   failure (`Not found:` on a label that is never defined). The spec text needs to be reconciled either way.
2. **`.lst` on failure.** The C source leaves a 0-byte (pass-1 failure) or partial (pass-2 failure) `.lst`.
   The compatibility requirement says a failed assembly leaves no artifacts. Needs a decision: match the
   oracle, or delete the file and document the intentional divergence.
3. **`.img` with `-m`:** the C writes a plain `%08x\n` text dump from index 0 — no header, no origin
   field. `AGENTS.md`/`design.md` mention an "exact `.img` header/offset layout"; there is none in the source.
4. **Exact `dirname`/`basename` results** for `/`, `a//b`, `a/`, `./x`, `..`, and empty components on
   macOS vs. glibc, since they feed `SourceName`, `SourceBaseDir`, the default output base, the `.dbg`
   file table and the `-L` path. The `"./."` special case at 616 suggests a platform artifact.
5. **`-I` with an empty argument** (`-I` alone or `-Ic`): what the oracle actually registers.
6. **Label of 64–127 characters with `-d`:** stack overflow in the C; the port needs an explicit rule.
7. **Stream interleaving** when stdout and stderr go to the same pipe: depends on libc buffering, so the
   conformance runner should capture them separately or only compare the merged stream with stdout
   flushed line-by-line. Not determinable from the source.
