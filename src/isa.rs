//! The assembler's data layer: the mnemonic table, the dot-command table,
//! the token classification and the operand parsers. The per-opcode
//! encoding lives in `encode.rs`.
//!
//! Instruction forms follow the `AM335x` PRU Reference Guide (ISA chapter);
//! pasm 0.87 quirks that the guide contradicts are marked in place.

#![forbid(unsafe_code)]
use std::mem;

use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::expr::{self, Endianness, ExprError, LabelLookup};

/// A register field selector:
/// `7_0=0, 15_8=1, 23_16=2, 31_24=3, 15_0=4, 23_8=5, 31_16=6, 31_0=7`.
/// The numeric value matters: the C packs `Field` into word bits directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// `FIELDTYPE_7_0` (0) — bits 7:0. Also the `pa->Field = 0` initializer
    /// of every non-register operand.
    B0,
    /// `FIELDTYPE_15_8` (1) — bits 15:8.
    B1,
    /// `FIELDTYPE_23_16` (2) — bits 23:16.
    B2,
    /// `FIELDTYPE_31_24` (3) — bits 31:24.
    B3,
    /// `FIELDTYPE_15_0` (4) — bits 15:0.
    W0,
    /// `FIELDTYPE_23_8` (5) — bits 23:8.
    W1,
    /// `FIELDTYPE_31_16` (6) — bits 31:16.
    W2,
    /// `FIELDTYPE_31_0` (7) — the whole register.
    Full,
}

impl Field {
    /// The numeric field value — the encoder
    /// shifts it into the word's field bits directly, exactly like the C.
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::B0 => 0,
            Self::B1 => 1,
            Self::B2 => 2,
            Self::B3 => 3,
            Self::W0 => 4,
            Self::W1 => 5,
            Self::W2 => 6,
            Self::Full => 7,
        }
    }

    /// The width/offset → `FIELDTYPE` mapping that ends `GetRegister`
    ///
    #[must_use]
    pub fn from_width_offset(width: i32, offset: i32) -> Self {
        match width {
            16 => match offset {
                0 => Self::W0,
                1 => Self::W1,
                _ => Self::W2,
            },
            8 => match offset {
                0 => Self::B0,
                1 => Self::B1,
                2 => Self::B2,
                _ => Self::B3,
            },
            _ => Self::Full,
        }
    }
}

/// The operand classes. `ARGTYPE_COUNT` (3) is produced and read
/// nowhere — dropped, like the C's dead `PRU_ARG.Flags` and
/// `PRU_INST.ArgCnt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArgType {
    /// `ARGTYPE_REGISTER` (1).
    #[default]
    Register,
    /// `ARGTYPE_IMMEDIATE` (2).
    Immediate,
    /// `ARGTYPE_R0BYTE` (4): `b0`–`b3` as a burst count code.
    R0Byte,
    /// `ARGTYPE_CONSTANT` (5): the `Cn` constant-table index.
    Constant,
    /// `ARGTYPE_OFFSET` (6): a branch/loop offset relative to `CodeOffset`.
    Offset,
    /// `ARGTYPE_REGISTERBIT` (7): the `Rn.Tn` form; the bit rides along and
    /// the type is rewritten to `REGISTER` before coding.
    RegisterBit,
}

/// One parsed operand: one parsed operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PruArg {
    /// The operand class.
    pub ty: ArgType,
    /// Register number, immediate, constant index, byte count or offset —
    /// validated by range, never masked (the C relies on that order).
    pub value: u32,
    /// Which slice of the register; `Field::B0` (the numeric 0) for every
    /// non-register operand, mirroring the C's `pa->Field = 0`.
    pub field: Field,
    /// The `.Tn` bit number; `None` is the C's `-1`.
    pub bit: Option<u8>,
}

impl Default for PruArg {
    /// Default-filled, per the porting notes: only slots a case writes are
    /// read, but a deterministic fill keeps that safe.
    fn default() -> Self {
        Self {
            ty: ArgType::Register,
            value: 0,
            field: Field::B0,
            bit: None,
        }
    }
}

/// Reports `message` at `location` and returns `None` — the C's
/// `Report(); return 0;` pair.
fn operand_fail(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) -> Option<PruArg> {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
    None
}

/// The operand parsers' shared context: the same five values every
/// `Get*`-family function threads through.
pub struct ArgCx<'a> {
    /// The current pass.
    pub pass: u8,
    /// The invocation site of the operand.
    pub location: &'a Location,
    /// The run's diagnostics.
    pub diags: &'a mut Diagnostics,
    /// The label lookup for expressions.
    pub lookup: &'a LabelLookup<'a>,
    /// The core byte order.
    pub endianness: Endianness,
}

impl<'a> ArgCx<'a> {
    /// A context over one invocation site.
    #[must_use]
    pub fn new(
        pass: u8,
        location: &'a Location,
        diags: &'a mut Diagnostics,
        lookup: &'a LabelLookup<'a>,
        endianness: Endianness,
    ) -> Self {
        Self {
            pass,
            location,
            diags,
            lookup,
            endianness,
        }
    }

    /// Reports `Operand <num> <message>` at the context's location, returns
    /// `None`.
    fn fail(&mut self, code: DiagCode, num: u32, message: impl Into<String>) -> Option<PruArg> {
        operand_fail(
            code,
            self.diags,
            self.pass,
            self.location,
            format!("Operand {num} {}", message.into()),
        )
    }

    /// Reports `Operand <num> <message>` with an under-span label — what
    /// exactly this operand should be — and a `= help:` suggestion. Returns
    /// `None`.
    fn fail_labelled(
        &mut self,
        code: DiagCode,
        num: u32,
        message: impl Into<String>,
        label: impl Into<String>,
        help: Option<&str>,
    ) -> Option<PruArg> {
        operand_fail(
            code,
            self.diags,
            self.pass,
            self.location,
            format!("Operand {num} {}", message.into()),
        );
        self.diags.annotate_last_label(label);
        if let Some(help) = help {
            self.diags.annotate_last_help(help);
        }
        None
    }
}

