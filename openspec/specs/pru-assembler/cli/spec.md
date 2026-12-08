# pru-assembler/cli Specification

## Purpose

Defines the command-line contract of the Rust PRU assembler so that it is a
drop-in replacement for TI pasm 0.87: the accepted flag syntax, console
output, output-file naming, diagnostic rendering, the files left on disk
and the exit codes.

## Requirements

### Requirement: Invocation and positional arguments

The assembler SHALL be invoked as
`pasm [-V#EBbcmLldfz] [-Idir] [-Dname[=value]] [-Cname] InFile [OutFileBase]`.
The arguments are parsed by `clap`: `InFile` is required, `OutFileBase` is
optional, and a third positional SHALL be rejected as an unexpected argument.
Unlike pasm 0.87, flag validation does not wait for the positional scan: an
unknown flag is an error even when the positionals are well-formed.

#### Scenario: Third positional argument

- **WHEN** the assembler is invoked as `pasm -q a.p out extra` — an unknown
  flag plus a third positional
- **THEN** clap's unexpected-argument error for `-q` wins over the
  positional count: stderr carries that error, the exit code is 1 and no
  file is created (a deviation from pasm 0.87, where the third positional
  won)

#### Scenario: No arguments at all

- **WHEN** the assembler is invoked as `pasm` with no arguments
- **THEN** clap reports the missing required `InFile`, the exit code is 1 and
  no file is created

#### Scenario: Flags but no input file

- **WHEN** the assembler is invoked as `pasm -V3 -b`
- **THEN** clap reports the missing required `InFile`, the exit code is 1 and
  no file is created

#### Scenario: Empty argument is a positional

- **WHEN** the assembler is invoked as `pasm "" prog.p`
- **THEN** the empty argument is taken as `InFile` and fails to open

#### Scenario: Bare dash is ignored

- **WHEN** the assembler is invoked as `pasm - prog.p`
- **THEN** `-` is taken as `InFile` (a deviation from pasm 0.87, which
  ignored it) and fails to open

### Requirement: Flag cluster syntax

Valueless flags SHALL be combinable into one cluster: `-bBm` sets all three.
`-I`, `-D`, `-C` and `-V` take the rest of the cluster as their attached value
(`-bIinc` sets `-b` and the include directory `inc`); a repeated valueless
flag in a cluster is harmless (`-bcc` is `-bc`). Flag letters are matched
case-sensitively. `--help` SHALL be the only long option, and no version
option SHALL exist.

#### Scenario: Cluster is equivalent to separate flags

- **WHEN** the assembler is invoked as `pasm -bBcm prog.p out`
- **THEN** it behaves exactly as `pasm -bB -c -m prog.p out`; a version
  digit cannot ride in the cluster (see the `-V` scenario below), so that
  combination is written `-V3 -bcm`

#### Scenario: Flag letters are case-sensitive

- **WHEN** the assembler is invoked as `pasm -bB prog.p out`
- **THEN** `out.bin` and `out.bib` are both written; `-b` is not `-B`, and
  `-l` is not `-L`

#### Scenario: Value runs to the end of the cluster

- **WHEN** the assembler is invoked as `pasm -bIinc prog.p`
- **THEN** `-b` is set and the include directory is `inc`; `n` and `c` are
  not read as flags

#### Scenario: -V takes one byte and the cluster continues

- **WHEN** the assembler is invoked as `pasm -V3x prog.p`
- **THEN** it fails with the invalid-value error for `3x` — `-V` consumes
  the whole cluster remainder (a deviation from pasm 0.87, which read `3`
  and then the flag `x`); combine as `-V3 -x` instead

#### Scenario: A repeated valueless flag is harmless

- **WHEN** the assembler is invoked as `pasm -bcc prog.p out`
- **THEN** it behaves exactly as `pasm -bc prog.p out`

### Requirement: Output and mode flags

`-b`, `-B`, `-c`, `-m`, `-l`, `-L`, `-d`, `-f` and `-e` SHALL each select exactly
one artifact kind, and `-E` and `-z` no artifact; every combination SHALL be
accepted. `-E` SHALL select a big-endian core: it changes instruction
encoding (see `pru-assembler/isa-encoding`) and sets the big-endian flag in
the `.dbg` header, but does not change the byte order of any artifact file.

