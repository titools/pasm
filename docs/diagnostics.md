# Diagnostic codes

The assembler stamps every diagnostic with a stable code: errors
are numbered (`E001`…), warnings carry readable names
(`default_origin`). The codes are assigned chronologically and are
never reused or renumbered. Generated from
`src/diag_code.rs` — do not edit by hand.

- `E001` — the line cannot be parsed as a statement
- `E002` — the command word exceeds the length limit
- `E003` — a parameter is not valid at its position
- `E004` — a parameter exceeds the length limit
- `E005` — more parameters on the line than the engine accepts
- `E006` — a second label on the same line
- `E007` — the logical line exceeds the length limit
- `E008` — a string literal without its closing quote
- `E009` — a block comment left open at end of file
- `E010` — the mnemonic is not in the instruction table
- `E011` — an operand is malformed or out of range
- `E012` — an operand expression does not evaluate
- `E013` — the instruction is illegal on the selected core version
- `E014` — a register field is not allowed or invalid here
- `E020` — an unknown or malformed `#` directive
- `E021` — a `#define`/`.set`/`.asg`/`.var` name is taken or malformed
- `E022` — a substitution symbol assignment is malformed
- `E023` — an unbalanced conditional family
- `E024` — a `#` directive or substitution exceeds a length limit
- `E030` — an unrecognized dot command
- `E031` — a dot command operand is missing, malformed or out of range
- `E032` — a dot command value does not evaluate
- `E033` — the offset, origin, entry point or register state is invalid here
- `E034` — the program or a table exceeds a size limit
- `E040` — a source or include file cannot be opened
- `E041` — an output artifact cannot be written
- `E042` — a macro definition or invocation is malformed
- `E043` — a structure, scope or their elements are malformed

- `W[default_origin]` — the default code origin is used
- `W[undef_typo]` — `#undef` on a name that is not defined
- `W[main_mismatch]` — the `.main` name does not match the source file
- `W[listing]` — a listing-related warning
