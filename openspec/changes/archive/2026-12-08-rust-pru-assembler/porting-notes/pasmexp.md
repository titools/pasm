# Porting notes: pasmexp.c — expressions

Line numbers refer to upstream pasm_source/pasmexp.c (master). The C source is authoritative; these notes only index it.

## Summary

`pasmexp.c` is a self-contained "drop in" expression evaluator (file header, 51–56): it knows about
labels, the `Pass` number, `Core`, `Options & OPTION_BIGENDIAN` and `Report()`, and nothing else.
It is **not** a recursive-descent parser. It is a two-stage scheme:

1. A flat scan alternates `EXP_getValue` (248) and `EXP_getOperation` (420) over a NUL-terminated
   string, filling two parallel arrays `values[MAXTERM]` / `ops[MAXTERM]` (121–144).
2. A reduction loop repeatedly finds the **left-most lowest-numbered (highest-precedence)** operator,
   applies it, and closes the gap in both arrays (159–233).

Unary `-` / `~` and parenthesised sub-expressions are handled **inside the value scanner** by
recursion (303–359), so they bind tighter than every binary operator.

Values are C `unsigned int` (`uint`, pasm.h:61) — 32-bit, **unsigned**, wrapping arithmetic, on all
three target platforms. There is no float, no signed compare, no relational/logical operator and no
`$`/current-location symbol.

The file header says "the expression analyzer will only report errors on pass 2" (56) — that is
**false in the code**: `Divide by zero` / `Mod by zero` are pass-2 only, but `Not found`,
`Max term count exceeded` and `Exp internal error` use `REP_ERROR` unconditionally.

## Entry points

| Function                                | Lines   | Visibility            | Called by                                                                                                        |
| --------------------------------------- | ------- | --------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `Expression(ps, s, pResult, pIndex)`    | 109–240 | public (pasm.h:527)   | `pasmdot.c:258` `.origin`, `:286` `.entrypoint`, `:407` `.codeword`                                              |
|                                         |         |                       | `pasmop.c:1817` `GetImValue` (immediates, `#` already stripped), `:1972` `GetJmpOffset`, `:2018` `GetLoopOffset` |
|                                         |         |                       | itself, recursively at 346 with **`ps = 0`** for `( … )`                                                         |
| `EXP_getValue(ps, s, pIdx, pValue)`     | 248–412 | public (declared 100) | `Expression` 123; itself 306, 316                                                                                |
| `EXP_getOperation(ps, s, pIdx, pValue)` | 420–479 | public (declared 101) | `Expression` 134                                                                                                 |
| `GetRegisterOffset(src, pValue)`        | 491–584 | static                | `EXP_getValue` 287                                                                                               |

Equates (`-D`, `.define`) never reach this file: the preprocessor substitutes them textually first
(verified: `-DFoo=7` + `.codeword Foo*3` → 21). The expression only ever sees **labels**.

Return convention of `Expression`: `0` success, `-1` error. Callers do not print a message of their
own except a wrapper (`Operand %d error in expression`, `Error in processing .codeword value`, …).
`pIndex` may be NULL (never passed as NULL by callers today); it receives the string index at which
parsing stopped, also on error (128–129, 139–140).

