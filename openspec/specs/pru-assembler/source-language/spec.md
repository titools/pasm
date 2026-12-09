# pru-assembler/source-language Specification

## Purpose

Defines the PASM source language the Rust assembler accepts, exactly as TI
pasm 0.87 interprets it: the logical-line model (comments, continuations,
quotes), the `#` preprocessor commands (includes, text equates, conditional
assembly), line parsing and labels, expressions, the twenty dot commands,
macros and structs. Each requirement states what the reference
implementation does, quirks included, so that existing `.p` sources assemble
unchanged and diagnostics land on the same lines. The two deliberate
deviations from the oracle are the ones recorded in `PARITY-CONTRACT.md`.

## Requirements

### Requirement: Logical line model

The preprocessor SHALL hand the parser one logical line at a time. Lines
that are blank or hold only comments SHALL be dropped, only the leading and
trailing whitespace of a line SHALL be trimmed, and runs of spaces and tabs
inside it SHALL be preserved. The preprocessor SHALL NOT fold case.

#### Scenario: Blank and comment-only lines

- **WHEN** a file contains an empty line, a line of spaces and a line holding
  only `; note`
- **THEN** none of the three reaches the parser and none produces a
  diagnostic

#### Scenario: Internal whitespace is kept

- **WHEN** a line separates its mnemonic from its operands with two tabs
- **THEN** the parser receives the two tabs unchanged

### Requirement: Location reported for a logical line

Every diagnostic for a logical line SHALL be located on the last physical
line that contributed to it, whether the line was joined from continuations
or spans a multi-line block comment. The location SHALL carry the base name
of the source file only; its directory SHALL NOT be printed.

#### Scenario: Statement continued over several lines

- **WHEN** a statement is continued with backslashes over lines 3 to 5 and
  the statement fails
- **THEN** the diagnostic is reported on line 5

#### Scenario: Block comment spanning lines

- **WHEN** a line is `x /* c`, continued by two comment lines and closed by
  `c */ y`, and the resulting line fails
- **THEN** the diagnostic is reported on the line that holds `*/`

### Requirement: Comment forms

Three comment forms SHALL be recognised. `;` SHALL start a comment that runs
to the end of the line, and so SHALL `//`. `/*` SHALL start a block comment
that runs to the next `*/`; it MAY span several lines and SHALL NOT nest.
Inside a `"…"` string none of the three SHALL start a comment.

#### Scenario: Semicolon comment

- **WHEN** a line is `ldi r0, 1 ; five`
- **THEN** the parser receives `ldi r0, 1`

#### Scenario: Slash-slash comment

- **WHEN** a line carries `// note` after its operands, outside a string
- **THEN** everything from `//` to the end of the line is discarded

#### Scenario: Block comment inside a line

- **WHEN** a line is `ADD r1, /* sum */ r2`
- **THEN** the comment is removed, the text on both sides of it forms one
  logical line, and the line is located on the line of the `*/`

#### Scenario: Comment marker inside a string

- **WHEN** a closed string on a line contains `;`, `//` or `/*`
- **THEN** those characters are kept and start no comment

### Requirement: No escape character

The source SHALL have no escape character. A backslash SHALL protect
nothing inside a string: `\"` SHALL toggle the string state like any other
`"`.

#### Scenario: Backslash before a quote

- **WHEN** a line contains `\"`
- **THEN** the `"` is an ordinary quote: it toggles the string state and the
  backslash protects nothing

### Requirement: Tokens joined across a block comment

A block comment SHALL separate nothing: the text before `/*` and the text
after `*/` SHALL be joined directly, so a comment MAY split a `#` command
word or any other token.

#### Scenario: Directive word split by a comment

- **WHEN** a line is `#def/*x*/ine A 1`
- **THEN** it is executed as `#define A 1`

### Requirement: Unterminated block comment

On a `/*` that is never closed the pasm 0.87 oracle hangs forever. The Rust
assembler SHALL instead report the error `Unterminated comment` on the line
of the opening `/*`, stop, and fail the assembly. This is a recorded
deviation: no corpus entry can exercise the oracle on this input.

#### Scenario: Comment left open at end of file

- **WHEN** the last line of a file opens a `/*` comment that is never closed
- **THEN** the assembler terminates, reports `Unterminated comment` on that
  line and exits non-zero without writing artifacts

### Requirement: Line continuation

A backslash SHALL continue the logical line only when it is the last
character before the newline: the backslash and the newline SHALL be removed
and the next physical line appended with its leading whitespace kept. A
backslash inside a `;` or `//` comment SHALL NOT continue the line.

#### Scenario: Continuation with trailing space

- **WHEN** the line `ldi r0, 1 \` is followed by the line ` + 2`
- **THEN** the logical line is `ldi r0, 1  + 2`

#### Scenario: Leading whitespace of the next line is kept

- **WHEN** the line `1 +` is followed by the line `   2`
- **THEN** the logical line is `1 +    2`

#### Scenario: Backslash inside a comment

- **WHEN** a line `; note \` ends with a backslash and is followed by `nop`
- **THEN** no continuation happens and `nop` is a line of its own

#### Scenario: Continuation on a directive line

- **WHEN** the line `#define A 1 + \` is followed by the line `   2`
- **THEN** `A` is defined as the text `1 +    2`

### Requirement: Backslash that continues nothing

A backslash that is not followed by a newline SHALL be kept as an ordinary
character. A backslash as the last byte of the file SHALL raise no
diagnostic; there is no error for an unfinished continuation.

#### Scenario: Backslash at end of file

- **WHEN** the last byte of the source file is a backslash
- **THEN** no diagnostic is produced for it

### Requirement: Open quotes

Every `"` on a logical line SHALL toggle its in-string state and nothing
else. A line that ends inside a string SHALL report the error `Open Quotes`;
the line SHALL still be passed on and SHALL then also report the error
`Non-terminated string`.

#### Scenario: Unterminated string

- **WHEN** a line ends with an odd number of `"`
- **THEN** two errors are reported for that line: `Open Quotes`, then
  `Non-terminated string`

### Requirement: Line length limit

After equate substitution a logical line SHALL be at most 8191 characters,
or 255 characters when it is read inside a `.macro` body. A longer line
SHALL report the error `Line too long`. When that error, or
`Non-terminated string`, is raised during equate substitution, the file
SHALL be treated as ended at that line.

#### Scenario: Line too long in a macro body

- **WHEN** a line of a `.macro` body is longer than 255 characters
- **THEN** the error `Line too long` is reported for it

### Requirement: Source is processed as bytes

The source SHALL be read as bytes, not as text. A `0xFF` byte SHALL be
treated as end of file, exactly as in the oracle, and the rest of the file
SHALL be dropped silently. A NUL byte SHALL end the logical line, and the
remainder of that physical line SHALL be read as a further line with the
same line number.

#### Scenario: 0xFF byte in the source

- **WHEN** a source file contains a `0xFF` byte
- **THEN** nothing after that byte is assembled and no diagnostic is
  produced

#### Scenario: NUL byte inside a line

- **WHEN** a physical line is `ldi r0, 1`, a NUL byte, then ` junk`
- **THEN** `ldi r0, 1` is assembled and ` junk` is read as a separate line
  with the same line number

#### Scenario: NUL byte inside a comment

- **WHEN** a NUL byte occurs inside a `/* … */` comment
- **THEN** it is skipped as an ordinary comment byte

### Requirement: Line structure

A logical line SHALL be split into an optional label and at most 15
operands, comma-separated, with outer blanks removed and inner blanks
kept. Term 0 SHALL be a run of letters, digits, `_`, `?` and `.` that
starts with a letter, `_`, `?` or `.`; any other first character SHALL
report `Syntax error in Cmd/Opcode`. The 16-operand cap and `?` in names
are raised for the TI `icss_*.inc` macros (`clpru-conditional`); pasm 0.87
allowed 11 operands and no `?`.

#### Scenario: Label with instruction

- **WHEN** a line is `L: ADD r1, r2`
- **THEN** the label `L` is defined and `ADD r1, r2` is assembled

#### Scenario: Two labels on one line

- **WHEN** a line is `L2: L3:`
- **THEN** the error `Two labels found on the same line` is reported

#### Scenario: Trailing comma

- **WHEN** a line is `ADD r1, r2, r3,`
- **THEN** it assembles exactly as `ADD r1, r2, r3`

#### Scenario: Missing commas

- **WHEN** a line is `ADD r1 r2 r3`
- **THEN** it is parsed as one operand and reports `Expected 3 operands`

#### Scenario: Empty operand

- **WHEN** a line is `ADD r1,,r3`
- **THEN** the error `Syntax error in parameter 2` is reported

#### Scenario: Too many operands

- **WHEN** a line has 16 operands
- **THEN** the error `Too many parameters on line` is reported

### Requirement: Operand start characters

An operand SHALL start with a letter, a digit or one of `_ . # - ( " & *
?`. Any other first character, including `+`, `,` and `~`, SHALL report
the error `Syntax error in parameter %d` with the 1-based operand number.
The `?` is raised for the TI local-label convention
(`clpru-conditional`); pasm 0.87 rejected it.

#### Scenario: Operand starting with a plus

- **WHEN** a line is `ADD r1, r2, +1`
- **THEN** the error `Syntax error in parameter 3` is reported

### Requirement: Term length limit

A term 0 that reaches 128 characters SHALL report `Cmd/Opcode too long`.
Any other term that reaches 128 characters SHALL report
`Parameter %d too long` with the 1-based operand number.

#### Scenario: Long operand

- **WHEN** an operand is 128 characters long
- **THEN** the error `Parameter %d too long` is reported for it

### Requirement: Case rules of names

Mnemonics, dot-command names and the register, bank and field letters of
operands SHALL be matched case-insensitively, ASCII only. Labels, equates,
struct, scope and macro names SHALL be matched case-sensitively.

#### Scenario: Case-insensitive mnemonic

- **WHEN** a mnemonic is written as `mov`, `MOV` or `Mov`
- **THEN** all three are accepted and encode identically

#### Scenario: Case-insensitive dot command

- **WHEN** a line is `.ORIGIN 0`
- **THEN** it is executed as `.origin 0`

#### Scenario: Case-sensitive macro name

- **WHEN** the macro `M` is invoked by a line `m R7`
- **THEN** the error `Invalid opcode` is reported

