//! Structs: a compile-time name-substitution mechanism over the PRU register
//! file: struct templates, instances, scopes and the `SIZE`/`OFFSET`
//! operand rewrite.
//!
//! A `.struct … .ends` block defines a **template**: ordered named elements of
//! size 4/2/1 with packed byte offsets — no alignment, padding, nesting,
//! arrays, unions or bit fields. `.assign T, Rs, Re, I` binds the template to
//! a register range and, from then on, every term is rewritten before operand
//! parsing (`param_process`): `I` → the base register, `I.ELEM` → the mapped
//! register, `SIZE(X)`/`OFFSET(X)` → a decimal number wrapped in spaces
//! (visible in listings). Scopes decide where assignments are visible:
//! `AssignFind` walks the flat scope list newest-first and inspects open
//! scopes only. All state is per pass.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::expr::Endianness;
use crate::isa::{self, ArgCx};

/// The element bound per template.
pub const STRUCT_MAX_ELEM: usize = 64;

/// Term and rewritten-term bound.
const STRUCT_NAME_LEN: usize = 128;

/// The `StructXxx` handlers' failure signal — `-1` in the C source. It tells
/// the caller to add its own wrapper diagnostic (e.g. `Error in struct
/// parsing parameter %d`) and stop the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructError;

// `Field` lives in `isa`; re-exported so this
// module's public surface keeps its shape.
pub use crate::isa::Field;

impl Field {
    /// The element size `RegisterOperand` returns: `.b#`→1, `.w#`→2, full→4
    /// `CmdType` is ignored — `OFFSET(r9)` is 4.
    #[must_use]
    pub fn size(self) -> u32 {
        match self {
            Self::B0 | Self::B1 | Self::B2 | Self::B3 => 1,
            Self::W0 | Self::W1 | Self::W2 => 2,
            Self::Full => 4,
        }
    }

    /// The `.assign` start addend.
    fn start_addend(self, endianness: Endianness) -> u32 {
        let big_endian = endianness == Endianness::Big;
        match (self, big_endian) {
            (Self::Full, _) => 0,
            (Self::W0, false) => 0,
            (Self::W0, true) => 2,
            (Self::W1, false) => 1,
            (Self::W1, true) => 1,
            (Self::W2, false) => 2,
            (Self::W2, true) => 0,
            (Self::B0, false) => 0,
            (Self::B0, true) => 3,
            (Self::B1, false) => 1,
            (Self::B1, true) => 2,
            (Self::B2, false) => 2,
            (Self::B2, true) => 1,
            (Self::B3, false) => 3,
            (Self::B3, true) => 0,
        }
    }

    /// The `.assign` end addend: one past the last byte the field covers
    ///
    fn end_addend(self, endianness: Endianness) -> u32 {
        let big_endian = endianness == Endianness::Big;
        match (self, big_endian) {
            (Self::Full, _) => 4,
            (Self::W0, false) => 2,
            (Self::W0, true) => 4,
            (Self::W1, false) => 3,
            (Self::W1, true) => 3,
            (Self::W2, false) => 4,
            (Self::W2, true) => 2,
            (Self::B0, false) => 1,
            (Self::B0, true) => 4,
            (Self::B1, false) => 2,
            (Self::B1, true) => 3,
            (Self::B2, false) => 3,
            (Self::B2, true) => 2,
            (Self::B3, false) => 4,
            (Self::B3, true) => 1,
        }
    }
}

/// Label characters: `[A-Za-z_]` first, then also digits.
/// ASCII-only: bytes ≥ 0x80 are never label characters.
fn is_label_char(c: u8, first: bool) -> bool {
    match c {
        b'A'..=b'Z' | b'a'..=b'z' | b'_' => true,
        b'0'..=b'9' => !first,
        _ => false,
    }
}

/// The struct paths' register parser:
/// `fBitOk = 0`, `termC = 0` — no `.T`, no pointer terminators. Reports
/// through `isa::get_register`, which owns the full port.
fn get_register(src: &str, num: u32, core: u8, cx: &mut ArgCx) -> Option<(u32, Field)> {
    let arg = isa::get_register(src, num, false, 0, core, cx)?;
    Some((arg.value, arg.field))
}

/// Parses a register name, without the alignment check: the
/// register/field text for byte `off`, size 4/2/1. The suffix is the raw byte
/// offset within the register — `w0`/`w2` for halfwords at 0/2, never a
/// normalized halfword index. Big-endian mirrors the byte; the arithmetic is
/// `uint` in the C, printed with `%d`.
#[must_use]
pub fn get_regname(off: u32, size: u32, endianness: Endianness) -> String {
    let big_endian = endianness == Endianness::Big;
    match size {
        4 => format!("R{}", off / 4),
        2 => {
            let half = if big_endian {
                2u32.wrapping_sub(off % 4) as i32
            } else {
                (off % 4) as i32
            };
            format!("R{}.w{}", off / 4, half)
        }
        _ => {
            let byte = if big_endian {
                3u32.wrapping_sub(off % 4) as i32
            } else {
                (off % 4) as i32
            };
            format!("R{}.b{}", off / 4, byte)
        }
    }
}

/// Computes the `SIZE(X.ELEM.ext)` value.
/// `ext` is LabelChar/dot only, so a non-digit final byte always fails the
/// bound test, exactly as the C's unchecked `ext[1]-'0'` does.
fn get_final_size(ext: &[u8], size: u32) -> Result<u32, StructError> {
    if ext.len() > 2 || ext.len() < 2 {
        return Err(StructError);
    }
    let val = (ext[1].wrapping_sub(b'0')) as u32;
    match ext[0].to_ascii_uppercase() {
        b'B' if val.wrapping_add(1) <= size => Ok(1),
        b'W' if val.wrapping_add(2) <= size => Ok(2),
        _ => Err(StructError),
    }
}

/// Computes the `OFFSET(X.ELEM.ext)`
/// value. Big-endian counts the sub-field from the element's last byte.
fn get_final_offset(
    ext: &[u8],
    size: u32,
    offset: u32,
    endianness: Endianness,
) -> Result<u32, StructError> {
    let big_endian = endianness == Endianness::Big;
    if ext.len() > 2 || ext.len() < 2 {
        return Err(StructError);
    }
    let val = (ext[1].wrapping_sub(b'0')) as u32;
    let rel = match ext[0].to_ascii_uppercase() {
        b'B' if val.wrapping_add(1) <= size => {
            if big_endian {
                size.wrapping_sub(val).wrapping_sub(1)
            } else {
                val
            }
        }
        b'W' if val.wrapping_add(2) <= size => {
            if big_endian {
                size.wrapping_sub(val).wrapping_sub(2)
            } else {
                val
            }
        }
        _ => return Err(StructError),
    };
    Ok(offset.wrapping_add(rel))
}

