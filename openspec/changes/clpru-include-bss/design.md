# Design: clpru include and bss

## Context

`clpru-dialect` left `.include` and `.bss` unsupported; the vendored `intc_mcu` academy
sample is the only corpus entry gated on stability because of them. This change closes that
follow-up.

## Decisions

### 1. `.include` delegates to the existing include path

`.include` joins `DOT_CMDS` and its handler returns `DotRequest::Include { spec }`, where
`spec` comes from the same `parse_include_operand` the `#include` path uses (quoted vs
angle, drive-letter rule, length caps). The engine consumes the request by running its
existing `LoadInclude` equivalent (`do_include`): resolution, registry, recursion, nested
conditionals and macro definitions all behave exactly like `#include`, and failures carry
the oracle's messages (`Could not find …`, `Can't open source file …`).

Placement nuance: `#include` is processed by the line reader (`GetSourceLine`), `.include`
by the line dispatcher (`ProcessSourceLine`). The observable difference is bounded: a
`.include` inside a false conditional block is *not* skipped automatically (the reader
skips, the dispatcher does not) — so the handler rejects `.include` inside a false
conditional with an error rather than silently including it. That mirrors the C, where a
directive the preprocessor does not know inside a false block is still an error only if it
reaches the assembler; documented in the spec scenario.

### 2. `.bss`: accepted, image-neutral

pasm's model is one flat instruction image; `.bss` reservations belong to a separate RAM
section a linker places outside the image. Emitting zero words there would corrupt the
model, so the handler parses `name, size[, alignment]` loosely and emits nothing. Recorded
as an owned difference (console-level at most: nothing).

### 3. Macro-body edge case

`.include` inside a macro body is stored as a body line (clpru-dialect semantics) and
expands at invocation. TI's clpru includes at definition. Documented as an accepted
difference for this change; the academy corpus does not exercise it.

## Risks

- Include depth: bounded by the existing `OpenFiles` machinery (warning at >10, fatal cap),
  same as `#include`.
- `.include` of files that themselves define `.macro`s works: macro definitions are
  pass-wide and re-created per pass.

## Migration plan

One change: handlers + engine consumption + tests (unit, UI, and the academy sample gains
its two `.include` lines only if the `.inc` files are vendored — they are not, because
their content needs clpru conditional assembly; `intc_mcu` stays stability-gated until the
conditional-assembly change).
