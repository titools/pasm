# Tasks: academy corpus

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Corpus and gate

- [x] 1.1 Vendor the eight academy `.asm` files under `tests/fixtures/academy/` with their
      BSD-3-Clause headers intact; record the source repository and licence here:
      `github.com/TexasInstruments/open-pru`, BSD-3-Clause (headers preserved verbatim).
      …and verify: every file carries its original SPDX header.
- [x] 1.2 `tests/academy.rs`: for every sample, assemble twice — byte-identical
      artifacts, exit ∈ {0, 1}; the seven clean samples additionally assert exit 0,
      `intc_mcu.asm` (clpru `.include`, out of scope) asserts only stability.
      …and verify: the test passes, and a planted acceptance regression (removing the
      `NOP` alias) turns it red.

## 2. Docs and exit

- [x] 2.1 README corpus section, AGENTS roadmap note, PORTING verification row.
      …and verify: all relative links resolve.
- [x] 2.2 Archive the change with `openspec archive academy-corpus` and update the links
      in `AGENTS.md`. …and verify: `openspec validate --specs` passes and `openspec list`
      is empty.
