# Design: clap CLI

## Context

The hand-rolled two-scan parser reproduced pasm 0.87's argument grammar
byte-for-byte, including its traps. The owner accepted documented
deviations, so the parser moved to a declarative `clap` derive spec.

## Decisions

### 1. Derive, not builder

`Cli` is a plain derive struct: fields are the flags, doc comments are the
help lines. The builder API would add indirection without benefit for a
fixed 16-argument surface.

### 2. The pasm grammar is not expressed — it is replaced

pasm's two-scan grammar (attached-only values, `-V` consuming one byte and
continuing the cluster, positionals collected before flag validation) is not
expressible in `clap` without a custom argv pre-pass, which would keep the
old scanner alive inside the new parser. The accepted deviations instead:

- space forms (`-I dir`, `-V 3`) name the value;
- `-V` consumes the rest of its cluster (`-V3bcm` is one invalid value);
- flag validation happens during the clap scan.

### 3. Messages and exit codes

Parse errors are rendered by clap on stderr with the short usage line, exit
1 (pasm's usage-error code). `-h`/`--help` render on stdout, exit 0. The
pasm usage block and the `Unknown flag '<byte>'` framing are gone; the
driver-level checks (the output-base dot rule) keep the
`Error: <message>` framing.

### 4. Legacy caps move to the library

The 8-equates cap and the 128/256-byte name and value bounds were CLI-side
copies of pasm's storage limits. They are removed; values reach the library,
whose `#define` path already validates names and reports
`Equate name '…' too long` as a normal pass-1 diagnostic at
`[CommandLine]:0:`.

## Risks

- Drop-in scripts that relied on pasm's malformed-invocation behavior see
  different error text and, for `-I dir`/`-V 3`, different parsing. Correct
  invocations are unaffected; the deviations are documented in the README.
- `--help`/`-h` change from an error to a working help page; scripts cannot
  have relied on the error exit.

## Migration

The next release must be 0.4.0: the CLI semantics and the library builder
API (`Options::assemble`) both break the published 0.3.0 surface.