/// The external name checks: the label, equate,
/// macro and token-type tables live outside this module, so the caller probes
/// them and hands over the flags. `CheckName`'s ordering — reserved, label,
/// equate, **struct**, macro — is applied here, around this module's own
/// `CheckStruct`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NameFlags {
    /// `CheckTokenType(name) != TOKENTYPE_UNRESERVED`.
    pub is_reserved: bool,
    /// `LabelFind(name)` found a label.
    pub is_label: bool,
    /// `CheckEquate(name)` found an equate.
    pub is_equate: bool,
    /// `CheckStruct(name)` found a struct, scope or assignment. Consumers
    /// whose tables are external — macro definitions — use this flag;
    /// `Structs::check_name` consults its own tables instead.
    pub is_struct_or_scope: bool,
    /// `CheckMacro(name)` found a macro. `Structs::check_name` applies this
    /// flag; macro definitions consult their own list instead.
    pub is_macro: bool,
}

/// `SIZE` or `OFFSET`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// `SIZE(...)` — the `SVO_SIZEOF` command.
    Size,
    /// `OFFSET(...)` — the `SVO_OFFSET` command.
    Offset,
}

/// A template element.
#[derive(Debug, Clone)]
struct Element {
    name: String,
    offset: u32,
    size: u32,
}

/// A `.struct … .ends` template.
#[derive(Debug, Clone)]
struct Template {
    name: String,
    total_size: u32,
    elements: Vec<Element>,
}

/// A template bound to a register range.
#[derive(Debug, Clone)]
struct Assignment {
    name: String,
    base_reg: String,
    total_size: u32,
    /// `(name, offset, size, mapped register)`.
    elements: Vec<(String, u32, u32, String)>,
}

/// A scope: assignments made while it is the current scope live here.
#[derive(Debug, Clone)]
struct Scope {
    name: String,
    open: bool,
    parent: Option<usize>,
    assignments: Vec<Assignment>,
}

/// The whole struct subsystem, rebuilt per pass: one open `_ROOT_` scope, no
/// templates (the root scope is pre-created).
#[derive(Debug)]
pub struct Structs {
    templates: Vec<Template>,
    scopes: Vec<Scope>,
    current_scope: Option<usize>,
    current_struct: Option<usize>,
    endianness: Endianness,
    core: u8,
}

fn report_error(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
}

/// The four names of one `.assign` line, as the dot-command extracted them.
#[derive(Debug, Clone, Copy)]
pub struct StructAssignNames<'a> {
    /// The template name.
    pub template_name: &'a str,
    /// The start register.
    pub rs_name: &'a str,
    /// The end register, or `*`.
    pub re_name: &'a str,
    /// The instance name.
    pub def_name: &'a str,
}

impl Structs {
    /// `StructInit` + the globals the struct paths read.
    pub fn new(endianness: Endianness, core: u8) -> Self {
        Self {
            templates: Vec::new(),
            scopes: vec![Scope {
                name: "_ROOT_".to_owned(),
                open: true,
                parent: None,
                assignments: Vec::new(),
            }],
            current_scope: Some(0),
            current_struct: None,
            endianness,
            core,
        }
    }

    fn find_template(&self, name: &str) -> Option<&Template> {
        self.templates.iter().find(|t| t.name == name)
    }

    fn find_scope(&self, name: &str) -> Option<usize> {
        self.scopes.iter().position(|s| s.name == name)
    }

    /// Looks up a name among templates, visible assignments
    /// and scopes — any state, open or closed. Feeds `CheckName`.
    pub fn check_struct(&self, name: &str) -> bool {
        self.find_template(name).is_some()
            || self.find_scope(name).is_some()
            || self.find_assignment(name).is_some()
    }

    /// Every assignment visible right now: the flat scope list newest-first,
    /// open scopes only, each list newest-first (`AssignFind`, 822–835).
    fn assignments(&self) -> impl Iterator<Item = &Assignment> {
        self.scopes
            .iter()
            .rev()
            .filter(|s| s.open)
            .flat_map(|s| s.assignments.iter().rev())
    }

    fn find_assignment(&self, name: &str) -> Option<&Assignment> {
        self.assignments().find(|a| a.name == name)
    }

