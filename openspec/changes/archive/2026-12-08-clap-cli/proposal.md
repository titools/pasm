# Proposal: parse the command line with clap

## Why

The CLI was parsed by a ~150-line hand-rolled scanner whose only reason to
exist was byte-exact reproduction of pasm 0.87's two-scan argument grammar,
including its traps (`-I dir` making `dir` the input file, `-V34` splitting
into two errors, a third positional winning over an unknown flag). The owner
has relaxed the CLI-contract discipline: console text is pasm's own, and
documented deviations from the pasm grammar are accepted. A declarative
`clap` definition is easier to read and extend, gives real `-h`/`--help`
output, and removes three bespoke legacy length caps.

## What Changes

- The argument parser is a `clap` derive specification (`Cli` struct); the
  hand-rolled two-scan parser is deleted.
- `-h` / `--help` print real help and exit 0 (pasm had no help).
- `-I dir`, `-I=dir` and `-V 3` (space forms) are accepted; `-I=dir` strips
  the leading `=`.
- A repeated `-C` keeps the last name (the zeroed-buffer tail quirk is gone).
- Malformed values (`-V34`, `-V3bcm`) report one invalid-value error instead
  of pasm's two-token splits.
- The legacy command-line caps are gone: more than 8 `-D` equates and names
  or values beyond the 128/256-byte storage bounds are accepted by the CLI
  and validated by the same library rules as `#define` (a too-long name is a
  normal pass-1 diagnostic).
- Unknown flags and excess positionals are clap errors; the exit code stays
  1, and the pasm usage block is replaced by clap's short usage line and the
  `--help` page.

## Capabilities

### Modified Commands

- `pru-assembler/cli`: the flag grammar and error behavior change as listed
  above; correct invocations assemble identically, and artifacts, exit codes
  and the created-file set stay byte-exact.

## Impact

- `src/main.rs` (the parser), `Cargo.toml` (the `clap` dependency under the
  `cli` feature), `README.md` and `AGENTS.md` (the deviations table).
- Breaking for consumers of the published 0.3.0 CLI on malformed invocations
  only; the next release must be 0.4.0 (together with the `Options::assemble`
  library-API change already on master).
