//! Dot commands — the port of `pasmdot.c`.
//!
//! `DotCommand` (139–416): a case-insensitive scan over [`DOT_CMDS`] and an
//! if/else ladder. Six classes: compatibility no-ops (`.main`, `.end`),
//! line re-writers (`.proc`, `.ret`), state changers (`.origin`,
//! `.entrypoint`, `.setcallreg`), the direct emitter (`.codeword`), pure
//! delegates into the struct/scope/macro modules, and the two that only a
//! macro body can use (`.mparam`, `.endm`).
//!
//! Return contract: [`DotResult::Line`] carries a replacement assembly line
//! the caller re-parses (`>= 0` in the C, only `.proc`/`.ret`),
//! [`DotResult::Done`] is the C's 0, [`DotResult::Failed`] the C's −1.

#![forbid(unsafe_code)]

use crate::diag::{Diagnostics, Level, Location};
use crate::expr::{Endianness, LabelLookup};
use crate::isa::{self, DOT_CMDS, Field};

/// The per-command environment: the globals `DotCommand` reads.
#[expect(
    missing_debug_implementations,
    reason = "holds a closure reference; there is nothing to debug-print"
)]
pub struct DotEnv<'a> {
    /// The `-V#` target: 0 = V0 … 3 = V3.
    pub core: u8,
    /// 1 or 2.
    pub pass: u8,
    /// `-E`.
    pub endianness: Endianness,
    /// The label/equate lookup `Expression` consults.
    pub lookup: &'a LabelLookup<'a>,
    /// The basename of the file being read — `.main` compares against it.
    pub source_name: &'a str,
    /// The including file's base directory: quoted `.include` resolves
    /// against it (`clpru-include-bss`).
    pub base_dir: &'a str,
    /// Byte ranges of the terms inside the line, parallel to `terms`: value
    /// failures annotate the failing operand's token span (`lexer-rework`).
    pub spans: &'a [(u32, u32)],
}

/// The assembler state the commands touch: `CodeOffset`, `EntryPoint`,
/// `HaveEntry` and the `.setcallreg` registers (`pasm.h` 129–150).
#[derive(Debug, Clone)]
pub struct DotState {
    /// `CodeOffset`: −1 until the first word is placed or `.origin` runs.
    pub code_offset: i32,
    /// `EntryPoint`: −1 until `.origin` or `.entrypoint` sets it.
    pub entry_point: i32,
    /// `HaveEntry`: set only by `.entrypoint`.
    pub have_entry: bool,
    /// `RetRegValue` (default 30, `pasm.h` 150).
    pub ret_reg_value: u32,
    /// `RetRegField` (default `FIELDTYPE_15_0`, `pasm.h` 149).
    pub ret_reg_field: Field,
    /// `OPTION_RETREGSET`.
    pub ret_reg_set: bool,
}

impl Default for DotState {
    fn default() -> Self {
        Self {
            code_offset: -1,
            entry_point: -1,
            have_entry: false,
            ret_reg_value: 30,
            ret_reg_field: Field::W0,
            ret_reg_set: false,
        }
    }
}

/// The `DotCommand` return contract.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the return set is fixed by the C's -1/0/>0 convention"
)]
pub enum DotResult {
    /// A replacement assembly line; the caller re-parses it at the same
    /// `file:line` (the C's positive return).
    Line(String),
    /// Nothing more to do (the C's 0).
    Done,
    /// The command failed (the C's −1); the caller aborts the line.
    Failed,
    /// A delegate for the engine to run: the struct/scope/macro tables and
    /// the `.macro` body reader are engine state, so the ladder hands the
    /// request back. The engine runs it (its own `CheckName` probes and
    /// diagnostics) and maps success to `Done`, failure to `Failed`.
    Request(DotRequest),
}

/// One delegate command the engine executes on the ladder's behalf. The
/// names are owned so the request outlives the term slice.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the delegate set is fixed by the oracle and must stay closed"
)]
pub enum DotRequest {
    /// `.struct NAME` → `StructNew`.
    StructNew {
        /// The template name.
        name: String,
    },
    /// `.ends` → `StructEnd`.
    StructEnd,
    /// `.u32`/`.u16`/`.u8` → `StructAddElement`.
    StructAddElement {
        /// The element name.
        name: String,
        /// 4, 2 or 1.
        size: u32,
        /// `CheckTokenType(name) != UNRESERVED`.
        is_reserved: bool,
    },
    /// `.assign T, Rs, Re, I` → `StructAssign`.
    StructAssign {
        /// The template name.
        template: String,
        /// The start register.
        rs: String,
        /// The end register or `*`.
        re: String,
        /// The instance name.
        instance: String,
    },
    /// `.enter NAME` → `ScopeEnter`.
    ScopeEnter {
        /// The scope name.
        name: String,
    },
    /// `.leave NAME` → `ScopeLeave`.
    ScopeLeave {
        /// The scope name.
        name: String,
    },
    /// `.using NAME` → `ScopeUsing`.
    ScopeUsing {
        /// The scope name.
        name: String,
    },
    /// `.macro NAME` → `MacroEnter`: the engine reads the body itself.
    MacroDefine {
        /// The macro name.
        name: String,
    },
    /// `.codeword EXPR` → one `GenOp` word.
    CodeWord {
        /// The expression value.
        value: u32,
    },
    /// `name .set value` / `.asg replacement, name` → the engine creates an
    /// equate through the preprocessor, re-created every pass.
    Define {
        /// The equate name.
        name: String,
        /// The replacement text.
        value: String,
    },
    /// `.word v1, …` → one `GenOp` word per value.
    EmitWords {
        /// The evaluated words, in order.
        words: Vec<u32>,
    },
    /// `.include "file"` / `.include <file>` → the engine's include path.
    Include {
        /// The parsed include specification (quoted vs angle).
        spec: crate::include::IncludeSpec,
    },
    /// `.if EXPR` (clpru) → the engine pushes a conditional level.
    ClpruIf {
        /// The expression text, unevaluated.
        expr: String,
    },
    /// `.elseif EXPR` → the engine re-tests the innermost level.
    ClpruElseif {
        /// The expression text, unevaluated.
        expr: String,
    },
    /// `.else` → the engine enables the remaining branch.
    ClpruElse,
    /// `.endif` → the engine pops the level.
    ClpruEndif,
}

