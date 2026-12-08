# Design: lexer rework

## Context

The last big hand-written surface is the scanning layer: `srcline.rs` splits a logical
line into terms, `isa.rs`/`expr.rs` scan operands byte by byte. Diagnostics are
line-granular. The owner scheduled this change last because it is the riskiest: acceptance
of valid programs is pinned byte-for-byte by the corpus, but malformed-input diagnostics
may shift.

## Goals and non-goals

Goals: a `logos` token stream with byte offsets per logical line; token-granular
diagnostic spans; operand parsers consuming tokens instead of hand-rolled `LabelChar`
loops; the scanner quirks preserved and pinned.

Non-goals: porting `GetTextLine` (comment stripping, continuations, NUL/`0xFF` EOF, `\r`)
to logos — that byte-level preprocessor keeps its semantics and its tests; changing
acceptance of valid programs; any artifact change.

## Decisions

### 1. Token grammar mirrors the oracle's scanning, not a clean language

pasm terms are almost free-form text. The tokenizer's job is to *label* byte ranges —
identifier, number, register form, punctuator, string — not to reject anything. Anything
unmatched becomes an `Error` token carrying its bytes, so the scanners above keep working
on the same byte strings with offsets attached. This keeps the corpus gate meaningful:
identical bytes in, identical words out.

### 2. Term splitting stays quirk-first

The documented quirks (first-term `.` ends at whitespace; commas split elsewhere; 127-byte
caps; quoted commas) are expressed over token offsets rather than a raw byte walk. Each
quirk keeps its existing unit test as the pin.

### 3. Span plumbing

`Diagnostics::report` grows an optional token span (`(start, end)` within the registered
line). The deep parsers (`get_register`, `get_im_value`, expression evaluation) receive a
`&TokenView` for their operand instead of a bare `&str`, so every `Operand N` failure can
attach term N's range. The renderer reads the span out of the diagnostic; `Aborting...`
and driver-level lines stay spanless.

### 4. UI tests are re-blessed deliberately

Malformed-input wording and columns MAY shift. The rule: `tests/ui/` is re-blessed in the
same commit as each scanner it covers, and the diff is reviewed as part of the change.
Valid-input artifacts must not move at all — the corpus proves that.

### 5. Open question: `GetTextLine` on logos

The raw-line assembler (comments, continuations, quote states, NUL handling, `0xFF` EOF)
could be expressed as a logos lexer, but its semantics are the deepest quirk set in the
port and its tests are exhaustive. Recommendation: keep the byte-level preprocessor;
revisit only if operand work exposes a need. Owner to confirm.

## Risks

- Silent acceptance drift on malformed input: mitigated by `tests/ui/` (wording+columns),
  the corpus (valid input), and the byte-soup fuzzer (no panic/hang).
- Performance: logos is fast, but the token view adds an allocation per line; the property
  harness times every run.

## Migration plan

Four landed phases, each keeping the suite green: (1) tokenizer behind the existing API,
(2) term splitting over token offsets, (3) span plumbing + renderer, (4) operand parsers
on tokens. Each phase lands as its own commit with the corpus green.
