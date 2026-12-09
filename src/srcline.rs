//! Splits one logical line into a
//! leading label and comma-separated terms. The result feeds dot-command
//! dispatch, macro expansion and opcode parsing.
//!
//! Terms are raw bytes: bytes ≥ 0x80 pass through untouched (ASCII-only
//! classification, `PARITY-CONTRACT.md`), so no UTF-8 conversion happens on
//! this path.

#![forbid(unsafe_code)]
use std::mem;

use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;

/// Terms hold at most 127 bytes.
const TOKEN_MAX_LEN: usize = 128;

/// Term 0 plus at most 15 parameters. Raised
/// from the C's 12 by `clpru-conditional`: the TI `icss_*.inc` macros carry
/// up to 14 parameters (`m_prgm_flow_jump_on_intr`).
pub const MAX_TOKENS: usize = 16;

/// `SRC_FLG_LABEL` — the line carries a leading `name:` label.
pub const SRC_FLG_LABEL: u32 = 1;
/// `SRC_FLG_DOTCMD1` — term 0 starts with `.`.
pub const SRC_FLG_DOTCMD1: u32 = 2;
/// `SRC_FLG_DOTCMD2` — parameter 1 started with `.` and ended at whitespace.
pub const SRC_FLG_DOTCMD2: u32 = 4;

/// The parsed line: flags, the label text and the terms. `terms` counts term
/// 0 (the command/opcode) plus the parameters, exactly `sl.Terms` in the C —
/// a label-only line keeps `terms == 0`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SrcLine {
    /// `SRC_FLG_*` combination.
    pub flags: u32,
    /// The label without its `:`; empty unless [`SRC_FLG_LABEL`] is set.
    pub label: Vec<u8>,
    /// The number of populated terms.
    pub terms: usize,
    /// Term 0 is the command or opcode; 1.. are parameters. Slots beyond
    /// `terms` stay empty but exist, mirroring the fixed C array.
    pub term: Vec<Vec<u8>>,
    /// Byte ranges of each term inside `src`, parallel to `term`: the
    /// token-granular spans diagnostics underline (`lexer-rework`).
    pub term_span: Vec<(u32, u32)>,
}

/// Label characters, ASCII-only: `[A-Za-z_]`, digits when not
/// the first character.
pub(crate) fn label_char(c: u8, first: bool) -> bool {
    match c {
        b'A'..=b'Z' | b'a'..=b'z' | b'_' | b'?' => true,
        b'0'..=b'9' => !first,
        _ => false,
    }
}

/// Reports `message` against `location` and returns parse failure.
fn fail(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) -> Option<SrcLine> {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
    None
}

/// `fail` with a token span: the renderer underlines exactly this range.
fn fail_span(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
    span: (u32, u32),
) -> Option<SrcLine> {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
    diags.annotate_last_span(span);
    None
}

