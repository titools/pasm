# Design: elf-global-symbols

## Context

The `-e` writer (`src/elf.rs`) builds `.symtab` from `RunSummary.labels`: a
null symbol, the `.text` section symbol, one `LOCAL NOTYPE` symbol per label
(in creation order), and the `GLOBAL __start` at the entry point. The clpru
declarations `.global`/`.def`/`.ref` are dispatched in `src/dot.rs` and return
`DotResult::Done` — the names are not recorded anywhere.

## Goals

- The ELF binding reflects what the source declares: `.global NAME` / `.def NAME`
  turn the label's symbol `GLOBAL`, everything else stays as today.
- No new diagnostics: declarations that name unknown labels stay silent (the
  declarations are acceptance-only today and stay that way for unknown names).
- Byte-identical behavior for every input that does not combine `-e` with
  `.global`/`.def` — the golden corpus and the academy corpus are untouched.

## Decisions

1. **Record declarations in the engine, not the writer.** `dot.rs` hands the
   declared names to the engine through a new `DotRequest::DeclareGlobal`,
   which `assemble.rs` stores in a `Vec<String>` on the `Assembler` (a set
   semantically; duplicates collapse). `RunSummary` grows one field:
   `declared_global: Vec<String>`, populated at the end of pass 2. The ELF
   writer looks each label up in that list — the symbol table order stays
   label-creation order, only `info` changes.
2. **`.ref` stays acceptance-only.** An external reference has no definition,
   and the port has no relocation model; recording it would invent semantics
   the oracle never had. Documented in the delta.
3. **`sh_info` moves with the globals.** The first-global index must count the
   `GLOBAL` labels, so the local block (null, section, `LOCAL` labels) and the
   global block (`GLOBAL` labels, `__start`) are split. Labels keep their
   relative order; declared ones move into the global block in their order of
   appearance. This keeps `.symtab` well-formed for tools that trust `sh_info`.
4. **Both passes declare.** `DotRequest`s are only executed in pass 2 for most
   commands; the declaration record rides the same path, so no cross-pass
   state is needed.
5. **Library surface.** `Assembly` already exposes the warnings and paths; the
   declared-global list stays internal for now (no consumer asks for it). If a
   consumer needs it later, that is an additive, non-breaking getter.

## Non-goals

- No `STT_FUNC`/`STT_OBJECT` typing, no sizes, no `.bss` sections, no
  relocations, no `.ref` symbol records. Each of those invents behavior the
  TI oracle never had and can be a follow-up change if a consumer asks.

## Risks

- `sh_info` bookkeeping is the only fiddly part; the existing `symbols_bind_labels_and_entry`
  unit test already walks the table and extends naturally.
- Determinism is preserved because the declared set is a sorted-or-insertion-ordered
  `Vec` consulted per label — no hash iteration anywhere.
