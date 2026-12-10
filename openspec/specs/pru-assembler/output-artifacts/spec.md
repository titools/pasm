# pru-assembler/output-artifacts Specification

## Purpose

Defines the artifacts the assembler writes and their exact formats as pasm 0.87
produces them: the binaries `.bin` and `.bib`, the image file `.img`, the C
array `_bin.h`, the FreeBasic array `.bi`, the raw listing `.lst`, the
annotated listing `.txt` and the pView debug file `.dbg`. It also fixes when
each file is created, in which order, and what a failed assembly leaves behind.

## Requirements

### Requirement: Single word-indexed program image

The assembler SHALL build every artifact from one array of 32-bit words indexed
by word address, zero-filled before assembly. The word count `N` SHALL be the
next free word address after pass 2, so every array artifact covers addresses
`0` to `N-1`. Words at addresses that were never written - below the first
`.origin`, or inside an `.origin` gap - SHALL be zero.

#### Scenario: Default origin leaves leading zero words

- **WHEN** a program without `.origin` is assembled with `-b` (the default
  origin is word address 8)
- **THEN** `<base>.bin` MUST start with the 32 zero bytes of addresses `0` to
  `7`, followed by the generated words, and `N` MUST count those eight gap words

#### Scenario: Origin gap

- **WHEN** a program emits a word, then sets `.origin 0x100`, then emits
  another word
- **THEN** `N` MUST be `0x101`, addresses `1` to `0xff` MUST be zero in every
  artifact, and the listings MUST show no line for them

### Requirement: Artifacts are written only after a successful assembly

After both passes the assembler SHALL apply one gate: if any error was reported,
or the word count is zero or less, it SHALL write no artifact. The raw listing
`.lst` is the only exception, because it is created before the passes. The
assembler MUST NOT delete any file, so artifacts left by an earlier run stay
untouched after a failed one.

#### Scenario: Error in pass 1

- **WHEN** pass 1 reports an error and `-b -c -l` are given
- **THEN** no artifact other than `<base>.lst` SHALL be created, `<base>.lst`
  SHALL exist and be 0 bytes, and the exit code SHALL be 1

#### Scenario: Error in pass 2

- **WHEN** pass 2 reports an error and `-b -l` are given
- **THEN** `<base>.bin` SHALL NOT be created, and `<base>.lst` SHALL hold the
  lines written up to the failure, an instruction that failed to encode ending
  in `// *** ERROR ***`

#### Scenario: Zero-word program

- **WHEN** a source with no code and no `.origin` (for example an empty file)
  assembles without errors and `-b -l` are given
- **THEN** `<base>.lst` SHALL exist at 0 bytes, no other artifact SHALL be
  created, `Writing Code Image` SHALL NOT be printed, and the exit code SHALL
  be 1

#### Scenario: Stale artifacts are kept

- **WHEN** a successful run is followed by a failing run with the same output
  base
- **THEN** the files written by the successful run SHALL remain on disk,
  unchanged

#### Scenario: Listing file cannot be opened

- **WHEN** `-l` is given and `<base>.lst` cannot be opened
- **THEN** the assembler SHALL stop before running any pass, report
  `Error: Unable to open output file: <base>.lst` on stderr, create no file
  and exit 1

### Requirement: Artifact selection and write order

The assembler SHALL write exactly the artifacts selected by `-c`, `-f`, `-m`,
`-d`, `-L`, `-b`, `-B` and `-e`, in that fixed order regardless of the order of
the flags on the command line. When none of `-b`, `-B`, `-c`, `-m`, `-d`,
`-f`, `-e` is given it SHALL select `-c`. If one artifact cannot be opened, it
SHALL report the error and still write the remaining selected artifacts.

#### Scenario: Fixed write order

- **WHEN** `-B -b -L -d -m -f -c -e` is given, or the same flags in any other
  order
- **THEN** the files MUST be written in this order: `<base>_bin.h`,
  `<base>.bi`, `<base>.img`, `<base>.dbg`, `<base>.txt`, `<base>.bin`,
  `<base>.bib`, `<base>.elf`

#### Scenario: No output flag selects the C array