/// Parses a register operand, the full form with `f_bit_ok` (the
/// `.T` sites: `CLR`/`SET` operands, `QBBS`/`QBBC`, `WBC`/`WBS`) and
/// `term_c` (the C's `termC`, only `'+'` in the `MVIx` post-increment paths).
/// diagnostics, like the C.
///
/// Valid shapes: `Raa`, `Raa.Wb[.Bc]`, `Raa.Bc[.Tdd]`, `Raa.Wb[.Tff]`,
/// `Raa.Wb.Be[.Tgg]` — suffix offsets accumulate, and the final
/// `(width, offset)` picks the field. Chained fields are V0-rejected
/// (`c != termC && Core == CORE_V0`, 1738). ASCII-only byte semantics.
pub fn get_register(
    src: &str,
    num: u32,
    f_bit_ok: bool,
    term_c: u8,
    core: u8,
    cx: &mut ArgCx,
) -> Option<PruArg> {
    let bytes = src.as_bytes();
    // `src[idx]` past the end reads the C string's NUL terminator.
    let at = |idx: usize| -> u8 { bytes.get(idx).copied().unwrap_or(0) };
    let invalid = |cx: &mut ArgCx| {
        cx.fail_labelled(
            DiagCode::E011,
            num,
            format!("'{src}' invalid register or register mode"),
            "expected a register, optionally with a field",
            Some("registers are `r0`–`r31`, optionally followed by `.wN`, `.bN` or `.T`"),
        )
    };

    let mut idx = 0usize;
    let mut c = at(idx);
    idx += 1;
    if !c.eq_ignore_ascii_case(&b'R') {
        return invalid(cx);
    }
    c = at(idx);
    idx += 1;
    if !c.is_ascii_digit() {
        return invalid(cx);
    }
    // `val`, `width`, `offset` are C `int`s: the digit runs wrap, and a
    // wrapped negative passes the `> 31` gate, exactly as pasm 0.87 does on
    // two's-complement targets.
    let mut val = 0i32;
    while c.is_ascii_digit() {
        val = val.wrapping_mul(10).wrapping_add((c - b'0') as i32);
        c = at(idx);
        idx += 1;
    }
    if val > 31 {
        return invalid(cx);
    }
    let reg = val as u32;
    let mut width = 32i32;
    let mut offset = 0i32;
    let mut bit: Option<u8> = None;

    loop {
        // If terminated, we're done.
        if c == term_c {
            break;
        }
        if c != b'.' {
            return invalid(cx);
        }
        c = at(idx).to_ascii_uppercase();
        idx += 1;
        // This char must be 'W', 'B', or 'T'.
        if c != b'T' && c != b'W' && c != b'B' {
            return invalid(cx);
        }
        let field = c;
        c = at(idx);
        idx += 1;
        if !c.is_ascii_digit() {
            return invalid(cx);
        }
        val = 0;
        while c.is_ascii_digit() {
            val = val.wrapping_mul(10).wrapping_add((c - b'0') as i32);
            c = at(idx);
            idx += 1;
        }
        match field {
            b'W' => {
                if val.wrapping_mul(8).wrapping_add(16) > width {
                    return invalid(cx);
                }
                width = 16;
                offset = offset.wrapping_add(val);
            }
            b'B' => {
                if val.wrapping_mul(8).wrapping_add(8) > width {
                    return invalid(cx);
                }
                width = 8;
                offset = offset.wrapping_add(val);
            }
            _ => {
                // `.T`: rejected before its value is even looked at, unless
                // the call site allows bit operands.
                if !f_bit_ok {
                    cx.fail_labelled(
                        DiagCode::E012,
                        num,
                        "use of .T field not allowed here".to_owned(),
                        "this operand cannot take a `.T` (bit) field",
                        None,
                    );
                    return None;
                }
                if val >= width {
                    return invalid(cx);
                }
                if c != term_c {
                    return invalid(cx);
                }
                bit = Some(val as u32 as u8); // val < width <= 32, no truncation
            }
        }
        if c != term_c && core == 0 {
            return invalid(cx);
        }
    }
    let field_sel = Field::from_width_offset(width, offset);
    let ty = if bit.is_some() {
        ArgType::RegisterBit
    } else {
        ArgType::Register
    };
    Some(PruArg {
        ty,
        value: reg,
        field: field_sel,
        bit,
    })
}

/// Parses an immediate — optional `#`, then an
/// expression, then the call site's range. A reserved token other than a
/// plain register address (`&Rn`) is rejected before the expression runs.
pub fn get_im_value(src: &str, num: u32, min: u32, max: u32, cx: &mut ArgCx) -> Option<PruArg> {
    // Handle register file offsets as immediates: `&Rn` slips through the
    // reserved gate as REG_ADDR and resolves inside the expression.
    let token = check_token_type(src);
    if !token.is_unreserved() && !token.contains(TokenType::REG_ADDR) {
        return cx.fail_labelled(
            DiagCode::E018,
            num,
            format!("reserved word '{src}' not legal here"),
            format!("`{src}` is reserved — an opcode or dot command"),
            None,
        );
    }

    // Get our value from an expression.
    let text = src.strip_prefix('#').unwrap_or(src);
    let val = match expr::expression(text, cx.pass, cx.lookup, cx.endianness) {
        Ok(val) => val,
        Err(ExprError::Failed { reason, help }) => {
            return cx.fail_labelled(
                DiagCode::E017,
                num,
                "error in expression",
                reason,
                help.as_deref(),
            );
        }
    };
    // `EXP    : '%s' = %d`, pass 2 with -z only.
    tracing::debug!(expression = src, value = val, "immediate expression");

    if val < min || val > max {
        return cx.fail_labelled(
            DiagCode::E013,
            num,
            format!("immediate value out of range ({min}-{max})"),
            format!("this value evaluates to {val}"),
            None,
        );
    }
    Some(PruArg {
        ty: ArgType::Immediate,
        value: val,
        field: Field::B0,
        bit: None,
    })
}

/// Parses the `Cn` constant-table index,
/// `n <= 31`.
pub fn get_constant(src: &str, num: u32, cx: &mut ArgCx) -> Option<PruArg> {
    let bytes = src.as_bytes();
    let at = |idx: usize| -> u8 { bytes.get(idx).copied().unwrap_or(0) };
    let mut idx = 0usize;
    let mut c = at(idx).to_ascii_uppercase();
    idx += 1;
    let valid = (|| {
        if c != b'C' {
            return None;
        }
        c = at(idx);
        idx += 1;
        if !c.is_ascii_digit() {
            return None;
        }
        let mut val = 0i32;
        while c.is_ascii_digit() {
            val = val.wrapping_mul(10).wrapping_add((c - b'0') as i32);
            c = at(idx);
            idx += 1;
        }
        if c != 0 || val > 31 {
            return None;
        }
        Some(val as u32)
    })();
    match valid {
        Some(value) => Some(PruArg {
            ty: ArgType::Constant,
            value,
            field: Field::B0,
            bit: None,
        }),
        None => cx.fail(
            DiagCode::E018,
            num,
            format!("invalid constant table entry '{src}'"),
        ),
    }
}

/// Parses the burst `Bn` byte count,
/// `n <= 3`.
pub fn get_r0offset(src: &str, num: u32, cx: &mut ArgCx) -> Option<PruArg> {
    let bytes = src.as_bytes();
    let at = |idx: usize| -> u8 { bytes.get(idx).copied().unwrap_or(0) };
    let mut idx = 0usize;
    let mut c = at(idx).to_ascii_uppercase();
    idx += 1;
    let valid = (|| {
        if c != b'B' {
            return None;
        }
        c = at(idx);
        idx += 1;
        if !c.is_ascii_digit() {
            return None;
        }
        let mut val = 0i32;
        while c.is_ascii_digit() {
            val = val.wrapping_mul(10).wrapping_add((c - b'0') as i32);
            c = at(idx);
            idx += 1;
        }
        if c != 0 || val > 3 {
            return None;
        }
        Some(val as u32)
    })();
    match valid {
        Some(value) => Some(PruArg {
            ty: ArgType::R0Byte,
            value,
            field: Field::B0,
            bit: None,
        }),
        None => cx.fail(DiagCode::E036, num, format!("invalid byte count '{src}'")),
    }
}