### Requirement: Register operand forms

A register operand SHALL be written `rN` with `N` from 0 to 31, optionally
followed by a `.b0`–`.b3`, `.w0`–`.w2` or `.t0`–`.t31` field. A
constant-table operand SHALL be `c0` to `c31`. Their encoding is specified
by `pru-assembler/isa-encoding`.

#### Scenario: Bit-field operand

- **WHEN** `QBBS DONE, r1.t0` is assembled for `-V3`
- **THEN** it encodes register R1 with bit offset 0 as the tested bit

#### Scenario: Register out of range

- **WHEN** an operand is `r32`
- **THEN** it is rejected with
  `Operand %d '%s' invalid register or register mode`

### Requirement: Label syntax

A label SHALL be term 0 of a line followed by `:`. Its name SHALL be at most
127 characters; a longer name SHALL report the error `Label too long`. The
label SHALL take the code offset in force at its line, so a label that
shares a line with a later `.origin` SHALL take the offset that was current
before the command runs.

#### Scenario: Forward branch reference

- **WHEN** a branch references a label that is defined later in the file
- **THEN** assembly succeeds and the branch target is the label's word
  offset

#### Scenario: Label too long

- **WHEN** a label name of 128 characters or more is defined
- **THEN** the error `Label too long` is reported and the label is not
  created

#### Scenario: Label on the line of an origin change

- **WHEN** a line is `LBL: .origin 0` and code has been generated before it
- **THEN** `LBL` takes the offset in force before the `.origin` runs

### Requirement: Name uniqueness

Labels, equates, structs, scopes and macros SHALL share one namespace. When
any of them is created under a name that is already taken, one error SHALL
be reported, checking in order: `Illegal use of reserved word '%s'`,
`'%s' is already a label`, `'%s' is already an equate`,
`'%s' is already a structure or scope`, `'%s' is already a macro`. The
first hit SHALL win and the name SHALL NOT be created.

#### Scenario: Label named after a reserved word

- **WHEN** a line defines the label `.end:`
- **THEN** the error `Illegal use of reserved word '.end'` is reported

#### Scenario: Label defined twice

- **WHEN** the same label is defined on two lines
- **THEN** the second line reports `'NAME' is already a label` with the
  label's name

#### Scenario: Equate named after a label

- **WHEN** the label `X` exists and a later line is `#define X 1`
- **THEN** `'X' is already a label` is reported and no equate is created

### Requirement: Label lookup and lifetime

A label SHALL be looked up by exact, case-sensitive comparison, and the
first match SHALL win. Labels SHALL be created in pass 1 only and SHALL
survive into pass 2. There SHALL be no limit on the number of labels.

#### Scenario: Case-sensitive label lookup

- **WHEN** a branch refers to `done` and only `DONE` is defined
- **THEN** pass 2 reports `Not found: 'done'`

#### Scenario: Labels persist between passes

- **WHEN** a label is defined in pass 1 and referenced in pass 2
- **THEN** the pass 2 reference resolves to the value created in pass 1

### Requirement: Label name of 64 or more characters

A label whose name is 64 to 127 characters long overruns a field in the
oracle's `.dbg` writer, which is undefined behaviour there. The assembler
SHALL reject such a label with `Label too long` in every run, with or
without `-d`, as fixed in `PARITY-CONTRACT.md`.

#### Scenario: Long label without debug output

- **WHEN** a label whose name is 64 characters or longer is defined in a
  run without `-d`
- **THEN** the assembler reports `Label too long` and the label is not
  created

### Requirement: Code origin defaults to word 8

Before a label is created or a word is emitted, the assembler SHALL make
sure an origin exists. If none was set it SHALL use word 8 as the code
origin and, for `-V1` and later, SHALL report the warning
`Using default code origin of 8` on that line, at most once per pass. For
`-V0` it SHALL instead emit the legacy word `0x21000900` at word 8, start
the code at word 9 and report nothing.

#### Scenario: Default origin warning

- **WHEN** a source without `.origin` defines its first label on line 1
- **THEN** the warning `Using default code origin of 8` is reported on
  line 1 and the label has the value 8

#### Scenario: Warning is reported once

- **WHEN** a source without `.origin` contains a label and an instruction
- **THEN** the warning is reported once, on the first of the two lines

#### Scenario: Legacy mode

- **WHEN** a source without `.origin` is assembled with `-V0`
- **THEN** the word `0x21000900` is placed at word 8, the code starts at
  word 9 and no warning is reported

### Requirement: Program size limit

When the code offset reaches 16384 words, the assembler SHALL report the
fatal error `Max program size exceeded` and SHALL stop.

#### Scenario: Program too large

- **WHEN** a source places code at word 16384 or beyond
- **THEN** the assembler reports `Max program size exceeded` and exits
  non-zero

### Requirement: Hash command recognition

A `#` command SHALL be a logical line whose first character is `#`. The next
character SHALL be a letter, otherwise the error `Expected {a-z} after #`
SHALL be reported. The command word SHALL run to the first space, tab or end
of line and SHALL be matched case-insensitively; only its first 127
characters SHALL be examined.

#### Scenario: Indented command

- **WHEN** a line is `  #define A 1`
- **THEN** it is executed as `#define A 1`

#### Scenario: Digit after the hash

- **WHEN** a line is `#1foo`
- **THEN** the error `Expected {a-z} after #` is reported

#### Scenario: Upper-case command word

- **WHEN** a line is `#DEFINE A 1`
- **THEN** it is executed as `#define A 1`

### Requirement: Hash command set

Exactly ten `#` commands SHALL exist: `#include`, `#define`, `#undef`,
`#ifdef`, `#ifndef`, `#else`, `#endif`, `#error`, `#warn` and `#note`. Any
other command word SHALL report the error `Unknown # directive`.

#### Scenario: Unknown command

- **WHEN** a line is `#pragma once` in an assembled block
- **THEN** the error `Unknown # directive` is reported

#### Scenario: No conditional expression

- **WHEN** a line is `#if 1` in an assembled block
- **THEN** the error `Unknown # directive` is reported

#### Scenario: No else-if

- **WHEN** a line is `#elif 1` in an assembled block
- **THEN** the error `Unknown # directive` is reported

#### Scenario: No warning command

- **WHEN** a line is `#warning x` in an assembled block
- **THEN** the error `Unknown # directive` is reported; the warning command
  is `#warn`

### Requirement: Message commands

`#error`, `#warn` and `#note` SHALL take the rest of their line verbatim as
the message, and an empty message SHALL be allowed. `#error` SHALL report
an error. `#warn` SHALL report a warning in pass 1 only. `#note` SHALL
print a note on stdout in pass 1 only.

#### Scenario: Error without text

- **WHEN** a line is `#error`
- **THEN** an error with an empty message is reported

#### Scenario: Message keeps its spacing

- **WHEN** a line is `#error  two spaces`
- **THEN** the message is ` two spaces`, beginning with the second space

#### Scenario: Note goes to stdout

- **WHEN** a line `#note hello` is assembled without errors before it
- **THEN** stdout carries a `Note:` line for `hello`, printed in pass 1
  only

### Requirement: Name operand of conditional commands

`#undef`, `#ifdef` and `#ifndef` SHALL take a single name that runs to the
end of the line: a letter or `_`, then letters, digits or `_`. A bad first
character SHALL report `Illegal label`; a space or tab before the end of the
line `Unexpected additional characters on line`; any other non-identifier
character `Illegal name`; a name of 128 characters or more `Label too long`.

#### Scenario: Text after the name

- **WHEN** a line is `#ifdef FOO bar`
- **THEN** the error `Unexpected additional characters on line` is reported

#### Scenario: Trailing blanks are harmless

- **WHEN** a line is `#undef A` followed by spaces
- **THEN** it is executed as `#undef A`

#### Scenario: Name with a bad character

- **WHEN** a line is `#ifdef FOO$`
- **THEN** the error `Illegal name` is reported

### Requirement: Undefining an equate

`#undef name` SHALL remove the equate `name`. Removing a name that is not
defined SHALL report the warning `Undef attempt on undfined '%s'`, spelled
verbatim, and assembly SHALL go on.

#### Scenario: Undefine an unknown name

- **WHEN** a line is `#undef NOPE` and no equate `NOPE` exists
- **THEN** the warning `Undef attempt on undfined 'NOPE'` is reported

### Requirement: Quoted include

`#include "name"` SHALL open `name` in the directory of the file that
contains the `#include`, and SHALL NOT consult the `-I` directories. The
directory of that path SHALL become the included file's own directory and
SHALL NOT be normalised: `.` and `..` are kept as written.

#### Scenario: Quoted include is not searched

- **WHEN** the assembler runs with `-Ilib`, the main file in the current
  directory contains `#include "ang.p"` and `ang.p` exists only in `lib`
- **THEN** assembly fails with `Can't open source file './ang.p'`

#### Scenario: Nested quoted includes

- **WHEN** `n/m.p` contains `#include "s/a.p"` and `n/s/a.p` contains
  `#include "../n2/b.p"`
- **THEN** the third file is opened as `n/s/../n2/b.p`

### Requirement: Angle include

`#include <name>` SHALL search the `-I` directories in the order they were
given and SHALL use the first `dir/name` that is readable. There SHALL be no
fallback to the directory of the including file and no retry with the bare
name. If no directory holds the file, the fatal error
`Could not find '%s' in include paths` SHALL be reported against the
including file.

#### Scenario: First matching directory wins

- **WHEN** `-Ia -Ib` is given and both `a/x.p` and `b/x.p` exist
- **THEN** `a/x.p` is included

#### Scenario: No bare-name retry

- **WHEN** the assembler runs with `-Ilib`, the source contains
  `#include <sub/s.p>` and `lib/sub/s.p` does not exist
- **THEN** assembly fails with `Could not find 'sub/s.p' in include paths`

### Requirement: Rooted include names

For an angle include whose name begins with `/` or `.`, the `-I` search
SHALL be skipped and the name SHALL be used as given, resolved against the
working directory of the process and not against the directory of the
including file.

#### Scenario: Dot-relative angle include

- **WHEN** the source contains `#include <./x.p>`
- **THEN** `./x.p` is opened relative to the working directory, whether or
  not `-I` directories are given

### Requirement: Absolute include paths