    /// Name validation: the caller's external flags and this
    /// module's own tables, in the C's exact order — reserved, label, equate,
    /// struct/scope/assignment, macro. Reports and returns false on a hit.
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
        if self.check_struct(name) {
            report_error(
                DiagCode::E083,
                diags,
                pass,
                location,
                format!("'{name}' is already a structure or scope"),
            );
            return false;
        }
        if flags.is_macro {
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

    /// `.struct NAME` (`StructNew` 239–249 + `StructCreate` 713–744).
    ///
    /// # Errors
    /// A nested `.struct`, the V0 gate, a `CheckName` collision or a name of
    /// 128+ bytes: all reported through `diags`, `Err` ends the line.
    pub fn struct_new(
        &mut self,
        name: &str,
        flags: NameFlags,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        if self.current_struct.is_some() {
            report_error(
                DiagCode::E103,
                diags,
                pass,
                location,
                "Structure cannot be nested".to_owned(),
            );
            return Err(StructError);
        }
        if self.core == 0 {
            report_error(
                DiagCode::E020,
                diags,
                pass,
                location,
                ".struct is illegal with the specified core version".to_owned(),
            );
            return Err(StructError);
        }
        if !self.check_name(name, flags, pass, location, diags) {
            return Err(StructError);
        }
        if name.len() >= STRUCT_NAME_LEN {
            report_error(
                DiagCode::E104,
                diags,
                pass,
                location,
                "Structure name too long",
            );
            return Err(StructError);
        }
        self.current_struct = Some(self.templates.len());
        self.templates.push(Template {
            name: name.to_owned(),
            total_size: 0,
            elements: Vec::new(),
        });
        Ok(())
    }

    /// `.ends` (`StructEnd` 259–267). The empty template stays registered;
    /// only `pStructCurrent` is cleared.
    ///
    /// # Errors
    /// No `.struct` open, or the template has no elements.
    pub fn struct_end(
        &mut self,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        let Some(index) = self.current_struct else {
            report_error(
                DiagCode::E105,
                diags,
                pass,
                location,
                "Structure .struct/.ends mismatch".to_owned(),
            );
            return Err(StructError);
        };
        if self.templates[index].elements.is_empty() {
            self.current_struct = None;
            report_error(
                DiagCode::E106,
                diags,
                pass,
                location,
                "Structure must have at least 1 element".to_owned(),
            );
            return Err(StructError);
        }
        self.current_struct = None;
        Ok(())
    }

    /// `.u32`/`.u16`/`.u8` element (`StructAddElement` 277–318). A reserved
    /// element name reports and is **skipped without failing the line**
    /// (return 0 in the C); `Ok(())` in both the added and skipped cases.
    ///
    /// # Errors
    /// No `.struct` open, a name of 128+ bytes, the 64-element limit or a
    /// duplicate name — all reported through `diags`.
    pub fn add_element(
        &mut self,
        name: &str,
        size: u32,
        is_reserved: bool,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        let Some(index) = self.current_struct else {
            report_error(
                DiagCode::E108,
                diags,
                pass,
                location,
                "Cannot add element - missing .struct".to_owned(),
            );
            return Err(StructError);
        };
        if name.len() >= STRUCT_NAME_LEN {
            report_error(
                DiagCode::E109,
                diags,
                pass,
                location,
                "Element name too long",
            );
            return Err(StructError);
        }
        if is_reserved {
            report_error(
                DiagCode::E018,
                diags,
                pass,
                location,
                format!("Illegal use of reserved word '{name}'"),
            );
            // Return 0 in the C: the element is skipped, the line stands.
            return Ok(());
        }
        let template = &mut self.templates[index];
        if template.elements.len() == STRUCT_MAX_ELEM {
            report_error(
                DiagCode::E111,
                diags,
                pass,
                location,
                format!("Max element count ({STRUCT_MAX_ELEM}) exceeded"),
            );
            return Err(StructError);
        }
        if template.elements.iter().any(|e| e.name == name) {
            report_error(
                DiagCode::E110,
                diags,
                pass,
                location,
                "Duplicate element name",
            );
            diags.annotate_last_label(format!("`{name}` is already an element of this structure"));
            return Err(StructError);
        }
        let offset = template.total_size;
        template.total_size += size;
        template.elements.push(Element {
            name: name.to_owned(),
            offset,
            size,
        });
        Ok(())
    }

    /// `.assign T, Rs, Re, I` (`StructAssign` 328–511): bind the template to
    /// a register range inside the current scope. First failing check wins;
    /// range and alignment run before the name check.
    ///
    /// # Errors
    /// Any failing check along `StructAssign` — reported through `diags`;
    /// `Err` ends the line.
    pub fn assign(
        &mut self,
        names: StructAssignNames<'_>,
        flags: NameFlags,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        if self.current_struct.is_some() {
            report_error(
                DiagCode::E114,
                diags,
                pass,
                location,
                "Cannot assign while defining a structure".to_owned(),
            );
            return Err(StructError);
        }
        if self.current_scope.is_none() {
            report_error(
                DiagCode::E115,
                diags,
                pass,
                location,
                "Cannot assign outside of a scope".to_owned(),
            );
            return Err(StructError);
        }
        let range_check = names.re_name != "*";
        let mut cx = ArgCx::new(pass, location, diags, &|_| Err(()), Endianness::Little);
        let Some((rs_reg, rs_field)) = get_register(names.rs_name, 2, self.core, &mut cx) else {
            return Err(StructError);
        };
        let re = if range_check {
            match get_register(names.re_name, 3, self.core, &mut cx) {
                Some(pair) => Some(pair),
                None => return Err(StructError),
            }
        } else {
            None
        };
        let Some(template) = self.find_template(names.template_name).cloned() else {
            report_error(
                DiagCode::E107,
                diags,
                pass,
                location,
                format!("Structure '{}' not defined", names.template_name),
            );
            return Err(StructError);
        };

        let start_off = rs_reg.wrapping_mul(4) + rs_field.start_addend(self.endianness);
        let end_off = match re {
            Some((re_reg, field)) => re_reg.wrapping_mul(4) + field.end_addend(self.endianness),
            None => 0,
        };
        if range_check {
            let tmp = start_off.wrapping_add(template.total_size);
            if tmp != end_off {
                // The suggestion names the last register/field holding struct
                // data.
                let suggestion = if tmp.trailing_zeros() >= 2 {
                    get_regname(tmp.wrapping_sub(4), 4, self.endianness)
                } else if tmp.trailing_zeros() >= 1 {
                    get_regname(tmp.wrapping_sub(2), 2, self.endianness)
                } else {
                    get_regname(tmp.wrapping_sub(1), 1, self.endianness)
                };
                report_error(
                    DiagCode::E113,
                    diags,
                    pass,
                    location,
                    format!("Range error, parameter 3 should be '{suggestion}'"),
                );
                return Err(StructError);
            }
        }

        // Alignment pass (480–486): endianness-independent running offset.
        let mut off = start_off;
        for (i, element) in template.elements.iter().enumerate() {
            if (off % 4) + element.size > 4 {
                report_error(
                    DiagCode::E112,
                    diags,
                    pass,
                    location,
                    format!("Register alignment error on element {}", i + 1),
                );
                return Err(StructError);
            }
            off += element.size;
        }

        // `AssignCreate` (852–873): CheckName, then the length bound.
        if !self.check_name(names.def_name, flags, pass, location, diags) {
            return Err(StructError);
        }
        if names.def_name.len() >= STRUCT_NAME_LEN {
            report_error(
                DiagCode::E104,
                diags,
                pass,
                location,
                "Structure name too long",
            );
            return Err(StructError);
        }

        // Equate pass (491–508). An empty template never enters the loop, so
        // `BaseReg` keeps its initialized empty string in the C.
        let mut base_reg = String::new();
        let mut mapped = Vec::with_capacity(template.elements.len());
        let mut off = start_off;
        for element in &template.elements {
            let regname = get_regname(off, element.size, self.endianness);
            if mapped.is_empty() {
                base_reg.clone_from(&regname);
            }
            mapped.push((element.name.clone(), element.offset, element.size, regname));
            off += element.size;
        }
        let Some(scope_index) = self.current_scope else {
            // Unreachable: the no-scope case reported above.
            return Err(StructError);
        };
        self.scopes[scope_index].assignments.push(Assignment {
            name: names.def_name.to_owned(),
            base_reg,
            total_size: template.total_size,
            elements: mapped,
        });
        Ok(())
    }

    /// `.enter NAME` (`ScopeEnter` 150–164 + `ScopeCreate` 1185–1221):
    /// always creates a new scope under the current one.
    ///
    /// # Errors
    /// The V0 gate, a `CheckName` collision or a name of 128+ bytes.
    pub fn enter(
        &mut self,
        name: &str,
        flags: NameFlags,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        if self.core == 0 {
            report_error(
                DiagCode::E020,
                diags,
                pass,
                location,
                ".enter is illegal with the specified core version".to_owned(),
            );
            return Err(StructError);
        }
        if !self.check_name(name, flags, pass, location, diags) {
            return Err(StructError);
        }
        if name.len() >= STRUCT_NAME_LEN {
            report_error(DiagCode::E116, diags, pass, location, "Scope name too long");
            return Err(StructError);
        }
        self.scopes.push(Scope {
            name: name.to_owned(),
            open: true,
            parent: self.current_scope,
            assignments: Vec::new(),
        });
        self.current_scope = Some(self.scopes.len() - 1);
        Ok(())
    }

    /// `.leave NAME` (`ScopeLeave` 168–182): must exist and be open; closing
    /// walks the parent chain until an open scope is found. `_ROOT_` may be
    /// left — the current scope becomes `None`.
    ///
    /// # Errors
    /// The name is unknown, or the scope is already closed.
    pub fn leave(
        &mut self,
        name: &str,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        let Some(index) = self.find_scope(name) else {
            report_error(
                DiagCode::E117,
                diags,
                pass,
                location,
                "Scope name undefined",
            );
            return Err(StructError);
        };
        if !self.scopes[index].open {
            report_error(DiagCode::E119, diags, pass, location, "Scope is not open");
            return Err(StructError);
        }
        self.scopes[index].open = false;
        while let Some(current) = self.current_scope {
            if self.scopes[current].open {
                break;
            }
            self.current_scope = self.scopes[current].parent;
        }
        Ok(())
    }

    /// `.using NAME` (`ScopeUsing` 190–204): must exist and be closed;
    /// reopens it and makes it current.
    ///
    /// # Errors
    /// The name is unknown, or the scope is already open.
    pub fn using(
        &mut self,
        name: &str,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<(), StructError> {
        let Some(index) = self.find_scope(name) else {
            report_error(
                DiagCode::E117,
                diags,
                pass,
                location,
                "Scope name undefined",
            );
            return Err(StructError);
        };
        if self.scopes[index].open {
            report_error(
                DiagCode::E118,
                diags,
                pass,
                location,
                "Scope is already open",
            );
            return Err(StructError);
        }
        self.scopes[index].open = true;
        self.current_scope = Some(index);
        Ok(())
    }

    /// `StructNameCheck` (906–952): `INSTANCE` → `BaseReg`, `INSTANCE.ELEM` →
    /// `MappedReg[i]`. Assignments only — templates are never substituted in
    /// operands. Everything else, including unknown elements, is left
    /// unchanged. An empty-template instance maps to the empty string.
    #[must_use]
    pub fn name_check(&self, term: &str) -> Option<String> {
        let (name, rest) = match term.split_once('.') {
            Some((n, r)) => (n, Some(r)),
            None => (term, None),
        };
        let assignment = self.find_assignment(name)?;
        let Some(rest) = rest else {
            return Some(assignment.base_reg.clone());
        };
        let elem = match rest.split_once('.') {
            Some((e, _)) => e,
            None => rest,
        };
        assignment
            .elements
            .iter()
            .find(|(en, _, _, _)| en == elem)
            .map(|(_, _, _, m)| m.clone())
    }

    /// `StructValueOperand` (961–1075): the value behind a `SIZE`/`OFFSET`
    /// operand name. `Ok(None)` — the name is neither an assignment nor a
    /// template, so the caller falls back to `register_operand`; `Err` —
    /// a lookup failure the caller also falls back from (-1 in the C).
    ///
    /// # Errors
    /// The record was found but the element or the sub-field extension
    /// failed its lookup/bound check; no diagnostics — the C is silent here.
    pub fn value_operand(&self, kind: ValueKind, name: &str) -> Result<Option<u32>, StructError> {
        let (head, rest) = match name.split_once('.') {
            Some((h, r)) => (h, Some(r)),
            None => (name, None),
        };
        let assignment = self.find_assignment(head);
        let template = self.find_template(head);
        let total_size = match (assignment, template) {
            (Some(a), _) => a.total_size,
            (None, Some(t)) => t.total_size,
            (None, None) => return Ok(None),
        };
        // `!strlen(name2)`: `X` and a trailing-dot `X.` both take this path.
        let (elem, ext) = match rest {
            None | Some("") => {
                return Ok(Some(match kind {
                    ValueKind::Size => total_size,
                    ValueKind::Offset => 0,
                }));
            }
            Some(r) => match r.split_once('.') {
                Some((e, x)) => (e, Some(x)),
                None => (r, None),
            },
        };
        // An assignment found but the element missing is a hard failure; the
        // template is not consulted.
        let found = match (assignment, template) {
            (Some(a), _) => a
                .elements
                .iter()
                .find(|(en, _, _, _)| en == elem)
                .map(|(_, off, size, _)| (*size, *off)),
            (_, Some(t)) => t
                .elements
                .iter()
                .find(|e| e.name == elem)
                .map(|e| (e.size, e.offset)),
            (None, None) => None,
        };
        let (size, offset) = found.ok_or(StructError)?;
        match ext {
            None => Ok(Some(match kind {
                ValueKind::Size => size,
                ValueKind::Offset => offset,
            })),
            Some(ext) => match kind {
                ValueKind::Size => get_final_size(ext.as_bytes(), size).map(Some),
                ValueKind::Offset => {
                    get_final_offset(ext.as_bytes(), size, offset, self.endianness).map(Some)
                }
            },
        }
    }

    /// `RegisterOperand` (1078–1111): the `SIZE`/`OFFSET` fallback for
    /// register names — the field size via `GetRegister` (operand 1, which
    /// reports its own diagnostics on failure).
    pub fn register_operand(
        &self,
        name: &str,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Option<u32> {
        let mut cx = ArgCx::new(pass, location, diags, &|_| Err(()), Endianness::Little);
        let (_, field) = get_register(name, 1, self.core, &mut cx)?;
        // `Register SIZE(%s) = %d`, pass 1 with -z only.
        tracing::debug!(operand = name, size = field.size(), "register size operand");
        Some(field.size())
    }

    /// `StructParamProcess` (527–660): rewrites one term before operand
    /// parsing — instance names to registers, `SIZE()`/`OFFSET()` to a
    /// decimal number wrapped in spaces. Reports its own failures and returns
    /// `Err`; the caller then adds `Error in struct parsing parameter %d`
    /// A rewritten term ≥ 128 bytes fails silently, also
    /// like the C (654–656).
    ///
    /// # Errors
    /// Any `SIZE()`/`OFFSET()` syntax failure, an over-long candidate name,
    /// or a rewritten term of 128+ bytes; the syntax failures are reported
    /// through `diags`, the length ones are silent, like the C.
    pub fn param_process(
        &self,
        source: &str,
        param_idx: u32,
        pass: u8,
        location: &Location,
        diags: &mut Diagnostics,
    ) -> Result<String, StructError> {
        let src = source.as_bytes();
        let at = |idx: usize| -> u8 { src.get(idx).copied().unwrap_or(0) };
        let mut out: Vec<u8> = Vec::with_capacity(src.len());
        let mut idx = 0usize;

        while idx < src.len() {
            let c = src[idx];
            if c.is_ascii_digit() {
                // A digit-led run is copied whole: `0x1F`, `0b101`, `1abc`.
                loop {
                    out.push(src[idx]);
                    idx += 1;
                    if !is_label_char(at(idx), false) {
                        break;
                    }
                }
            } else if !is_label_char(c, true) {
                out.push(c);
                idx += 1;
            } else {
                // Candidate name: `NAME` or `NAME.ELEM` — the scan stops at a
                // non-label char that is not `.`, or at a second `.`.
                let start = idx;
                idx += 1;
                let mut onedot = false;
                while idx < src.len() {
                    let d = src[idx];
                    if d == b'.' {
                        if onedot {
                            break;
                        }
                        onedot = true;
                    } else if !is_label_char(d, false) {
                        break;
                    }
                    idx += 1;
                }
                let name = &source[start..idx];
                if name.len() >= STRUCT_NAME_LEN {
                    report_error(
                        DiagCode::E120,
                        diags,
                        pass,
                        location,
                        format!("Parameter {param_idx}: Name too long"),
                    );
                    return Err(StructError);
                }
                if name == "SIZE" || name == "OFFSET" {
                    let kind = if name == "SIZE" {
                        ValueKind::Size
                    } else {
                        ValueKind::Offset
                    };
                    while at(idx) == b' ' || at(idx) == b'\t' {
                        idx += 1;
                    }
                    if at(idx) != b'(' {
                        report_error(
                            DiagCode::E121,
                            diags,
                            pass,
                            location,
                            "Missing '(' on SIZE/OFFSET".to_owned(),
                        );
                        return Err(StructError);
                    }
                    idx += 1;
                    while at(idx) == b' ' || at(idx) == b'\t' {
                        idx += 1;
                    }
                    // Operand name: label chars and dots, no first-char rule.
                    let op_start = idx;
                    while idx < src.len() && (is_label_char(src[idx], false) || src[idx] == b'.') {
                        idx += 1;
                    }
                    if idx == op_start {
                        report_error(
                            DiagCode::E123,
                            diags,
                            pass,
                            location,
                            "Malformed SIZE/OFFSET operand".to_owned(),
                        );
                        return Err(StructError);
                    }
                    let operand = &source[op_start..idx];
                    while at(idx) == b' ' || at(idx) == b'\t' {
                        idx += 1;
                    }
                    if at(idx) != b')' {
                        report_error(
                            DiagCode::E122,
                            diags,
                            pass,
                            location,
                            "Missing ')' on SIZE/OFFSET".to_owned(),
                        );
                        return Err(StructError);
                    }
                    idx += 1;
                    // `&&` order at 616–617: the register fallback runs only
                    // after the struct lookup failed, and GetRegister's error
                    // prints first.
                    let value = if let Ok(Some(value)) = self.value_operand(kind, operand) {
                        value
                    } else if let Some(value) =
                        self.register_operand(operand, pass, location, diags)
                    {
                        value
                    } else {
                        report_error(
                            DiagCode::E124,
                            diags,
                            pass,
                            location,
                            format!("Illegal SIZE/OFFSET operand '{operand}'"),
                        );
                        return Err(StructError);
                    };
                    // `sprintf(tmpname, " %d ", value)` — spaces included.
                    out.extend_from_slice(format!(" {value} ").as_bytes());
                } else {
                    match self.name_check(name) {
                        Some(mapped) => out.extend_from_slice(mapped.as_bytes()),
                        None => out.extend_from_slice(&src[start..idx]),
                    }
                    // Any further dots are register field modifiers.
                    if at(idx) == b'.' {
                        loop {
                            out.push(src[idx]);
                            idx += 1;
                            let d = at(idx);
                            if !(is_label_char(d, false) || d == b'.') {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if out.len() >= STRUCT_NAME_LEN {
            return Err(StructError);
        }
        // The scan only copies bytes or inserts ASCII, so the output is
        // valid UTF-8 whenever the input was; an invalid result cannot happen.
        match String::from_utf8(out) {
            Ok(text) => Ok(text),
            Err(_) => Err(StructError),
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// A context over the test location and diagnostic buffer. `location`
    /// must outlive the call.
    fn cx<'a>(location: &'a Location, diags: &'a mut Diagnostics) -> ArgCx<'a> {
        ArgCx::new(1, location, diags, &|_| Err(()), Endianness::Little)
    }

    fn loc() -> Location {
        Location {
            file: "test.p".to_owned(),
            line: 1,
        }
    }

    fn last(diags: &Diagnostics) -> String {
        diags
            .items()
            .last()
            .map_or_else(String::new, |d| d.message.clone())
    }

    /// The notes' running example: `HDR = {u32 len; u16 flag; u8 f0; u8 f1}`
    /// assigned at `r5` as `h` (little-endian unless said otherwise).
    fn hdr(endianness: Endianness) -> (Structs, Diagnostics) {
        let loc = loc();
        let mut st = Structs::new(endianness, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("HDR", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        for (name, size) in [("len", 4u32), ("flag", 2), ("f0", 1), ("f1", 1)] {
            st.add_element(name, size, false, 1, &loc, &mut diags)
                .unwrap();
        }
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "h",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        (st, diags)
    }

    // --- GetRegister (the struct-path slice) ---

    #[test]
    fn register_parses_the_documented_forms() {
        let loc = loc();
        let mut diags = Diagnostics::new();
        for (src, reg, field) in [
            ("r5", 5u32, Field::Full),
            ("R31", 31, Field::Full),
            ("r005", 5, Field::Full),
            ("r0.w0", 0, Field::W0),
            ("r5.w1", 5, Field::W1),
            ("r5.w2", 5, Field::W2),
            ("R5.W1", 5, Field::W1),
            ("r5.b0", 5, Field::B0),
            ("r5.b3", 5, Field::B3),
            // Offsets accumulate: `w1.b0` is byte 1 again, i.e. B1. Reference:
            // `mov r5.w1.b0, r6` encodes identically to `mov r5.b1, r6`.
            ("r5.w1.b0", 5, Field::B1),
            ("r5.w0.b1", 5, Field::B1),
        ] {
            assert_eq!(
                get_register(src, 2, 1, &mut cx(&loc, &mut diags)),
                Some((reg, field)),
                "{src}"
            );
        }
        assert!(diags.items().is_empty());
    }

    #[test]
    fn register_rejects_bad_forms_with_the_reference_message() {
        let loc = loc();
        let mut diags = Diagnostics::new();
        for src in [
            "r32", "r5.w3", "r5.b4", "r5x", "r5.", "5", "", "x5", "r5.w", "r5.w1.b2", "r5.b1.w0",
            "r", "R",
        ] {
            assert_eq!(
                get_register(src, 2, 1, &mut cx(&loc, &mut diags)),
                None,
                "{src}"
            );
            assert_eq!(
                last(&diags),
                format!("Operand 2 '{src}' invalid register or register mode"),
                "{src}"
            );
        }
    }

    #[test]
    fn register_bit_fields_are_not_allowed_here() {
        let loc = loc();
        let mut diags = Diagnostics::new();
        assert_eq!(get_register("r5.t3", 1, 1, &mut cx(&loc, &mut diags)), None);
        assert_eq!(last(&diags), "Operand 1 use of .T field not allowed here");
    }

    #[test]
    fn core_v0_rejects_a_second_field_suffix_only() {
        let loc = loc();
        let mut diags = Diagnostics::new();
        // One suffix is fine on V0; a second is what the gate rejects.
        assert_eq!(
            get_register("r5.w1", 2, 0, &mut cx(&loc, &mut diags)),
            Some((5, Field::W1))
        );
        assert_eq!(
            get_register("r5.w1.b0", 2, 0, &mut cx(&loc, &mut diags)),
            None
        );
        assert_eq!(
            last(&diags),
            "Operand 2 'r5.w1.b0' invalid register or register mode"
        );
        assert_eq!(
            get_register("r5.w1.b0", 2, 1, &mut cx(&loc, &mut diags)),
            Some((5, Field::B1))
        );
    }

    // --- GetRegname ---

    #[test]
    fn regname_little_endian_uses_the_raw_byte_offset() {
        assert_eq!(get_regname(20, 4, Endianness::Little), "R5");
        assert_eq!(get_regname(24, 2, Endianness::Little), "R6.w0");
        assert_eq!(get_regname(26, 2, Endianness::Little), "R6.w2");
        assert_eq!(get_regname(21, 2, Endianness::Little), "R5.w1");
        assert_eq!(get_regname(26, 1, Endianness::Little), "R6.b2");
        assert_eq!(get_regname(27, 1, Endianness::Little), "R6.b3");
    }

    #[test]
    fn regname_big_endian_mirrors_the_byte() {
        assert_eq!(get_regname(20, 4, Endianness::Big), "R5");
        assert_eq!(get_regname(24, 2, Endianness::Big), "R6.w2");
        assert_eq!(get_regname(20, 2, Endianness::Big), "R5.w2");
        assert_eq!(get_regname(26, 1, Endianness::Big), "R6.b1");
        assert_eq!(get_regname(27, 1, Endianness::Big), "R6.b0");
        assert_eq!(get_regname(20, 1, Endianness::Big), "R5.b3");
    }

    // --- template definition ---

    #[test]
    fn struct_new_rejects_nesting_and_leaves_the_outer_open() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.struct_new("U", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Structure cannot be nested");
        // The outer template is still open: elements land in it.
        st.add_element("a", 4, false, 1, &loc, &mut diags).unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap();
        assert!(st.check_struct("T"));
        assert!(!st.check_struct("U"));
    }

    #[test]
    fn struct_new_is_illegal_on_v0() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 0);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(
            last(&diags),
            ".struct is illegal with the specified core version"
        );
    }

    #[test]
    fn struct_new_reports_checkname_in_the_c_order() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        let reserved = NameFlags {
            is_reserved: true,
            ..NameFlags::default()
        };
        st.struct_new("T", reserved, 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Illegal use of reserved word 'T'");
        let label = NameFlags {
            is_label: true,
            is_macro: true,
            ..NameFlags::default()
        };
        st.struct_new("T", label, 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "'T' is already a label");
        let equate = NameFlags {
            is_equate: true,
            ..NameFlags::default()
        };
        st.struct_new("T", equate, 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "'T' is already an equate");
        let mac = NameFlags {
            is_macro: true,
            ..NameFlags::default()
        };
        st.struct_new("T", mac, 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "'T' is already a macro");
        // A second template with the same name comes from this module's tables:
        // define T, close it, then declare it again.
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("a", 4, false, 1, &loc, &mut diags).unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "'T' is already a structure or scope");
    }

    #[test]
    fn names_of_128_chars_are_too_long() {
        let loc = loc();
        let long = "n".repeat(128);
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new(&long, NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Structure name too long");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E104)));
        // The same bound via `.assign` and `.enter`, with their own wordings.
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("a", 4, false, 1, &loc, &mut diags).unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r5",
                re_name: "*",
                def_name: &long,
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Structure name too long");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E104)));
        st.enter(&long, NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Scope name too long");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E116)));
        st.struct_new("U", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element(&long, 1, false, 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Element name too long");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E109)));
    }

    #[test]
    fn add_element_without_a_struct_reports_and_fails() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.add_element("a", 4, false, 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Cannot add element - missing .struct");
    }

    #[test]
    fn reserved_element_is_skipped_but_the_line_stands() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        // Return 0 in the C: reported, skipped, not an error for the caller.
        st.add_element("r5", 4, true, 1, &loc, &mut diags).unwrap();
        assert_eq!(last(&diags), "Illegal use of reserved word 'r5'");
        st.add_element("a", 4, false, 1, &loc, &mut diags).unwrap();
        assert!(st.check_struct("T"));
        st.struct_end(1, &loc, &mut diags).unwrap();
    }

    #[test]
    fn duplicate_elements_and_the_64_limit() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("e0", 1, false, 1, &loc, &mut diags).unwrap();
        // The duplicate check runs after the count check, so it needs room.
        st.add_element("e0", 1, false, 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Duplicate element name");
        for i in 1..64 {
            st.add_element(&format!("e{i}"), 1, false, 1, &loc, &mut diags)
                .unwrap();
        }
        st.add_element("more", 1, false, 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "Max element count (64) exceeded");
        // State survives: `.ends` still closes a full template.
        st.struct_end(1, &loc, &mut diags).unwrap();
    }

    #[test]
    fn element_offsets_are_packed() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("a", 1, false, 1, &loc, &mut diags).unwrap();
        st.add_element("b", 2, false, 1, &loc, &mut diags).unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r5",
                re_name: "*",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        assert_eq!(st.name_check("x"), Some("R5.b0".to_owned()));
        assert_eq!(st.name_check("x.b"), Some("R5.w1".to_owned()));
        assert_eq!(st.value_operand(ValueKind::Size, "x"), Ok(Some(3)));
        assert_eq!(st.value_operand(ValueKind::Offset, "x.b"), Ok(Some(1)));
    }

    // --- `.ends` ---

    #[test]
    fn ends_without_a_struct_is_a_mismatch() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_end(1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Structure .struct/.ends mismatch");
    }

    #[test]
    fn an_empty_template_is_reported_and_kept() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Structure must have at least 1 element");
        // The empty template stays registered and can only be `*`-assigned.
        assert!(st.check_struct("T"));
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r1",
                re_name: "r1",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Range error, parameter 3 should be 'R0'");
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r5",
                re_name: "*",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        // `BaseReg` stays the empty string: the instance rewrites to nothing.
        assert_eq!(st.name_check("x"), Some(String::new()));
        assert_eq!(
            st.param_process("x", 1, 1, &loc, &mut diags),
            Ok(String::new())
        );
    }

    // --- `.assign` ---

    #[test]
    fn assign_while_defining_a_structure_is_rejected() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("a", 4, false, 1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r5",
                re_name: "*",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Cannot assign while defining a structure");
    }

    #[test]
    fn assign_after_leaving_root_is_outside_a_scope() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.leave("_ROOT_", 1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Cannot assign outside of a scope");
    }

    #[test]
    fn assign_reports_getregister_diagnostics_for_operands_2_and_3() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "zz",
                re_name: "*",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(
            last(&diags),
            "Operand 2 'zz' invalid register or register mode"
        );
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5.t0",
                re_name: "*",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Operand 2 use of .T field not allowed here");
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "zz",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(
            last(&diags),
            "Operand 3 'zz' invalid register or register mode"
        );
    }

    #[test]
    fn assign_needs_the_template() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.assign(
            StructAssignNames {
                template_name: "NOPE",
                rs_name: "r5",
                re_name: "*",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Structure 'NOPE' not defined");
    }

    #[test]
    fn assign_range_suggestion_names_the_last_data_field() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        // Sixteen u32 elements: 64 bytes.
        st.struct_new("BIG", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        for i in 0..16 {
            st.add_element(&format!("e{i}"), 4, false, 1, &loc, &mut diags)
                .unwrap();
        }
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "BIG",
                rs_name: "r0",
                re_name: "r15",
                def_name: "b",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        // One register short: 64 bytes at r0 want `Re = r15`.
        st.assign(
            StructAssignNames {
                template_name: "BIG",
                rs_name: "r0",
                re_name: "r14",
                def_name: "c",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Range error, parameter 3 should be 'R15'");
    }

    #[test]
    fn three_bytes_at_r1_want_r1_b2() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T3", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        for (name, size) in [("a", 1u32), ("b", 1), ("c", 1)] {
            st.add_element(name, size, false, 1, &loc, &mut diags)
                .unwrap();
        }
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "T3",
                rs_name: "r1",
                re_name: "r1.b1",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Range error, parameter 3 should be 'R1.b2'");
        st.assign(
            StructAssignNames {
                template_name: "T3",
                rs_name: "r1",
                re_name: "r1.b2",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
    }

    #[test]
    fn assign_alignment_errors_are_1_based_and_endian_independent() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Big, 1);
        let mut diags = Diagnostics::new();
        st.struct_new("T", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.add_element("a", 1, false, 1, &loc, &mut diags).unwrap();
        st.add_element("b", 4, false, 1, &loc, &mut diags).unwrap();
        st.struct_end(1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "T",
                rs_name: "r5",
                re_name: "*",
                def_name: "x",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Register alignment error on element 2");
    }

    #[test]
    fn assign_range_check_runs_before_the_name_check() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        let label = NameFlags {
            is_label: true,
            ..NameFlags::default()
        };
        // A wrong range masks the colliding instance name. 8 bytes at r5 end
        // in R6; the suggestion names the size-4 register holding them.
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "r5",
                def_name: "h",
            },
            label,
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Range error, parameter 3 should be 'R6'");
    }

    #[test]
    fn assign_reports_checkname_for_the_instance() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        let label = NameFlags {
            is_label: true,
            ..NameFlags::default()
        };
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "h",
            },
            label,
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "'h' is already a label");
    }

    // --- mapping tables (HDR at r5, values from the porting notes) ---

    #[test]
    fn hdr_maps_little_endian() {
        let (st, _diags) = hdr(Endianness::Little);
        assert_eq!(st.name_check("h"), Some("R5".to_owned()));
        assert_eq!(st.name_check("h.len"), Some("R5".to_owned()));
        assert_eq!(st.name_check("h.flag"), Some("R6.w0".to_owned()));
        assert_eq!(st.name_check("h.f0"), Some("R6.b2".to_owned()));
        assert_eq!(st.name_check("h.f1"), Some("R6.b3".to_owned()));
        assert_eq!(st.name_check("h.nope"), None);
        // Templates are never substituted in operands.
        assert_eq!(st.name_check("HDR"), None);
        // The tail after the element keeps its field modifier.
        assert_eq!(st.name_check("h.flag.w1"), Some("R6.w0".to_owned()));
    }

    #[test]
    fn hdr_maps_big_endian() {
        let (st, _diags) = hdr(Endianness::Big);
        assert_eq!(st.name_check("h.flag"), Some("R6.w2".to_owned()));
        assert_eq!(st.name_check("h.f0"), Some("R6.b1".to_owned()));
        assert_eq!(st.name_check("h.f1"), Some("R6.b0".to_owned()));
    }

    #[test]
    fn size_and_offset_semantics_little_endian() {
        let (st, _diags) = hdr(Endianness::Little);
        let sz = ValueKind::Size;
        let off = ValueKind::Offset;
        assert_eq!(st.value_operand(sz, "HDR"), Ok(Some(8)));
        assert_eq!(st.value_operand(off, "HDR"), Ok(Some(0)));
        assert_eq!(st.value_operand(sz, "HDR.flag"), Ok(Some(2)));
        assert_eq!(st.value_operand(off, "HDR.flag"), Ok(Some(4)));
        // Reference: `OFFSET(HDR.flag.w1)` is an error — the W bound check is
        // identical to SIZE's, and `flag` is 2 bytes (3 > 2).
        assert_eq!(st.value_operand(off, "HDR.flag.w1"), Err(StructError));
        assert_eq!(st.value_operand(off, "HDR.flag.b0"), Ok(Some(4)));
        assert_eq!(st.value_operand(off, "HDR.flag.b1"), Ok(Some(5)));
        assert_eq!(st.value_operand(off, "HDR.len.b3"), Ok(Some(3)));
        assert_eq!(st.value_operand(sz, "HDR.len.w1"), Ok(Some(2)));
        assert_eq!(st.value_operand(sz, "HDR.len.b3"), Ok(Some(1)));
        // Through the instance: same records.
        assert_eq!(st.value_operand(sz, "h"), Ok(Some(8)));
        assert_eq!(st.value_operand(off, "h.flag.b1"), Ok(Some(5)));
        // A trailing dot reads like no element at all.
        assert_eq!(st.value_operand(off, "HDR."), Ok(Some(0)));
        assert_eq!(st.value_operand(sz, "HDR."), Ok(Some(8)));
    }

    #[test]
    fn size_and_offset_semantics_big_endian() {
        let (st, _diags) = hdr(Endianness::Big);
        let sz = ValueKind::Size;
        let off = ValueKind::Offset;
        assert_eq!(st.value_operand(off, "h.flag.b0"), Ok(Some(5)));
        assert_eq!(st.value_operand(off, "h.flag.b1"), Ok(Some(4)));
        assert_eq!(st.value_operand(off, "h.flag.w0"), Ok(Some(4)));
        assert_eq!(st.value_operand(off, "h.f0"), Ok(Some(6)));
        assert_eq!(st.value_operand(off, "h.f1"), Ok(Some(7)));
        assert_eq!(st.value_operand(sz, "h.flag.w1"), Err(StructError));
    }

    #[test]
    fn size_and_offset_error_and_fallback_cases() {
        let (st, _diags) = hdr(Endianness::Little);
        let sz = ValueKind::Size;
        // Sub-fields that do not fit.
        assert_eq!(st.value_operand(sz, "HDR.len.b4"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.flag.w1"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.flag.b2"), Err(StructError));
        // Unknown elements are hard failures, not fallbacks.
        assert_eq!(st.value_operand(sz, "HDR.x"), Err(StructError));
        assert_eq!(st.value_operand(sz, "h.x"), Err(StructError));
        // Malformed extensions: too long, too short, non-B/W, non-digit.
        assert_eq!(st.value_operand(sz, "HDR.len.b0x"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.len.w01"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.len.b"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.len.xx"), Err(StructError));
        assert_eq!(st.value_operand(sz, "HDR.len.b."), Err(StructError));
        // Registers (and anything else) fall back to RegisterOperand.
        assert_eq!(st.value_operand(sz, "r9.w1"), Ok(None));
        assert_eq!(st.value_operand(sz, "r9"), Ok(None));
        assert_eq!(st.value_operand(sz, "zz"), Ok(None));
    }

    // --- param_process (term rewriting) ---

    #[test]
    fn param_process_rewrites_instances_and_field_modifiers() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        let run = |term: &str, diags: &mut Diagnostics| st.param_process(term, 1, 1, &loc, diags);
        assert_eq!(run("h", &mut diags), Ok("R5".to_owned()));
        assert_eq!(run("h.flag", &mut diags), Ok("R6.w0".to_owned()));
        assert_eq!(run("h.flag.b1", &mut diags), Ok("R6.w0.b1".to_owned()));
        assert_eq!(run("h.f1.b0", &mut diags), Ok("R6.b3.b0".to_owned()));
        assert_eq!(run("h.nope", &mut diags), Ok("h.nope".to_owned()));
        assert_eq!(run("h.nope.x", &mut diags), Ok("h.nope.x".to_owned()));
        assert_eq!(run("#&h.len+1", &mut diags), Ok("#&R5+1".to_owned()));
        // One dot only: the tail after the second is copied verbatim.
        assert_eq!(run("a.b.c", &mut diags), Ok("a.b.c".to_owned()));
        // Digit-led terms and lower-case names are never rewritten.
        assert_eq!(run("0x1F+r5", &mut diags), Ok("0x1F+r5".to_owned()));
        assert_eq!(run("1abc", &mut diags), Ok("1abc".to_owned()));
        assert_eq!(run("size(hdr)", &mut diags), Ok("size(hdr)".to_owned()));
        assert_eq!(run("h.", &mut diags), Ok("h.".to_owned()));
    }

    #[test]
    fn param_process_rewrites_size_and_offset_with_spaces() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        let run = |term: &str, diags: &mut Diagnostics| st.param_process(term, 1, 1, &loc, diags);
        assert_eq!(run("SIZE(HDR)", &mut diags), Ok(" 8 ".to_owned()));
        assert_eq!(run("OFFSET(HDR)", &mut diags), Ok(" 0 ".to_owned()));
        assert_eq!(run("SIZE( HDR.flag )", &mut diags), Ok(" 2 ".to_owned()));
        assert_eq!(run("OFFSET(h.flag.b1)", &mut diags), Ok(" 5 ".to_owned()));
        assert_eq!(run("SIZE(h.flag.b1)", &mut diags), Ok(" 1 ".to_owned()));
        assert_eq!(run("SIZE(r9.w1)", &mut diags), Ok(" 2 ".to_owned()));
        assert_eq!(run("SIZE(r9)", &mut diags), Ok(" 4 ".to_owned()));
        // CmdType is ignored by the register fallback: OFFSET(r9.w1) is 2.
        assert_eq!(run("OFFSET(r9.w1)", &mut diags), Ok(" 2 ".to_owned()));
        assert_eq!(run("SIZE(HDR)+1", &mut diags), Ok(" 8 +1".to_owned()));
    }

    #[test]
    fn param_process_size_syntax_errors() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        let run = |term: &str, diags: &mut Diagnostics| st.param_process(term, 1, 1, &loc, diags);
        run("SIZE", &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Missing '(' on SIZE/OFFSET");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E121)));
        run("SIZE()", &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Malformed SIZE/OFFSET operand");
        run("SIZE(&r9)", &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Malformed SIZE/OFFSET operand");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E123)));
        run("SIZE(x", &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Missing ')' on SIZE/OFFSET");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E122)));
    }

    #[test]
    fn the_three_diagnostics_size_case() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        st.param_process("SIZE(HDR.x)", 1, 1, &loc, &mut diags)
            .unwrap_err();
        // Two of the three come from here; the caller adds
        // `Error in struct parsing parameter 1`.
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(
            messages,
            vec![
                "Operand 1 'HDR.x' invalid register or register mode".to_owned(),
                "Illegal SIZE/OFFSET operand 'HDR.x'".to_owned(),
            ]
        );
        let codes: Vec<_> = diags.items().iter().filter_map(|d| d.code).collect();
        assert_eq!(codes, vec![DiagCode::E011, DiagCode::E124]);
    }

    #[test]
    fn size_of_a_dot_t_register_reports_the_field_message() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        st.param_process("SIZE(r9.t3)", 1, 1, &loc, &mut diags)
            .unwrap_err();
        let messages: Vec<_> = diags.items().iter().map(|d| d.message.clone()).collect();
        assert_eq!(
            messages,
            vec![
                "Operand 1 use of .T field not allowed here".to_owned(),
                "Illegal SIZE/OFFSET operand 'r9.t3'".to_owned(),
            ]
        );
    }

    #[test]
    fn a_candidate_name_of_128_bytes_is_too_long() {
        let loc = loc();
        let (st, mut diags) = hdr(Endianness::Little);
        let long = "n".repeat(200);
        assert_eq!(
            st.param_process(&long, 1, 1, &loc, &mut diags),
            Err(StructError)
        );
        assert_eq!(last(&diags), "Parameter 1: Name too long");
        assert!(diags.items().iter().any(|d| d.code == Some(DiagCode::E120)));
    }

    // --- scopes ---

    #[test]
    fn assignments_are_visible_only_while_their_scope_is_open() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "inner",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        assert!(st.check_struct("inner"));
        st.leave("S", 1, &loc, &mut diags).unwrap();
        // The assignment is gone; the scope itself is still a known name.
        assert!(!st.check_struct("inner"));
        assert!(st.check_struct("S"));
        assert_eq!(st.name_check("inner"), None);
        st.using("S", 1, &loc, &mut diags).unwrap();
        assert_eq!(st.name_check("inner"), Some("R5".to_owned()));
    }

    #[test]
    fn enter_twice_collides_through_checkname() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(last(&diags), "'S' is already a structure or scope");
    }

    #[test]
    fn scope_command_errors_match_the_reference() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.leave("NOPE", 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Scope name undefined");
        st.using("NOPE", 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Scope name undefined");
        st.using("_ROOT_", 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Scope is already open");
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.leave("S", 1, &loc, &mut diags).unwrap();
        // Current walked past closed S and closed _ROOT_ to None; a second
        // leave of S now finds it closed.
        st.leave("S", 1, &loc, &mut diags).unwrap_err();
        assert_eq!(last(&diags), "Scope is not open");
        st.using("S", 1, &loc, &mut diags).unwrap();
        // Reopened while _ROOT_ stays closed: assignments still have a home.
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "y",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
    }

    #[test]
    fn enter_is_version_gated_but_leave_and_using_are_not() {
        let loc = loc();
        let mut st = Structs::new(Endianness::Little, 0);
        let mut diags = Diagnostics::new();
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap_err();
        assert_eq!(
            last(&diags),
            ".enter is illegal with the specified core version"
        );
        st.leave("_ROOT_", 1, &loc, &mut diags).unwrap();
        st.using("_ROOT_", 1, &loc, &mut diags).unwrap();
    }

    #[test]
    fn the_closest_open_assignment_wins() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.enter("S", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r6",
                re_name: "*",
                def_name: "v",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        // Newest first: the inner `v` shadows everything with its mapping.
        assert_eq!(st.name_check("v"), Some("R6".to_owned()));
        st.leave("S", 1, &loc, &mut diags).unwrap();
        // After closing S the inner assignment is invisible again; the outer
        // `h` (in _ROOT_, still open) is visible throughout.
        assert_eq!(st.name_check("v"), None);
        assert_eq!(st.name_check("h"), Some("R5".to_owned()));
    }

    #[test]
    fn leaving_a_nested_chain_walks_parents() {
        let loc = loc();
        let (mut st, mut diags) = hdr(Endianness::Little);
        st.enter("A", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.enter("B", NameFlags::default(), 1, &loc, &mut diags)
            .unwrap();
        st.leave("B", 1, &loc, &mut diags).unwrap();
        // Current walked to A (open).
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "in_a",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        st.leave("A", 1, &loc, &mut diags).unwrap();
        // Current walked to _ROOT_.
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "in_root",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap();
        st.leave("_ROOT_", 1, &loc, &mut diags).unwrap();
        st.assign(
            StructAssignNames {
                template_name: "HDR",
                rs_name: "r5",
                re_name: "*",
                def_name: "none",
            },
            NameFlags::default(),
            1,
            &loc,
            &mut diags,
        )
        .unwrap_err();
        assert_eq!(last(&diags), "Cannot assign outside of a scope");
    }
}
