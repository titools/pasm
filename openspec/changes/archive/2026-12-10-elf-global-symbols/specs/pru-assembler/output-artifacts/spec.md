# elf-global-symbols — Specs Delta

## MODIFIED Requirements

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
