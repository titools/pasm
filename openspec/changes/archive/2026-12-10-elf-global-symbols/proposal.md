# Proposal: elf-global-symbols

## Why

The `-e` ELF object already carries every label as a `LOCAL` `NOTYPE` symbol and a `GLOBAL`
`__start` at the entry point, so `pru-ld` can link a program and find its entry. But the
clpru declaration directives `.global`, `.def` and `.ref` are accepted and discarded: a
source written for the TI toolchain says `.global main` and the produced object keeps
`main` `LOCAL`, so a linker or a debugger cannot see the interface the source declares.
The declaration directives are the dialect's symbol-visibility vocabulary; today that
vocabulary is silently lost.

## What Changes

- `.global NAME` and `.def NAME` mark the label `NAME` as a `GLOBAL` symbol in the `.symtab`
  of the `-e` object (binding `STB_GLOBAL` instead of `STB_LOCAL`, same `NOTYPE`, same
  section and address).
- `.ref NAME` stays acceptance-only: it declares an external reference, and pasm has no
  relocation model, so there is nothing to record; the name gets no symbol.
- Declarations that name an unknown label (no such label in the program) are accepted and
  have no effect, like today; only real labels change binding.
- Ordering is irrelevant: a `.global` before or after the label definition selects the same
  symbol; two conflicting declarations (`.global X` twice) are not an error — the last or
  repeated one is the same `GLOBAL`.
- The classic pasm dialect keeps the plain `LOCAL` binding for every label; `__start` stays
  `GLOBAL` at the entry point; the section symbol, the layout and the determinism guarantee
  are unchanged.
- Artifacts other than the `.elf` are untouched: `.bin`, listings, `.dbg` and the console
  stay byte-identical, and the golden corpus is unaffected because no corpus entry uses
  `-e` with `.global`.

## Impact

- Affected specs: `output-artifacts` (the ELF symbol table requirements).
- Affected code: `src/elf.rs` (binding per label), `src/assemble.rs` (the run summary must
  carry the declared-global names next to the labels), `src/dot.rs` (record the declared
  names instead of dropping them).
- The `tests/fixtures/academy/` sources and the recorded corpus assemble identically
  (declarations stay image-neutral); only new `-e` tests pin the `GLOBAL` bindings.