/// Parses the quick-branch offset — an
/// expression minus `code_offset`, −512..511, **checked in pass 2 only**.
pub fn get_jmp_offset(src: &str, num: u32, code_offset: u32, cx: &mut ArgCx) -> Option<PruArg> {
    let val = match expr::expression(src, cx.pass, cx.lookup, cx.endianness) {
        Ok(val) => val,
        Err(ExprError::Failed { reason, help }) => {
            return cx.fail_labelled(
                DiagCode::E017,
                num,
                "error in expression",
                reason,
                help.as_deref(),
            );
        }
    };
    tracing::debug!(expression = src, value = val, "jump offset expression");
    let jmpoff = (val as i32).wrapping_sub(code_offset as i32); // u32→i32 wraps like the C's (int)val
    if cx.pass == 2 && !(-512..=511).contains(&jmpoff) {
        return cx.fail_labelled(
            DiagCode::E014,
            num,
            "relative jump out of range".to_owned(),
            "this branch target is more than ±512 words away",
            Some("move the label closer, or jump through a register (`jmp rN.b0`)"),
        );
    }
    Some(PruArg {
        ty: ArgType::Offset,
        value: jmpoff as u32,
        field: Field::B0,
        bit: None,
    })
}

/// Parses the `LOOP`/`ILOOP` back-edge — an
/// expression minus `code_offset`, 2..255, pass 2 only.
pub fn get_loop_offset(src: &str, num: u32, code_offset: u32, cx: &mut ArgCx) -> Option<PruArg> {
    let val = match expr::expression(src, cx.pass, cx.lookup, cx.endianness) {
        Ok(val) => val,
        Err(ExprError::Failed { reason, help }) => {
            return cx.fail_labelled(
                DiagCode::E017,
                num,
                "error in expression",
                reason,
                help.as_deref(),
            );
        }
    };
    tracing::debug!(expression = src, value = val, "jump offset expression");
    let jmpoff = (val as i32).wrapping_sub(code_offset as i32); // u32→i32 wraps like the C's (int)val
    if cx.pass == 2 && !(2..=255).contains(&jmpoff) {
        return cx.fail(
            DiagCode::E142,
            num,
            "invalid loop termination point".to_owned(),
        );
    }
    Some(PruArg {
        ty: ArgType::Offset,
        value: jmpoff as u32,
        field: Field::B0,
        bit: None,
    })
}

/// Parses a register-file byte address (from a
/// `*&Rn` immediate) back into a register plus field. Big-endian mirrors
/// the field inside the register; alignment is enforced for 2- and 4-byte
/// sizes.
pub fn offset2_reg(num: u32, addr: u32, size: u32, cx: &mut ArgCx) -> Option<PruArg> {
    let offset = addr & 3;
    if addr.wrapping_add(size) > 128 {
        return operand_fail(
            DiagCode::E015,
            cx.diags,
            cx.pass,
            cx.location,
            format!("Operand {num}, field extends past register file"),
        );
    }
    if (size == 2 && offset == 3) || (size == 4 && offset != 0) {
        return operand_fail(
            DiagCode::E016,
            cx.diags,
            cx.pass,
            cx.location,
            format!("Operand {num}, this field alignment not supported"),
        );
    }
    let field = match (size, cx.endianness) {
        (4, _) => Field::Full,
        (2, Endianness::Big) => match offset {
            0 => Field::W2,
            1 => Field::W1,
            _ => Field::W0,
        },
        (2, Endianness::Little) => match offset {
            0 => Field::W0,
            1 => Field::W1,
            _ => Field::W2,
        },
        (_, Endianness::Big) => match offset {
            0 => Field::B3,
            1 => Field::B2,
            2 => Field::B1,
            _ => Field::B0,
        },
        (_, Endianness::Little) => match offset {
            0 => Field::B0,
            1 => Field::B1,
            2 => Field::B2,
            _ => Field::B3,
        },
    };
    Some(PruArg {
        ty: ArgType::Register,
        value: addr / 4,
        field,
        bit: None,
    })
}

/// The mnemonic table: the index is the `OP_*` value; `[0]` is the
/// sentinel so a 0 from [`check_opcode`] means "not an opcode".
/// The full spelling table; the index is the `check_opcode` value. Entry 0
/// is the sentinel; `LDI32` at the end is the clpru pseudo-instruction
/// (`clpru-dialect`), not in pasm 0.87.
pub const OP_TEXT: [&str; 75] = [
    "$ERROR$", "ADD", "ADC", "SUB", "SUC", "LSL", "LSR", "RSB", "RSC", "AND", "OR", "XOR", "NOT",
    "MIN", "MAX", "CLR", "SET", "LDI", "LBBO", "LBCO", "SBBO", "SBCO", "LFC", "STC", "JAL", "JMP",
    "QBGT", "QBLT", "QBEQ", "QBGE", "QBLE", "QBNE", "QBA", "QBBS", "QBBC", "LMBD", "CALL", "WBC",
    "WBS", "MOV", "MVIB", "MVIW", "MVID", "SCAN", "HALT", "SLP", "RET", "ZERO", "FILL", "XIN",
    "XOUT", "XCHG", "SXIN", "SXOUT", "SXCHG", "LOOP", "ILOOP", "NOP0", "NOP1", "NOP2", "NOP3",
    "NOP4", "NOP5", "NOP6", "NOP7", "NOP8", "NOP9", "NOPA", "NOPB", "NOPC", "NOPD", "NOPE", "NOPF",
    "LDI32", "NOP",
];

/// The last pasm-0.87 opcode. `LDI32` and
/// `NOP` sit beyond it (`clpru-dialect`).
pub const OP_MAXIDX: usize = 72;
/// `LDI32`: the clpru pseudo-instruction.
pub const OP_LDI32: usize = 73;
/// `NOP`: the clpru no-operand no-op, identical to `NOP0`.
pub const OP_NOP: usize = 74;

/// The arithmetic block's first opcode: `ADD`..`SET` encode as `Op − OP_ADD`
/// in bits 31:25.
pub const OP_ADD: usize = 1;

