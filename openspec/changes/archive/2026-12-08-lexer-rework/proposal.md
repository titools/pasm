# Lexer rework

## Why

Diagnostics today carry line-granular spans: `Operand 2 invalid register` underlines the
whole line instead of the offending token, and the hand-rolled byte scanners in
`srcline.rs`/`isa.rs` (`LabelChar` loops, comma splitting with the first-term `.` quirk,
quote and NUL handling) are the largest hand-written surface left. The owner listed this
change to replace the byte scanners with a `logos` token stream and token-granular spans.
It is deliberately scheduled last: acceptance of valid programs is pinned by the corpus,
but malformed-input diagnostics may shift, and this is the riskiest restructuring.

## What Changes (planned — not implemented yet)

- A `logos`-based tokenizer produces a `Token { kind, start, end }` stream per logical
  line: identifiers, numbers (decimal/hex), register-and-field forms (`r5.w2.b1`), `&`
  addresses, `#` immediates, commas, colons, `+ - * ~ ( )`, strings.
- Term splitting keeps its documented quirks (first-term `.` ends at whitespace, comma
  splitting, the 127-byte caps) but is driven off the token stream's offsets.
- Diagnostics gain token-granular spans: `Operand N …` underlines exactly term N,
  `Invalid opcode` underlines term 0, expression errors underline the sub-expression.
- The scanner semantics stay byte-exact on valid input (the corpus gate does not move);
  malformed-input diagnostics MAY shift wording/position — the UI tests are re-blessed as
  part of the work.
- NOT in scope: replacing `GetTextLine` (comment stripping, continuations, NUL/`0xFF`
  semantics) — that stays the byte-level preprocessor; a logos port of it is a separate
  decision.

## Capabilities

- Modified Capabilities:
  - `pru-assembler/cli` — `Diagnostic rendering`: spans become token-granular.
  - `pru-assembler/source-language` — a new `Lexical structure` requirement pinning the
    token grammar.

## Impact

- `src/srcline.rs`, `src/isa.rs`, `src/expr.rs`, `src/encode.rs` (span plumbing),
  `src/diag.rs` (span storage), `src/render.rs` (token spans), `Cargo.toml` (`logos`).
- High-risk: every scanner quirk is load-bearing. The corpus, `tests/ui/` and the unit
  tests are the gate.

## Status

Drafted as the next session's work. Open question for the owner (design §7): whether to
port `GetTextLine` to logos too, or keep the byte-level preprocessor.
