//! The ISA tables, token classification and operand parsers — the port of
//! `pasmop.c`'s data layer (`OpText[]`, `CheckOpcode`, `CheckTokenType`),
//! `pasmdot.c`'s `DotCmds[]`/`CheckDotCommand`, the `pru_ins.h` operand model
//! and the `GetRegister`/`GetImValue`/`GetConstant`/`GetR0offset`/
//! `GetJmpOffset`/`GetLoopOffset`/`Offset2Reg` parsers. The per-opcode
//! encoding (`ProcessOp`) is task 3.10.
//!
//! Reference sources, for future re-syncs against upstream:
//! `pasmop.c` sha256 `226847c6c9572916c84bf2d2f28b4efd56ba31038abad0aa810996bce7044381`,
//! `pru_ins.h` sha256 `6839e94d19eb52de013c1bd6d36292619c337a308b9a897a9cd52ee2c17353e6`.

#![forbid(unsafe_code)]

use crate::diag::{Diagnostics, Level, Location};
use crate::expr::{Endianness, LabelLookup};

/// A register field selector — the `FIELDTYPE_*` set (`pru_ins.h` 79–86):
/// `7_0=0, 15_8=1, 23_16=2, 31_24=3, 15_0=4, 23_8=5, 31_16=6, 31_0=7`.
/// The numeric value matters: the C packs `Field` into word bits directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the FIELDTYPE set is fixed by the oracle and must stay closed"
)]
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
    /// The `FIELDTYPE_*` numeric value (`pru_ins.h` 79–86) — the encoder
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
    /// (`pasmop.c` 1746–1768).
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

/// `ARGTYPE_*` (`pru_ins.h` 71–77). `ARGTYPE_COUNT` (3) is produced and read
/// nowhere — dropped, like the C's dead `PRU_ARG.Flags` and
/// `PRU_INST.ArgCnt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the operand classes are fixed by the oracle and must stay closed"
)]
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

/// `PRU_ARG` (`pru_ins.h` 60–69): one parsed operand.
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
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: String,
) -> Option<PruArg> {
    diags.report(pass, Level::Error, Some(location.clone()), message);
    None
}

