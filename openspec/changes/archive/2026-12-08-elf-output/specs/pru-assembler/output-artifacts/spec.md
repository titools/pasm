# pru-assembler/output-artifacts Delta

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: ELF object (.elf)

`-e` SHALL write `<base>.elf`: a 64-bit little-endian ELF relocatable object
(`ET_REL`) with `e_machine` `EM_TI_PRU` (164), a `.text` section, and
`.symtab`/`.strtab`/`.shstrtab`. The object SHALL be deterministic across
runs.

#### Scenario: Header pins the machine

- **WHEN** a program is assembled with `-e`
- **THEN** the file starts with the ELF magic, `EI_CLASS` = `ELFCLASS64`,
  `EI_DATA` = `ELFDATA2LSB`, `e_type` = `ET_REL` and `e_machine` = 164

#### Scenario: Text holds the image

- **WHEN** a two-word program is assembled with `-e`
- **THEN** the `.text` section (`SHT_PROGBITS`, `SHF_ALLOC | SHF_EXECINSTR`)
  contains exactly those two words in little-endian order

#### Scenario: Symbols bind labels and entry

- **WHEN** a program defines a label `start` and an entry point at offset 8
- **THEN** `.symtab` contains LOCAL `start` at address 8 and GLOBAL `__start`
  at the entry point, with `.symtab`'s `sh_info` pointing at the first global;
  no relocations are emitted

#### Scenario: Determinism

- **WHEN** the same program is assembled twice with `-e`
- **THEN** both `<base>.elf` files are byte-identical
