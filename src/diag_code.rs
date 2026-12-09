//! The diagnostic codes: a stable identifier printed in every diagnostic
//! header (`error[E012]: …`) and documented in `docs/diagnostics.md` —
//! which a test generates from this table, so the catalog never drifts.
//!
//! Numbering follows the reference practice (rustc, yara-x): codes are
//! assigned chronologically as diagnostics are added and are never reused
//! or renumbered. Warnings use readable names instead of numbers, yara-x
//! style (`W[default_origin]`).
//!
//! The mapping lives in one place — every diagnostic site names its code,
//! and the tests pin completeness and uniqueness.

/// One diagnostic code: the printed identifier and the catalog line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagCode {
    /// The printed identifier: `"E001"` for errors, a bare name
    /// (`"default_origin"`) for warnings — rendered `warning[name]:`.
    pub code: &'static str,
    /// The one-line description for the generated catalog.
    pub about: &'static str,
}

impl DiagCode {
    /// E0xx — statements and lines: the byte-level syntax of a source line.
    pub const CMD_SYNTAX: Self = Self::new("E001", "the line cannot be parsed as a statement");
    pub const CMD_TOO_LONG: Self = Self::new("E002", "the command word exceeds the length limit");
    pub const PARAM_SYNTAX: Self = Self::new("E003", "a parameter is not valid at its position");
    pub const PARAM_TOO_LONG: Self = Self::new("E004", "a parameter exceeds the length limit");
    pub const TOO_MANY_PARAMS: Self = Self::new(
        "E005",
        "more parameters on the line than the engine accepts",
    );
    pub const TWO_LABELS: Self = Self::new("E006", "a second label on the same line");
    pub const LINE_TOO_LONG: Self = Self::new("E007", "the logical line exceeds the length limit");
    pub const OPEN_QUOTES: Self = Self::new("E008", "a string literal without its closing quote");
    pub const UNTERMINATED_COMMENT: Self =
        Self::new("E009", "a block comment left open at end of file");

    /// E1xx — opcodes, operands and encoding.
    pub const INVALID_OPCODE: Self =
        Self::new("E010", "the mnemonic is not in the instruction table");
    pub const OPERAND_SYNTAX: Self = Self::new("E011", "an operand is malformed or out of range");
    pub const OPERAND_EXPRESSION: Self =
        Self::new("E012", "an operand expression does not evaluate");
    pub const CORE_VERSION: Self = Self::new(
        "E013",
        "the instruction is illegal on the selected core version",
    );
    pub const OPERAND_FIELD: Self =
        Self::new("E014", "a register field is not allowed or invalid here");

    /// E2xx — preprocessing: `#` directives, equates, substitution.
    pub const PP_DIRECTIVE: Self = Self::new("E020", "an unknown or malformed `#` directive");
    pub const PP_NAME: Self = Self::new(
        "E021",
        "a `#define`/`.set`/`.asg`/`.var` name is taken or malformed",
    );
    pub const PP_ASSIGN: Self = Self::new("E022", "a substitution symbol assignment is malformed");
    pub const PP_UNBALANCED: Self = Self::new("E023", "an unbalanced conditional family");
    pub const PP_LIMIT: Self = Self::new(
        "E024",
        "a `#` directive or substitution exceeds a length limit",
    );

    /// E3xx — dot commands and the image.
    pub const DOT_UNKNOWN: Self = Self::new("E030", "an unrecognized dot command");
    pub const DOT_OPERANDS: Self = Self::new(
        "E031",
        "a dot command operand is missing, malformed or out of range",
    );
    pub const DOT_VALUE: Self = Self::new("E032", "a dot command value does not evaluate");
    pub const IMAGE_STATE: Self = Self::new(
        "E033",
        "the offset, origin, entry point or register state is invalid here",
    );
    pub const SIZE_LIMIT: Self = Self::new("E034", "the program or a table exceeds a size limit");

    /// E4xx — files, macros, structures and scopes.
    pub const FILE_OPEN: Self = Self::new("E040", "a source or include file cannot be opened");
    pub const FILE_WRITE: Self = Self::new("E041", "an output artifact cannot be written");
    pub const MACRO: Self = Self::new("E042", "a macro definition or invocation is malformed");
    pub const STRUCT_SCOPE: Self =
        Self::new("E043", "a structure, scope or their elements are malformed");

    /// W — warnings: a small named family, yara-x style.
    pub const W_DEFAULT_ORIGIN: Self =
        Self::new("default_origin", "the default code origin is used");
    pub const W_UNDEF_TYPO: Self =
        Self::new("undef_typo", "`#undef` on a name that is not defined");
    pub const W_MAIN_MISMATCH: Self = Self::new(
        "main_mismatch",
        "the `.main` name does not match the source file",
    );
    pub const W_LISTING: Self = Self::new("listing", "a listing-related warning");

