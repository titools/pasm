# Design: elf-output

## Context

The consumer builds PRU firmware with the GNU toolchain, which links ELF objects; pasm 0.87
emits only raw binaries. The owner added ELF output to the roadmap. This change adds `-e`
and a hand-rolled writer.

## Decisions

### 1. `EM_TI_PRU` = 164

The owner's early note guessed 144. The machine number is **164** (`0xA4`): binutils
defines `EM_TI_PRU 164` ("TI Programmable Realtime Unit") when adding PRU support, and
LLVM's `ELF.h` carries the same value. Recorded here as the verification the roadmap asked
for; the spec pins 164.

### 2. Object shape: `ET_REL`, 64-bit, little-endian

- `e_type = ET_REL (1)`: a relocatable object, linkable by `pru-ld`.
- `e_machine = 164`; `e_flags = 0` (the PRU ABI defines no object flags we need).
- `e_entry` = the run's entry point (`EntryPoint`: 8 by default or `.entrypoint`); for
  `ET_REL` this is advisory, but it costs nothing and helps `objdump`.
- Sections: `.text` (`PROGBITS`, `ALLOC|EXECINSTR`, align 4) with the words in
  little-endian order; `.symtab`/`.strtab`; `.shstrtab`. No program headers, no
  relocations — pasm resolves every reference in pass 2.

### 3. Symbols: labels LOCAL, `__start` GLOBAL

Labels become `LOCAL NOTYPE` symbols at their word addresses: they document the image and
survive `objdump -t`, while staying collision-free when several objects link together. The
entry point becomes `GLOBAL NOTYPE __start` at `EntryPoint` — the generic GNU ld default
entry name — so `pru-ld --entry` is unnecessary. `.symtab`'s `sh_info` is the first global
index (null, section symbol, labels, `__start`).

### 4. Hand-rolled writer, no `object` crate

The whole object is five sections with fully known sizes; the writer is ~200 lines of
offset math over `BufWriter`. The `object` crate would add a dependency and still force us
to reach for its low-level ELF builder, because its high-level `Object` API may not carry
`EM_TI_PRU` in its `Machine` enum. Decision: hand-rolled, unit-tested against exact bytes
(magic, class, machine, section table, symbol table), streaming through `BufWriter` like
the other writers.

### 5. Flag and placement

`-e` (lowercase; `-E` is taken by the big-endian core) joins the output-flag set: it
suppresses the `-c` default, participates in clusters, and is documented in the usage block
— the one usage-text edit, console text being ours. `.elf` is written last, after `.bib`.

## Risks

- Consumers expect a specific symbol for the entry: `__start` is the generic ld default;
  if the PB2 build needs another name, a follow-up change adds a flag.
- Labels of 64+ bytes cannot exist (rejected by the engine), so `.strtab` stays well-formed.

## Migration plan

Writer first (pure function over `RunSummary`), then flag wiring, then docs. Existing
artifacts are untouched: without `-e` nothing changes on disk.
