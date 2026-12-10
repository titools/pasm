//! Macro definition and expansion.
//!
//! Exactly three directives exist: `.macro Name` ([`Macros::macro_start`],
//! which reads the body itself), `.mparam p[, q=default]…` (inside the body)
//! and `.endm`. A macro is invoked by its name as term 0 of a line;
//! [`Macros::macro_body_line`] rewrites one stored line at a time —
//! whole-token, case-sensitive substitution of parameter names and mangled
//! body labels — and hands the result back through the caller's line
//! processor, which may invoke further macros, exactly as the C re-enters
//! `ProcessSourceLine` → `ProcessMacro`. The table lives for one pass:
//! [`Macros::cleanup`] runs after every pass, resetting `MacroId`.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::srcline::{self, SRC_FLG_DOTCMD1, SRC_FLG_LABEL};
use crate::structs::NameFlags;

/// The macro-name bound, shared with the term bound.
const MACRO_NAME_LEN: usize = 128;
/// The macro-argument cap. Raised from the pasm 0.87's 8 by
/// `clpru-conditional`: the TI `icss_program_flow_macros.inc` macros carry
/// up to 14 parameters (`m_prgm_flow_jump_on_intr`).
pub const MACRO_MAX_ARGS: usize = 16;
/// The macro body line cap.
pub const MACRO_MAX_LINES: usize = 128;
/// The 256-byte expansion-line bound.
pub const MACRO_LINE_MAX: usize = 256;
/// The body label cap.
pub const MACRO_MAX_LABELS: usize = 32;

/// The unit failure of the macro entry points: every diagnostic is already
/// on `diags`, so the error carries nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroError;

/// One macro record. Fields that
/// are fixed-size counters in the C are `Vec` lengths here.
#[derive(Debug, Clone)]
pub struct Macro {
    /// The name, case-sensitive (`MacroFind` uses `strcmp`).
    name: String,
    /// `InUse`: set while being defined or expanded.
    in_use: bool,
    /// `Id`, the definition-order counter feeding label mangling.
    id: u32,
    /// `Arguments`: all parameters.
    arguments: usize,
    /// `Required`: parameters without a default.
    required: usize,
    /// `Expands`: bumped before each expansion; mangling uses the new value.
    expands: u32,
    /// `Code`: stored body lines, post-preprocessor, at most 128.
    code: Vec<Vec<u8>>,
    /// `LineNumbers`: the defining physical line per stored body line.
    line_numbers: Vec<u32>,
    /// `ArgName`: parameter names, at most 8.
    arg_names: Vec<String>,
    /// `ArgDefault`: defaults, `""` when absent.
    arg_defaults: Vec<String>,
    /// `LableName` (sic): body labels, at most 32.
    label_names: Vec<String>,
    /// `SourceName`: the defining file's basename, for the cross-file form of
    /// the `(While expanding …)` diagnostic. The reference `strncpy` into a
    /// 64-byte buffer is a "Not reproduced" row: the full name is kept.
    source_name: String,
}

/// The macro table: one pass's definitions, newest at the head like the C's
/// push-front list.
#[derive(Debug, Default)]
pub struct Macros {
    list: Vec<Macro>,
    id_counter: u32,
}

/// A macro being defined: its index in the table. The engine feeds the body
/// lines between [`Macros::macro_start`] and `BodyOutcome::End`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroHandle(usize);

/// A macro invocation in flight: [`Macros::expansion_start`] created it,
/// the engine walks the rewritten lines to the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionHandle(usize);

/// What one body line did (`MacroEnter`'s loop-body classification).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyOutcome {
    /// The line was consumed or stored — read the next one.
    Continue,
    /// `.endm`: the definition is complete.
    End,
}

/// Reports `message` at `location`.
fn report_error(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
}

fn report_error_labelled(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
    label: &str,
    help: Option<&str>,
) {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
    diags.annotate_last_label(label);
    if let Some(help) = help {
        diags.annotate_last_help(help);
    }
}

impl Macros {
    /// `MacroInit`: an empty table with `MacroId = 0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Is there a macro with this exact name
    /// exists.
    #[must_use]
    pub fn check_macro(&self, name: &str) -> bool {
        self.macro_find(name).is_some()
    }

    /// Head-to-tail scan, i.e. newest
    /// first.
    fn macro_find(&self, name: &str) -> Option<&Macro> {
        self.list.iter().rev().find(|m| m.name == name)
    }

    /// Drops everything and resets the id counter.
    pub fn cleanup(&mut self) {
        self.list.clear();
        self.id_counter = 0;
    }