When the first character after the opening `"` or `<` is `/` or `\`, the
directory prefix of a quoted include SHALL be discarded, so an absolute path
SHALL work in both forms.

#### Scenario: Absolute quoted include

- **WHEN** a file in a subdirectory contains `#include "/tmp/abs.p"`
- **THEN** the assembler opens `/tmp/abs.p`

### Requirement: Drive-letter rule in include names

A `:` in an include name SHALL be treated as a drive separator on every
platform: only the character copied immediately before the `:` is kept,
copying resumes right after the `:`, and everything copied earlier is
discarded.

#### Scenario: Colon in an angle include

- **WHEN** the source contains `#include <a:b.p>`
- **THEN** the assembler looks for a file named `ab.p`

### Requirement: Include syntax errors

After `#include`, spaces and tabs and then `"` or `<` SHALL follow, else
`Expected " or < after #include`. The name SHALL end at the matching `"` or
`>`, immediately followed by the end of the line, else
`Expected EOL after '%s'`. A name of 255 characters or more SHALL report
`Filename too long in #include`; an empty name `Null filename in #include`;
a line that ends before the closing delimiter `Bad filename in #include`.

#### Scenario: Empty include name

- **WHEN** a line is `#include ""` or `#include <>`
- **THEN** the error `Null filename in #include` is reported

#### Scenario: Missing opening delimiter

- **WHEN** a line is `#include x.p`
- **THEN** the error `Expected " or < after #include` is reported

#### Scenario: Text after the include

- **WHEN** a line is `#include <c2.p> x`
- **THEN** the error `Expected EOL after 'c2.p'` is reported, followed by
  no further bytes; the oracle appends unpredictable bytes here

### Requirement: Included file is assembled in line

An included file SHALL be assembled immediately, as if its text stood in
place of the `#include` line, and the including file SHALL resume after it.
No include guard SHALL exist: including the same file twice SHALL assemble
it twice.

#### Scenario: Same file included twice

- **WHEN** a file is included by two `#include` lines
- **THEN** its content is assembled twice

### Requirement: Include nesting limits

At most 15 files SHALL be open at once; opening a 16th SHALL report the
fatal error `Too many open files`. Opening the 11th to 15th file SHALL
report the warning `%d open files - possible #include recursion` with the
count. A run SHALL open at most 64 distinct files; a 65th SHALL report the
fatal error `Max source files exceeded`. Each SHALL be reported against the
file containing the `#include`.

#### Scenario: Deep include chain

- **WHEN** an include chain opens an 11th nested file
- **THEN** the warning `11 open files - possible #include recursion` is
  reported

#### Scenario: Too many distinct files

- **WHEN** a run opens a 65th distinct source file
- **THEN** the assembler reports `Max source files exceeded`

### Requirement: Define syntax

`#define name` or `#define name value` SHALL define an equate. The name
SHALL match `[A-Za-z_][A-Za-z0-9_]*` and SHALL be at most 127 characters. A
name that does not start with a letter or `_` SHALL report `Illegal label`;
any other non-identifier character in it `Illegal #define`; a name of 128
characters or more `Label too long`.

#### Scenario: Function-like define

- **WHEN** a line is `#define F(x) x`
- **THEN** the error `Illegal #define` is reported

#### Scenario: Name starting with a digit

- **WHEN** a line is `#define 1A 2`
- **THEN** the error `Illegal label` is reported

### Requirement: Equate value is text

The value SHALL be everything after the name and the following spaces and
tabs, kept verbatim to the end of the line. `#define A` with no value SHALL
store `1`. Comments are removed before the command runs, and the value
SHALL have no length limit. The preprocessor SHALL never evaluate a value.

#### Scenario: Define without a value

- **WHEN** a line is `#define A` and a later line uses `A`
- **THEN** `A` is replaced by `1`

#### Scenario: Value spacing

- **WHEN** `#define A    7` is written in place of `#define A 7`
- **THEN** both define the same value `7`

#### Scenario: Comment after the value

- **WHEN** a line is `#define A 1 ; five`
- **THEN** the stored value is `1`

### Requirement: Equate substitution

On every line that reaches the parser, each word that exactly equals an
equate name SHALL be replaced by its text, case-sensitively. No substitution
SHALL happen inside a `"…"` string, in a token that starts with a digit, or
in a word that merely contains the name.

#### Scenario: Partial match is not replaced

- **WHEN** `#define A 1` precedes a line that uses `A1` and `1A`
- **THEN** both stay as written

#### Scenario: No substitution inside a string

- **WHEN** `#define A 1` precedes a line containing `"A"`
- **THEN** the string stays `"A"`

#### Scenario: Whitespace around a use is kept

- **WHEN** `A` is `1`, `D` is `5` and a line reads `A  +  D`
- **THEN** the parser receives `1  +  5`

#### Scenario: Equate in label position

- **WHEN** `#define A 1` precedes the line `A:`
- **THEN** the line becomes `1:` and reports `Syntax error in Cmd/Opcode`

### Requirement: Nested equates

An equate whose value contains other equate names SHALL expand them at use.
An equate that refers to itself SHALL expand exactly once, so its own name
is left in the text.

#### Scenario: Value naming another equate

- **WHEN** `#define A 1` and `#define B A+2` precede a line that uses `B`
- **THEN** `B` becomes `1+2`

#### Scenario: Self-referencing equate

- **WHEN** `#define C C+1` precedes a line that uses `C`
- **THEN** `C` becomes `C+1`

### Requirement: Equate redefinition is an error

Redefining an equate through `#define` SHALL always be an error, whether or
not the new value is identical and including when the name is a `-D`
equate: `'%s' is already an equate` SHALL be reported and the equate SHALL
keep its first value. An equate name SHALL also be refused when it is
already a reserved word, a label, a struct, a scope or a macro.

#### Scenario: Identical redefinition

- **WHEN** the line `#define A 1` appears twice
- **THEN** the second line reports `'A' is already an equate`

#### Scenario: Collision with a command-line equate

- **WHEN** the assembler is invoked with `-DX=1` and the source contains
  `#define X 1`
- **THEN** `'X' is already an equate` is reported on the `#define` line

### Requirement: Equate scope and lifetime

Equates SHALL be global and order-sensitive: an equate SHALL be visible from
its `#define` to the matching `#undef` or the end of the pass, and `-D`
equates from the start of the pass. Equates SHALL cross `#include` boundaries
in both directions. The table SHALL be discarded at the end of each pass and
rebuilt for the next, so both passes expand identically.

#### Scenario: Equate defined in an include

- **WHEN** an included file contains `#define A 1`
- **THEN** after the `#include` line the including file expands `A` to `1`

#### Scenario: Equate used in an include

- **WHEN** `#define A 1` precedes an `#include`
- **THEN** the included file expands `A` to `1`

### Requirement: Conditional stack

`#ifdef name` and `#ifndef name` SHALL push one level on a single
conditional stack that is shared by all files. The level SHALL be true when
the name is defined, or for `#ifndef` when it is not defined. `#else` SHALL
flip the level and `#endif` SHALL pop it.

#### Scenario: Skipped block

- **WHEN** a block is wrapped in `#ifdef DEBUG` and `DEBUG` is not defined
- **THEN** the block is skipped

#### Scenario: Negated condition

- **WHEN** a block is wrapped in `#ifndef DEBUG` and `DEBUG` is defined
- **THEN** the block is skipped

#### Scenario: Defined name assembles the block

- **WHEN** a block is wrapped in `#ifdef DEBUG` and `DEBUG` is defined
- **THEN** the block is assembled

### Requirement: Conditional nesting limit

The stack SHALL hold at most 8 levels. A 9th `#ifdef` or `#ifndef` SHALL
report the error `Conditional nesting limit exceeded` and push nothing. The
limit SHALL be checked before a false block is skipped, so it SHALL fire
inside skipped blocks as well.

#### Scenario: Ninth nested conditional

- **WHEN** nine `#ifdef X` lines are nested
- **THEN** the ninth reports `Conditional nesting limit exceeded`

#### Scenario: Limit inside a skipped block

- **WHEN** the nesting reaches 9 inside a false block
- **THEN** the error is reported there too

### Requirement: Skipping a false block

Inside a false block every non-command line SHALL be skipped, and so SHALL
every `#` command other than `#ifdef`, `#ifndef`, `#else` and `#endif`,
without being validated. An unknown command such as `#if`, `#elif` or
`#foo` SHALL produce no error there, and the name of a nested `#ifdef`
SHALL not be checked. Skipped lines SHALL still be read by the line reader,
so `Open Quotes` and `Line too long` can be reported inside a false block.

#### Scenario: Unsupported commands inside a false block

- **WHEN** `#if 1`, `#elif 1` and `#foo` appear inside `#ifdef UNDEFINED`
- **THEN** no diagnostic is produced for them

#### Scenario: Malformed name inside a false block

- **WHEN** `#ifdef 9bad` appears inside a false block
- **THEN** no diagnostic is produced for it

#### Scenario: Error command inside a false block

- **WHEN** `#error x` appears inside a false block
- **THEN** no error is reported

#### Scenario: Open quotes inside a false block

- **WHEN** a skipped line ends with an odd number of `"`
- **THEN** `Open Quotes` is reported for it

### Requirement: Else command

`#else` SHALL take no operand; text after it SHALL report
`Unexpected additional characters on line`. With no open level, or with a
second `#else` on the same level, it SHALL report
`Multiple #else or use without corresponding #if`. It SHALL flip the level
and then force it false if any outer level is false.

#### Scenario: Level opened inside a false block

- **WHEN** `#ifdef A`, `#else` and `#endif` appear inside a false block
- **THEN** both halves are skipped

#### Scenario: Text after else

- **WHEN** a line is `#else x`
- **THEN** the error `Unexpected additional characters on line` is reported

#### Scenario: Second else

- **WHEN** two `#else` lines follow one `#ifdef`
- **THEN** the second reports `Multiple #else or use without corresponding
#if`

### Requirement: Endif command

`#endif` SHALL take no operand. Text after it SHALL report
`Unexpected additional characters on line` and SHALL leave the level open.
With no open level it SHALL report `#endif without corresponding #if`.

#### Scenario: Text after endif

- **WHEN** a line is `#endif x`
- **THEN** `Unexpected additional characters on line` is reported, the level
  stays open and the file ends with `#endif mismatch in file`

#### Scenario: Endif without if

