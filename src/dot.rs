//! The dot commands.
//!
//! `DotCommand` (139–416): a case-insensitive [`DotCmd::from_name`] lookup
//! and a match on the [`DotCmd`] enum. Six classes: compatibility no-ops
//! (`.main`, `.end`), line re-writers (`.proc`, `.ret`), state changers
//! (`.origin`, `.entrypoint`, `.setcallreg`), the direct emitter
//! (`.codeword`), pure delegates into the struct/scope/macro modules, and
//! the two that only a macro body can use (`.mparam`, `.endm`).
//!
//! Return contract: [`DotResult::Line`] carries a replacement assembly line
//! the caller re-parses (`>= 0` in the C, only `.proc`/`.ret`),
//! [`DotResult::Done`] is the C's 0, [`DotResult::Failed`] the C's −1.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::expr::{self, Endianness, ExprError, LabelLookup};
use crate::include::{self, IncludeSpec};
use crate::isa::{self, ArgCx, DotCmd, Field};
use crate::structs::Structs;

/// The per-command environment: the globals `DotCommand` reads.
pub struct DotEnv<'a> {
    /// The `-V#` target: 0 = V0 … 3 = V3.
    pub core: u8,
    /// 1 or 2.
    pub pass: u8,
    /// `-E`.
    pub endianness: Endianness,
    /// The label/equate lookup `Expression` consults.
    pub lookup: &'a LabelLookup<'a>,
    /// The numeric value of an equate: `.eval` resolves a held
    /// self-reference through it.
    pub equate_lookup: &'a LabelLookup<'a>,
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
/// `HaveEntry` and the `.setcallreg` registers.
#[derive(Debug, Clone)]
pub struct DotState {
    /// `CodeOffset`: −1 until the first word is placed or `.origin` runs.
    pub code_offset: i32,
    /// `EntryPoint`: −1 until `.origin` or `.entrypoint` sets it.
    pub entry_point: i32,
    /// `HaveEntry`: set only by `.entrypoint`.
    pub have_entry: bool,
    /// The default return register (30).
    pub ret_reg_value: u32,
    /// The default return field (`15_0`).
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
        /// `.asg`/`.eval` may reassign an existing symbol; `.set` may not.
        redefinable: bool,
    },
    /// `.var name[, name…]` (clpru) → declares empty substitution symbols.
    DeclareVars {
        /// The names to declare.
        names: Vec<String>,
    },
    /// `.global name[, name…]` / `.def name[, name…]` (clpru) → the ELF
    /// writer binds those labels `STB_GLOBAL` in the `-e` object's symtab.
    DeclareGlobal {
        /// The declared names; unknown ones stay silent.
        names: Vec<String>,
    },
    /// `.word v1, …` → one `GenOp` word per value.
    EmitWords {
        /// The evaluated words, in order.
        words: Vec<u32>,
    },
    /// `.include "file"` / `.include <file>` → the engine's include path.
    Include {
        /// The parsed include specification (quoted vs angle).
        spec: IncludeSpec,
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
fn fail(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) -> DotResult {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
    DotResult::Failed
}

/// Annotates the most recent diagnostic with the span of term `at` (the
/// command word for 0, an operand for 1…), an under-span label and an
/// optional `= help:` suggestion. `env.spans` is empty in the unit tests, so
/// the span stays unset there and the whole line underlines.
fn annotate(
    env: &DotEnv<'_>,
    diags: &mut Diagnostics,
    at: usize,
    label: Option<String>,
    help: Option<&str>,
) {
    if let Some(span) = env.spans.get(at).copied().filter(|span| span.1 > span.0) {
        diags.annotate_last_span(span);
    }
    if let Some(label) = label {
        diags.annotate_last_label(label);
    }
    if let Some(help) = help {
        diags.annotate_last_help(help);
    }
}

/// Reports a pass-1 warning at `location` (`REP_WARN1`).
fn warn1(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) {
    diags.report(code, pass, Level::Warning, Some(location.clone()), message);
}

/// The term text, as the user typed it.
fn term(terms: &[Vec<u8>], i: usize) -> String {
    String::from_utf8_lossy(&terms[i]).into_owned()
}

/// Runs one dot command.
///
/// # Errors
/// Every failing check reports through `diags` and returns
/// [`DotResult::Failed`]; the delegates report their own messages.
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

    // The case-insensitive table lookup: any dotted word reaches here;
    // unknown names report.
    let Some(cmd) = DotCmd::from_name(&command) else {
        fail(DiagCode::E048, diags, pass, loc, "Unrecognized dot command");
        annotate(
            env,
            diags,
            0,
            Some(format!("`{command}` is not a dot command")),
            None,
        );
        if let Some(guess) = isa::suggest_dot_command(&command) {
            diags.annotate_last_help(format!(
                "a dot command with a similar name exists: `{guess}`"
            ));
        }
        return DotResult::Failed;
    };

    match cmd {
        DotCmd::Main => {
            // `.main NAME` — a compatibility warning only.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the source name")),
                    None,
                );
                return DotResult::Failed;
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
            // The quoted stem of the operand: up to the closing quote or the
            // end of the operand.
            let mut stem_end = idx;
            while at(stem_end) != 0 && at(stem_end) != b'"' {
                stem_end += 1;
            }
            // Case-insensitive compare against the source name, zero-padded in
            // the original per-character scan; a name shorter than the stem
            // makes the slices' lengths differ, which fails the same way the
            // NUL-vs-letter pair did.
            let n = stem_end - idx;
            let stem = &operand.as_bytes()[idx..stem_end];
            let name_stem = &source[..n.min(source.len())];
            if !stem.eq_ignore_ascii_case(name_stem) {
                return main_no_match(diags, pass, loc, &operand, env.source_name);
            }
            let cs = at_src(n);
            if cs != 0 && cs != b'.' {
                return main_no_match(diags, pass, loc, &operand, env.source_name);
            }
            let c = at(stem_end);
            idx = stem_end;
            if c == b'"' {
                quote -= 1;
                idx += 1;
            }
            if at(idx) != 0 {
                fail(
                    DiagCode::E067,
                    diags,
                    pass,
                    loc,
                    "Trailing characters on name",
                );
                annotate(
                    env,
                    diags,
                    1,
                    Some("nothing may follow the source name".into()),
                    None,
                );
                return DotResult::Failed;
            }
            if quote != 0 {
                fail(
                    DiagCode::E068,
                    diags,
                    pass,
                    loc,
                    "Unbalanced quotes on name",
                );
                annotate(
                    env,
                    diags,
                    1,
                    Some("this string is missing its closing quote".into()),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Done
        }
        DotCmd::End => {
            // `.end` — do nothing.
            if term_cnt != 1 {
                fail(DiagCode::E041, diags, pass, loc, "Expected no operands");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes no operands")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Done
        }
        DotCmd::Proc => {
            // `.proc NAME` — synthesise the label `.<name>:` for re-parse.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the scope name")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Line(format!(".{}:", term(terms, 1)))
        }
        DotCmd::Ret => {
            // `.ret` — synthesise the literal jump to the default register.
            if term_cnt != 1 {
                fail(DiagCode::E041, diags, pass, loc, "Expected no operands");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes no operands")),
                    None,
                );
                return DotResult::Failed;
            }
            if state.ret_reg_set {
                fail(
                    DiagCode::E065,
                    diags,
                    pass,
                    loc,
                    ".ret incompatible with .setcallreg, use ret",
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(".setcallreg replaced the default return register".into()),
                    Some("assemble the bare `ret` mnemonic here instead"),
                );
                return DotResult::Failed;
            }
            if env.core > 1 {
                fail(
                    DiagCode::E066,
                    diags,
                    pass,
                    loc,
                    ".ret is illegal with the specified core version, use ret",
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "the `.ret` pseudo-instruction needs core version 1 or newer, `-V{}` was passed",
                        env.core
                    )),
                    Some("assemble the bare `ret` mnemonic here instead"),
                );
                return DotResult::Failed;
            }
            DotResult::Line("jmp     r30.w0".to_owned())
        }
        DotCmd::Origin => {
            // `.origin EXPR`
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the new origin expression"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            let val = match expr::expression(&term(terms, 1), pass, env.lookup, env.endianness) {
                Ok(val) => val,
                Err(ExprError::Failed { reason, help }) => {
                    fail(
                        DiagCode::E049,
                        diags,
                        pass,
                        loc,
                        "Error in processing .origin value",
                    );
                    annotate(env, diags, 1, Some(reason), help.as_deref());
                    return DotResult::Failed;
                }
            };
            if env.core == 0 {
                fail(
                    DiagCode::E062,
                    diags,
                    pass,
                    loc,
                    ".origin is illegal with the specified core version".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`.origin` needs core version 1 or newer, `-V{}` was passed",
                        env.core
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            // The C stores through an int*: a value above INT_MAX reinterprets
            // as negative, and the comparison below is signed.

            let val = val as i32;
            if val < state.code_offset {
                fail(
                    DiagCode::E056,
                    diags,
                    pass,
                    loc,
                    ".origin value is less than current offset",
                );
                annotate(
                    env,
                    diags,
                    1,
                    Some(format!(
                        "code words are already emitted up to offset {max}",
                        max = state.code_offset
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            if state.code_offset >= 0 {
                warn1(
                    DiagCode::E057,
                    diags,
                    pass,
                    loc,
                    "Resetting .origin value after use",
                );
            }
            if state.entry_point < 0 {
                state.entry_point = val;
            }
            state.code_offset = val;
            DotResult::Done
        }
        DotCmd::Entrypoint => {
            // `.entrypoint EXPR`
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the entry-point expression"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            let val = match expr::expression(&term(terms, 1), pass, env.lookup, env.endianness) {
                Ok(val) => val,
                Err(ExprError::Failed { reason, help }) => {
                    fail(
                        DiagCode::E050,
                        diags,
                        pass,
                        loc,
                        "Error in processing .entrypoint value",
                    );
                    annotate(env, diags, 1, Some(reason), help.as_deref());
                    return DotResult::Failed;
                }
            };
            if env.core == 0 {
                fail(
                    DiagCode::E063,
                    diags,
                    pass,
                    loc,
                    ".entrypoint is illegal with the specified core version".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`.entrypoint` needs core version 1 or newer, `-V{}` was passed",
                        env.core
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            if state.have_entry {
                fail(
                    DiagCode::E064,
                    diags,
                    pass,
                    loc,
                    "Multiple .entrypoint declarations".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some("the entry point was already declared earlier in the program".into()),
                    None,
                );
                return DotResult::Failed;
            }

            let entry = val as i32;
            state.entry_point = entry;
            state.have_entry = true;
            DotResult::Done
        }
        DotCmd::Struct => {
            // `.struct NAME` → StructNew
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the structure name"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::StructNew {
                name: term(terms, 1),
            })
        }
        DotCmd::Ends => {
            // `.ends` → StructEnd
            if term_cnt != 1 {
                fail(DiagCode::E041, diags, pass, loc, "Expected no operands");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes no operands")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::StructEnd)
        }
        DotCmd::U32 | DotCmd::U16 | DotCmd::U8 => {
            // `.u32` / `.u16` / `.u8` → StructAddElement
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the element name")),
                    None,
                );
                return DotResult::Failed;
            }
            let size = match cmd {
                DotCmd::U32 => 4u32,
                DotCmd::U16 => 2,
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
        DotCmd::Assign => {
            // `.assign T, Rs, Re, I` → StructAssign
            if term_cnt != 5 {
                fail(DiagCode::E040, diags, pass, loc, "Expected 4 operands");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes four operands — template, start, end, instance"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::StructAssign {
                template: term(terms, 1),
                rs: term(terms, 2),
                re: term(terms, 3),
                instance: term(terms, 4),
            })
        }
        DotCmd::SetCallReg => {
            // `.setcallreg REG.Wx`
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the return register, e.g. `r30.w0`"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            if env.core == 0 {
                fail(
                    DiagCode::E058,
                    diags,
                    pass,
                    loc,
                    ".setcallreg is illegal with the specified core version".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`.setcallreg` needs core version 1 or newer, `-V{}` was passed",
                        env.core
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            // The redefinition check is pass-1 only; the flag is never
            // cleared between passes.
            if pass == 1 && state.ret_reg_set {
                fail(DiagCode::E059, diags, pass, loc, ".setcallreg redefinition");
                annotate(
                    env,
                    diags,
                    0,
                    Some("the return register was already set earlier in the program".into()),
                    None,
                );
                return DotResult::Failed;
            }
            if state.code_offset >= 0 {
                fail(
                    DiagCode::E060,
                    diags,
                    pass,
                    loc,
                    "Cannot use .setcallreg after code generation".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(
                        "code words were already emitted — the directive must come first"
                            .to_owned(),
                    ),
                    None,
                );
                return DotResult::Failed;
            }
            let mut cx = ArgCx::new(pass, loc, diags, env.lookup, env.endianness);
            let Some(arg) = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx)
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
                _ => {
                    fail(
                        DiagCode::E061,
                        diags,
                        pass,
                        loc,
                        "Register field must be r0 to r30 and 16 bits wide".to_owned(),
                    );
                    annotate(
                        env,
                        diags,
                        1,
                        Some("this register is not a valid return register".into()),
                        None,
                    );
                    DotResult::Failed
                }
            }
        }
        DotCmd::Enter => {
            // `.enter NAME` → ScopeEnter
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the scope name")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::ScopeEnter {
                name: term(terms, 1),
            })
        }
        DotCmd::Leave => {
            // `.leave NAME` → ScopeLeave
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the scope name")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::ScopeLeave {
                name: term(terms, 1),
            })
        }
        DotCmd::Using => {
            // `.using NAME` → ScopeUsing
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the scope name")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::ScopeUsing {
                name: term(terms, 1),
            })
        }
        DotCmd::Macro => {
            // `.macro NAME` → MacroEnter: the engine reads the body (its
            // reader and preprocessor) and registers the macro.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the macro name")),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::MacroDefine {
                name: term(terms, 1),
            })
        }
        DotCmd::Mparam | DotCmd::Endm => {
            // `.mparam` / `.endm` — only a macro body consumes these; the
            // command is reported verbatim, in the typed case.
            fail(
                DiagCode::E138,
                diags,
                pass,
                loc,
                format!("{command} cannot be used outside of macro"),
            );
            annotate(
                env,
                diags,
                0,
                Some("this directive is only valid inside a `.macro` body".into()),
                None,
            );
            DotResult::Failed
        }
        // clpru declarations (`clpru-dialect`): accepted, no image effect.
        // `.global`/`.def` additionally feed the ELF symbol binding
        // (`elf-global-symbols`); the other declarations are pure acceptance.
        // An empty operand list declares nothing, like the plain acceptance
        // this change started from.
        DotCmd::Global | DotCmd::Def => DotResult::Request(DotRequest::DeclareGlobal {
            names: terms[1..]
                .iter()
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .collect(),
        }),
        DotCmd::Ref
        | DotCmd::Text
        | DotCmd::Data
        | DotCmd::Sect
        | DotCmd::Retain
        | DotCmd::RetainRefs
        | DotCmd::Clink
        | DotCmd::List
        | DotCmd::NoList => DotResult::Done,
        DotCmd::Set => {
            // `name .set value`: the label slot names the equate.
            if let Some(name) = label {
                if term_cnt != 2 {
                    return fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                }
                DotResult::Request(DotRequest::Define {
                    name: name.to_owned(),
                    value: term(terms, 1),
                    redefinable: false,
                })
            } else {
                fail(
                    DiagCode::E054,
                    diags,
                    pass,
                    loc,
                    "Set requires a label: name .set value".to_owned(),
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some("the equate name comes from the line's label".into()),
                    Some("syntax: `name .set value`"),
                );
                DotResult::Failed
            }
        }
        DotCmd::Asg => {
            // `.asg replacement, name`.
            if term_cnt != 3 {
                fail(DiagCode::E038, diags, pass, loc, "Expected 2 operands");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes two operands — the replacement text and the symbol name"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            DotResult::Request(DotRequest::Define {
                name: term(terms, 2),
                value: term(terms, 1),
                redefinable: true,
            })
        }
        DotCmd::Word => {
            // `.word v1[, v2 ...]`: one word per operand.
            if term_cnt < 2 {
                fail(
                    DiagCode::E042,
                    diags,
                    pass,
                    loc,
                    "Expected at least 1 operand",
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one or more value expressions")),
                    None,
                );
                return DotResult::Failed;
            }
            let mut words = Vec::with_capacity(term_cnt - 1);
            for (offset, operand) in terms[1..].iter().enumerate() {
                let val = match expr::expression(
                    &String::from_utf8_lossy(operand),
                    pass,
                    env.lookup,
                    env.endianness,
                ) {
                    Ok(val) => val,
                    Err(ExprError::Failed { reason, help }) => {
                        fail(
                            DiagCode::E051,
                            diags,
                            pass,
                            loc,
                            "Error in processing .word value",
                        );
                        annotate(env, diags, offset + 1, Some(reason), help.as_deref());
                        return DotResult::Failed;
                    }
                };
                words.push(val);
            }
            DotResult::Request(DotRequest::EmitWords { words })
        }
        DotCmd::Include => {
            // `.include "file"` / `.include <file>` — same resolution rules as
            // `#include`; the engine runs its `LoadInclude` path.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the file name in quotes or angle brackets"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            match include::parse_include_operand(
                term(terms, 1).as_bytes(),
                env.base_dir,
                loc,
                pass,
                diags,
            ) {
                Ok(spec) => DotResult::Request(DotRequest::Include { spec }),
                Err(error) => {
                    fail(DiagCode::E135, diags, pass, loc, error.message);
                    annotate(
                        env,
                        diags,
                        1,
                        Some("this include cannot be resolved".into()),
                        None,
                    );
                    DotResult::Failed
                }
            }
        }
        DotCmd::Bss => {
            // `.bss name, size[, alignment]` — accepted, image-neutral: pasm's
            // model is one flat instruction image, and `.bss` reservations
            // belong to RAM a linker places outside it.
            DotResult::Done
        }
        DotCmd::If | DotCmd::Elseif => {
            // `.if` / `.elseif EXPR` — clpru conditional assembly: the ladder
            // hands the expression text over; the engine evaluates it against
            // its own lookup every pass.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!(
                        "`{command}` takes one operand — the condition expression"
                    )),
                    None,
                );
                return DotResult::Failed;
            }
            let expr = term(terms, 1);
            if cmd == DotCmd::If {
                DotResult::Request(DotRequest::ClpruIf { expr })
            } else {
                DotResult::Request(DotRequest::ClpruElseif { expr })
            }
        }
        DotCmd::Else => DotResult::Request(DotRequest::ClpruElse),
        DotCmd::Endif => DotResult::Request(DotRequest::ClpruEndif),
        DotCmd::Var => {
            // `.var name[, name…]` (clpru): declare substitution symbols.
            // Values arrive later via `.eval`.
            if term_cnt < 2 {
                fail(
                    DiagCode::E042,
                    diags,
                    pass,
                    loc,
                    "Expected at least 1 operand",
                );
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one or more symbol names")),
                    None,
                );
                return DotResult::Failed;
            }
            let names = terms[1..]
                .iter()
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect::<Vec<String>>();
            DotResult::Request(DotRequest::DeclareVars { names })
        }
        DotCmd::Eval => {
            // `.eval name = expression` (clpru): evaluate now — numeric or a
            // quoted-string concatenation — and define/assign `name`. A
            // repeat reassigns (a deviation from `.set`'s duplicate error).
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — an assignment")),
                    Some("syntax: `.eval name = expression`"),
                );
                return DotResult::Failed;
            }
            let raw = term(terms, 1);
            let Some((name, rhs)) = raw.split_once('=') else {
                fail(
                    DiagCode::E055,
                    diags,
                    pass,
                    loc,
                    "Expected 'name = expression'",
                );
                annotate(
                    env,
                    diags,
                    1,
                    Some("this operand is missing the `=` and the expression".into()),
                    Some("syntax: `.eval name = expression`"),
                );
                return DotResult::Failed;
            };
            let name = name.trim();
            if name.is_empty() {
                fail(
                    DiagCode::E055,
                    diags,
                    pass,
                    loc,
                    "Expected 'name = expression'",
                );
                annotate(
                    env,
                    diags,
                    1,
                    Some("the name before `=` is empty".into()),
                    Some("syntax: `.eval name = expression`"),
                );
                return DotResult::Failed;
            }
            let rhs = rhs.trim();
            let value = if rhs.starts_with('"') {
                // String mode: concatenate quoted literals and expanded
                // symbols around unquoted `+`.
                let mut value = String::new();
                let mut part = String::new();
                let mut in_quotes = false;
                for ch in rhs.chars() {
                    if ch == '"' {
                        in_quotes = !in_quotes;
                        part.push(ch);
                    } else if ch == '+' && !in_quotes {
                        let piece = part.trim().trim_matches('"').to_owned();
                        value.push_str(&piece);
                        part.clear();
                    } else {
                        part.push(ch);
                    }
                }
                value.push_str(part.trim().trim_matches('"'));
                value
            } else {
                // The target name is held busy on the line, so a
                // self-reference arrives verbatim: resolve it against the
                // equates; everything else already substituted.
                let combined =
                    |name: &str| (env.lookup)(name).or_else(|_| (env.equate_lookup)(name));
                match expr::expression(rhs, pass, &combined, env.endianness) {
                    Ok(val) => val.to_string(),
                    Err(ExprError::Failed { reason, help }) => {
                        fail(
                            DiagCode::E052,
                            diags,
                            pass,
                            loc,
                            "Error in processing .eval value",
                        );
                        annotate(env, diags, 1, Some(reason), help.as_deref());
                        return DotResult::Failed;
                    }
                }
            };
            DotResult::Request(DotRequest::Define {
                name: name.to_owned(),
                value,
                redefinable: true,
            })
        }
        DotCmd::CodeWord => {
            // `.codeword EXPR` — one word through the caller's GenOp.
            if term_cnt != 2 {
                fail(DiagCode::E037, diags, pass, loc, "Expected 1 operand");
                annotate(
                    env,
                    diags,
                    0,
                    Some(format!("`{command}` takes one operand — the word value")),
                    None,
                );
                return DotResult::Failed;
            }
            let val = match expr::expression(&term(terms, 1), pass, env.lookup, env.endianness) {
                Ok(val) => val,
                Err(ExprError::Failed { reason, help }) => {
                    fail(
                        DiagCode::E053,
                        diags,
                        pass,
                        loc,
                        "Error in processing .codeword value",
                    );
                    annotate(env, diags, 1, Some(reason), help.as_deref());
                    return DotResult::Failed;
                }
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
        DiagCode::W_MAIN_MISMATCH,
        pass,
        Level::Warning,
        Some(location.clone()),
        format!(".main name '{operand}' doesn't match '{source_name}'"),
    );
    DotResult::Done
}

