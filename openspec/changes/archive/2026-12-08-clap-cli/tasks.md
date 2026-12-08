# Tasks: clap CLI

Every task ends with a verification clause — that clause is the task's
acceptance test; mark the task `[x]` only once it has been seen failing and
then passing. Commands run with a timeout, always.

## 1. Parser

- [x] 1.1 Replace the two-scan parser with a `clap` derive `Cli` struct and
      map it onto `pasm::Options` through the builder setters. …and verify:
      the flag tests in `src/main.rs` pass and `cargo test --no-default-features`
      still compiles (the bin stays gated on the `cli` feature).

## 2. Behavior

- [x] 2.1 `-h`/`--help` print the help page on stdout and exit 0. …and
      verify: the `help_goes_to_stdout_and_errors_go_to_stderr` test passes.
- [x] 2.2 Space forms (`-I dir`, `-V 3`) and `-I=dir` (leading `=` stripped)
      are accepted; a repeated `-C` keeps the last name; repeated valueless
      flags in a cluster are harmless. …and verify: the include-forms,
      core-selection, cluster and repeated-`-C` tests pass.
- [x] 2.3 Malformed values report one error (`-V34`, `-V3bcm`), conflicts
      between `-V`/`-x`/`-X` are clap conflicts, and the legacy CLI caps
      (8 equates, 128/256-byte values, 251-byte output base) are gone.
      …and verify: the conflicts and outfile tests pass, and a 200-character
      `-D` name is rejected only by the library's pass-1 diagnostic.

## 3. Docs and exit

- [x] 3.1 README deviations table and AGENTS.md CLI quick reference updated.
      …and verify: the tables list every deviation from the proposal.
- [x] 3.2 Ship as 0.4.0 (the CLI semantics and the `Options::assemble` builder
      both break the published 0.3.0 surface); `cargo publish` stays the
      owner's step. …and verify: `Cargo.toml` says 0.4.0 and
      `cargo publish --dry-run` passes.