- **WHEN** none of `-b`, `-B`, `-c`, `-m`, `-d`, `-f`, `-e` is given
- **THEN** `<base>_bin.h` SHALL be written exactly as with `-c`; `-l`, `-L`,
  `-E` and `-z` do not count as output selection

#### Scenario: One output cannot be opened

- **WHEN** `-c -b` is given and `<base>_bin.h` cannot be opened
- **THEN** the assembler SHALL report `Error: Unable to open output file:` with
  that file name, still write `<base>.bin`, and exit 1

### Requirement: Byte order and text conventions

Text artifacts (`.img`, `_bin.h`, `.bi`, `.lst`, `.txt`) SHALL use LF line
endings and lowercase hexadecimal digits, written without newline translation.
`.bin`, `.bib` and `.dbg` SHALL contain raw bytes. The byte order inside every
artifact SHALL be fixed by its format and MUST NOT depend on the host byte
order or on `-E`.

#### Scenario: Big-endian host

- **WHEN** the same program is assembled with `-b -B -m -c -f -d -l -L` on a
  little-endian and on a big-endian host
- **THEN** every artifact SHALL be byte-identical between the two hosts

#### Scenario: Big-endian core flag

- **WHEN** the same program is assembled with and without `-E`
- **THEN** the words SHALL be encoded for the big-endian core and the `.dbg`
  header flag bit 0 SHALL be set, but the byte order used to write each file
  MUST stay the same

### Requirement: Little-endian binary (.bin)

When `-b` is given the assembler SHALL write `<base>.bin` as the image words in
address order, each word as four bytes least-significant byte first, with no
header and no trailer. The file size MUST be `4 * N` bytes.

#### Scenario: Byte order

- **WHEN** the word `0x12345678` is at address `a` in the image
- **THEN** the four bytes at file offset `4 * a` MUST be `78 56 34 12`

#### Scenario: Size

- **WHEN** the image is exactly five words long (`N` = 5)
- **THEN** `<base>.bin` MUST be exactly 20 bytes; the same five instructions
  without `.origin` give `N` = 13 and 52 bytes

### Requirement: Big-endian binary (.bib)

When `-B` is given the assembler SHALL write `<base>.bib` - not `<base>.bin` -
as the image words in address order, each word as four bytes most-significant
byte first, with no header and no trailer. The file size MUST be `4 * N` bytes.

#### Scenario: Byte order and file name

- **WHEN** the word `0x12345678` is at address `a` in the image and `-B` is
  given
- **THEN** `<base>.bib` MUST be written, `<base>.bin` MUST NOT, and the four
  bytes at file offset `4 * a` MUST be `12 34 56 78`

#### Scenario: Both binary flags

- **WHEN** `-b -B` is given
- **THEN** both files SHALL be written and `<base>.bib` MUST be the per-word
  byte-reversed image of `<base>.bin`

### Requirement: Image file (.img)

When `-m` is given the assembler SHALL write `<base>.img` as a text file with
no header, no origin field and no trailer: one line per word address from `0`
to `N-1`, each exactly eight lowercase hexadecimal digits followed by LF. The
file size MUST be `9 * N` bytes.

#### Scenario: Line format

- **WHEN** the image is the three words `0x00000000`, `0x0000abcd` and
  `0xdeadbeef`
- **THEN** `<base>.img` MUST be exactly these 27 bytes: `00000000`, LF,
  `0000abcd`, LF, `deadbeef`, LF

#### Scenario: Origin gap

- **WHEN** a program with `.origin 0x100` is assembled with `-m`
- **THEN** the first 256 lines MUST be `00000000`, no line MUST carry an
  address, and the file MUST be `9 * N` bytes long

### Requirement: C array header (_bin.h)

When `-c` is given the assembler SHALL write `<base>_bin.h` as a C array of the
image words in address order, as lowercase hex constants. The array symbol SHALL
be `PRUcode`, or with `-Cname` the text after `-C` exactly as typed, with
nothing appended.

#### Scenario: File layout

- **WHEN** `-c` writes `N` words with the array symbol `NNN`
- **THEN** the file MUST consist of, in order: LF LF; the three comment lines
  of the next scenario, each followed by LF; LF;
  `const unsigned int NNN[] =  {` followed by LF; for every word except the
  last, five spaces, `0x`, its eight hex digits, `,`, LF; for the last word,
  five spaces, `0x`, its eight hex digits, ` };`, LF LF

