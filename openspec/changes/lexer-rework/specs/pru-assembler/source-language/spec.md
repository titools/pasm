# pru-assembler/source-language Delta

## ADDED Requirements

### Requirement: Lexical structure

A logical line SHALL be tokenized into a stream of tokens with byte offsets:
identifiers, numbers (decimal, `0x`, `0b`, octal), register-and-field forms
(`Rn.wN.bN`), `&`/`#` immediates, commas, colons, operators, quoted strings and
whitespace, feeding the same diagnostics with token byte ranges attached.

#### Scenario: Terms keep their quirks

- **WHEN** a first term starts with `.` and contains no comma but a space
- **THEN** the term ends at the whitespace, exactly as the byte scanner did

#### Scenario: Tokens carry ranges

- **WHEN** `add r1, r2, 999` fails on operand 3
- **THEN** the diagnostic's span covers exactly the token range of `999`