- **WHEN** a line `#endif` appears with no open level
- **THEN** the error `#endif without corresponding #if` is reported

### Requirement: Conditional stack across files

Each file SHALL remember the stack depth at which it was opened. If the
depth differs when the file ends, the error `#endif mismatch in file` SHALL
be reported on the file's last line. The file SHALL count as finished, the
stack SHALL NOT be unwound, and the including file SHALL go on with the
stale state.

#### Scenario: Conditional left open in an include

- **WHEN** an included file leaves an `#ifdef` open
- **THEN** the error is reported on the include's last line, the rest of the
  parent is governed by the leftover level, and the parent ends with a
  second `#endif mismatch in file`

#### Scenario: Bare endif in an include

- **WHEN** an included file contains a bare `#endif`
- **THEN** it closes the parent's `#if`, the error is reported at the end of
  the include, and the parent's own `#endif` reports
  `#endif without corresponding #if`

#### Scenario: Conditional left open in the main file

- **WHEN** the main file ends with an open `#ifdef`
- **THEN** `#endif mismatch in file` is reported on its last line

### Requirement: Expression value model

An expression SHALL evaluate to a 32-bit unsigned value. All arithmetic
SHALL wrap silently on overflow, `>>` SHALL be a logical shift, and there
SHALL be no floating point and no signed comparison.

#### Scenario: Unary minus wraps

- **WHEN** `.codeword` is given `-1 >> 1`
- **THEN** the emitted word is `0x7fffffff`

#### Scenario: Division is unsigned

- **WHEN** an expression is `(0-5)/3`
- **THEN** it evaluates to `0x55555553`

#### Scenario: Modulo is unsigned

- **WHEN** an expression is `(0-5)%3`
- **THEN** it evaluates to `2`

### Requirement: Expression operators and precedence

An expression SHALL be a value, then zero or more operator-and-value pairs,
with exactly ten binary operators: `* / %` bind tightest, then `+ -`, then
`<< >>`, then `&`, then `^`, then `|`. Operators of equal precedence SHALL
be left-associative. Unary `-`, unary `~` and parentheses SHALL bind tighter
than every binary operator.

#### Scenario: Parenthesised arithmetic

- **WHEN** an immediate operand is written `(2+3)*4`
- **THEN** it evaluates to 20 and encodes exactly as the literal `20`

#### Scenario: Multiplication before addition

- **WHEN** an expression is `1+2*3`
- **THEN** it evaluates to `7`

#### Scenario: Left-associative subtraction

- **WHEN** an expression is `20-5-3`
- **THEN** it evaluates to `12`

#### Scenario: Left-associative division

- **WHEN** an expression is `64/4/2`
- **THEN** it evaluates to `8`

### Requirement: Unsupported expression operators

No operator other than the ten binary operators, unary `-`, unary `~` and
parentheses SHALL exist. A comparison, equality or logical operator that
reaches the evaluator, such as `<>`, `==`, `<`, `>`, `&&` or `||`, SHALL
not be recognised and the operand SHALL fail with the caller's
error-in-expression diagnostic.

#### Scenario: Comparison is not an operator

- **WHEN** an immediate operand is written `1 < 2`
- **THEN** the operand fails and `Operand %d error in expression` is
  reported

#### Scenario: Logical and is not an operator

- **WHEN** an immediate operand is written `1 && 0`
- **THEN** the operand fails and `Operand %d error in expression` is
  reported

### Requirement: Number formats

A number SHALL be decimal, `0x` hexadecimal, `0b` binary, or octal when it
starts with `0` and has digits `0` to `7`. The prefixes SHALL be
lower-case only. `0x` or `0b` with no digits SHALL evaluate to 0. A digit
that is not valid for the base, or an upper-case prefix, SHALL be an error.
A literal that overflows 32 bits SHALL wrap.

#### Scenario: Hexadecimal literal

- **WHEN** an immediate operand is written `0x24`
- **THEN** it evaluates to 36

#### Scenario: Octal literal

- **WHEN** an expression is `010`
- **THEN** it evaluates to `8`

#### Scenario: Invalid octal digit

- **WHEN** an expression is `08`
- **THEN** it fails and the caller reports its error

#### Scenario: Upper-case prefix

- **WHEN** an expression is `0X1f`
- **THEN** it fails and the caller reports its error

#### Scenario: Binary literal

- **WHEN** an expression is `0b101`
- **THEN** it evaluates to `5`

#### Scenario: Prefix without digits

- **WHEN** a line is `.codeword 0x`
- **THEN** the word `0x00000000` is emitted and no error is reported

### Requirement: No character or string literals

An expression SHALL have no character literal and no string literal. A
`'` or a `"` in an operand SHALL not produce a value.

#### Scenario: Character literal

- **WHEN** an immediate operand is written `'a'`
- **THEN** the operand fails and the caller reports its error

### Requirement: Symbols in expressions

A name in an expression SHALL be looked up as a label, case-sensitively.
Equates SHALL never reach the evaluator, because the preprocessor replaces
them first. Registers, opcodes and directives SHALL NOT be values, and there
SHALL be no `$` or current-location symbol.

#### Scenario: Register as a value

- **WHEN** an expression contains the bare register name `r5`
- **THEN** pass 2 reports `Not found: 'r5'`

#### Scenario: Current-location symbol

- **WHEN** an operand starts with `$`
- **THEN** it is rejected by the line parser

#### Scenario: Opcode as a value

- **WHEN** an expression is the name `nop`
- **THEN** pass 2 reports `Not found: 'nop'`

### Requirement: Register address value

`&rN`, optionally followed by `.w#` or `.b#` field suffixes, SHALL evaluate
to the byte offset of the register field in the register file. A form that
is not a valid register, such as `&r32` or `&r5.t3`, SHALL be looked up as a
label instead.

#### Scenario: Byte offset of a register

- **WHEN** a little-endian core is selected and an expression is `&r5`
- **THEN** it evaluates to `20`

#### Scenario: Byte offset of a word field

- **WHEN** a little-endian core is selected and an expression is `&r5.w1`
- **THEN** it evaluates to `21`

#### Scenario: Byte offset of a byte field

- **WHEN** a little-endian core is selected and an expression is `&r1.b2`
- **THEN** it evaluates to `6`

#### Scenario: Register number out of range

- **WHEN** an expression is `&r32`
- **THEN** pass 2 reports `Not found: '&r32'`

### Requirement: Expressions are evaluated in both passes

An expression SHALL be evaluated in pass 1 and again in pass 2. In pass 1 an
unknown label and a division or modulo by zero SHALL evaluate to 0 without
any diagnostic. In pass 2 they SHALL report `Not found: '%s'`,
`Divide by zero` or `Mod by zero`, and the expression SHALL fail.

#### Scenario: Unknown label

- **WHEN** a line is `.codeword NOPE` and no label `NOPE` exists
- **THEN** pass 1 reports nothing and pass 2 reports `Not found: 'NOPE'`
  followed by `Error in processing .codeword value`

#### Scenario: Division by zero

- **WHEN** an expression is `1/0`
- **THEN** pass 1 yields `0` silently and pass 2 reports `Divide by zero`
  followed by the caller's error

#### Scenario: Modulo by zero

- **WHEN** an expression is `1%0`
- **THEN** pass 1 yields `0` silently and pass 2 reports `Mod by zero`
  followed by the caller's error

### Requirement: Diagnostic order inside an expression

An expression SHALL be scanned completely before it is reduced: every value
is resolved, and every `Not found` error emitted, left to right, before any
operator is applied. A `Not found` error SHALL end the scan, so nothing
after the unknown name is examined in pass 2.

#### Scenario: Unknown name before a division

- **WHEN** the expression `1/0 + nosuch1` is evaluated in pass 2
- **THEN** only `Not found: 'nosuch1'` is reported and never
  `Divide by zero`

#### Scenario: Unknown name before a bad operator

- **WHEN** the expression `nosuch1 $` is evaluated
- **THEN** pass 2 reports only `Not found: 'nosuch1'`, and pass 1 reports
  only the caller's error

### Requirement: Malformed expressions

An unbalanced expression, a bad number, an unterminated `(` or a bad
operator SHALL fail without any message from the evaluator. The caller
SHALL report its own error: `Operand %d error in expression`,
`Error in processing .origin value`,
`Error in processing .entrypoint value` or
`Error in processing .codeword value`.

#### Scenario: Dangling operator

- **WHEN** a line is `ADD r1, r2, 1+`
- **THEN** the only diagnostic is `Operand 3 error in expression`

#### Scenario: Unbalanced operators

- **WHEN** an expression is `5 * / 3`
- **THEN** it fails and only the caller's error is reported

### Requirement: Expression term limit

At most 32 values SHALL be allowed in one expression level. A 33rd SHALL
report the error `Max term count exceeded` in both passes.

#### Scenario: Thirty-three values

- **WHEN** `.codeword` is given an expression of 33 values joined by `+`
- **THEN** `Max term count exceeded` is reported

#### Scenario: Thirty-two values

- **WHEN** `.codeword` is given an expression of 32 values joined by `+`
- **THEN** it is accepted

### Requirement: Parenthesised sub-expressions

A parenthesised sub-expression SHALL be evaluated as an expression of its
own, and diagnostics raised inside it SHALL carry no `file:line` prefix.

#### Scenario: Division by zero inside parentheses

- **WHEN** an expression is `(1/0) + 1` and pass 2 runs
- **THEN** `Error: Divide by zero` is printed with no location, followed by
  the caller's located error

### Requirement: Macro directives

Exactly three macro directives SHALL exist: `.macro NAME` begins a
definition, `.mparam` declares a parameter inside the body and `.endm` ends
the definition. `.macro` SHALL take exactly one operand, else
`Expected 1 operand`. No other macro directive SHALL exist: there is no
`\@`, no `.mexit`, no `.rept` and no argument-count symbol.

#### Scenario: Macro without a name

- **WHEN** a line is `.macro` alone
- **THEN** the error `Expected 1 operand` is reported

#### Scenario: Parameter command outside a macro

- **WHEN** a line `.MPARAM a` appears outside a macro body
- **THEN** the error `.MPARAM can not be used outside of macro` is
  reported, with the word as typed

#### Scenario: End command outside a macro

- **WHEN** a line `.Endm` appears outside a macro body
- **THEN** the error `.Endm can not be used outside of macro` is reported

