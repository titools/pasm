# Tasks: lexer rework

Not implemented yet — drafted as the next session's work. Every task ends with a
verification clause; mark `[x]` only once seen failing and then passing. The corpus stays
byte-exact through every phase.

## 1. Tokenizer

- [ ] 1.1 Add `logos`; define `Token`/`TokenKind` over a logical line with byte offsets,
      including an `Error` token for unmatched bytes. …and verify: unit tests over the
      token grammar scenarios (terms keep their quirks; tokens carry ranges).

## 2. Term splitting

- [ ] 2.1 `srcline.rs`: term splitting driven by token offsets; every scanner quirk keeps
      its existing unit test green. …and verify: the full `srcline` test module passes
      unchanged.

## 3. Spans

- [ ] 3.1 `Diagnostics` carries a token span; the engine attaches term N's range on
      operand failures and term 0's on opcode failures. …and verify: unit tests assert the
      span ranges for the `Invalid opcode`, `Operand N` and expression cases.
- [ ] 3.2 The renderer underlines the token span. …and verify: `tests/ui/` re-blessed with
      reviewed diffs; the corpus stays byte-identical.

## 4. Operand parsers

- [ ] 4.1 `get_register`/`get_im_value`/expression evaluation consume the token view.
      …and verify: `encode`/`isa`/`expr` unit tests green; corpus byte-identical.
- [ ] 4.2 Docs (README diagnostics example, PORTING rows) and archive. …and verify:
      `openspec validate --specs` passes and `openspec list` is empty.