/// Builds the struct tables for one pass.
/// The per-pass endianness and core ride with the caller's construction.
pub fn dot_initialize(endianness: Endianness, core: u8) -> Structs {
    // `StructInit()` creates the `_ROOT_` scope.
    Structs::new(endianness, core)
}

/// Drops the struct and macro tables.
/// `MacroCleanup` also resets `MacroId`, so pass 2 re-numbers identically.
pub fn dot_cleanup(
    structs: &mut Structs,
    macros: &mut crate::r#macro::Macros,
    endianness: Endianness,
    core: u8,
) {
    macros.cleanup();
    *structs = Structs::new(endianness, core);
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::structs::{NameFlags, StructAssignNames, Structs};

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
            equate_lookup: &|_| Ok(0),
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
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    /// The codes one command run produced.
    fn run_codes(
        state: &mut DotState,
        structs: &mut Structs,
        terms: &[&str],
        source_name: &str,
        core: u8,
        pass: u8,
    ) -> Vec<DiagCode> {
        let env = DotEnv {
            core,
            pass,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            equate_lookup: &|_| Ok(0),
            source_name,
            base_dir: "t.d",
            spans: &[],
        };
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(state, &env, &terms, None, &location, &mut diags);
        if let DotResult::Request(req) = result {
            let _ = exec_request(req, state, structs, core, pass, &mut diags);
        }
        diags.items().iter().filter_map(|d| d.code).collect()
    }

    #[test]
    fn setcallreg_gates_and_redefinition() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 3);
        // V0: the directive is gated.
        let codes = run_codes(
            &mut state,
            &mut structs,
            &[".setcallreg", "r30.w0"],
            "t.p",
            0,
            1,
        );
        assert!(codes.contains(&DiagCode::E058));
        // r31 is outside the r0..r30 window.
        let mut state = DotState::default();
        let codes = run_codes(
            &mut state,
            &mut structs,
            &[".setcallreg", "r31.w0"],
            "t.p",
            3,
            1,
        );
        assert!(codes.contains(&DiagCode::E061));
        // A second .setcallreg on the same state is a redefinition: the
        // flag persists across the call.
        let mut state = DotState::default();
        let _ = run_codes(
            &mut state,
            &mut structs,
            &[".setcallreg", "r30.w0"],
            "t.p",
            3,
            1,
        );
        let codes = run_codes(
            &mut state,
            &mut structs,
            &[".setcallreg", "r30.w1"],
            "t.p",
            3,
            1,
        );
        assert!(codes.contains(&DiagCode::E059));
    }

    #[test]
    fn origin_entrypoint_ret_gates() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 3);
        // V0: .origin gated.
        let codes = run_codes(&mut state, &mut structs, &[".origin", "8"], "t.p", 0, 1);
        assert!(codes.contains(&DiagCode::E062));
        // V0: .entrypoint gated.
        let codes = run_codes(
            &mut state,
            &mut structs,
            &[".entrypoint", "main"],
            "t.p",
            0,
            1,
        );
        assert!(codes.contains(&DiagCode::E063));
        // V0: .ret gated (V0 assembles it as the default jump).
        let codes = run_codes(&mut state, &mut structs, &[".ret"], "t.p", 2, 1);
        assert!(codes.contains(&DiagCode::E066));
    }

    #[test]
    fn main_name_forms() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 3);
        // The quoted stem matches; trailing text after the closing quote
        // is the failure.
        let codes = run_codes(
            &mut state,
            &mut structs,
            &[".main", "\"t.p\" extra"],
            "t.p",
            3,
            1,
        );
        assert!(codes.contains(&DiagCode::E067));
        // An unbalanced quote.
        let codes = run_codes(&mut state, &mut structs, &[".main", "\"t"], "t.p", 3, 1);
        assert!(codes.contains(&DiagCode::E068));
    }

    /// The engine-side delegate runner (the struct/scope family only; the
    /// macro body reader is the real engine's job).
    fn exec_request(
        req: DotRequest,
        _state: &mut DotState,
        structs: &mut Structs,
        _core: u8,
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
                    StructAssignNames {
                        template_name: &template,
                        rs_name: &rs,
                        re_name: &re,
                        def_name: &instance,
                    },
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
            | DotRequest::DeclareVars { .. }
            | DotRequest::DeclareGlobal { .. }
            | DotRequest::EmitWords { .. }
            | DotRequest::Include { .. }
            | DotRequest::ClpruIf { .. }
            | DotRequest::ClpruElseif { .. }
            | DotRequest::ClpruElse
            | DotRequest::ClpruEndif => return DotResult::Done,
        };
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
            vec![".ret is illegal with the specified core version, use ret".to_owned()]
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
            vec![".origin is illegal with the specified core version".to_owned()]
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
            vec![".entrypoint is illegal with the specified core version".to_owned()]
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
            vec!["Cannot use .setcallreg after code generation".to_owned()]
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
            vec![".setcallreg is illegal with the specified core version".to_owned()]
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
            vec![".enter is illegal with the specified core version".to_owned()]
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
                equate_lookup: &|_| Ok(0),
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
            vec![".mparam cannot be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &mut structs, &[".Endm"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".Endm cannot be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &mut structs, &[".MPARAM"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".MPARAM cannot be used outside of macro".to_owned()]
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
                equate_lookup: &|_| Ok(0),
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
    fn origin_and_entrypoint_report_expression_errors() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        run(&mut state, &mut structs, &[".origin", "abc"], "t.p", 1, 2);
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
                equate_lookup: &|_| Err(()),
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
        // One diagnostic: the wrapper, with the expression's reason as the
        // under-span label.
        assert_eq!(
            diags.items()[0].message,
            "Error in processing .origin value"
        );
        assert_eq!(diags.items()[0].label.as_deref(), Some("Not found: 'abc'"));
    }
}

