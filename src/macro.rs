//! Macro definition and expansion — the port of `pasmmacro.c`.
//!
//! Exactly three directives exist: `.macro Name` ([`Macros::macro_enter`],
//! which reads the body itself), `.mparam p[, q=default]…` (inside the body)
//! and `.endm`. A macro is invoked by its name as term 0 of a line;
//! [`Macros::process_macro`] rewrites one stored line at a time —
//! whole-token, case-sensitive substitution of parameter names and mangled
//! body labels — and hands the result back through the caller's line
//! processor, which may invoke further macros, exactly as the C re-enters
//! `ProcessSourceLine` → `ProcessMacro`. The table lives for one pass:
//! [`Macros::cleanup`] runs after every pass, resetting `MacroId`.

#![forbid(unsafe_code)]

use crate::diag::{Diagnostics, Level, Location};
use crate::srcline::SRC_FLG_DOTCMD1;
use crate::srcline::SRC_FLG_LABEL;
use crate::srcline::parse_source_line;
use crate::structs::NameFlags;

/// `MACRO_NAME_LEN` = `TOKEN_MAX_LEN` (`pasmmacro.c` 72, `pasm.h` 65).
const MACRO_NAME_LEN: usize = 128;
/// `MACRO_MAX_ARGS` (`pasmmacro.c` 73).
pub const MACRO_MAX_ARGS: usize = 8;
/// `MACRO_MAX_LINES` (`pasmmacro.c` 74).
pub const MACRO_MAX_LINES: usize = 128;
/// `MAX_SOURCE_LINE`, the local 256-byte redefinition (`pasmmacro.c` 77).
pub const MACRO_LINE_MAX: usize = 256;
/// `MACRO_MAX_LABELS` (`pasmmacro.c` 76).
pub const MACRO_MAX_LABELS: usize = 32;

/// One macro record — the `MACRO` struct (`pasmmacro.c` 80–96). Fields that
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
    /// the `(While expanding …)` diagnostic. The oracle's `strncpy` into a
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

/// What the body-line pump handed over. The pump stands in for `GetSourceLine`
/// (`pasmpp.c` 289–413): equates expanded, comments stripped, `#` directives
/// processed — the engine's line-reading loop owns the details.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the pump outcome set is fixed by the oracle and must stay closed"
)]
pub enum LineSource {
    /// A body line and the location to report it against.
    Line(Vec<u8>, Location),
    /// The line was consumed or reported; read the next one.
    Skip,
    /// End of input. The location is where reading stopped — the oracle
    /// reports `Missing .endm on macro` against the last `ps` state.
    Eof(Location),
}

/// The body-line pump `macro_enter` reads through: the same `GetSourceLine`
/// loop the driver uses, supplied by the engine.
pub type LinePump<'a> = &'a mut dyn FnMut(&mut Diagnostics) -> LineSource;

/// Reports `message` at `location`.
fn report_error(diags: &mut Diagnostics, pass: u8, location: &Location, message: String) {
    diags.report(pass, Level::Error, Some(location.clone()), message);
}

impl Macros {
    /// `MacroInit`: an empty table with `MacroId = 0`.
    pub fn new() -> Self {
        Self::default()
    }

    /// `CheckMacro` (`pasmmacro.c` 361–366): a macro with this exact name
    /// exists.
    #[must_use]
    pub fn check_macro(&self, name: &str) -> bool {
        self.macro_find(name).is_some()
    }

    /// `MacroFind` (`pasmmacro.c` 407–419): head-to-tail scan, i.e. newest
    /// first.
    fn macro_find(&self, name: &str) -> Option<&Macro> {
        self.list.iter().rev().find(|m| m.name == name)
    }

    /// `MacroCleanup` (`pasmmacro.c` 347–353): free everything, `MacroId = 0`.
    pub fn cleanup(&mut self) {
        self.list.clear();
        self.id_counter = 0;
    }