/// Reports `message` at `location`.
fn fail(diags: &mut Diagnostics, pass: u8, location: &Location, message: String) -> DotResult {
    diags.report(pass, Level::Error, Some(location.clone()), message);
    DotResult::Failed
}

/// Reports a pass-1 warning at `location` (`REP_WARN1`).
fn warn1(diags: &mut Diagnostics, pass: u8, location: &Location, message: String) {
    diags.report(pass, Level::Warn1, Some(location.clone()), message);
}

/// The term text, as the user typed it.
fn term(terms: &[Vec<u8>], i: usize) -> String {
    String::from_utf8_lossy(&terms[i]).into_owned()
}

/// `DotCommand` (`pasmdot.c` 139–416).
///
/// # Errors
/// Every failing check reports through `diags` and returns
/// [`DotResult::Failed`]; the delegates report their own messages.
#[expect(
    clippy::too_many_lines,
    reason = "one-to-one with the C's if/else ladder"
)]
pub fn dot_command(
    state: &mut DotState,
    env: &DotEnv<'_>,
    terms: &[Vec<u8>],
    label: Option<&str>,
    location: &Location,
    diags: &mut Diagnostics,
) -> DotResult {
    let term_cnt = terms.len();
    let pass = env.pass;
    let loc = location;
    let command = term(terms, 0);

    // The table scan: any dotted word reaches here; unknown names report.
    let Some(index) = DOT_CMDS
        .iter()
        .position(|cmd| command.eq_ignore_ascii_case(cmd))
    else {
        return fail(diags, pass, loc, "Unrecognized dot command".to_owned());
    };

    match index {
        0 => {
            // `.main NAME` — a compatibility warning only.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let operand = term(terms, 1);
            let mut quote = 0usize;
            let mut idx = 0usize;
            // If the string is in quotes, skip the first character.
            if operand.as_bytes().first() == Some(&b'"') {
                quote += 1;
                idx += 1;
            }
            let at = |i: usize| -> u8 { operand.as_bytes().get(i).copied().unwrap_or(0) };
            let source = env.source_name.as_bytes();
            let at_src = |i: usize| -> u8 { source.get(i).copied().unwrap_or(0) };
            let mut name_idx = 0usize;
            let mut c = at(idx);
            idx += 1;
            let mut cs = at_src(name_idx);
            name_idx += 1;
            while c != 0 && c != b'"' {
                // The C compares with toupper per character; the loop must
                // also see the quote and the operand end, so a whole-string
                // eq_ignore_ascii_case would change the semantics.
                #[expect(
                    clippy::manual_ignore_case_cmp,
                    reason = "the scan must stop at quotes and end-of-operand"
                )]
                let mismatch = c.to_ascii_uppercase() != cs.to_ascii_uppercase();
                if mismatch {
                    return main_no_match(diags, pass, loc, &operand, env.source_name);
                }
                c = at(idx);
                idx += 1;
                cs = at_src(name_idx);
                name_idx += 1;
            }
            if cs != 0 && cs != b'.' {
                return main_no_match(diags, pass, loc, &operand, env.source_name);
            }
            if c == b'"' {
                quote -= 1;
                idx += 1;
            }
            if at(idx) != 0 {
                return fail(diags, pass, loc, "Trailing characters on name".to_owned());
            }
            if quote != 0 {
                return fail(diags, pass, loc, "Unbalanced quotes on name".to_owned());
            }
            DotResult::Done
        }
        1 => {
            // `.end` — do nothing.
            if term_cnt != 1 {
                return fail(diags, pass, loc, "Expected no operands".to_owned());
            }
            DotResult::Done
        }
        2 => {
            // `.proc NAME` — synthesise the label `.<name>:` for re-parse.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Line(format!(".{}:", term(terms, 1)))
        }
        3 => {
            // `.ret` — synthesise the literal jump to the default register.
            if term_cnt != 1 {
                return fail(diags, pass, loc, "Expected no operands".to_owned());
            }
            if state.ret_reg_set {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".ret incompatible with .setcallreg, use ret".to_owned(),
                );
            }
            if env.core > 1 {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".ret illegal with specified core version, use ret".to_owned(),
                );
            }
            DotResult::Line("jmp     r30.w0".to_owned())
        }
        4 => {
            // `.origin EXPR`
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let Ok(val) = crate::expr::expression(
                &term(terms, 1),
                pass,
                loc,
                diags,
                env.lookup,
                env.endianness,
            ) else {
                return fail(
                    diags,
                    pass,
                    loc,
                    "Error in processing .origin value".to_owned(),
                );
            };
            if env.core == 0 {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".origin illegal with specified core version".to_owned(),
                );
            }
            // The C stores through an int*: a value above INT_MAX reinterprets
            // as negative, and the comparison below is signed.
            #[expect(
                clippy::cast_possible_wrap,
                reason = "(int)val in the C: values above INT_MAX turn negative"
            )]
            #[expect(
                clippy::as_conversions,
                reason = "the same (int)val reinterpretation, documented above"
            )]
            let val = val as i32;
            if val < state.code_offset {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".origin value is less than current offset".to_owned(),
                );
            }
            if state.code_offset >= 0 {
                warn1(
                    diags,
                    pass,
                    loc,
                    "Resetting .origin value after use".to_owned(),
                );
            }
            if state.entry_point < 0 {
                state.entry_point = val;
            }
            state.code_offset = val;
            DotResult::Done
        }
        5 => {
            // `.entrypoint EXPR`
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let Ok(val) = crate::expr::expression(
                &term(terms, 1),
                pass,
                loc,
                diags,
                env.lookup,
                env.endianness,
            ) else {
                return fail(
                    diags,
                    pass,
                    loc,
                    "Error in processing .entrypoint value".to_owned(),
                );
            };
            if env.core == 0 {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".entrypoint illegal with specified core version".to_owned(),
                );
            }
            if state.have_entry {
                return fail(
                    diags,
                    pass,
                    loc,
                    "Multiple .entrypoint declarations".to_owned(),
                );
            }
            #[expect(clippy::cast_possible_wrap, reason = "(int)val in the C, like .origin")]
            #[expect(
                clippy::as_conversions,
                reason = "the same (int)val reinterpretation, documented above"
            )]
            let entry = val as i32;
            state.entry_point = entry;
            state.have_entry = true;
            DotResult::Done
        }
        6 => {
            // `.struct NAME` → StructNew
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Request(DotRequest::StructNew {
                name: term(terms, 1),
            })
        }
        7 => {
            // `.ends` → StructEnd
            if term_cnt != 1 {
                return fail(diags, pass, loc, "Expected no operands".to_owned());
            }
            DotResult::Request(DotRequest::StructEnd)
        }
        8..=10 => {
            // `.u32` / `.u16` / `.u8` → StructAddElement
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let size = match index {
                8 => 4u32,
                9 => 2,
                _ => 1,
            };
            let name = term(terms, 1);
            let is_reserved = !isa::check_token_type(&name).is_unreserved();
            DotResult::Request(DotRequest::StructAddElement {
                name,
                size,
                is_reserved,
            })
        }
        11 => {
            // `.assign T, Rs, Re, I` → StructAssign
            if term_cnt != 5 {
                return fail(diags, pass, loc, "Expected 4 operands".to_owned());
            }
            DotResult::Request(DotRequest::StructAssign {
                template: term(terms, 1),
                rs: term(terms, 2),
                re: term(terms, 3),
                instance: term(terms, 4),
            })
        }
        12 => {
            // `.setcallreg REG.Wx`
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            if env.core == 0 {
                return fail(
                    diags,
                    pass,
                    loc,
                    ".setcallreg illegal with specified core version".to_owned(),
                );
            }
            // The redefinition check is pass-1 only; the flag is never
            // cleared between passes.
            if pass == 1 && state.ret_reg_set {
                return fail(diags, pass, loc, ".setcallreg redefinition".to_owned());
            }
            if state.code_offset >= 0 {
                return fail(
                    diags,
                    pass,
                    loc,
                    "Can not use .setcallreg after code generation".to_owned(),
                );
            }
            let Some(arg) =
                isa::get_register(&term(terms, 1), 1, false, 0, env.core, pass, loc, diags)
            else {
                return DotResult::Failed;
            };
            match arg.field {
                Field::W0 | Field::W1 | Field::W2 if arg.value < 31 => {
                    state.ret_reg_value = arg.value;
                    state.ret_reg_field = arg.field;
                    state.ret_reg_set = true;
                    DotResult::Done
                }
                _ => fail(
                    diags,
                    pass,
                    loc,
                    "Register field must be r0 to r30 and 16 bits wide".to_owned(),
                ),
            }
        }
        13 => {
            // `.enter NAME` → ScopeEnter
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Request(DotRequest::ScopeEnter {
                name: term(terms, 1),
            })
        }
        14 => {
            // `.leave NAME` → ScopeLeave
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Request(DotRequest::ScopeLeave {
                name: term(terms, 1),
            })
        }
        15 => {
            // `.using NAME` → ScopeUsing
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Request(DotRequest::ScopeUsing {
                name: term(terms, 1),
            })
        }
        16 => {
            // `.macro NAME` → MacroEnter: the engine reads the body (its
            // reader and preprocessor) and registers the macro.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            DotResult::Request(DotRequest::MacroDefine {
                name: term(terms, 1),
            })
        }
        17 | 18 => {
            // `.mparam` / `.endm` — only a macro body consumes these; the
            // command is reported verbatim, in the typed case.
            fail(
                diags,
                pass,
                loc,
                format!("{command} can not be used outside of macro"),
            )
        }
        // clpru declarations (`clpru-dialect`): accepted, no image effect.
        20..=30 => {
            let _ = terms;
            DotResult::Done
        }
        31 => {
            // `name .set value`: the label slot names the equate.
            if let Some(name) = label {
                if term_cnt != 2 {
                    return fail(diags, pass, loc, "Expected 1 operand".to_owned());
                }
                DotResult::Request(DotRequest::Define {
                    name: name.to_owned(),
                    value: term(terms, 1),
                })
            } else {
                fail(
                    diags,
                    pass,
                    loc,
                    "Set requires a label: name .set value".to_owned(),
                )
            }
        }
        32 => {
            // `.asg replacement, name`.
            if term_cnt != 3 {
                return fail(diags, pass, loc, "Expected 2 operands".to_owned());
            }
            DotResult::Request(DotRequest::Define {
                name: term(terms, 2),
                value: term(terms, 1),
            })
        }
        33 => {
            // `.word v1[, v2 ...]`: one word per operand.
            if term_cnt < 2 {
                return fail(diags, pass, loc, "Expected at least 1 operand".to_owned());
            }
            let mut words = Vec::with_capacity(term_cnt - 1);
            for operand in &terms[1..] {
                let Ok(val) = crate::expr::expression(
                    &String::from_utf8_lossy(operand),
                    pass,
                    loc,
                    diags,
                    env.lookup,
                    env.endianness,
                ) else {
                    return fail(
                        diags,
                        pass,
                        loc,
                        "Error in processing .word value".to_owned(),
                    );
                };
                words.push(val);
            }
            DotResult::Request(DotRequest::EmitWords { words })
        }
        34 => {
            // `.include "file"` / `.include <file>` — same resolution rules as
            // `#include`; the engine runs its `LoadInclude` path.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            match crate::include::parse_include_operand(
                term(terms, 1).as_bytes(),
                env.base_dir,
                loc,
                pass,
                diags,
            ) {
                Ok(spec) => DotResult::Request(DotRequest::Include { spec }),
                Err(error) => fail(diags, pass, loc, error.message),
            }
        }
        35 => {
            // `.bss name, size[, alignment]` — accepted, image-neutral: pasm's
            // model is one flat instruction image, and `.bss` reservations
            // belong to RAM a linker places outside it.
            DotResult::Done
        }
        36 | 37 => {
            // `.if` / `.elseif EXPR` — clpru conditional assembly: the ladder
            // hands the expression text over; the engine evaluates it against
            // its own lookup every pass.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let expr = term(terms, 1);
            if index == 36 {
                DotResult::Request(DotRequest::ClpruIf { expr })
            } else {
                DotResult::Request(DotRequest::ClpruElseif { expr })
            }
        }
        38 => DotResult::Request(DotRequest::ClpruElse),
        39 => DotResult::Request(DotRequest::ClpruEndif),
        _ => {
            // `.codeword EXPR` — one word through the caller's GenOp.
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let Ok(val) = crate::expr::expression(
                &term(terms, 1),
                pass,
                loc,
                diags,
                env.lookup,
                env.endianness,
            ) else {
                return fail(
                    diags,
                    pass,
                    loc,
                    "Error in processing .codeword value".to_owned(),
                );
            };
            DotResult::Request(DotRequest::CodeWord { value: val })
        }
    }
}

