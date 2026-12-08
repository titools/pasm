# pru-assembler/cli Delta

## MODIFIED Requirements

### Requirement: Diagnostic rendering

Diagnostics SHALL keep their streams: `Error`, `Warning` and `Fatal Error` on stderr,
`Note:` on stdout; an aborted run SHALL print `Aborting...` on stderr and stop. Rendering
never alters artifacts, the banner, the summary line, or the exit code.

Rendering SHALL be rustc-style and the only format: level and message, a `-->` line, the
source line, a caret span, notes grouped, colors only on a terminal. The caret span SHALL
be token-granular — the operand's token range, not the whole line.

#### Scenario: Located error uses the basename

- **WHEN** line 2 of `dir/prog.p` contains an unrecognized dot command and the run is
  captured through a pipe
- **THEN** stderr contains the level and message, a `-->` line naming `prog.p:2:<column>`
  of the offending token, and the source line with a caret span over that token, with no
  ANSI color escapes

#### Scenario: Located warning

- **WHEN** the only instruction of a program without `.origin` is on line 1
- **THEN** stderr contains the level, the message and a span over the instruction token on
  line 1

#### Scenario: Driver-level error

- **WHEN** the assembler is invoked as `pasm -b missing.p`
- **THEN** stderr renders a `Fatal Error` diagnostic naming `missing.p` without a snippet,
  stdout is exactly the banner, the exit code is 1 and no file is created

#### Scenario: Error cap

- **WHEN** a run reaches 25 errors
- **THEN** assembly stops, stderr contains the line `Aborting...` and the exit code is 1

#### Scenario: Colors only on a terminal

- **WHEN** the same program is assembled with stderr redirected to a file and then attached
  to a terminal
- **THEN** the redirected run contains no ANSI color escapes and the terminal run does

#### Scenario: Artifacts are untouched by rendering

- **WHEN** the same program is assembled twice with `-b -l`, once with the renderer writing
  to a pipe and once to a terminal
- **THEN** `.bin` and `.lst` are byte-identical between the two runs