    /// `CheckName`'s macro-side half (`pasm.c` 1225–1239): the caller's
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
                diags,
                pass,
                location,
                format!("Illegal use of reserved word '{name}'"),
            );
            return false;
        }
        if flags.is_label {
            report_error(
                diags,
                pass,
                location,
                format!("'{name}' is already a label"),
            );
            return false;
        }
        if flags.is_equate {
            report_error(
                diags,
                pass,
                location,
                format!("'{name}' is already an equate"),
            );
            return false;
        }
        if flags.is_struct_or_scope {
            report_error(
                diags,
                pass,
                location,
                format!("'{name}' is already a structure or scope"),
            );
            return false;
        }
        if self.check_macro(name) {
            report_error(
                diags,
                pass,
                location,
                format!("'{name}' is already a macro"),
            );
            return false;
        }
        true
    }

    /// `.macro Name` (`MacroEnter` 125–201): validate the name, then read
    /// body lines through `next_line` until `.endm`. Every other dot command
    /// in a body is silently dropped, as in the C. The record is pushed with
    /// `InUse` set before the body is read, so an aborted definition leaves
    /// an unusable record behind — discarded at end of pass.
    ///
    /// # Errors
    /// The V0 gate, a `CheckName` collision, a name of 128+ bytes, EOF before
    /// `.endm`, or the per-line body limits — each reported through `diags`;
    /// `Err` propagates the failure to the dot-command layer.
    #[expect(
        clippy::too_many_lines,
        reason = "one-to-one with MacroEnter's body loop"
    )]
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors MacroEnter's inputs: name, flags, pump and the globals"
    )]
    #[expect(
        clippy::result_unit_err,
        reason = "the failure signal mirrors the C's -1 return; diagnostics carry the detail"
    )]
    pub fn macro_enter(
        &mut self,
        name: &str,
        flags: NameFlags,
        invocation_location: &Location,
        next_line: LinePump<'_>,
        pass: u8,
        core: u8,
        diags: &mut Diagnostics,
    ) -> Result<(), ()> {
        if core == 0 {
            report_error(
                diags,
                pass,
                invocation_location,
                ".macro illegal with specified core version".to_owned(),
            );
            return Err(());
        }
        if !self.check_name(name, flags, pass, invocation_location, diags) {
            return Err(());
        }
        if name.len() >= MACRO_NAME_LEN {
            report_error(
                diags,
                pass,
                invocation_location,
                "Macro name too long".to_owned(),
            );
            return Err(());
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
        let index = self.list.len() - 1;

        loop {
            // Abort on a total disaster, silently — the driver prints the
            // `Aborting...` line.
            if diags.must_abort() {
                return Err(());
            }

            let (src, location) = match next_line(diags) {
                LineSource::Line(text, location) => (text, location),
                LineSource::Skip => continue,
                LineSource::Eof(location) => {
                    report_error(diags, pass, &location, "Missing .endm on macro".to_owned());
                    return Err(());
                }
            };

            let Some(sl) = parse_source_line(&src, pass, &location, diags) else {
                continue;
            };

            // Check for a label. At the 32-label cap the label is dropped but
            // the rest of the line is still processed.
            if sl.flags & SRC_FLG_LABEL != 0 {
                if self.list[index].label_names.len() == MACRO_MAX_LABELS {
                    report_error(
                        diags,
                        pass,
                        &location,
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
                            diags,
                            pass,
                            &location,
                            "Expected at least 1 parameter on .mparam".to_owned(),
                        );
                        continue;
                    }
                    for term in &sl.term[1..sl.terms] {
                        self.macro_add_arg(index, term, pass, &location, diags);
                    }
                } else if command == b".macro" {
                    report_error(
                        diags,
                        pass,
                        &location,
                        "Macro definitions may not be nested".to_owned(),
                    );
                } else if command == b".endm" {
                    self.list[index].in_use = false;
                    return Ok(());
                }
            } else {
                // Store the line verbatim with its defining line number.
                if self.list[index].code.len() == MACRO_MAX_LINES {
                    report_error(
                        diags,
                        pass,
                        &location,
                        "Macro line count exceeded".to_owned(),
                    );
                    continue;
                }
                self.list[index].code.push(src);
                self.list[index].line_numbers.push(location.line);
            }
        }
    }

    /// `MacroAddArg` (475–553): parse one `.mparam` operand — `name` or
    /// `name=default`. The C return value is ignored by the caller; failures
    /// are reported and leave `arguments` untouched, so the next operand
    /// overwrites the slot.
    #[expect(clippy::too_many_lines, reason = "one-to-one with MacroAddArg's scan")]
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
            report_error(diags, pass, location, "Too many macro arguments".to_owned());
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
                    diags,
                    pass,
                    location,
                    "Macro argument name too long".to_owned(),
                );
                return;
            }
            let ok = if name.is_empty() {
                crate::srcline::label_char(c, true)
            } else {
                crate::srcline::label_char(c, false)
            };
            if !ok {
                report_error(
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
                        diags,
                        pass,
                        location,
                        "Macro argument value too long".to_owned(),
                    );
                    return;
                }
                if !crate::srcline::label_char(c, false) && c != b'.' {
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
                report_error(
                    diags,
                    pass,
                    location,
                    "Optional macro arguments must be listed last".to_owned(),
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

    /// `ProcessMacro` (215–339): expand one invocation. Expanded lines go
    /// back through `process_line` — the engine's `ProcessSourceLine`, which
    /// may invoke further macros re-entrantly (it receives the table for
    /// exactly that) — reporting its own errors at the invocation site and
    /// returning false to abort the invocation.
    ///
    /// Returns false when the invocation failed; a nested caller then adds one
    /// more `(While expanding …)` per level.
    #[expect(
        clippy::too_many_lines,
        reason = "one-to-one with ProcessMacro's rewriting scanner"
    )]
    pub fn process_macro(
        &mut self,
        terms: &[Vec<u8>],
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
        process_line: &mut dyn FnMut(&[u8], &mut Macros, &mut Diagnostics) -> bool,
    ) -> bool {
        let term_cnt = terms.len();
        let name = String::from_utf8_lossy(&terms[0]).into_owned();
        let Some(index) = self.list.iter().rposition(|m| m.name == name) else {
            return false;
        };

        // Recursion: direct and indirect (a nested invocation keeps the outer
        // record's `InUse` set).
        if self.list[index].in_use {
            report_error(
                diags,
                pass,
                location,
                format!("Illegal recursive use of macro '{name}'"),
            );
            return false;
        }
        if self.list[index].required >= term_cnt {
            report_error(
                diags,
                pass,
                location,
                format!(
                    "Expected at least {} arguments on '{name}'",
                    self.list[index].required
                ),
            );
            return false;
        }
        if self.list[index].arguments < term_cnt.saturating_sub(1) {
            report_error(
                diags,
                pass,
                location,
                format!(
                    "Expected no more than {} arguments on '{name}'",
                    self.list[index].arguments
                ),
            );
            return false;
        }

        self.list[index].expands += 1;
        self.list[index].in_use = true;

        for cidx in 0..self.list[index].code.len() {
            let code_line = self.list[index].code[cidx].clone();
            let mut src: Vec<u8> = Vec::with_capacity(MACRO_LINE_MAX);
            let mut namebuf: Vec<u8> = Vec::new();
            let mut sidx = 0usize;

            loop {
                // Reads one past the NUL, like the C's `Code[cidx][sidx++]`.
                let c = code_line.get(sidx).copied().unwrap_or(0);
                sidx += 1;

                if namebuf.is_empty() {
                    if crate::srcline::label_char(c, true) {
                        namebuf.push(c);
                        continue;
                    }
                } else if crate::srcline::label_char(c, false) {
                    // Check for name too long.
                    if namebuf.len() == MACRO_NAME_LEN - 1 {
                        report_error(
                            diags,
                            pass,
                            location,
                            "Term too long in macro assembly text".to_owned(),
                        );
                        self.list[index].in_use = false;
                        return false;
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
                    report_error(diags, pass, location, "Macro expansion too long".to_owned());
                    self.list[index].in_use = false;
                    return false;
                }
                src.push(c);
                if c == 0 {
                    break;
                }
            }

            let expanded_len = src.iter().position(|&b| b == 0).unwrap_or(src.len());
            if expanded_len > 0 && !process_line(&src[..expanded_len], self, diags) {
                let body_line = self.list[index].line_numbers[cidx];
                let message = format!(
                    "(While expanding line {body_line} in macro '{}': ``{}'')",
                    self.list[index].name,
                    String::from_utf8_lossy(&src[..expanded_len])
                );
                if location.file == self.list[index].source_name {
                    report_error(diags, pass, location, message);
                } else {
                    // Defined in another file: only this message carries the
                    // defining `file:line`.
                    let defining = Location {
                        file: self.list[index].source_name.clone(),
                        line: body_line,
                    };
                    report_error(diags, pass, &defining, message);
                }
                self.list[index].in_use = false;
                return false;
            }
        }
        self.list[index].in_use = false;
        true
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

    fn flags() -> NameFlags {
        NameFlags::default()
    }

    /// Drives `macro_enter` with a fixed body; `.endm` is appended
    /// automatically. `line` is the line every body line reports against.
    fn define(macros: &mut Macros, name: &str, body: &[&str], line: u32) -> Result<(), ()> {
        let mut lines: Vec<Vec<u8>> = body.iter().map(|l| l.as_bytes().to_vec()).collect();
        lines.push(b".endm".to_vec());
        let mut pump = move |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(line))
            } else {
                LineSource::Line(lines.remove(0), loc_with(line))
            }
        };
        macros.macro_enter(
            name,
            flags(),
            &loc_with(line),
            &mut pump,
            1,
            1,
            &mut Diagnostics::new(),
        )
    }

    fn loc_with(line: u32) -> Location {
        Location {
            file: "t.p".to_owned(),
            line,
        }
    }

    /// Expands one invocation, collecting the lines the engine would process.
    fn expand(macros: &mut Macros, terms: &[&str], fail_at: Option<&str>) -> (bool, Vec<String>) {
        let terms: Vec<Vec<u8>> = terms.iter().map(|t| t.as_bytes().to_vec()).collect();
        let mut seen = Vec::new();
        let location = loc();
        let mut diags = Diagnostics::new();
        let ok = macros.process_macro(&terms, 1, &location, &mut diags, &mut |line, _, _| {
            let text = String::from_utf8_lossy(line).into_owned();
            if Some(text.as_str()) == fail_at {
                false
            } else {
                seen.push(text);
                true
            }
        });
        (ok, seen)
    }

    #[test]
    fn a_body_is_stored_verbatim_until_endm() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["ADD R1, R2", "NOP"], 3).expect("defines");
        assert!(macros.check_macro("M"));
        assert!(!macros.check_macro("m"));
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["ADD R1, R2", "NOP"]);
    }

    #[test]
    fn parameters_substitute_whole_tokens_only() {
        let mut macros = Macros::new();
        define(
            &mut macros,
            "M",
            &[".mparam b", "ADD R1.b, b, \"b\"", "JUMP 1b", "LDI b1, #1"],
            1,
        )
        .expect("defines");
        let (ok, seen) = expand(&mut macros, &["M", "R7"], None);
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
        // `.mparam a, b=5`: `a` supplied, `b` falls back to its default.
        let mut lines = vec![
            LineSource::Line(b".mparam a, b=5".to_vec(), loc_with(2)),
            LineSource::Line(b"LDI a, #5".to_vec(), loc_with(3)),
            LineSource::Line(b"LDI b, #6".to_vec(), loc_with(4)),
            LineSource::Line(b".endm".to_vec(), loc_with(5)),
        ];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(5))
            } else {
                lines.remove(0)
            }
        };
        macros
            .macro_enter(
                "M",
                flags(),
                &loc_with(1),
                &mut pump,
                1,
                1,
                &mut Diagnostics::new(),
            )
            .expect("defines");
        let (ok, seen) = expand(&mut macros, &["M", "R1"], None);
        assert!(ok);
        assert_eq!(seen, vec!["LDI R1, #5", "LDI 5, #6"]);
    }

    #[test]
    fn body_labels_mangle_with_id_and_expansion_count() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["loop:", "JUMP loop", "x:"], 1).expect("defines");
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(ok);
        // Id 0, first expansion.
        assert_eq!(seen, vec!["_loop_0_1_:", "JUMP _loop_0_1_", "_x_0_1_:"]);
        // Second expansion bumps the count.
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["_loop_0_2_:", "JUMP _loop_0_2_", "_x_0_2_:"]);
    }

    #[test]
    fn direct_recursion_is_rejected() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["M"], 1).expect("defines");
        // The body line invokes M again, re-entering through the engine's
        // line processor exactly as the C does: `InUse` rejects it, the
        // invocation fails, and the `(While expanding …)` wrapper is added.
        let loc = loc();
        let mut diags = Diagnostics::new();
        let terms = vec![b"M".to_vec()];
        let ok = macros.process_macro(&terms, 1, &loc, &mut diags, &mut |line, macros, diags| {
            if line == b"M" {
                let terms = vec![b"M".to_vec()];
                macros.process_macro(&terms, 1, &loc, diags, &mut |_, _, _| true)
            } else {
                true
            }
        });
        assert!(!ok);
        assert_eq!(
            diags.items()[0].message,
            "Illegal recursive use of macro 'M'"
        );
        assert_eq!(
            diags.items()[1].message,
            "(While expanding line 1 in macro 'M': ``M'')"
        );
    }

    #[test]
    fn argument_count_errors_match_the_oracle() {
        let mut macros = Macros::new();
        // `.mparam a, b=5, c` — one error, then Arguments=2, Required=1... but
        // the optional-before-required error leaves `c` unadded, so the
        // record has exactly `a` (required) and `b` (optional).
        let mut lines = vec![
            LineSource::Line(b".mparam a, b=5, c".to_vec(), loc_with(2)),
            LineSource::Line(b"NOP".to_vec(), loc_with(3)),
            LineSource::Line(b".endm".to_vec(), loc_with(4)),
        ];
        let mut pump = |_diags: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(4))
            } else {
                let item = lines.remove(0);
                if let LineSource::Line(_, loc) = &item {
                    // Rebuild the location each call; ownership needs a clone.
                    let _ = loc.clone();
                }
                item
            }
        };
        macros
            .macro_enter(
                "M",
                flags(),
                &loc_with(1),
                &mut pump,
                1,
                1,
                &mut Diagnostics::new(),
            )
            .expect("defines");
        let loc = loc();
        let mut diags = Diagnostics::new();
        let terms: Vec<Vec<u8>> = vec![b"M".to_vec()];
        macros.process_macro(&terms, 1, &loc, &mut diags, &mut |_, _, _| true);
        assert_eq!(
            diags.items()[0].message,
            "Expected at least 1 arguments on 'M'"
        );
        let mut diags = Diagnostics::new();
        let terms: Vec<Vec<u8>> = vec![b"M".to_vec(), b"1".to_vec(), b"2".to_vec(), b"3".to_vec()];
        macros.process_macro(&terms, 1, &loc, &mut diags, &mut |_, _, _| true);
        assert_eq!(
            diags.items()[0].message,
            "Expected no more than 2 arguments on 'M'"
        );
    }

    #[test]
    fn a_failing_body_line_aborts_the_invocation() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP", "BADOP R1", "NOP"], 1).expect("defines");
        let (ok, seen) = expand(&mut macros, &["M"], Some("BADOP R1"));
        assert!(!ok);
        // The line after the failure is not expanded.
        assert_eq!(seen, vec!["NOP"]);
    }

    #[test]
    fn mparam_syntax_and_order_errors_are_reported() {
        let mut macros = Macros::new();
        let mut lines = vec![
            LineSource::Line(b".mparam a, b=5, c".to_vec(), loc_with(2)),
            LineSource::Line(b".endm".to_vec(), loc_with(3)),
        ];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(
            messages,
            vec!["Optional macro arguments must be listed last"]
        );
    }

    #[test]
    fn mparam_syntax_error_positions_are_1_based() {
        let mut macros = Macros::new();
        let mut lines = vec![
            LineSource::Line(b".mparam a=1=2".to_vec(), loc_with(2)),
            LineSource::Line(b".endm".to_vec(), loc_with(3)),
        ];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        assert_eq!(
            diags.items()[0].message,
            "Syntax error in macro argument 'a=1=2' around character 4"
        );
    }

    #[test]
    fn an_empty_mparam_line_reports() {
        let mut macros = Macros::new();
        let mut lines = vec![
            LineSource::Line(b".mparam".to_vec(), loc_with(2)),
            LineSource::Line(b".endm".to_vec(), loc_with(3)),
        ];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        assert_eq!(
            diags.items()[0].message,
            "Expected at least 1 parameter on .mparam"
        );
    }

    #[test]
    fn eof_without_endm_reports_missing_endm() {
        let mut macros = Macros::new();
        let mut lines = vec![LineSource::Line(b"NOP".to_vec(), loc_with(2))];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect_err("fails");
        assert_eq!(diags.items()[0].message, "Missing .endm on macro");
    }

    #[test]
    fn v0_rejects_the_directive() {
        let mut macros = Macros::new();
        let mut pump = |_: &mut Diagnostics| LineSource::Eof(loc());
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc(), &mut pump, 1, 0, &mut diags)
            .expect_err("fails");
        assert_eq!(
            diags.items()[0].message,
            ".macro illegal with specified core version"
        );
    }

    #[test]
    fn nested_macro_and_other_dot_commands_are_dropped() {
        let mut macros = Macros::new();
        let mut lines = vec![
            LineSource::Line(b".origin 0".to_vec(), loc_with(2)),
            LineSource::Line(b".macro N".to_vec(), loc_with(3)),
            LineSource::Line(b"NOP".to_vec(), loc_with(4)),
            LineSource::Line(b".endm".to_vec(), loc_with(5)),
            LineSource::Line(b"NOP".to_vec(), loc_with(6)),
            LineSource::Line(b".endm".to_vec(), loc_with(7)),
        ];
        let mut pump = |_diags: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(7))
            } else {
                // The nested `.macro` reports but its `.endm` closes the
                // OUTER macro; the inner body lands in the outer record.
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(messages, vec!["Macro definitions may not be nested"]);
        // Stored: `.origin 0` dropped, `.macro N` reported and dropped, the
        // inner NOP kept — and the inner `.endm` closed M, so the final NOP
        // is never read (it reaches the file level outside this module).
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert_eq!(seen, vec!["NOP"]);
        assert!(!macros.check_macro("N"));
    }

    #[test]
    fn cleanup_resets_the_table_and_the_id_counter() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP"], 1).expect("defines");
        macros.cleanup();
        assert!(!macros.check_macro("M"));
        // The next macro gets Id 0 again: mangling restarts.
        define(&mut macros, "N", &["l:", "JUMP l"], 1).expect("defines");
        let (ok, seen) = expand(&mut macros, &["N"], None);
        assert!(ok);
        assert_eq!(seen, vec!["_l_0_1_:", "JUMP _l_0_1_"]);
    }

    #[test]
    fn a_redefinition_collides_through_checkname() {
        let mut macros = Macros::new();
        define(&mut macros, "M", &["NOP"], 1).expect("defines");
        let mut pump = |_: &mut Diagnostics| LineSource::Eof(loc());
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc(), &mut pump, 1, 1, &mut diags)
            .expect_err("fails");
        assert_eq!(diags.items()[0].message, "'M' is already a macro");
    }

    #[test]
    fn a_128_byte_word_never_reaches_the_body() {
        // The oracle: a body line whose only term is 128 bytes dies at
        // definition time (`Cmd/Opcode too long`, reported by
        // `ParseSourceLine`) and is skipped — the macro stays empty.
        let mut macros = Macros::new();
        let long = "n".repeat(128);
        let mut lines: Vec<Vec<u8>> = vec![long.into_bytes(), b".endm".to_vec()];
        let mut pump = move |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                LineSource::Line(lines.remove(0), loc_with(2))
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        assert_eq!(diags.items()[0].message, "Cmd/Opcode too long");
        // The macro exists, but its body is empty: the invocation is a no-op.
        assert!(macros.check_macro("M"));
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(ok);
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn the_d11_name_limit_is_reached_inside_a_stored_line() {
        // D11 fires on a 128-byte NAME, which source tokens can never carry
        // (`Parameter %d too long` caps terms at 127), so the unit reaches
        // into the stored body directly, the way a hand-written record could.
        let mut macros = Macros::new();
        define(&mut macros, "M", &["ADD n"], 1).expect("defines");
        let long = "n".repeat(128);
        let last = macros.list.last_mut().expect("macro present");
        last.code[0] = format!("ADD {long}").into_bytes();
        let (ok, seen) = expand(&mut macros, &["M"], None);
        assert!(!ok);
        assert!(seen.is_empty(), "{seen:?}");
        let loc = loc();
        let mut diags = Diagnostics::new();
        let terms = vec![b"M".to_vec()];
        macros.process_macro(&terms, 1, &loc, &mut diags, &mut |_, _, _| true);
        assert_eq!(
            diags.items()[0].message,
            "Term too long in macro assembly text"
        );
    }

    #[test]
    fn an_expansion_of_255_bytes_is_too_long() {
        let mut macros = Macros::new();
        // 60 'n' bytes of text; each `a` contributes 100 'x' bytes, so the
        // second substitution pushes the expanded line past 254.
        let base = format!("{} a a", "n".repeat(60));
        let mut lines = vec![
            LineSource::Line(b".mparam a".to_vec(), loc_with(2)),
            LineSource::Line(base.into_bytes(), loc_with(1)),
            LineSource::Line(b".endm".to_vec(), loc_with(3)),
        ];
        let mut pump = |_: &mut Diagnostics| {
            if lines.is_empty() {
                LineSource::Eof(loc_with(3))
            } else {
                lines.remove(0)
            }
        };
        let mut diags = Diagnostics::new();
        macros
            .macro_enter("M", flags(), &loc_with(1), &mut pump, 1, 1, &mut diags)
            .expect("defines");
        let loc = loc();
        let mut diags = Diagnostics::new();
        let arg = "x".repeat(100);
        let terms: Vec<Vec<u8>> = vec![b"M".to_vec(), arg.into_bytes()];
        macros.process_macro(&terms, 1, &loc, &mut diags, &mut |_, _, _| true);
        assert_eq!(diags.items()[0].message, "Macro expansion too long");
    }
}