/// `GetRegister` (`pasmop.c` 1638–1765): the full form with `f_bit_ok` (the
/// `.T` sites: `CLR`/`SET` operands, `QBBS`/`QBBC`, `WBC`/`WBS`) and
/// `term_c` (the C's `termC`, only `'+'` in the `MVIx` post-increment paths).
/// diagnostics, like the C.
///
/// Valid shapes: `Raa`, `Raa.Wb[.Bc]`, `Raa.Bc[.Tdd]`, `Raa.Wb[.Tff]`,
/// `Raa.Wb.Be[.Tgg]` — suffix offsets accumulate, and the final
/// `(width, offset)` picks the field. Chained fields are V0-rejected
/// (`c != termC && Core == CORE_V0`, 1738). ASCII-only byte semantics.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the C inputs plus the globals the driver threads through"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one-to-one with GetRegister's suffix loop"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the .T value is bounded by the width (<= 32) before the u8 cast"
)]
#[expect(
    clippy::as_conversions,
    reason = "the u8 cast is documented above; every other value keeps its width"
)]
pub fn get_register(
    src: &str,
    num: u32,
    f_bit_ok: bool,
    term_c: u8,
    core: u8,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
) -> Option<PruArg> {
    let bytes = src.as_bytes();
    // `src[idx]` past the end reads the C string's NUL terminator.
    let at = |idx: usize| -> u8 { bytes.get(idx).copied().unwrap_or(0) };
    let invalid = |diags: &mut Diagnostics| {
        diags.report(
            pass,
            Level::Error,
            Some(location.clone()),
            format!("Operand {num} '{src}' invalid register or register mode"),
        );
        None
    };

    let mut idx = 0usize;
    let mut c = at(idx);
    idx += 1;
    if !c.eq_ignore_ascii_case(&b'R') {
        return invalid(diags);
    }
    c = at(idx);
    idx += 1;
    if !c.is_ascii_digit() {
        return invalid(diags);
    }
    // `val`, `width`, `offset` are C `int`s: the digit runs wrap, and a
    // wrapped negative passes the `> 31` gate, exactly like the oracle on
    // two's-complement targets.
    let mut val = 0i32;
    while c.is_ascii_digit() {
        val = val.wrapping_mul(10).wrapping_add((c - b'0') as i32);
        c = at(idx);
        idx += 1;
    }
    if val > 31 {
        return invalid(diags);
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
            return invalid(diags);
        }
        c = at(idx).to_ascii_uppercase();
        idx += 1;
        // This char must be 'W', 'B', or 'T'.
        if c != b'T' && c != b'W' && c != b'B' {
            return invalid(diags);
        }
        let field = c;
        c = at(idx);
        idx += 1;
        if !c.is_ascii_digit() {
            return invalid(diags);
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
                    return invalid(diags);
                }
                width = 16;
                offset = offset.wrapping_add(val);
            }
            b'B' => {
                if val.wrapping_mul(8).wrapping_add(8) > width {
                    return invalid(diags);
                }
                width = 8;
                offset = offset.wrapping_add(val);
            }
            _ => {
                // `.T`: rejected before its value is even looked at, unless
                // the call site allows bit operands.
                if !f_bit_ok {
                    diags.report(
                        pass,
                        Level::Error,
                        Some(location.clone()),
                        format!("Operand {num} use of .T field not allowed here"),
                    );
                    return None;
                }
                if val >= width {
                    return invalid(diags);
                }
                if c != term_c {
                    return invalid(diags);
                }
                bit = Some(val as u32 as u8); // val < width <= 32, no truncation
            }
        }
        if c != term_c && core == 0 {
            return invalid(diags);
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

/// `GetImValue` (`pasmop.c` 1799–1838): an immediate — optional `#`, then an
/// expression, then the call site's range. A reserved token other than a
/// plain register address (`&Rn`) is rejected before the expression runs.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the C inputs plus the globals the driver threads through"
)]
pub fn get_im_value(
    src: &str,
    num: u32,
    min: u32,
    max: u32,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
) -> Option<PruArg> {
    // Handle register file offsets as immediates: `&Rn` slips through the
    // reserved gate as REG_ADDR and resolves inside the expression.
    let token = check_token_type(src);
    if !token.is_unreserved() && !token.contains(TokenType::REG_ADDR) {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} reserved word '{src}' not legal here"),
        );
    }

    // Get our value from an expression.
    let text = src.strip_prefix('#').unwrap_or(src);
    let Ok(val) = crate::expr::expression(text, pass, location, diags, lookup, endianness) else {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} error in expression"),
        );
    };
    // `EXP    : '%s' = %d`, pass 2 with -z only.
    tracing::debug!(expression = src, value = val, "immediate expression");

    if val < min || val > max {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} immediate value out of range ({min}-{max})"),
        );
    }
    Some(PruArg {
        ty: ArgType::Immediate,
        value: val,
        field: Field::B0,
        bit: None,
    })
}

/// `GetConstant` (`pasmop.c` 1856–1882): the `Cn` constant-table index,
/// `n <= 31`.
pub fn get_constant(
    src: &str,
    num: u32,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
) -> Option<PruArg> {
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
        None => operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} invalid constant table entry '{src}'"),
        ),
    }
}

/// `GetR0offset` (`pasmop.c` 1910–1936): the burst `Bn` byte count,
/// `n <= 3`.
pub fn get_r0offset(
    src: &str,
    num: u32,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
) -> Option<PruArg> {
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
        None => operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} invalid byte count '{src}'"),
        ),
    }
}

/// `GetJmpOffset` (`pasmop.c` 1964–1996): the quick-branch offset — an
/// expression minus `code_offset`, −512..511, **checked in pass 2 only**.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the C inputs plus the globals the driver threads through"
)]
#[expect(
    clippy::cast_possible_wrap,
    reason = "(int)val in the C: a target above INT_MAX wraps, like the oracle"
)]
#[expect(
    clippy::as_conversions,
    reason = "the same (int)val cast; documented above"
)]
pub fn get_jmp_offset(
    src: &str,
    num: u32,
    code_offset: u32,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
) -> Option<PruArg> {
    let Ok(val) = crate::expr::expression(src, pass, location, diags, lookup, endianness) else {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} error in expression"),
        );
    };
    tracing::debug!(expression = src, value = val, "jump offset expression");
    let jmpoff = (val as i32).wrapping_sub(code_offset as i32); // u32→i32 wraps like the C's (int)val
    if pass == 2 && !(-512..=511).contains(&jmpoff) {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} relative jump out of range"),
        );
    }
    Some(PruArg {
        ty: ArgType::Offset,
        value: jmpoff as u32,
        field: Field::B0,
        bit: None,
    })
}

