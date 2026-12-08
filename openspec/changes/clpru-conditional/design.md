# Design: clpru conditional assembly

## Context

The vendored academy `intc_mcu` sample and TI's shipped `icss_*.inc` files need clpru
conditional assembly: `.if`/`.elseif`/`.else`/`.endif` with expression evaluation and
`$defined`/`$isdefed` predicates, plus the `name .macro params` orientation.

## Decisions

### 1. A second stack in the preprocessor

The pasm `#ifdef` stack (`cc`) lives in `Preprocessor` and is driven by the line reader.
clpru conditionals get their own stack (`clpru: Vec<Level>` with `active`, `taken`,
`else_seen`), driven by the dot-command dispatcher. Line skipping composes: the reader
skips a line when either stack says false — except the directives of the respective
family, which stay processed to keep nesting balanced.

Interaction quirk (documented in the proposal): a `#ifdef` inside a false clpru block
pushes onto the `cc` stack and its `#endif` pops it — the two families balance
independently, matching how TI's preprocessor layers over pasm's.

### 2. Evaluation: reuse `Expression`, preprocess the clpru-only syntax

`.if`/`.elseif` expressions go through the existing `Expression` evaluator with the
current label lookup — equates and macro parameters (already substituted by the macro
expansion) work for free. Two clpru-only forms are preprocessed before evaluation:

- `$defined("N")` / `$isdefed("N")` / `$isdefed(N)` → `(1)` or `(0)` by a direct equate
  lookup (`has`), quoting stripped. Quoting is the TI convention and also shields the
  name from the equate expansion that precedes the ladder; an unquoted equate name is
  expanded away and reads as undefined.
- Logical `!` → `1 -` (exact for the 0/1 domain the corpus uses; chained `!!` is out of
  scope and documented). `!=` passes through untouched.

The clpru path also enables a comparison tier in the evaluator (`expression_clpru`):
`=`, `==`, `!=`, `<`, `<=`, `>`, `>=`, yielding 1 or 0, C-precedence below every pasm
operator — `sections > 0` and `PACKETSIZE <= 16` from the TI `icss_*.inc` files need
it. The pasm dialect keeps its exact ten operators (`expression` is unchanged), so the
pasm-parity acceptance is untouched. `$symcmp`/`$symlen`/`&&`/`||` stay out of scope:
the vendored files do not use them.

### 3. Skipped lines create nothing

A line inside a false block never reaches `ParseSourceLine`, so its equates, labels and
words are not created — matching assembler convention. Only the four directives are
recognized inside blocks; an unrecognized dot command inside a false clpru block is still
an error (TI reports unknown directives too — recorded as owned behaviour).

### 4. `name .macro params`: synthesize the `.mparam` prelude

`MacroEnter` already consumes `.mparam` lines from the body. The clpru orientation
`name .macro a, b` therefore routes to the existing macro machinery with a synthesized
prelude line `.mparam a, b` fed as the first body line — no changes to the macro record
itself. Nested-macro and duplicate-name errors carry over unchanged.

### 5. Not in scope

clpru `.var`/`.eval` (symbolic assembly-time variables) and string concatenation
operators — the academy corpus does not use them; recorded as follow-up.

## Risks

- Two conditional stacks can interleave confusingly in hand-written sources; the corpus
  does not mix them, and both stacks are per-pass state.
- Macro parameters that expand inside `.if` expressions: substitution happens during
  expansion (whole-token), so `.if sections > 0` sees the literal value — verified by the
  academy macro file itself.
- `.word`/`.codeword` (dot commands other than the conditional family) are dropped from
  macro bodies, as pasm 0.87 drops them; the scenario tests therefore gate opcode lines
  (`LDI`), and so do the academy macros.

### 6. Limits raised for the TI include files

The vendored `icss_*.inc` macros need more than pasm 0.87's caps, so `clpru-conditional`
raises them: `MAX_TOKENS` 12 → 16 (up to 15 parameters; `m_prgm_flow_jump_on_intr`
declares 14), `MACRO_MAX_ARGS` 8 → 16, and `?` joins the label characters — TI local
labels (`SKIP?`) rename per expansion and reach the expression evaluator as branch
operands. Fewer arguments than parameters is no longer an error: the unsupplied
parameter expands to its default or to an empty string, the clpru rule the same files
rely on (`m_prgm_flow_jump_on_intr` is invoked with 5 of 14 arguments). Empty terms
between commas parse to empty strings, letting the nested
`m_jump_to_task … , , …` call carry the unsupplied names; the opcode encoders still
reject an empty operand in their own words, and the corpus gates the shifted
`ADD r1,,r3` diagnostic by exit code and file set.

## Migration plan

Stack + directives first, then `$defined`/`!`, then macro orientation, then vendor the two
`.inc` files and flip `intc_mcu` to the clean academy set.