### Requirement: Macro definition

`.macro` SHALL be illegal with `-V0`, reporting
`.macro illegal with specified core version`. The macro name SHALL be
case-sensitive, at most 127 characters (`Macro name too long`) and SHALL
pass the shared name check. The body SHALL be read line by line until
`.endm`; reaching the end of the file first SHALL report
`Missing .endm on macro`.

#### Scenario: Macro on V0

- **WHEN** `.macro M` is assembled with `-V0`
- **THEN** the error `.macro illegal with specified core version` is
  reported

#### Scenario: Missing end command

- **WHEN** a file ends inside a macro body
- **THEN** `Missing .endm on macro` is reported

#### Scenario: Macro named after a reserved word

- **WHEN** a line is `.macro add`
- **THEN** the error `Illegal use of reserved word 'add'` is reported

### Requirement: Nested macro definitions

A `.macro` line inside a macro body SHALL report
`Macro definitions may not be nested` and SHALL be skipped, so the inner
body's lines land in the outer macro and the inner `.endm` closes the outer
macro.

#### Scenario: Macro inside a macro

- **WHEN** macro `B` is defined inside the body of macro `A`
- **THEN** `Macro definitions may not be nested` is reported on the inner
  `.macro` line, the lines of `B` become lines of `A`, and the outer
  `.endm` reports `.endm can not be used outside of macro`

### Requirement: Macro body storage

Each body line SHALL be stored as the text the preprocessor produced:
comments removed, equates expanded, continuations joined, leading and
trailing whitespace removed. Lines that are blank or hold only a comment
SHALL NOT be stored. A body line SHALL be at most 255 characters.

#### Scenario: Body line is trimmed

- **WHEN** a body line is written `  BADOP R1`
- **THEN** it is stored as `BADOP R1`

#### Scenario: Body line too long

- **WHEN** a body line is longer than 255 characters
- **THEN** `Line too long` is reported and the line is not stored

### Requirement: Macro body limits

A macro SHALL store at most 128 body lines and at most 32 labels. A 129th
line SHALL report `Macro line count exceeded`; a 33rd label SHALL report
`Macro contains too many labels` and be dropped, while the rest of its line
is still processed.

#### Scenario: Too many body lines

- **WHEN** a macro body has 129 stored lines
- **THEN** `Macro line count exceeded` is reported on the 129th

#### Scenario: Too many labels

- **WHEN** a macro body defines 33 labels
- **THEN** `Macro contains too many labels` is reported for the 33rd

### Requirement: Hash commands inside a macro body

While a macro body is read, `#` commands SHALL be executed normally, once,
at definition time: they SHALL NOT be repeated when the macro is invoked.

#### Scenario: Define inside a body

- **WHEN** a macro body contains `#define X 1` and the macro is invoked
  twice
- **THEN** the equate `X` is defined once, when the definition is read

#### Scenario: Error inside a body

- **WHEN** a macro body contains `#error x`
- **THEN** the error is reported once, on the `#error` line

### Requirement: Dot commands inside a macro body

Inside a macro body every dot command other than `.mparam`, `.macro` and
`.endm` SHALL be silently discarded: it SHALL have no effect and produce no
diagnostic, neither when the definition is read nor when the macro is
invoked.

#### Scenario: Origin inside a body

- **WHEN** a macro body contains `.origin 0`
- **THEN** no error is reported and the origin is not changed

#### Scenario: Code word inside a body

- **WHEN** a macro body contains `.codeword 5`
- **THEN** no word is emitted, at definition time or at invocation

### Requirement: Macro parameters

Parameters SHALL be declared only by `.mparam`, as comma-separated operands
of the form `name` or `name=default`, with spaces and tabs allowed around
`=`. A default SHALL consist only of letters, digits, `_` and `.`.
`.mparam` without operands SHALL report
`Expected at least 1 parameter on .mparam`.

#### Scenario: Parameter command without operands

- **WHEN** a line `.mparam` appears inside a macro body
- **THEN** the error `Expected at least 1 parameter on .mparam` is reported

#### Scenario: Default value

- **WHEN** a macro is declared with `.mparam a, b=5` and invoked with one
  argument
- **THEN** `b` expands to `5` in the body

#### Scenario: Bad default value

- **WHEN** an operand is `a=1=2`
- **THEN** `Syntax error in macro argument 'a=1=2' around character 4` is
  reported

#### Scenario: Empty name or default

- **WHEN** a `.mparam` operand has an empty name, such as `=5`, or an empty
  default, such as `a=`
- **THEN** `Syntax error in macro argument '%s' around character %d` is
  reported for that operand

### Requirement: Macro parameter limits

A macro SHALL have at most 16 parameters; a 17th SHALL report
`Too many macro arguments`. Duplicate and out-of-order parameter names and
per-operand recovery keep the oracle's rules and messages. The 16 cap is
raised for the TI `icss_*.inc` macros (`clpru-conditional`); pasm 0.87
allowed 8.

#### Scenario: Optional parameter first

- **WHEN** a line is `.mparam a, b=5, c`
- **THEN** `Optional macro arguments must be listed last` is reported once
  and the macro keeps two parameters, one of them required

#### Scenario: Duplicate parameter name

- **WHEN** a line is `.mparam a, a`
- **THEN** `Duplicate macro argument name 'a'` is reported

#### Scenario: Too many parameters

- **WHEN** a `.mparam` line declares 17 parameters
- **THEN** `Too many macro arguments` is reported

### Requirement: Macro invocation

A macro SHALL be invoked by writing its name as the first term of a line,
after an optional label; anywhere else a macro name is an ordinary term.
The macro MUST already be defined, otherwise its name is treated as an
opcode. The arguments SHALL be the remaining comma-separated operands, with
outer blanks removed and inner text verbatim; no quote processing SHALL
happen.

#### Scenario: Invocation before definition

- **WHEN** a macro is invoked by a line that precedes its `.macro` line
- **THEN** its name is treated as an opcode and `Invalid opcode` is
  reported

#### Scenario: Dotted first argument

- **WHEN** a macro is invoked as `M .x R1`
- **THEN** it receives two arguments, `.x` and `R1`

### Requirement: Macro argument count checks

The assembler SHALL check the argument count: more arguments than
parameters SHALL report `Expected no more than %d arguments on '%s'` and
abort the invocation. Fewer arguments than parameters SHALL NOT be an
error: a parameter without a supplied argument expands to its default or,
without one, to an empty string — the TI `icss_*.inc` macros are invoked
with fewer arguments than they declare (`clpru-conditional`); pasm 0.87
reported `Expected at least %d arguments on '%s'`.

#### Scenario: Too few arguments

- **WHEN** a macro with two parameters is invoked with one argument
- **THEN** the second parameter expands to an empty string and no
  diagnostic is reported

#### Scenario: Too many arguments

- **WHEN** a macro with two parameters is invoked with three arguments
- **THEN** `Expected no more than 2 arguments on 'M'` is reported

### Requirement: Macro substitution

Substitution SHALL be lexical over the whole body line: a name equal to a
parameter name, compared case-sensitively, SHALL be replaced by the
argument text or, when the argument was not supplied, by the default. It
SHALL NOT be aware of strings or of operand syntax, and the inserted text
SHALL NOT be rescanned.

#### Scenario: Substitution ignores syntax

- **WHEN** the body line `ADD R1.b, b, "b"` is expanded with `b=R7`
- **THEN** it becomes `ADD R1.R7, R7, "R7"`

#### Scenario: Name after a digit

- **WHEN** a body line contains `1b` and `b` is a parameter
- **THEN** it expands to `1` followed by the argument

#### Scenario: Longer name is not the parameter

- **WHEN** a body line contains `b1` and the parameter is `b`
- **THEN** `b1` is left unchanged

#### Scenario: Case-sensitive parameter

- **WHEN** a body line contains `B` and the parameter is `b`
- **THEN** `B` is left unchanged

### Requirement: Macro labels

A label defined with `name:` on a body line SHALL be local to each
invocation: every use of that name in the body SHALL expand to
`_<label>_<macroId>_<expandCount>_`, where `macroId` is the macro's position
among the definitions of the pass and `expandCount` counts its invocations.
A name never defined with `:` in the body SHALL NOT be renamed.

#### Scenario: Two invocations

- **WHEN** the first macro defined in a source declares `_loop:` and is
  invoked twice
- **THEN** the two invocations define `_loop_0_1_` and `_loop_0_2_`

#### Scenario: Label-only body line

- **WHEN** a body line is `x:`
- **THEN** it expands to `_x_<id>_<n>_:` with the macro's id and invocation
  count

#### Scenario: Operand name without a label

- **WHEN** a body line uses `next` as an operand and no body line defines
  `next:`
- **THEN** `next` is left unchanged and refers to the enclosing scope

### Requirement: Macro recursion is forbidden

A macro SHALL NOT invoke itself, directly or through other macros. Such an
invocation SHALL report `Illegal recursive use of macro '%s'` and SHALL be
refused. A macro MAY invoke a different, already defined macro, with no
depth limit.

#### Scenario: Direct recursion

- **WHEN** the body of macro `A` contains a line `A`
- **THEN** `Illegal recursive use of macro 'A'` is reported at the
  invocation line

#### Scenario: Indirect recursion

- **WHEN** macro `A` invokes `B` and the body of `B` contains a line `A`
- **THEN** `Illegal recursive use of macro 'A'` is reported

#### Scenario: Calling another macro

- **WHEN** macro `A` invokes the already defined macro `B`
- **THEN** `B` is expanded in place

### Requirement: Macro expansion limits

A name of 128 bytes in a body line SHALL report
`Term too long in macro assembly text`. An expanded line that reaches 255
characters SHALL report `Macro expansion too long`.

#### Scenario: Expansion too long

- **WHEN** substituting the arguments makes a body line 255 characters long
- **THEN** `Macro expansion too long` is reported and the line is not
  assembled

### Requirement: Diagnostic attribution for macro expansion

An expanded line SHALL be processed as if written at the invocation site,
so every error it raises SHALL be reported at the invocation `file:line`.
When an expanded line fails, the invocation SHALL stop without expanding
the remaining body lines, and one further error SHALL be added:
`(While expanding line %d in macro '%s': ``%s'')`, naming the body line
number and the expanded text.

#### Scenario: Failing body line