#### Scenario: Big-endian core flag

- **WHEN** the same source is assembled as `pasm -V3 -b -E prog.p` and as
  `pasm -V3 -b prog.p`
- **THEN** both runs write `prog.bin` in little-endian byte order, holding
  the words encoded for the selected core

#### Scenario: ELF output flag

- **WHEN** `pasm -V3 -e prog.p out` runs
- **THEN** `out.elf` is written, and `-e` alone suppresses the `-c` default
  the same way `-b` does

### Requirement: Core version selection

`-V0`, `-V1`, `-V2` and `-V3` SHALL select core version V0, V1, V2 and V3
for instruction acceptance and encoding (see `pru-assembler/isa-encoding`).
When no core flag is given, V1 SHALL be the default. The version may be
attached (`-V3`) or space-separated (`-V 3`). A value that is not `0`-`3`
SHALL fail with the invalid-value error
`invalid value '<value>' for '-V <0-3>': expected a core version 0-3, got '<value>'`.

#### Scenario: Explicit core version

- **WHEN** the assembler is invoked as `pasm -V3 -b program.p out`
- **THEN** core version V3 is selected and `out.bin` is written

#### Scenario: Default core version

- **WHEN** the assembler is invoked as `pasm -b program.p`
- **THEN** it behaves exactly as `pasm -V1 -b program.p`

#### Scenario: Missing or invalid version digit

- **WHEN** the assembler is invoked as `pasm -V -b program.p` or as
  `pasm -V9 -b program.p`
- **THEN** the first fails with clap's requires-a-value error and the second
  with the invalid-value error for `9`; the exit code is 1 and no file is
  created

### Requirement: Core version aliases and mutual exclusion

`-x` SHALL be an alias for `-V0` and `-X` for `-V2`. At most one of `-V#`,
`-x` and `-X` SHALL be accepted per invocation; a second one SHALL fail with
clap's conflict error naming both arguments, and a repeated `-V#` SHALL fail
with clap's cannot-be-used-multiple-times error.

#### Scenario: Undocumented aliases

- **WHEN** the assembler is invoked as `pasm -x -b program.p` (or with `-X`)
- **THEN** it selects core version V0 (or V2) and produces the same
  artifacts as `-V0` (or `-V2`)

#### Scenario: -x after -V

- **WHEN** the assembler is invoked as `pasm -V3 -x program.p`
- **THEN** stderr carries clap's conflict error `-V <0-3>` with `-x`, the
  exit code is 1 and no file is created

#### Scenario: -V after -x

- **WHEN** the assembler is invoked as `pasm -x -V3 program.p`
- **THEN** clap reports the conflict between `-x` and `-V <0-3>`, the exit
  code is 1 and no file is created

#### Scenario: Same core flag twice

- **WHEN** the assembler is invoked as `pasm -V3 -V3 program.p`
- **THEN** it fails with clap's cannot-be-used-multiple-times error for
  `-V <0-3>`

#### Scenario: Digit check precedes the duplicate check

- **WHEN** the assembler is invoked as `pasm -V3 -V9 program.p`
- **THEN** it fails with the cannot-be-used-multiple-times error — the
  duplicate is detected before the second value is parsed

### Requirement: Unknown flags

An unknown short flag letter, or any long option other than `--help`, SHALL
fail with clap's unexpected-argument error naming the argument, followed by
clap's short usage line and the `--help` hint.

#### Scenario: Unknown flag letter

- **WHEN** the assembler is invoked as `pasm -q program.p`
- **THEN** stderr carries clap's unexpected-argument error for `-q`, stdout
  carries only the banner, the exit code is 1 and no file is created

#### Scenario: No help option and no long options

- **WHEN** the assembler is invoked as `pasm --foo program.p`
- **THEN** stderr carries clap's unexpected-argument error for `--foo`, the
  exit code is 1 and no file is created

### Requirement: Command-line error handling

Every command-line parse error (unknown flag, bad core value, a conflicting
core flag, a third positional, missing `InFile`) SHALL abort before any file
is opened. The error text SHALL be clap's rendering on stderr — except
`-h`/`--help`, which print clap's help on stdout — stdout SHALL get only the
banner, the exit code SHALL be 1 and no file SHALL be created.

#### Scenario: Flag error framing

