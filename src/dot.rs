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
use crate::isa::DOT_CMDS;
use crate::isa::Field;
use crate::isa::check_token_type;
use crate::isa::get_register;
use crate::r#macro::LinePump;
use crate::r#macro::Macros;
use crate::structs::NameFlags;
use crate::structs::Structs;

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
    clippy::too_many_arguments,
    reason = "mirrors the C's DotCommand inputs plus the engine handles"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one-to-one with the C's if/else ladder"
)]
pub fn dot_command(
    state: &mut DotState,
    env: &DotEnv<'_>,
    structs: &mut Structs,
    macros: &mut Macros,
    terms: &[Vec<u8>],
    name_flags: &dyn Fn(&str) -> NameFlags,
    next_line: LinePump<'_>,
    location: &Location,
    diags: &mut Diagnostics,
    emit: &mut dyn FnMut(u32),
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
            let name = term(terms, 1);
            match structs.struct_new(&name, name_flags(&name), pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
        }
        7 => {
            // `.ends` → StructEnd
            if term_cnt != 1 {
                return fail(diags, pass, loc, "Expected no operands".to_owned());
            }
            match structs.struct_end(pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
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
            let is_reserved = !check_token_type(&name).is_unreserved();
            match structs.add_element(&name, size, is_reserved, pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
        }
        11 => {
            // `.assign T, Rs, Re, I` → StructAssign
            if term_cnt != 5 {
                return fail(diags, pass, loc, "Expected 4 operands".to_owned());
            }
            let instance = term(terms, 4);
            match structs.assign(
                &term(terms, 1),
                &term(terms, 2),
                &term(terms, 3),
                &instance,
                name_flags(&instance),
                pass,
                loc,
                diags,
            ) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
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
            let Some(arg) = get_register(&term(terms, 1), 1, false, 0, env.core, pass, loc, diags)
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
            let name = term(terms, 1);
            match structs.enter(&name, name_flags(&name), pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
        }
        14 => {
            // `.leave NAME` → ScopeLeave
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            match structs.leave(&term(terms, 1), pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
        }
        15 => {
            // `.using NAME` → ScopeUsing
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            match structs.using(&term(terms, 1), pass, loc, diags) {
                Ok(()) => DotResult::Done,
                Err(_) => DotResult::Failed,
            }
        }
        16 => {
            // `.macro NAME` → MacroEnter
            if term_cnt != 2 {
                return fail(diags, pass, loc, "Expected 1 operand".to_owned());
            }
            let name = term(terms, 1);
            match macros.macro_enter(
                &name,
                name_flags(&name),
                loc,
                next_line,
                pass,
                env.core,
                diags,
            ) {
                Ok(()) => DotResult::Done,
                Err(()) => DotResult::Failed,
            }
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
            emit(val);
            DotResult::Done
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
pub fn dot_initialize(endianness: Endianness, core: u8) -> Structs {
    // `StructInit()` creates the `_ROOT_` scope.
    Structs::new(endianness, core)
}

/// `DotCleanup` (`pasmdot.c` 440–444): free the struct and macro tables.
/// `MacroCleanup` also resets `MacroId`, so pass 2 re-numbers identically.
pub fn dot_cleanup(structs: &mut Structs, macros: &mut Macros, endianness: Endianness, core: u8) {
    macros.cleanup();
    *structs = Structs::new(endianness, core);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r#macro::LineSource;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn flags(_: &str) -> NameFlags {
        NameFlags::default()
    }

    fn pump_eof() -> impl FnMut(&mut Diagnostics) -> LineSource {
        |_| LineSource::Eof(loc())
    }

    /// Runs one dot command and returns (result, messages).
    fn run(
        state: &mut DotState,
        terms: &[&str],
        source_name: &str,
        core: u8,
        pass: u8,
    ) -> (DotResult, Vec<String>) {
        run_with(state, terms, source_name, core, pass, &mut |_| {})
    }

    fn run_with(
        state: &mut DotState,
        terms: &[&str],
        source_name: &str,
        core: u8,
        pass: u8,
        emit: &mut dyn FnMut(u32),
    ) -> (DotResult, Vec<String>) {
        let env = DotEnv {
            core,
            pass,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name,
        };
        let mut structs = Structs::new(Endianness::Little, core);
        let mut macros = Macros::new();
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(
            state,
            &env,
            &mut structs,
            &mut macros,
            &terms,
            &flags,
            &mut pump_eof(),
            &location,
            &mut diags,
            emit,
        );
        let messages: Vec<String> = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    #[test]
    fn main_matches_the_basename_up_to_its_extension() {
        let mut state = DotState::default();
        // All four accepted spellings.
        for operand in ["foo", "foo.p", "\"foo.p\"", "FOO"] {
            let (result, messages) = run(&mut state, &[".main", operand], "foo.p", 1, 1);
            assert_eq!(result, DotResult::Done, "{operand}");
            assert_eq!(messages, Vec::<String>::new(), "{operand}");
        }
        // The basename's extension is where the match must end.
        for operand in ["foo.c", "foobar", "foo."] {
            let (result, messages) = run(&mut state, &[".main", operand], "foo.p", 1, 1);
            assert_eq!(result, DotResult::Done, "{operand}");
            assert_eq!(
                messages,
                vec![format!(".main name '{operand}' doesn't match 'foo.p'")]
            );
        }
        // Quote handling: unclosed quotes and trailing text are errors.
        let (_, messages) = run(&mut state, &[".main", "\"foo"], "foo.p", 1, 1);
        assert_eq!(messages, vec!["Unbalanced quotes on name".to_owned()]);
        let (_, messages) = run(&mut state, &[".main", "\"foo.p\" x"], "foo.p", 1, 1);
        assert_eq!(messages, vec!["Trailing characters on name".to_owned()]);
        // Count check.
        let (_, messages) = run(&mut state, &[".main"], "foo.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn end_is_a_noop_with_a_count_check() {
        let mut state = DotState::default();
        let (result, messages) = run(&mut state, &[".end"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        let (_, messages) = run(&mut state, &[".end", "x"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
    }

    #[test]
    fn proc_synthesises_a_dotted_label() {
        let mut state = DotState::default();
        let (result, messages) = run(&mut state, &[".proc", "myproc"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Line(".myproc:".to_owned()));
        assert_eq!(messages, Vec::<String>::new());
        // The name is not validated here — the re-parse does that.
        let (result, _) = run(&mut state, &[".proc", "a#b"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Line(".a#b:".to_owned()));
        let (_, messages) = run(&mut state, &[".proc"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn ret_synthesises_the_legacy_jump() {
        let mut state = DotState::default();
        // Legal on V0 (only > V1 is rejected).
        let (result, _) = run(&mut state, &[".ret"], "t.p", 0, 1);
        assert_eq!(result, DotResult::Line("jmp     r30.w0".to_owned()));
        let (_, messages) = run(&mut state, &[".ret"], "t.p", 2, 1);
        assert_eq!(
            messages,
            vec![".ret illegal with specified core version, use ret".to_owned()]
        );
        let mut state = DotState {
            ret_reg_set: true,
            ..DotState::default()
        };
        let (_, messages) = run(&mut state, &[".ret"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".ret incompatible with .setcallreg, use ret".to_owned()]
        );
        let mut state = DotState::default();
        let (_, messages) = run(&mut state, &[".ret", "x"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
    }

    #[test]
    fn origin_sets_the_offset_and_defaults_the_entry_point() {
        let mut state = DotState::default();
        let (result, _) = run(&mut state, &[".origin", "0"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!((state.code_offset, state.entry_point), (0, 0));
        // A later .origin moves the offset but keeps the first entry point.
        run(&mut state, &[".origin", "16"], "t.p", 1, 1);
        assert_eq!((state.code_offset, state.entry_point), (16, 0));
        // Moving backwards is an error.
        let (_, messages) = run(&mut state, &[".origin", "8"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".origin value is less than current offset".to_owned()]
        );
        // Re-origin after code has a pass-1 warning.
        state.code_offset = 9;
        let (_, messages) = run(&mut state, &[".origin", "12"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec!["Resetting .origin value after use".to_owned()]
        );
        assert_eq!(state.code_offset, 12);
        // V0 gate.
        let (_, messages) = run(&mut state, &[".origin", "0"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".origin illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn entrypoint_sets_a_sticky_entry() {
        let mut state = DotState::default();
        let (result, _) = run(&mut state, &[".entrypoint", "12"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!((state.entry_point, state.have_entry), (12, true));
        // `.origin` afterwards does not touch the entry point.
        run(&mut state, &[".origin", "16"], "t.p", 1, 1);
        assert_eq!(state.entry_point, 12);
        let (_, messages) = run(&mut state, &[".entrypoint", "20"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec!["Multiple .entrypoint declarations".to_owned()]
        );
        let (_, messages) = run(&mut state, &[".entrypoint", "5"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".entrypoint illegal with specified core version".to_owned()]
        );
    }

    /// Runs a sequence of dot commands against one persistent set of tables.
    fn run_sequence(
        state: &mut DotState,
        structs: &mut Structs,
        macros: &mut Macros,
        terms: &[&str],
        core: u8,
    ) -> (DotResult, Vec<String>) {
        let env = DotEnv {
            core,
            pass: 1,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name: "t.p",
        };
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(
            state,
            &env,
            structs,
            macros,
            &terms,
            &flags,
            &mut pump_eof(),
            &location,
            &mut diags,
            &mut |_| {},
        );
        let messages: Vec<String> = diags.items().iter().map(|d| d.message.clone()).collect();
        (result, messages)
    }

    #[test]
    fn struct_family_delegates_with_count_checks() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let mut macros = Macros::new();
        let (result, messages) = run_sequence(
            &mut state,
            &mut structs,
            &mut macros,
            &[".struct", "HDR"],
            1,
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        for (command, name) in [(".u32", "e32"), (".u16", "e16"), (".u8", "e8")] {
            let (result, _) =
                run_sequence(&mut state, &mut structs, &mut macros, &[command, name], 1);
            assert_eq!(result, DotResult::Done, "{command}");
        }
        let (result, _) = run_sequence(&mut state, &mut structs, &mut macros, &[".ends"], 1);
        assert_eq!(result, DotResult::Done);
        let (result, messages) = run_sequence(
            &mut state,
            &mut structs,
            &mut macros,
            &[".assign", "HDR", "r5", "*", "h"],
            1,
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        // Count checks come first, before any delegate work.
        let (_, messages) = run_sequence(&mut state, &mut structs, &mut macros, &[".struct"], 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
        let (_, messages) = run_sequence(&mut state, &mut structs, &mut macros, &[".ends", "x"], 1);
        assert_eq!(messages, vec!["Expected no operands".to_owned()]);
        let (_, messages) = run_sequence(
            &mut state,
            &mut structs,
            &mut macros,
            &[".assign", "HDR", "r5", "*"],
            1,
        );
        assert_eq!(messages, vec!["Expected 4 operands".to_owned()]);
        // A reserved element name is skipped, not failed.
        let (_, messages) =
            run_sequence(&mut state, &mut structs, &mut macros, &[".struct", "T"], 1);
        assert_eq!(messages, Vec::<String>::new());
        let (result, messages) =
            run_sequence(&mut state, &mut structs, &mut macros, &[".u32", ".main"], 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(
            messages,
            vec!["Illegal use of reserved word '.main'".to_owned()]
        );
    }

    #[test]
    fn setcallreg_sets_the_return_register_with_strict_fields() {
        let mut state = DotState::default();
        let (result, _) = run(&mut state, &[".setcallreg", "r0.w2"], "t.p", 1, 1);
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
            let (_, messages) = run(&mut state, &[".setcallreg", operand], "t.p", 1, 1);
            assert_eq!(
                messages.last().map(String::as_str),
                Some("Register field must be r0 to r30 and 16 bits wide"),
                "{operand}"
            );
        }
        let mut state = DotState::default();
        let (_, messages) = run(&mut state, &[".setcallreg", "r0.t5"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec!["Operand 1 use of .T field not allowed here".to_owned()]
        );
        // Redefinition is pass-1 only; the flag never clears between passes.
        let mut state = DotState::default();
        run(&mut state, &[".setcallreg", "r2.w0"], "t.p", 1, 1);
        let (_, messages) = run(&mut state, &[".setcallreg", "r1.w0"], "t.p", 1, 1);
        assert_eq!(messages, vec![".setcallreg redefinition".to_owned()]);
        let mut state = DotState {
            ret_reg_set: true,
            ..DotState::default()
        };
        let (_, messages) = run(&mut state, &[".setcallreg", "r1.w0"], "t.p", 1, 2);
        assert_eq!(messages, Vec::<String>::new());
        // After code generation it is too late.
        let mut state = DotState {
            code_offset: 8,
            ..DotState::default()
        };
        let (_, messages) = run(&mut state, &[".setcallreg", "r1.w0"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec!["Can not use .setcallreg after code generation".to_owned()]
        );
        // V0 gate.
        let (_, messages) = run(&mut state, &[".setcallreg", "r1.w0"], "t.p", 0, 1);
        assert_eq!(
            messages,
            vec![".setcallreg illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn scope_commands_delegate_with_count_checks() {
        let mut state = DotState::default();
        let mut structs = Structs::new(Endianness::Little, 1);
        let mut macros = Macros::new();
        let (result, _) = run_sequence(&mut state, &mut structs, &mut macros, &[".enter", "S"], 1);
        assert_eq!(result, DotResult::Done);
        let (_, messages) =
            run_sequence(&mut state, &mut structs, &mut macros, &[".leave", "S"], 1);
        assert_eq!(messages, Vec::<String>::new());
        let (result, _) = run_sequence(&mut state, &mut structs, &mut macros, &[".using", "S"], 1);
        assert_eq!(result, DotResult::Done);
        // Unknown scope names are the delegate's error.
        let (_, messages) = run_sequence(
            &mut state,
            &mut structs,
            &mut macros,
            &[".leave", "NOPE"],
            1,
        );
        assert_eq!(messages, vec!["Scope name undefined".to_owned()]);
        for command in [".enter", ".leave", ".using"] {
            let (_, messages) = run_sequence(&mut state, &mut structs, &mut macros, &[command], 1);
            assert_eq!(messages, vec!["Expected 1 operand".to_owned()], "{command}");
        }
        // .enter is V0-rejected through the delegate: the gate rides with
        // the per-pass Structs construction.
        let mut v0_structs = Structs::new(Endianness::Little, 0);
        let (_, messages) = run_sequence(
            &mut state,
            &mut v0_structs,
            &mut macros,
            &[".enter", "S"],
            0,
        );
        assert_eq!(
            messages,
            vec![".enter illegal with specified core version".to_owned()]
        );
    }

    #[test]
    fn macro_delegates_to_the_body_reader() {
        let mut state = DotState::default();
        // A pump that immediately ends the body: the definition fails with
        // `Missing .endm on macro`, exactly like a file that ends too early.
        let env = DotEnv {
            core: 1,
            pass: 1,
            endianness: Endianness::Little,
            lookup: &|_| Ok(0),
            source_name: "t.p",
        };
        let mut structs = Structs::new(Endianness::Little, 1);
        let mut macros = Macros::new();
        let terms: Vec<Vec<u8>> = vec![b".macro".to_vec(), b"M".to_vec()];
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(
            &mut state,
            &env,
            &mut structs,
            &mut macros,
            &terms,
            &flags,
            &mut pump_eof(),
            &location,
            &mut diags,
            &mut |_| {},
        );
        assert_eq!(result, DotResult::Failed);
        assert_eq!(diags.items()[0].message, "Missing .endm on macro");
        let (_, messages) = run(&mut state, &[".macro"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn mparam_and_endm_report_verbatim_outside_macros() {
        let mut state = DotState::default();
        let (_, messages) = run(&mut state, &[".mparam", "a"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".mparam can not be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &[".Endm"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".Endm can not be used outside of macro".to_owned()]
        );
        let (_, messages) = run(&mut state, &[".MPARAM"], "t.p", 1, 1);
        assert_eq!(
            messages,
            vec![".MPARAM can not be used outside of macro".to_owned()]
        );
    }

    #[test]
    fn codeword_emits_the_expression_value() {
        let mut state = DotState::default();
        let mut words = Vec::new();
        let (result, messages) = run_with(
            &mut state,
            &[".codeword", "0x1234"],
            "t.p",
            1,
            1,
            &mut |word| words.push(word),
        );
        assert_eq!(result, DotResult::Done);
        assert_eq!(messages, Vec::<String>::new());
        assert_eq!(words, vec![0x1234]);
        let (_, messages) = run(&mut state, &[".codeword"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Expected 1 operand".to_owned()]);
    }

    #[test]
    fn unknown_dotted_words_are_unrecognized() {
        let mut state = DotState::default();
        let (_, messages) = run(&mut state, &[".foo"], "t.p", 1, 1);
        assert_eq!(messages, vec!["Unrecognized dot command".to_owned()]);
        // Even a lone dot.
        let (_, messages) = run(&mut state, &["."], "t.p", 1, 1);
        assert_eq!(messages, vec!["Unrecognized dot command".to_owned()]);
    }

    #[test]
    fn command_names_are_case_insensitive() {
        let mut state = DotState::default();
        let (result, _) = run(&mut state, &[".ORIGIN", "4"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
        assert_eq!(state.code_offset, 4);
        let (result, _) = run(&mut state, &[".CODEWORD", "1"], "t.p", 1, 1);
        assert_eq!(result, DotResult::Done);
    }

    #[test]
    fn origin_and_entrypoint_report_expression_errors() {
        let mut state = DotState::default();
        let _ = run(&mut state, &[".origin", "abc"], "t.p", 1, 2);
        // The pass-2 lookup fails: the expression's own message plus the
        // wrapper. Here the lookup returns Ok(0), so use a failing one.
        let env = DotEnv {
            core: 1,
            pass: 2,
            endianness: Endianness::Little,
            lookup: &|_| Err(()),
            source_name: "t.p",
        };
        let mut structs = Structs::new(Endianness::Little, 1);
        let mut macros = Macros::new();
        let terms: Vec<Vec<u8>> = vec![b".origin".to_vec(), b"abc".to_vec()];
        let location = loc();
        let mut diags = Diagnostics::new();
        let result = dot_command(
            &mut state,
            &env,
            &mut structs,
            &mut macros,
            &terms,
            &flags,
            &mut pump_eof(),
            &location,
            &mut diags,
            &mut |_| {},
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