- **WHEN** macro `FOO` defined at line 1 holds `BADOP R1` on line 5 and is
  invoked on line 12
- **THEN** `p1.p:12: Error: Invalid opcode` is followed by
  `p1.p:12: Error: (While expanding line 5 in macro 'FOO': ``BADOP R1'')`

#### Scenario: Nested macros

- **WHEN** at line 12 macro `A` invokes macro `B` and a line of `B` fails
- **THEN** `(While expanding line 2 in macro 'B': ``NOP'')` is followed by
  `(While expanding line 5 in macro 'A': ``B'')`, both at `p2.p:12`,
  innermost first

#### Scenario: Macro defined in another file

- **WHEN** the failing macro is defined in a file other than the invoking
  one
- **THEN** only the `(While expanding …)` error carries the defining
  `file:line`; all other errors carry the invocation site

### Requirement: Macro state between passes

The macro table SHALL be rebuilt in every pass. Macro identifiers SHALL be
assigned in definition order and SHALL be the same in both passes, so the
renamed labels of an expansion agree between passes.

#### Scenario: Same labels in both passes

- **WHEN** a macro is invoked twice in a source
- **THEN** pass 2 assigns the same identifiers as pass 1 and the labels of
  both expansions have the same names in both passes

### Requirement: Struct templates

`.struct NAME` SHALL begin a struct template and `.ends` SHALL end it.
Between them `.u32 NAME`, `.u16 NAME` and `.u8 NAME` SHALL add elements of
4, 2 and 1 bytes. Each element's offset SHALL be the running sum of the
sizes before it. A template is a name-substitution scheme only: there SHALL
be no alignment, no padding, no nesting, no arrays, no unions and no bit
fields.

#### Scenario: Packed offsets

- **WHEN** a template declares `.u8 a` and then `.u16 b`
- **THEN** `b` has offset 1 and the template is 3 bytes

#### Scenario: Struct inside a struct

- **WHEN** a `.struct` line appears inside a template
- **THEN** `Structure can not be nested` is reported and the outer template
  stays open

### Requirement: Struct definition diagnostics

`.struct` SHALL be illegal with `-V0`. `.ends` with nothing open SHALL report
`Structure .struct/.ends mismatch`; `.ends` on an empty template SHALL
report `Structure must have at least 1 element` and keep the template
registered with size 0. An element outside a template SHALL report
`Can not add element - missing .struct`.

#### Scenario: Struct on V0

- **WHEN** `.struct S` is assembled with `-V0`
- **THEN** `.struct illegal with specified core version` is reported

#### Scenario: End without struct

- **WHEN** a line `.ends` appears with no open template
- **THEN** `Structure .struct/.ends mismatch` is reported

#### Scenario: Empty template

- **WHEN** `.struct S` is followed directly by `.ends`
- **THEN** `Structure must have at least 1 element` is reported and `S`
  remains registered with size 0

#### Scenario: Element without struct

- **WHEN** a line `.u32 x` appears with no open template
- **THEN** `Can not add element - missing .struct` is reported

### Requirement: Struct element rules

An element name that is a reserved word, such as `b0`, `c1` or `r5`, SHALL
report `Illegal use of reserved word '%s'` and the element SHALL be skipped
without failing the line. The 65th element SHALL report
`Max element count (64) exceeded`. A repeated element name SHALL report
`Duplicate element name`.

#### Scenario: Reserved element name

- **WHEN** a template declares `.u32 b0`
- **THEN** `Illegal use of reserved word 'b0'` is reported and the element
  is not added

#### Scenario: Duplicate element name

- **WHEN** a template declares `.u32 a` twice
- **THEN** `Duplicate element name` is reported

#### Scenario: Too many elements

- **WHEN** a template declares 65 elements
- **THEN** `Max element count (64) exceeded` is reported for the 65th

### Requirement: Struct assignment

`.assign TEMPLATE, Rstart, Rend, INSTANCE` SHALL bind a template to the
registers from `Rstart` to `Rend` under the instance name `INSTANCE`, in
the current scope. `Rend` written as `*` SHALL skip the range check.

#### Scenario: Assignment in line

- **WHEN** a line is `.assign T, r5, r6, h` and `T` is 8 bytes
- **THEN** the instance `h` is bound to `r5` and `r6`

### Requirement: Struct assignment diagnostics

Before binding, `.assign` SHALL report the first failing check: inside a
template `Cannot assign while defining a structure`; with no open scope
`Cannot assign outside of a scope`; a `Rstart` or `Rend` that is not a
register, with the operand parser's own error; unknown template
`Structure '%s' not defined`.

#### Scenario: Unknown template

- **WHEN** `.assign` names a template that was never defined
- **THEN** `Structure 'NAME' not defined` is reported

#### Scenario: Assignment outside a scope

- **WHEN** `.assign` follows `.leave _ROOT_`
- **THEN** `Cannot assign outside of a scope` is reported

### Requirement: Struct assignment range and alignment

When `Rend` is not `*`, the range SHALL end exactly at `Rend`; otherwise
`Range error, parameter 3 should be '%s'` SHALL be reported, naming the last
register or field that holds struct data. An element that crosses a register
boundary SHALL report `Register alignment error on element %d`, numbered
from 1.

#### Scenario: Range error

- **WHEN** a 64-byte template is assigned from `r0` to `r16`
- **THEN** `Range error, parameter 3 should be 'R15'` is reported

#### Scenario: Alignment error

- **WHEN** a 4-byte element is assigned to start at `r1.b1`
- **THEN** `Register alignment error on element 1` is reported

### Requirement: Struct term rewriting

Before a line is parsed as an instruction, every term of it, the command
word included, SHALL be rewritten textually, except on a macro invocation
line. `INSTANCE` SHALL become its base register and `INSTANCE.ELEM` the
register and field that address the element. A following `.b#` or `.w#`
suffix SHALL be kept for the operand parser. A template name used as an
operand SHALL NOT be rewritten.

#### Scenario: Element rewritten to a register field

- **WHEN** the instance `h` is bound at `r5` and a line is
  `ldi h.f1.b0, 11`
- **THEN** the line is listed as `ldi R6.b3.b0, 11` and encodes like the
  hand-written register

#### Scenario: Address of an element

- **WHEN** a line is `.codeword &h.len+1` and `len` is the first element
  of `h` at `r5`
- **THEN** the term becomes `&R5+1` and evaluates to `21`

#### Scenario: Unknown element

- **WHEN** a term is `h.nope` and `h` has no element `nope`
- **THEN** the term is left unchanged and
  `Operand 1 'h.nope' invalid register or register mode` is reported

### Requirement: SIZE and OFFSET

`SIZE(X)` and `OFFSET(X)`, in upper case, SHALL be rewritten to a decimal
number surrounded by spaces, so they compose with other operators. `X`
SHALL name an assignment or a template, optionally with `.ELEM` and a
`.B#` or `.W#` suffix. `SIZE` SHALL yield the size of `X`, of the element
or of the field; `OFFSET` SHALL yield 0 for `X` itself and the offset of
the element or field otherwise.

#### Scenario: Template size and offset

- **WHEN** `HDR` is `{u32 len; u16 flag; u8 f0; u8 f1}`
- **THEN** `SIZE(HDR)` is 8, `OFFSET(HDR)` is 0, `SIZE(HDR.flag)` is 2 and
  `OFFSET(HDR.flag)` is 4

#### Scenario: Instance size and offset

- **WHEN** `h` is an instance of `HDR` assigned at `r5`
- **THEN** `SIZE(h)` is 8 and `OFFSET(h.flag.b1)` is 5

#### Scenario: Composition with operators

- **WHEN** expressions are `SIZE(HDR)+1` and `2+SIZE(HDR)*3`
- **THEN** they evaluate to 9 and 26

#### Scenario: Lower case is not rewritten

- **WHEN** a term is `size(x)`
- **THEN** it is an ordinary name and is not rewritten

### Requirement: SIZE and OFFSET diagnostics

A malformed `SIZE` or `OFFSET` term SHALL fail its line. A missing `(` SHALL
report `Missing '(' on SIZE/OFFSET`, an empty name
`Malformed SIZE/OFFSET operand`, a missing `)` `Missing ')' on SIZE/OFFSET`
and an unknown name `Illegal SIZE/OFFSET operand '%s'`. The caller SHALL
then add `Error in struct parsing parameter %d` with the 0-based term
index.

#### Scenario: Unknown element in SIZE

- **WHEN** a line is `.codeword SIZE(HDR.x)`
- **THEN** three errors are reported: `Operand 1 'HDR.x' invalid register or
register mode`, `Illegal SIZE/OFFSET operand 'HDR.x'` and `Error in struct
parsing parameter 1`

#### Scenario: Empty name

- **WHEN** a term is `SIZE()`
- **THEN** `Malformed SIZE/OFFSET operand` is reported

#### Scenario: Missing parenthesis

- **WHEN** a term is `SIZE HDR`
- **THEN** `Missing '(' on SIZE/OFFSET` is reported

### Requirement: SIZE and OFFSET on registers

`SIZE` and `OFFSET` SHALL also accept a register name and yield the size of
its field: 4 for a whole register, 2 for a `.w#` field and 1 for a `.b#`
field. This SHALL ignore which of the two commands was written.

#### Scenario: Sizes of register fields

- **WHEN** terms are `SIZE(r9)`, `SIZE(r9.w1)` and `SIZE(r9.b2)`
- **THEN** they evaluate to 4, 2 and 1

#### Scenario: Offset ignores its command

- **WHEN** a term is `OFFSET(r9)`
- **THEN** it evaluates to 4

### Requirement: Scopes

Assembly SHALL start inside an open scope named `_ROOT_`. `.enter NAME`
SHALL create a scope and make it current. `.leave NAME` SHALL close a scope
that exists and is open. `.using NAME` SHALL make a scope that exists and
is closed current again. An assignment SHALL be visible from every scope
open at the point of use and invisible while its own scope is closed.

#### Scenario: Assignment hidden in a closed scope

- **WHEN** an assignment is made in scope `S`, `S` is left, and the
  instance is used
- **THEN** the term is not rewritten

#### Scenario: Assignment visible again

- **WHEN** the closed scope `S` is re-entered with `.using S`
- **THEN** the instance is rewritten as before

#### Scenario: Re-entering an existing scope

