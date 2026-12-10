//! The diagnostic codes: a stable identifier printed in every diagnostic
//! header (`error[E001]: …`) and documented in `docs/diagnostics.md` —
//! generated from this table by a test, so the catalog never drifts.
//!
//! Numbering is dense: one code per diagnostic, assigned in table order,
//! and the table is kept gap-free — codes whose conditions disappear are
//! removed and the rest shift down (owner decision at 0.5.4). One code
//! belongs to exactly one message; sites sharing a message share the code.
//! New codes are appended to the end of the table, so no family grouping is
//! stated here — a later error of the same kind simply gets the next
//! number. Errors carry a number (`E001`…); warnings use readable names
//! instead (yara-x style) and render as `warning[name]:`. The identifier
//! string is built only when rendered.

use crate::diag::Level;

/// One diagnostic code: the numeric identifier, the severity and the
/// catalog line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagCode {
    /// The numeric identifier (`1`–`142` for errors; warnings number from
    /// 1000).
    pub num: u16,
    /// The severity the diagnostic reports at. Also the family: `Error` for
    /// the numbered codes, `Warning` for the named ones.
    pub level: Level,
    /// The one-line description for the generated catalog.
    pub about: &'static str,
}

impl DiagCode {
    const fn new_err(num: u16, about: &'static str) -> Self {
        Self {
            num,
            level: Level::Error,
            about,
        }
    }

    const fn new_warn(num: u16, about: &'static str) -> Self {
        Self {
            num,
            level: Level::Warning,
            about,
        }
    }

    /// The code family: warnings render `warning[name]:` headers, errors
    /// `error[E0NN]:`. It follows the stored default level.
    #[must_use]
    pub fn is_warning(self) -> bool {
        !matches!(self.level, Level::Error)
    }

    /// The printed identifier: `E001` for errors, the bare name
    /// (`default_origin`) for warnings — built only when rendered.
    #[must_use]
    pub fn printed(&self) -> String {
        if self.is_warning() {
            let name = match self.num {
                1000 => "default_origin",
                1001 => "undef_typo",
                1002 => "main_mismatch",
                _ => "unknown",
            };
            name.to_owned()
        } else {
            format!("E{:03}", self.num)
        }
    }
}

/// Declares every code and its registry in one statement: the same list
/// entry defines the constant and its `ALL_ERRORS`/`ALL_WARNINGS` slot, so a
/// new code cannot exist outside the registry.
macro_rules! codes {
    (
        errors: [ $( ($num:literal, $name:ident, $about:expr) ),* $(,)? ]
        warnings: [ $( ($wnum:literal, $wname:ident, $wabout:expr) ),* $(,)? ]
    ) => {
        impl DiagCode {
            $(pub const $name: Self = Self::new_err($num, $about);)*

            /// Every error code, in assignment order: the table behind the
            /// generated catalog and the numbering-discipline test.
            pub const ALL_ERRORS: &[Self] = &[$(Self::$name,)*];

            $(pub const $wname: Self = Self::new_warn($wnum, $wabout);)*

            /// Every warning code: same roles as [`Self::ALL_ERRORS`].
            pub const ALL_WARNINGS: &[Self] = &[$(Self::$wname,)*];
        }
    };
}