#### Scenario: Comment lines

- **WHEN** `<base>_bin.h` is written
- **THEN** the comment lines MUST be exactly these three 72-character lines:
  `/* This file contains the PRU instructions in a C array which are to  */`,
  `/* be downloaded from the host CPU to the PRU instruction memory.     */`
  and `/* This file is generated by the PRU assembler.                       */`

#### Scenario: Array symbol

- **WHEN** `-c` is given without `-C`, and separately with `-c -Cscan_words`
- **THEN** the declaration MUST be `const unsigned int PRUcode[] =  {`, and
  with `-Cscan_words` it MUST be `const unsigned int scan_words[] =  {`

#### Scenario: Single-word image

- **WHEN** `N` is 1
- **THEN** the file MUST contain no `0x...,` line, only one value line ending
  ` };`

### Requirement: FreeBasic array (.bi)

When `-f` is given the assembler SHALL write `<base>.bi` as a FreeBasic array
of the image words in address order, as `&H` hex constants. Its array symbol
SHALL follow the same rule as `_bin.h`: `PRUcode`, or with `-Cname` the text
after `-C` exactly as typed.

#### Scenario: File layout

- **WHEN** `-f` writes `N` words with the array symbol `NNN`
- **THEN** the file MUST consist of, in order: LF LF; the three comment lines
  of the next scenario, each followed by LF; LF;
  `STATIC SHARED AS UINTEGER NNN(...) = { _` followed by LF; for every word
  except the last, two spaces, `&H`, its eight hex digits, `, _`, LF; for the
  last word, two spaces, `&H`, its eight hex digits, ` }`, LF LF

#### Scenario: Comment lines

- **WHEN** `<base>.bi` is written
- **THEN** the comment lines MUST be exactly three 67-character lines:
  `' This file contains the PRU instructions in a FB array which are` plus two
  spaces;
  `' to be downloaded from the host CPU to the PRU instruction memory.`;
  `' This file is generated by the PRU assembler.` plus 21 spaces

### Requirement: Raw listing (.lst)

When `-l` is given the assembler SHALL open `<base>.lst` before pass 1 and
write to it only during pass 2. The file SHALL have no header or trailer and
only three line kinds: label, opcode and legacy `JMP`. Formats below use pasm
`printf` notation: `%s` is the source file basename, `%5d` the line number
right-aligned in five columns, `0x%04x` and `0x%08x` a value as `0x` plus
zero-padded lowercase hex digits, four and eight.

#### Scenario: Label line

- **WHEN** pass 2 parses a line that defines the label `name:` while the next
  free word address is `a` on source line `l`
- **THEN** the listing MUST get the line `%s(%5d) : 0x%04x = Label      : %s:`
  filled with `(basename, l, a, name)`, before any instruction on that line

#### Scenario: Opcode line

- **WHEN** pass 2 emits the word `w` at address `a` on source line `l` for
  mnemonic `m` with operands `o1` to `ok`
- **THEN** the line MUST be `%s(%5d) : 0x%04x = 0x%08x :` filled with
  `(basename, l, a, w)`, then five spaces, `m` left-aligned in eight columns,
  one space, `o1`, and for each further operand `, ` and the operand; if the
  instruction failed to encode (`w` is `0xffffffff`) the line MUST continue
  with two spaces and `// *** ERROR ***`; every line ends with LF

#### Scenario: Instruction without operands

- **WHEN** the listed instruction is `halt`
- **THEN** the line MUST end with `halt` plus five spaces and LF: four padding
  columns of the mnemonic field, then the separator space

#### Scenario: Legacy JMP line

- **WHEN** `-V0` is used and the first label or instruction triggers the
  default origin
- **THEN** the listing MUST get the line
  `%s(%5d) : 0x%04x = 0x%08x :     JMP      #0x9 // Legacy Mode` filled with
  `(basename, l, 8, 0x21000900)`

#### Scenario: Code generated by a dot command

- **WHEN** a dot command generates an instruction, as `.ret` does
- **THEN** the line MUST use the generated text as mnemonic and operands
  (`jmp` with `r30.w0` for `.ret`), and `.codeword n` MUST list with mnemonic
  `.codeword` and operand `n`