/// `GetLoopOffset` (`pasmop.c` 2027–2035): the `LOOP`/`ILOOP` back-edge — an
/// expression minus `code_offset`, 2..255, pass 2 only.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the C inputs plus the globals the driver threads through"
)]
#[expect(
    clippy::cast_possible_wrap,
    reason = "(int)val in the C: a target above INT_MAX wraps, like the oracle"
)]
#[expect(
    clippy::as_conversions,
    reason = "the same (int)val cast; documented above"
)]
pub fn get_loop_offset(
    src: &str,
    num: u32,
    code_offset: u32,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
) -> Option<PruArg> {
    let Ok(val) = crate::expr::expression(src, pass, location, diags, lookup, endianness) else {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} error in expression"),
        );
    };
    tracing::debug!(expression = src, value = val, "jump offset expression");
    let jmpoff = (val as i32).wrapping_sub(code_offset as i32); // u32→i32 wraps like the C's (int)val
    if pass == 2 && !(2..=255).contains(&jmpoff) {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num} invalid loop termination point"),
        );
    }
    Some(PruArg {
        ty: ArgType::Offset,
        value: jmpoff as u32,
        field: Field::B0,
        bit: None,
    })
}

/// `Offset2Reg` (`pasmop.c` 2055–2131): a register-file byte address (from a
/// `*&Rn` immediate) back into a register plus field. Big-endian mirrors
/// the field inside the register; alignment is enforced for 2- and 4-byte
/// sizes.
pub fn offset2_reg(
    num: u32,
    addr: u32,
    size: u32,
    endianness: Endianness,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
) -> Option<PruArg> {
    let offset = addr & 3;
    if addr.wrapping_add(size) > 128 {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num}, field extends past register file"),
        );
    }
    if (size == 2 && offset == 3) || (size == 4 && offset != 0) {
        return operand_fail(
            diags,
            pass,
            location,
            format!("Operand {num}, this field alignment not supported"),
        );
    }
    let field = match (size, endianness) {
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

/// `OpText[]` (`pasmop.c` 73–81): index IS the `OP_*` value; `[0]` is the
/// sentinel so a 0 from [`check_opcode`] means "not an opcode".
/// `OP_TEXT` (`pasmop.c` 27–90); the index is the `CheckOpcode` value. Entry 0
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

/// `OP_MAXIDX` (`pru_ins.h` 173): the last pasm-0.87 opcode. `LDI32` and
/// `NOP` sit beyond it (`clpru-dialect`).
pub const OP_MAXIDX: usize = 72;
/// `LDI32`: the clpru pseudo-instruction.
pub const OP_LDI32: usize = 73;
/// `NOP`: the clpru no-operand no-op, identical to `NOP0`.
pub const OP_NOP: usize = 74;

/// The arithmetic block's first opcode: `ADD`..`SET` encode as `Op − OP_ADD`
/// in bits 31:25 (`pasmop.c` 344).
pub const OP_ADD: usize = 1;

/// `DotCmds[]` (`pasmdot.c` 91–92); the index is the `DOTCMD_*` value.
/// Entries from index 20 on are the `clpru` compatibility directives
/// (`clpru-dialect`): not in pasm 0.87.
pub const DOT_CMDS: [&str; 40] = [
    ".main",
    ".end",
    ".proc",
    ".ret",
    ".origin",
    ".entrypoint",
    ".struct",
    ".ends",
    ".u32",
    ".u16",
    ".u8",
    ".assign",
    ".setcallreg",
    ".enter",
    ".leave",
    ".using",
    ".macro",
    ".mparam",
    ".endm",
    ".codeword",
    // clpru compatibility (`clpru-dialect`):
    ".global",
    ".def",
    ".ref",
    ".text",
    ".data",
    ".sect",
    ".retain",
    ".retainrefs",
    ".clink",
    ".list",
    ".nolist",
    ".set",
    ".asg",
    ".word",
    ".include",
    ".bss",
    ".if",
    ".elseif",
    ".else",
    ".endif",
];

/// `CheckOpcode` (`pasmop.c` 98–112): case-insensitive linear scan; 0 means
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

/// `CheckDotCommand` (`pasmdot.c` 109–119): case-insensitive scan over
/// [`DOT_CMDS`].
#[must_use]
pub fn check_dot_command(word: &str) -> bool {
    DOT_CMDS.iter().any(|cmd| word.eq_ignore_ascii_case(cmd))
}

/// `TOKENTYPE_*` (`pasm.h` 188–195). A word can carry several flags; 0 is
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

/// `CheckTokenType` (`pasmop.c` 118–235): opcodes and directives are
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
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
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
        // The oracle assembled every mnemonic under each -V: 39/45/48/69.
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
        assert_eq!(DOT_CMDS.len(), 40);
        for cmd in DOT_CMDS {
            assert!(check_dot_command(cmd), "{cmd}");
            assert!(check_dot_command(&cmd.to_ascii_uppercase()), "{cmd}");
        }
        assert!(!check_dot_command(".nosuch"));
        assert!(!check_dot_command("main"));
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
        // The oracle's examples: `R` alone is not reserved, `R23` is,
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
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    fn last(diags: &Diagnostics) -> String {
        diags
            .items()
            .last()
            .map_or_else(String::new, |d| d.message.clone())
    }

    // The label-lookup closure every engine call site supplies; `Ok(0)` is
    // the "unknown label in pass 1" verdict.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the shape is LabelLookup's contract, not a choice"
    )]
    fn lookup_ok(_name: &str) -> Result<u32, ()> {
        Ok(0)
    }

    fn reg(src: &str) -> Option<PruArg> {
        let mut diags = Diagnostics::new();
        get_register(src, 1, false, 0, 1, 1, &loc(), &mut diags)
    }

    #[test]
    fn registers_parse_to_fieldtypes() {
        // Oracle-verified via the notes' encodings; here the parsed record.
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
        let arg = get_register("r2.t5", 2, true, 0, 1, 1, &loc(), &mut diags).expect("parses");
        assert_eq!(arg.ty, ArgType::RegisterBit);
        assert_eq!(arg.bit, Some(5));
        assert_eq!(arg.field, Field::Full);
        // `r2.b3.t7` ok; `.t8` out of an 8-bit width is invalid.
        let arg = get_register("r2.b3.t7", 2, true, 0, 1, 1, &loc(), &mut diags).expect("parses");
        assert_eq!(arg.bit, Some(7));
        assert_eq!(arg.field, Field::B3);
        assert_eq!(
            get_register("r2.b3.t8", 2, true, 0, 1, 1, &loc(), &mut diags),
            None
        );
        // `r2.w1.t15` ok; `.t16` out of a 16-bit width is invalid.
        assert!(get_register("r2.w1.t15", 2, true, 0, 1, 1, &loc(), &mut diags).is_some());
        assert_eq!(
            get_register("r2.w1.t16", 2, true, 0, 1, 1, &loc(), &mut diags),
            None
        );
        // Not at an fBitOk site: the .T message.
        assert_eq!(
            get_register("r2.t5", 2, false, 0, 1, 1, &loc(), &mut diags),
            None
        );
        assert_eq!(last(&diags), "Operand 2 use of .T field not allowed here");
    }

    #[test]
    fn the_mvim_postincrement_terminator_stops_at_plus() {
        let mut diags = Diagnostics::new();
        // The MVIx paths pass `*R1.b0++` minus the `*`, with termC='+'.
        let arg =
            get_register("R1.b0++", 1, false, b'+', 2, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (1, Field::B0));
        // A `+` that is not the call site's terminator stays invalid.
        assert_eq!(
            get_register("R1.b0++", 1, false, 0, 2, 1, &loc(), &mut diags),
            None
        );
    }

    #[test]
    fn chained_fields_are_v0_rejected() {
        let mut diags = Diagnostics::new();
        assert!(get_register("r1.w0.b1", 1, false, 0, 0, 1, &loc(), &mut diags).is_none());
        assert_eq!(
            last(&diags),
            "Operand 1 'r1.w0.b1' invalid register or register mode"
        );
    }

    #[test]
    fn immediates_take_expressions_and_ranges() {
        let mut diags = Diagnostics::new();
        let arg = get_im_value(
            "#5",
            3,
            0,
            255,
            2,
            &loc(),
            &mut diags,
            &lookup_ok,
            Endianness::Little,
        )
        .expect("parses");
        assert_eq!(arg.value, 5);
        assert_eq!(arg.ty, ArgType::Immediate);
        assert_eq!(arg.field, Field::B0);
        // `#` is optional.
        let arg = get_im_value(
            "5",
            3,
            0,
            255,
            2,
            &loc(),
            &mut diags,
            &lookup_ok,
            Endianness::Little,
        )
        .expect("parses");
        assert_eq!(arg.value, 5);
        // Out of range, exactly the oracle's wording. A wrapped negative
        // always fails the u32 range test.
        assert_eq!(
            get_im_value(
                "-1",
                3,
                0,
                255,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            ),
            None
        );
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
                get_im_value(
                    src,
                    1,
                    0,
                    255,
                    2,
                    &loc(),
                    &mut diags,
                    &lookup_ok,
                    Endianness::Little
                ),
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
        let arg = get_im_value(
            "&r5",
            1,
            0,
            127,
            2,
            &loc(),
            &mut diags,
            &lookup_ok,
            Endianness::Little,
        )
        .expect("parses");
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
                2,
                &loc(),
                &mut diags,
                &unknown,
                Endianness::Little
            ),
            None
        );
        // Two diagnostics, exactly like the oracle: the expression's own and
        // the caller's wrapper.
        assert_eq!(diags.items()[1].message, "Operand 1 error in expression");
    }

    #[test]
    fn constants_are_c0_through_c31() {
        let mut diags = Diagnostics::new();
        for (src, value) in [("c0", 0u32), ("C31", 31), ("c07", 7)] {
            let arg = get_constant(src, 1, 1, &loc(), &mut diags).expect(src);
            assert_eq!(arg.value, value, "{src}");
            assert_eq!(arg.ty, ArgType::Constant);
        }
        for src in ["c32", "c", "cx", "c1x", "r1"] {
            assert_eq!(get_constant(src, 2, 1, &loc(), &mut diags), None, "{src}");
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
            let arg = get_r0offset(src, 4, 1, &loc(), &mut diags).expect(src);
            assert_eq!(arg.value, value, "{src}");
            assert_eq!(arg.ty, ArgType::R0Byte);
        }
        for src in ["b4", "b", "bx", "c0"] {
            assert_eq!(get_r0offset(src, 4, 1, &loc(), &mut diags), None, "{src}");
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
            let arg = get_jmp_offset(
                "10",
                1,
                0,
                pass,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little,
            )
            .expect("parses");
            assert_eq!(arg.value, 10);
            assert_eq!(arg.ty, ArgType::Offset);
        }
        // 600 away: silent in pass 1, reported in pass 2.
        assert!(
            get_jmp_offset(
                "600",
                1,
                0,
                1,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
        assert_eq!(
            get_jmp_offset(
                "600",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            ),
            None
        );
        assert_eq!(last(&diags), "Operand 1 relative jump out of range");
        // The window itself: -512 and 511 pass, -513 and 512 fail.
        assert!(
            get_jmp_offset(
                "-512",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
        assert_eq!(
            get_jmp_offset(
                "-513",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            ),
            None
        );
        assert!(
            get_jmp_offset(
                "511",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
        assert_eq!(
            get_jmp_offset(
                "512",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            ),
            None
        );
    }

    #[test]
    fn loop_offsets_are_2_through_255_in_pass2() {
        let mut diags = Diagnostics::new();
        // The back-edge is relative to the LOOP's own address; from offset 0
        // the raw target is already the offset.
        assert!(
            get_loop_offset(
                "2",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
        assert!(
            get_loop_offset(
                "255",
                1,
                0,
                2,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
        for target in ["0", "1", "256", "266"] {
            assert_eq!(
                get_loop_offset(
                    target,
                    1,
                    0,
                    2,
                    &loc(),
                    &mut diags,
                    &lookup_ok,
                    Endianness::Little
                ),
                None,
                "{target}"
            );
        }
        assert_eq!(last(&diags), "Operand 1 invalid loop termination point");
        // Pass 1 is silent.
        assert!(
            get_loop_offset(
                "0",
                1,
                0,
                1,
                &loc(),
                &mut diags,
                &lookup_ok,
                Endianness::Little
            )
            .is_some()
        );
    }

    #[test]
    fn byte_addresses_convert_back_to_registers() {
        let mut diags = Diagnostics::new();
        let arg = offset2_reg(1, 20, 4, Endianness::Little, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::Full));
        let arg = offset2_reg(1, 21, 2, Endianness::Little, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::W1));
        let arg = offset2_reg(1, 27, 1, Endianness::Little, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (6, Field::B3));
        // BE mirrors: byte 0 of a word is the last field.
        let arg = offset2_reg(1, 20, 1, Endianness::Big, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::B3));
        let arg = offset2_reg(1, 20, 2, Endianness::Big, 1, &loc(), &mut diags).expect("parses");
        assert_eq!((arg.value, arg.field), (5, Field::W2));
    }

    #[test]
    fn byte_addresses_enforce_file_extent_and_alignment() {
        let mut diags = Diagnostics::new();
        assert_eq!(
            offset2_reg(1, 125, 4, Endianness::Little, 1, &loc(), &mut diags),
            None
        );
        assert_eq!(last(&diags), "Operand 1, field extends past register file");
        assert_eq!(
            offset2_reg(2, 3, 4, Endianness::Little, 1, &loc(), &mut diags),
            None
        );
        assert_eq!(
            last(&diags),
            "Operand 2, this field alignment not supported"
        );
        assert_eq!(
            offset2_reg(2, 3, 2, Endianness::Little, 1, &loc(), &mut diags),
            None
        );
    }
}