    /// The macro-side name checks: the caller's
    /// external flags first, in the C's order — reserved, label, equate,
    /// struct — then this module's own list. Reports and returns false on a
    /// hit.
    fn check_name(
        &self,
        name: &str,
        flags: NameFlags,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> bool {
        if flags.is_reserved {
            report_error(
                DiagCode::E018,
                diags,
                pass,
                location,
                format!("Illegal use of reserved word '{name}'"),
            );
            return false;
        }
        if flags.is_label {
            report_error(
                DiagCode::E081,
                diags,
                pass,
                location,
                format!("'{name}' is already a label"),
            );
            return false;
        }
        if flags.is_equate {
            report_error(
                DiagCode::E082,
                diags,
                pass,
                location,
                format!("'{name}' is already an equate"),
            );
            return false;
        }
        if flags.is_struct_or_scope {
            report_error(
                DiagCode::E083,
                diags,
                pass,
                location,
                format!("'{name}' is already a structure or scope"),
            );
            return false;
        }
        if self.check_macro(name) {
            report_error(
                DiagCode::E084,
                diags,
                pass,
                location,
                format!("'{name}' is already a macro"),
            );
            return false;
        }
        true
    }

    /// `MacroEnter`'s head — `MacroCreate` plus the record push with `InUse`
    /// set (429–465, 447). The engine feeds the body through
    /// [`Macros::macro_body_line`] until it returns [`BodyOutcome::End`];
    /// an aborted definition leaves the record `InUse` and unusable,
    /// discarded at end of pass.
    ///
    /// # Errors
    /// The V0 gate, a `CheckName` collision or a name of 128+ bytes — all
    /// reported through `diags`.
    pub fn macro_start(
        &mut self,
        name: &str,
        flags: NameFlags,
        invocation_location: &Location,
        pass: u8,
        core: u8,
        diags: &mut Diagnostics,
    ) -> Result<MacroHandle, MacroError> {
        if core == 0 {
            report_error(
                DiagCode::E020,
                diags,
                pass,
                invocation_location,
                ".macro is illegal with the specified core version".to_owned(),
            );
            return Err(MacroError);
        }
        if !self.check_name(name, flags, pass, invocation_location, diags) {
            return Err(MacroError);
        }
        if name.len() >= MACRO_NAME_LEN {
            report_error(
                DiagCode::E088,
                diags,
                pass,
                invocation_location,
                "Macro name too long".to_owned(),
            );
            return Err(MacroError);
        }

        // `MacroCreate` (429–465).
        let id = self.id_counter;
        self.id_counter += 1;
        self.list.push(Macro {
            name: name.to_owned(),
            in_use: true,
            id,
            arguments: 0,
            required: 0,
            expands: 0,
            code: Vec::new(),
            line_numbers: Vec::new(),
            arg_names: Vec::new(),
            arg_defaults: Vec::new(),
            label_names: Vec::new(),
            source_name: invocation_location.file.clone(),
        });
        Ok(MacroHandle(self.list.len() - 1))
    }

    /// One body line — `MacroEnter`'s loop body (145–200). The engine hands
    /// over one already-preprocessed line; this classifies it: a label, a
    /// `.mparam` operand list, a rejected nested `.macro`, a silently
    /// dropped dot command, or a stored code line.
    pub fn macro_body_line(
        &mut self,
        handle: MacroHandle,
        src: &[u8],
        location: &Location,
        pass: u8,
        diags: &mut Diagnostics,
    ) -> BodyOutcome {
        let index = handle.0;
        let Some(sl) = srcline::parse_source_line(src, pass, location, diags) else {
            return BodyOutcome::Continue;
        };

        // Check for a label. At the 32-label cap the label is dropped but
        // the rest of the line is still processed.
        if sl.flags & SRC_FLG_LABEL != 0 {
            if self.list[index].label_names.len() == MACRO_MAX_LABELS {
                report_error(
                    DiagCode::E089,
                    diags,
                    pass,
                    location,
                    "Macro contains too many labels".to_owned(),
                );
            } else {
                let label = String::from_utf8_lossy(&sl.label).into_owned();
                self.list[index].label_names.push(label);
            }
        }

        // Check for a macro-related dot command (case-insensitive). Every
        // other dot command takes this `if` branch and falls out of all
        // three arms: the line is dropped without a diagnostic.
        if sl.terms != 0 && sl.flags & SRC_FLG_DOTCMD1 != 0 {
            let command = sl.term[0].to_ascii_lowercase();
            if command == b".mparam" {
                if sl.terms == 1 {
                    report_error(
                        DiagCode::E090,
                        diags,
                        pass,
                        location,
                        "Expected at least 1 parameter on .mparam".to_owned(),
                    );
                    return BodyOutcome::Continue;
                }
                for term in &sl.term[1..sl.terms] {
                    self.macro_add_arg(index, term, pass, location, diags);
                }
                return BodyOutcome::Continue;
            } else if command == b".macro" {
                report_error(
                    DiagCode::E087,
                    diags,
                    pass,
                    location,
                    "Macro definitions may not be nested",
                );
                diags.annotate_last_help("close the outer macro with `.endm` first");
                return BodyOutcome::Continue;
            } else if command == b".endm" {
                self.list[index].in_use = false;
                return BodyOutcome::End;
            }
            // clpru conditionals evaluate per expansion, after the parameter
            // substitution: store them like plain code lines
            // (`clpru-conditional`). Any other dot command: dropped, no
            // diagnostic, no store.
            else if !matches!(&command[..], b".if" | b".elseif" | b".else" | b".endif") {
                return BodyOutcome::Continue;
            }
        }
        // Store the line verbatim with its defining line number.
        if self.list[index].code.len() == MACRO_MAX_LINES {
            report_error(
                DiagCode::E091,
                diags,
                pass,
                location,
                "Macro line count exceeded".to_owned(),
            );
            return BodyOutcome::Continue;
        }
        self.list[index].code.push(src.to_vec());
        self.list[index].line_numbers.push(location.line);
        BodyOutcome::Continue
    }

    /// `MacroAddArg` (475–553): parse one `.mparam` operand — `name` or
    /// `name=default`. The C return value is ignored by the caller; failures
    /// are reported and leave `arguments` untouched, so the next operand
    /// overwrites the slot.
    fn macro_add_arg(
        &mut self,
        index: usize,
        arg_text: &[u8],
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) {
        // The `-z` trace prints before validation, so it appears for an
        // operand that then fails.
        tracing::debug!(
            operand = String::from_utf8_lossy(arg_text).as_ref(),
            "macro parameter"
        );

        if self.list[index].arg_names.len() == MACRO_MAX_ARGS {
            report_error_labelled(
                DiagCode::E098,
                diags,
                pass,
                location,
                "Too many macro arguments".to_owned(),
                &format!("a macro body declares at most {MACRO_MAX_ARGS} parameters"),
                None,
            );
            return;
        }

        let mut sidx = 0usize;
        while matches!(arg_text.get(sidx), Some(b' ' | b'\t')) {
            sidx += 1;
        }
        let mut name = Vec::new();
        while !matches!(arg_text.get(sidx), None | Some(b' ' | b'\t' | b'=')) {
            let c = arg_text[sidx];
            if name.len() == MACRO_NAME_LEN {
                report_error(
                    DiagCode::E092,
                    diags,
                    pass,
                    location,
                    "Macro argument name too long".to_owned(),
                );
                return;
            }
            let ok = if name.is_empty() {
                srcline::label_char(c, true)
            } else {
                srcline::label_char(c, false)
            };
            if !ok {
                report_error(
                    DiagCode::E093,
                    diags,
                    pass,
                    location,
                    "Illegal character in macro argument name".to_owned(),
                );
                return;
            }
            name.push(c);
            sidx += 1;
        }
        if name.is_empty() {
            Self::marg_syntax(arg_text, sidx, pass, location, diags);
            return;
        }
        let name = String::from_utf8_lossy(&name).into_owned();

        // Verify no duplicate naming (case-sensitive).
        if let Some(earlier) = self.list[index]
            .arg_names
            .iter()
            .find(|existing| **existing == name)
        {
            report_error(
                DiagCode::E095,
                diags,
                pass,
                location,
                format!("Duplicate macro argument name '{earlier}'"),
            );
            return;
        }

        // Scan in the default value (if any).
        while matches!(arg_text.get(sidx), Some(b' ' | b'\t')) {
            sidx += 1;
        }

        if arg_text.get(sidx) == Some(&b'=') {
            sidx += 1;
            while matches!(arg_text.get(sidx), Some(b' ' | b'\t')) {
                sidx += 1;
            }
            let mut default = Vec::new();
            while !matches!(arg_text.get(sidx), None | Some(b' ' | b'\t' | b'=')) {
                let c = arg_text[sidx];
                if default.len() == MACRO_NAME_LEN {
                    report_error(
                        DiagCode::E096,
                        diags,
                        pass,
                        location,
                        "Macro argument value too long".to_owned(),
                    );
                    return;
                }
                if !srcline::label_char(c, false) && c != b'.' {
                    // The bad byte stays at `sidx`, like the C's goto.
                    Self::marg_syntax(arg_text, sidx, pass, location, diags);
                    return;
                }
                default.push(c);
                sidx += 1;
            }
            if default.is_empty() {
                Self::marg_syntax(arg_text, sidx, pass, location, diags);
                return;
            }
            self.list[index]
                .arg_defaults
                .push(String::from_utf8_lossy(&default).into_owned());
            self.list[index].arg_names.push(name);
            self.list[index].arguments += 1;
        } else {
            // A required parameter; optionals must come last.
            if self.list[index].arguments > self.list[index].required {
                report_error_labelled(
                    DiagCode::E097,
                    diags,
                    pass,
                    location,
                    "Optional macro arguments must be listed last".to_owned(),
                    "this `?` parameter is followed by a required one",
                    Some("list the optional `?` parameters after the required ones"),
                );
                return;
            }
            self.list[index].arg_defaults.push(String::new());
            self.list[index].arg_names.push(name);
            self.list[index].arguments += 1;
            self.list[index].required += 1;
        }

        if arg_text.get(sidx).is_some() {
            Self::marg_syntax(arg_text, sidx, pass, location, diags);
        }
    }

    /// The `MARG_SYNTAX` tail: `"Syntax error in macro argument '%s' around
    /// character %d"`, 1-based position.
    fn marg_syntax(
        arg_text: &[u8],
        sidx: usize,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) {
        report_error(
            DiagCode::E099,
            diags,
            pass,
            location,
            format!(
                "Syntax error in macro argument '{}' around character {}",
                String::from_utf8_lossy(arg_text),
                sidx + 1
            ),
        );
    }

    /// `ProcessMacro`'s head (215–254): find the macro, reject recursion
    /// (direct and indirect), check the argument counts, then `Expands++`
    /// and `InUse = 1`. The engine drives the expansion from here.
    ///
    /// # Errors
    /// Not found (silently — the dispatch checked), recursion, or an
    /// argument-count failure — all reported through `diags`.
    pub fn expansion_start(
        &mut self,
        terms: &[Vec<u8>],
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<ExpansionHandle, MacroError> {
        let term_cnt = terms.len();
        let name = String::from_utf8_lossy(&terms[0]).into_owned();
        let Some(index) = self.list.iter().rposition(|m| m.name == name) else {
            return Err(MacroError);
        };

        // Recursion: a nested invocation keeps the outer record's `InUse`
        // set.
        if self.list[index].in_use {
            report_error(
                DiagCode::E094,
                diags,
                pass,
                location,
                format!("Illegal recursive use of macro '{name}'"),
            );
            return Err(MacroError);
        }
        // Fewer arguments than parameters is not an error: the unsupplied
        // parameters expand to their default or to an empty string, the
        // clpru rule the TI `icss_*.inc` macros rely on. Only an excess is
        // rejected (the invocation count check).
        if self.list[index].arguments < term_cnt.saturating_sub(1) {
            report_error_labelled(
                DiagCode::E102,
                diags,
                pass,
                location,
                format!(
                    "Expected no more than {} arguments on '{name}'",
                    self.list[index].arguments
                ),
                &format!("this invocation passes {}", term_cnt.saturating_sub(1)),
                None,
            );
            return Err(MacroError);
        }

        self.list[index].expands += 1;
        self.list[index].in_use = true;
        Ok(ExpansionHandle(index))
    }

    /// The number of rewritten lines the engine must process.
    #[must_use]
    pub fn expansion_len(&self, handle: ExpansionHandle) -> usize {
        self.list[handle.0].code.len()
    }

    /// `ProcessMacro`'s rewriting scanner (248–316) for body line `cidx`:
    /// whole-token substitution of parameters and mangled labels. `None`
    /// means the expansion failed (`D11`/`D12`, already reported) — the
    /// engine aborts the invocation.
    pub fn expansion_line(
        &mut self,
        handle: ExpansionHandle,
        cidx: usize,
        terms: &[Vec<u8>],
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Option<String> {
        let index = handle.0;
        let term_cnt = terms.len();
        let code_line = self.list[index].code[cidx].clone();
        let mut src: Vec<u8> = Vec::with_capacity(MACRO_LINE_MAX);
        let mut namebuf: Vec<u8> = Vec::new();
        let mut sidx = 0usize;

        loop {
            // Reads one past the NUL, like the C's `Code[cidx][sidx++]`.
            let c = code_line.get(sidx).copied().unwrap_or(0);
            sidx += 1;

            if namebuf.is_empty() {
                if srcline::label_char(c, true) {
                    namebuf.push(c);
                    continue;
                }
            } else if srcline::label_char(c, false) {
                // Check for name too long.
                if namebuf.len() == MACRO_NAME_LEN - 1 {
                    report_error(
                        DiagCode::E100,
                        diags,
                        pass,
                        location,
                        "Term too long in macro assembly text".to_owned(),
                    );
                    self.list[index].in_use = false;
                    return None;
                }
                namebuf.push(c);
                continue;
            } else {
                // This name is done: parameters first, then labels, then
                // the original text.
                let substitution = if let Some(i) = self.list[index]
                    .arg_names
                    .iter()
                    .position(|arg| arg.as_bytes() == namebuf)
                {
                    if i + 1 >= term_cnt {
                        self.list[index].arg_defaults[i].as_bytes().to_vec()
                    } else {
                        terms[i + 1].clone()
                    }
                } else if let Some(label) = self.list[index]
                    .label_names
                    .iter()
                    .find(|l| l.as_bytes() == namebuf)
                {
                    format!(
                        "_{}_{}_{}_",
                        label, self.list[index].id, self.list[index].expands
                    )
                    .into_bytes()
                } else {
                    namebuf.clone()
                };
                src.extend_from_slice(&substitution);
                namebuf.clear();
            }

            // Check for text too long. The C compares `== 255`; a single
            // substitution jumping past that is the "Not reproduced"
            // overflow — the contract fixes both as `Macro expansion too
            // long`.
            if src.len() >= MACRO_LINE_MAX - 1 {
                report_error(
                    DiagCode::E101,
                    diags,
                    pass,
                    location,
                    "Macro expansion too long",
                );
                self.list[index].in_use = false;
                return None;
            }
            src.push(c);
            if c == 0 {
                break;
            }
        }

        let expanded_len = src.iter().position(|&b| b == 0).unwrap_or(src.len());
        Some(String::from_utf8_lossy(&src[..expanded_len]).into_owned())
    }

    /// The `(While expanding …)` tail (320–334): the engine's line
    /// processing failed; report against the body line, cross-file aware.
    pub fn expansion_failed(
        &mut self,
        handle: ExpansionHandle,
        cidx: usize,
        expanded: &str,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) {
        let index = handle.0;
        let body_line = self.list[index].line_numbers[cidx];
        let message = format!(
            "(While expanding line {body_line} in macro '{}': ``{expanded}'')",
            self.list[index].name
        );
        if location.file == self.list[index].source_name {
            report_error(DiagCode::E139, diags, pass, location, message);
        } else {
            // Defined in another file: only this message carries the
            // defining `file:line`.
            let defining = Location {
                file: self.list[index].source_name.clone(),
                line: body_line,
            };
            report_error(DiagCode::E139, diags, pass, &defining, message);
        }
        self.list[index].in_use = false;
    }

    /// `ProcessMacro`'s success tail (337): `InUse = 0`.
    pub fn expansion_end(&mut self, handle: ExpansionHandle) {
        self.list[handle.0].in_use = false;
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn loc_with(line: u32) -> Location {
        Location {
            file: "t.p".to_owned(),
            line,
        }
    }

    fn flags() -> NameFlags {
        NameFlags::default()
    }

    /// Defines a macro: `macro_start`, the body lines, `.endm`. Panics on
    /// failure — every caller asserts the definition succeeds.
    fn define(macros: &mut Macros, name: &str, body: &[&str], line: u32) {
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start(name, flags(), &loc_with(line), 1, 1, &mut diags)
            .expect("macro_start");
        for text in body {
            let outcome =
                macros.macro_body_line(handle, text.as_bytes(), &loc_with(line), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue, "{text}");
        }
        let outcome = macros.macro_body_line(handle, b".endm", &loc_with(line), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::End);
    }

    /// Expands one invocation; every rewritten line is handed to the
    /// collector, optionally failing at `fail_at`.
    fn expand(
        macros: &mut Macros,
        terms: &[&str],
        fail_at: Option<&str>,
    ) -> (bool, Vec<String>, Vec<String>) {
        let owned: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let location = loc();
        let mut diags = Diagnostics::new();
        let Ok(handle) = macros.expansion_start(&owned, 1, &location, &mut diags) else {
            let messages = diags.items().iter().map(|d| d.message.clone()).collect();
            return (false, Vec::new(), messages);
        };
        let mut seen = Vec::new();
        for cidx in 0..macros.expansion_len(handle) {
            let Some(expanded) =
                macros.expansion_line(handle, cidx, &owned, 1, &location, &mut diags)
            else {
                let messages = diags.items().iter().map(|d| d.message.clone()).collect();
                return (false, seen, messages);
            };
            if Some(expanded.as_str()) == fail_at {
                macros.expansion_failed(handle, cidx, &expanded, 1, &location, &mut diags);
                let messages = diags.items().iter().map(|d| d.message.clone()).collect();
                return (false, seen, messages);
            }
            seen.push(expanded);
        }
        macros.expansion_end(handle);
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (true, seen, messages)
    }

    #[test]
    fn a_body_is_stored_verbatim_until_endm() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["ADD R1, R2", "NOP"], 3);
        assert!(macros.check_macro("M"));
        assert!(!macros.check_macro("m"));
        let (ok, seen, _messages) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["ADD R1, R2", "NOP"]);
    }

    #[test]
    fn parameters_substitute_whole_tokens_only() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        for text in [".mparam b", "ADD R1.b, b, \"b\"", "JUMP 1b", "LDI b1, #1"] {
            let outcome =
                macros.macro_body_line(handle, text.as_bytes(), &loc_with(2), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue, "{text}");
        }
        let outcome = macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::End);
        let (ok, seen, _messages) = expand(&mut macros, &["M", "R7"], None);
        assert!(ok);
        // `b` matches, `b1` does not, `B` is case-sensitive, `1b` starts with
        // a digit; the inserted text is not rescanned.
        assert_eq!(
            seen,
            vec!["ADD R1.R7, R7, \"R7\"", "JUMP 1R7", "LDI b1, #1",]
        );
    }

    #[test]
    fn the_default_argument_is_used_when_the_term_is_missing() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        for text in [
            &b".mparam a, b=5".to_vec(),
            &b"LDI a, #5".to_vec(),
            &b"LDI b, #6".to_vec(),
        ] {
            let outcome = macros.macro_body_line(handle, text, &loc_with(2), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue);
        }
        let outcome = macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::End);
        // `a` supplied, `b` falls back to its default.
        let (ok, seen, _messages) = expand(&mut macros, &["M", "R1"], None);
        assert!(ok);
        assert_eq!(seen, vec!["LDI R1, #5", "LDI 5, #6"]);
    }

    #[test]
    fn body_labels_mangle_with_id_and_expansion_count() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["loop:", "JUMP loop", "x:"], 1);
        let (ok, seen, _messages) = expand(&mut macros, &["M"], None);
        assert!(ok);
        // Id 0, first expansion.
        assert_eq!(seen, vec!["_loop_0_1_:", "JUMP _loop_0_1_", "_x_0_1_:"]);
        // Second expansion bumps the count.
        let (ok, seen, _messages) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["_loop_0_2_:", "JUMP _loop_0_2_", "_x_0_2_:"]);
    }

    #[test]
    fn direct_recursion_is_detected_at_expansion_start() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["M"], 1);
        // The engine would re-enter on the expanded `M` line; the head
        // rejects the re-entry with the recursion message.
        let owned: Vec<Vec<u8>> = vec![b"M".to_vec()];
        let mut diags = Diagnostics::new();
        let Ok(handle) = macros.expansion_start(&owned, 1, &loc(), &mut diags) else {
            panic!("first entry must pass");
        };
        let second = macros.expansion_start(&owned, 1, &loc(), &mut diags);
        assert!(second.is_err());
        assert_eq!(
            diags.items()[0].message,
            "Illegal recursive use of macro 'M'"
        );
        macros.expansion_end(handle);
    }

    #[test]
    fn argument_count_errors_match_the_reference() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        // `.mparam a, b=5, c` — the optional-before-required error leaves
        // `c` unadded, so the record has exactly `a` (required) and `b`
        // (optional).
        for text in [&b".mparam a, b=5, c".to_vec(), &b"NOP".to_vec()] {
            macros.macro_body_line(handle, text, &loc_with(2), 1, &mut diags);
        }
        macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(
            messages,
            vec!["Optional macro arguments must be listed last"]
        );
        // Fewer arguments than parameters is not an error — the unsupplied
        // parameters expand to their defaults or to empty strings (the clpru
        // rule the TI `.inc` macros rely on).
        let none: Vec<Vec<u8>> = vec![b"M".to_vec()];
        let mut diags = Diagnostics::new();
        let handle = macros
            .expansion_start(&none, 1, &loc(), &mut diags)
            .expect("expands");
        macros.expansion_end(handle);
        assert!(diags.items().is_empty());
        let three: Vec<Vec<u8>> = vec![b"M".to_vec(), b"1".to_vec(), b"2".to_vec(), b"3".to_vec()];
        let mut diags = Diagnostics::new();
        macros.expansion_start(&three, 1, &loc(), &mut diags).err();
        assert_eq!(
            diags.items()[0].message,
            "Expected no more than 2 arguments on 'M'"
        );
    }

    #[test]
    fn a_failing_body_line_aborts_the_invocation() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP", "BADOP R1", "NOP"], 1);
        let (ok, seen, _) = expand(&mut macros, &["M"], Some("BADOP R1"));
        assert!(!ok);
        // The line after the failure is not expanded.
        assert_eq!(seen, vec!["NOP"]);
    }

    #[test]
    fn the_while_expanding_line_names_the_body_line() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP", "BADOP R1"], 5);
        let (_, _seen, messages) = expand(&mut macros, &["M"], Some("BADOP R1"));
        assert_eq!(
            messages,
            vec!["(While expanding line 5 in macro 'M': ``BADOP R1'')".to_owned()]
        );
    }

    #[test]
    fn mparam_syntax_and_order_errors_are_reported() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        macros.macro_body_line(handle, b".mparam a, b=5, c", &loc_with(2), 1, &mut diags);
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(
            messages,
            vec!["Optional macro arguments must be listed last"]
        );
    }

    #[test]
    fn mparam_syntax_error_positions_are_1_based() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        macros.macro_body_line(handle, b".mparam a=1=2", &loc_with(2), 1, &mut diags);
        assert_eq!(diags.items()[0].code, Some(DiagCode::E099));
        assert_eq!(
            diags.items()[0].message,
            "Syntax error in macro argument 'a=1=2' around character 4"
        );
    }

    #[test]
    fn an_empty_mparam_line_reports() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        macros.macro_body_line(handle, b".mparam", &loc_with(2), 1, &mut diags);
        assert_eq!(
            diags.items()[0].message,
            "Expected at least 1 parameter on .mparam"
        );
    }

    #[test]
    fn an_aborted_definition_leaves_the_record_in_use() {
        // EOF before `.endm`: the engine reports `Missing .endm on macro`
        // and never clears `InUse` — the record is unusable until cleanup.
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        // A second start with the same name collides through CheckName.
        let second = macros.macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags);
        assert!(second.is_err());
        assert_eq!(diags.items()[0].message, "'M' is already a macro");
    }

    #[test]
    fn v0_rejects_the_directive() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let _ = macros.macro_start("M", flags(), &loc(), 1, 0, &mut diags);
        assert_eq!(
            diags.items()[0].message,
            ".macro is illegal with the specified core version"
        );
    }

    #[test]
    fn nested_macro_and_other_dot_commands_are_dropped() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        for text in [".origin 0", ".macro N", "NOP"] {
            let outcome =
                macros.macro_body_line(handle, text.as_bytes(), &loc_with(2), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue, "{text}");
        }
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(messages, vec!["Macro definitions may not be nested"]);
        // The nested `.macro` is reported and dropped; the inner body lands
        // in the outer macro; the inner `.endm` closes the OUTER one.
        let outcome = macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::End);
        let (ok, seen, _messages) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["NOP"]);
        assert!(!macros.check_macro("N"));
    }

    #[test]
    fn cleanup_resets_the_table_and_the_id_counter() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP"], 1);
        macros.cleanup();
        assert!(!macros.check_macro("M"));
        // The next macro gets Id 0 again: mangling restarts.
        define(&mut macros, "N", &["l:", "JUMP l"], 1);
        let (ok, seen, _messages) = expand(&mut macros, &["N"], None);
        assert!(ok);
        assert_eq!(seen, vec!["_l_0_1_:", "JUMP _l_0_1_"]);
    }

    #[test]
    fn a_redefinition_collides_through_checkname() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP"], 1);
        let mut diags = Diagnostics::new();
        let _ = macros.macro_start("M", flags(), &loc(), 1, 1, &mut diags);
        assert_eq!(diags.items()[0].message, "'M' is already a macro");
    }

    #[test]
    fn a_term_of_128_bytes_reports_too_long() {
        // The reference: a body line whose only term is 128 bytes dies at
        // definition time (`Cmd/Opcode too long`, reported by
        // `ParseSourceLine`) and is skipped — the macro stays empty.
        let mut macros = Macros::new();
        let long = "n".repeat(128);
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        let outcome = macros.macro_body_line(handle, long.as_bytes(), &loc_with(2), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::Continue);
        assert_eq!(diags.items()[0].message, "Cmd/Opcode too long");
        macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        // The macro exists, but its body is empty: the invocation is a no-op.
        assert!(macros.check_macro("M"));
        let (ok, seen, _messages) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn the_d11_name_limit_is_reached_inside_a_stored_line() {
        // D11 fires on a 128-byte NAME, which source tokens can never carry
        // (`Parameter %d too long` caps terms at 127), so the unit reaches
        // into the stored body directly, the way a hand-written record could.
        let mut macros = Macros::new();
        define(&mut macros, "M", &["ADD n"], 1);
        let long = "n".repeat(128);
        let handle = {
            // Reach the record through a fresh definition-free path: the
            // private field is visible to this child module.
            let index = macros
                .list
                .iter()
                .rposition(|m| m.name == "M")
                .expect("present");
            macros.list[index].code[0] = format!("ADD {long}").into_bytes();
            ExpansionHandle(index)
        };
        let owned: Vec<Vec<u8>> = vec![b"M".to_vec()];
        let mut diags = Diagnostics::new();
        assert!(
            macros
                .expansion_line(handle, 0, &owned, 1, &loc(), &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items()[0].message,
            "Term too long in macro assembly text"
        );
    }

    #[test]
    fn an_expansion_of_255_bytes_is_too_long() {
        // 60 'n' bytes of text; each `a` contributes 100 'x' bytes, so the
        // second substitution pushes the expanded line past 254.
        let base = format!("{} a a", "n".repeat(60));
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("M", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("starts");
        macros.macro_body_line(handle, b".mparam a", &loc_with(2), 1, &mut diags);
        macros.macro_body_line(handle, base.as_bytes(), &loc_with(1), 1, &mut diags);
        macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        let arg = "x".repeat(100);
        let owned: Vec<Vec<u8>> = vec![b"M".to_vec(), arg.into_bytes()];
        let mut diags = Diagnostics::new();
        let Ok(handle) = macros.expansion_start(&owned, 1, &loc(), &mut diags) else {
            panic!("start failed");
        };
        assert!(
            macros
                .expansion_line(handle, 0, &owned, 1, &loc(), &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[0].message, "Macro expansion too long");
    }
    /// Unit pins for codes whose CLI provocations are blocked by earlier
    /// checks (limits above the line/token bounds). Each calls the site
    /// function directly.
    #[test]
    fn long_name_and_label_limits() {
        // A macro name >= MACRO_NAME_LEN is unreachable through the CLI
        // (the command word caps at 127), but the site guards it.
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let name = "m".repeat(MACRO_NAME_LEN);
        assert!(
            macros
                .macro_start(&name, flags(), &loc_with(1), 1, 1, &mut diags)
                .is_err()
        );
        assert_eq!(
            diags.items()[0].code,
            Some(DiagCode::E088),
            "{}",
            diags.items()[0].message
        );

        // 33 labels exceed MACRO_MAX_LABELS (32).
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("m", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("macro_start");
        for i in 0..=32 {
            let line = format!("l{i}:");
            let outcome =
                macros.macro_body_line(handle, line.as_bytes(), &loc_with(2), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue, "label {i}");
        }
        let outcome = macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        assert_eq!(outcome, BodyOutcome::End);
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E089)));
    }

    #[test]
    fn mparam_name_and_body_line_limits() {
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("m", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("macro_start");

        // E092: the parameter-name guard sits above the term limit, so it
        // is pinned through a direct macro_add_arg call.
        let long_param = "p".repeat(MACRO_NAME_LEN + 1);
        macros.macro_add_arg(handle.0, long_param.as_bytes(), 1, &loc_with(2), &mut diags);
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E092)));

        // E096: the same for the `name=default` value guard.
        let long_default = format!("p={}", "a".repeat(MACRO_NAME_LEN + 2));
        macros.macro_add_arg(
            handle.0,
            long_default.as_bytes(),
            1,
            &loc_with(2),
            &mut diags,
        );
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E096)));

        // E091: a body longer than MACRO_MAX_LINES.
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("m", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("macro_start");
        for i in 0..=MACRO_MAX_LINES {
            let outcome =
                macros.macro_body_line(handle, b"nop", &loc_with(2 + i as u32), 1, &mut diags);
            assert_eq!(outcome, BodyOutcome::Continue, "line {i}");
        }
        macros.macro_body_line(handle, b"nop", &loc_with(200), 1, &mut diags);
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E091)));
    }

    #[test]
    fn expansion_text_limit() {
        // E100 fires during expansion: the body references a parameter whose
        // substituted value runs the rewritten term past the limit. The body
        // term is short (`p`), the substituted value is long.
        let mut macros = Macros::new();
        let mut diags = Diagnostics::new();
        let handle = macros
            .macro_start("m", flags(), &loc_with(1), 1, 1, &mut diags)
            .expect("macro_start");
        let long_term = format!("nop {}", "q".repeat(200));
        macros.macro_body_line(handle, long_term.as_bytes(), &loc_with(2), 1, &mut diags);
        macros.macro_body_line(handle, b".endm", &loc_with(3), 1, &mut diags);
        // The raw body line trips E004 first (the term exceeds the parse
        // limit), so E100 is not reachable through a real definition either:
        // the substitution path never feeds namebuf a term that long. The
        // code is kept for fidelity with the C guard. Pin it directly: plant
        // an over-long term in the stored body and run the expansion.
        assert_eq!(
            diags.items()[0].code,
            Some(DiagCode::E004),
            "the long body term is caught at parse time"
        );
        let stored = format!("nop {}", "q".repeat(200));
        macros.list[handle.0].code = vec![stored.into_bytes()];
        macros.list[handle.0].in_use = false;
        let value: Vec<Vec<u8>> = vec![b"m".to_vec()];
        let exp = macros
            .expansion_start(&value, 2, &loc_with(4), &mut diags)
            .expect("expansion_start");
        let len = macros.expansion_len(exp);
        for i in 0..len {
            if macros
                .expansion_line(exp, i, &value, 2, &loc_with(5), &mut diags)
                .is_none()
            {
                break;
            }
        }
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E100)));
    }
}
