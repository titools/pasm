# Dependencies

What third-party crates this repository uses, at which version, and why.
Versions and MSRVs were verified against crates.io and the installed toolchain on
2026-12-07.

## Policy

1. **Semantics stay hand-rolled.** No third-party crate may implement assembler
   behavior. The preprocessor, parser, expression evaluator, instruction encoding
   and output formats are ports of the pasm 0.87 C source. Third-party crates are
   infrastructure only.
2. **Latest stable versions.** Every dependency is kept at its latest stable
   release, and dependencies are bumped as new releases come out. A bump must not
   be able to change an artifact: if it does, the conformance suite fails and the
   bump is not merged. Published on crates.io; a `0.0.0` placeholder reserves the
   name and the first real release is `0.1.0`.
3. **Edition 2024, MSRV 1.88.** Rust edition is 2024. MSRV is `1.88` — a promise to
   consumers, raised deliberately. It is the floor imposed by `proptest` (edition 2024;
   `toml` and `similar` need 1.85). The development toolchain is pinned separately to the
   current stable, so failures are reproducible.
4. **Deterministic output.** Anything whose output can reach an artifact must be
   deterministic across runs and platforms. Iteration order of `std` hash maps
   must never leak into an artifact — sort, or use ordered structures.
5. **Minimal set.** A crate is added only when a task needs it and the standard
   library does not cover it. Each addition is recorded here with its reason.

## Toolchain

| Setting               | Value                                     | Why                                    |
| --------------------- | ----------------------------------------- | -------------------------------------- |
| Rust edition          | 2024                                      | project standard                       |
| MSRV (`rust-version`) | 1.88                                      | owner's decision; floor of `proptest`  |
| Toolchain pin         | current stable (1.100 at time of writing) | reproducible development; not the MSRV |
| Verified with         | rustc 1.100.1 (aarch64-apple-darwin)      | latest stable at time of writing       |

## Crates

| Crate                | Version | MSRV | License           | Used by                    | Purpose                                                      |
| -------------------- | ------- | ---- | ----------------- | -------------------------- | ------------------------------------------------------------ |
| `tracing`            | 0.1.44  | 1.65 | MIT               | `pasm` lib                 | structured debug events; the library never prints            |
| `tracing-subscriber` | 0.3.23  | 1.65 | MIT               | `pasm` bin (feature `cli`) | installs the stdout subscriber for `-z`                      |
| `serde`              | 1.0.229 | 1.56 | MIT OR Apache-2.0 | dev — `tests/conformance`  | `derive` for manifest types                                  |
| `toml`               | 1.2.3   | 1.85 | MIT OR Apache-2.0 | dev — `tests/conformance`  | read `manifest.toml`                                         |
| `tempfile`           | 3.27.0  | 1.63 | MIT OR Apache-2.0 | dev — tests, `examples`    | temp dirs for CLI integration tests                          |
| `similar`            | 3.2.1   | 1.85 | Apache-2.0        | dev — `tests/conformance`  | readable diffs on mismatches                                 |
| `proptest`           | 1.12.0  | 1.88 | MIT OR Apache-2.0 | dev — `tests/differential` | property-driven differential harness over generated programs |

`toml` is published as `1.2.3+spec-1.1.0`; the `+spec-1.1.0` part is build metadata and is
not written in the dependency requirement.

In `Cargo.toml`, versions are ordinary caret requirements (for example `tracing = "0.1.44"`),
so compatible patch and minor releases are picked up by `cargo update`. `Cargo.lock` is
committed so every build is reproducible. `tracing` is the library's only normal dependency;
`tracing-subscriber` is optional, behind the default-on `cli` feature that the `[[bin]]`
requires, so a library consumer that disables default features does not build it. The harness
crates are `[dev-dependencies]`. Each dependency is declared with `default-features = false`
and opts into exactly the features it uses.

## Lint and format configuration

Per the `setup-rust-skills` skill; the recorded posture is the Rust posture section of `AGENTS.md`.

- Lint **levels** live in `[lints.rust]` and `[lints.clippy]` in `Cargo.toml`.
  `clippy.toml` cannot set levels.
