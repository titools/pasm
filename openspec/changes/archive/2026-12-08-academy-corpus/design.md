# Design: academy corpus

## Context

The owner asked to vendor the open-pru academy samples as a wider real-world corpus. The
samples live in `github.com/TexasInstruments/open-pru` under `academy/`, licence
BSD-3-Clause — permissive, attribution via the preserved headers, which the files already
carry (`SPDX-License-Identifier: BSD-3-Clause`, Copyright Texas Instruments Incorporated).

## Decisions

### 1. Which samples

All eight `academy/**/*.asm` firmware sources at the time of vendoring:
`assm_add`, `assm_add_solution`, `assembly_main_solution`, `gpio_toggle`, `intc_mcu`,
`mac`, `mac_multiply`, `crc`. Their names are flattened into
`tests/fixtures/academy/<name>.asm` (the originals sit in nested per-lab directories).

### 2. The gate: stability, plus exit-0 for the clean set

After `clpru-dialect`, seven of the eight samples assemble with zero errors. `intc_mcu.asm`
uses clpru `.include` for `icss_constant_defines.inc`/`icss_program_flow_macros.inc` —
files with their own macro language that are out of scope for this change, so that sample
is gated only on the invariants (deterministic artifacts, exit ∈ {0, 1}). The seven clean
samples additionally pin exit 0: a future change that silently stops accepting a real
academy lab turns CI red.

The expectations are **not** recorded artifacts: the test assembles on the fly and compares
the two runs byte-for-byte (the same stability rule the property harness uses). This keeps
the vendored set a determinism + acceptance gate without a second expectation tree to
maintain.

### 3. Upstream tracking

The vendored copies are snapshots; upstream is not fetched by tests. When OpenPRU changes
its labs, refreshing is a manual re-copy documented in this file — a corpus refresh, i.e. a
spec-level action per the conformance rules.

## Risks

- Licence drift upstream: the headers are copied verbatim; a future re-vendor must re-check
  them.
- The samples exercise only the dialect subset this repository supports (no `.include`,
  no `.bss`); widening the subset later should come with new samples.

## Migration plan

One commit: fixtures + test. No library code changes.
