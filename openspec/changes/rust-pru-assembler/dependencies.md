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
   consumers, raised deliberately. It is the floor imposed by `proptest` (edition 2024,
   `clap`, `toml` and `similar` need 1.85). The development toolchain is pinned separately to
   the current stable, so failures are reproducible.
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
| `clap`               | 4.6.10  | 1.85 | MIT OR Apache-2.0 | `pasm` bin (feature `cli`) | CLI flag parsing                                             |
| `tracing-subscriber` | 0.3.23  | 1.65 | MIT               | `pasm` bin (feature `cli`) | installs the stdout subscriber for `-z`                      |
| `serde`              | 1.0.229 | 1.56 | MIT OR Apache-2.0 | dev — `tests/conformance`  | `derive` for manifest types                                  |
| `toml`               | 1.2.3   | 1.85 | MIT OR Apache-2.0 | dev — `tests/conformance`  | read `manifest.toml`                                         |
| `tempfile`           | 3.27.0  | 1.63 | MIT OR Apache-2.0 | dev — tests, `examples`    | temp dirs for CLI integration tests                          |
| `similar`            | 3.2.1   | 1.85 | Apache-2.0        | dev — `tests/conformance`  | readable diffs on mismatches                                 |
| `proptest`           | 1.12.0  | 1.88 | MIT OR Apache-2.0 | dev — `tests/differential` | property-driven differential harness over generated programs |

`toml` is published as `1.2.3+spec-1.1.0`; the `+spec-1.1.0` part is build metadata and is
not written in the dependency requirement.

In `Cargo.toml`, versions are ordinary caret requirements (for example `clap = "4.6.10"`),
so compatible patch and minor releases are picked up by `cargo update`. `Cargo.lock` is
committed so every build is reproducible. `clap` is the only normal dependency and it is
optional, behind the default-on `cli` feature that the `[[bin]]` requires; the harness crates
are `[dev-dependencies]`, so a consumer of the library never builds them. Each dependency is
declared with `default-features = false` and opts into exactly the features it uses.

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

## `clap` configuration and parity guardrails

`clap` is the flag parser, as infrastructure. What must stay exact is the pasm 0.87 CLI
contract — accepted flag syntax, diagnostic wording, usage text and exit codes — not the
parsing technique. To keep that contract:

```toml
[features]
default = ["cli"]
cli = ["dep:clap", "dep:tracing-subscriber"]

[dependencies]
tracing = { version = "0.1.44", default-features = false, features = ["std"] }
clap = { version = "4.6.10", optional = true, default-features = false, features = ["std", "derive", "error-context"] }
tracing-subscriber = { version = "0.3.23", optional = true, default-features = false, features = ["fmt", "ansi"] }

[[bin]]
name = "pasm"
required-features = ["cli"]
```

| Guardrail                                                                      | Reason                                                                                                                                                   |
| ------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `disable_help_flag(true)`, `disable_version_flag(true)`                        | pasm has no `-h`/`--help`: `-h` must report `Unknown flag 'h'`                                                                                           |
| No long options                                                                | a flag outside the pasm set must be rejected, so `--foo` is `Unknown flag '-'`                                                                           |
| Errors via `try_get_matches_from`, re-rendered by us                           | pasm's wording (`Unknown flag '%c'`, the `-V`/`-x`/`-X` conflict messages) replaces clap's `error: …` output                                             |
| Usage block is a static string owned by this repository; the banner is our own | the usage block is printed in pasm's exact wording, to stderr; the banner is `pasm <version>` with no TI copyright, to stdout (see `PARITY-CONTRACT.md`) |
| Positionals validated first                                                    | pasm scans for positional arguments before flags; a third positional reports the usage block without an `Unknown flag` message                           |

### Known deviations

These are cases where clap accepts slightly more than pasm 0.87 does. They only occur on
malformed invocations, never on a documented one, and they are pinned by unit tests so
they stay deliberate:

- Space-separated values (`-I dir`, `-D name`, `-C name`) are accepted. pasm instead takes
  the empty remainder as the value and treats `dir` as an input file.
- A leading `=` is stripped (`-I=dir` means `dir`). pasm keeps it.
- `-V34`: clap takes `34` as one value. pasm takes `3` and then reports `Unknown flag '4'`.

## Considered and not used

| Crate                 | Why not                                                                                                                      |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `annotate-snippets`   | pasm diagnostics are single lines (`<file>:<line>: Error: <message>`); there are no code snippets to render                  |
| `regex`, `nom`        | semantics must be a hand-rolled port of the C source                                                                         |
| `thiserror`, `anyhow` | the library returns a structured `Diagnostics` value and the CLI prints pasm-format messages; no error-enum machinery needed |
| `indexmap`            | ordered output is achieved with `BTreeMap` and `Vec`                                                                         |
| `walkdir`, `glob`     | the conformance manifest lists entries explicitly; `std::fs` is enough                                                       |
| `insta`, `snapbox`    | conformance is a byte-compare against committed oracle artifacts                                                             |

## Keeping versions current

```sh
cargo info <crate>     # latest version, MSRV and features on crates.io
cargo update           # pull the latest compatible releases into Cargo.lock
cargo test             # the conformance suite must still pass byte-for-byte
```