#[cfg(test)]
mod clpru_tests {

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
            equate_lookup: &|_| Ok(0),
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
        // `.global`/`.def` hand their names to the engine (the ELF writer
        // binds them GLOBAL); the rest stay plain acceptance.
        let declaring = [
            vec![".global", "main"],
            vec![".def", "main"],
            vec![".global"],
        ];
        for argv in declaring {
            let (result, messages) = cmd(&argv, None, 1);
            assert!(
                matches!(result, DotResult::Request(DotRequest::DeclareGlobal { .. })),
                "{argv:?}"
            );
            assert_eq!(
                messages,
                Vec::<String>::new(),
                "{argv:?}: unexpected diagnostics"
            );
        }
        for argv in [
            vec![".ref", "helper", "other"],
            vec![".text"],
            vec![".data"],
            vec![".sect", "\".text:main\""],
            vec![".retain"],
            vec![".retainrefs"],
            vec![".clink"],
            vec![".list"],
            vec![".nolist"],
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
                redefinable: false,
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
                redefinable: true,
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn var_declares_the_names() {
        // The line tokenizer splits on commas, so the arm sees clean names.
        let (result, messages) = cmd(&[".var", "i"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::DeclareVars {
                names: vec!["i".to_owned()]
            })
        );
        assert_eq!(messages, Vec::<String>::new());

        let (result, _) = cmd(&[".var", "a", "b"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::DeclareVars {
                names: vec!["a".to_owned(), "b".to_owned()]
            })
        );
    }

    #[test]
    fn var_needs_at_least_one_operand() {
        let (result, messages) = cmd(&[".var"], None, 1);
        assert_eq!(result, DotResult::Failed);
        assert_eq!(messages, vec!["Expected at least 1 operand".to_owned()]);
    }

    #[test]
    fn global_and_def_declare_the_names() {
        let (result, messages) = cmd(&[".global", "main"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::DeclareGlobal {
                names: vec!["main".to_owned()]
            })
        );
        assert_eq!(messages, Vec::<String>::new());

        let (result, _) = cmd(&[".def", "a", "b"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::DeclareGlobal {
                names: vec!["a".to_owned(), "b".to_owned()]
            })
        );

        // An empty operand list declares nothing — plain acceptance, no
        // diagnostic, no request names.
        let (result, messages) = cmd(&[".global"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::DeclareGlobal { names: Vec::new() })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn eval_expressions_and_defines_redefinable() {
        let (result, messages) = cmd(&[".eval", "i = 2*3"], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::Define {
                name: "i".to_owned(),
                value: "6".to_owned(),
                redefinable: true,
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn eval_concatenates_quoted_strings() {
        let (result, messages) = cmd(&[".eval", "s = \"ab\" + \"c\""], None, 1);
        assert_eq!(
            result,
            DotResult::Request(DotRequest::Define {
                name: "s".to_owned(),
                value: "abc".to_owned(),
                redefinable: true,
            })
        );
        assert_eq!(messages, Vec::<String>::new());
    }

    #[test]
    fn eval_without_an_equals_sign_is_an_error() {
        let (result, messages) = cmd(&[".eval", "i 5"], None, 1);
        assert_eq!(result, DotResult::Failed);
        assert_eq!(messages, vec!["Expected 'name = expression'".to_owned()]);

        let (result, _) = cmd(&[".eval"], None, 1);
        assert_eq!(result, DotResult::Failed);
    }

    #[test]
    fn eval_reports_a_bad_expression() {
        // One diagnostic: the reason rides as the under-span label.
        let (_, messages) = cmd(&[".eval", "x = 1/0"], None, 2);
        assert_eq!(messages, vec!["Error in processing .eval value".to_owned()]);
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
        assert_eq!(messages, vec!["Error in processing .word value".to_owned()]);
    }
}

#[cfg(test)]
mod include_bss_tests {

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
            equate_lookup: &|_| Ok(0),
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
                    IncludeSpec::Quoted {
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
