# clpru include and bss

## Why

The `clpru-dialect` change left two clpru directives unsupported: `.include` and `.bss`.
They are the only reason the vendored `intc_mcu` academy sample does not assemble (the
academy gate holds it at "stability only"). The owner's roadmap lists them as the next
follow-up.

## What Changes

- `.include "file"` / `.include <file>`: textual inclusion at the point of the directive,
  with the same resolution rules as `#include` — quoted forms resolve against the
  including file's directory first (never through `-I`), angle forms go through the `-I`
  search. Implemented by delegating to the engine's existing `LoadInclude` path.
- `.bss name, size[, alignment]`: accepted as a declaration with no effect on the image.
  pasm's model is a single flat instruction image; `.bss` reserves zero-initialized RAM
  that a linker would place outside the image, so emitting words here would be wrong.
  Documented: accepted, ignored.
- NOT changed: any existing artifact byte, acceptance of pasm-dialect programs, `#include`
  semantics.
- Known limitation (documented): the full `intc_mcu` sample also needs clpru conditional
  assembly (`.if !$defined(...)`, macro-local `.if sections > N`) — a separate change.

## Capabilities

- New Capabilities: none.
- Modified Capabilities:
  - `pru-assembler/source-language` — `TI clpru directives` gains `.include` and `.bss`.

## Impact

- `src/isa.rs` (`DOT_CMDS` +2), `src/dot.rs` (handlers, new `DotRequest::Include`),
  `src/assemble.rs` (consume the request through the existing include path).
- Tests: unit tests in `dot.rs` (request construction), UI cases, the academy gate flips
  `intc_mcu.asm` to the clean set if its `.inc` dependencies are vendored — the two common
  `.inc` files (`icss_constant_defines.inc`, `icss_program_flow_macros.inc`) require clpru
  conditional assembly and stay out of scope, so `intc_mcu` remains stability-gated and
  the vendored copy gains no `.include` lines until a later change supports them.
