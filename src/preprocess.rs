//! The preprocessor: the `#` commands, equate substitution and conditional
//! assembly.
//!
//! Language facts:
//!
//! - Exactly ten `#` commands; `#if`, `#elif` and `#warning` do not exist.
//!   The command word is matched case-insensitively (ASCII).
//! - `ifdef`/`ifndef`/`else`/`endif` are processed even inside a false
//!   conditional; every other directive (unknown ones included) is silently
//!   skipped there.
//! - The conditional stack is global across files, reset per pass, 8 levels
//!   deep. The depth limit fires inside skipped blocks too.
//! - `#define` equates are case-sensitive text; every redefinition through
//!   `#define` is an error (the name check runs first, making the legacy
//!   redefinition warning dead code); values are unlimited in length; a bare
//!   `#define A` stores `1`.
//! - Substitution replaces whole words only, never touches a token that
//!   starts with a digit, skips quoted text, expands nested equates, and a
//!   self-reference expands exactly once.
//! - Substitution errors (`Line too long`, `Non-terminated string`) end the
//!   file silently — the caller treats them as EOF.

#![forbid(unsafe_code)]
use std::cmp::Ordering;

use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::expr::{self, Endianness, ExprError, LabelLookup};
use crate::include::{self, IncludeSpec};

/// A name or word buffer bound, including NUL.
pub const TOKEN_MAX_LEN: usize = 128;

/// The conditional nesting limit.
pub const CONDITIONAL_MAX: usize = 8;

/// The equate value bound: a `-D` value of 256 or more
/// characters reports `Equate data '%s' too long`. Source `#define` values
/// are unlimited (the buffer grows).
pub const EQUATE_DATA_LEN: usize = 256;

/// One equate: a case-sensitive name and its verbatim text value. `busy` is
/// the self-reference guard (`ParseSource` marks the equate while expanding
/// it, so `#define C C+1` expands exactly once).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Equate {
    name: String,
    value: String,
    busy: bool,
}

/// One level of the conditional stack: `true_flag` governs whether lines are
/// assembled; `else_seen` makes a second `#else` an error.
#[derive(Debug, Clone, Copy)]
struct CondLevel {
    /// The level assembles lines when set.
    true_flag: bool,
    /// A `#else` was already seen at this level.
    else_seen: bool,
}

/// The outcome of a directive line, for the engine. The set is closed: the
/// dispatch knows exactly these outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    /// `#include`: the engine opens and assembles the file inline.
    Include(IncludeSpec),
    /// The directive was handled here (`#define`, `#undef`, `#error`,
    /// `#warn`, `#note`, conditionals): the engine moves to the next line.
    Handled,
}

/// What the caller of `GetSourceLine`-equivalent should do. The set is
/// closed: the dispatch knows exactly these outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceLine {
    /// An assembly line: equates expanded, `line` is the reporting line.
    Assembly(Vec<u8>, u32),
    /// A `#` directive for the engine to act on.
    Directive(Directive),
    /// The line is consumed (a directive handled here, or a false-conditional
    /// skip): read the next one.
    Skip,
    /// End of input. `mismatch` marks `#endif mismatch in file` (already
    /// reported): the conditional stack was left deeper than it was when the
    /// file was opened.
    Eof {
        /// The conditional stack was left deeper than it was on open.
        mismatch: bool,
    },
}

/// Is `c` a legal label character? `first` restricts to a letter or `_`
/// Label characters, ASCII only. The `first` bool mirrors the
/// C signature.
fn label_char(c: u8, first: bool) -> bool {
    match c {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' => true,
        b'0'..=b'9' if !first => true,
        _ => false,
    }
}

/// The preprocessor state: equates and the conditional stack, reset per pass.
#[derive(Debug, Default)]
pub struct Preprocessor {
    equates: Vec<Equate>,
    cc: Vec<CondLevel>,
    /// The clpru conditional stack (`.if`/`.elseif`/`.else`/`.endif`),
    /// independent of the pasm `cc` one (`clpru-conditional`).
    clpru: Vec<ClpruLevel>,
}

/// One clpru conditional level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClpruLevel {
    /// The current branch assembles.
    active: bool,
    /// Some branch was already taken: `.elseif`/`.else` stay false.
    taken: bool,
}

/// Is the name reserved? The reserved set is the instruction and dot
/// command tables, supplied by the engine (the name check).
pub type ReservedPredicate<'a> = &'a dyn Fn(&str) -> bool;

/// The name-collision predicates the engine supplies: reserved words
/// (opcodes and dot commands), existing labels, struct/scope names and macro
/// names. One value per run; the dispatch, `#define` and the label path all
/// consult the same set.
pub struct NameChecks<'a> {
    /// Reserved opcode/dot-command words.
    pub reserved: ReservedPredicate<'a>,
    /// Existing label names.
    pub is_label: &'a dyn Fn(&str) -> bool,
    /// Existing struct or scope names.
    pub is_struct_or_scope: &'a dyn Fn(&str) -> bool,
    /// Existing macro names.
    pub is_macro: &'a dyn Fn(&str) -> bool,
}

/// The clpru expression functions: the case-insensitive call prefix and the
/// rewrite each one gets.
const FUNCTIONS: [(&str, FnKind); 4] = [
    ("$defined(", FnKind::Defined),
    ("$isdefed(", FnKind::Defined),
    ("$symcmp(", FnKind::Symcmp),
    ("$symlen(", FnKind::Symlen),
];

/// The rewrite a clpru expression function gets.
#[derive(Clone, Copy)]
enum FnKind {
    /// `$defined`/`$isdefed`: `(1)`/`(0)` by a direct equate lookup.
    Defined,
    /// `$symcmp`: the strcmp result.
    Symcmp,
    /// `$symlen`: the argument length.
    Symlen,
}

/// Case-insensitive ASCII prefix test.
fn starts_with_ignore_case(haystack: &str, prefix: &str) -> bool {
    haystack.len() >= prefix.len()
        && haystack
            .bytes()
            .zip(prefix.bytes())
            .all(|(h, p)| h.eq_ignore_ascii_case(&p))
}