- **WHEN** a line `.enter S` follows an earlier `.enter S`
- **THEN** `'S' is already a structure or scope` is reported

### Requirement: Scope diagnostics

`.enter` SHALL be illegal with `-V0`. `.leave` on a scope that does not
exist SHALL report `Scope name undefined`, on a closed scope
`Scope is not open`. `.using` on a scope that does not exist SHALL report
`Scope name undefined`, on an open scope `Scope is already open`.

#### Scenario: Leave an unknown scope

- **WHEN** a line is `.leave nosuch`
- **THEN** `Scope name undefined` is reported

#### Scenario: Leave a closed scope

- **WHEN** `.leave S` follows an earlier `.leave S`
- **THEN** `Scope is not open` is reported

#### Scenario: Use an open scope

- **WHEN** a line `.using S` appears while `S` is open
- **THEN** `Scope is already open` is reported

#### Scenario: Enter on V0

- **WHEN** `.enter S` is assembled with `-V0`
- **THEN** `.enter illegal with specified core version` is reported

### Requirement: Struct state between passes

All templates, assignments and scopes SHALL be rebuilt in every pass. A
template or an assignment MUST be defined before it is used; there SHALL be
no forward reference to either.

#### Scenario: Instance used before its assignment

- **WHEN** a line uses an instance name before its `.assign` line
- **THEN** the term is not rewritten and the operand is rejected

### Requirement: Dot command set

A line whose first term begins with `.` SHALL be a dot command. Exactly
twenty SHALL exist: `.main .end .proc .ret .origin .entrypoint .struct
.ends .u32 .u16 .u8 .assign .setcallreg .enter .leave .using .macro
.mparam .endm .codeword`. Their names SHALL be matched case-insensitively,
ASCII only. Any other dotted word SHALL report the error
`Unrecognized dot command` and the line SHALL fail.

#### Scenario: Unrecognized dot command

- **WHEN** the source contains `.createtag START`
- **THEN** the diagnostic is `<file>:<line>: Error: Unrecognized dot
command` and the assembly fails with a non-zero exit code

#### Scenario: Abbreviated command

- **WHEN** the source contains `.orig 0`
- **THEN** the diagnostic is `Unrecognized dot command`

#### Scenario: Lone dot

- **WHEN** a line is `.`
- **THEN** the diagnostic is `Unrecognized dot command`

### Requirement: Dot command operand counts

The operand count SHALL be checked before anything else. `.main .proc
.origin .entrypoint .struct .u32 .u16 .u8 .setcallreg .enter .leave .using
.macro .codeword` SHALL take exactly one operand, else
`Expected 1 operand`; `.end .ret .ends` SHALL take none, else
`Expected no operands`; `.assign` SHALL take exactly four, else
`Expected 4 operands`.

#### Scenario: Missing operand

- **WHEN** a line is `.struct` alone
- **THEN** the error `Expected 1 operand` is reported

#### Scenario: Operand on a no-operand command

- **WHEN** a line is `.end x`
- **THEN** the error `Expected no operands` is reported

#### Scenario: Too few assignment operands

- **WHEN** a line is `.assign a, r1`
- **THEN** the error `Expected 4 operands` is reported

### Requirement: Main command

`.main NAME` SHALL be a compatibility command with no effect. The operand,
without an optional leading `"`, SHALL be compared case-insensitively with
the base name of the file being read and SHALL be a prefix of it ending at
the extension. On a mismatch the warning
`.main name '%s' doesn't match '%s'` SHALL be reported.

#### Scenario: Matching names

- **WHEN** the file `foo.p` contains `.main foo`, `.main foo.p`,
  `.main "foo.p"` or `.main FOO`
- **THEN** no diagnostic is reported

#### Scenario: Mismatching name

- **WHEN** the file `c2.p` contains `.main c1`
- **THEN** `c2.p:1: Warning: .main name 'c1' doesn't match 'c2.p'` is
  reported

#### Scenario: Name runs past the extension

- **WHEN** the file `foo.p` contains `.main foo.c`
- **THEN** the warning `.main name 'foo.c' doesn't match 'foo.p'` is
  reported

### Requirement: Main command quote errors

Text after the closing `"` of a `.main` operand SHALL report the error
`Trailing characters on name`. An operand whose `"` is never closed SHALL
report `Unbalanced quotes on name`.

#### Scenario: Trailing characters

- **WHEN** a line is `.main "foo.p" x`
- **THEN** the error `Trailing characters on name` is reported

#### Scenario: Unbalanced quotes

- **WHEN** a line is `.main "foo.p`
- **THEN** the error `Unbalanced quotes on name` is reported

### Requirement: End command

`.end` SHALL take no operand and SHALL do nothing: no state SHALL change and
no diagnostic SHALL be produced.

#### Scenario: Code after end

- **WHEN** a source contains `.end` followed by instructions
- **THEN** those instructions are assembled as usual

### Requirement: Proc command

`.proc NAME` SHALL behave exactly as if the line `.NAME:` had been written
in its place: a label named `.NAME` SHALL be defined at the current offset.
The name SHALL NOT be validated by `.proc` itself.

#### Scenario: Label and proc on one line

- **WHEN** a line is `mylabel: .proc x`
- **THEN** two labels, `mylabel` and `.x`, are defined with the same offset

#### Scenario: Name the parser rejects

- **WHEN** a line is `.proc a#b`
- **THEN** `Syntax error in Cmd/Opcode` is reported on that line

### Requirement: Ret command

`.ret` SHALL take no operand and SHALL behave exactly as if the line
`jmp     r30.w0`, with five spaces, had been written in its place. It SHALL
be rejected after `.setcallreg` and on `-V2` and `-V3`; it SHALL be legal
on `-V0`.

#### Scenario: Ret expands to a jump

- **WHEN** `.ret` is assembled at word 8
- **THEN** the listing shows `jmp      r30.w0` and the word is
  `0x209e0000`

#### Scenario: Ret on a newer core

- **WHEN** `.ret` is assembled with `-V3`
- **THEN** the error `.ret illegal with specified core version, use ret` is
  reported

#### Scenario: Ret after setcallreg

- **WHEN** `.ret` follows a `.setcallreg`
- **THEN** the error `.ret incompatible with .setcallreg, use ret` is
  reported

### Requirement: Origin command

`.origin EXPR` SHALL set the code origin to the value of `EXPR`. It SHALL be
illegal with `-V0`. A value below the current offset SHALL report
`.origin value is less than current offset`. An origin set after code or a
label has fixed the previous one SHALL report the warning
`Resetting .origin value after use`. If no entry point is set yet, the new
origin SHALL also become the entry point.

#### Scenario: Origin at zero

- **WHEN** a one-word program begins with `.origin 0`
- **THEN** the image has one word and the entry point is 0

#### Scenario: Origin after code

- **WHEN** `.origin 9` follows one word assembled at the default origin 8
- **THEN** the warning `Resetting .origin value after use` is reported

#### Scenario: Origin moved backwards

- **WHEN** `.origin 8` follows one word assembled at the default origin 8
- **THEN** the error `.origin value is less than current offset` is
  reported

#### Scenario: Origin on V0

- **WHEN** `.origin 0` is assembled with `-V0`
- **THEN** `.origin illegal with specified core version` is reported

### Requirement: Entrypoint command

`.entrypoint EXPR` SHALL set the entry point to the value of `EXPR` without
changing the code origin. It SHALL be illegal with `-V0`, and a second
`.entrypoint` in the same pass SHALL report
`Multiple .entrypoint declarations`. It SHALL be accepted after code has
been generated, and a later `.origin` SHALL NOT override it.

#### Scenario: Entrypoint after code

- **WHEN** `.entrypoint 8` follows an instruction
- **THEN** the entry point is 8 and no error is reported

#### Scenario: Origin does not override the entry point

- **WHEN** `.origin 16` follows `.entrypoint 8`
- **THEN** the entry point stays 8

#### Scenario: Second entrypoint

- **WHEN** two `.entrypoint` lines appear in one source
- **THEN** `Multiple .entrypoint declarations` is reported on the second

### Requirement: Setcallreg command

`.setcallreg REG.FIELD` SHALL take a `.w0`, `.w1` or `.w2` field of a
register `r0` to `r30`, which `CALL` and `RET` SHALL then use. A register
the operand parser rejects SHALL report its own error; any other field
SHALL report `Register field must be r0 to r30 and 16 bits wide`. It SHALL be illegal
with `-V0`, a second use SHALL report `.setcallreg redefinition`, and a
use after code or a label has fixed the origin
`Can not use .setcallreg after code generation`.

#### Scenario: Accepted field

- **WHEN** a line is `.setcallreg r0.w2`
- **THEN** it is accepted

#### Scenario: Rejected operands

- **WHEN** a line is `.setcallreg r30`, `.setcallreg r30.b0` or
  `.setcallreg r31.w0`
- **THEN** `Register field must be r0 to r30 and 16 bits wide` is reported

#### Scenario: Label counts as generated code

- **WHEN** a label on a preceding line is followed by `.setcallreg r0.w0`
- **THEN** `Can not use .setcallreg after code generation` is reported

### Requirement: Codeword command

`.codeword EXPR` SHALL emit the value of `EXPR` as one 32-bit word at the
current offset, truncated to 32 bits. A failed expression SHALL report
`Error in processing .codeword value`. The value `0xFFFFFFFF` SHALL be
emitted as data although listings mark it as an error.

#### Scenario: Value truncated

- **WHEN** a line is `.codeword 0x100000000`
- **THEN** the emitted word is `0x00000000`

#### Scenario: Unknown label

- **WHEN** a line is `.codeword nope` and no label `nope` exists
- **THEN** `Error in processing .codeword value` is reported in pass 2

### Requirement: Order of processing within a line

The assembler SHALL first process a label, then rewrite struct terms unless
the first term names a macro, then dispatch the dot command, the macro
invocation or the opcode. `.proc` and `.ret` SHALL return a replacement line
that is parsed again as a new source line under the same `file:line`.

#### Scenario: Command word is rewritten too

- **WHEN** an assignment named `end` with base register `r2` exists and a
  line is `.end`
- **THEN** the command word becomes `.R2` and the line reports
  `Unrecognized dot command`

#### Scenario: Replacement line keeps its location

- **WHEN** `.ret` produces an error on the line it generates
- **THEN** the error is reported on the line of the `.ret`

