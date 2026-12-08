# Tasks: elf-output

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Writer

- [x] 1.1 `src/elf.rs`: streaming `write_elf(summary, path)` — 64-bit LE `ET_REL`
      header (`e_machine` = 164), `.text`, `.symtab`/`.strtab` (labels LOCAL,
      `__start` GLOBAL at the entry), `.shstrtab`; register the module.
      …and verify: unit tests assert the exact header bytes (magic, class, data,
      `e_type`, `e_machine` = `0xA4`, `e_shoff`, `e_shnum` = 5, `e_shstrndx` = 4) for a
      two-word program.
- [x] 1.2 Unit tests for sections and symbols: `.text` bytes equal the words in
      little-endian order; `.symtab` contains LOCAL label symbols at their addresses and
      GLOBAL `__start` at the entry; `sh_info` = first global index. …and verify: the
      tests pass against exact byte expectations.

## 2. Flag and wiring

- [x] 2.1 `Outputs.elf`, `any_artifact` update, `-e` in the CLI parser (cluster-aware),
      usage line, `write_artifacts` branch writing `.elf` last, api selection. …and
      verify: CLI unit test `-e` selects ELF; `cargo test --all-features` green.
- [x] 2.2 Integration test in `tests/library.rs`: assemble with `-e`, re-read the object,
      check magic/machine/entry symbol; assemble twice and compare bytes.
      …and verify: the test passes and is byte-stable across runs.

## 3. Docs and exit

- [x] 3.1 README flags table + example, AGENTS CLI quick reference and roadmap note,
      PORTING verification row. …and verify: all relative links resolve.
- [x] 3.2 Archive the change with `openspec archive elf-output` and update the links in
      `AGENTS.md`. …and verify: `openspec validate --specs` passes and `openspec list` is
      empty.