- **WHEN** any command-line parse error is raised
- **THEN** stderr carries clap's error and short usage line, and stdout is
  exactly the banner

#### Scenario: No pass runs after a command-line error

- **WHEN** the assembler is invoked as `pasm -q program.p`
- **THEN** no `Pass` line is printed and no artifact or listing file is
  created

### Requirement: Include search directories

`-I DIR` SHALL add `DIR` to the `#include` search path after removing all
trailing `/` characters. Repeated `-I` options SHALL all be added, in the
order given on the command line. The value may be attached (`-Idir`),
space-separated (`-I dir`) or `=`-separated (`-I=dir`, with the leading `=`
stripped) — the space and `=` forms are documented deviations from pasm 0.87.

#### Scenario: Include directories in option order

- **WHEN** the assembler is invoked as `pasm -Iinc -Ilib/inc program.p`
- **THEN** the include search path is `inc`, then `lib/inc`

#### Scenario: Trailing slashes are removed

- **WHEN** the assembler is invoked as `pasm -Iinc/// program.p`
- **THEN** the registered include directory is `inc`

#### Scenario: Space-separated and equals-separated forms

- **WHEN** the assembler is invoked as `pasm -I dir program.p` or as
  `pasm -I=dir program.p`
- **THEN** the registered include directory is `dir` in both cases

### Requirement: Command-line equates

`-Dname` SHALL define equate `name` as 1, and `-Dname=value` as `value`;
the name runs up to the first `=` and its characters are not validated by
the CLI. There is no per-invocation equate cap. The equates SHALL be
re-created at the start of every pass, and a diagnostic about one SHALL be
located at `[CommandLine]:0:`. Equate names beyond the `#define` name bound
SHALL be rejected by the library as a normal pass-1 diagnostic
(`Equate name '…' too long`).

#### Scenario: Define with a value

- **WHEN** the assembler is invoked as `pasm -DVER=3 -b program.p` and the
  source uses `VER` in an expression
- **THEN** `VER` evaluates to 3

#### Scenario: Define without a value

- **WHEN** the assembler is invoked as `pasm -DVER -b program.p` and the
  source uses `VER` in an expression
- **THEN** `VER` evaluates to 1

#### Scenario: Too many equates

