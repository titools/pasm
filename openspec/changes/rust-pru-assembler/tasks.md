# Tasks: rust-pru-assembler

Reference: `specs/pru-assembler/*/spec.md` for behaviour; `design.md` for approach;
`PARITY-CONTRACT.md` for the definition of done; `porting-notes/` for line references into the
C source. Crate home: the `pasm` crate at the repository root — a single crate, no workspace.

Every task ends with a verification clause. That clause is the task's acceptance test: add it
as a test, and mark the task `[x]` only once the test has been **seen failing** against a
deliberately broken implementation and then passing. Each session ends with the whole
workspace building and the corpus green.

## 1. Inventory and seam

- [x] 1.1 The crate exists as a `0.0.0` placeholder. Finish it: edition 2024, `rust-version`
      1.88, `#![forbid(unsafe_code)]`, a **lib target** (`pub fn assemble(...)`) and a **bin
      target** (`src/main.rs` thin wrapper); `clap` and `tracing-subscriber` as optional
      dependencies behind a default-on `cli` feature that the `[[bin]]` requires and the library
      never uses; the `include = ["src/", "README.md", "LICENSE"]` allow-list keeps the
      documentation and the corpus out of the package; verify `cargo build` builds both targets on
      macOS arm64 and `cargo build --no-default-features` builds the library without them
- [x] 1.2 Run `setup-rust-skills` and accept its default proposal: `[lints]` in `Cargo.toml`,
      `clippy.toml` with `msrv = "1.88"` and the three test carve-outs, `rustfmt.toml`
      (`edition = "2024"`, `max_width = 100`); the `print_stdout`/`print_stderr` rows are
      expected narrowly in the CLI module, whose output is the contract; update the Rust
      posture section in `AGENTS.md`; verify `cargo clippy --all-targets` and
      `cargo fmt --check` are clean
- [x] 1.3 Add a `rust-toolchain.toml` pinning the current stable with `rustfmt` and `clippy`;
      verify the three MSRV places agree (`rust-version` 1.88, `clippy.toml`, the pin) and
      `cargo build` works with only `cargo` and `rustc` installed
- [x] 1.4 Write `PORTING.md` from the `port-to-rust` template with empty correspondence tables;
      verify it opens with a pointer to `PARITY-CONTRACT.md`
- [x] 1.5 Audit the oracle against TI's documentation: for every mnemonic, operand form and
      range in `am335xPruReferenceGuide.pdf` (ISA v3), compare the documented rule with the
      oracle's behaviour; classify each disagreement as an oracle error (the port follows the
      documentation), an undocumented quirk (ported as is), or unresolved (recorded for joint
      review); fill the contract's divergence and to-resolve tables; verify every divergence row
      cites the document and section and names a corpus entry, and that no row was added without
      evidence

## 2. Characterize — the recorded corpus

Expected values come from running the oracle. Build it once from upstream `master` with
`macbuild`, outside the repository. Every oracle run uses a timeout and never an input with an
unterminated `/*` comment.

- [x] 2.1 Create `tests/fixtures/corpus/` with `manifest.toml` (`serde` + `toml` as
      dev-dependencies, `deny_unknown_fields`) read by the integration test target
      `tests/conformance/`; verify an unknown manifest key is a parse error and
      `cargo package --list` contains only the allow-listed files
- [x] 2.2 Write the recorder `examples/record.rs`: for each manifest entry, run the oracle in
      an empty temp directory and store stdout, stderr, exit code and the list of produced
      files; verify on one hand-checked entry that the stored bytes equal what a manual run
      produces, and that `cargo test --examples` compiles it while `cargo test` never runs it
- [x] 2.3 Record the 20 upstream examples (each with the flags its own `Makefile` or header
      uses, defaulting to `-V3 -b`); verify every entry recorded exit code 0 and that the
      manifest names every `.p` file in `pru_sw/example_apps/` and `pru_sw/old_example/`
      — note: 17 of 20 assemble cleanly; `old_PRU_gpioToggle`, `old_PRU_miscOperations` and
      `old_PRU_multiply` fail on the oracle itself (`LOOP` as a label, assembler limits) and
      are kept as recorded error-path entries, which is the oracle's behaviour and exactly
      what parity requires
- [x] 2.4 Record one synthetic entry per behaviour class in `porting-notes/`, each with all
      eight output flags and each core version where it applies, plus `-z` variants of three
      entries (artifacts must be unchanged; stdout is not compared); verify a checklist file in
      `tests/fixtures/corpus/` maps every note section to at least one entry id
