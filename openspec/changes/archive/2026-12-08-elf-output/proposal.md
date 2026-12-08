# ELF output

## Why

pasm 0.87 emits only raw binary artifacts; PRU firmware built with the GNU toolchain
(`pru-gcc`/`pru-ld`) needs an ELF relocatable object to link. Today that conversion is a
hand-rolled script in the consumer's build. The owner requested ELF support as a new
capability (`README.md`, roadmap): `-e` writes `<base>.elf` next to the existing artifacts,
so the classic files keep feeding custom loaders while ELF feeds the linker.

## What Changes

- New flag `-e`: select the ELF relocatable object `<base>.elf`. It counts as an output
  flag (suppresses the `-c` default), participates in flag clusters, and is added to the
  usage block. Existing flags and the drop-in grammar are unchanged.
- New artifact writer: a 64-bit little-endian `ET_REL` object with `EM_TI_PRU` (164 — the
  BFD/LLVM machine number; the owner's earlier guess of 144 is wrong and this change
  records the verification), a `.text` section holding the program words, a `.symtab` with
  every label as a LOCAL `NOTYPE` symbol plus a GLOBAL `__start` at the entry point, and
  `.strtab`/`.shstrtab`. Written last, after `.bib`.
- The writer is hand-rolled in `src/elf.rs` (~200 lines): the layout is fixed and fully
  unit-tested, and the `object` crate's machine enum is not guaranteed to carry
  `EM_TI_PRU` — a dependency would not buy correctness here.
- NOT changed: any existing artifact byte, exit codes, the file-set rule, acceptance of
  programs, the two-pass structure.

## Capabilities

- New Capabilities: none.
- Modified Capabilities:
  - `pru-assembler/cli` — `Output and mode flags` gains `-e`; `Usage block` gains the `e`
    line (console text owned by pasm; the only text edit is the new flag line).
  - `pru-assembler/output-artifacts` — `Artifact selection and write order` gains `-e` and
    `<base>.elf`; new requirement `ELF object (.elf)` pinning the layout.

## Impact

- `src/elf.rs` (new), `src/artifacts.rs` (write order), `src/api.rs` (selection),
  `src/main.rs` (flag, usage), `Cargo.toml` (no new dependencies).
- Tests: unit tests pinning exact ELF bytes in `src/elf.rs`; an integration test in
  `tests/library.rs` writing and re-parsing the object; a CLI unit test for `-e`.
