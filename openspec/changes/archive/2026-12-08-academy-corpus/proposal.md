# academy corpus

## Why

The `TexasInstruments/open-pru` repository's PRU Academy labs are the closest thing to a
real-world corpus for the PRU assembly dialect: `;` comments, `.set`/`.asg` equates,
`.sect`/`.global`/`.retain` declarations and `NOP`/`ldi32` forms from actual firmware
(BSD-3-Clause, so the sources can be vendored with their license headers intact). The
`clpru-dialect` change made them assemble; this change vendors them under
`tests/fixtures/academy/` and gates them in CI so future changes cannot silently regress
real-world acceptance.

## What Changes

- Eight academy `.asm` files vendored under `tests/fixtures/academy/`, license headers
  preserved verbatim in every file: `SPDX-License-Identifier: BSD-3-Clause`, Copyright
  (C) 2018-2026 Texas Instruments Incorporated. BSD-3-Clause permits redistribution and
  modification provided the copyright notice and disclaimer are retained — they stay in
  the vendored files themselves, and this repository's MIT licence is unaffected.
- A new integration test (`tests/academy.rs`) assembling every sample twice: artifacts
  byte-identical across runs, exit code restricted to {0, 1}, and — for the seven samples
  that assemble cleanly — exit code 0.
- Known limitation recorded: `intc_mcu.asm` uses clpru `.include` (not supported), so it
  is gated on the artifact-stability rule rather than on a clean exit.
- NOT changed: any existing artifact byte, the corpus gate, the CLI.

## Capabilities

- New Capabilities: none.
- Modified Capabilities: none — the academy gate is an integration test over the existing
  `pasm-compat` acceptance rules; no requirement text changes.

## Impact

- `tests/fixtures/academy/` (new), `tests/academy.rs` (new). No library or CLI changes.
