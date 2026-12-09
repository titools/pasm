# Tasks: clpru eval fragments

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Substitution symbols

- [x] 1.1 `.var` joins `DOT_CMDS`; the handler returns `DotRequest::DeclareVars`; the
      preprocessor's `declare_vars` checks collisions and declares empty equates. …and
      verify: dot unit tests — the request for one and two names, the no-operand error;
      preprocess unit test — empty substitution, collision reports and the rest still
      declare.
- [x] 1.2 `.eval` joins `DOT_CMDS`; the handler splits `name = expression`, evaluates
      numerically or concatenates quoted strings, and returns a redefinable
      `DotRequest::Define`; `define` overwrites in place when `redefinable`. …and verify:
      dot unit tests — numeric, string, missing `=`, bad expression; preprocess unit test —
      reassignment succeeds where a plain define reports `'i' is already an equate`.
- [x] 1.3 Assignment targets hold busy: `.eval`/`.asg`/`.var` lines keep their target
      names verbatim through the substitution scan. …and verify: the library end-to-end
      test `clpru_var_eval_and_logical_operands_assemble` (it failed with six errors
      before the hold, passes after); `.asg` re-target unit coverage in the spec scenario.

## 2. Expressions

- [x] 2.1 `&&`/`||` parse in the clpru dialect only (before the bitwise forms) with
      precedences 8/9 and `apply` returning 1/0 on non-zero operands. …and verify:
      preprocess unit test `logical_and_or_evaluate_on_the_condition_path` — truth table
      and comparison precedence.
- [x] 2.2 `$symcmp(a, b)`/`$symlen(x)` rewrite to their numeric results in
      `preprocess_clpru_expr`; comparisons stay unsigned, so the idiom is `= 0`. …and
      verify: preprocess unit test `symcmp_and_symlen_rewrite_to_numbers` — equal, unequal,
      negative (`= -1`), length of a literal and of an expanded symbol.
- [x] 2.3 The expression parameter of `.if`/`.elseif`/`.eval` runs to end of line and skips
      the operand-start check. …and verify: the end-to-end `.if $symcmp("a", "a") = 0 ||
      $symlen("ab") = 5` line in `clpru_var_eval_and_logical_operands_assemble` (it failed
      with `Expected 1 operand` before the change).
- [x] 2.4 `.eval` self-reference resolves symbolically: `DotEnv` carries an equate lookup,
      the handler falls back to it. …and verify: library test
      `clpru_eval_self_reference_counts` — two `.eval i = i + 1` after `.eval i = 1`, the
      guarded block assembles.

## 3. Docs and exit

- [ ] 3.1 README non-goals, AGENTS roadmap/scope rows. …and verify: all relative links
      resolve.
- [ ] 3.2 Archive the change with `openspec archive clpru-eval-fragments` and update the
      links in `AGENTS.md`. …and verify: `openspec validate --specs` passes and
      `openspec list` is empty.
