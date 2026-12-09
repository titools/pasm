# Tasks: elf-global-symbols

- [ ] 1. Engine records declarations
  - [ ] 1.1 `DotRequest::DeclareGlobal { name }` in `src/dot.rs`; `.global`/`.def`
    emit it per operand; `.ref` keeps `DotResult::Done` — and verify: a unit test
    in `dot.rs` asserts the request carries every operand name
  - [ ] 1.2 `assemble.rs` handles the request into `declared_global: Vec<String>`
    on the `Assembler` and copies it into `RunSummary` — and verify: a unit test
    assembles a source with `.global main` and asserts the summary field
  - [ ] 1.3 Unknown names stay silent; duplicates collapse — and verify: a unit
    test with `.global nosuch` and a doubled `.global main` asserts one recorded
    name and no diagnostics
- [ ] 2. The ELF writer honors the declarations
  - [ ] 2.1 `elf.rs` splits the label block into LOCAL and GLOBAL runs and moves
    the declared labels into the global run, recomputing `sh_info` — and verify:
    the extended `symbols_bind_labels_and_entry` unit test shows `main` `GLOBAL`,
    `helper` `LOCAL`, `__start` last
  - [ ] 2.2 `.ref` produces no symbol — and verify: a unit test with `.ref external`
    asserts the symbol table has no `external` entry
  - [ ] 2.3 The object stays deterministic with declarations — and verify: the
    existing determinism test with a `.global` source
- [ ] 3. Nothing else changes
  - [ ] 3.1 The golden corpus and the academy suite stay green unchanged
    (`cargo test --all-features`) — and verify: full suite passes with no
    expectation updates
  - [ ] 3.2 A `-e` UI/conformance probe with `.global` pins the byte layout —
    and verify: a committed test assembles with `-e` and checks the symbol bytes
