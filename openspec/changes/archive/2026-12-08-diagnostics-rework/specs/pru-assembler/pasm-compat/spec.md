# pru-assembler/pasm-compat Delta

## MODIFIED Requirements

### Requirement: Byte-identical process behaviour

For every corpus entry, the Rust assembler invoked with the entry's arguments SHALL produce
artifacts, exit code and the set of created files byte-identical to the recorded
expectation, except for the acceptable differences and documented divergences in
`PARITY-CONTRACT.md`. Console output is owned by pasm (owner decisions of 2026-12-08) and
SHALL NOT be compared.

#### Scenario: Example app parity

- **WHEN** corpus entry `PRU_gpioToggle` is assembled with `-V3 -b`
- **THEN** `PRU_gpioToggle.bin`, the exit code and the set of created files are identical to
  the recorded expectation

#### Scenario: Big-endian parity

- **WHEN** a corpus entry is assembled with `-B`
- **THEN** the produced `<base>.bib` is byte-identical to the recorded `.bib`

#### Scenario: Listing parity is exact

- **WHEN** a corpus entry is assembled with `-l` or `-L`
- **THEN** the `.lst` or `.txt` file is byte-identical to the recorded one, with no
  normalization of whitespace or columns

#### Scenario: Trace entry

- **WHEN** a corpus entry is assembled with `-z`
- **THEN** the artifacts and the exit code are identical to the recorded ones

#### Scenario: Console text is owned

- **WHEN** an error-path corpus entry produces diagnostics whose wording differs from the
  recorded oracle stderr
- **THEN** the entry still passes, because its artifacts, exit code and created-file set
  match

#### Scenario: Failed assembly leaves the same files

- **WHEN** an error entry is assembled with `-l`
- **THEN** the Rust run leaves exactly the files the oracle left, with the same bytes, and
  exits with the same code

## REMOVED Requirements

### Requirement: Differential harness in three shapes

**Reason**: the owner removed the oracle side-by-side comparisons (2026-12-08) — the gate is
the recorded corpus (artifacts, exit code, file set) plus oracle-free properties. The
property harness continues as its own requirement below; `examples/record.rs` stays, because
artifact expectations still come from the oracle.

### Requirement: Normalizations are enumerated

**Reason**: console output is not compared at all, so there are no normalizations left to
enumerate; the recorded console text in `expected/` is kept for the record but is not read
by the gate.

## ADDED Requirements

### Requirement: Property harness

The property harness SHALL generate valid programs with an explicit seed and assert
implementation invariants without an oracle: deterministic outputs across repeated runs,
well-formed artifacts, exit codes restricted to 0 and 1, and no panic or hang on arbitrary
byte input (robustness fuzzing with a hard timeout). It SHALL report the number of cases
run.

#### Scenario: Seeded invariants

- **WHEN** the property harness runs its seeded generator
- **THEN** every generated program assembles twice with byte-identical artifacts and an
  exit code of 0 or 1

#### Scenario: Robustness fuzzing

- **WHEN** the fuzzer feeds arbitrary structured-garbage input to the binary under a hard
  timeout
- **THEN** the process neither panics nor hangs, exits 0 or 1, and leaves only files the
  flags allow

#### Scenario: Failures shrink

- **WHEN** an invariant fails on a generated program
- **THEN** the failure is reported with a shrunk minimal program and the seed