#### Scenario: What is and is not listed

- **WHEN** pass 2 processes a multi-word instruction, then dot commands,
  equates, comments, `#include` lines and macro definitions
- **THEN** the multi-word instruction MUST give one line per word, with the
  same line number and consecutive addresses, and the other constructs MUST
  give no line

### Requirement: Annotated source listing (.txt)

When `-L` is given the assembler SHALL write `<base>.txt` after the passes,
with one section per source file in order of first open, each built by
re-reading the source file from disk at that moment. A section SHALL be a
header, the listing lines, then two LF. The listing MUST NOT depend on `-l`.

#### Scenario: Header of a file that generated code

- **WHEN** file number `i` (counting from 1), basename `n`, generated `k` words
- **THEN** its section MUST start with
  `Source File i : 'n' (k Instructions Generated)` followed by LF LF, where `k`
  counts words, not source lines

#### Scenario: Header of a file that generated nothing

- **WHEN** file number `i`, basename `n`, generated no word
- **THEN** its section MUST start with
  `Source File i : 'n' (No Output Generated)` followed by LF LF, and all its
  lines MUST use the no-code prefix

#### Scenario: Source file no longer readable

- **WHEN** a source file cannot be opened at `<dir>/<name>`, where `<dir>` is
  the directory part of its path (`./x.p` for an input typed as `x.p`)
- **THEN** the header MUST be followed by `(File Not Found '<dir>/<name>')` and
  LF LF, and no listing lines for that file

#### Scenario: Code line

- **WHEN** source line `l` generated its first word `w` at address `a`
- **THEN** the listing line MUST be `%5d : 0x%04x 0x%08x :` filled with
  `(l, a, w)`, then one space, the raw text of the source line and LF

#### Scenario: Continuation line

- **WHEN** source line `l` generated more than one word
- **THEN** each further word `w` at address `a` MUST add, in address order, a
  line of six spaces, `: 0x%04x 0x%08x :` filled with `(a, w)`, one space and
  LF - no line number, no source text

#### Scenario: No-code line

- **WHEN** source line `l` generated no word
- **THEN** the listing line MUST be `%5d :` filled with `l`, then 19 spaces,
  then `: ` (colon, space), the raw text of the source line and LF

#### Scenario: Raw source text

- **WHEN** a source line is listed
- **THEN** its bytes MUST be copied unchanged, tabs and bytes above `0x7f`
  included and nothing trimmed; CR (`0x0d`) MUST be dropped and LF (`0x0a`)
  ends the line

#### Scenario: One-line over-run

- **WHEN** a listed source file ends with LF after its last line `n`
- **THEN** the section MUST continue with the no-code prefix of line `n+1`
  (`%5d :` filled with `n+1`, 19 spaces, `: `) and no source text; that prefix
  has no LF of its own, so the two LF ending the section terminate it and the
  section ends with `:`, one space, LF LF

#### Scenario: Last line without LF

- **WHEN** the last line of a listed source file is not terminated by LF
- **THEN** no over-run prefix SHALL be written: the last line's text is left
  unterminated and the two LF ending the section follow it

#### Scenario: Instruction count off by one

- **WHEN** word address `0` holds no generated word, as with the default
  origin, and the main file is listed
- **THEN** the main file's count MUST be one more than the number of words the
  main file generated: the zero-filled word at address `0` is counted for it

#### Scenario: Instructions from an expanded macro

- **WHEN** an instruction is generated by expanding a macro
- **THEN** its words MUST be attributed to the invoking file and the invocation
  line, not to the macro definition

#### Scenario: Source changed during the run

- **WHEN** a source file is changed on disk after it was assembled and before
  the listing is written
- **THEN** the section for that file MUST show the changed text, because the
  listing re-reads the file instead of replaying the assembled lines

### Requirement: Debug file structure

When `-d` is given the assembler SHALL write `<base>.dbg` as four consecutive
parts with no padding between records: a 36-byte header, one 68-byte record per
label, one 64-byte record per source file and one 16-byte record per word.
Every multi-byte integer SHALL be little-endian on disk; the two string fields
SHALL be fixed 64 bytes, NUL-padded, with no length prefix.

