# Proposal: rust-pru-assembler

## Why

Our PB2 scan-engine firmware (see `debugger/docs/design.md` §8.2) is
assembled with TI pasm 0.87 (2013) — the last standalone PRU assembler.
It is unmaintained C, has no official arm64-macOS binaries (we
self-build it from source), and is an external binary that
does not compose with our all-Rust build (`build.rs` must spawn a
subprocess). A Rust reimplementation gives a single-language,
cross-platform, unit-testable assembler that links into our build as a
library and can ship as a plain `cargo` artifact.

## What Changes

- New Rust crate `pasm` in this dedicated repository — crate name
  **`pasm`** —
  providing **both** a library target (`pasm::assemble()`, for
  embedding in `build.rs`) **and** a binary target (`pasm` CLI,
  drop-in replacement for the TI binary)
  reimplementing the pasm 0.87 assembler for PRU cores V0–V3.
- CLI is flag-compatible with pasm 0.87 (drop-in: same flags, same
  input language, same output artifacts).
- Differential conformance suite ("golden corpus"): artifacts produced
  by the Rust assembler MUST be byte-identical to pasm 0.87 output for
  the committed corpus.
- No changes to the reference pasm source
  (upstream `beagleboard/am335x_pru_package`,
  `pru_sw/utils/pasm_source`) — it
  stays as the oracle. Where it contradicts TI's documentation, the port
  follows the documentation. The scan-engine build (`sbc-pru`) switches from
  shelling out to pasm to the in-process library in a separate change in its
  own repository, once the corpus passes.

## Capabilities

### New Capabilities

- `pru-assembler/cli`: command-line contract — flags, file resolution,
  diagnostics rendering, exit codes, determinism.
- `pru-assembler/source-language`: the PASM source language —
  preprocessing (includes, defines), labels, dot commands, expressions,
  macros, operand syntax.
- `pru-assembler/isa-encoding`: PRU core versions V0–V3, instruction
  encodings, register/constant-table/bit-field operand semantics.
- `pru-assembler/output-artifacts`: output file formats — .bin, .img,
  C-array header, FreeBasic array, listings, pView debug file.
- `pru-assembler/pasm-compat`: differential conformance against TI
  pasm 0.87 — golden corpus, byte-identical binaries, diagnostic parity.

### Modified Capabilities

- None. No existing capability in `openspec/specs/` covers assembler
  behavior; this change introduces a new capability area.

## Impact

- New crate `pasm` at the repository root (lib + bin) and a
  conformance suite as integration tests; no changes to existing `ti-*` crates
  or to PRU firmware sources.
- The consumer's build (`sbc-pru` `build.rs`) switches to the library in a
  separate change in its own repository; nothing there changes here.
- CI: adds the conformance suite run (pure `cargo test`, no TI
  toolchain needed).