/// Tokenizes `src` into a [`SrcLine`].
/// Returns `None` (with a diagnostic) on any syntax error.
pub fn parse_source_line(
    src: &[u8],
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
) -> Option<SrcLine> {
    let mut pa = SrcLine {
        term: vec![Vec::new(); MAX_TOKENS],
        term_span: vec![(0, 0); MAX_TOKENS],
        ..SrcLine::default()
    };

    let mut src_idx = 0usize;
    // After a label the C jumps back to `PROCESS_LINE`, re-running the whole
    // command scan; model it as a loop whose body always starts there.
    'line: loop {
        // Make sure character 1 is legal.
        let word_start = src_idx;
        let mut c = *src.get(src_idx).unwrap_or(&0);
        src_idx += 1;
        if !label_char(c, true) && c != b'.' {
            fail(
                DiagCode::E001,
                diags,
                pass,
                location,
                "Syntax error in Cmd/Opcode".to_owned(),
            );
            diags.annotate_last_span((src_idx as u32, (src_idx + 1) as u32));
            diags.annotate_last_label("this character cannot start a statement");
            diags.annotate_last_help(
                "statements start with a mnemonic, a dot command, or a `label:`",
            );
            return None;
        }

        // Get the opcode or command.
        let mut word = Vec::new();
        loop {
            if word.len() >= TOKEN_MAX_LEN - 1 {
                return fail(DiagCode::E002, diags, pass, location, "Cmd/Opcode too long");
            }
            word.push(c);
            c = *src.get(src_idx).unwrap_or(&0);
            src_idx += 1;
            if !(label_char(c, false) || c == b'.') {
                break;
            }
        }
        pa.term[0] = word;
        pa.term_span[0] = (word_start as u32, (word_start + pa.term[0].len()) as u32);

        // See if it is a label.
        if c == b':' {
            if pa.flags & SRC_FLG_LABEL != 0 {
                fail_span(
                    DiagCode::E006,
                    diags,
                    pass,
                    location,
                    "Two labels found on the same line".to_owned(),
                    pa.term_span[0],
                );
                diags.annotate_last_help("define the second label on its own line");
                return None;
            }
            pa.flags |= SRC_FLG_LABEL;
            pa.label.clone_from(&pa.term[0]);

            // Process any assembly after the label.
            let mut after = *src.get(src_idx).unwrap_or(&0);
            if after != 0 {
                while after == b' ' || after == 0x09 {
                    src_idx += 1;
                    after = *src.get(src_idx).unwrap_or(&0);
                }
                continue 'line;
            }
            // A label-only line: `Terms` stays 0.
            return Some(pa);
        }

        if c != b' ' && c != 0 && c != 0x09 {
            fail(
                DiagCode::E001,
                diags,
                pass,
                location,
                "Syntax error in Cmd/Opcode".to_owned(),
            );
            diags.annotate_last_span(((src_idx - 1) as u32, src_idx as u32));
            diags.annotate_last_label("this character cannot follow the command word");
            return None;
        }

        // clpru conditional and `.eval` expressions run to end of line: a
        // `$symcmp(a, b)` call carries commas the parameter split must not
        // see.
        let expr_to_eol = pa.term[0].eq_ignore_ascii_case(b".if")
            || pa.term[0].eq_ignore_ascii_case(b".elseif")
            || pa.term[0].eq_ignore_ascii_case(b".eval");

        // Get up to MAX_TOKENS-1 parameters (comma delimited).
        let mut c = *src.get(src_idx).unwrap_or(&0);
        let mut parm_cnt = 0usize;
        while c != 0 {
            let mut word = Vec::new();
            parm_cnt += 1;
            if parm_cnt == MAX_TOKENS {
                return fail(
                    DiagCode::E005,
                    diags,
                    pass,
                    location,
                    "Too many parameters on line".to_owned(),
                );
            }

            // Trim off leading white space.
            while c == b' ' || c == 0x09 {
                src_idx += 1;
                c = *src.get(src_idx).unwrap_or(&0);
            }
            let parm_start = src_idx;

            // An empty parameter (nothing between two commas) is an empty
            // term: the clpru macro calls substitute null strings for
            // unsupplied arguments, and the opcode encoders reject an empty
            // operand in their own words (`clpru-conditional`).
            if c == b',' || c == 0 {
                pa.term[parm_cnt] = word;
                pa.term_span[parm_cnt] = (parm_start as u32, parm_start as u32);
                if c == b',' {
                    src_idx += 1;
                    c = *src.get(src_idx).unwrap_or(&0);
                }
                continue;
            }

            if !(parm_cnt == 1 && expr_to_eol)
                && !label_char(c, false)
                && c != b'.'
                && c != b'#'
                && c != b'-'
                && c != b'('
                && c != b'"'
                && c != b'&'
                && c != b'*'
                // clpru conditional expressions begin with `$defined` or
                // logical `!` (`clpru-conditional`); the C rejected both.
                && c != b'!'
                && c != b'$'
            {
                return fail_span(
                    DiagCode::E003,
                    diags,
                    pass,
                    location,
                    format!("Syntax error in parameter {parm_cnt}"),
                    (parm_start as u32, src_idx as u32),
                );
            }

            if parm_cnt == 1 && expr_to_eol {
                // The whole expression: no comma terminator.
                while c != 0 {
                    if word.len() >= TOKEN_MAX_LEN - 1 {
                        return fail_span(
                            DiagCode::E004,
                            diags,
                            pass,
                            location,
                            format!("Parameter {parm_cnt} too long"),
                            (parm_start as u32, src_idx as u32),
                        );
                    }
                    word.push(c);
                    src_idx += 1;
                    c = *src.get(src_idx).unwrap_or(&0);
                }
            } else if parm_cnt == 1 && c == b'.' {
                // An inherited quirk: a first parameter starting with `.`
                // also ends at whitespace, not only at a comma.
                while c != 0 && c != b',' && c != b' ' && c != 0x09 {
                    if word.len() >= TOKEN_MAX_LEN - 1 {
                        return fail_span(
                            DiagCode::E004,
                            diags,
                            pass,
                            location,
                            format!("Parameter {parm_cnt} too long"),
                            (parm_start as u32, src_idx as u32),
                        );
                    }
                    word.push(c);
                    src_idx += 1;
                    c = *src.get(src_idx).unwrap_or(&0);
                }
                if c == b' ' || c == 0x09 {
                    c = b',';
                }
                pa.flags |= SRC_FLG_DOTCMD2;
            } else {
                while c != 0 && c != b',' {
                    if word.len() >= TOKEN_MAX_LEN - 1 {
                        return fail_span(
                            DiagCode::E004,
                            diags,
                            pass,
                            location,
                            format!("Parameter {parm_cnt} too long"),
                            (parm_start as u32, src_idx as u32),
                        );
                    }
                    word.push(c);
                    src_idx += 1;
                    c = *src.get(src_idx).unwrap_or(&0);
                }
            }
            pa.term[parm_cnt] = word;

            // Trim off trailing white space (byte-wise, like the C).
            let mut term = mem::take(&mut pa.term[parm_cnt]);
            while let Some(&last) = term.last() {
                if last != 0x09 && last != b' ' {
                    break;
                }
                term.pop();
            }
            pa.term_span[parm_cnt] = (parm_start as u32, (parm_start + term.len()) as u32);
            pa.term[parm_cnt] = term;

            // This character must be a comma or NUL.
            if c == b',' {
                src_idx += 1;
                c = *src.get(src_idx).unwrap_or(&0);
            } else if c != 0 {
                return fail_span(
                    DiagCode::E003,
                    diags,
                    pass,
                    location,
                    format!("Syntax error in parameter {parm_cnt}"),
                    pa.term_span[parm_cnt],
                );
            }
        }

        parm_cnt += 1;
        pa.terms = parm_cnt;

        // If its a dot command, mark it.
        if pa.term[0].first() == Some(&b'.') {
            pa.flags |= SRC_FLG_DOTCMD1;
        }

        return Some(pa);
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn parse(text: &str) -> (Option<SrcLine>, Vec<String>) {
        let loc = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let mut diags = Diagnostics::new();
        let pa = parse_source_line(text.as_bytes(), 1, &loc, &mut diags);
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (pa, messages)
    }

    fn term(pa: &SrcLine, i: usize) -> String {
        String::from_utf8_lossy(&pa.term[i]).into_owned()
    }

    fn parse_codes(text: &str) -> (Option<SrcLine>, Vec<DiagCode>) {
        let loc = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let mut diags = Diagnostics::new();
        let pa = parse_source_line(text.as_bytes(), 1, &loc, &mut diags);
        let codes: Vec<DiagCode> = diags.items().iter().filter_map(|d| d.code).collect();
        (pa, codes)
    }

    #[test]
    fn parameter_position_length_and_count_limits() {
        // A bad character inside parameter 2: position violation.
        let (_, codes) = parse_codes("add r1, @, r3");
        assert!(codes.contains(&DiagCode::E003));
        // 17 parameters exceed MAX_TOKENS.
        let many = "add ".to_owned() + &"r1, ".repeat(16) + "r17";
        let (_, codes) = parse_codes(&many);
        assert!(codes.contains(&DiagCode::E005));
    }

    #[test]
    fn plain_opcode_and_parameters() {
        let (pa, _) = parse("MOV R1, R2");
        let pa = pa.expect("parses");
        assert_eq!(pa.terms, 3);
        assert_eq!(term(&pa, 0), "MOV");
        assert_eq!(term(&pa, 1), "R1");
        assert_eq!(term(&pa, 2), "R2");
        assert_eq!(pa.flags, 0);
    }

    #[test]
    fn label_only_line_has_zero_terms() {
        let (pa, _) = parse("loop:");
        let pa = pa.expect("parses");
        assert!(pa.flags & SRC_FLG_LABEL != 0);
        assert_eq!(pa.label, b"loop");
        // `Terms` stays 0: the line is a label and nothing else.
        assert_eq!(pa.terms, 0);
        assert_eq!(term(&pa, 0), "loop");
    }

    #[test]
    fn label_with_code_afterwards() {
        let (pa, _) = parse("x:  ADD r1, r2");
        let pa = pa.expect("parses");
        assert!(pa.flags & SRC_FLG_LABEL != 0);
        assert_eq!(pa.label, b"x");
        assert_eq!(pa.terms, 3);
        assert_eq!(term(&pa, 0), "ADD");
        assert_eq!(term(&pa, 1), "r1");
    }

    #[test]
    fn two_labels_are_rejected() {
        let (_, messages) = parse("a: b: c");
        assert_eq!(messages, vec!["Two labels found on the same line"]);
    }

    #[test]
    fn dot_command_is_flagged() {
        let (pa, _) = parse(".struct T");
        let pa = pa.expect("parses");
        assert!(pa.flags & SRC_FLG_DOTCMD1 != 0);
        assert_eq!(pa.terms, 2);
        assert_eq!(term(&pa, 0), ".struct");
    }

    #[test]
    fn first_dot_parameter_ends_at_whitespace() {
        let (pa, _) = parse("M .x R1");
        let pa = pa.expect("parses");
        assert!(pa.flags & SRC_FLG_DOTCMD2 != 0);
        assert_eq!(term(&pa, 1), ".x");
        assert_eq!(term(&pa, 2), "R1");
    }

    #[test]
    fn parameters_are_trimmed_and_comma_delimited() {
        let (pa, _) = parse("OP  a ,  bb\t");
        let pa = pa.expect("parses");
        assert_eq!(pa.terms, 3);
        assert_eq!(term(&pa, 1), "a");
        assert_eq!(term(&pa, 2), "bb");
    }

    #[test]
    fn fifteen_parameters_are_the_cap() {
        let (pa, _) = parse("OP 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15");
        let pa = pa.expect("parses");
        assert_eq!(pa.terms, 16);
        let (_, messages) = parse("OP 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16");
        assert_eq!(messages, vec!["Too many parameters on line"]);
    }

    #[test]
    fn parameter_errors_are_numbered() {
        let (_, messages) = parse("OP %");
        assert_eq!(messages, vec!["Syntax error in parameter 1"]);
        let (_, messages) = parse("OP a,%");
        assert_eq!(messages, vec!["Syntax error in parameter 2"]);
        // Inner spaces are part of a parameter — only a comma ends it — so a
        // real second-parameter error needs a bad character.
        let (_, messages) = parse("OP a,%");
        assert_eq!(messages, vec!["Syntax error in parameter 2"]);
        let (pa, _) = parse("OP a b");
        let pa = pa.expect("parses");
        // Inner spaces stay verbatim; no trailing comma, no second parameter.
        assert_eq!(pa.terms, 2);
        assert_eq!(pa.term[1], b"a b");
        // A trailing comma opens a parameter that never starts: the NUL ends
        // the line, so the count is the same as without the comma.
        let (pa, _) = parse("OP a,");
        let pa = pa.expect("parses");
        assert_eq!(pa.terms, 2);
    }

    #[test]
    fn bad_command_start_is_rejected() {
        let (_, messages) = parse("1MOV");
        assert_eq!(messages, vec!["Syntax error in Cmd/Opcode"]);
        let (_, messages) = parse("MO(V");
        assert_eq!(messages, vec!["Syntax error in Cmd/Opcode"]);
    }

    #[test]
    fn high_bytes_pass_through_untouched() {
        let loc = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let mut diags = Diagnostics::new();
        let pa = parse_source_line(b"OP a\x80b", 1, &loc, &mut diags).expect("parses");
        assert_eq!(pa.term[1], b"a\x80b");
    }
}