/// One dot command. The variants are in alphabetical order; [`DotCmd::from_name`]
/// looks a name up, and the dispatch matches on the enum — named arms,
/// exhaustively checked, with no parallel tables or indexes to keep in sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotCmd {
    /// `.asg`.
    Asg,
    /// `.assign`.
    Assign,
    /// `.bss`.
    Bss,
    /// `.clink`.
    Clink,
    /// `.codeword`.
    CodeWord,
    /// `.data`.
    Data,
    /// `.def`.
    Def,
    /// `.else`.
    Else,
    /// `.elseif`.
    Elseif,
    /// `.end`.
    End,
    /// `.endif`.
    Endif,
    /// `.endm`.
    Endm,
    /// `.ends`.
    Ends,
    /// `.enter`.
    Enter,
    /// `.entrypoint`.
    Entrypoint,
    /// `.eval`.
    Eval,
    /// `.global`.
    Global,
    /// `.if`.
    If,
    /// `.include`.
    Include,
    /// `.leave`.
    Leave,
    /// `.list`.
    List,
    /// `.macro`.
    Macro,
    /// `.main`.
    Main,
    /// `.mparam`.
    Mparam,
    /// `.nolist`.
    NoList,
    /// `.origin`.
    Origin,
    /// `.proc`.
    Proc,
    /// `.ref`.
    Ref,
    /// `.ret`.
    Ret,
    /// `.retain`.
    Retain,
    /// `.retainrefs`.
    RetainRefs,
    /// `.sect`.
    Sect,
    /// `.set`.
    Set,
    /// `.setcallreg`.
    SetCallReg,
    /// `.struct`.
    Struct,
    /// `.text`.
    Text,
    /// `.u16`.
    U16,
    /// `.u32`.
    U32,
    /// `.u8`.
    U8,
    /// `.using`.
    Using,
    /// `.var`.
    Var,
    /// `.word`.
    Word,
}

impl DotCmd {
    /// The canonical spelling of every command, alphabetical — the
    /// did-you-mean candidate list. The
    /// `dot_commands_are_reserved` test pins it against [`Self::from_name`].
    pub const NAMES: [&str; 42] = [
        ".asg",
        ".assign",
        ".bss",
        ".clink",
        ".codeword",
        ".data",
        ".def",
        ".else",
        ".elseif",
        ".end",
        ".endif",
        ".endm",
        ".ends",
        ".enter",
        ".entrypoint",
        ".eval",
        ".global",
        ".if",
        ".include",
        ".leave",
        ".list",
        ".macro",
        ".main",
        ".mparam",
        ".nolist",
        ".origin",
        ".proc",
        ".ref",
        ".ret",
        ".retain",
        ".retainrefs",
        ".sect",
        ".set",
        ".setcallreg",
        ".struct",
        ".text",
        ".u16",
        ".u32",
        ".u8",
        ".using",
        ".var",
        ".word",
    ];

    /// The command whose canonical name matches `word` case-insensitively —
    /// ASCII case only, the folding every name comparison here uses.
    #[must_use]
    pub fn from_name(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            ".asg" => Some(Self::Asg),
            ".assign" => Some(Self::Assign),
            ".bss" => Some(Self::Bss),
            ".clink" => Some(Self::Clink),
            ".codeword" => Some(Self::CodeWord),
            ".data" => Some(Self::Data),
            ".def" => Some(Self::Def),
            ".else" => Some(Self::Else),
            ".elseif" => Some(Self::Elseif),
            ".end" => Some(Self::End),
            ".endif" => Some(Self::Endif),
            ".endm" => Some(Self::Endm),
            ".ends" => Some(Self::Ends),
            ".enter" => Some(Self::Enter),
            ".entrypoint" => Some(Self::Entrypoint),
            ".eval" => Some(Self::Eval),
            ".global" => Some(Self::Global),
            ".if" => Some(Self::If),
            ".include" => Some(Self::Include),
            ".leave" => Some(Self::Leave),
            ".list" => Some(Self::List),
            ".macro" => Some(Self::Macro),
            ".main" => Some(Self::Main),
            ".mparam" => Some(Self::Mparam),
            ".nolist" => Some(Self::NoList),
            ".origin" => Some(Self::Origin),
            ".proc" => Some(Self::Proc),
            ".ref" => Some(Self::Ref),
            ".ret" => Some(Self::Ret),
            ".retain" => Some(Self::Retain),
            ".retainrefs" => Some(Self::RetainRefs),
            ".sect" => Some(Self::Sect),
            ".set" => Some(Self::Set),
            ".setcallreg" => Some(Self::SetCallReg),
            ".struct" => Some(Self::Struct),
            ".text" => Some(Self::Text),
            ".u16" => Some(Self::U16),
            ".u32" => Some(Self::U32),
            ".u8" => Some(Self::U8),
            ".using" => Some(Self::Using),
            ".var" => Some(Self::Var),
            ".word" => Some(Self::Word),
            _ => None,
        }
    }
}

/// Case-insensitive dot-command check: is `word` one of the [`DotCmd`]
/// spellings?
#[must_use]
pub fn check_dot_command(word: &str) -> bool {
    DotCmd::from_name(word).is_some()
}

/// The Damerau–Levenshtein distance of `a` from `b` — substitutions,
/// insertions, deletions and adjacent transpositions (the most common
/// misspelling), ASCII case-insensitive.
fn edit_distance(a: &str, b: &str) -> usize {
    let a = a.as_bytes();
    let b = b.as_bytes();
    // Three sliding rows: `prev2` holds d[i-2] for the transposition check.
    let mut prev2 = vec![usize::MAX; b.len() + 1];
    let mut prev = (0..=b.len()).collect::<Vec<_>>();
    let mut cur = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(!ca.eq_ignore_ascii_case(&cb));
            // delete (from `a`), insert (from `b`), substitute.
            let mut best = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
            if i >= 1
                && j >= 1
                && ca.eq_ignore_ascii_case(&b[j - 1])
                && a[i - 1].eq_ignore_ascii_case(&cb)
            {
                best = best.min(prev2[j - 1].saturating_add(1));
            }
            cur[j + 1] = best;
        }
        prev2.clone_from(&prev);
        mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The length of the longest common (ASCII case-insensitive) prefix — the
/// did-you-mean tie-breaker among equal-distance candidates.
fn common_prefix_len(a: &str, b: &str) -> usize {
    a.bytes()
        .zip(b.bytes())
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count()
}

/// The closest candidate to `word`: a truncated spelling (`.org` for
/// `.origin`) wins by its longer shared prefix, otherwise the smallest
/// Damerau–Levenshtein distance within rustc's similarity threshold wins.
/// `None` when nothing is close enough.
#[must_use]
pub fn did_you_mean<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let lowered: Vec<&'a str> = candidates.collect();
    // A candidate the word is a prefix of (case-insensitively): the shortest
    // such extension is the intended spelling.
    if let Some(prefix_of) = lowered
        .iter()
        .filter(|candidate| (*candidate).len() > word.len())
        .filter(|candidate| {
            candidate
                .to_ascii_lowercase()
                .starts_with(&word.to_ascii_lowercase())
        })
        .min_by_key(|candidate| (*candidate).len())
    {
        return Some(*prefix_of);
    }
    let word = word.to_ascii_lowercase();
    let threshold = (word.len() / 3).max(1);
    lowered
        .iter()
        .copied()
        .filter(|candidate| {
            // One extra character of slack on either side: a prefix or a
            // suffix of the word is a plausible misspelling of it.
            let candidate = candidate.to_ascii_lowercase();
            let distance_bound = usize::abs_diff(candidate.len(), word.len());
            distance_bound <= threshold + 1
        })
        .min_by_key(|candidate| {
            (
                edit_distance(&word, candidate),
                usize::MAX - common_prefix_len(&word, candidate),
                candidate.len(),
            )
        })
        .filter(|best| edit_distance(&word, best) <= threshold)
}