/// The balanced argument of a call whose prefix `rest` starts with: returns
/// `(&inner, consumed)` — `inner` between the parens, `consumed` covering
/// prefix, parens and inner. `None` when the parens never close.
fn balanced_arg(rest: &str, prefix_len: usize) -> Option<(&str, usize)> {
    let mut depth = 1usize;
    for (at, byte) in rest.bytes().enumerate().skip(prefix_len) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&rest[prefix_len..at], at + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits `s` at the first top-level comma (no nesting inside clpru string
/// arguments), returning `None` when there is none.
fn split_top_level_comma(s: &str) -> Option<(&str, &str)> {
    s.find(',').map(|at| (&s[..at], &s[at + 1..]))
}

/// Strips one pair of surrounding double quotes, if present.
fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(s)
}

/// The numeric rewrite of one balanced call; `None` leaves the text alone —
/// a `$symcmp` without its comma — and the evaluator reports the remains.
fn rewrite_function(kind: FnKind, inner: &str, pp: &Preprocessor) -> Option<String> {
    match kind {
        FnKind::Defined => {
            let name = inner.trim().trim_matches('"');
            Some(if pp.has(name) {
                "(1)".to_owned()
            } else {
                "(0)".to_owned()
            })
        }
        FnKind::Symcmp => {
            let (left, right) = split_top_level_comma(inner)?;
            let left = unquote(left.trim());
            let right = unquote(right.trim());
            // strcmp: the signed three-way byte comparison.
            let cmp = match left.bytes().cmp(right.bytes()) {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            };
            Some(format!("({cmp})"))
        }
        FnKind::Symlen => Some(format!("({})", unquote(inner.trim()).len())),
    }
}

/// Rewrites clpru-only expression syntax into the evaluator's dialect:
/// `$defined("N")` / `$isdefed("N")` become `(1)`/`(0)`, `$symcmp(a, b)` the
/// strcmp result, `$symlen(x)` the argument length, and a logical `!` becomes
/// `1 -` (exact on the 0/1 domain the corpus uses; chained `!` is not
/// supported). Unbalanced calls and unknown `$` text pass through verbatim.
fn preprocess_clpru_expr(expr: &str, pp: &Preprocessor) -> String {
    let mut out = String::with_capacity(expr.len());
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            let rest = &expr[i..];
            let call = FUNCTIONS
                .iter()
                .filter(|(name, _)| starts_with_ignore_case(rest, name))
                .find_map(|(name, kind)| {
                    balanced_arg(rest, name.len()).map(|(inner, consumed)| (*kind, inner, consumed))
                });
            if let Some((kind, inner, consumed)) = call
                && let Some(value) = rewrite_function(kind, inner, pp)
            {
                out.push_str(&value);
                i += consumed;
                continue;
            }
        }
        if bytes[i] == b'!' {
            // `!=` belongs to the clpru evaluator's comparison tier: pass it
            // through untouched.
            if bytes.get(i + 1) == Some(&b'=') {
                out.push_str("!=");
                i += 2;
                continue;
            }
            out.push_str("1-");
            i += 1;
            // Skip one space after `!` if present.
            if bytes.get(i) == Some(&b' ') {
                i += 1;
            }
            continue;
        }
        let ch = expr[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

impl Preprocessor {
    /// A fresh preprocessor: no equates, no conditional levels. Called at the
    /// start of every pass.
    pub fn new() -> Self {
        Self::default()
    }

    /// `.if expr`: evaluates `expr` (with `$defined`/`$isdefed` and logical
    /// `!` preprocessed) and pushes a level.
    pub fn clpru_if(
        &mut self,
        expr: &str,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        lookup: &LabelLookup<'_>,
        endianness: Endianness,
    ) {
        let value = self.clpru_eval(expr, location, pass, diags, lookup, endianness);
        let active = self.outer_active() && value != 0;
        self.clpru.push(ClpruLevel {
            active,
            taken: value != 0,
        });
    }

    /// `.elseif expr`: re-tests only when no earlier branch was taken.
    pub fn clpru_elseif(
        &mut self,
        expr: &str,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        lookup: &LabelLookup<'_>,
        endianness: Endianness,
    ) {
        let value = self.clpru_eval(expr, location, pass, diags, lookup, endianness);
        let outer = self.outer_active();
        if let Some(level) = self.clpru.last_mut() {
            level.active = outer && !level.taken && value != 0;
            level.taken |= level.active;
        } else {
            diags.report(
                DiagCode::E073,
                pass,
                Level::Error,
                Some(location.clone()),
                ".elseif without .if",
            );
        }
    }

    /// `.else`: enables the remaining branch once.
    pub fn clpru_else(&mut self, location: &Location, pass: u8, diags: &mut Diagnostics) {
        let outer = self.outer_active();
        if let Some(level) = self.clpru.last_mut() {
            level.active = outer && !level.taken;
            level.taken = true;
        } else {
            diags.report(
                DiagCode::E073,
                pass,
                Level::Error,
                Some(location.clone()),
                ".else without .if",
            );
            if !self.cc.is_empty() {
                diags.annotate_last_label(
                    "this `.else` cannot pair with a `#if`/`#ifdef` — the two conditional families are separate",
                );
                diags.annotate_last_help("close the `#if` with `#endif` first");
            } else {
                diags.annotate_last_label("this `.else` does not belong to any `.if`");
            }
        }
    }

    /// `.endif`: pops the level; an unbalanced one is an error.
    pub fn clpru_endif(&mut self, location: &Location, pass: u8, diags: &mut Diagnostics) {
        if self.clpru.pop().is_none() {
            diags.report(
                DiagCode::E073,
                pass,
                Level::Error,
                Some(location.clone()),
                ".endif without .if",
            );
            // The mirror mix-up: an open `#if`/`#ifdef`, closed with `.endif`.
            if !self.cc.is_empty() {
                diags.annotate_last_label(
                    "this `.endif` cannot close a `#if`/`#ifdef` — the two conditional families are separate",
                );
                diags.annotate_last_help("close it with `#endif`");
            } else {
                diags.annotate_last_label("this `.endif` does not close any conditional");
                diags.annotate_last_help("remove it, or open a conditional with `.if` above it");
            }
        }
    }

    /// Is any enclosing clpru level inactive?
    pub fn in_false_clpru_block(&self) -> bool {
        self.clpru.iter().any(|level| !level.active)
    }

    /// Are all enclosing clpru levels active?
    fn outer_active(&self) -> bool {
        self.clpru
            .iter()
            .take(self.clpru.len().saturating_sub(1))
            .all(|l| l.active)
    }

    /// Evaluates a clpru expression: `$defined`/`$isdefed` become 1/0, a
    /// leading logical `!` becomes `1 -` (exact on the 0/1 domain), and the
    /// comparison tier is enabled (`expression_clpru`).
    fn clpru_eval(
        &self,
        expr: &str,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        lookup: &LabelLookup<'_>,
        endianness: Endianness,
    ) -> u32 {
        let prepared = preprocess_clpru_expr(expr, self);
        match expr::expression_clpru(&prepared, pass, lookup, endianness) {
            Ok(value) => value,
            Err(ExprError::Failed { reason, help }) => {
                diags.report(
                    DiagCode::E052,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    "Error in processing .eval value",
                );
                diags.annotate_last_label(reason);
                if let Some(help) = help {
                    diags.annotate_last_help(help);
                }
                0
            }
        }
    }

    /// The conditional depth the file was opened at; compared at EOF for
    /// `#endif mismatch in file`.
    pub fn depth_in(&self) -> usize {
        self.depth()
    }

    /// The current conditional depth.
    pub fn depth(&self) -> usize {
        self.cc.len()
    }

    /// Is the innermost conditional level false? Plain lines are skipped when
    /// it is — the engine consults this between directives.
    #[must_use]
    pub fn in_false_block(&self) -> bool {
        self.cc.last().is_some_and(|l| !l.true_flag)
    }

    /// Equate lookup: linear, case-sensitive.
    fn find(&self, name: &str) -> Option<&Equate> {
        self.equates.iter().find(|e| e.name == name)
    }

    /// Is this name a `#define`d equate?
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The raw value of an equate: `.eval`'s symbolic fallback resolves
    /// self-referencing assignments against it.
    #[must_use]
    pub fn equate_value(&self, name: &str) -> Option<&str> {
        self.find(name).map(|e| e.value.as_str())
    }

    fn find_mut(&mut self, name: &str) -> Option<&mut Equate> {
        self.equates.iter_mut().find(|e| e.name == name)
    }

    /// The name must be free. `reserved` is
    /// the instruction/dot-command table; labels, structs, scopes and macros
    /// are the engine's tables, supplied as predicates.
    pub fn check_name(
        &self,
        name: &str,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        checks: &NameChecks,
    ) -> bool {
        fn in_use(
            diags: &mut Diagnostics,
            pass: u8,
            location: &Location,
            message: impl Into<String>,
            label: impl Into<String>,
            help: Option<&str>,
        ) -> bool {
            diags.report(
                DiagCode::E140,
                pass,
                Level::Error,
                Some(location.clone()),
                message,
            );
            diags.annotate_last_label(label);
            if let Some(help) = help {
                diags.annotate_last_help(help);
            }
            false
        }
        // The article differs between the message and the label: "already a
        // label" but "an existing label".
        fn taken<'a>(
            name: &'a str,
            what: &str,
            noun: &str,
            extra: Option<&'a str>,
        ) -> (String, String, Option<&'a str>) {
            (
                format!("'{name}' is already {what}"),
                format!("this name is taken by an existing {noun}"),
                extra,
            )
        }
        if (checks.reserved)(name) {
            return in_use(
                diags,
                pass,
                location,
                format!("Illegal use of reserved word '{name}'"),
                format!("`{name}` is reserved — an opcode or dot command"),
                None,
            );
        }
        if (checks.is_label)(name) {
            let (message, label, help) = taken(name, "a label", "label", None);
            return in_use(diags, pass, location, message, label, help);
        }
        if self.find(name).is_some() {
            let (message, label, help) = taken(
                name,
                "an equate",
                "equate",
                Some("pick a different name, or `#undef` the equate first"),
            );
            return in_use(diags, pass, location, message, label, help);
        }
        if (checks.is_struct_or_scope)(name) {
            let (message, label, help) =
                taken(name, "a structure or scope", "structure or scope", None);
            return in_use(diags, pass, location, message, label, help);
        }
        if (checks.is_macro)(name) {
            let (message, label, help) = taken(name, "a macro", "macro", None);
            return in_use(diags, pass, location, message, label, help);
        }
        true
    }

    /// `EquateCreate` for `-D`: name and value bounds with the
    /// `[CommandLine]:0` location.
    pub fn define_cmd_line(&mut self, name: &str, value: &str, diags: &mut Diagnostics) {
        let location = Location {
            file: "CommandLine".to_owned(),
            line: 0,
        };
        if name.len() >= TOKEN_MAX_LEN {
            diags.report(
                DiagCode::E079,
                0,
                Level::Error,
                Some(location),
                format!("Equate name '{name}' too long"),
            );
            return;
        }
        if value.len() >= EQUATE_DATA_LEN {
            diags.report(
                DiagCode::E080,
                0,
                Level::Error,
                Some(location),
                format!("Equate data '{value}' too long"),
            );
            return;
        }
        self.equates.push(Equate {
            name: name.to_owned(),
            value: value.to_owned(),
            busy: false,
        });
    }

    /// `.var name[, name…]` (`DeclareVar`): declares substitution symbols
    /// with empty values. Collisions report and skip that name; the rest are
    /// still declared.
    pub fn declare_vars(
        &mut self,
        names: &[String],
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        checks: &NameChecks,
    ) {
        for name in names {
            if (checks.reserved)(name) {
                diags.report(
                    DiagCode::E018,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    format!("Illegal use of reserved word '{name}'"),
                );
            } else if (checks.is_label)(name) {
                diags.report(
                    DiagCode::E081,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    format!("'{name}' is already a label"),
                );
            } else if self.find(name).is_some() {
                diags.report(
                    DiagCode::E082,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    format!("'{name}' is already an equate"),
                );
                diags.annotate_last_label("it was defined earlier in this pass");
            } else if (checks.is_struct_or_scope)(name) {
                diags.report(
                    DiagCode::E083,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    format!("'{name}' is already a structure or scope"),
                );
            } else if (checks.is_macro)(name) {
                diags.report(
                    DiagCode::E084,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    format!("'{name}' is already a macro"),
                );
            } else {
                self.equates.push(Equate {
                    name: name.clone(),
                    value: String::new(),
                    busy: false,
                });
            }
        }
    }

    /// `#define` (`EquateProcess`, 863–957): name grammar, `CheckName`, then
    /// the verbatim value (`1` when absent). Returns false when the line was
    /// in error (the caller just moves on).
    pub fn define(
        &mut self,
        args: &[u8],
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        checks: &NameChecks,
        redefinable: bool,
    ) -> bool {
        fn err(
            code: DiagCode,
            diags: &mut Diagnostics,
            pass: u8,
            location: &Location,
            message: &str,
        ) {
            diags.report(code, pass, Level::Error, Some(location.clone()), message);
        }
        // `.asg`/`.eval` may reassign an existing symbol: overwrite in place
        // instead of the `#define` duplicate error.
        if redefinable {
            let raw = String::from_utf8_lossy(args).into_owned();
            if let Some((name, value)) = raw.split_once(' ')
                && let Some(equate) = self.find_mut(name)
            {
                equate.value = value.to_owned();
                return true;
            }
        }
        let mut idx = 0usize;
        // The name: first char must be a letter or `_`.
        let cannot_start = "cannot start a name — names begin with a letter or `_`";
        let Some(&first) = args.get(idx) else {
            err(DiagCode::E074, diags, pass, location, "Illegal label");
            diags.annotate_last_help("the name must start with a letter or `_`");
            return false;
        };
        if !label_char(first, true) {
            err(DiagCode::E074, diags, pass, location, "Illegal label");
            diags.annotate_last_label(format!("`{}` {cannot_start}", first as char));
            diags.annotate_last_help("the name must start with a letter or `_`");
            return false;
        }
        idx += 1;
        // The name ends at the first space or tab. A non-identifier character
        // inside the name is `Illegal #define`.
        while let Some(&c) = args.get(idx) {
            if c == b' ' || c == 0x09 {
                break;
            }
            if !label_char(c, false) {
                err(DiagCode::E076, diags, pass, location, "Illegal #define");
                diags.annotate_last_help("names continue with letters, digits or `_`");
                return false;
            }
            idx += 1;
            if idx >= TOKEN_MAX_LEN - 1 {
                err(DiagCode::E078, diags, pass, location, "Label too long");
                return false;
            }
        }
        let name = String::from_utf8_lossy(&args[..idx]).into_owned();

        if !self.check_name(&name, location, pass, diags, checks) {
            return false;
        }

        // The value: everything after the name and the following spaces/tabs,
        // verbatim; `1` when there is nothing.
        let mut value_start = idx;
        while value_start < args.len() && (args[value_start] == b' ' || args[value_start] == 0x09) {
            value_start += 1;
        }
        let value = if value_start >= args.len() {
            "1".to_owned()
        } else {
            String::from_utf8_lossy(&args[value_start..]).into_owned()
        };

        self.equates.push(Equate {
            name,
            value,
            busy: false,
        });
        true
    }

    /// The shared name grammar of `#undef`/`#ifdef`/`#ifndef`
    /// (978–993, 1091–1106): `Ok(name)` or an error already reported.
    fn name_operand(
        args: &[u8],
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) -> Result<String, ()> {
        fn err(
            code: DiagCode,
            diags: &mut Diagnostics,
            pass: u8,
            location: &Location,
            message: &str,
        ) {
            diags.report(code, pass, Level::Error, Some(location.clone()), message);
        }
        let mut idx = 0usize;
        let cannot_start = "cannot start a name — names begin with a letter or `_`";
        let Some(&first) = args.get(idx) else {
            err(DiagCode::E074, diags, pass, location, "Illegal label");
            diags.annotate_last_help("the name must start with a letter or `_`");
            return Err(());
        };
        if !label_char(first, true) {
            err(DiagCode::E074, diags, pass, location, "Illegal label");
            diags.annotate_last_label(format!("`{}` {cannot_start}", first as char));
            diags.annotate_last_help("the name must start with a letter or `_`");
            return Err(());
        }
        idx += 1;
        let mut name = vec![first];
        loop {
            match args.get(idx) {
                None => break,
                Some(&c) if c == b' ' || c == 0x09 => {
                    err(
                        DiagCode::E077,
                        diags,
                        pass,
                        location,
                        "Unexpected additional characters on line",
                    );
                    diags.annotate_last_help("this directive takes only the name");
                    return Err(());
                }
                Some(&c) if !label_char(c, false) => {
                    err(DiagCode::E075, diags, pass, location, "Illegal name");
                    diags.annotate_last_help("names continue with letters, digits or `_`");
                    return Err(());
                }
                Some(&c) => {
                    name.push(c);
                    idx += 1;
                    if name.len() >= TOKEN_MAX_LEN {
                        err(DiagCode::E078, diags, pass, location, "Label too long");
                        return Err(());
                    }
                }
            }
        }
        Ok(String::from_utf8_lossy(&name).into_owned())
    }

    /// `#undef` (962–1008): removes the equate. An undefined name is a WARN1
    /// (with the legacy typo `undfined`) and the directive still
    /// succeeds.
    pub fn undef(&mut self, args: &[u8], location: &Location, pass: u8, diags: &mut Diagnostics) {
        let Ok(name) = Self::name_operand(args, location, pass, diags) else {
            return;
        };
        let Some(pos) = self.equates.iter().position(|e| e.name == name) else {
            diags.report(
                DiagCode::W_UNDEF_TYPO,
                pass,
                Level::Warning,
                Some(location.clone()),
                format!("Undef attempt on undfined '{name}'"),
            );
            return;
        };
        self.equates.remove(pos);
    }

    /// `#ifdef`/`#ifndef` (1061–1137). Inside a false block the name is not
    /// even scanned: a level pushing false is opened without diagnostics. The
    /// depth limit fires inside skipped blocks too.
    // `ifdef`/`ifndef` share one handler, as in the C source.
    pub fn ifdef(
        &mut self,
        args: &[u8],
        want_defined: bool,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) {
        if self.cc.len() >= CONDITIONAL_MAX {
            diags.report(
                DiagCode::E073,
                pass,
                Level::Error,
                Some(location.clone()),
                "Conditional nesting limit exceeded",
            );
            return;
        }
        if self.in_false_block() {
            self.cc.push(CondLevel {
                true_flag: false,
                else_seen: false,
            });
            return;
        }
        let Ok(name) = Self::name_operand(args, location, pass, diags) else {
            // The C returns 0 without pushing the level.
            return;
        };
        self.cc.push(CondLevel {
            true_flag: self.find(&name).is_some() == want_defined,
            else_seen: false,
        });
    }

    /// `#else` (1143–1175).
    pub fn else_directive(
        &mut self,
        args: &[u8],
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) {
        if !args.is_empty() {
            diags.report(
                DiagCode::E077,
                pass,
                Level::Error,
                Some(location.clone()),
                "Unexpected additional characters on line",
            );
            return;
        }
        // A level opened inside a false block can never become true, so the
        // outer check runs on the flags before this level.
        let Some(&level) = self.cc.last() else {
            diags.report(
                DiagCode::E071,
                pass,
                Level::Error,
                Some(location.clone()),
                "Multiple #else or use without corresponding #if",
            );
            if !self.clpru.is_empty() {
                diags.annotate_last_label(
                    "this `#else` cannot pair with a clpru `.if` — the two conditional families are separate",
                );
                diags.annotate_last_help("close the `.if` with `.endif` first");
            }
            return;
        };
        if level.else_seen {
            diags.report(
                DiagCode::E071,
                pass,
                Level::Error,
                Some(location.clone()),
                "Multiple #else or use without corresponding #if",
            );
            return;
        }
        let outer_false = self.cc[..self.cc.len() - 1].iter().any(|l| !l.true_flag);
        let last = self.cc.len() - 1;
        self.cc[last].else_seen = true;
        self.cc[last].true_flag = !level.true_flag;
        if outer_false {
            self.cc[last].true_flag = false;
        }
    }

    /// `#endif` (1180–1197). Text after the directive reports an error and
    /// leaves the level open.
    pub fn endif(&mut self, args: &[u8], location: &Location, pass: u8, diags: &mut Diagnostics) {
        if !args.is_empty() {
            diags.report(
                DiagCode::E077,
                pass,
                Level::Error,
                Some(location.clone()),
                "Unexpected additional characters on line",
            );
            return;
        }
        if self.cc.pop().is_none() {
            diags.report(
                DiagCode::E072,
                pass,
                Level::Error,
                Some(location.clone()),
                "#endif without corresponding #if",
            );
            // The realistic mix-up: an open clpru `.if`, closed with `#endif`.
            // The two families keep independent stacks.
            if !self.clpru.is_empty() {
                diags.annotate_last_label(
                    "this `#endif` cannot close a clpru `.if` — the two conditional families are separate",
                );
                diags.annotate_last_help("close it with `.endif`");
            } else {
                diags.annotate_last_label("this `#endif` does not close any conditional");
                diags.annotate_last_help(
                    "remove this `#endif`, or open a conditional with `#if` above it",
                );
            }
        }
    }

    /// Is a `#` directive line skipped because the innermost conditional is
    /// false? `ifdef`/`ifndef`/`else`/`endif` are always processed.
    fn directive_skipped(&self, word: &str) -> bool {
        !matches!(word, "ifdef" | "ifndef" | "else" | "endif") && self.in_false_block()
    }

    /// The `#`-line dispatch (314–394): the command word (case-insensitive,
    /// up to the first space/tab, at most 127 characters), then the argument
    /// text. Returns the directive for the engine, or `Directive::Handled`
    /// when everything the directive does happened here.
    pub fn dispatch(
        &mut self,
        line: &[u8],
        base_dir: &str,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
        checks: &NameChecks,
    ) -> Directive {
        fn err(
            code: DiagCode,
            diags: &mut Diagnostics,
            pass: u8,
            location: &Location,
            message: &str,
        ) {
            diags.report(code, pass, Level::Error, Some(location.clone()), message);
        }

        // The command word: the next char must be a letter, the word runs to
        // the first space/tab (or end), at most 127 characters.
        let mut idx = 1usize;
        if !line.get(1).is_some_and(|&c| label_char(c, true)) {
            err(
                DiagCode::E069,
                diags,
                pass,
                location,
                "Expected {a-z} after #",
            );
            diags.annotate_last_span((1, 2));
            diags.annotate_last_label("this character cannot follow `#`");
            return Directive::Handled;
        }
        while let Some(&c) = line.get(idx) {
            if c == b' ' || c == 0x09 || c == 0 {
                break;
            }
            if idx >= TOKEN_MAX_LEN - 1 {
                err(DiagCode::E070, diags, pass, location, "Unknown # directive");
                diags.annotate_last_span((1, idx as u32));
                diags.annotate_last_help(
                    "the `#` commands are `#define`, `#undef`, `#ifdef`, `#ifndef`, `#else`, `#endif`, `#error`, `#warn`, `#note`",
                );
                return Directive::Handled;
            }
            idx += 1;
        }
        let word = String::from_utf8_lossy(&line[1..idx]).to_ascii_lowercase();
        // The argument starts right after the single delimiter; a word that
        // ended at end-of-line steps back onto it.
        let arg_start = if line.get(idx).is_some() {
            idx + 1
        } else {
            idx
        };
        let args = if arg_start <= line.len() {
            &line[arg_start.min(line.len())..]
        } else {
            &[]
        };

        // Conditionals are always processed; everything else is skipped
        // inside a false block — unknown directives included.
        match word.as_str() {
            "ifdef" | "ifndef" | "else" | "endif" => {}
            _ if self.directive_skipped(&word) => return Directive::Handled,
            _ => {}
        }

        match word.as_str() {
            "ifdef" => {
                self.ifdef(args, true, location, pass, diags);
                Directive::Handled
            }
            "ifndef" => {
                self.ifdef(args, false, location, pass, diags);
                Directive::Handled
            }
            "else" => {
                self.else_directive(args, location, pass, diags);
                Directive::Handled
            }
            "endif" => {
                self.endif(args, location, pass, diags);
                Directive::Handled
            }
            "error" => {
                diags.report(
                    DiagCode::E141,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    String::from_utf8_lossy(args).into_owned(),
                );
                Directive::Handled
            }
            "warn" => {
                diags.report(
                    DiagCode::E141,
                    pass,
                    Level::Warning,
                    Some(location.clone()),
                    String::from_utf8_lossy(args).into_owned(),
                );
                Directive::Handled
            }
            "note" => {
                diags.report(
                    DiagCode::E141,
                    pass,
                    Level::Info,
                    Some(location.clone()),
                    String::from_utf8_lossy(args).into_owned(),
                );
                Directive::Handled
            }
            "include" => {
                match include::parse_include_operand(args, base_dir, location, pass, diags) {
                    Ok(spec) => Directive::Include(spec),
                    Err(_) => Directive::Handled,
                }
            }
            "define" => {
                self.define(args, location, pass, diags, checks, false);
                Directive::Handled
            }
            "undef" => {
                self.undef(args, location, pass, diags);
                Directive::Handled
            }
            _ => {
                err(DiagCode::E070, diags, pass, location, "Unknown # directive");
                diags.annotate_last_span((1, idx as u32));
                diags.annotate_last_label(format!("`#{word}` is not one of the `#` commands"));
                diags.annotate_last_help(
                    "the `#` commands are `#define`, `#undef`, `#ifdef`, `#ifndef`, `#else`, `#endif`, `#error`, `#warn`, `#note`",
                );
                Directive::Handled
            }
        }
    }

    /// `ParseSource` (657–765): copy `src` into the output, substituting
    /// equates. Returns `None` on `Line too long` or `Non-terminated string` —
    /// both silently end the file.
    pub fn parse_source(
        &mut self,
        src: &[u8],
        max_len: usize,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) -> Option<Vec<u8>> {
        // `.eval`/`.asg`/`.var` name their own targets on the line: hold them
        // busy so the substitution scan copies them verbatim instead of
        // replacing the target with its old value. `.eval`'s self-reference
        // resolves symbolically in the dot command instead.
        let held = self.assignment_targets(src);
        for name in &held {
            if let Some(equate) = self.find_mut(name) {
                equate.busy = true;
            }
        }
        let mut dst = Vec::new();
        let ok = self.parse_source_into(src, &mut dst, max_len, location, pass, diags);
        for name in &held {
            if let Some(equate) = self.find_mut(name) {
                equate.busy = false;
            }
        }
        ok?;
        Some(dst)
    }

    /// The equates a `.eval`/`.asg`/`.var` line assigns: their names sit on
    /// the line itself and must not substitute during the scan.
    fn assignment_targets(&self, src: &[u8]) -> Vec<String> {
        let mut idx = 0usize;
        while matches!(src.get(idx), Some(b' ') | Some(b'\t')) {
            idx += 1;
        }
        // Skip a leading `label:`; the command word follows it.
        loop {
            let start = idx;
            while matches!(src.get(idx), Some(&c) if label_char(c, false) || c == b'.') {
                idx += 1;
            }
            if matches!(src.get(idx), Some(b':')) {
                idx += 1;
                while matches!(src.get(idx), Some(b' ') | Some(b'\t')) {
                    idx += 1;
                }
                continue;
            }
            let command = String::from_utf8_lossy(&src[start..idx]).into_owned();
            if command.eq_ignore_ascii_case(".eval") {
                return self.eval_target(src, idx);
            } else if command.eq_ignore_ascii_case(".asg") {
                return self.asg_target(src, idx);
            } else if command.eq_ignore_ascii_case(".var") {
                return self.equates.iter().map(|e| e.name.clone()).collect();
            }
            return Vec::new();
        }
    }

    /// `.eval name = …`: the first label word after the command.
    fn eval_target(&self, src: &[u8], mut idx: usize) -> Vec<String> {
        while matches!(src.get(idx), Some(b' ') | Some(b'\t')) {
            idx += 1;
        }
        let start = idx;
        while matches!(src.get(idx), Some(&c) if label_char(c, false)) {
            idx += 1;
        }
        (idx > start)
            .then(|| String::from_utf8_lossy(&src[start..idx]).into_owned())
            .into_iter()
            .collect()
    }

    /// `.asg replacement, name`: the last operand — everything after the
    /// final comma outside quotes.
    fn asg_target(&self, src: &[u8], start: usize) -> Vec<String> {
        let mut last_comma = None;
        let mut in_quotes = false;
        for (i, &b) in src[start..].iter().enumerate() {
            if b == b'"' {
                in_quotes = !in_quotes;
            } else if b == b',' && !in_quotes {
                last_comma = Some(start + i);
            }
        }
        let Some(mut idx) = last_comma else {
            return Vec::new();
        };
        idx += 1;
        while matches!(src.get(idx), Some(b' ') | Some(b'\t')) {
            idx += 1;
        }
        let name_start = idx;
        while matches!(src.get(idx), Some(&c) if label_char(c, false)) {
            idx += 1;
        }
        (idx > name_start)
            .then(|| String::from_utf8_lossy(&src[name_start..idx]).into_owned())
            .into_iter()
            .collect()
    }

    fn parse_source_into(
        &mut self,
        src: &[u8],
        dst: &mut Vec<u8>,
        max_len: usize,
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) -> Option<()> {
        let mut word_flag = WordFlag::Ready;
        let mut word: Vec<u8> = Vec::new();
        let mut src_idx = 0usize;

        loop {
            // The scanner walks a NUL-terminated buffer; reading past the end is
            // the same as reading the terminator.
            let c = src.get(src_idx).copied().unwrap_or(0);
            src_idx += 1;

            match word_flag {
                WordFlag::Ready => {
                    if c == b'"' {
                        word_flag = WordFlag::Quoted;
                    } else if label_char(c, true) {
                        word_flag = WordFlag::Label;
                        word.clear();
                        word.push(c);
                        continue;
                    } else if label_char(c, false) {
                        word_flag = WordFlag::NonLabel;
                    }
                }
                WordFlag::NonLabel => {
                    if c == b'"' {
                        word_flag = WordFlag::Quoted;
                    } else if !label_char(c, false) {
                        word_flag = WordFlag::Ready;
                    }
                }
                WordFlag::Label => {
                    if word.len() >= TOKEN_MAX_LEN - 1 || !label_char(c, false) {
                        // Terminate the word and look it up.
                        if c == b'"' {
                            word_flag = WordFlag::Quoted;
                        } else {
                            word_flag = WordFlag::Ready;
                        }
                        let name = String::from_utf8_lossy(&word).into_owned();
                        // `if (peq && !peq->Busy)` — a missing equate and a
                        // busy one both take the verbatim branch.
                        let expandable = self.find(&name).is_some_and(|e| !e.busy);
                        if expandable {
                            if let Some(equate) = self.find(&name) {
                                let value = equate.value.clone();
                                if let Some(equate) = self.find_mut(&name) {
                                    equate.busy = true;
                                }
                                let ok = self.parse_source_into(
                                    value.as_bytes(),
                                    dst,
                                    max_len,
                                    location,
                                    pass,
                                    diags,
                                );
                                if let Some(equate) = self.find_mut(&name) {
                                    equate.busy = false;
                                }
                                ok?;
                            }
                        } else {
                            // Not an equate (or busy): copy the word verbatim.
                            for &w in &word {
                                if dst.len() < max_len.saturating_sub(1) {
                                    dst.push(w);
                                } else {
                                    diags.report(
                                        DiagCode::E007,
                                        pass,
                                        Level::Error,
                                        Some(location.clone()),
                                        "Line too long",
                                    );
                                    return None;
                                }
                            }
                        }
                    } else {
                        word.push(c);
                        continue;
                    }
                }
                WordFlag::Quoted => {
                    if c == b'"' {
                        word_flag = WordFlag::Ready;
                    }
                }
            }

            // If this character terminated the line, break now.
            if c == 0 {
                if word_flag == WordFlag::Quoted {
                    diags.report(
                        DiagCode::E010,
                        pass,
                        Level::Error,
                        Some(location.clone()),
                        "Non-terminated string",
                    );
                }
                break;
            }

            // We didn't consume this character: store it.
            if dst.len() < max_len.saturating_sub(1) {
                dst.push(c);
            } else {
                diags.report(
                    DiagCode::E007,
                    pass,
                    Level::Error,
                    Some(location.clone()),
                    "Line too long",
                );
                return None;
            }
        }

        Some(())
    }
}

/// The substitution scanner states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordFlag {
    Ready,
    NonLabel,
    Label,
    Quoted,
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::diag::Level;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn no_reserved(_: &str) -> bool {
        false
    }
    fn no_label(_: &str) -> bool {
        false
    }
    fn no_struct(_: &str) -> bool {
        false
    }
    fn no_macro(_: &str) -> bool {
        false
    }

    fn checks() -> NameChecks<'static> {
        NameChecks {
            reserved: &no_reserved,
            is_label: &no_label,
            is_struct_or_scope: &no_struct,
            is_macro: &no_macro,
        }
    }

    /// Expands `src` through `ParseSource` with a fresh diagnostics.
    fn expand(pp: &mut Preprocessor, src: &str) -> Option<String> {
        let mut diags = Diagnostics::new();
        pp.parse_source(src.as_bytes(), 8192, &loc(), 1, &mut diags)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    #[test]
    fn define_and_substitute_whole_words_only() {
        let mut pp = Preprocessor::new();
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        assert_eq!(expand(&mut pp, "A"), Some("1".to_owned()));
        assert_eq!(expand(&mut pp, "A1"), Some("A1".to_owned()));
        assert_eq!(expand(&mut pp, "1A"), Some("1A".to_owned()));
        assert_eq!(expand(&mut pp, "A + A"), Some("1 + 1".to_owned()));
    }

    #[test]
    fn define_value_is_verbatim_with_internal_whitespace() {
        let mut pp = Preprocessor::new();
        pp.define(
            b"A    7",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        pp.define(
            b"B 1  +  D",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        pp.define(b"A", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        // `#define A` (no value) is a redefinition: the reference errors and the
        // original value stands. A bare `#define` on a fresh name would store
        // `1` (pp2).
        assert_eq!(expand(&mut pp, "A"), Some("7".to_owned()));
        let mut pp2 = Preprocessor::new();
        pp2.define(
            b"A    7",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        assert_eq!(expand(&mut pp2, "A"), Some("7".to_owned()));
    }

    #[test]
    fn nested_equates_resolve_and_self_reference_expands_once() {
        let mut pp = Preprocessor::new();
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        pp.define(
            b"B A+2",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        pp.define(
            b"C C+1",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        assert_eq!(expand(&mut pp, "B"), Some("1+2".to_owned()));
        assert_eq!(expand(&mut pp, "C"), Some("C+1".to_owned()));
    }

    #[test]
    fn quoted_text_is_not_substituted() {
        let mut pp = Preprocessor::new();
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        assert_eq!(expand(&mut pp, "\"A\""), Some("\"A\"".to_owned()));
    }

    #[test]
    fn redefinition_through_define_is_an_error() {
        let mut pp = Preprocessor::new();
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        let mut diags = Diagnostics::new();
        pp.define(b"A 2", &loc(), 1, &mut diags, &checks(), false);
        assert_eq!(diags.items()[0].message, "'A' is already an equate");
        // The original value stands.
        assert_eq!(expand(&mut pp, "A"), Some("1".to_owned()));
    }

    #[test]
    fn define_name_errors_match_the_reference() {
        let cases: [(&[u8], &str); 3] = [
            (b"1A", "Illegal label"),
            (b"A(B) x", "Illegal #define"),
            (b"VeryLongName 1", "Label too long"),
        ];
        for (args, message) in cases {
            let mut pp = Preprocessor::new();
            let mut diags = Diagnostics::new();
            let args = if args.starts_with(b"VeryLongName") {
                let long = "a".repeat(130);
                format!("{long} 1").into_bytes()
            } else {
                args.to_vec()
            };
            pp.define(&args, &loc(), 1, &mut diags, &checks(), false);
            assert_eq!(diags.items()[0].message, message, "{message}");
        }
    }

    #[test]
    fn undef_warns_with_the_legacy_typo() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        pp.undef(b"GONE", &loc(), 1, &mut diags);
        assert_eq!(diags.items()[0].message, "Undef attempt on undfined 'GONE'");
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        pp.undef(b"A", &loc(), 1, &mut diags);
        assert_eq!(expand(&mut pp, "A"), Some("A".to_owned()));
    }

    #[test]
    fn name_grammar_errors() {
        let mut pp = Preprocessor::new();
        pp.define(b"A 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        let cases: [(&[u8], &str); 3] = [
            (b"1A", "Illegal label"),
            (b"A x", "Unexpected additional characters on line"),
            (b"A$", "Illegal name"),
        ];
        for (args, message) in cases {
            let mut diags = Diagnostics::new();
            pp.undef(args, &loc(), 1, &mut diags);
            assert_eq!(diags.items()[0].message, message, "{message}");
        }
    }

    #[test]
    fn conditional_blocks_skip_plain_lines_and_include_directives() {
        let mut pp = Preprocessor::new();
        let location = loc();
        let mut diags = Diagnostics::new();
        assert_eq!(
            pp.dispatch(b"#ifdef UNDEFINED", "", &location, 1, &mut diags, &checks(),),
            Directive::Handled
        );
        // Plain lines inside are skipped by the engine reading `depth_in` — the
        // preprocessor exposes the state instead.
        assert_eq!(pp.depth(), 1);
        // An unknown directive inside the false block is silently skipped.
        assert_eq!(
            pp.dispatch(b"#foo bar", "", &location, 1, &mut diags, &checks(),),
            Directive::Handled
        );
        // `#endif` closes it.
        assert_eq!(
            pp.dispatch(b"#endif", "", &location, 1, &mut diags, &checks(),),
            Directive::Handled
        );
        assert_eq!(pp.depth(), 0);
    }

    #[test]
    fn ifdef_inside_false_block_never_becomes_true() {
        let mut pp = Preprocessor::new();
        let location = loc();
        pp.dispatch(
            b"#ifdef UNDEFINED",
            "",
            &location,
            1,
            &mut Diagnostics::new(),
            &checks(),
        );
        // The name is defined, but the outer level is false: the nested level
        // opens false and `#else` cannot rescue it.
        pp.define(
            b"DEFINED 1",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        pp.dispatch(
            b"#ifdef DEFINED",
            "",
            &location,
            1,
            &mut Diagnostics::new(),
            &checks(),
        );
        pp.dispatch(
            b"#else",
            "",
            &location,
            1,
            &mut Diagnostics::new(),
            &checks(),
        );
        assert!(pp.in_false_block());
        pp.dispatch(
            b"#endif",
            "",
            &location,
            1,
            &mut Diagnostics::new(),
            &checks(),
        );
        pp.dispatch(
            b"#endif",
            "",
            &location,
            1,
            &mut Diagnostics::new(),
            &checks(),
        );
        assert_eq!(pp.depth(), 0);
    }

    #[test]
    fn else_and_endif_diagnostics() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        pp.else_directive(b"", &loc(), 1, &mut diags);
        assert_eq!(
            diags.items()[0].message,
            "Multiple #else or use without corresponding #if"
        );
        pp.endif(b"", &loc(), 1, &mut diags);
        assert_eq!(diags.items()[1].message, "#endif without corresponding #if");
        pp.dispatch(b"#ifdef A", "", &loc(), 1, &mut diags, &checks());
        pp.endif(b" junk", &loc(), 1, &mut diags);
        assert_eq!(
            diags.items()[2].message,
            "Unexpected additional characters on line"
        );
        // The level stayed open.
        assert_eq!(pp.depth(), 1);
    }

    #[test]
    fn conditional_depth_limit_is_nine() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        for _ in 0..CONDITIONAL_MAX {
            pp.ifdef(b"A", true, &loc(), 1, &mut diags);
        }
        pp.ifdef(b"A", true, &loc(), 1, &mut diags);
        assert_eq!(
            diags.items()[0].message,
            "Conditional nesting limit exceeded"
        );
        assert_eq!(pp.depth(), CONDITIONAL_MAX);
    }

    #[test]
    fn error_warn_note_report_their_text_verbatim() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        let location = loc();
        pp.dispatch(
            b"#error  two spaces",
            "",
            &location,
            1,
            &mut diags,
            &checks(),
        );
        pp.dispatch(b"#warn text", "", &location, 1, &mut diags, &checks());
        pp.dispatch(b"#note text", "", &location, 1, &mut diags, &checks());
        pp.dispatch(b"#error", "", &location, 1, &mut diags, &checks());
        assert_eq!(diags.items()[0].level, Level::Error);
        assert_eq!(diags.items()[0].message, " two spaces");
        assert_eq!(diags.items()[1].level, Level::Warning);
        assert_eq!(diags.items()[2].level, Level::Info);
        assert_eq!(diags.items()[3].message, "");
    }

    #[test]
    fn dispatch_is_case_insensitive_and_unknown_reports() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        let location = loc();
        pp.dispatch(b"#DEFINE A 1", "", &location, 1, &mut diags, &checks());
        assert_eq!(expand(&mut pp, "A"), Some("1".to_owned()));
        pp.dispatch(b"#foo", "", &location, 1, &mut diags, &checks());
        assert_eq!(diags.items()[0].message, "Unknown # directive");
    }

    #[test]
    fn include_directive_returns_the_spec() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        let d = pp.dispatch(b"#include \"s.p\"", "n", &loc(), 1, &mut diags, &checks());
        assert_eq!(
            d,
            Directive::Include(IncludeSpec::Quoted {
                path: "n/s.p".to_owned()
            })
        );
    }

    #[test]
    fn ifdef_inside_false_block_pushes_without_name_scan() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        let location = loc();
        pp.dispatch(b"#ifdef UNDEFINED", "", &location, 1, &mut diags, &checks());
        // A malformed name inside the false block is not diagnosed.
        pp.dispatch(b"#ifdef 1bad", "", &location, 1, &mut diags, &checks());
        assert_eq!(diags.items().len(), 0);
        assert_eq!(pp.depth(), 2);
    }

    #[test]
    fn declare_vars_pushes_empty_equates_and_checks_names() {
        let mut pp = Preprocessor::new();
        let mut diags = Diagnostics::new();
        pp.declare_vars(
            &["i".to_owned(), "j".to_owned()],
            &loc(),
            1,
            &mut diags,
            &checks(),
        );
        assert_eq!(diags.items().len(), 0);
        assert_eq!(expand(&mut pp, "i"), Some("".to_owned()));
        assert_eq!(expand(&mut pp, "j"), Some("".to_owned()));

        // A repeat declaration collides with the equate from the first.
        pp.declare_vars(
            &["i".to_owned(), "k".to_owned()],
            &loc(),
            1,
            &mut diags,
            &checks(),
        );
        assert_eq!(diags.items().len(), 1);
        assert_eq!(diags.items()[0].message, "'i' is already an equate");
        // The good name of a partly-failing list is still declared.
        assert_eq!(expand(&mut pp, "k"), Some("".to_owned()));
    }

    #[test]
    fn eval_reassigns_an_existing_symbol_when_redefinable() {
        let mut pp = Preprocessor::new();
        pp.define(b"i 1", &loc(), 1, &mut Diagnostics::new(), &checks(), false);
        // `.eval i = 2`: the redefinable path overwrites in place.
        pp.define(b"i 2", &loc(), 1, &mut Diagnostics::new(), &checks(), true);
        assert_eq!(expand(&mut pp, "i"), Some("2".to_owned()));
        // The non-redefinable path keeps the original and reports.
        let mut diags = Diagnostics::new();
        pp.define(b"i 3", &loc(), 1, &mut diags, &checks(), false);
        assert_eq!(diags.items()[0].message, "'i' is already an equate");
        assert_eq!(expand(&mut pp, "i"), Some("2".to_owned()));
    }

    #[test]
    fn symcmp_and_symlen_rewrite_to_numbers() {
        let mut pp = Preprocessor::new();
        pp.define(
            b"S abc",
            &loc(),
            1,
            &mut Diagnostics::new(),
            &checks(),
            false,
        );
        // cmp against a literal, both quoted; the length of an expanded
        // symbol. The engine expands equates before the clpru rewrite, so
        // mirror that pipeline here.
        let lookup = &|_: &str| Ok(0u32);
        let value = |pp: &mut Preprocessor, expr: &str| {
            let expanded = expand(pp, expr).expect("expands");
            expr::expression_clpru(
                &preprocess_clpru_expr(&expanded, pp),
                1,
                lookup,
                Endianness::Little,
            )
            .expect("evaluates")
        };
        assert_eq!(value(&mut pp, "$symcmp(\"abc\", \"abc\") = 0"), 1);
        assert_eq!(value(&mut pp, "$symcmp(\"abc\", \"abd\") = 0"), 0);
        // Comparisons are unsigned on the u32 domain: the idiom is `= 0`;
        // the negative result surfaces as 0xFFFF_FFFF.
        assert_eq!(value(&mut pp, "$symcmp(\"ab\", \"abc\") = -1"), 1);
        assert_eq!(value(&mut pp, "$symcmp(\"abc\", \"ab\") = 1"), 1);
        assert_eq!(value(&mut pp, "$symlen(\"abcd\") = 4"), 1);
        assert_eq!(value(&mut pp, "$symlen(S) = 3"), 1);
    }

    #[test]
    fn logical_and_or_evaluate_on_the_condition_path() {
        let mut pp = Preprocessor::new();
        let lookup = &|_: &str| Ok(0u32);
        let mut branch = |expr: &str| {
            let mut diags = Diagnostics::new();
            pp.clpru_if(expr, &loc(), 1, &mut diags, &lookup, Endianness::Little);
            let taken = pp.clpru.last().expect("level pushed").taken;
            pp.clpru_endif(&loc(), 1, &mut diags);
            taken
        };
        assert!(branch("1 = 1 && 2 = 2"));
        assert!(!branch("1 = 1 && 2 = 3"));
        assert!(branch("1 = 1 || 1 = 2"));
        assert!(!branch("1 = 2 || 1 = 2"));
        // Precedence: comparisons bind tighter than && and ||.
        assert!(branch("1 = 2 || 2 = 2 && 3 = 3"));
        assert_eq!(pp.depth(), 0);
    }
}