- [x] 2.5 Record error-path entries: unknown flag, `-h`, every `#` command error, macro and
      struct errors, out-of-range branch, unknown mnemonic, 25-error abort, zero-word program;
      verify each entry's recorded exit code is 1 and its stderr is non-empty
- [ ] 2.6 Record one entry per documented divergence from task 1.5, carrying both the oracle's
      output and the port's expected output; verify each has the documentation reference
- [ ] 2.7 Write the recorded-corpus runner in `tests/conformance/`: replay each entry through
      the binary (`CARGO_BIN_EXE_pasm`) and compare stdout, stderr, exit code and files
      byte-for-byte, with the three normalizations (the program name in the usage line, the
      banner block, the generated-by line of `_bin.h` and `.bi`) in one commented function;
      verify the runner reports "N compared, M differences" and that a one-byte change to an
      expectation fails it
- [ ] 2.8 Write the side-by-side harness in `tests/differential.rs` (same entries, oracle
      invoked in the same run) and the report-when-missing behaviour; verify it reports "oracle
      not found" on a machine without it instead of failing or passing silently
- [ ] 2.9 Verify phase 2 exit: `cargo test --test conformance` runs, every entry is compared,
      and the report prints the denominator

## 3. Port leaf-first

One module per session, in dependency order. After each module: `PORTING.md` rows for item
and test correspondence, `cargo clippy`, `cargo fmt --check`, and the corpus slices that reach
the module stay green. No behaviour changes beyond the contract's documented divergences —
follow-ups go to `PORTING.md`. Where pasm prints under `-z`, emit a `tracing` event instead.

- [ ] 3.1 `diag`: `Diagnostic`, the `Level` enum, cumulative counters, the unlocated-report
      framing; verify table-driven tests over the exact strings and blank lines for each level,
      observed failing with one message altered
- [ ] 3.2 `source`: byte reading, `0xFF` as EOF, NUL handling, logical-line assembly with
      continuation, `file:line` attribution (last physical line), the three comment forms,
      open-quote handling; verify a table of input byte strings → logical lines and locations
      taken from recorded entries, and that an unterminated `/*` yields the contract's error
      rather than a hang
- [ ] 3.3 `source` includes: quoted vs angle resolution, the base-dir rule, `-I` search order,
      absolute and drive-letter rules, include-depth and open-file limits, the empty `-I`
      directory; verify against the recorded include entries, including the `10 open files`
      warning
- [ ] 3.4 `preprocess`: the ten `#` commands, the global conditional stack, skipping inside a
      false block, text equates with whole-word case-sensitive substitution, redefinition as an
      error; verify one test per command plus the cross-file `#endif` cases, expected output
      copied from recorded entries
- [ ] 3.5 `expr`: lexer (decimal, `0x`, `0b`, octal), the 10 operators and six precedence
      levels, unary `-`/`~`, u32 wrapping, shifts masked to 5 bits, division by zero and unknown
      labels per pass, `&rN`, `MAXTERM`; verify a table of expressions → values with
      hand-worked and oracle-recorded results, including `(0-5)/3`, and that the
      division-by-zero message appears only in pass 2
- [ ] 3.6 `r#struct`: templates of 4/2/1-byte elements with packed offsets, `.assign` with the
      LE/BE start and end tables, `.enter/.leave/.using`, `SIZE()`/`OFFSET()`, term rewriting
      before operand parsing; verify offset tables and rewritten terms from recorded entries,
      including the three-diagnostics `SIZE()` case
- [ ] 3.7 `r#macro`: `.macro/.mparam/.endm`, parameters with defaults, lexical substitution,
      label mangling `_<label>_<Id>_<Expands>_`, invocation-site attribution with the
      `(While expanding …)` line, recursion and nesting rejection, the 255-character expansion
      limit reported as `Macro expansion too long`; verify expansion output and diagnostics
      from recorded entries for one, nested, and recursive macros
- [ ] 3.8 `isa` mnemonic list and gating: `OpText[]`, per-version acceptance (39/45/48/69),
      version gate before operand count, adjusted by the documented divergences; verify the
      counts by assembling every mnemonic under each `-V` and comparing with the expected
      accept/reject set
- [ ] 3.9 `isa` operands: `Rn`, `.b/.w/.t` fields, `Cn`, `Bn`, `#imm`, `*Rn`, `&rN`, ranges by
      position, silently accepted forms; verify one table-driven test per operand class with
      emitted words recorded from the oracle