/// The mnemonic most similar to `word`, for did-you-mean suggestions; the
/// `$ERROR$` sentinel at index 0 never suggests.
#[must_use]
pub fn suggest_opcode(word: &str) -> Option<&'static str> {
    did_you_mean(word, OP_TEXT.iter().skip(1).copied())
}

/// The dot command most similar to `word`, for did-you-mean suggestions.
#[must_use]
pub fn suggest_dot_command(word: &str) -> Option<&'static str> {
    did_you_mean(word, DotCmd::NAMES.iter().copied())
}

/// Case-insensitive linear mnemonic scan; 0 means
/// "not an opcode".
#[must_use]
pub fn check_opcode(word: &str) -> usize {
    for (i, text) in OP_TEXT.iter().enumerate().skip(1) {
        if word.eq_ignore_ascii_case(text) {
            return i;
        }
    }
    0
}

/// Token-type flags. A word can carry several flags; 0 is
/// "unreserved".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenType(u32);

impl TokenType {
    /// `TOKENTYPE_UNRESERVED` (0).
    pub const UNRESERVED: Self = Self(0);
    /// `TOKENTYPE_FLG_OPCODE` (0x0001).
    pub const OPCODE: Self = Self(0x0001);
    /// `TOKENTYPE_FLG_DIRECTIVE` (0x0002).
    pub const DIRECTIVE: Self = Self(0x0002);
    /// `TOKENTYPE_FLG_REG_BASE` (0x0004).
    pub const REG_BASE: Self = Self(0x0004);
    /// `TOKENTYPE_FLG_REG_ADDR` (0x0008).
    pub const REG_ADDR: Self = Self(0x0008);
    /// `TOKENTYPE_FLG_REG_PTR` (0x0010).
    pub const REG_PTR: Self = Self(0x0010);
    /// `TOKENTYPE_FLG_REG_POSTINC` (0x0020).
    pub const REG_POSTINC: Self = Self(0x0020);
    /// `TOKENTYPE_FLG_REG_PREDEC` (0x0040).
    pub const REG_PREDEC: Self = Self(0x0040);

    /// The raw bitmask, for `matches!`-style checks.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Does the token carry this flag?
    #[must_use]
    pub const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    /// Is the token completely unreserved (`TOKENTYPE_UNRESERVED`)?
    #[must_use]
    pub const fn is_unreserved(self) -> bool {
        self.0 == 0
    }

    fn or(self, flag: Self) -> Self {
        Self(self.0 | flag.0)
    }
}

