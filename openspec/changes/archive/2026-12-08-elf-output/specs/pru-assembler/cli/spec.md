# pru-assembler/cli Delta

## MODIFIED Requirements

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

### Requirement: Usage block

Whenever the usage is shown it SHALL be pasm 0.87's text with this
repository's one addition — the `e` line for the ELF object — on stderr, with
`%s` replaced by the invocation name (`argv[0]` cut after its last `/` or
`\`). Two lines of the `I` description end with a trailing space. It is shown
for missing arguments, a missing `InFile`, a third positional, and after every
command-line error message.

#### Scenario: Usage block text

- **WHEN** the assembler is invoked as `pasm` from a binary named `pasm`
- **THEN** stderr is exactly this text:

  ```
  Usage: pasm [-V#EBbcemLldfz] [-Idir] [-Dname=value] [-Cname] InFile [OutFileBase]

      V# - Specify core version (V0,V1,V2,V3). (Default is V1)
      E  - Assemble for big endian core
      B  - Create big endian binary output (*.bib)
      b  - Create little endian binary output (*.bin)
      c  - Create 'C array' binary output (*_bin.h)
      m  - Create 'image' binary output (*.img)
      L  - Create annotated source file style listing (*.txt)
      l  - Create raw listing file (*.lst)
      d  - Create pView debug file (*.dbg)
      f  - Create 'FreeBasic array' binary output (*.bi)
      e  - Create ELF relocatable object (*.elf)
      z  - Enable debug messages
      I  - Add the directory dir to search path for
           #include <filename> type of directives (where
           angled brackets are used instead of quotes).

      D  - Set equate 'name' to 1 using '-Dname', or to any
           value using '-Dname=value'
      C  - Name the C array in 'C array' binary output
           to 'name' using '-Cname'

  ```

#### Scenario: Invocation name in the usage line

- **WHEN** the assembler is run as `/opt/tools/pasm -q a.p`
- **THEN** the usage line starts with `Usage: pasm [`