- [ ] 3.10 `isa` encoding: arithmetic (`Op − 1`), `LDI`, `MOV`→`AND`/`LDI`, `MVIx`, `CLR/SET/
NOT`, burst, `XIN` family (`cnt − 1`), `LFC`/`STC`, jumps (absolute) and quick branches
      (relative to own address), multi-word `ZERO`/`SLP`/`MOV`, the `0xFFFFFFFF` filler;
      verify every "Verified example" word in `porting-notes/pasmop.md` and
      `pasm-codegen.md` as exact `u32` assertions
- [ ] 3.11 `dot`: the 20 commands, `Unrecognized dot command`, `.proc`/`.ret` line replacement,
      `.origin` signed reset, `.setcallreg`, `.codeword`; verify one test per command with
      state effects and diagnostics from recorded entries
- [ ] 3.12 `assemble`: the two passes, label creation in pass 1, per-pass state reset, dot
      dispatch, the 25-error abort, pass-2 file abort and `Offset changed`; verify the
      forward-branch, pass-asymmetry and abort entries pass, and that labels survive between
      passes while equates do not
- [ ] 3.13 `artifacts`: `.bin`, `.bib`, `.img`, `_bin.h`, `.bi`, `.lst`, `.txt`, `.dbg` with the
      write order; `_bin.h` and `.bi` say `This file is generated by the PASM.` padded to the
      oracle's width; verify each writer's bytes against the recorded artifact for the same
      entry, including the default-origin leading zeros, the `_bin.h` punctuation, the `.txt`
      one-line over-run, and the 36-byte `.dbg` header
- [ ] 3.14 Library entry: `pasm::assemble(&Options) -> Result<Assembly, AssembleError>` writing
      the artifact files and returning their paths, the word count and the warnings;
      `NoCode` for a zero-word program; verify an integration test in `tests/` assembles an
      entry and matches the recorded files, that warnings come back on a successful run, and a
      doctest shows the `build.rs` use
- [ ] 3.15 `cli`: `clap` with the parity guardrails, our own banner (`pasm <version>`, no TI
      copyright), the single `Pass 2 :` line,
      `Writing Code Image`, default `-c`, default output base, exit code 1, the `.lst` left by a
      failed run, and `-z` installing the `tracing` subscriber on stdout; verify the complete
      recorded corpus passes through the binary, including the usage block byte-for-byte, and
      that a `-z` run leaves the artifacts unchanged
- [ ] 3.16 Verify phase 3 exit: the full recorded corpus is green through the binary; fill the
      item-correspondence table in `PORTING.md` and list every C item deliberately not ported

## 4. Run both

- [ ] 4.1 Run the side-by-side harness over the whole corpus; verify the report prints inputs
      compared and differences, and triage every difference to one of the three outcomes in
      `PARITY-CONTRACT.md`
- [ ] 4.2 Add the property harness (`proptest`, explicit seed) over a generator of valid
      programs: operand forms, expression nesting, conditional depth, macro nesting; verify a
      seeded run compares both implementations and a planted divergence is shrunk and reported
- [ ] 4.3 Add corpus entries for every difference found in 4.1 and 4.2, each observed failing
      before the fix; verify no entry is quarantined without a contract row
- [ ] 4.4 Verify determinism: run the binary twice on every entry and compare all outputs; run
      on Linux x86_64 and Linux aarch64 and compare against the macOS artifacts; confirm the
      oracle masks shift counts to 5 bits on both Linux targets; verify byte-identical results
- [ ] 4.5 Review the ported code with `rust-code-review` and resolve every blocking finding;
      verify the report leads with a verdict
- [ ] 4.6 Run `rust-supply-chain` over the dependency tree and record the result in
      `dependencies.md`; verify no dependency has an unresolved advisory

## 5. Cut over

- [ ] 5.1 Run `setup-rust-ci`: format, clippy, the recorded corpus and the toolchain pin in a
      GitHub Actions workflow on the three targets; verify CI is red when a lint or an
      expectation is broken
- [ ] 5.2 Verify `cargo publish --dry-run` succeeds and the package contains no corpus; then
      cut `0.1.0`
- [ ] 5.3 Archive the change with `openspec archive rust-pru-assembler` and update the links in
      `AGENTS.md`

## Follow-ups after parity

Not part of this port. Each needs its own change: `#if`/`#elif`, clearer diagnostics. Switching
the consumer's build to this crate is a change in the consumer's repository.