- `clippy.toml` holds only knobs: `msrv`, `max-fn-params-bools = 0`, and the three test
  carve-outs `allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-print-in-tests`.
- The set is the skill's default: `unwrap_used` and `expect_used` denied (so production code
  returns `Result` or a structured `Diagnostics`), `pedantic` at `warn` with its four noisy
  members re-allowed, plus the `[lib]` rows. One package means one set for every target, so
  `print_stdout` and `print_stderr` are expected narrowly in the CLI module, whose output is
  the contract.
- `rustfmt.toml` is `edition = "2024"` and `max_width = 100` and nothing else.
- No `#![deny(warnings)]` in source; a whole-build failure on any warning belongs in CI.

The three MSRV places must agree: `rust-version`, `msrv` in `clippy.toml`, and the toolchain
pin in `rust-toolchain.toml`.

## Attribution

Not required. This repository stores no TI source code: the assembler is rewritten in Rust
and the upstream C exists only as the test-time oracle (owner's decision, 2026-12-07).

## CLI parsing is hand-rolled

The CLI parser is part of `src/main.rs`, not a dependency. pasm's grammar is two
linear scans: positionals first, then flag *clusters* in which `-I`, `-D` and `-C`
consume the rest of the cluster and `-V` consumes exactly one digit. The recorded
corpus pins the consequence: `syn_cli_i_space` invokes `-I incdir` with no input
file, and the oracle registers the empty directory, treats `incdir` as `InFile`
and fails with `Fatal Error: Can't open source file 'incdir'`. A general-purpose
parser that accepts space-separated values produces the usage block instead, a
one-entry corpus failure.

`clap` was considered and rejected for this reason: reproducing pasm's scans with
it required a hand-written positional pre-scan and per-cluster post-processing
anyway, while its own error rendering still had to be discarded. The parser is
about 150 lines and every message is written byte for byte from the oracle's
`fprintf` calls.

## Considered and not used

| Crate                 | Why not                                                                                                                      |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `clap`                | pasm's attached-only values and two-scan grammar cannot be expressed without rebuilding the parser around clap; see above    |
| `annotate-snippets`   | pasm diagnostics are single lines (`<file>:<line>: Error: <message>`); there are no code snippets to render                  |
| `regex`, `nom`        | semantics must be a hand-rolled port of the C source                                                                         |
| `thiserror`, `anyhow` | the library returns a structured `Diagnostics` value and the CLI prints pasm-format messages; no error-enum machinery needed |
| `indexmap`            | ordered output is achieved with `BTreeMap` and `Vec`                                                                         |
| `walkdir`, `glob`     | the conformance manifest lists entries explicitly; `std::fs` is enough                                                       |
| `insta`, `snapbox`    | conformance is a byte-compare against committed oracle artifacts                                                             |

## Supply chain

Audited on 2026-12-08 with `cargo-audit 0.23.0` against the RustSec advisory
database: **61 crates scanned, 0 advisories, exit 0**. `cargo tree -d` prints
nothing — no crate appears in two semver-incompatible versions. The manifest
uses caret requirements only (no exact pins, no wildcards), and `Cargo.lock`
is committed.

Licences in the resolved tree are permissive: MIT, Apache-2.0, the
`MIT OR Apache-2.0` dual form, `Apache-2.0 WITH LLVM-exception`, Unicode-3.0
(for `unicode-ident`) and Unlicense/MIT (for `memchr`). `r-efi` offers
`LGPL-2.1-or-later` as one of three alternatives; the permissive options are
the ones that apply. No crate has missing licence metadata. The package itself
is MIT (`license = "MIT"`).

`cargo-deny` is not adopted: this is a single-package repository with no ban
list, no duplicate to keep out and no multi-source policy, so there is no
`deny.toml` to justify. `cargo audit` runs on dependency changes and on a
schedule in CI (task 5.1); `cargo deny check` would replace it only if a
policy file is later needed.

## Keeping versions current

```sh
cargo info <crate>     # latest version, MSRV and features on crates.io
cargo update           # pull the latest compatible releases into Cargo.lock
cargo test             # the conformance suite must still pass byte-for-byte
```