**Input is mutated**: `EXP_getValue` writes a NUL over the matching `)` (345) and never restores it.
Callers always pass a scratch copy (`tstr[TOKEN_MAX_LEN]`, `strcpy`'d from the term).

## Value model

| Aspect            | Behavior                                                                                                                                                                                                                                                                                                          | Lines    |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| Width             | 32 bits (`unsigned int`; `uint` typedef pasm.h:61)                                                                                                                                                                                                                                                                |          |
| Signedness        | All arithmetic unsigned. `-` is `(uint)(-(int)tval)` (310); `>>` is a **logical** shift (210)                                                                                                                                                                                                                     |          |
| Overflow          | Wraps silently, no diagnostic                                                                                                                                                                                                                                                                                     | 170–220  |
| Division by zero  | `Pass==2`: `Report(REP_ERROR,"Divide by zero")`, return −1. `Pass==1`: result := 0, **no diagnostic**                                                                                                                                                                                                             | 173–182  |
| Modulo by zero    | same, `"Mod by zero"`                                                                                                                                                                                                                                                                                             | 187–196  |
| Division / modulo | Truncating, on `uint` operands; `-5/3` is unsigned: `0xfffffffb/3 = 0x55555553`, `(0-5)%3 = 2` (oracle-verified)                                                                                                                                                                                                  | 184, 198 |
| Float             | none                                                                                                                                                                                                                                                                                                              |          |
| Shift count       | C `<<`/`>>` on `uint`; count ≥ 32 or negative is UB in C. Oracle on macOS arm64: `1<<32 = 1`, `1<<33 = 2`, `1<<35 = 8`, `1>>32 = 1` (count taken mod 32). x86-64 gcc gives the same mod-32 result for 32-bit shifts. **Pin `wrapping_shl/shr(count & 31)` semantics and re-verify against a Linux x86_64 oracle** | 207, 210 |

Range checks (e.g. `ldi` 0–65535) are **not** done here; they are the caller's job (`GetImValue`).

## Lexer

There is no separate lexer; `EXP_getValue` and `EXP_getOperation` each skip `' '` and `'\t'` (9) only
(258–262, 429–433). Other whitespace never occurs because terms are trimmed by `ParseSourceLine`.

Token kinds recognised by `EXP_getValue` (in this order):

| Kind             | Syntax                                                                                                                        | Lines   | Notes                                                                                                                                                                                    |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| End of string    | `\0`                                                                                                                          | 264     | returns 0 = "no value"                                                                                                                                                                   |
| Label / name     | first char `LabelChar(c,1)` (`A-Z a-z _`), **or** `.` **or** `&`; continues while `LabelChar(c,0)` (`A-Z a-z 0-9 _`) or `.`   | 268–282 | Case-**sensitive** lookup via `LabelFind` (pasm.c:1182, `strcmp`). Not trimmed at 127 — `lblstr[128]` can overflow on a long run of label chars (but a term is ≤ 127 chars, see Limits)  |
| Register address | same scan as label; if `CheckTokenType(lblstr) & TOKENTYPE_FLG_REG_ADDR` (pasmop.c:118) then `GetRegisterOffset(lblstr+1, …)` | 285–292 | Prefix `&` (or `*&&r5`, which also has REG_ADDR set). See "Symbols in expressions"                                                                                                       |
| Unary minus      | `-` value                                                                                                                     | 303–312 | recursive `EXP_getValue` on the remainder; result `(uint)(-(int)tval)`                                                                                                                   |
| Unary not        | `~` value                                                                                                                     | 313–322 | recursive; `~tval`. Only reachable when not the first char of the term — `ParseSourceLine` rejects a term starting with `~` (`Syntax error in parameter`, oracle-verified); `(~0)` works |
| Parentheses      | `(` … matching `)`                                                                                                            | 323–359 | depth counted, NUL written at `)`, recursive `Expression(0, …)`                                                                                                                          |
| Number           | `0`–`9` start                                                                                                                 | 361–406 | see below                                                                                                                                                                                |
| anything else    |                                                                                                                               | 362–366 | `rc = -1`                                                                                                                                                                                |

Number formats (361–406):

| Form                           | Base | Lines   | Notes                                                                                                                             |
| ------------------------------ | ---- | ------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `0x` hex, digits `0-9 a-f A-F` | 16   | 372–376 | prefix is **lower-case `x` only**; `0X1f` → error (oracle). Digit scan is case-insensitive                                        |
| `0b` binary, digits `0-1`      | 2    | 377–381 | prefix **lower-case `b` only**; `0B11` → error                                                                                    |
| `0` followed by digits `0-7`   | 8    | 382–383 | `010 = 8`, `007 = 7`; `08`/`019` → `rc=-1`                                                                                        |
| `ddd`                          | 10   |         | only `0-9` accepted; a following `a-f` breaks the token (e.g. `1abc` → `1`, then `abc` is a label, then `EXP_getOperation` fails) |
| `0x` / `0b` with no digits     | —    |         | value 0, no error (oracle: `.codeword 0x` → 0)                                                                                    |
| char literal `'a'`             | —    |         | **not supported**; `'` is not a label char → `rc=-1`                                                                              |
| string literal                 | —    |         | not supported                                                                                                                     |

Overflow of a long literal wraps (`tval *= base; tval += i;` on `uint`, 403–404) with no diagnostic.
A digit ≥ base gives `rc = -1` (398–402) **after** partially consuming; the caller sees −1.

Operators (`EXP_getOperation`, 420–479): `*  /  %  +  -  <<  >>  &  ^  |`. `<` or `>` not followed
by the same char → `rc = -1` (451–452, 460–461) and `*pIdx` is left **after** the first `<`/`>`.
Any other char → `rc = -1` (471–472). `ps` is unused in this function.

No `<>`, `!=`, `==`, `<`, `>`, `&&`, `||`, `!`, `?:`, `MOD`, `>>>`, per-byte operators (all
oracle-verified to fail with the caller's "error in expression" wrapper).

## Operators and precedence

`prec[]` (87–97): smaller number = higher precedence. `prec[0] = 999` is a guard that is never indexed.

| Op        | Enum             | Value | prec             | Arity    | C equivalent      | Notes                                   |
| --------- | ---------------- | ----- | ---------------- | -------- | ----------------- | --------------------------------------- |
| `*`       | `EOP_MULTIPLY`   | 1     | 1                | binary   | `uint *`          | wraps                                   |
| `/`       | `EOP_DIVIDE`     | 2     | 1                | binary   | `uint /`          | zero divisor: pass-2 error / pass-1 → 0 |
| `%`       | `EOP_MOD`        | 3     | 1                | binary   | `uint %`          | same zero rule                          |
| `+`       | `EOP_ADD`        | 4     | 2                | binary   | `uint +`          | wraps                                   |
| `-`       | `EOP_SUBTRACT`   | 5     | 2                | binary   | `uint -`          | wraps                                   |
| `<<`      | `EOP_LEFTSHIFT`  | 6     | 3                | binary   | `uint <<`         | count not masked (C UB)                 |
| `>>`      | `EOP_RIGHTSHIFT` | 7     | 3                | binary   | `uint >>`         | **logical** shift, count not masked     |
| `&`       | `EOP_AND`        | 8     | 4                | binary   | `uint &`          |                                         |
| `^`       | `EOP_XOR`        | 9     | 5                | binary   | `uint ^`          |                                         |
| `\|`      | `EOP_OR`         | 10    | 6                | binary   | `uint \|`         | lowest                                  |
| unary `-` | —                | —     | above all binary | unary    | `(uint)(-(int)v)` | in value scanner 303                    |
| unary `~` | —                | —     | above all binary | unary    | `~v`              | in value scanner 313                    |
| `( )`     | —                | —     | above all binary | grouping |                   | in value scanner 323                    |

There are **six** binary precedence levels, and they differ from C: `&` is **lower** than `<<`/`>>`
(same as C) but here `&` < `^` < `|` are three separate levels, as in C. Unlike C there is no
separate precedence for unary operators — they are part of the value. Note `&` doubling as
"register address prefix" vs. bitwise AND is disambiguated purely by position (value start vs.
operator position).

## Grammar / parse algorithm

Abstract grammar (what the code accepts): `expr := value (op value)*` where
`value := number | name | '&'name | '-' value | '~' value | '(' expr ')'`.

Algorithm in `Expression` (109–240):

1. Loop while `validx < MAXTERM` (121): `EXP_getValue`; `0` → break (end of string); `<0` → set `*pIndex`, return −1.
   `validx++`. Then `EXP_getOperation`; `0` → break; `<0` → return −1. `opidx++` (123–144).
2. `if (i)` — `i` is the **last return code**, which is non-zero only if the loop exited because
   `validx == MAXTERM` → `Report(REP_ERROR,"Max term count exceeded")`, return −1 (146–150).
   So 32 **values** are accepted; the 33rd triggers it (oracle-verified, both passes).
3. `*pIndex = stridx` (152–153).
4. Balance check: `if (opidx >= validx || !validx) return -1` — no diagnostic (156–157). This is
   the "silent" failure for `1+`, `()`, `(1+2`, `5 * / 3`.
5. Reduction (159–233): `maxprec = 0`; for `i in 1..opidx-1`: `if prec[ops[i]] < prec[ops[maxprec]]`
   → `maxprec = i`. Strict `<` ⇒ on ties the **left-most** wins ⇒ left-associative (oracle:
   `20-5-3 = 12`, `64/4/2 = 8`, `100/10*10 = 100`).
6. Apply `ops[maxprec]` to `values[maxprec]`, `values[maxprec+1]`, store in `values[maxprec]`.
7. Close the gap: move `values[maxprec+2..]` down by one and `ops[maxprec+1..]` down by one
   (224–229). The byte count is `MAXTERM-2-maxprec` elements, harmless over-copy of garbage.
   `opidx--`, `validx--`.
8. After the loop `validx` must be 1, else `Report(REP_ERROR,"Exp internal error")` (235–236) —
   unreachable by construction.

Parentheses (323–359): after `(`, a depth counter walks forward counting `(`/`)` ( nesting is
allowed); NUL before the matching `)` → `rc = -1` (332–336). At the match, `*(s+j) = 0` (345) and
`Expression(0, s+index, &tval, &k)` evaluates the inside **with `ps == NULL`**. On failure
`index += k; rc = i` — the index is relative to the inner string, so `*pIdx` ends up pointing at a
meaningless position; callers only test `< 0`. On success `index = j+1` (353).

Note the parenthesis matching does not understand nested quotes or labels containing parentheses
(there are none). A `)` inside a name is impossible because `)` is not a label char.

Consequence of `ps == NULL`: `Report(0, …)` in pasm.c:1077 prints **no `file:line` prefix** and
(1088) exactly one `\n`. Oracle-verified: `(1/0) + 1` prints `Error: Divide by zero` with no
location, then the caller's located error.

## Symbols in expressions

| Symbol                             | Lines            | Behavior                                                                                                                                                                                                                         |
| ---------------------------------- | ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Label (code label)                 | 293–300          | `LabelFind(lblstr)` (case-sensitive). Not found and `Pass==1`: value **0**, no diagnostic (forward reference). Not found and `Pass==2`: `Report(REP_ERROR,"Not found: '%s'",lblstr)` and returns **0** (i.e. "no value", not −1) |
| Forward reference                  | 294–295          | Pass 1: 0 → expression evaluates with 0 → `.origin`/layout in pass 1 may differ from pass 2 ("Offset changed between pass 1 and pass 2" is the driver's check)                                                                   |
| Equate / `-D`                      | —                | expanded by the preprocessor before this code runs; never seen here                                                                                                                                                              |
| `$` (current location)             | —                | not supported. `$` is not a label char nor a number; `ParseSourceLine` rejects it as a term start                                                                                                                                |
| Register names as values           | 268–301          | A bare `r5` is scanned as a name; `CheckTokenType("r5")` = `FLG_REG_BASE`, not `REG_ADDR`, so it falls to `LabelFind` → `Not found: 'r5'` on pass 2 (oracle). **Registers are not values**                                       |
| `&r5[.Wb][.Bc]` register address   | 285–292, 491–584 | `CheckTokenType` must include `TOKENTYPE_FLG_REG_ADDR` (set when the token starts with `&`, or with `*&&`; pasmop.c:150–158, 172–175). Then `GetRegisterOffset(lblstr+1)` parses the part after the first `&`                    |
| `*&&r5`                            |                  | same path: `lblstr+1` is `&&r5`, `toupper(c) != 'R'` → `GetRegisterOffset` fails → falls through to label lookup → `Not found`                                                                                                   |
| Opcode / directive names           |                  | scanned as names → `LabelFind` fails → `Not found: 'nop'` on pass 2. They are never values                                                                                                                                       |
| Struct names / `SIZE()`/`OFFSET()` | —                | rewritten by `StructParamProcess` **before** `Expression` sees the term (pasmstruct.c:527). The expression only sees the resulting decimal text or register token                                                                |

`GetRegisterOffset` (491–584) accepted syntax (comment 500–507 lists `Raa`, `Raa.Wb`, `Raa.Bc`,
`Raa.Tdd`, `Raa.Wb.Be`; the code accepts **no `.T`**):

- `Core == CORE_V0` → return 0 (497–498): never a register offset on V0, falls to label lookup.
- `toupper(c)=='R'`, then 1+ digits, value ≤ 31 (512–525). `R05` accepted.
- Zero or more field suffixes: `.` then `toupper` must be `W` or `B` (545–546), then 1+ digits.
  - `W`: `(val*8)+16 > width` → fail; else `width = 16; offset += val` (558–564).
  - `B`: `(val*8)+8 > width` → fail; else `width = 8; offset += val` (565–571).
  - The chain may continue (e.g. `.w1.b1`): the second field is validated against the **current** width.
- Result: little-endian `reg*4 + offset` (575); big-endian `width/=8; offset = 4 - offset - width/8;
reg*4 + offset` (578–580).

Oracle-verified values (LE): `&r5`=20, `&r5.w1`=21, `&r5.w2`=22, `&r1.b2`=6, `&r5.b3`=23,
`&r5.w1.b1`=22, `&r5.w2.b1`=23, `&r31`=124. Rejected (→ label lookup): `&r32`, `&r5.w3`,
`&r5.b4`, `&r5.t3`, `&r5.x1`, `&r5.`, `&r`, `&r5..b1`, `&b1`, `&t3`, `&w1`, `&r5.b2.w1`
(`.w1` after `.b2`: `8+16 > 8`), `&r5.w1.b1.t3`.
Big-endian (`-E`), oracle re-probed on `.codeword` (was 20 for `w1` — a hand error; the C
formula gives 21): `&r5.w1`=21, `&r5.w2`=20, `&r5.b1`=22, `&r5.b3`=20, `&r0.b3`=0.

`&r5 . w1` (spaces inside) → error: the name scan stops at the space, then `.` is not an operator.

## Diagnostics

All via `Report()` (pasm.c:1057). `REP_ERROR` prints `<file>:<line>: Error: <msg>\n` and increments
`Errors`; with `ps == NULL` the prefix is omitted (pasm.c:1077). `REP_ERROR` is printed on both passes.

| Line | Level       | Exact format string                | Condition                                                                  | ps                                |
| ---- | ----------- | ---------------------------------- | -------------------------------------------------------------------------- | --------------------------------- |
| 148  | `REP_ERROR` | `"Max term count exceeded"`        | loop ended with `validx == MAXTERM` (33rd value would be needed)           | caller's ps                       |
| 177  | `REP_ERROR` | `"Divide by zero"`                 | `EOP_DIVIDE` with right operand 0 **and `Pass==2`**                        | caller's ps, or NULL inside `( )` |
| 191  | `REP_ERROR` | `"Mod by zero"`                    | `EOP_MOD` with right operand 0 **and `Pass==2`**                           | same                              |
| 236  | `REP_ERROR` | `"Exp internal error"`             | `validx != 1` after reduction (unreachable)                                | same                              |
| 297  | `REP_ERROR` | `"Not found: '%s'"` (arg `lblstr`) | name not a label, not a register address, **and `Pass==2`**; returns **0** | same                              |

Silent failures (return −1 or 0 with **no** message; caller reports): unbalanced values/ops (156),
bad number char (362–366), digit ≥ base (398), unterminated `(` (332–336), bad operator (451, 460,
471), unary applied to a failed value (307–308, 317–318).

Pass-1 / pass-2 asymmetries that must be preserved:

- Pass 1: unknown label → 0 (no error); `/0`, `%0` → 0 (no error). Pass 2: both are errors.
- Because of this a divide-by-zero on a forward label does not abort pass 1, and pass 2 reports
  `Divide by zero` **plus** the caller's wrapper error.

Caller wrappers (for context, not in this file): `Operand %d error in expression` (pasmop.c:1820,
1975, 2021), `Error in processing .origin value` (pasmdot.c:259), `Error in processing
.entrypoint value` (287), `Error in processing .codeword value` (408).

## Limits

| Limit               | Value                                                                                                                                  | Lines    | Effect when exceeded                                                                                                                    |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `MAXTERM`           | 32                                                                                                                                     | 74       | max 32 **values** / 31 operators per (non-parenthesised) expression; `Max term count exceeded`                                          |
| Parenthesis nesting | unbounded (recursion on the C stack)                                                                                                   | 346      | no check; deep input could overflow the stack in C. In Rust, decide an explicit policy (see Open questions)                             |
| Unary nesting       | unbounded recursion                                                                                                                    | 306, 316 | same                                                                                                                                    |
| Term length         | `TOKEN_MAX_LEN` = 128 incl. NUL (pasm.h:65) → 127 chars; enforced by `ParseSourceLine` (`Parameter %d too long`) before this code runs |          | With `1+` per term, a 127-char term holds at most 64 values, so `Max term count exceeded` **is** reachable (oracle: 33×`1+` = 65 chars) |
| `lblstr`            | `LABEL_NAME_LEN` = 128 (pasm.h:68)                                                                                                     | 271      | a name of 127 chars fits; no overflow possible from a term                                                                              |
| Expression string   | `tstr[TOKEN_MAX_LEN]` in callers                                                                                                       |          | the input is always ≤ 127 chars                                                                                                         |

## Fragile C behavior

1. **Unsigned everything.** `values[]` is `uint`. `-1` is `0xffffffff`; `-1 >> 1` is `0x7fffffff`
   (oracle). In Rust use `u32` with `wrapping_*`; never use `i32` arithmetic for `* + -`.
2. **Unary minus is `(uint)(-(int)tval)`** (310) — identical to `tval.wrapping_neg()` for all `u32`
   (negation of `INT_MIN` is UB in C but the two's complement result is what every real build gives).
3. **Shifts are C UB for count ≥ 32.** The oracle (arm64 gcc/clang) masks the count to 5 bits.
   x86-64 also masks 32-bit shifts to 5 bits. Pin `count & 31` and confirm against a Linux oracle.
   `>>` is logical because the operand is `unsigned`.
4. **Division / modulo are unsigned.** `(0-5)/3 = 0x55555553`, `(0-5)%3 = 2`. Do not use
   `i32` division. (Rust `u32` division matches exactly.)
5. **Division by zero is a hard crash in C** (SIGFPE) if the `Pass==1` guard were not there; the
   guard makes pass 1 yield 0. Replicate the pass-1 value 0 — it affects pass-1 layout.
6. **Left-to-right associativity by strict `<`** (164). Using `<=` would make it right-associative.
7. **Evaluation order of operands** is not "evaluate then apply": the expression is fully scanned
   first (all values resolved, all `Not found` errors emitted left to right), **then** reduced.
   So `1/0 + nosuch1` on pass 2 reports only `Not found: 'nosuch1'` and never reaches the
   division (oracle). Divide-by-zero errors are emitted in reduction order (highest precedence,
   left-most first), not scan order.
8. **`Not found` returns 0 ("end of expression")** (297), not −1. `Expression` then breaks out of
   the scan loop, goes to the balance check and returns −1 without a further message. So exactly
   one diagnostic per unknown name, and anything after the unknown name is **not** examined on
   pass 2 (`nosuch1 $` → only `Not found: 'nosuch1'`). On **pass 1** the same input takes a
   different path: the name evaluates to 0, the scan continues, `$` is a bad operator → silent −1
   → only the caller's wrapper is printed (oracle-verified). Reproduce both orders.
9. **`rc` of a nested unary is propagated but `tval` is still written** (307–310): on inner error
   `rc<0` and `tval` keeps the inner value (0 from initialisation). Irrelevant to callers.
10. **Parenthesis evaluation passes `ps = NULL`** (346): inner diagnostics lose `file:line`. Do not
    "fix" this by threading `ps` through — the diagnostic text/locations would differ.
11. **The matching `)` is overwritten with NUL** (345) and the input is not restored.
12. **`if (i)` at 146 reads the loop variable after the loop** — it is 1 when the `while`
    condition (`validx<MAXTERM`) ended the loop. Any refactor must keep "loop ended because
    MAXTERM values were stored" ⇒ error, even if the string happens to end exactly there (33 values
    needed: 32 stored + the 33rd `EXP_getValue` call never made — the loop exits at the top).
    Oracle: 32 values OK, 33 → error.
13. `toupper`, `isdigit` with a plain `char` argument — for bytes ≥ 0x80 the C behaviour is
    implementation-defined (libc `toupper` on glibc/macOS returns the value unchanged for non-ASCII).
    Non-ASCII bytes are not label chars, so they end the scan; nothing to replicate beyond "not a
    label char".
14. `EXP_getOperation` leaves `*pIdx` pointing **after** the offending `<`/`>` on failure (449, 458)
    but **at** the offending char for other bad operators. Only matters if `*pIndex` is consumed; no
    current caller does.

## Open questions

- Shift-by-≥32 on **Linux x86_64 / aarch64** builds of the oracle: expected identical (mod 32) but must
  be confirmed empirically, since it is UB in C. If any platform differs, the Rust port must pick the
  behavior of the golden-corpus oracle and document it.
- Recursion depth for parentheses/unary: is there a corpus input deep enough to matter? Pick a
  Rust recursion limit only if the corpus needs it; the C code has none.
- Should `*pIndex` be exposed in the Rust API at all? No caller uses it today; keep it internal.
- Whether `Not found` can ever be followed by additional diagnostics in the same expression
  (it cannot by construction — see Fragile #8 — but confirm with the mutation test).