#### Scenario: File size

- **WHEN** `L` labels were defined, `F` source files were opened and the word
  count is `N`
- **THEN** `<base>.dbg` MUST be exactly `36 + 68*L + 64*F + 16*N` bytes, in
  the order header, labels, files, code

#### Scenario: Short write

- **WHEN** a write to `<base>.dbg` is short
- **THEN** the assembler SHALL report `Error: File write error` and continue
  with the remaining records

### Requirement: Debug file header

The `.dbg` header SHALL be nine little-endian 32-bit fields at byte offsets 0
to 32 in steps of 4: `FileID`, `LabelCount`, `LabelOffset`, `FileCount`,
`FileOffset`, `CodeCount`, `CodeOffset`, `EntryPoint`, `Flags`. The three
offset fields SHALL be byte positions of the first record of their kind.

#### Scenario: Field values

- **WHEN** `L` labels were defined, `F` source files were opened, the word
  count is `N` and the entry point is `E`
- **THEN** the fields MUST be `FileID` = `0x10150003`, `LabelCount` = `L`,
  `LabelOffset` = 36, `FileCount` = `F`, `FileOffset` = `36 + 68*L`,
  `CodeCount` = `N`, `CodeOffset` = `FileOffset + 64*F`, `EntryPoint` = `E`

#### Scenario: Endianness flag

- **WHEN** `-E` is given, and when it is not
- **THEN** `Flags` MUST be `0x00000001` with `-E` and `0x00000000` without it;
  no other bit SHALL ever be set

#### Scenario: Entry point

- **WHEN** the first `.origin` is `x` and no explicit entry point was set
- **THEN** `EntryPoint` MUST be `x`; with the default origin it MUST be 8

### Requirement: Debug file label records

Each label record SHALL be a little-endian 32-bit word address followed by a
64-byte NUL-padded name. Records SHALL be written in reverse creation order,
most recently created first, and the address SHALL be the word address current
when the label was parsed. Only `name:` labels SHALL be written.

#### Scenario: Order and address

- **WHEN** `a:`, `b:` and `c:` are defined in that order, `a` at address 8 and
  `b` and `c` both at address 9
- **THEN** the records MUST be `c` with address 9, `b` with address 9 and `a`
  with address 8

#### Scenario: What is not a label

- **WHEN** the source defines equates, structs or macros, or `-D` equates are
  given
- **THEN** none of them MUST get a label record, and the `[CommandLine]`
  pseudo-file MUST NOT appear as a label

#### Scenario: Name shorter than the field

- **WHEN** a label name is shorter than 64 bytes
- **THEN** the rest of the 64-byte name field MUST be zero bytes

#### Scenario: Label name of 64 or more characters

- **WHEN** a label whose name is 64 characters or longer is used, with or
  without `-d`
- **THEN** this is undefined behaviour in the oracle (it overruns the 64-byte
  field), so the port rule fixed in `PARITY-CONTRACT.md` applies: the assembler
  MUST report `Label too long`, so that no artifact is written

### Requirement: Debug file source-file records

Each source-file record SHALL be one 64-byte NUL-padded name. One record SHALL
be written per source file in order of first open, the main file first (index
0). The name SHALL be the basename alone when the file's directory is `.` or
`./.`, or when the lengths of directory and basename sum to 64 or more;
otherwise the directory, `/` and the basename.

#### Scenario: Relative and absolute input path

- **WHEN** the assembler is run as `pasm -d x.p`, and separately as
  `pasm -d /abs/x.p`
- **THEN** the first record MUST be `x.p` in the first run and `/abs/x.p` in
  the second

#### Scenario: Included file

- **WHEN** a file is included with a directory part other than `.` or `./.`
- **THEN** its record MUST be that directory, `/`, and its basename

#### Scenario: Name exactly filling the field

- **WHEN** the lengths of a file's directory and basename sum to exactly 63
  (the `/` is not counted)
- **THEN** the record MUST be the 64 joined bytes with no NUL terminator

### Requirement: Debug file code records

The assembler SHALL write one code record per word address from `0` to `N-1`,
each 16 bytes: `u8 Flags`, `u8 Resv8`, `u16 FileIndex`, `u32 Line`,
`u32 AddrOffset`, `u32 CodeWord`. A generated word SHALL carry its own file
index, line, address and word; a gap word SHALL be written as 16 zero bytes.

