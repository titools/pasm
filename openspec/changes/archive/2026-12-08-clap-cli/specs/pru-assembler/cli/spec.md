# pru-assembler/cli Specification Delta

## MODIFIED Requirements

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

## REMOVED Requirements

### Requirement: Usage block

**Reason**: the byte-exact pasm usage block is replaced by clap's error
rendering (short usage line per error) and by the real `--help` page, which
documents the same flags in the help layout. The owner accepted this
deviation; the `--help` page is the flag documentation of record.

**Migration**: users who parsed the usage block should switch to
`pasm --help`.

### Requirement: Command-line value length limits

**Reason**: the legacy storage-bound caps (128-byte `-D` names, 256-byte
`-D` values, 256-byte `-C` names, the 8-equates cap and the 251-byte output
base) are removed. Values beyond those bounds are accepted by the CLI and
validated by the library's own rules — a too-long equate name is a normal
pass-1 diagnostic (`Equate name '…' too long`), located at
`[CommandLine]:0:`.

**Migration**: scripts that relied on the cap errors should rely on the
pass-1 diagnostics instead; the exit code stays 1.

## ADDED Requirements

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
