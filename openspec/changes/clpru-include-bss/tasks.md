# Tasks: clpru include and bss

Every task ends with a verification clause — that clause is the task's acceptance test;
mark the task `[x]` only once it has been seen failing and then passing. Commands run with
a timeout, always.

## 1. Directives

- [x] 1.1 `.include` joins `DOT_CMDS`; the handler parses the operand with the shared
      `parse_include_operand` and returns `DotRequest::Include`; the engine consumes it
      through `do_include`. Inside a false conditional block it is an error. …and verify:
      unit tests for the quoted/angle request construction; a UI case assembling an
      included file; a UI case for a missing include (fatal + `Aborting...`).
- [x] 1.2 `.bss` joins `DOT_CMDS`; the handler parses `name, size[, alignment]` loosely
      and emits nothing. …and verify: unit test — accepted with 1/2/3 operands, no image
      change (code offset untouched).

## 2. Docs and exit

- [ ] 2.1 README dialect section, AGENTS roadmap note, PORTING catalogue rows.
      …and verify: all relative links resolve.
- [ ] 2.2 Archive the change with `openspec archive clpru-include-bss` and update the
      links in `AGENTS.md`. …and verify: `openspec validate --specs` passes and
      `openspec list` is empty.