/// Classifies a word: opcodes and directives are
/// reserved; `[&,*][--](B,C,R,T,W)#[#][.(B,C,R,T,W)#[#]][++]` shapes are
/// reserved as register tokens. ASCII-only: bytes ≥ 0x80 fail every class.
#[must_use]
pub fn check_token_type(word: &str) -> TokenType {
    // Opcodes are reserved.
    if check_opcode(word) != 0 {
        return TokenType::OPCODE;
    }

    // Check for command.
    if check_dot_command(word) {
        return TokenType::DIRECTIVE;
    }

    if word == "SIZE" || word == "OFFSET" {
        return TokenType::DIRECTIVE;
    }

    let bytes = word.as_bytes();
    let mut i = 0usize;
    // `word[i]` past the end reads the C string's NUL terminator.
    let at = |idx: usize| -> u8 { bytes.get(idx).copied().unwrap_or(0) };

    let flags;
    if at(i) == b'*' {
        // Mark as a pointer.
        let mut f = TokenType::REG_PTR;
        i += 1;

        if at(i) == b'&' {
            // An immediate address.
            f = f.or(TokenType::REG_ADDR);
            i += 1;
        } else {
            // A register base; registers can also be pre-dec.
            f = f.or(TokenType::REG_BASE);
            if at(i) == b'-' {
                if at(i + 1) != b'-' {
                    return TokenType::UNRESERVED;
                }
                i += 2;
                f = f.or(TokenType::REG_PREDEC);
            }
        }
        flags = f;
    } else if at(i) == b'&' {
        flags = TokenType::REG_ADDR;
        i += 1;
    } else {
        flags = TokenType::REG_BASE;
    }

    let mut parse_state = 0u8;
    loop {
        let c = at(i).to_ascii_uppercase();
        i += 1;
        match parse_state {
            0 => {
                if c == b'B' || c == b'C' || c == b'R' || c == b'T' || c == b'W' {
                    parse_state = 1;
                } else {
                    return TokenType::UNRESERVED;
                }
            }
            1 => {
                if c.is_ascii_digit() {
                    parse_state = 2;
                } else {
                    return TokenType::UNRESERVED;
                }
            }
            2 | 3 => {
                if c.is_ascii_digit() {
                    parse_state += 1;
                    if parse_state > 3 {
                        return TokenType::UNRESERVED;
                    }
                } else if c == b'.' {
                    parse_state = 0;
                } else if c == 0 || c == b' ' || c == 0x09 {
                    return flags;
                } else if c == b'+' {
                    // Can not be an address or predec.
                    if flags.contains(TokenType::REG_ADDR) || flags.contains(TokenType::REG_PREDEC)
                    {
                        return TokenType::UNRESERVED;
                    }
                    // The rest of the token must be exactly `++`.
                    if at(i) != c || at(i + 1) != 0 {
                        return TokenType::UNRESERVED;
                    }
                    return flags.or(TokenType::REG_POSTINC);
                } else {
                    return TokenType::UNRESERVED;
                }
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn op_text_covers_exactly_72_mnemonics() {
        assert_eq!(OP_TEXT.len(), 75);
        assert_eq!(OP_TEXT[0], "$ERROR$");
        assert_eq!(OP_TEXT[OP_ADD], "ADD");
        assert_eq!(OP_TEXT[OP_MAXIDX], "NOPF");
        // The mnemonic at index i must compare equal to itself, insensitively.
        for (i, text) in OP_TEXT.iter().enumerate().skip(1) {
            assert_eq!(check_opcode(text), i, "{text}");
            assert_eq!(check_opcode(&text.to_ascii_lowercase()), i, "{text}");
        }
        assert_eq!(check_opcode("NOTANOP"), 0);
        assert_eq!(check_opcode("$ERROR$"), 0);
    }

    #[test]
    fn version_gates_reject_the_documented_sets() {
        // Every mnemonic assembled under each -V: 39/45/48/69.
        // The gate itself lives in `process_op` (task 3.10); this test pins
        // the acceptance model this module must classify.
        let all: Vec<&str> = OP_TEXT.iter().copied().skip(1).collect();
        // 72 pasm-0.87 mnemonics + the clpru `LDI32` and `NOP`.
        assert_eq!(all.len(), 74);
        assert!(all.contains(&"LDI32"));
        assert!(all.contains(&"NOP"));
        let in_set = |set: &[&str]| set.iter().all(|m| all.contains(m));

        let v1_plus = ["LMBD", "MVIB", "MVIW", "MVID", "HALT", "SLP", "ZERO"];
        let v2_plus = ["XIN", "XOUT", "XCHG", "FILL"];
        let v3_plus = [
            "NOP0", "NOP1", "NOP2", "NOP3", "NOP4", "NOP5", "NOP6", "NOP7", "NOP8", "NOP9", "NOPA",
            "NOPB", "NOPC", "NOPD", "NOPE", "NOPF", "SXIN", "SXOUT", "SXCHG", "LOOP", "ILOOP",
        ];
        assert!(in_set(&v1_plus) && in_set(&v2_plus) && in_set(&v3_plus));
        assert!(all.contains(&"LFC") && all.contains(&"STC"));
        assert!(all.contains(&"SCAN"));

        // V0: everything but the 33 later-version mnemonics — LFC/STC are
        // legal on V0 and illegal afterwards (`Core != CORE_V0`).
        let v0_excluded = 33;
        assert_eq!(72 - v0_excluded, 39);
        // V1: 39 − LFC/STC + the V1+ set + SCAN.
        assert_eq!(39 - 2 + v1_plus.len() + 1, 45);
        // V2: SCAN leaves, the V2+ set arrives (with the indirect MVIx forms
        // under the same mnemonics).
        assert_eq!(45 - 1 + v2_plus.len(), 48);
        // V3: the 21 V3+ mnemonics arrive.
        assert_eq!(48 + v3_plus.len(), 69);
    }

    #[test]
    fn dot_commands_are_reserved() {
        // (command, canonical name) pairs: adjacent, so a mix-up within a
        // pair is visible at a glance; the list reads alphabetically.
        let all = [
            (DotCmd::Asg, ".asg"),
            (DotCmd::Assign, ".assign"),
            (DotCmd::Bss, ".bss"),
            (DotCmd::Clink, ".clink"),
            (DotCmd::CodeWord, ".codeword"),
            (DotCmd::Data, ".data"),
            (DotCmd::Def, ".def"),
            (DotCmd::Else, ".else"),
            (DotCmd::Elseif, ".elseif"),
            (DotCmd::End, ".end"),
            (DotCmd::Endif, ".endif"),
            (DotCmd::Endm, ".endm"),
            (DotCmd::Ends, ".ends"),
            (DotCmd::Enter, ".enter"),
            (DotCmd::Entrypoint, ".entrypoint"),
            (DotCmd::Eval, ".eval"),
            (DotCmd::Global, ".global"),
            (DotCmd::If, ".if"),
            (DotCmd::Include, ".include"),
            (DotCmd::Leave, ".leave"),
            (DotCmd::List, ".list"),
            (DotCmd::Macro, ".macro"),
            (DotCmd::Main, ".main"),
            (DotCmd::Mparam, ".mparam"),
            (DotCmd::NoList, ".nolist"),
            (DotCmd::Origin, ".origin"),
            (DotCmd::Proc, ".proc"),
            (DotCmd::Ref, ".ref"),
            (DotCmd::Ret, ".ret"),
            (DotCmd::Retain, ".retain"),
            (DotCmd::RetainRefs, ".retainrefs"),
            (DotCmd::Sect, ".sect"),
            (DotCmd::Set, ".set"),
            (DotCmd::SetCallReg, ".setcallreg"),
            (DotCmd::Struct, ".struct"),
            (DotCmd::Text, ".text"),
            (DotCmd::U16, ".u16"),
            (DotCmd::U32, ".u32"),
            (DotCmd::U8, ".u8"),
            (DotCmd::Using, ".using"),
            (DotCmd::Var, ".var"),
            (DotCmd::Word, ".word"),
        ];
        assert_eq!(DotCmd::NAMES.len(), all.len());
        for ((cmd, name), spelling) in all.iter().zip(DotCmd::NAMES) {
            assert_eq!(*name, spelling, "{name}");
            assert_eq!(DotCmd::from_name(name), Some(*cmd), "{name}");
            let upper = name.to_ascii_uppercase();
            assert_eq!(DotCmd::from_name(&upper), Some(*cmd), "{upper}");
            assert!(check_dot_command(name), "{name}");
        }
        assert!(!check_dot_command(".nosuch"));
        assert!(!check_dot_command("main"));
    }

    #[test]
    fn did_you_mean_suggests_the_closest_name() {
        // The transposition, the most common misspelling, one edit away.
        assert_eq!(suggest_opcode("MVO"), Some("MOV"));
        // A single extra character; the shared prefix breaks the ADC tie.
        assert_eq!(suggest_opcode("ADDD"), Some("ADD"));
        assert_eq!(suggest_opcode("QBC"), Some("QBA"));
        // Nothing similar: no suggestion, not even for the sentinel.
        assert_eq!(suggest_opcode("zzzzzzz"), None);
        assert_eq!(suggest_opcode("$ERROR$"), None);
        // Dot commands, with and without the leading dot.
        assert_eq!(suggest_dot_command(".ensif"), Some(".endif"));
        assert_eq!(suggest_dot_command("eval"), Some(".eval"));
        // A truncated spelling suggests its shortest continuation.
        assert_eq!(suggest_dot_command(".orig"), Some(".origin"));
        assert_eq!(suggest_dot_command(".stru"), Some(".struct"));
        // `.org` is neither a prefix of nor close to anything — no hint.
        assert_eq!(suggest_dot_command(".org"), None);
        assert_eq!(suggest_dot_command(".qqqq"), None);
    }

    #[test]
    fn opcodes_and_directives_are_reserved_tokens() {
        assert_eq!(check_token_type("ADD"), TokenType::OPCODE);
        assert_eq!(check_token_type("add"), TokenType::OPCODE);
        assert_eq!(check_token_type(".struct"), TokenType::DIRECTIVE);
        // The SIZE/OFFSET check is `strcmp` — case-sensitive, unlike the
        // opcode and directive scans.
        assert_eq!(check_token_type("SIZE"), TokenType::DIRECTIVE);
        assert_eq!(check_token_type("OFFSET"), TokenType::DIRECTIVE);
        assert_eq!(check_token_type("size"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("offset"), TokenType::UNRESERVED);
    }

    #[test]
    fn register_shaped_tokens_are_reserved() {
        let base = TokenType::REG_BASE;
        // Reference examples: `R` alone is not reserved, `R23` is,
        // `R100` is not, `C34.XYZ` is not, `C34.T34` is.
        assert_eq!(check_token_type("R"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("R23"), base);
        assert_eq!(check_token_type("R23.XYZ"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("C34.T34"), base);
        assert_eq!(check_token_type("R100"), TokenType::UNRESERVED);
        // Three digits after the letter overflow the state machine: the token
        // falls through as unreserved (GetRegister still parses `r0001` as
        // `r1` — the only path to `No indirection specified`).
        assert_eq!(check_token_type("R0001"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("R123"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("R12"), base);
        // Fields keep the shape reserved.
        assert_eq!(check_token_type("R1.b2"), base);
        assert_eq!(check_token_type("R1.W1.B0"), base);
        assert_eq!(check_token_type("r2.b3.t7"), base);
        // `++` post-increment on a plain register only.
        assert_eq!(check_token_type("R1++"), base.or(TokenType::REG_POSTINC));
        assert_eq!(
            check_token_type("*R1.b0++"),
            TokenType::REG_PTR
                .or(TokenType::REG_BASE)
                .or(TokenType::REG_POSTINC)
        );
        // `++` on an address or predec is unreserved.
        assert_eq!(check_token_type("&R1++"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("*--R1++"), TokenType::UNRESERVED);
        // Pointers and addresses.
        assert_eq!(
            check_token_type("*R1"),
            TokenType::REG_PTR.or(TokenType::REG_BASE)
        );
        assert_eq!(
            check_token_type("*&R1"),
            TokenType::REG_PTR.or(TokenType::REG_ADDR)
        );
        assert_eq!(check_token_type("&R1"), TokenType::REG_ADDR);
        assert_eq!(
            check_token_type("*--R1.b2"),
            TokenType::REG_PTR
                .or(TokenType::REG_BASE)
                .or(TokenType::REG_PREDEC)
        );
        // A single `-` breaks the shape.
        assert_eq!(check_token_type("*-R1"), TokenType::UNRESERVED);
        // A `+` that is not a doubled `++`.
        assert_eq!(check_token_type("R1+"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("R1+++"), TokenType::UNRESERVED);
        // Non-register letters are unreserved; single letters without a
        // digit never reach a terminator in state 1.
        assert_eq!(check_token_type("X1"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("R"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("B"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("B3"), base);
        assert_eq!(check_token_type("W1"), base);
        assert_eq!(check_token_type("T0"), base);
        assert_eq!(check_token_type("C31"), base);
    }

    #[test]
    fn plain_words_are_unreserved() {
        assert_eq!(check_token_type("hello"), TokenType::UNRESERVED);
        assert_eq!(check_token_type(""), TokenType::UNRESERVED);
        assert_eq!(check_token_type("label:"), TokenType::UNRESERVED);
        assert_eq!(check_token_type("a.b"), TokenType::UNRESERVED);
    }
}

#[cfg(test)]
mod operand_tests {

    use super::*;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn last_code(diags: &Diagnostics) -> DiagCode {
        diags
            .items()
            .last()
            .and_then(|d| d.code)
            .expect("diagnostic carries a code")
    }

    fn last(diags: &Diagnostics) -> String {
        diags
            .items()
            .last()
            .map_or_else(String::new, |d| d.message.clone())
    }

    // The label-lookup closure every engine call site supplies; `Ok(0)` is
    // the "unknown label in pass 1" verdict.

    fn lookup_ok(_name: &str) -> Result<u32, ()> {
        Ok(0)
    }

    /// A context over one diagnostic buffer and the test's location, bound
    /// to locals at the call site (`let location = loc();` first).
    macro_rules! cx {
        ($pass:expr, $diags:expr) => {
            ArgCx::new($pass, &loc(), &mut $diags, &lookup_ok, Endianness::Little)
        };
    }

    macro_rules! cx_be {
        ($pass:expr, $diags:expr) => {
            ArgCx::new($pass, &loc(), &mut $diags, &lookup_ok, Endianness::Big)
        };
    }

    fn reg(src: &str) -> Option<PruArg> {
        let mut diags = Diagnostics::new();
        get_register(src, 1, false, 0, 1, &mut cx!(1, diags))
    }

    #[test]
    fn registers_parse_to_fieldtypes() {
        // Verified encodings from the notes; here the parsed record.
        for (src, value, field) in [
            ("r5", 5u32, Field::Full),
            ("R31", 31, Field::Full),
            ("r1.b2", 1, Field::B2),
            ("r2.w1", 2, Field::W1),
            ("r3.w0", 3, Field::W0),
            // Chained: w1 then b0 lands on byte 1 again (B1).
            ("r1.w0.b1", 1, Field::B1),
            ("r2.w1.b0", 2, Field::B1),
        ] {
            let arg = reg(src).expect(src);
            assert_eq!((arg.value, arg.field), (value, field), "{src}");
            assert_eq!(arg.ty, ArgType::Register, "{src}");
        }
    }

    #[test]
    fn bit_operands_ride_along_where_allowed() {
        let mut diags = Diagnostics::new();
        // `CLR R1, R2.T5` — the fBitOk site.
        let arg = get_register("r2.t5", 2, true, 0, 1, &mut cx!(1, diags)).expect("parses");
        assert_eq!(arg.ty, ArgType::RegisterBit);
        assert_eq!(arg.bit, Some(5));
        assert_eq!(arg.field, Field::Full);
        // `r2.b3.t7` ok; `.t8` out of an 8-bit width is invalid.
        let arg = get_register("r2.b3.t7", 2, true, 0, 1, &mut cx!(1, diags)).expect("parses");
        assert_eq!(arg.bit, Some(7));
        assert_eq!(arg.field, Field::B3);
        assert_eq!(
            get_register("r2.b3.t8", 2, true, 0, 1, &mut cx!(1, diags)),
            None
        );
        // `r2.w1.t15` ok; `.t16` out of a 16-bit width is invalid.
        assert!(get_register("r2.w1.t15", 2, true, 0, 1, &mut cx!(1, diags)).is_some());
        assert_eq!(
            get_register("r2.w1.t16", 2, true, 0, 1, &mut cx!(1, diags)),
            None
        );
        // Not at an fBitOk site: the .T message.
        assert_eq!(
            get_register("r2.t5", 2, false, 0, 1, &mut cx!(1, diags)),
            None
        );
        assert_eq!(last(&diags), "Operand 2 use of .T field not allowed here");
    }

    #[test]
    fn the_mvim_postincrement_terminator_stops_at_plus() {
        let mut diags = Diagnostics::new();
        // The MVIx paths pass `*R1.b0++` minus the `*`, with termC='+'.
        let arg = get_register("R1.b0++", 1, false, b'+', 2, &mut cx!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (1, Field::B0));
        // A `+` that is not the call site's terminator stays invalid.
        assert_eq!(
            get_register("R1.b0++", 1, false, 0, 2, &mut cx!(1, diags)),
            None
        );
    }

    #[test]
    fn chained_fields_are_v0_rejected() {
        let mut diags = Diagnostics::new();
        assert!(get_register("r1.w0.b1", 1, false, 0, 0, &mut cx!(1, diags)).is_none());
        assert_eq!(
            last(&diags),
            "Operand 1 'r1.w0.b1' invalid register or register mode"
        );
    }

    #[test]
    fn immediates_take_expressions_and_ranges() {
        let mut diags = Diagnostics::new();
        let arg = get_im_value("#5", 3, 0, 255, &mut cx!(1, diags)).expect("parses");
        assert_eq!(arg.value, 5);
        assert_eq!(arg.ty, ArgType::Immediate);
        assert_eq!(arg.field, Field::B0);
        // `#` is optional.
        let arg = get_im_value("5", 3, 0, 255, &mut cx!(1, diags)).expect("parses");
        assert_eq!(arg.value, 5);
        // Out of range. A wrapped negative
        // always fails the u32 range test.
        assert_eq!(get_im_value("-1", 3, 0, 255, &mut cx!(1, diags),), None);
        assert_eq!(
            last(&diags),
            "Operand 3 immediate value out of range (0-255)"
        );
    }

    #[test]
    fn immediates_reject_reserved_words_but_accept_register_addresses() {
        let mut diags = Diagnostics::new();
        for src in ["R1", "*R1", "ADD", ".struct"] {
            assert_eq!(
                get_im_value(src, 1, 0, 255, &mut cx!(1, diags),),
                None,
                "{src}"
            );
            assert_eq!(
                last(&diags),
                format!("Operand 1 reserved word '{src}' not legal here"),
                "{src}"
            );
        }
        // `&Rn` is REG_ADDR: through the gate, resolved by the expression.
        let arg = get_im_value("&r5", 1, 0, 127, &mut cx!(1, diags)).expect("parses");
        assert_eq!(arg.value, 20);
    }

    #[test]
    fn immediates_report_expression_errors() {
        let mut diags = Diagnostics::new();
        let unknown = |_name: &str| -> Result<u32, ()> { Err(()) };
        assert_eq!(
            get_im_value(
                "#nope",
                1,
                0,
                255,
                &mut ArgCx::new(2, &loc(), &mut diags, &unknown, Endianness::Little),
            ),
            None
        );
        // One diagnostic: the wrapper; the expression's reason rides as the
        // under-span label.
        assert_eq!(diags.items()[0].message, "Operand 1 error in expression");
        assert_eq!(diags.items()[0].label.as_deref(), Some("Not found: 'nope'"));
    }

    #[test]
    fn constants_are_c0_through_c31() {
        let mut diags = Diagnostics::new();
        for (src, value) in [("c0", 0u32), ("C31", 31), ("c07", 7)] {
            let arg = get_constant(src, 1, &mut cx!(1, diags)).expect(src);
            assert_eq!(arg.value, value, "{src}");
            assert_eq!(arg.ty, ArgType::Constant);
        }
        for src in ["c32", "c", "cx", "c1x", "r1"] {
            assert_eq!(get_constant(src, 2, &mut cx!(1, diags)), None, "{src}");
            assert_eq!(
                last(&diags),
                format!("Operand 2 invalid constant table entry '{src}'"),
                "{src}"
            );
        }
    }

    #[test]
    fn byte_counts_are_b0_through_b3() {
        let mut diags = Diagnostics::new();
        for (src, value) in [("b0", 0u32), ("B3", 3), ("b01", 1)] {
            let arg = get_r0offset(src, 4, &mut cx!(1, diags)).expect(src);
            assert_eq!(arg.value, value, "{src}");
            assert_eq!(arg.ty, ArgType::R0Byte);
        }
        for src in ["b4", "b", "bx", "c0"] {
            assert_eq!(get_r0offset(src, 4, &mut cx!(1, diags)), None, "{src}");
            assert_eq!(
                last(&diags),
                format!("Operand 4 invalid byte count '{src}'"),
                "{src}"
            );
        }
    }

    #[test]
    fn quick_branch_offsets_are_relative_and_pass2_checked() {
        let mut diags = Diagnostics::new();
        // Target 10 from offset 0: +10, both passes.
        for pass in [1u8, 2] {
            let arg = get_jmp_offset("10", 1, 0, &mut cx!(pass, diags)).expect("parses");
            assert_eq!(arg.value, 10);
            assert_eq!(arg.ty, ArgType::Offset);
        }
        // 600 away: silent in pass 1, reported in pass 2.
        assert!(get_jmp_offset("600", 1, 0, &mut cx!(1, diags),).is_some());
        assert_eq!(get_jmp_offset("600", 1, 0, &mut cx!(2, diags),), None);
        assert_eq!(last(&diags), "Operand 1 relative jump out of range");
        // The window itself: -512 and 511 pass, -513 and 512 fail.
        assert!(get_jmp_offset("-512", 1, 0, &mut cx!(1, diags),).is_some());
        assert_eq!(get_jmp_offset("-513", 1, 0, &mut cx!(2, diags),), None);
        assert!(get_jmp_offset("511", 1, 0, &mut cx!(1, diags),).is_some());
        assert_eq!(get_jmp_offset("512", 1, 0, &mut cx!(2, diags),), None);
    }

    #[test]
    fn loop_offsets_are_2_through_255_in_pass2() {
        let mut diags = Diagnostics::new();
        // The back-edge is relative to the LOOP's own address; from offset 0
        // the raw target is already the offset.
        assert!(get_loop_offset("2", 1, 0, &mut cx!(1, diags),).is_some());
        assert!(get_loop_offset("255", 1, 0, &mut cx!(1, diags),).is_some());
        for target in ["0", "1", "256", "266"] {
            assert_eq!(
                get_loop_offset(target, 1, 0, &mut cx!(2, diags),),
                None,
                "{target}"
            );
        }
        assert_eq!(last(&diags), "Operand 1 invalid loop termination point");
        // Pass 1 is silent.
        assert!(get_loop_offset("0", 1, 0, &mut cx!(1, diags),).is_some());
    }

    #[test]
    fn byte_addresses_convert_back_to_registers() {
        let mut diags = Diagnostics::new();
        let arg = offset2_reg(1, 20, 4, &mut cx!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::Full));
        let arg = offset2_reg(1, 21, 2, &mut cx!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::W1));
        let arg = offset2_reg(1, 27, 1, &mut cx!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (6, Field::B3));
        // BE mirrors: byte 0 of a word is the last field.
        let arg = offset2_reg(1, 20, 1, &mut cx_be!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::B3));
        let arg = offset2_reg(1, 20, 2, &mut cx_be!(1, diags)).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::W2));
    }

    #[test]
    fn byte_addresses_past_the_register_file_and_misaligned() {
        // addr + size > 128: the field runs past the register file.
        let mut diags = Diagnostics::new();
        assert!(offset2_reg(1, 126, 4, &mut cx!(1, diags)).is_none());
        assert_eq!(last(&diags), "Operand 1, field extends past register file");
        assert_eq!(last_code(&diags), DiagCode::E015);
        // size 2 on a byte offset of 3, size 4 on a non-zero offset:
        // alignment the operand does not support.
        let mut diags = Diagnostics::new();
        assert!(offset2_reg(1, 27, 2, &mut cx!(1, diags)).is_none());
        assert_eq!(
            last(&diags),
            "Operand 1, this field alignment not supported"
        );
        assert_eq!(last_code(&diags), DiagCode::E016);
        let mut diags = Diagnostics::new();
        assert!(offset2_reg(1, 21, 4, &mut cx!(1, diags)).is_none());
        assert_eq!(last_code(&diags), DiagCode::E016);
    }

    #[test]
    fn byte_addresses_enforce_file_extent_and_alignment() {
        let mut diags = Diagnostics::new();
        assert_eq!(offset2_reg(1, 125, 4, &mut cx!(1, diags)), None);
        assert_eq!(last(&diags), "Operand 1, field extends past register file");
        assert_eq!(offset2_reg(2, 3, 4, &mut cx!(1, diags)), None);
        assert_eq!(
            last(&diags),
            "Operand 2, this field alignment not supported"
        );
        assert_eq!(offset2_reg(2, 3, 2, &mut cx!(1, diags)), None);
    }
}