/// `.main`'s `NO_MATCH` tail: the pass-1 warning, operands printed raw.
fn main_no_match(
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    operand: &str,
    source_name: &str,
) -> DotResult {
    diags.report(
        pass,
        Level::Warn1,
        Some(location.clone()),
        format!(".main name '{operand}' doesn't match '{source_name}'"),
    );
    DotResult::Done
}

/// `DotInitialize` (`pasmdot.c` 426–429): the struct tables for one pass.
/// The per-pass endianness and core ride with the caller's construction.
pub fn dot_initialize(endianness: Endianness, core: u8) -> crate::structs::Structs {
    // `StructInit()` creates the `_ROOT_` scope.
    crate::structs::Structs::new(endianness, core)
}

/// `DotCleanup` (`pasmdot.c` 440–444): free the struct and macro tables.
/// `MacroCleanup` also resets `MacroId`, so pass 2 re-numbers identically.
pub fn dot_cleanup(
    structs: &mut crate::structs::Structs,
    macros: &mut crate::r#macro::Macros,
    endianness: Endianness,
    core: u8,
) {
    macros.cleanup();
    *structs = crate::structs::Structs::new(endianness, core);
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use crate::r#macro::Macros;
    use crate::structs::NameFlags;
    use crate::structs::Structs;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    /// Runs one command and executes any delegate request against the given
    /// tables — a miniature of the engine's request handling, enough to
    /// observe state effects and delegate diagnostics.
    fn run(
        state: &mut DotState,
        structs: &mut Structs,
        terms: &[&str],
        source_name: &str,
        core: u8,
        pass: u8,
    ) -> (DotResult, Vec<String>) {
        let env = DotEnv {
            core,
            pass,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name,
            base_dir: "t.d",
            spans: &[],
        };
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(state, &env, &terms, None, &location, &mut diags);
        let result = match result {
            DotResult::Request(req) => exec_request(req, state, structs, core, pass, &mut diags),
            other => other,
        };
        let messages: Vec<String> = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    /// The engine-side delegate runner (the struct/scope family only; the
    /// macro body reader is the real engine's job).
    fn exec_request(
        req: DotRequest,
        _state: &mut DotState,
        structs: &mut Structs,
        core: u8,
        pass: u8,
        diags: &mut Diagnostics,
    ) -> DotResult {
        let location = loc();
        let ok = match req {
            DotRequest::StructNew { name } => structs
                .struct_new(&name, NameFlags::default(), pass, &location, diags)
                .is_ok(),
            DotRequest::StructEnd => structs.struct_end(pass, &location, diags).is_ok(),
            DotRequest::StructAddElement {
                name,
                size,
                is_reserved,
            } => structs
                .add_element(&name, size, is_reserved, pass, &location, diags)
                .is_ok(),
            DotRequest::StructAssign {
                template,
                rs,
                re,
                instance,
            } => structs
                .assign(
                    &template,
                    &rs,
                    &re,
                    &instance,
                    NameFlags::default(),
                    pass,
                    &location,
                    diags,
                )
                .is_ok(),
            DotRequest::ScopeEnter { name } => structs
                .enter(&name, NameFlags::default(), pass, &location, diags)
                .is_ok(),
            DotRequest::ScopeLeave { name } => structs.leave(&name, pass, &location, diags).is_ok(),
            DotRequest::ScopeUsing { name } => structs.using(&name, pass, &location, diags).is_ok(),
            // The macro body reader lives in the engine; these tests only
            // check that the ladder produced the request.
            // The engine-side consumers live in `assemble.rs`; these tests
            // only check that the ladder produced the request.
            DotRequest::MacroDefine { .. }
            | DotRequest::CodeWord { .. }
            | DotRequest::Define { .. }
            | DotRequest::EmitWords { .. }
            | DotRequest::Include { .. }
            | DotRequest::ClpruIf { .. }
            | DotRequest::ClpruElseif { .. }
            | DotRequest::ClpruElse
            | DotRequest::ClpruEndif => return DotResult::Done,
        };
        let _ = core;
        if ok {
            DotResult::Done
        } else {
            DotResult::Failed
        }
    }

    #[test]
    fn main_matches_the_basename_up_to_its_extension() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        // All four accepted spellings.
        for operand in ["foo", "foo.p", "\"foo.p\"", "FOO"] {
            let (result, messages) =
                run(&mut state, &mut structs, &[".main", operand], "foo.p", 1, 1);
            assert_eq!(result, DotResult::Done, "{operand}");
            assert_eq!(messages, Vec::<String>::new(), "{operand}");
        }
        // The basename's extension is where the match must end.
        for operand in ["foo.c", "foobar", "foo."] {
            let (result, messages) =
                run(&mut state, &mut structs, &[".main", operand], "foo.p", 1, 1);
            assert_eq!(result, DotResult::Done, "{operand}");
            assert_eq!(
                messages,
                vec![format!(".main name '{operand}' doesn't match 'foo.p'")]
            );
        }
        // Quote handling: unclosed quotes and trailing text are errors.
        let (_, messages) = run(&mut state, &mut structs, &[".main", "\"foo"], "foo.p", 1, 1);
        assert_eq!(messages, vec!["Unbalanced quotes on name".to_owned()]);
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".main", "\"foo.p\" x"],
            "foo.p",
            1,
            1,
        );
        assert_eq!(messages, vec!["Trailing characters on name".to_owned()]);
        // Count check.
        let (_, messages) = run(&mut state, &mut structs, &[".main"], "foo.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn end_is_a_noop_with_a_count_check() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, messages) = run(&mut state, &mut structs, &[".end"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        let (_, messages) = run(&mut state, &mut structs, &[".end", "x"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
    }

    #[test]
    fn proc_synthesises_a_dotted_label() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, messages) = run(&mut state, &mut structs, &[".proc", "myproc"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Line(".myproc:".to_owned()));
        assert!(messages.is_empty(), "{messages:?}");
        // The name is not validated here — the re-parse does that.
        let (result, _) = run(&mut state, &mut structs, &[".proc", "a#b"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Line(".a#b:".to_owned()));
        let (_, messages) = run(&mut state, &mut structs, &[".proc"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn ret_synthesises_the_legacy_jump() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        // Legal on V0 (only > V1 is rejected).
        let (result, _) = run(&mut state, &mut structs, &[".ret"], "t.p", 0, 1);
        assert_eq!(result, DotResult::Line("jmp     r30.w0".to_owned()));
        let (_, messages) = run(&mut state, &mut structs, &[".ret"], "t.p", 2, 1);
        assert_eq!(
            messages,
            vec![".ret illegal with specified core version, use ret".to_owned()]
        );
        let mut state = DotState {
            ret_reg_set: true,
            ..DotState::default()
        };
        let (_, messages) = run(&mut state, &mut structs, &[".ret"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".ret incompatible with .setcallreg, use ret".to_owned()]
        );
        let mut state = DotState::default();
        let (_, messages) = run(&mut state, &mut structs, &[".ret", "x"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
    }

    #[test]
    fn origin_sets_the_offset_and_defaults_the_entry_point() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, _) = run(&mut state, &mut structs, &[".origin", "0"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!((state.code_offset, state.entry_point), (0, 0));
        // A later .origin moves the offset but keeps the first entry point.
        run(&mut state, &mut structs, &[".origin", "16"], "t.p", 1, 1);
        assert_eq!((state.code_offset, state.entry_point), (16, 0));
        // Moving backwards is an error.
        let (_, messages) = run(&mut state, &mut structs, &[".origin", "8"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".origin value is less than current offset".to_owned()]
        );
        // Re-origin after code has a pass-1 warning.
        state.code_offset = 9;
        let (_, messages) = run(&mut state, &mut structs, &[".origin", "12"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec!["Resetting .origin value after use".to_owned()]
        );
        assert_eq!(state.code_offset, 12);
        // V0 gate.
        let (_, messages) = run(&mut state, &mut structs, &[".origin", "0"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".origin illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn entrypoint_sets_a_sticky_entry() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, _) = run(
            &mut state,
            &mut structs,
            &[".entrypoint", "12"],
            "t.p",
            1,
            1,
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!((state.entry_point, state.have_entry), (12, true));
        // `.origin` afterwards does not touch the entry point.
        run(&mut state, &mut structs, &[".origin", "16"], "t.p", 1, 1);
        assert_eq!(state.entry_point, 12);
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".entrypoint", "20"],
            "t.p",
            1,
            1,
        );
        assert_eq!(
            messages,
            vec!["Multiple .entrypoint declarations".to_owned()]
        );
        let (_, messages) = run(&mut state, &mut structs, &[".entrypoint", "5"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".entrypoint illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn struct_family_delegates_with_count_checks() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, messages) = run(&mut state, &mut structs, &[".struct", "HDR"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        for (command, name) in [(".u32", "e32"), (".u16", "e16"), (".u8", "e8")] {
            let (result, messages) = run(&mut state, &mut structs, &[command, name], "t.p", 1, 1);
            assert_eq!(result, DotResult::Done, "{command}");
            assert_eq!(messages, Vec::<String>::new(), "{command}");
        }
        let (result, _) = run(&mut state, &mut structs, &[".ends"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        let (result, messages) = run(
            &mut state,
            &mut structs,
            &[".assign", "HDR", "r5", "*", "h"],
            "t.p",
            1,
            1,
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        // Count checks come first, before any delegate work.
        let (_, messages) = run(&mut state, &mut structs, &[".struct"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
        let (_, messages) = run(&mut state, &mut structs, &[".ends", "x"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".assign", "HDR", "r5", "*"],
            "t.p",
            1,
            1,
        );
        assert_eq!(messages, vec!["Expected 4 operands".to_owned()]);
        // A reserved element name is skipped, not failed.
        let (_, messages) = run(&mut state, &mut structs, &[".struct", "T"], "t.p", 1, 1);
        assert_eq!(messages, Vec::<String>::new());
        let (result, messages) = run(&mut state, &mut structs, &[".u32", ".main"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(
            messages,
            vec!["Illegal use of reserved word '.main'".to_owned()]
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one oracle case per field/register/redefinition row"
    )]
    fn setcallreg_sets_the_return_register_with_strict_fields() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, _) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r0.w2"],
            "t.p",
            1,
            1,
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!(
            (state.ret_reg_value, state.ret_reg_field, state.ret_reg_set),
            (0, Field::W2, true)
        );
        // The field must be a 16-bit one and the register below r31. A `.T`
        // operand never reaches the field check — GetRegister rejects it
        // first with its own message.
        for operand in ["r30", "r30.b0", "r31.w0"] {
            let mut state = DotState::default();
            let (_, messages) = run(
                &mut state,
                &mut structs,
                &[".setcallreg", operand],
                "t.p",
                1,
                1,
            );
            assert_eq!(
                messages.last().map(String::as_str),
                Some("Register field must be r0 to r30 and 16 bits wide"),
                "{operand}"
            );
        }
        let mut state = DotState::default();
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r0.t5"],
            "t.p",
            1,
            1,
        );
        assert_eq!(
            messages,
            vec!["Operand 1 use of .T field not allowed here".to_owned()]
        );
        // Redefinition is pass-1 only; the flag never clears between passes.
        let mut state = DotState::default();
        run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r2.w0"],
            "t.p",
            1,
            1,
        );
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r1.w0"],
            "t.p",
            1,
            1,
        );
        assert_eq!(messages, vec![".setcallreg redefinition".to_owned()]);
        let mut state = DotState {
            ret_reg_set: true,
            ..DotState::default()
        };
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r1.w0"],
            "t.p",
            1,
            2,
        );
        assert_eq!(messages, Vec::<String>::new(), "{messages:?}");
        // After code generation it is too late.
        let mut state = DotState {
            code_offset: 8,
            ..DotState::default()
        };
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r1.w0"],
            "t.p",
            1,
            1,
        );
        assert_eq!(
            messages,
            vec!["Can not use .setcallreg after code generation".to_owned()]
        );
        // V0 gate.
        let (_, messages) = run(
            &mut state,
            &mut structs,
            &[".setcallreg", "r1.w0"],
            "t.p",
            0,
            1,
        );
        assert_eq!(
            messages,
            vec![".setcallreg illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn scope_commands_delegate_with_count_checks() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, _) = run(&mut state, &mut structs, &[".enter", "S"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        let (_, messages) = run(&mut state, &mut structs, &[".leave", "S"], "t.p", 1, 1);
        assert_eq!(messages, Vec::<String>::new());
        let (result, _) = run(&mut state, &mut structs, &[".using", "S"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        // Unknown scope names are the delegate's error.
        let (_, messages) = run(&mut state, &mut structs, &[".leave", "NOPE"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Scope name undefined".to_owned()]);
        for command in [".enter", ".leave", ".using"] {
            let (_, messages) = run(&mut state, &mut structs, &[command], "t.p", 1, 1);
            assert_eq!(messages, vec!["Expected 1 operand".to_owned()], "{command}");
        }
        // .enter is V0-rejected through the delegate: the gate rides with
        // the per-pass Structs construction.
        let mut v0_structs = Structs::new(Endianness::Little, 0);
        let (_, messages) = run(&mut state, &mut v0_structs, &[".enter", "S"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".enter illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn macro_delegates_to_the_engine() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let result = dot_command(
            &mut state,
            &DotEnv {
                core: 1,
                pass: 1,
                endianness: Endianness::Little,
                lookup: &|_| Ok(0),
                source_name: "t.p",
                base_dir: "t.p",
                spans: &[],
            },
            &[b".macro".to_vec(), b"M".to_vec()],
            None,
            &loc(),
            &mut Diagnostics::new(),
        );
        assert_eq!(
            result,
            DotResult::Request(DotRequest::MacroDefine {
                name: "M".to_owned()
            })
        );
        let (_, messages) = run(&mut state, &mut structs, &[".macro"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn mparam_and_endm_report_verbatim_outside_macros() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (_, messages) = run(&mut state, &mut structs, &[".mparam", "a"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".mparam can not be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &mut structs, &[".Endm"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".Endm can not be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &mut structs, &[".MPARAM"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".MPARAM can not be used outside of macro".to_owned()]
        );
    }

    #[test]
    fn codeword_hands_the_value_to_the_engine() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let result = dot_command(
            &mut state,
            &DotEnv {
                core: 1,
                pass: 1,
                endianness: Endianness::Little,
                lookup: &|_| Ok(0),
                source_name: "t.p",
                base_dir: "t.p",
                spans: &[],
            },
            &[b".codeword".to_vec(), b"0x1234".to_vec()],
            None,
            &loc(),
            &mut Diagnostics::new(),
        );
        assert_eq!(
            result,
            DotResult::Request(DotRequest::CodeWord { value: 0x1234 })
        );
        let (_, messages) = run(&mut state, &mut structs, &[".codeword"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn unknown_dotted_words_are_unrecognized() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (_, messages) = run(&mut state, &mut structs, &[".foo"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Unrecognized dot command".to_owned()]);
        // Even a lone dot.
        let (_, messages) = run(&mut state, &mut structs, &["."], "t.p", 1, 1);
        assert_eq!(messages, vec!["Unrecognized dot command".to_owned()]);
    }

    #[test]
    fn command_names_are_case_insensitive() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let (result, _) = run(&mut state, &mut structs, &[".ORIGIN", "4"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(state.code_offset, 4);
        let result = dot_command(
            &mut state,
            &DotEnv {
                core: 1,
                pass: 1,
                endianness: Endianness::Little,
                lookup: &|_| Ok(0),
                source_name: "t.p",
                base_dir: "t.p",
                spans: &[],
            },
            &[b".CODEWORD".to_vec(), b"1".to_vec()],
            None,
            &loc(),
            &mut Diagnostics::new(),
        );
        assert_eq!(
            result,
            DotResult::Request(DotRequest::CodeWord { value: 1 })
        );
    }

    #[test]
    fn origin_and_entrypoint_report_expression_errors() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let _ = run(&mut state, &mut structs, &[".origin", "abc"], "t.p", 1, 2);
        // The pass-2 lookup fails: the expression's own message plus the
        // wrapper. The default lookup here returns Ok(0), so use a failing
        // one.
        let mut diags = Diagnostics::new();
        let result = dot_command(
            &mut state,
            &DotEnv {
                core: 1,
                pass: 2,
                endianness: Endianness::Little,
                lookup: &|_| Err(()),
                source_name: "t.p",
                base_dir: "t.p",
                spans: &[],
            },
            &[b".origin".to_vec(), b"abc".to_vec()],
            None,
            &loc(),
            &mut diags,
        );
        assert_eq!(result, DotResult::Failed);
        assert_eq!(
            diags.items()[1].message,
            "Error in processing .origin value"
        );
    }

    #[test]
    fn the_state_defaults_match_the_c_globals() {
        let state = DotState::default();
        assert_eq!(state.code_offset, -1);
        assert_eq!(state.entry_point, -1);
        assert!(!state.have_entry);
        assert_eq!(state.ret_reg_value, 30);
        assert_eq!(state.ret_reg_field, Field::W0);
        assert!(!state.ret_reg_set);
    }

    #[test]
    fn dot_lifecycle_functions_build_per_pass_tables() {
        let mut structs = dot_initialize(Endianness::Big, 3);
        assert!(structs.check_struct("_ROOT_"));
        let mut macros = Macros::new();
        dot_cleanup(&mut structs, &mut macros, Endianness::Little, 1);
        // The fresh table still has exactly the root scope.
        assert!(structs.check_struct("_ROOT_"));
    }
}

#[cfg(test)]
mod clpru_tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use crate::diag::Location as Loc;
    use crate::expr::Endianness;

    fn loc() -> Loc {
        Loc {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    /// Runs `dot_command` with an optional label and returns the result.
    fn cmd(terms: &[&str], label: Option<&str>, pass: u8) -> (DotResult, Vec<String>) {
        let mut state = DotState::default();
        let env = DotEnv {
            core: 1,
            pass,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name: "t.p",
            base_dir: "t.p",
            spans: &[],
        };
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(&mut state, &env, &terms, label, &location, &mut diags);
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    #[test]
    fn declarations_are_accepted_and_emit_nothing() {
        for argv in [
            vec![".global", "main"],
            vec![".def", "main"],
            vec![".ref", "helper", "other"],
            vec![".text"],
            vec![".data"],
            vec![".sect", "\".text:main\""],
            vec![".retain"],
            vec![".retainrefs"],
            vec![".clink"],
            vec![".list"],
            vec![".nolist"],
            vec![".global"],
        ] {
            let (result, messages) = cmd(&argv, None, 1);
            assert_eq!(result, DotResult::Done, "{argv:?}");
            assert_eq!(
                messages,
                Vec::<String>::new(),
                "{argv:?}: unexpected diagnostics"
            );
        }
    }

    #[test]
    fn set_creates_a_define_request_from_the_label() {
        let (result, messages) = cmd(&[".set", "1"], Some("x"), 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::Define {
                name: "x".to_owned(),
                value: "1".to_owned(),
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn set_without_a_label_is_an_error() {
        let (result, messages) = cmd(&[".set", "1"], None, 1);
        assert_eq!(result, DotResult::Failed);
        assert_eq!(
            messages,
            vec!["Set requires a label: name .set value".to_owned()]
        );
    }

    #[test]
    fn asg_swaps_the_operands() {
        let (result, messages) = cmd(&[".asg", "R2", "TEMP_REG"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::Define {
                name: "TEMP_REG".to_owned(),
                value: "R2".to_owned(),
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn word_evaluates_every_operand() {
        let (result, messages) = cmd(&[".word", "1", "0xFF"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::EmitWords {
                words: vec![1, 255]
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn word_needs_at_least_one_operand() {
        let (result, messages) = cmd(&[".word"], None, 1);
        assert_eq!(result, DotResult::Failed);
        assert_eq!(messages, vec!["Expected at least 1 operand".to_owned()]);
    }

    #[test]
    fn word_reports_a_bad_expression() {
        let (_, messages) = cmd(&[".word", "1/0"], None, 2);
        assert_eq!(
            messages,
            vec![
                "Divide by zero".to_owned(),
                "Error in processing .word value".to_owned()
            ]
        );
    }
}

#[cfg(test)]
mod include_bss_tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use crate::diag::Location as Loc2;
    use crate::expr::Endianness;

    fn loc2() -> Loc2 {
        Loc2 {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn cmd(terms: &[&str], base_dir: &str) -> (DotResult, Vec<String>) {
        let mut state = DotState::default();
        let env = DotEnv {
            core: 1,
            pass: 1,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name: "t.p",
            base_dir,
            spans: &[],
        };
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc2();
        let mut diags = Diagnostics::new();
        let result = dot_command(&mut state, &env, &terms, None, &location, &mut diags);
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    #[test]
    fn include_quoted_builds_the_request() {
        let (result, messages) = cmd(&[".include", "\"defs.inc\""], "n/s");
        assert!(messages.is_empty(), "{messages:?}");
        match result {
            DotResult::Request(DotRequest::Include { spec }) => {
                assert_eq!(
                    spec,
                    crate::include::IncludeSpec::Quoted {
                        path: "n/s/defs.inc".to_owned()
                    }
                );
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn include_angle_keeps_the_bare_name() {
        let (result, _) = cmd(&[".include", "<defs.inc>"], "");
        match result {
            DotResult::Request(DotRequest::Include { spec }) => {
                assert!(spec.use_include_path());
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn include_needs_exactly_one_operand() {
        let (result, _) = cmd(&[".include"], "t.d");
        assert_eq!(result, DotResult::Failed);
        let (result, _) = cmd(&[".include", "a.p", "b.p"], "t.d");
        assert_eq!(result, DotResult::Failed);
    }

    #[test]
    fn bss_is_accepted_and_neutral() {
        for argv in [
            vec![".bss", "table,", "64"],
            vec![".bss", "table,", "64,", "4"],
            vec![".bss", "table"],
        ] {
            let (result, messages) = cmd(&argv, "t.d");
            assert_eq!(result, DotResult::Done, "{argv:?}");
            assert_eq!(messages, Vec::<String>::new(), "{argv:?}");
        }
    }
}