### Requirement: Failed line stops pass 2

A failed source line SHALL be skipped in pass 1, and assembly SHALL go on
with the next line. In pass 2 a failed line SHALL stop the reading of its
file; later lines SHALL NOT be diagnosed.

#### Scenario: Error in pass 1 only

- **WHEN** a source contains one bad line among twelve
- **THEN** `Pass 1 : 1 Error(s)` is reported and the lines after the bad
  one are still read

#### Scenario: Error in pass 2

- **WHEN** a line fails only in pass 2
- **THEN** no later line of that file is diagnosed

### Requirement: TI clpru directives

The assembler SHALL accept the `clpru` declarations `.global`, `.def`, `.ref`,
`.text`, `.data`, `.sect`, `.retain`, `.retainrefs`, `.clink`, `.list`,
`.nolist` and `.bss` as declarations with no effect on the image: operands are
parsed loosely and ignored. They SHALL be case-sensitive reserved dot commands
like the pasm ones; the pasm dialect's acceptance SHALL NOT change.

#### Scenario: Declarations are accepted at file level

- **WHEN** a program contains `.global main`, `.def main`, `.ref helper`,
  `.text`, `.data`, `.sect ".text:main"`, `.retain`, `.retainrefs`, `.clink`
  and `.bss table, 64`
- **THEN** every line assembles without a diagnostic and none of them emits a
  word

#### Scenario: Empty operand list

- **WHEN** `.global` is written with no operands
- **THEN** the line assembles without a diagnostic

### Requirement: Set and asg equates

`name .set value` SHALL create the equate `name` with `value` as its
replacement text — the label of the line names the equate, not a program
label, and no word is emitted. `.asg replacement, name` SHALL create the
equate `name` with `replacement` as its replacement text. Both SHALL be
re-created every pass, participate in `CheckName` (a duplicate is an error),
and their names SHALL be usable as operands and as register names. An
assignment's target SHALL NOT substitute on its own line.

#### Scenario: A numeric set

- **WHEN** `x .set 1` is followed by `ldi r20, x`
- **THEN** the `ldi` encodes immediate 1

#### Scenario: A register set

- **WHEN** `x_register .set r20` is followed by `ldi x_register, 3`
- **THEN** the `ldi` encodes register r20

#### Scenario: An asg substitution

- **WHEN** `.asg R2, TEMP_REG` precedes `mov TEMP_REG, r3`
- **THEN** the line assembles as `mov r2, r3`

#### Scenario: A set name is expanded on later lines

- **WHEN** `x .set 1` appears twice
- **THEN** the second line reads `1 .set 1` (the equate expands before
  parsing, exactly as `#define` does) and reports `Syntax error in
Cmd/Opcode`; the run exits 1

#### Scenario: The asg target does not substitute on its line

- **WHEN** `.asg "R2", TEMP_REG` follows an earlier `.asg R1, TEMP_REG`
- **THEN** the second line defines `TEMP_REG` as `"R2"` (the target name stays
  verbatim instead of expanding to the old target)

### Requirement: Word data emission

`.word v1[, v2 …]` SHALL emit one word per operand at consecutive addresses,
each `v` evaluated by the full expression evaluator with the oracle's pass
semantics (pass 1 unknown labels read 0). A label on the same line SHALL bind
to the first emitted word.

#### Scenario: Two literal words

- **WHEN** `.word 1, 0xFF` follows `.origin 0`
- **THEN** the image contains words 1 and 255 at addresses 0 and 1

#### Scenario: Word with a label

- **WHEN** `tbl: .word 5, 6` is assembled
- **THEN** the label `tbl` resolves to the address of the word 5

### Requirement: ldi32 pseudo-instruction

`ldi32 rX, imm` SHALL assemble as one `LDI rX, imm` when `imm` fits 16 bits,
and as two words — `LDI rX.w2, imm[31:16]` first, then `LDI rX.w0,
imm[15:0]` — when it does not, mirroring the clpru pseudo-instruction.

#### Scenario: Small immediate

- **WHEN** `ldi32 r5, 1234` is assembled
- **THEN** exactly one word is emitted, encoding `ldi r5, 1234`

#### Scenario: Wide immediate

- **WHEN** `ldi32 r5, 0x00123456` is assembled
- **THEN** two words are emitted, loading the upper half first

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

### Requirement: Include directive

`.include "file"` / `.include <file>` SHALL include the named file at the
point of the directive, with the resolution rules of `#include`: quoted forms
resolve against the including file's directory first and never through the
`-I` search; angle forms resolve through the `-I` search. The included file is
processed in full (directives, equates, macros, conditionals) at the point of
inclusion; failures inside it are reported against its own basename.

#### Scenario: Include resolves quoted against the including directory

- **WHEN** `dir/main.asm` contains `.include "defs.inc"` and `dir/defs.inc`
  exists
- **THEN** the included file's lines are assembled at the point of the
  directive

#### Scenario: Include failure is fatal against the included basename

- **WHEN** a program contains `.include "gone.inc"` and the file does not
  exist
- **THEN** the run reports a fatal error naming the resolved path, prints
  `Aborting...` and exits 1

### Requirement: Conditional assembly

`.if expr`, `.elseif expr`, `.else` and `.endif` SHALL control assembly
conditionally, with a nesting stack independent of the `#ifdef` one; `expr`
is evaluated by the full expression evaluator over the current equates, and a
non-zero result enables the block. Lines inside a false block except the
directives of this family SHALL be skipped without creating anything. In the
clpru dialect `expr` SHALL additionally accept the clpru expression tier and
run its operand to end of line.

#### Scenario: The clpru expression tier

- **WHEN** a `.if` compares with the comparison tier (`=`, `==`, `!=`, `<`,
  `<=`, `>`, `>=`), combines with the logical `&&`/`||` (non-zero operands are
  true, the result is 1 or 0) and a leading logical `!`, and calls
  `$defined("N")` / `$isdefed`, `$symcmp(a, b)` and `$symlen(x)`
- **THEN** every form evaluates; function arguments may contain commas
  because the expression runs to end of line

#### Scenario: A defined guard includes once

- **WHEN** a program wraps its body in
  `.if !$defined("G")` … `.endif` and defines `G` with `.set` right before the
  `.if`
- **THEN** the block assembles exactly once and a second inclusion with the
  same guard is skipped

#### Scenario: Macro parameter comparison

- **WHEN** a macro body contains `.if sections > 0 … .endif` and the macro is
  invoked with `sections` = 3
- **THEN** the block assembles (the parameter substitutes to 3)

#### Scenario: Else picks the other branch

- **WHEN** `.if 0` … `.else` … `.endif` guards a `.word 7`
- **THEN** `.word 7` assembles (the `.else` branch is taken)

#### Scenario: Elseif re-tests only when no branch was taken

- **WHEN** `.if 0` … `.elseif 1` … `.endif` guards a `.word 7`, and a second
  program guards it with `.elseif 0`
- **THEN** the first assembles the word, the second does not (`.elseif` skips
  a level whose `.if` already failed)

#### Scenario: Nesting

- **WHEN** `.if 1` contains `.if 0 … .endif` and then a `.word 9`
- **THEN** only `.word 9` assembles

#### Scenario: Defined predicate and logical not

- **WHEN** `.if !$defined("G")` guards a block and `.set` defines `G` inside
  it
- **THEN** the block assembles once; a second inclusion with the same guard is
  skipped because `$defined("G")` now evaluates to 1

#### Scenario: Logical and and or

- **WHEN** `.if 1 = 1 && 2 = 2` guards a word and `.if 1 = 2 || 1 = 1` guards
  another
- **THEN** both blocks assemble

#### Scenario: Logical precedence follows the comparisons

- **WHEN** `.if 1 = 2 || 2 = 2 && 3 = 3` guards a word
- **THEN** the block assembles — the `&&` binds before the `||`

#### Scenario: String comparison function

- **WHEN** `.if $symcmp("a", "a") = 0` guards a word
- **THEN** the block assembles

#### Scenario: String length function

- **WHEN** `.if $symlen("ab") = 2` guards a word
- **THEN** the block assembles

### Requirement: Macro directive orientation

`name .macro p1[, p2 …]` SHALL open a macro named `name` with the listed
parameters, equivalent to a pasm `.macro name` whose body starts with
`.mparam p1[, p2 …]`. The macro SHALL end at `.endm` as usual and expand the
same way.

#### Scenario: clpru macro with two parameters

- **WHEN** `m_add .macro a, b` with a body using `a` and `b` is invoked as
  `m_add r10, r11`
- **THEN** the body assembles with `a` → `r10` and `b` → `r11`

### Requirement: Var and eval substitution symbols

`.var name[, name …]` SHALL declare substitution symbols with empty values:
the names join the equate table and substitute to nothing until assigned.
Collisions SHALL report per name and skip it; the remaining names still
declare. `.eval name = expression` SHALL evaluate immediately and define or
reassign `name`. A repeat `.eval` assignment SHALL overwrite in place, unlike
`.set`'s duplicate error.

#### Scenario: Var declares empty symbols

- **WHEN** `.var i` is followed by `.eval i = 5` and `ldi32 r5, i`
- **THEN** the `ldi32` encodes immediate 5

#### Scenario: Var collision reports and continues

- **WHEN** `.var x` follows `x .set 1`
- **THEN** the line reports `'x' is already an equate` and the run exits 1

#### Scenario: Eval computes immediately

- **WHEN** `.eval i = 2*3` is followed by `.if i = 6` guarding a word
- **THEN** the block assembles

#### Scenario: Eval reassigns in place

- **WHEN** `.eval i = 1` is followed by `.eval i = 2`
- **THEN** no diagnostic is reported and `i` reads 2 afterwards

#### Scenario: Eval self-reference counts

- **WHEN** `.var i`, `.eval i = 1`, `.eval i = i + 1`, `.eval i = i + 1` run
  and `.if i = 3` guards a word
- **THEN** the block assembles — the held self-reference resolves
  symbolically

#### Scenario: Eval concatenates strings

- **WHEN** `.eval s = "ab" + "c"` is followed by `.if $symlen(s) = 3` guarding
  a word
- **THEN** the block assembles

#### Scenario: Eval without an assignment is an error

- **WHEN** `.eval i 5` is assembled
- **THEN** the line reports the expected `name = expression` shape and the run
  exits 1