#### Scenario: Generated word

- **WHEN** a word `w` was generated on line `l` of the file with index `f` at
  address `a`
- **THEN** the record MUST have `Flags` = `0x03`, `FileIndex` = `f`, `Line` =
  `l`, `AddrOffset` = `a` and `CodeWord` = `w`

#### Scenario: Legacy JMP

- **WHEN** `-V0` is used and the default origin applies
- **THEN** the record for address 8 MUST have `Flags` = `0x01` and `CodeWord` =
  `0x21000900`

#### Scenario: File index

- **WHEN** source files are opened during assembly
- **THEN** `FileIndex` MUST be the file's index in order of first open, the
  main file being 0

### Requirement: Artifact determinism

No artifact SHALL contain a time, date, random or pointer value. `.dbg`
source-file records SHALL contain the source paths as the user typed them,
while `.lst` lines and `.txt` headers SHALL use basenames only. The same input,
flags and source file contents MUST give byte-identical artifacts.

#### Scenario: Repeated run

- **WHEN** the same invocation is run twice
- **THEN** every artifact SHALL be byte-identical between the two runs

#### Scenario: Path as typed

- **WHEN** the same source is assembled once as `pasm -d x.p` and once as
  `pasm -d /abs/x.p`
- **THEN** the two `.dbg` files MUST differ only in the source-file record's
  name, and the `.lst` and `.txt` files MUST be identical

### Requirement: ELF object (.elf)

`-e` SHALL write `<base>.elf`: a 64-bit little-endian ELF relocatable object
(`ET_REL`) with `e_machine` `EM_TI_PRU` (144), a `.text` section, and
`.symtab`/`.strtab`/`.shstrtab`. The object SHALL be deterministic across
runs. A label the source declares with `.global` or `.def` SHALL carry the
`STB_GLOBAL` binding in `.symtab`; every other label stays `STB_LOCAL`.

#### Scenario: Header pins the machine

- **WHEN** a program is assembled with `-e`
- **THEN** the file starts with the ELF magic, `EI_CLASS` = `ELFCLASS64`,
  `EI_DATA` = `ELFDATA2LSB`, `e_type` = `ET_REL` and `e_machine` = 144

#### Scenario: Text holds the image

- **WHEN** a two-word program is assembled with `-e`
- **THEN** the `.text` section (`SHT_PROGBITS`, `SHF_ALLOC | SHF_EXECINSTR`)
  contains exactly those two words in little-endian order

#### Scenario: Symbols bind labels and entry

- **WHEN** a program defines a label `start` and an entry point at offset 8
- **THEN** `.symtab` contains LOCAL `start` at address 8 and GLOBAL `__start`
  at the entry point, with `.symtab`'s `sh_info` pointing at the first global;
  no relocations are emitted

#### Scenario: Declared labels bind GLOBAL

- **WHEN** a program defines the label `main` and declares it with
  `.global main` or `.def main`, in either order, and is assembled with `-e`
- **THEN** the `main` symbol in `.symtab` carries `STB_GLOBAL` (`STT_NOTYPE`,
  the `.text` section index, its label address), and `.symtab`'s `sh_info`
  points at the first global symbol

#### Scenario: Undeclared labels stay LOCAL

- **WHEN** a program declares `main` with `.global main` but leaves another
  label `helper` undeclared, and is assembled with `-e`
- **THEN** `helper` stays `STB_LOCAL` and only `main` and `__start` are global

#### Scenario: Declarations without a label have no effect

- **WHEN** a program declares `.global nosuch` where no label `nosuch` exists,
  and is assembled with `-e`
- **THEN** the assembly succeeds, the object carries no `nosuch` symbol, and
  the artifacts are identical to the same source without the declaration

#### Scenario: `.ref` stays acceptance-only

- **WHEN** a program declares `.ref external` with no label `external`, and is
  assembled with `-e`
- **THEN** the assembly succeeds and the object carries no `external` symbol

#### Scenario: Determinism

- **WHEN** the same program is assembled twice with `-e`
- **THEN** both `<base>.elf` files are byte-identical
