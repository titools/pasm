# Tasks: diagnostics rework

Every task ends with a verification clause — that clause is the task's acceptance test; add
it as a test alongside the code, and mark the task `[x]` only once it has been seen failing
and then passing. Commands run with a timeout, always.

## 1. Gate and harness

- [x] 1.1 Shrink `tests/common/mod.rs` + the conformance runner to artifacts + exit code +
      created-file set; stop reading recorded console files. …and verify: a planted reword
      of a message keeps the suite green while a planted `.bin` byte keeps it red (both
      observed).
- [x] 1.2 Delete `tests/differential.rs` and all `PASM_ORACLE` machinery; keep
      `examples/record.rs`. …and verify: `grep -r PASM_ORACLE tests/` is empty and
      `cargo test` passes.
- [x] 1.3 Rewrite `tests/property.rs` oracle-free: seeded generated programs assert
      determinism (two runs byte-identical), well-formed artifacts, exit ∈ {0, 1}; report
      the case count. …and verify: the seeded run is green and prints the case count.

## 2. Style sweeps

- [x] 2.1 Lint posture: `as_conversions` and the `cast_*` lints allowed in
      `[lints.clippy]`; sweep numeric `from`/`try_from` conversions in `src/` to `as`.
      …and verify: `cargo clippy --all-targets --all-features` clean and
      `grep -rnE "(try_)?from\(" src/ | grep -v tests` shows no numeric conversions.
- [x] 2.2 Import style: types imported by name, functions called through their module;
      trait imports as `as _`; groups std → external → crate/super separated by blank
      lines, same order in tests. …and verify: no `use crate::<mod>::<fn>;` single-function
      imports remain in `src/`, and `cargo fmt --check` passes.
- [x] 2.3 Remove redundant type annotations the compiler infers; annotate public
      signatures and inference-boundary spots only. …and verify: clippy clean and a spot
      check of touched files.
- [x] 2.4 Magic numbers: named, documented constants for `ERROR_CAP` (25), default return
      register (30), the V0 legacy word, the open-file warning threshold and any other
      domain literals. …and verify: `grep -rn ">= 25\|== 25" src/` is empty and the new
      consts carry docs.
- [x] 2.5 Add `rstest` and convert the case-table tests where `#[case]` beats a hand loop
      (operand tables, parser error cases, CLI parser cases). …and verify: the converted
      tests pass and `rstest` appears in `Cargo.toml` dev-dependencies.

## 3. Rendering

- [x] 3.1 Extend `Diagnostics` with a source-line registry: the engine registers each
      expanded line; a diagnostic with a location resolves its line and span at render
      time; driver-level diagnostics stay spanless. …and verify: unit test captures the
      line for a known error and `None` for a driver-level one.
- [x] 3.2 Add the rustc-style renderer on `ariadne`: level + message, `-->`
      `basename:line:column`, source line, caret span, notes grouped; colors only on a
      terminal; fixed width and no wrapping differences in tests. …and verify: snapshot
      tests for an error, a warning with notes, and a driver-level error; no `\x1b` when
      piped.
- [x] 3.3 Wire the renderer into the CLI and remove the old renderer; keep streams and
      `Aborting...`. …and verify: assembling one program twice (piped vs terminal) leaves
      `.bin`/`.lst` byte-identical, and the full corpus stays green.
- [x] 3.4 CLI check: no grammar change. …and verify: the existing CLI unit tests pass
      unchanged, including `-h` → `Unknown flag 'h'`.

## 4. UI tests

- [x] 4.1 Build the `tests/ui/` runner: one `<case>.p` (+ optional `<case>.args`) per case,
      expected colorless stderr checked in, `BLESS=1` to re-record. …and verify: the runner
      fails when a message changes and passes after `BLESS=1`.
- [x] 4.2 Add a UI case for every diagnostic site (dot commands, `#` commands, operands,
      macros, structs, includes, driver-level, abort). …and verify: the catalogue listing
      in `PORTING.md` maps every site to a UI case.

## 5. Lazy I/O

- [x] 5.1 Stream source reads: `SourceReader` over `BufReader` (path constructor), used by
      `api::assemble` and includes; byte semantics (`0xFF` EOF, `\r` skip) preserved.
      …and verify: the adapted source tests pass and the corpus stays green.
- [x] 5.2 Stream artifact writes: writers emit into `BufWriter<File>` while generating;
      `.txt` streams its re-read sources. …and verify: the corpus stays green and writers
      no longer build whole buffers (spot check).

## 6. Docs and exit

- [x] 6.1 Update `README.md` (diagnostics example) if the rendered form differs from the
      docs, and the `PORTING.md` catalogue (site → current wording → UI case). …and verify:
      all relative links resolve.
- [x] 6.2 Record the phase exit in `PORTING.md` verification: corpus N/N, property cases,
      fuzzer cases, clippy/fmt clean. …and verify: `cargo test --all-features` and
      `cargo clippy --all-targets --all-features` pass.
- [ ] 6.3 Archive the change with `openspec archive diagnostics-rework` and update the
      links in `AGENTS.md`. …and verify: `openspec validate --specs` passes and
      `openspec list` is empty.