    /// Resolves a printed code back to its entry: a consumer of the
    /// library (or the debugger) can look up what `E012` means without
    /// this crate's source.
    #[must_use]
    pub fn lookup(printed: &str) -> Option<&'static DiagCode> {
        Self::ALL_ERRORS
            .iter()
            .chain(Self::ALL_WARNINGS.iter())
            .find(|entry| entry.code == printed)
    }

    const fn new(code: &'static str, about: &'static str) -> Self {
        Self { code, about }
    }

    /// Every error code, in order: the registry the sites reference, the
    /// uniqueness guarantee and the source of the generated catalog.
    pub const ALL_ERRORS: &'static [Self] = &[
        Self::CMD_SYNTAX,
        Self::CMD_TOO_LONG,
        Self::PARAM_SYNTAX,
        Self::PARAM_TOO_LONG,
        Self::TOO_MANY_PARAMS,
        Self::TWO_LABELS,
        Self::LINE_TOO_LONG,
        Self::OPEN_QUOTES,
        Self::UNTERMINATED_COMMENT,
        Self::INVALID_OPCODE,
        Self::OPERAND_SYNTAX,
        Self::OPERAND_EXPRESSION,
        Self::CORE_VERSION,
        Self::OPERAND_FIELD,
        Self::PP_DIRECTIVE,
        Self::PP_NAME,
        Self::PP_ASSIGN,
        Self::PP_UNBALANCED,
        Self::PP_LIMIT,
        Self::DOT_UNKNOWN,
        Self::DOT_OPERANDS,
        Self::DOT_VALUE,
        Self::IMAGE_STATE,
        Self::SIZE_LIMIT,
        Self::FILE_OPEN,
        Self::FILE_WRITE,
        Self::MACRO,
        Self::STRUCT_SCOPE,
    ];

    /// Every warning code.
    pub const ALL_WARNINGS: &'static [Self] = &[
        Self::W_DEFAULT_ORIGIN,
        Self::W_UNDEF_TYPO,
        Self::W_MAIN_MISMATCH,
        Self::W_LISTING,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes are unique across the whole table — a duplicated code would
    /// make the catalog ambiguous.
    #[test]
    fn codes_are_unique() {
        let mut all: Vec<&str> = DiagCode::ALL_ERRORS.iter().map(|c| c.code).collect();
        all.extend(DiagCode::ALL_WARNINGS.iter().map(|c| c.code));
        all.sort_unstable();
        all.dedup();
        assert_eq!(
            all.len(),
            DiagCode::ALL_ERRORS.len() + DiagCode::ALL_WARNINGS.len()
        );
    }

    /// Error codes keep the `E` + three digits shape; warning codes are
    /// lowercase snake_case names.
    #[test]
    fn code_shapes_match_the_families() {
        for code in DiagCode::ALL_ERRORS {
            let c = code.code;
            assert!(
                c.starts_with('E') && c.len() == 4 && c[1..].bytes().all(|b| b.is_ascii_digit()),
                "{c}"
            );
        }
        for code in DiagCode::ALL_WARNINGS {
            let c = code.code;
            assert!(
                !c.is_empty()
                    && c.bytes()
                        .all(|b| b == b'_' || b.is_ascii_lowercase() || b.is_ascii_digit()),
                "{c}"
            );
        }
    }

    /// `lookup` resolves every printed code back to its entry.
    #[test]
    fn lookup_round_trips_every_code() {
        for code in DiagCode::ALL_ERRORS
            .iter()
            .chain(DiagCode::ALL_WARNINGS.iter())
        {
            assert_eq!(DiagCode::lookup(code.code), Some(code), "{}", code.code);
        }
        assert_eq!(DiagCode::lookup("E999"), None);
        assert_eq!(DiagCode::lookup("nope"), None);
    }

    /// `docs/diagnostics.md` is generated from this table; the test fails
    /// when the checked-in catalog drifts. Re-record with
    /// `BLESS_DIAG_CATALOG=1 cargo test --lib diag_code`.
    #[test]
    fn docs_catalog_is_in_sync() {
        let mut lines: Vec<String> = vec![
            "# Diagnostic codes".to_owned(),
            String::new(),
            "The assembler stamps every diagnostic with a stable code: errors".to_owned(),
            "are numbered (`E001`…), warnings carry readable names".to_owned(),
            "(`default_origin`). The codes are assigned chronologically and are".to_owned(),
            "never reused or renumbered. Generated from".to_owned(),
            "`src/diag_code.rs` — do not edit by hand.".to_owned(),
            String::new(),
        ];
        for code in DiagCode::ALL_ERRORS {
            lines.push(format!("- `{}` — {}", code.code, code.about));
        }
        lines.push(String::new());
        for code in DiagCode::ALL_WARNINGS {
            lines.push(format!("- `W[{0}]` — {1}", code.code, code.about));
        }
        lines.push(String::new());
        let catalog = lines.join("\n");

        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/diagnostics.md");
        if std::env::var_os("BLESS_DIAG_CATALOG").is_some() {
            std::fs::create_dir_all(std::path::Path::new(path).parent().expect("parent"))
                .expect("docs dir");
            std::fs::write(path, &catalog).expect("write catalog");
            return;
        }
        let checked_in = std::fs::read_to_string(path).unwrap_or_else(|e| {
            panic!(
                "docs/diagnostics.md is missing ({e}) — run BLESS_DIAG_CATALOG=1 cargo test --lib diag_code"
            )
        });
        assert_eq!(
            checked_in, catalog,
            "docs/diagnostics.md drifted from the code table"
        );
    }
}