- **WHEN** the assembler is invoked with nine `-D` options
- **THEN** all nine are defined (a deviation from pasm 0.87's cap of 8)

#### Scenario: Equate diagnostic location

- **WHEN** a command-line equate causes an error during a pass
- **THEN** the diagnostic is prefixed `[CommandLine]:0: `

### Requirement: C-array symbol name

`-Cname` SHALL set the symbol declared in the `-c` and `-f` outputs to
`name` exactly as given, with nothing appended; without `-C` the symbol
SHALL be `PRUcode`. Unlike pasm 0.87, a repeated `-C` SHALL keep the last
occurrence.

#### Scenario: Named C array

- **WHEN** the assembler is invoked as `pasm -c -Cscan_words program.p out`
- **THEN** `out_bin.h` declares the array as `scan_words`

#### Scenario: Default C array name

- **WHEN** the assembler is invoked as `pasm -c program.p out`
- **THEN** `out_bin.h` declares the array as `PRUcode`

#### Scenario: Repeated -C keeps the tail of the earlier name

- **WHEN** the assembler is invoked as `pasm -c -Cabc -CX program.p out`
- **THEN** `out_bin.h` declares the array as `X`

### Requirement: Debug trace

`-z` SHALL make the assembler emit its debug trace on stdout through `tracing`;
the wording, format and position of the trace lines MAY differ from pasm 0.87
(see `PARITY-CONTRACT.md`). `-z` SHALL NOT change any artifact, the other
console lines, stderr or the exit code.

#### Scenario: Debug trace leaves artifacts unchanged

- **WHEN** the same source is assembled with and without `-z`
- **THEN** both runs produce byte-identical artifacts and the same exit
  code, and the `-z` run additionally writes trace output to stdout

#### Scenario: No trace by default

- **WHEN** the assembler is invoked without `-z`
- **THEN** no trace line appears on stdout or stderr

### Requirement: Default output selection

When none of `-b`, `-B`, `-c`, `-m`, `-d` and `-f` is given, the C-array
output SHALL be selected as if `-c` had been given, and stdout SHALL get
`Note: Using default output '-c' (C array *_bin.h)` followed by an empty
line, before the `Pass` line. `-l`, `-L`, `-E` and `-z` alone SHALL NOT
suppress this default.

#### Scenario: No output flag selects the C array

- **WHEN** the assembler is invoked as `pasm program.p`
- **THEN** `program_bin.h` is written and stdout contains the `Note:` line

#### Scenario: Listing and mode flags do not count as output

- **WHEN** the assembler is invoked as `pasm -lLEz program.p`
- **THEN** stdout contains the `Note:` line and `program.lst`,
  `program.txt` and `program_bin.h` are all written

#### Scenario: Explicit output flag suppresses the note

- **WHEN** the assembler is invoked as `pasm -b program.p`
- **THEN** stdout contains no `Note:` line and only `program.bin` is
  written

### Requirement: Explicit output base

An explicit `OutFileBase` SHALL be used verbatim as the base of every
artifact name. It SHALL be rejected with `Error: Outfile name too long`
when longer than 251 characters, and with `Error: Outfile should be
basename only - no '.'` when it contains a `.` that is not immediately
followed by another `.`. Both errors exit 1 before the input is opened.

#### Scenario: Explicit output base

- **WHEN** the assembler is invoked as `pasm -V3 -b program.p out`
- **THEN** the binary artifact is written to `out.bin`

#### Scenario: Single dot is rejected

- **WHEN** the assembler is invoked as `pasm -b program.p .` or as
  `pasm -b program.p ./out`
- **THEN** stderr carries `Error: Outfile should be basename only - no '.'`
  followed by an empty line, the exit code is 1 and no file is created

#### Scenario: Double dot is accepted

- **WHEN** the assembler is invoked as `pasm -b program.p ../build/out` or
  as `pasm -b program.p ..`
- **THEN** the binary artifact is written to `../build/out.bin` or to
  `...bin`, respectively

#### Scenario: Output base length limit

- **WHEN** the output base is 251 characters long, or 252 characters long
- **THEN** the first is accepted, and the second fails with stderr
  `Error: Outfile name too long` followed by an empty line, exit code 1
  and no file created

#### Scenario: Length check precedes opening the input

- **WHEN** the assembler is invoked as `pasm -b missing.p` with a
  252-character output base
- **THEN** the only diagnostic is `Error: Outfile name too long`

### Requirement: Default output base

Without `OutFileBase`, the base SHALL be the basename of `InFile` cut at
its first `.`: not the typed path, and not merely the extension removed.
The base carries no directory component, so artifacts SHALL be created in
the current directory.

#### Scenario: Directory of the input is not used

- **WHEN** the assembler is invoked as `pasm -b dir/prog.p`
- **THEN** the binary artifact is written to `prog.bin` in the current
  directory

#### Scenario: Cut at the first dot

- **WHEN** the assembler is invoked as `pasm -b prog.v2.p`
- **THEN** the binary artifact is written to `prog.bin`

#### Scenario: Leading dot gives an empty base

- **WHEN** the assembler is invoked as `pasm -c .hidden.p`
- **THEN** the C-array artifact is written to `_bin.h`

#### Scenario: No dot in the input name

- **WHEN** the assembler is invoked as `pasm -b prog`
- **THEN** the binary artifact is written to `prog.bin`

### Requirement: Artifact file names

Each requested artifact SHALL be named `<base>` plus its suffix: `-c` gives
`<base>_bin.h`, `-f` `<base>.bi`, `-m` `<base>.img`, `-d` `<base>.dbg`,
`-L` `<base>.txt`, `-b` `<base>.bin`, `-B` `<base>.bib`, `-l` `<base>.lst`.
Flags are independent: every requested file is written, and `-L` does not
depend on `-l`. Artifact contents are specified in
`pru-assembler/output-artifacts`.

#### Scenario: All output flags

- **WHEN** the assembler is invoked as `pasm -V3 -bBcmLldf prog.p out`
- **THEN** exactly `out.bin`, `out.bib`, `out.img`, `out.bi`, `out.dbg`,
  `out.lst`, `out.txt` and `out_bin.h` are created

#### Scenario: Annotated listing without raw listing

- **WHEN** the assembler is invoked as `pasm -L prog.p out`
- **THEN** `out.txt` and `out_bin.h` are written and `out.lst` is not

### Requirement: Banner

Every invocation SHALL write the banner to stdout first, unconditionally, before
the command line is parsed: `\n\npasm <version>\n\n`, where `<version>` is the
package version. It SHALL carry no copyright line and no reference to TI — the
oracle's `Copyright (C) 2005-2013 by Texas Instruments Inc.` is not reproduced
(an acceptable difference in `PARITY-CONTRACT.md`).

#### Scenario: Banner on a successful run

- **WHEN** a valid program is assembled
- **THEN** stdout begins with an empty line, an empty line, `pasm <version>`
  and an empty line, and nothing else precedes the `Note:` or `Pass` line

#### Scenario: Banner on a failed invocation

- **WHEN** the assembler is invoked as `pasm -q a.p`
- **THEN** stdout is exactly the banner and nothing else

### Requirement: Pass summary line

After the passes, exactly one line `\nPass N : E Error(s), W Warning(s)\n\n`
SHALL be written to stdout, where `N` is the last pass that ran (1 or 2).
`E` and `W` SHALL be the error and warning counts accumulated over every
pass that ran; they are never reset between passes. A `Pass 1 :` line
appears only when pass 1 ended with errors, and then no `Pass 2 :` line
exists.

#### Scenario: Successful assembly prints one summary

- **WHEN** a program with an explicit `.origin` assembles with no errors or
  warnings
- **THEN** stdout contains `\nPass 2 : 0 Error(s), 0 Warning(s)\n\n` and no
  `Pass 1` line

#### Scenario: Pass 1 failure

- **WHEN** the only diagnostic of a run is an error detected in pass 1
  (for example an unrecognized dot command)
- **THEN** stdout contains `\nPass 1 : 1 Error(s), 0 Warning(s)\n\n` and no
  `Pass 2` line

#### Scenario: Counters are cumulative

- **WHEN** a program triggers one warning in pass 1 and no errors
- **THEN** stdout contains `\nPass 2 : 0 Error(s), 1 Warning(s)\n\n`

### Requirement: Writing Code Image line

When the run has no errors and at least one word was emitted, stdout SHALL
get `Writing Code Image of N word(s)` followed by an empty line, directly
after the `Pass` line and before any artifact is written. `N` SHALL be the
image length in words: highest written word index plus one, zero-filled
gaps included. The line SHALL be absent otherwise.

#### Scenario: Word count in the message

- **WHEN** a program of 5 words is assembled with `-b`
- **THEN** stdout ends with
  `\nPass 2 : 0 Error(s), 0 Warning(s)\n\nWriting Code Image of 5 word(s)\n\n`

#### Scenario: Origin gap counts

- **WHEN** a program with `.origin 1` and one instruction is assembled
- **THEN** the message reads `Writing Code Image of 2 word(s)`

### Requirement: Console output of a successful run

On a successful run without `-z`, stdout SHALL consist of, in this order: the banner;
the default-output `Note:` line (only when defaulted); the `Pass` line; the `Writing
Code Image` line. Warnings and errors SHALL go to stderr only. With `-z`, trace lines
MAY be interleaved anywhere; the four lines above MUST still appear, in this order.

#### Scenario: Default invocation

- **WHEN** a clean 5-word program with an explicit `.origin` is assembled
  as `pasm program.p`
- **THEN** stdout is exactly the text below and stderr is empty:

  ```
  <banner>
  Note: Using default output '-c' (C array *_bin.h)

  Pass 2 : 0 Error(s), 0 Warning(s)

  Writing Code Image of 5 word(s)

  ```

#### Scenario: Explicit output flag

- **WHEN** the same program is assembled as `pasm -b program.p`
- **THEN** stdout is the banner, then an empty line, `Pass 2 : 0 Error(s),
0 Warning(s)`, an empty line, `Writing Code Image of 5 word(s)` and an
  empty line, with no `Note:` line

### Requirement: Offset changed between passes

When the word count at the end of pass 2 differs from the end of pass 1,
the assembler SHALL write `Error: Offset changed between pass 1 and pass 2`
to stderr as a single line, with no location prefix and no empty line,
before the `Pass` line. The error SHALL be counted in the `Pass` line and
SHALL force exit code 1.

#### Scenario: Offset mismatch

- **WHEN** a program emits a different number of words in pass 2 than in
  pass 1
- **THEN** stderr contains the line `Error: Offset changed between pass 1
and pass 2`, that error is included in the `Pass 2` counts, no `Writing
Code Image` line is printed and the exit code is 1

### Requirement: Diagnostic rendering

Diagnostics SHALL keep their streams: `Error`, `Warning` and `Fatal Error` on stderr,
`Note:` on stdout; an aborted run SHALL print `Aborting...` on stderr and stop. Rendering
never alters artifacts, the banner, the summary line, or the exit code.

Rendering SHALL be rustc-style and the only format: level and message, a `-->` line, the
source line, a caret span, notes grouped, colors only on a terminal. The caret span SHALL
be token-granular — the operand's token range, not the whole line.

#### Scenario: Located error uses the basename

- **WHEN** line 2 of `dir/prog.p` contains an unrecognized dot command and the run is
  captured through a pipe
- **THEN** stderr contains the level and message, a `-->` line naming `prog.p:2:<column>`
  of the offending token, and the source line with a caret span over that token, with no
  ANSI color escapes

#### Scenario: Located warning

- **WHEN** the only instruction of a program without `.origin` is on line 1
- **THEN** stderr contains the level, the message and a span over the instruction token on
  line 1

#### Scenario: Driver-level error

- **WHEN** the assembler is invoked as `pasm -b missing.p`
- **THEN** stderr renders a `Fatal Error` diagnostic naming `missing.p` without a snippet,
  stdout is exactly the banner, the exit code is 1 and no file is created

#### Scenario: Error cap

- **WHEN** a run reaches 25 errors
- **THEN** assembly stops, stderr contains the line `Aborting...` and the exit code is 1

#### Scenario: Colors only on a terminal

- **WHEN** the same program is assembled with stderr redirected to a file and then attached
  to a terminal
- **THEN** the redirected run contains no ANSI color escapes and the terminal run does

#### Scenario: Artifacts are untouched by rendering

- **WHEN** the same program is assembled twice with `-b -l`, once with the renderer writing
  to a pipe and once to a terminal
- **THEN** `.bin` and `.lst` are byte-identical between the two runs

### Requirement: Exit code

The exit code SHALL be 0 only when both passes complete with zero errors and
at least one word was emitted. It SHALL be 1 in every other case: a
command-line error, an input or `.lst` file that cannot be opened, errors
in either pass, an offset mismatch, a program with zero words, and any
output file that cannot be opened.

#### Scenario: Clean source exits zero

- **WHEN** a non-empty source assembles without errors
- **THEN** the assembler exits 0

#### Scenario: Errors exit one

- **WHEN** the source contains an error
- **THEN** the assembler exits 1

#### Scenario: Zero-word program exits one

- **WHEN** a source file without any instruction or `.origin` is assembled
  with `-b`
- **THEN** stdout has the `Pass 2 : 0 Error(s), 0 Warning(s)` line and no
  `Writing Code Image` line, no artifact is written and the exit code is 1

#### Scenario: Missing input exits one

- **WHEN** `InFile` cannot be opened
- **THEN** the exit code is 1

### Requirement: Files left by a failed assembly

A failed assembly SHALL leave the disk exactly as pasm 0.87 does. With `-l`,
`<base>.lst` is created before the passes and stays behind: empty when
pass 1 fails or no word is emitted, or holding the pass-2 listing up to the
failing line when pass 2 fails. No other artifact is created on failure,
and nothing is ever deleted.

#### Scenario: Pass 1 error

- **WHEN** a source with a pass-1 error is assembled as `pasm -b -c -l
prog.p`
- **THEN** `prog.lst` exists and is 0 bytes, and neither `prog.bin` nor
  `prog_bin.h` is created

#### Scenario: Pass 2 error

- **WHEN** a source with an error detected only in pass 2 is assembled as
  `pasm -l prog.p`
- **THEN** `prog.lst` holds the listing lines written up to the failure,
  including the `// *** ERROR ***` marker on the failing line

#### Scenario: Zero-word program

- **WHEN** a source file without any instruction or `.origin` is assembled
  as `pasm -l -b prog.p`
- **THEN** `prog.lst` exists and is 0 bytes, and `prog.bin` is not created

#### Scenario: Earlier artifacts are not removed

- **WHEN** a failed assembly runs in a directory holding artifacts from an
  earlier successful run
- **THEN** those earlier files are still present and unchanged

### Requirement: Listing file cannot be opened

If `<base>.lst` cannot be opened, the assembler SHALL stop before pass 1:
stderr SHALL get `Error: Unable to open output file: <base>.lst` followed by
an empty line, no `Pass` line SHALL be printed, the exit code SHALL be 1 and
no other artifact SHALL be created.

#### Scenario: Raw listing is unwritable

- **WHEN** `-l` is given and `<base>.lst` cannot be created
- **THEN** stdout carries the banner and the optional `-z` and `Note:`
  lines only, stderr carries
  `Error: Unable to open output file: prog.lst` and an empty line, and the
  exit code is 1

### Requirement: Other output files cannot be opened

When any artifact other than `.lst` cannot be opened, the assembler SHALL
report `Error: Unable to open output file: <name>` followed by an empty
line on stderr, after the `Writing Code Image` line, and SHALL still write
the remaining requested artifacts; the exit code SHALL be 1. Artifacts SHALL
be attempted in the fixed order `_bin.h`, `.bi`, `.img`, `.dbg`, `.txt`,
`.bin`, `.bib`, regardless of flag order.

#### Scenario: One unwritable output does not block the others

- **WHEN** `-c -b` are given and `<base>_bin.h` cannot be created
- **THEN** the error names `<base>_bin.h`, `<base>.bin` is still written
  and the exit code is 1

#### Scenario: Fixed order independent of flag order

- **WHEN** `-b -c` are given and neither `<base>_bin.h` nor `<base>.bin`
  can be created
- **THEN** the `_bin.h` error is reported before the `.bin` error

### Requirement: Deterministic output

For the same command line (paths as typed), the same source bytes and the
same assembler version, the assembler SHALL produce byte-identical
artifacts and the same stdout, stderr and exit code on every run and on
macOS arm64, Linux x86_64 and Linux aarch64. Text output SHALL use LF line
endings and `.dbg` SHALL always be little-endian. Only the content of each
stream is defined, not its interleaving with the other.

#### Scenario: Repeated runs are identical

- **WHEN** the same source is assembled twice with the same flags and the
  same paths
- **THEN** all artifacts, stdout, stderr and the exit code are
  byte-identical between the runs

#### Scenario: Cross-platform identity

- **WHEN** the same invocation is run on macOS arm64, Linux x86_64 and
  Linux aarch64
- **THEN** all artifacts are byte-identical on the three hosts

### Requirement: Exact parser behaviour on malformed invocations

The CLI SHALL parse exactly as pasm 0.87 does, with no accepted deviations:
values for `-I`, `-D` and `-C` MUST be attached to the option letter, a leading
`=` is part of the value, and `-V` consumes exactly one digit before the
cluster continues. Each case SHALL be pinned by a unit test.

#### Scenario: Space-separated value is a positional

- **WHEN** the assembler is invoked as `pasm -I inc prog.p`
- **THEN** the include directory is empty and `inc` is `InFile`, and `prog.p`
  is `OutFileBase`, exactly as pasm 0.87 does

#### Scenario: Leading equals sign stays in the value

- **WHEN** the assembler is invoked as `pasm -I=dir prog.p`
- **THEN** the include directory is `=dir`

#### Scenario: Two-digit core version

- **WHEN** the assembler is invoked as `pasm -V34 prog.p`
- **THEN** V3 is selected, the `4` is reported as `Unknown flag '4'`, the usage
  block follows, and the exit code is 1

### Requirement: Help option

`-h` and `--help` SHALL print clap's generated help — the flag list with one
line per flag — to stdout and exit 0. pasm 0.87 had no help option; this is
a documented deviation.

#### Scenario: Help exits successfully

- **WHEN** the assembler is invoked as `pasm -h` or as `pasm --help`
- **THEN** stdout carries the help page, the exit code is 0 and no file is
  created

#### Scenario: Help after the banner

- **WHEN** the assembler is invoked as `pasm --help`
- **THEN** stdout starts with the `pasm <version>` banner, followed by the
  help page