codes! {
    errors: [
        (1, E001, "the line cannot be parsed as a statement"),
        (2, E002, "the command word exceeds the length limit"),
        (3, E003, "a parameter is not valid at its position"),
        (4, E004, "a parameter exceeds the length limit"),
        (5, E005, "more parameters on the line than the engine accepts"),
        (6, E006, "a second label on the same line"),
        (7, E007, "the logical line exceeds the length limit"),
        (8, E008, "a string literal without its closing quote"),
        (9, E009, "a block comment left open at end of file"),
        (10, E010, "a string literal left open at end of file"),
        (11, E011, "an operand is not a valid register or register mode"),
        (12, E012, "a `.T` bit field where the operand does not allow one"),
        (13, E013, "an immediate outside the field's range"),
        (14, E014, "a branch target beyond the ±512-word window"),
        (15, E015, "a register field that runs past the register file"),
        (16, E016, "a field alignment the operand does not support"),
        (17, E017, "an operand expression that does not evaluate"),
        (18, E018, "a reserved word used where an operand is expected"),
        (19, E019, "the mnemonic is not in the instruction table"),
        (20, E020, "the instruction is illegal on the selected core version"),
        (21, E021, "an MVIx addressing form gated by core version"),
        (22, E022, "a three-operand form gated by core version"),
        (23, E023, "a register field where the instruction reads the whole register"),
        (24, E024, "a register field where the instruction reads the whole register"),
        (25, E025, "an indirect pointer outside `r1.b0`–`r1.b3`"),
        (26, E026, "a `mov`-style operand without the required indirection"),
        (27, E027, "a single-operand form without the required `.T` field"),
        (28, E028, "a two-operand form without the required `.T` field"),
        (29, E029, "a `.T` field where the three-operand form takes an immediate"),
        (30, E030, "a zero LOOP back-edge count"),
        (31, E031, "a zero-length `XIN`-family transfer"),
        (32, E032, "a zero-length clear"),
        (33, E033, "a transfer that runs past the end of the register file"),
        (34, E034, "a clear that runs past the end of the register file"),
        (35, E035, "r31 (the program counter) used as a writable register"),
        (36, E036, "an invalid byte count"),
        (37, E037, "one operand expected"),
        (38, E038, "two operands expected"),
        (39, E039, "three operands expected"),
        (40, E040, "four operands expected"),
        (41, E041, "no operands expected"),
        (42, E042, "at least one operand expected"),
        (43, E043, "one or two operands expected"),
        (44, E044, "one to three operands expected"),
        (45, E045, "two or three operands expected"),
        (46, E046, "two or three operands expected"),
        (47, E047, "two or three operands expected on `NOT`"),
        (48, E048, "an unrecognized dot command"),
        (49, E049, "a `.origin` operand that does not evaluate"),
        (50, E050, "an `.entrypoint` operand that does not evaluate"),
        (51, E051, "a `.word` operand that does not evaluate"),
        (52, E052, "an `.eval` value that does not evaluate"),
        (53, E053, "a `.codeword` operand that does not evaluate"),
        (54, E054, "a `.set` without the line label"),
        (55, E055, "an `.eval` operand without `name = expression`"),
        (56, E056, "an `.origin` below the already-emitted offset"),
        (57, E057, "a second `.origin` after code generation started"),
        (58, E058, "a `.setcallreg` gated by core version"),
        (59, E059, "a second `.setcallreg`"),
        (60, E060, "a `.setcallreg` after code generation started"),
        (61, E061, "a return register that is not `rN.w0`–`rN.w2`"),
        (62, E062, "a `.origin` gated by core version"),
        (63, E063, "an `.entrypoint` gated by core version"),
        (64, E064, "a second `.entrypoint`"),
        (65, E065, "a `.ret` after `.setcallreg`"),
        (66, E066, "a `.ret` gated by core version"),
        (67, E067, "text after the `.main` name"),
        (68, E068, "unbalanced quotes in the `.main` name"),
        (69, E069, "a character that cannot follow `#`"),
        (70, E070, "an unknown `#` directive"),
        (71, E071, "a `#else` without an open `#if`"),
        (72, E072, "a `#endif` without an open `#if`"),
        (73, E073, "conditional nesting beyond the limit"),
        (74, E074, "a name that cannot start with that character"),
        (75, E075, "an illegal character inside a name"),
        (76, E076, "an illegal `#define` name"),
        (77, E077, "text after a directive that takes only a name"),
        (78, E078, "a name beyond the length limit (`Label too long`)"),
        (79, E079, "an equate name beyond the length limit"),
        (80, E080, "an equate value beyond the length limit"),
        (81, E081, "a name already used as a label"),
        (82, E082, "a name already used as an equate"),
        (83, E083, "a name already used by a structure or scope"),
        (84, E084, "a name already used as a macro"),
        (85, E085, "a reserved word used as a name"),
        (86, E086, "a macro body never closed with `.endm`"),
        (87, E087, "a `.macro` inside a macro body"),
        (88, E088, "a macro name beyond the length limit"),
        (89, E089, "a macro with too many labels"),
        (90, E090, "a `.mparam` without parameters"),
        (91, E091, "a macro body beyond the line budget"),
        (92, E092, "a macro parameter name beyond the length limit"),
        (93, E093, "an illegal character in a macro parameter name"),
        (94, E094, "a recursive macro invocation"),
        (95, E095, "a duplicate macro parameter name"),
        (96, E096, "a macro argument value beyond the length limit"),
        (97, E097, "an optional parameter followed by a required one"),
        (98, E098, "more invocation arguments than parameters"),
        (99, E099, "a malformed macro argument assignment"),
        (100, E100, "macro assembly text beyond the length limit"),
        (101, E101, "an expansion beyond the length limit"),
        (102, E102, "more invocation arguments than the macro takes"),
        (103, E103, "a `.struct` inside a structure body"),
        (104, E104, "a structure name beyond the length limit"),
        (105, E105, "a `.ends` that does not match the open `.struct`"),
        (106, E106, "a structure without at least one element"),
        (107, E107, "an assignment to an undefined structure"),
        (108, E108, "an element added without an open `.struct`"),
        (109, E109, "an element name beyond the length limit"),
        (110, E110, "a duplicate element name"),
        (111, E111, "a structure with more than 64 elements"),
        (112, E112, "an element field alignment that crosses a boundary"),
        (113, E113, "an element that does not match the range constraint"),
        (114, E114, "an assignment while a structure is still being defined"),
        (115, E115, "an assignment outside any scope"),
        (116, E116, "a scope name beyond the length limit"),
        (117, E117, "an unknown scope name"),
        (118, E118, "a `.enter` on an already-open scope"),
        (119, E119, "a `.leave` on a scope that is not open"),
        (120, E120, "a struct-parameter name beyond the length limit"),
        (121, E121, "a `(` missing on a SIZE/OFFSET operand"),
        (122, E122, "a `)` missing on a SIZE/OFFSET operand"),
        (123, E123, "a malformed SIZE/OFFSET operand"),
        (124, E124, "an illegal SIZE/OFFSET operand"),
        (125, E125, "a source or include file cannot be opened"),
        (126, E126, "an include target missing from the include paths"),
        (127, E127, "an include path longer than the engine accepts"),
        (128, E128, "an include directory name longer than the engine accepts"),
        (129, E129, "an include base name longer than the engine accepts"),
        (130, E130, "the program image beyond the size limit"),
        (131, E131, "more source files than the engine accepts"),
        (132, E132, "more simultaneously open files than the engine accepts"),
        (133, E133, "text after the `#include` file name"),
        (134, E134, "a struct-parse parameter error forwarded from the line"),
        (135, E135, "an `#include` operand that cannot be parsed"),
        (136, E136, "a `#endif` count mismatch when the file ends"),
        (137, E137, "an output artifact cannot be written"),
        (138, E138, "a macro-body directive outside a macro body"),
        (139, E139, "an error inside a macro expansion (context and definition)"),
        (140, E140, "a name collision (label/equate/macro/struct)"),
        (141, E141, "the text raised by a `#error`/`#warn`/`#note` directive"),
        (142, E142, "a LOOP termination point outside the 2..=255 window"),
    ]
    warnings: [
        (1000, W_DEFAULT_ORIGIN, "the default code origin is used"),
        (1001, W_UNDEF_TYPO, "`#undef` on a name that is not defined"),
        (1002, W_MAIN_MISMATCH, "the `.main` name does not match the source file"),
    ]
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;

    const CATALOG_PATH: &str = "docs/diagnostics.md";
    const CATALOG_HEADER: &str = "# Diagnostic codes\n\
        \n\
        The assembler stamps every diagnostic with a stable code: errors\
        \nare numbered (`E001`…), warnings carry readable names\
        \n(`default_origin`). Codes are appended chronologically and stay\
        \nstable between releases; when a condition disappears, its code is\
        \nremoved and the rest shift down (dense numbering, owner decision\
        \nat 0.5.4). Generated from\
        \n`src/diag_code.rs` — do not edit by hand.\n";

    /// One catalog line: the identifier exactly as a rendered header shows
    /// it (`error[E011]:` / `warning[default_origin]:`, minus the colon).
    fn catalog_line(code: &DiagCode) -> String {
        if code.is_warning() {
            format!("- `warning[{0}]` — {1}\n", code.printed(), code.about)
        } else {
            format!("- `{0}` — {1}\n", code.printed(), code.about)
        }
    }

    /// The full catalog text: header, errors, warnings.
    fn catalog() -> String {
        let mut out = String::from(CATALOG_HEADER);
        out.push('\n');
        for code in DiagCode::ALL_ERRORS {
            out.push_str(&catalog_line(code));
        }
        out.push('\n');
        for code in DiagCode::ALL_WARNINGS {
            out.push_str(&catalog_line(code));
        }
        out
    }

    fn catalog_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(CATALOG_PATH)
    }

    /// The catalog never drifts: the checked-in markdown is regenerated from
    /// the table. `BLESS_DIAG_CATALOG=1 cargo test --lib diag_code` rewrites
    /// it after a deliberate change.
    #[test]
    fn docs_catalog_is_in_sync() {
        let generated = catalog();
        if env::var_os("BLESS_DIAG_CATALOG").is_some() {
            fs::write(catalog_path(), generated).expect("catalog writable");
            return;
        }
        let on_disk = fs::read_to_string(catalog_path()).expect("catalog readable");
        assert_eq!(
            generated, on_disk,
            "docs/diagnostics.md drifted from the code table: run BLESS_DIAG_CATALOG=1 cargo test --lib diag_code"
        );
    }

    /// The numbering discipline: errors are dense 1..=141 in registry order,
    /// warnings are unique and number from 1000. Numbers are dense and never reused.
    #[test]
    fn codes_are_dense_errors_and_unique_warnings() {
        for (index, code) in DiagCode::ALL_ERRORS.iter().enumerate() {
            assert_eq!(code.num, (index + 1) as u16, "error codes are dense");
            assert!(!code.is_warning());
        }
        for (index, code) in DiagCode::ALL_WARNINGS.iter().enumerate() {
            assert_eq!(code.num, 1000 + index as u16, "warnings number from 1000");
            assert!(code.is_warning());
        }
    }
}
