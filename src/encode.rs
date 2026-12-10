//! The encoder: one mnemonic at a time into a 32-bit instruction word.
//!
//! One hand-written `match` over the mnemonic index, with the C's `goto`
//! tails as functions: `parse_arithmetic`/`code_arithmetic`, `code_mvi`,
//! `code_mvi_plus`, `code_xfr`, `code_jal`/`code_jmp`, `code_loop`,
//! `code_qb`. There are no encoding tables: every constant, shift and check
//! is spelled out, exactly like the C.
//!
//! Word emission goes through the `emit` callback — one call per `GenOp`, so
//! the multi-word forms (`SLP`, `MOV` 32-bit, V1 `ZERO`) emit in the C's
//! order.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::expr::{Endianness, LabelLookup};
use crate::isa::{self, ArgCx, ArgType, Field, OP_ADD, PruArg, TokenType};

/// `OP_LSL`: shift immediate 0–31 per the guide (D1).
const OP_LSL: usize = 5;
/// `OP_LSR`: shift immediate 0–31 per the guide (D1).
const OP_LSR: usize = 6;
/// `OP_NOT`: the arithmetic group's 2-or-3-operand member.
const OP_NOT: usize = 12;
/// `OP_CLR`.
const OP_CLR: usize = 15;
/// `OP_SET`.
const OP_SET: usize = 16;
/// `OP_LMBD`.
const OP_LMBD: usize = 35;
/// `OP_MOV`.
const OP_MOV: usize = 39;
/// `OP_MVIB`.
const OP_MVIB: usize = 40;
/// `OP_MVIW`.
const OP_MVIW: usize = 41;
/// `OP_MVID`.
const OP_MVID: usize = 42;
/// `OP_SCAN`.
const OP_SCAN: usize = 43;
/// `OP_SLP`.
const OP_SLP: usize = 45;
/// `OP_RET`.
const OP_RET: usize = 46;
/// `OP_ZERO`.
const OP_ZERO: usize = 47;
/// `OP_FILL`.
const OP_FILL: usize = 48;
/// `OP_XIN`.
const OP_XIN: usize = 49;
/// `OP_XOUT`.
const OP_XOUT: usize = 50;
/// `OP_XCHG`.
const OP_XCHG: usize = 51;
/// `OP_SXIN`.
const OP_SXIN: usize = 52;
/// `OP_SXOUT`.
const OP_SXOUT: usize = 53;
/// `OP_SXCHG`.
const OP_SXCHG: usize = 54;
/// `OP_LOOP`.
const OP_LOOP: usize = 55;
/// `OP_ILOOP`.
const OP_ILOOP: usize = 56;
/// `OP_NOP0`: the start of the NOP block.
const OP_NOP0: usize = 57;
/// `OP_NOPF`: the end of the NOP block.
const OP_NOPF: usize = 72;
/// `OP_AND` — the `MOV`/`MVIx` register forms rewrite to it.
const OP_AND: usize = 9;

/// The per-instruction environment `ProcessOp` reads from the globals:
/// `Core`, `OPTION_BIGENDIAN`, `Pass`, `CodeOffset` and the `.setcallreg`
/// state (`RetRegValue`/`RetRegField`).
pub struct OpEnv<'a> {
    /// The `-V#` target: 0 = V0 … 3 = V3.
    pub core: u8,
    /// `-E`.
    pub endianness: Endianness,
    /// 1 or 2.
    pub pass: u8,
    /// `CodeOffset` at this instruction — branch offsets are relative to it.
    pub code_offset: u32,
    /// `RetRegValue`.
    pub ret_reg_value: u32,
    /// `RetRegField`.
    pub ret_reg_field: Field,
    /// The label/equate lookup `Expression` consults.
    pub lookup: &'a LabelLookup<'a>,
}

/// Reports `message` at `location` — the `Report(); return 0;` pair.
fn fail(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: impl Into<String>,
) {
    diags.report(code, pass, Level::Error, Some(location.clone()), message);
}

/// The operand-count family: the title states the expected count, the label
/// turns it into a statement about this instruction. `expected` is the bare
/// count phrase (`"2 operands"`) — both texts are glued from it, so the
/// message and the label cannot drift apart.
fn fail_ops(
    code: DiagCode,
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    expected: &str,
) {
    diags.report(
        code,
        pass,
        Level::Error,
        Some(location.clone()),
        format!("Expected {expected}"),
    );
    diags.annotate_last_label(format!("this instruction takes {expected}"));
}

/// Reports `message` with an under-span label and an optional `= help:`
/// suggestion.
fn fail_labelled(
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

/// The token text of `terms[i]`, losslessly — terms are ASCII in practice,
/// and only `check_*`/`get_*` read them.
fn term(terms: &[Vec<u8>], i: usize) -> String {
    // Every caller checks its operand count first; the `None` arm keeps a
    // malformed line from panicking the library if one ever does not.
    terms.get(i).map_or_else(String::new, |term| {
        String::from_utf8_lossy(term).into_owned()
    })
}

/// Encodes one parsed line. Returns false when the line failed;
/// the caller then emits the `0xFFFFFFFF` filler.
///
/// Every error is reported through `diags`; words reach the caller through
/// `emit`, one `GenOp` per call.
pub fn process_op(
    env: &OpEnv<'_>,
    terms: &[Vec<u8>],
    location: &Location,
    diags: &mut Diagnostics,
    emit: &mut dyn FnMut(u32),
) -> bool {
    let op = isa::check_opcode(&term(terms, 0));
    if op == 0 {
        let word = term(terms, 0);
        fail_labelled(
            DiagCode::E019,
            diags,
            env.pass,
            location,
            "Invalid opcode".to_owned(),
            "this mnemonic is not in the instruction table",
            isa::suggest_opcode(&word)
                .map(|guess| format!("a mnemonic with a similar name exists: `{guess}`"))
                .as_deref(),
        );
        return false;
    }
    let term_cnt = terms.len();
    let loc = location;
    let pass = env.pass;
    let mut cx = ArgCx::new(pass, loc, diags, env.lookup, env.endianness);
    let mut inst = [PruArg::default(); 4];

    match op {
        OP_NOT => {
            if !(3..=4).contains(&term_cnt) {
                fail_ops(DiagCode::E047, diags, pass, loc, "2 or 3 operands on NOT");
                return false;
            }
            if !parse_arithmetic(env, terms, term_cnt, &mut inst, 255, &mut cx) {
                return false;
            }
            code_arithmetic(env, op, &inst, emit);
            true
        }
        // OP_ADD..OP_MAX (1..14), LMBD, NOP0..NOPF.
        1..=14 | OP_LMBD | OP_NOP0..=OP_NOPF | isa::OP_NOP => {
            if op == OP_LMBD && env.core < 1 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 1 or newer",
                    Some(&format!(
                        "`-V{}` was passed; select a later core with `-V1` or higher",
                        env.core
                    )),
                );
                return false;
            }
            if ((OP_NOP0..=OP_NOPF).contains(&op) || op == isa::OP_NOP) && env.core < 3 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 3 (ICSSG)",
                    Some(&format!("`-V{}` was passed; select `-V3`", env.core)),
                );
                return false;
            }
            if (OP_NOP0..=OP_NOPF).contains(&op) && env.core < 3 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 3 (ICSSG)",
                    Some(&format!("`-V{}` was passed; select `-V3`", env.core)),
                );
                return false;
            }
            // The bare clpru `NOP` is a one-word no-op.
            if op == isa::OP_NOP {
                if term_cnt != 1 {
                    fail_ops(DiagCode::E041, diags, pass, loc, "no operands");
                    return false;
                }
                code_arithmetic(env, OP_NOP0, &[PruArg::default(); 4], emit);
                return true;
            }
            if term_cnt != 4 {
                fail_ops(DiagCode::E039, diags, pass, loc, "3 operands");
                return false;
            }
            // D1: the guide gives LSL/LSR `OP(31)`; pasm 0.87 accepts
            // 0–255. Only the immediate form is affected.
            let imm_max = if op == OP_LSL || op == OP_LSR {
                31
            } else {
                255
            };
            if !parse_arithmetic(env, terms, term_cnt, &mut inst, imm_max, &mut cx) {
                return false;
            }
            code_arithmetic(env, op, &inst, emit);
            true
        }
        OP_CLR | OP_SET => {
            // CLR/SET keep their own opcode; only the operand layout is
            // "arithmetic".
            if !(2..=4).contains(&term_cnt) {
                fail_ops(DiagCode::E044, diags, pass, loc, "1 to 3 operands");
                return false;
            }
            if term_cnt == 4 {
                if !parse_arithmetic(env, terms, term_cnt, &mut inst, 255, &mut cx) {
                    return false;
                }
            } else if term_cnt == 2 {
                // "OPCODE Rdst.Tnn"
                inst[0] = match isa::get_register(&term(terms, 1), 1, true, 0, env.core, &mut cx) {
                    Some(arg) => arg,
                    None => return false,
                };
                if inst[0].ty != ArgType::RegisterBit {
                    fail_labelled(
                        DiagCode::E027,
                        diags,
                        pass,
                        loc,
                        "Single operand mode must specify .T field".to_owned(),
                        "this instruction operates on a single bit — name it with a `.T` field",
                        Some("append the bit number, e.g. `r5.t3`"),
                    );
                    return false;
                }
                // 2nd arg = 1st arg, move bit# to 3rd arg.
                inst[0].ty = ArgType::Register;
                inst[1] = inst[0];
                inst[2] = PruArg {
                    ty: ArgType::Immediate,
                    value: inst[0].bit.unwrap_or(0) as u32,
                    field: Field::B0,
                    bit: None,
                };
            } else {
                // "OPCODE Rdst, Rsrc.Tnn" and "OPCODE Rdst, OP(255)".
                inst[0] = match isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx) {
                    Some(arg) => arg,
                    None => return false,
                };
                if isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                    inst[1] =
                        match isa::get_register(&term(terms, 2), 2, true, 0, env.core, &mut cx) {
                            Some(arg) => arg,
                            None => return false,
                        };
                } else {
                    inst[1] = match isa::get_im_value(&term(terms, 2), 2, 0, 31, &mut cx) {
                        Some(arg) => arg,
                        None => return false,
                    };
                }
                // Patch up the args to the standard arithmetic form.
                if inst[1].ty == ArgType::RegisterBit {
                    inst[1].ty = ArgType::Register;
                    inst[2] = PruArg {
                        ty: ArgType::Immediate,
                        value: inst[1].bit.unwrap_or(0) as u32,
                        field: Field::B0,
                        bit: None,
                    };
                } else {
                    // The 2nd arg is OP(255): 3rd = 2nd, 2nd = 1st.
                    inst[2] = inst[1];
                    inst[1] = inst[0];
                }
            }
            code_arithmetic(env, op, &inst, emit);
            true
        }
        17 => {
            // OP_LDI
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(dst) = dst else { return false };
            let imm = isa::get_im_value(&term(terms, 2), 2, 0, 65535, &mut cx);
            let Some(imm) = imm else { return false };
            let opcode = 0x24u32 << 24 | dst.value | dst.field.bits() << 5 | imm.value << 8;
            emit(opcode);
            true
        }
        isa::OP_LDI32 => {
            // `ldi32 rX, imm` (`clpru-dialect`): one LDI when the immediate
            // fits 16 bits, otherwise the upper half first, then the low half.
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(dst) = dst else { return false };
            let imm = isa::get_im_value(&term(terms, 2), 2, 0, 0xFFFF_FFFF, &mut cx);
            let Some(imm) = imm else { return false };
            if imm.value <= 0xFFFF {
                emit(0x24u32 << 24 | dst.value | dst.field.bits() << 5 | imm.value << 8);
                return true;
            }
            emit(0x24u32 << 24 | dst.value | Field::W2.bits() << 5 | (imm.value >> 16) << 8);
            emit(0x24u32 << 24 | dst.value | Field::W0.bits() << 5 | (imm.value & 0xFFFF) << 8);
            true
        }
        OP_MOV => {
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            // If the second term is not reg, treat similar to LDI.
            if !isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
                let Some(dst) = dst else { return false };
                let max = match dst.field {
                    Field::B0 | Field::B1 | Field::B2 | Field::B3 => 255,
                    Field::W0 | Field::W1 | Field::W2 => 65535,
                    Field::Full => u32::MAX,
                };
                let imm = isa::get_im_value(&term(terms, 2), 2, 0, max, &mut cx);
                let Some(imm) = imm else { return false };
                let mut dst_field = dst.field;
                let mut imm_value = imm.value;
                // A 32-bit destination with a big value: the upper half
                // first, then the low half.
                if dst.field == Field::Full && imm.value > 0xFFFF {
                    emit(
                        0x24u32 << 24 | dst.value | Field::W2.bits() << 5 | (imm.value >> 16) << 8,
                    );
                    dst_field = Field::W0;
                    imm_value &= 0xFFFF;
                }
                emit(0x24u32 << 24 | dst.value | dst_field.bits() << 5 | imm_value << 8);
                return true;
            }
            // Register to register: code as an AND.
            let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(dst) = dst else { return false };
            let src = isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx);
            let Some(src) = src else { return false };
            inst[0] = dst;
            inst[1] = src;
            inst[2] = src;
            code_arithmetic(env, OP_AND, &inst, emit);
            true
        }
        OP_SCAN => {
            if env.core != 1 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction is not available on the passed core version",
                    None,
                );
                return false;
            }
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            inst[0] = match isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx) {
                Some(arg) => arg,
                None => return false,
            };
            if inst[0].field != Field::Full {
                fail_labelled(
                    DiagCode::E023,
                    diags,
                    pass,
                    loc,
                    "Register fields not allowed on operand 1".to_owned(),
                    "this instruction reads the whole register — no `.wN`/`.bN` field here",
                    None,
                );
                return false;
            }
            // SCAN copies R0 to R1.
            inst[1] = inst[0];
            if isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                inst[2] = match isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx) {
                    Some(arg) => arg,
                    None => return false,
                };
            } else {
                inst[2] = match isa::get_im_value(&term(terms, 2), 2, 0, 255, &mut cx) {
                    Some(arg) => arg,
                    None => return false,
                };
            }
            code_arithmetic(env, op, &inst, emit);
            true
        }
        OP_MVIB | OP_MVIW | OP_MVID => code_mvi(env, op, terms, term_cnt, &mut cx, emit),
        44 => {
            // OP_HALT
            if env.core < 1 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 1 or newer",
                    Some(&format!("`-V{}` was passed; select `-V1`", env.core)),
                );
                return false;
            }
            if term_cnt != 1 {
                fail_ops(DiagCode::E041, diags, pass, loc, "no operands");
                return false;
            }
            emit(0x15u32 << 25);
            true
        }
        OP_SLP => {
            if env.core < 1 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 1 or newer",
                    Some(&format!("`-V{}` was passed; select `-V1`", env.core)),
                );
                return false;
            }
            if term_cnt != 2 {
                fail_ops(DiagCode::E037, diags, pass, loc, "1 operand");
                return false;
            }
            let imm = isa::get_im_value(&term(terms, 1), 1, 0, 1, &mut cx);
            let Some(imm) = imm else { return false };
            emit(0x1Fu32 << 25 | imm.value << 23);
            // V1/V2 append the second word; V3 encodes it in one.
            if env.core < 3 {
                emit(0x8u32 << 25);
            }
            true
        }
        // SBBO(20)/LBBO(18)/SBCO(21)/LBCO(19): the burst group.
        18..=21 => code_burst(env, op, terms, term_cnt, &mut inst, &mut cx, emit),
        OP_SXIN | OP_SXOUT | OP_SXCHG | OP_XIN | OP_XOUT | OP_XCHG => {
            let mut opcode = match op {
                OP_SXIN => (0x5Du32 << 23) | (1 << 14),
                OP_SXOUT => (0x5Eu32 << 23) | (1 << 14),
                OP_SXCHG => (0x5Fu32 << 23) | (1 << 14),
                OP_XIN => 0x5Du32 << 23,
                OP_XOUT => 0x5Eu32 << 23,
                _ => 0x5Fu32 << 23,
            };
            // The Sx forms are V3-gated on top of the shared V2 gate.
            if matches!(op, OP_SXIN | OP_SXOUT | OP_SXCHG) && env.core < 3 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 3 (ICSSG)",
                    Some(&format!("`-V{}` was passed; select `-V3`", env.core)),
                );
                return false;
            }
            if env.core < 2 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 2 or newer",
                    Some(&format!("`-V{}` was passed; select `-V2`", env.core)),
                );
                return false;
            }
            if term_cnt != 4 {
                fail_ops(DiagCode::E039, diags, pass, loc, "3 operands");
                return false;
            }
            let id = isa::get_im_value(&term(terms, 1), 1, 0, 253, &mut cx);
            let Some(id) = id else { return false };
            inst[0] = id;
            if isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                let arg = isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx);
                let Some(arg) = arg else { return false };
                if arg.value == 31 {
                    fail_labelled(
                        DiagCode::E035,
                        diags,
                        pass,
                        loc,
                        "Operand 2 R31 is illegal".to_owned(),
                        "r31 is the program counter and cannot be written",
                        None,
                    );
                    return false;
                }
                inst[1] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 2), 2, 0, 123, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            }
            if isa::check_token_type(&term(terms, 3)).contains(TokenType::REG_BASE) {
                let arg = isa::get_r0offset(&term(terms, 3), 3, &mut cx);
                let Some(arg) = arg else { return false };
                inst[2] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 3), 3, 1, 124, &mut cx);
                let Some(arg) = arg else { return false };
                inst[2] = arg;
            }
            // A register destination: the number in bits 4:0 plus the
            // byte-offset bits from its field.
            if inst[1].ty == ArgType::Immediate {
                opcode |= (inst[1].value >> 2) & 0x1F;
                opcode |= (inst[1].value & 3) << 5;
            } else {
                opcode |= inst[1].value;
                opcode |= byte_offset_bits(inst[1], env.endianness);
            }
            opcode |= inst[0].value << 15;
            let count = if inst[2].ty == ArgType::R0Byte {
                inst[2].value + 124
            } else {
                inst[2].value.wrapping_sub(1)
            };
            opcode |= count << 7;
            emit(opcode);
            true
        }
        22 => {
            // OP_LFC — V0 only.
            if env.core != 0 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction is not available on the passed core version",
                    None,
                );
                return false;
            }
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(dst) = dst else { return false };
            let imm = isa::get_im_value(&term(terms, 2), 2, 0, 255, &mut cx);
            let Some(imm) = imm else { return false };
            emit(0xBu32 << 28 | dst.value | dst.field.bits() << 5 | imm.value << 8 | 1 << 24);
            true
        }
        23 => {
            // OP_STC — V0 only.
            if env.core != 0 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction is not available on the passed core version",
                    None,
                );
                return false;
            }
            if term_cnt != 3 && term_cnt != 4 {
                fail_ops(DiagCode::E046, diags, pass, loc, "2 or 3 operands");
                return false;
            }
            let src = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(src) = src else { return false };
            inst[0] = src;
            let imm = isa::get_im_value(&term(terms, 2), 2, 0, 255, &mut cx);
            let Some(imm) = imm else { return false };
            inst[1] = imm;
            if term_cnt == 4 {
                if isa::check_token_type(&term(terms, 3)).contains(TokenType::REG_BASE) {
                    let arg = isa::get_register(&term(terms, 3), 3, false, 0, env.core, &mut cx);
                    let Some(arg) = arg else { return false };
                    inst[2] = arg;
                } else {
                    let arg = isa::get_im_value(&term(terms, 3), 3, 0, 255, &mut cx);
                    let Some(arg) = arg else { return false };
                    inst[2] = arg;
                }
            }
            let mut opcode =
                0xAu32 << 28 | inst[0].value | inst[0].field.bits() << 5 | inst[1].value << 8;
            if term_cnt == 4 {
                if inst[2].ty == ArgType::Register {
                    opcode |= inst[2].value << 16 | inst[2].field.bits() << 21;
                } else {
                    opcode |= inst[2].value << 16 | 1 << 24;
                }
            } else if inst[0].field == Field::Full {
                // A 32-bit source contributes its 8 MS bits.
                opcode |= inst[0].value << 16 | Field::B3.bits() << 21;
            } else {
                // Less than 32 bits: clear the 8 MS bits via #0.
                opcode |= 1 << 24;
            }
            emit(opcode);
            true
        }
        24 => {
            // OP_JAL
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
            let Some(dst) = dst else { return false };
            inst[0] = dst;
            if isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                let arg = isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 2), 2, 0, 65535, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            }
            code_jal(&inst, emit);
            true
        }
        OP_RET => {
            if term_cnt != 1 {
                fail_ops(DiagCode::E041, diags, pass, loc, "no operands");
                return false;
            }
            inst[1] = PruArg {
                ty: ArgType::Register,
                value: env.ret_reg_value,
                field: env.ret_reg_field,
                bit: None,
            };
            code_jmp(&inst, emit);
            true
        }
        25 | 36 => {
            // OP_JMP | OP_CALL
            if term_cnt != 2 {
                fail_ops(DiagCode::E037, diags, pass, loc, "1 operand");
                return false;
            }
            if isa::check_token_type(&term(terms, 1)).contains(TokenType::REG_BASE) {
                let arg = isa::get_register(&term(terms, 1), 1, false, 0, env.core, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 1), 1, 0, 65535, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            }
            if op == 36 {
                // OP_CALL: JAL with the return register as destination.
                inst[0] = PruArg {
                    ty: ArgType::Register,
                    value: env.ret_reg_value,
                    field: env.ret_reg_field,
                    bit: None,
                };
                code_jal(&inst, emit);
            } else {
                code_jmp(&inst, emit);
            }
            true
        }
        OP_ILOOP | OP_LOOP => {
            let mut opcode = 3u32 << 28;
            if op == OP_ILOOP {
                opcode |= 1 << 15;
            }
            if env.core < 3 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 3 (ICSSG)",
                    Some(&format!("`-V{}` was passed; select `-V3`", env.core)),
                );
                return false;
            }
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let off = isa::get_loop_offset(&term(terms, 1), 1, env.code_offset, &mut cx);
            let Some(off) = off else { return false };
            inst[0] = off;
            if isa::check_token_type(&term(terms, 2)).contains(TokenType::REG_BASE) {
                let arg = isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx);
                let Some(arg) = arg else { return false };
                inst[1] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 2), 2, 0, 256, &mut cx);
                let Some(arg) = arg else { return false };
                if arg.value == 0 {
                    fail_labelled(
                        DiagCode::E030,
                        diags,
                        pass,
                        loc,
                        "Null loop count",
                        "the LOOP back-edge count must be at least 1",
                        None,
                    );
                    return false;
                }
                inst[1] = arg;
            }
            opcode |= inst[0].value & 0xFF;
            if inst[1].ty == ArgType::Register {
                opcode |= inst[1].value << 16 | inst[1].field.bits() << 21;
            } else {
                opcode |= (inst[1].value - 1) << 16 | 1 << 24;
            }
            emit(opcode);
            true
        }
        // QBGT/QBLT/QBEQ/QBGE/QBLE/QBNE: 26..31.
        26..=31 => {
            let opcode = match op {
                26 => 0xCu32 << 27, // QBGT
                27 => 0x9u32 << 27, // QBLT
                28 => 0xAu32 << 27, // QBEQ
                29 => 0xEu32 << 27, // QBGE
                30 => 0xBu32 << 27, // QBLE
                _ => 0xDu32 << 27,  // QBNE
            };
            if term_cnt != 4 {
                fail_ops(DiagCode::E039, diags, pass, loc, "3 operands");
                return false;
            }
            let off = isa::get_jmp_offset(&term(terms, 1), 1, env.code_offset, &mut cx);
            let Some(off) = off else { return false };
            inst[0] = off;
            let left = isa::get_register(&term(terms, 2), 2, false, 0, env.core, &mut cx);
            let Some(left) = left else { return false };
            inst[1] = left;
            if isa::check_token_type(&term(terms, 3)).contains(TokenType::REG_BASE) {
                let arg = isa::get_register(&term(terms, 3), 3, false, 0, env.core, &mut cx);
                let Some(arg) = arg else { return false };
                inst[2] = arg;
            } else {
                let arg = isa::get_im_value(&term(terms, 3), 3, 0, 255, &mut cx);
                let Some(arg) = arg else { return false };
                inst[2] = arg;
            }
            code_qb(opcode, &inst, emit);
            true
        }
        32 => {
            // OP_QBA
            if term_cnt != 2 {
                fail_ops(DiagCode::E037, diags, pass, loc, "1 operand");
                return false;
            }
            let off = isa::get_jmp_offset(&term(terms, 1), 1, env.code_offset, &mut cx);
            let Some(off) = off else { return false };
            inst[0] = off;
            let mut opcode = 0xFu32 << 27;
            opcode |= inst[0].value & 0xFF;
            opcode |= (inst[0].value & 0x300) << 17;
            opcode |= 1 << 24;
            emit(opcode);
            true
        }
        33 | 34 => {
            // OP_QBBS | OP_QBBC
            let opcode = if op == 33 {
                0x1Au32 << 27
            } else {
                0x19u32 << 27
            };
            if term_cnt != 3 && term_cnt != 4 {
                fail_ops(DiagCode::E045, diags, pass, loc, "2 to 3 operands");
                return false;
            }
            let off = isa::get_jmp_offset(&term(terms, 1), 1, env.code_offset, &mut cx);
            let Some(off) = off else { return false };
            inst[0] = off;
            let test = isa::get_register(&term(terms, 2), 2, true, 0, env.core, &mut cx);
            let Some(test) = test else { return false };
            inst[1] = test;
            if !bittest_tail(env, terms, term_cnt, &mut inst, &mut cx, 3) {
                return false;
            }
            code_qb(opcode, &inst, emit);
            true
        }
        37 | 38 => {
            // OP_WBC | OP_WBS
            let opcode = if op == 37 {
                0x1Au32 << 27
            } else {
                0x19u32 << 27
            };
            if !(2..=3).contains(&term_cnt) {
                fail_ops(DiagCode::E043, diags, pass, loc, "1 to 2 operands");
                return false;
            }
            // WBC/WBS force a zero offset.
            inst[0] = PruArg {
                ty: ArgType::Offset,
                value: 0,
                field: Field::B0,
                bit: None,
            };
            let test = isa::get_register(&term(terms, 1), 1, true, 0, env.core, &mut cx);
            let Some(test) = test else { return false };
            inst[1] = test;
            if !bittest_tail(env, terms, term_cnt, &mut inst, &mut cx, 2) {
                return false;
            }
            code_qb(opcode, &inst, emit);
            true
        }
        OP_FILL => {
            if env.core < 2 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 2 or newer",
                    Some(&format!("`-V{}` was passed; select `-V2`", env.core)),
                );
                return false;
            }
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let start = isa::get_im_value(&term(terms, 1), 1, 0, 123, &mut cx);
            let Some(start) = start else { return false };
            let len = isa::get_im_value(&term(terms, 2), 2, 0, 124, &mut cx);
            let Some(len) = len else { return false };
            if start.value + len.value > 124 {
                fail_labelled(
                    DiagCode::E033,
                    diags,
                    pass,
                    loc,
                    "Length exceeds register file length",
                    "this transfer runs past the end of the register file",
                    None,
                );
                return false;
            }
            if len.value == 0 {
                fail_labelled(
                    DiagCode::E031,
                    diags,
                    pass,
                    loc,
                    "Zero length fill",
                    "the transfer length must be at least 1 byte",
                    None,
                );
                return false;
            }
            // Implement with XIN.
            emit(
                0x5Du32 << 23
                    | (start.value >> 2) & 0x1F
                    | (start.value & 3) << 5
                    | 254 << 15
                    | (len.value - 1) << 7,
            );
            true
        }
        OP_ZERO => {
            if env.core < 1 {
                fail_labelled(
                    DiagCode::E020,
                    diags,
                    pass,
                    loc,
                    "Instruction is illegal with the specified core version",
                    "this instruction needs core version 1 or newer",
                    Some(&format!("`-V{}` was passed; select `-V1`", env.core)),
                );
                return false;
            }
            if term_cnt != 3 {
                fail_ops(DiagCode::E038, diags, pass, loc, "2 operands");
                return false;
            }
            let start = isa::get_im_value(&term(terms, 1), 1, 0, 123, &mut cx);
            let Some(start) = start else { return false };
            let len = isa::get_im_value(&term(terms, 2), 2, 0, 124, &mut cx);
            let Some(len) = len else { return false };
            if start.value + len.value > 124 {
                fail_labelled(
                    DiagCode::E034,
                    diags,
                    pass,
                    loc,
                    "Clear length exceeds register file length",
                    "this transfer runs past the end of the register file",
                    None,
                );
                return false;
            }
            if len.value == 0 {
                fail_labelled(
                    DiagCode::E032,
                    diags,
                    pass,
                    loc,
                    "Zero length clear",
                    "the transfer length must be at least 1 byte",
                    None,
                );
                return false;
            }
            if env.core >= 2 {
                // Implement with XIN.
                emit(
                    0x5Du32 << 23
                        | (start.value >> 2) & 0x1F
                        | (start.value & 3) << 5
                        | 255 << 15
                        | (len.value - 1) << 7,
                );
                return true;
            }
            // V1: LDI 0 over the widest fitting field until done.
            let mut start = start.value;
            let mut len = len.value;
            while len > 0 {
                let reg = start / 4;
                let (field, size) = zero_field(start & 3, len, env.endianness);
                start += size;
                len -= size;
                emit(0x24u32 << 24 | reg | field.bits() << 5);
            }
            true
        }
        _ => {
            let word = term(terms, 0);
            fail_labelled(
                DiagCode::E019,
                diags,
                pass,
                loc,
                "Invalid opcode".to_owned(),
                "this mnemonic is not in the instruction table",
                isa::suggest_opcode(&word)
                    .map(|guess| format!("a mnemonic with a similar name exists: `{guess}`"))
                    .as_deref(),
            );
            false
        }
    }
}

/// The arithmetic operand parse: three register/immediate
/// operands; a 3-term line (only `NOT`) leaves the third at `#0`.
fn parse_arithmetic(
    env: &OpEnv<'_>,
    terms: &[Vec<u8>],
    term_cnt: usize,
    inst: &mut [PruArg; 4],
    imm_max: u32,
    cx: &mut isa::ArgCx,
) -> bool {
    let dst = isa::get_register(&term(terms, 1), 1, false, 0, env.core, cx);
    let Some(dst) = dst else { return false };
    inst[0] = dst;
    let src = isa::get_register(&term(terms, 2), 2, false, 0, env.core, cx);
    let Some(src) = src else { return false };
    inst[1] = src;
    if term_cnt == 4 {
        if isa::check_token_type(&term(terms, 3)).contains(TokenType::REG_BASE) {
            let arg = isa::get_register(&term(terms, 3), 3, false, 0, env.core, cx);
            let Some(arg) = arg else { return false };
            inst[2] = arg;
        } else {
            let arg = isa::get_im_value(&term(terms, 3), 3, 0, imm_max, cx);
            let Some(arg) = arg else { return false };
            inst[2] = arg;
        }
    } else {
        inst[2] = PruArg {
            ty: ArgType::Immediate,
            value: 0,
            field: Field::B0,
            bit: None,
        };
    }
    true
}

/// The shared ALU word: the shared ALU word.
fn code_arithmetic(_env: &OpEnv<'_>, op: usize, inst: &[PruArg; 4], emit: &mut dyn FnMut(u32)) {
    let op_index = op as u32;
    let opcode = if (OP_NOP0..=OP_NOPF).contains(&op) {
        (0x50u32 + op_index - OP_NOP0 as u32) << 25
    } else if op == OP_LMBD {
        0x13u32 << 25
    } else if op == OP_SCAN {
        0x14u32 << 25
    } else {
        op_index.wrapping_sub(OP_ADD as u32) << 25
    };
    let mut opcode = opcode
        | inst[0].value
        | inst[0].field.bits() << 5
        | inst[1].value << 8
        | inst[1].field.bits() << 13;
    if inst[2].ty == ArgType::Register {
        opcode |= inst[2].value << 16 | inst[2].field.bits() << 21;
    } else {
        opcode |= inst[2].value << 16 | 1 << 24;
    }
    emit(opcode);
}

/// The `CODE_MVI`/`CODE_MVI_PLUS` pair: the register
/// form (rewritten to `AND`, V1+) and the pointer form (V2+).
fn code_mvi(
    env: &OpEnv<'_>,
    op: usize,
    terms: &[Vec<u8>],
    term_cnt: usize,
    cx: &mut isa::ArgCx,
    emit: &mut dyn FnMut(u32),
) -> bool {
    let size: u32 = match op {
        OP_MVIB => 1,
        OP_MVIW => 2,
        _ => 4, // OP_MVID
    };
    if env.core < 1 {
        fail_labelled(
            DiagCode::E020,
            cx.diags,
            cx.pass,
            cx.location,
            "Instruction is illegal with the specified core version",
            "this instruction needs a newer core version",
            Some("select a later core with `-V`"),
        );
        return false;
    }
    if term_cnt == 4 {
        fail(
            DiagCode::E022,
            cx.diags,
            cx.pass,
            cx.location,
            "3 operand mode not supported on this core",
        );
        return false;
    }
    if term_cnt != 3 {
        fail(
            DiagCode::E038,
            cx.diags,
            cx.pass,
            cx.location,
            "2 operands".to_owned(),
        );
        return false;
    }
    let mut inst = [PruArg::default(); 4];
    let mut simple = true;
    for i in 1..=2usize {
        // Params must be a register in this version.
        let argtype = isa::check_token_type(&term(terms, i));
        if argtype.bits() == TokenType::REG_PTR.bits() | TokenType::REG_ADDR.bits() {
            // `*&addr`: an immediate register-file address.
            let num = i as u32; // i is the 1..=2 loop counter
            let addr = isa::get_im_value(&term(terms, i)[1..], num, 0, 127, cx);
            let Some(addr) = addr else { return false };
            let arg = isa::offset2_reg(num, addr.value, size, cx);
            let Some(arg) = arg else { return false };
            inst[i - 1] = arg;
        } else if argtype.bits() == TokenType::REG_BASE.bits() {
            let num = i as u32; // i is the 1..=2 loop counter
            let arg = isa::get_register(&term(terms, i), num, false, 0, env.core, cx);
            let Some(arg) = arg else { return false };
            inst[i - 1] = arg;
        } else {
            // The C falls through to CODE_MVI_PLUS, which re-parses both
            // operands from scratch.
            simple = false;
            break;
        }
    }
    if simple {
        // Arg[1] must not be larger than the move size.
        if size == 1 && inst[1].ty == ArgType::Register {
            inst[1].field = match inst[1].field {
                Field::W0 | Field::Full => Field::B0,
                Field::W2 => Field::B2,
                other => other,
            };
        } else if size == 2 && inst[1].ty == ArgType::Register && inst[1].field == Field::Full {
            inst[1].field = Field::W0;
        }
        // Code as an AND.
        inst[2] = inst[1];
        code_arithmetic(env, OP_AND, &inst, emit);
        return true;
    }

    // CODE_MVI_PLUS.
    if env.core < 2 {
        fail(
            DiagCode::E021,
            cx.diags,
            cx.pass,
            cx.location,
            "This form of MVIx is illegal with the specified core version".to_owned(),
        );
        return false;
    }
    let mut itype = 0u32;
    let argtype = isa::check_token_type(&term(terms, 1));
    let mut term_c = 0u8;
    let mut idx = 0usize;
    if argtype.contains(TokenType::REG_PTR) && !argtype.contains(TokenType::REG_ADDR) {
        itype = 4;
        idx = 1;
        if argtype.contains(TokenType::REG_POSTINC) {
            itype = 8;
            term_c = b'+';
        } else if argtype.contains(TokenType::REG_PREDEC) {
            itype = 12;
            idx = 3;
        }
    }
    if argtype.bits() == TokenType::REG_PTR.bits() | TokenType::REG_ADDR.bits() {
        let addr = isa::get_im_value(&term(terms, 1)[1..], 1, 0, 127, cx);
        let Some(addr) = addr else { return false };
        let arg = isa::offset2_reg(1, addr.value, size, cx);
        let Some(arg) = arg else { return false };
        inst[0] = arg;
    } else {
        let arg = isa::get_register(&term(terms, 1)[idx..], 1, false, term_c, env.core, cx);
        let Some(arg) = arg else { return false };
        inst[0] = arg;
    }

    let argtype = isa::check_token_type(&term(terms, 2));
    term_c = 0;
    idx = 0;
    if argtype.contains(TokenType::REG_PTR) && !argtype.contains(TokenType::REG_ADDR) {
        itype += 1;
        idx = 1;
        if argtype.contains(TokenType::REG_POSTINC) {
            itype += 1;
            term_c = b'+';
        } else if argtype.contains(TokenType::REG_PREDEC) {
            itype += 2;
            idx = 3;
        }
    }
    if argtype.bits() == TokenType::REG_PTR.bits() | TokenType::REG_ADDR.bits() {
        let addr = isa::get_im_value(&term(terms, 2)[1..], 2, 0, 127, cx);
        let Some(addr) = addr else { return false };
        let arg = isa::offset2_reg(2, addr.value, size, cx);
        let Some(arg) = arg else { return false };
        inst[1] = arg;
    } else {
        let arg = isa::get_register(&term(terms, 2)[idx..], 2, false, term_c, env.core, cx);
        let Some(arg) = arg else { return false };
        inst[1] = arg;
    }

    if term_cnt == 4 {
        let arg = isa::get_r0offset(&term(terms, 3), 3, cx);
        let Some(arg) = arg else { return false };
        inst[2] = arg;
    }

    // Validate pointers are R1.b0 to R1.b3.
    if (itype >= 4 && (inst[0].value != 1 || inst[0].field.bits() > Field::B3.bits()))
        || (!itype.is_multiple_of(4)
            && (inst[1].value != 1 || inst[1].field.bits() > Field::B3.bits()))
    {
        fail(
            DiagCode::E025,
            cx.diags,
            cx.pass,
            cx.location,
            "RegFile pointers must be R1.b0 through R1.b3",
        );
        return false;
    }
    if itype == 0 {
        fail_labelled(
            DiagCode::E026,
            cx.diags,
            cx.pass,
            cx.location,
            "No indirection specified (use MOV)".to_owned(),
            "this operand has no `bN` pointer field, so there is no indirection",
            Some("register-to-register copies use `mov`"),
        );
        return false;
    }

    let mut opcode = 0x16u32 << 25 | itype << 21;
    if term_cnt == 4 {
        opcode |= 1 << 20 | inst[2].value << 18;
    }
    opcode |= (size / 2) << 16;
    opcode |= inst[0].value;
    opcode |= inst[0].field.bits() << 5;
    opcode |= inst[1].value << 8;
    opcode |= inst[1].field.bits() << 13;
    emit(opcode);
    true
}

/// The burst opcodes — SBBO/LBBO/SBCO/LBCO: SBBO/LBBO/SBCO/LBCO.
fn code_burst(
    env: &OpEnv<'_>,
    op: usize,
    terms: &[Vec<u8>],
    term_cnt: usize,
    inst: &mut [PruArg; 4],
    cx: &mut isa::ArgCx,
    emit: &mut dyn FnMut(u32),
) -> bool {
    let opcode = match op {
        20 => 0xEu32 << 28, // SBBO
        18 => 0xFu32 << 28, // LBBO
        21 => 0x8u32 << 28, // SBCO
        _ => 0x9u32 << 28,  // LBCO
    };
    if term_cnt != 5 {
        fail_ops(DiagCode::E040, cx.diags, cx.pass, cx.location, "4 operands");
        return false;
    }
    if isa::check_token_type(&term(terms, 1)).contains(TokenType::REG_BASE) {
        let arg = isa::get_register(&term(terms, 1), 1, false, 0, env.core, cx);
        let Some(arg) = arg else { return false };
        inst[0] = arg;
    } else {
        let arg = isa::get_im_value(&term(terms, 1), 1, 0, 127, cx);
        let Some(arg) = arg else { return false };
        inst[0] = arg;
    }
    if op == 20 || op == 18 {
        // SBBO/LBBO: the base register, no fields.
        let arg = isa::get_register(&term(terms, 2), 2, false, 0, env.core, cx);
        let Some(arg) = arg else { return false };
        if arg.field != Field::Full {
            fail(
                DiagCode::E024,
                cx.diags,
                cx.pass,
                cx.location,
                "Register fields not allowed on operand 2".to_owned(),
            );
            return false;
        }
        inst[1] = arg;
    } else {
        let arg = isa::get_constant(&term(terms, 2), 2, cx);
        let Some(arg) = arg else { return false };
        inst[1] = arg;
    }
    if isa::check_token_type(&term(terms, 3)).contains(TokenType::REG_BASE) {
        let arg = isa::get_register(&term(terms, 3), 3, false, 0, env.core, cx);
        let Some(arg) = arg else { return false };
        inst[2] = arg;
    } else {
        let arg = isa::get_im_value(&term(terms, 3), 3, 0, 255, cx);
        let Some(arg) = arg else { return false };
        inst[2] = arg;
    }
    if isa::check_token_type(&term(terms, 4)).contains(TokenType::REG_BASE) {
        let arg = isa::get_r0offset(&term(terms, 4), 4, cx);
        let Some(arg) = arg else { return false };
        inst[3] = arg;
    } else {
        let arg = isa::get_im_value(&term(terms, 4), 4, 1, 124, cx);
        let Some(arg) = arg else { return false };
        inst[3] = arg;
    }

    let mut opcode = opcode;
    if inst[0].ty == ArgType::Immediate {
        opcode |= (inst[0].value >> 2) & 0x1F;
        opcode |= (inst[0].value & 3) << 5;
    } else {
        opcode |= inst[0].value;
        opcode |= byte_offset_bits(inst[0], env.endianness);
    }
    opcode |= inst[1].value << 8;
    if inst[2].ty == ArgType::Register {
        opcode |= inst[2].value << 16 | inst[2].field.bits() << 21;
    } else {
        opcode |= inst[2].value << 16 | 1 << 24;
    }
    let count = if inst[3].ty == ArgType::R0Byte {
        inst[3].value + 124
    } else {
        inst[3].value.wrapping_sub(1)
    };
    opcode |= (count & 0x70) << 21;
    opcode |= (count & 0x0E) << 12;
    opcode |= (count & 0x01) << 7;
    emit(opcode);
    true
}

/// The byte-offset bits (6:5) selected from a destination register's field —
/// the endian remap shared by the burst and XFR encoders.
fn byte_offset_bits(arg: PruArg, endianness: Endianness) -> u32 {
    if endianness == Endianness::Little {
        match arg.field {
            Field::B1 | Field::W1 => 1 << 5,
            Field::B2 | Field::W2 => 2 << 5,
            Field::B3 => 3 << 5,
            _ => 0,
        }
    } else {
        match arg.field {
            Field::B2 | Field::W1 => 1 << 5,
            Field::W0 | Field::B1 => 2 << 5,
            Field::B0 => 3 << 5,
            _ => 0,
        }
    }
}

/// The JAL word.
fn code_jal(inst: &[PruArg; 4], emit: &mut dyn FnMut(u32)) {
    let mut opcode = 0x11u32 << 25 | inst[0].value | inst[0].field.bits() << 5;
    if inst[1].ty == ArgType::Register {
        opcode |= inst[1].value << 16 | inst[1].field.bits() << 21;
    } else {
        opcode |= inst[1].value << 8 | 1 << 24;
    }
    emit(opcode);
}

/// The JMP word.
fn code_jmp(inst: &[PruArg; 4], emit: &mut dyn FnMut(u32)) {
    let mut opcode = 0x10u32 << 25;
    if inst[1].ty == ArgType::Register {
        opcode |= inst[1].value << 16 | inst[1].field.bits() << 21;
    } else {
        opcode |= inst[1].value << 8 | 1 << 24;
    }
    emit(opcode);
}

/// The quick-branch tail: the quick-branch tail.
fn code_qb(opcode: u32, inst: &[PruArg; 4], emit: &mut dyn FnMut(u32)) {
    let mut opcode = opcode;
    opcode |= inst[0].value & 0xFF;
    opcode |= inst[1].value << 8 | inst[1].field.bits() << 13;
    if inst[2].ty == ArgType::Register {
        opcode |= inst[2].value << 16 | inst[2].field.bits() << 21;
    } else {
        opcode |= inst[2].value << 16 | 1 << 24;
    }
    opcode |= (inst[0].value & 0x300) << 17;
    emit(opcode);
}

/// The `.T`-vs-`#bit` tail `QBBS`/`QBBC` and `WBC`/`WBS` share
/// the bit-number term and its position
/// (`term_idx`) differ between the two.
fn bittest_tail(
    env: &OpEnv<'_>,
    terms: &[Vec<u8>],
    term_cnt: usize,
    inst: &mut [PruArg; 4],
    cx: &mut isa::ArgCx,
    term_idx: usize,
) -> bool {
    if term_cnt == term_idx {
        // "OPCODE …, Rtest.Tnn"
        if inst[1].ty != ArgType::RegisterBit {
            fail_labelled(
                DiagCode::E028,
                cx.diags,
                cx.pass,
                cx.location,
                "Two operand mode must specify .T field".to_owned(),
                "the two-operand form tests a single bit — name it with a `.T` field",
                Some("append the bit number, e.g. `r5.t3`"),
            );
            return false;
        }
        // Move bit# to the next arg.
        inst[1].ty = ArgType::Register;
        inst[2] = PruArg {
            ty: ArgType::Immediate,
            value: inst[1].bit.unwrap_or(0) as u32,
            field: Field::B0,
            bit: None,
        };
    } else {
        // "OPCODE …, Rtest, OP(255)"
        if inst[1].ty != ArgType::Register {
            fail_labelled(
                DiagCode::E029,
                cx.diags,
                cx.pass,
                cx.location,
                "Three operand mode may not use .T field".to_owned(),
                "the three-operand form compares against an immediate — no `.T` field here",
                None,
            );
            return false;
        }
        if isa::check_token_type(&term(terms, term_idx)).contains(TokenType::REG_BASE) {
            let num = term_idx as u32;
            let arg = isa::get_register(&term(terms, term_idx), num, false, 0, env.core, cx);
            let Some(arg) = arg else { return false };
            inst[2] = arg;
        } else {
            let num = term_idx as u32;
            let arg = isa::get_im_value(&term(terms, term_idx), num, 0, 31, cx);
            let Some(arg) = arg else { return false };
            inst[2] = arg;
        }
    }
    true
}

/// The V1 `ZERO` field table: the
/// widest field that fits at `start % 4` for the remaining length.
fn zero_field(start_mod4: u32, len: u32, endianness: Endianness) -> (Field, u32) {
    if endianness == Endianness::Little {
        match start_mod4 {
            0 => {
                if len >= 4 {
                    (Field::Full, 4)
                } else if len >= 2 {
                    (Field::W0, 2)
                } else {
                    (Field::B0, 1)
                }
            }
            1 => {
                if len >= 2 {
                    (Field::W1, 2)
                } else {
                    (Field::B1, 1)
                }
            }
            2 => {
                if len >= 2 {
                    (Field::W2, 2)
                } else {
                    (Field::B2, 1)
                }
            }
            _ => (Field::B3, 1),
        }
    } else {
        match start_mod4 {
            0 => {
                if len >= 4 {
                    (Field::Full, 4)
                } else if len >= 2 {
                    (Field::W2, 2)
                } else {
                    (Field::B3, 1)
                }
            }
            1 => {
                if len >= 2 {
                    (Field::W1, 2)
                } else {
                    (Field::B2, 1)
                }
            }
            2 => {
                if len >= 2 {
                    (Field::W0, 2)
                } else {
                    (Field::B1, 1)
                }
            }
            _ => (Field::B0, 1),
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::srcline;

    fn loc() -> Location {
        Location {
            file: "t.p".to_owned(),
            line: 1,
        }
    }

    /// Assembles one source line at `code_offset` and returns
    /// (ok, words, messages).
    fn assemble(
        core: u8,
        endianness: Endianness,
        code_offset: u32,
        line: &str,
    ) -> (bool, Vec<u32>, Vec<String>) {
        assemble_with_lookup(core, endianness, code_offset, line, &|_| Ok(0))
    }

    fn assemble_with_lookup(
        core: u8,
        endianness: Endianness,
        code_offset: u32,
        line: &str,
        lookup: &dyn Fn(&str) -> Result<u32, ()>,
    ) -> (bool, Vec<u32>, Vec<String>) {
        let env = OpEnv {
            core,
            endianness,
            pass: 2,
            code_offset,
            ret_reg_value: 30,
            ret_reg_field: Field::W0,
            lookup,
        };
        let location = loc();
        let mut diags = Diagnostics::new();
        let Some(sl) = srcline::parse_source_line(line.as_bytes(), 2, &location, &mut diags) else {
            let messages = diags.items().iter().map(|d| d.message.clone()).collect();
            return (false, Vec::new(), messages);
        };
        let terms = sl.term[..sl.terms].to_vec();
        let mut words = Vec::new();
        let ok = process_op(&env, &terms, &location, &mut diags, &mut |word| {
            words.push(word);
        });
        let messages = diags.items().iter().map(|d| d.message.clone()).collect();
        (ok, words, messages)
    }

    fn one(core: u8, line: &str) -> u32 {
        let (ok, words, messages) = assemble(core, Endianness::Little, 0, line);
        assert!(ok, "{line}: {messages:?}");
        assert_eq!(words.len(), 1, "{line}");
        words[0]
    }

    fn err(core: u8, line: &str) -> String {
        let (ok, _, messages) = assemble(core, Endianness::Little, 0, line);
        assert!(!ok, "{line}");
        assert_eq!(messages.len(), 1, "{line}: {messages:?}");
        messages[0].clone()
    }

    /// The codes of one failing assembly line.
    fn codes(core: u8, line: &str) -> Vec<DiagCode> {
        let (_, _, messages) = assemble(core, Endianness::Little, 0, line);
        let loc = loc();
        let mut diags = Diagnostics::new();
        let _ = srcline::parse_source_line(line.as_bytes(), 2, &loc, &mut diags);
        let _ = diags;
        // Re-run to capture codes: assemble() returns messages only, so
        // parse again the same way assemble() does and collect codes.
        let env_codes = {
            let mut diags = Diagnostics::new();
            let Some(sl) = srcline::parse_source_line(line.as_bytes(), 2, &loc, &mut diags) else {
                return Vec::new();
            };
            let terms = sl.term[..sl.terms].to_vec();
            let env = OpEnv {
                core,
                endianness: Endianness::Little,
                pass: 2,
                code_offset: 0,
                ret_reg_value: 30,
                ret_reg_field: Field::W0,
                lookup: &|_| Ok(0),
            };
            let mut words = Vec::new();
            let _ = process_op(&env, &terms, &loc, &mut diags, &mut |w| words.push(w));
            diags.items().iter().filter_map(|d| d.code).collect()
        };
        let _ = messages;
        env_codes
    }

    fn assert_codes(core: u8, line: &str, want: DiagCode) {
        let got = codes(core, line);
        let messages: Vec<_> = {
            let loc = loc();
            let mut diags = Diagnostics::new();
            let _ = srcline::parse_source_line(line.as_bytes(), 2, &loc, &mut diags);
            diags.items().iter().map(|d| d.message.clone()).collect()
        };
        assert!(
            got.contains(&want),
            "{line}: want {} in {got:?} (parse messages: {messages:?})",
            want.printed()
        );
    }

    const V0: u8 = 0;
    const V1: u8 = 1;
    const V2: u8 = 2;
    const V3: u8 = 3;

    #[test]
    fn core_and_pointer_form_gates() {
        // MVIx with a pointer operand is the MVI_PLUS path: V1 rejects it.
        assert_codes(V1, "mvid *&&2, r2", DiagCode::E021);
        // A register field on a whole-register operand (SCAN, V1).
        assert_codes(V1, "scan r1.b0, r2", DiagCode::E023);
    }

    #[test]
    fn mov_without_indirection_and_pointer_bounds() {
        // MOV to a pointer token outside r1.b0..r1.b3.
        assert_codes(V3, "mvib *r5, r2", DiagCode::E025);
    }

    #[test]
    fn r31_as_operand_2() {
        assert_codes(V3, "xin 5, r31, 4", DiagCode::E035);
    }

    #[test]
    fn operand_count_families() {
        assert_codes(V3, "xor", DiagCode::E039);
        assert_codes(V3, "mov r1", DiagCode::E038);
        assert_codes(V3, "jmp", DiagCode::E037);
        assert_codes(V3, "lbbo r1, r2, 0", DiagCode::E040);
        assert_codes(V3, "halt r1", DiagCode::E041);
        assert_codes(V3, "wbc", DiagCode::E043);
        assert_codes(V3, "clr r1, r2, r3, r4", DiagCode::E044);
        assert_codes(V3, "qbbs 8, r1, r2, r3, r4", DiagCode::E045);
    }

    #[test]
    fn burst_base_and_byte_count() {
        // The LBBO/SBBO base register (operand 2) takes no fields.
        assert_codes(V3, "lbbo r1, r2.b0, 0, 4", DiagCode::E024);
        // The B<n> burst byte count on operand 4: n <= 3.
        assert_codes(V3, "lbbo r1, r2, 0, B9", DiagCode::E036);
    }

    #[test]
    fn xin_transfer_bounds() {
        // XIN's count immediate range is 1..=124; both bounds fail the
        // range check before the transfer-specific codes can fire.
        assert_codes(V3, "xin 5, r1, 0", DiagCode::E013);
        assert_codes(V3, "xin 5, r1, 200", DiagCode::E013);
    }

    #[test]
    fn arithmetic_words_match_the_reference() {
        assert_eq!(one(V1, "add r1, r2, r3"), 0x00e3e2e1);
        assert_eq!(one(V1, "add r1.b2, r2.w1, r3.b1"), 0x0023a241);
        assert_eq!(one(V1, "add r1, r2, r3.w0"), 0x0083e2e1);
        assert_eq!(one(V1, "add r1.w0.b1, r2, 3"), 0x0103e221);
        assert_eq!(one(V1, "add r1, r2, 255"), 0x01ffe2e1);
        assert_eq!(one(V1, "add r1, r2, &r3"), 0x010ce2e1);
        // NOT with two operands: an implicit #0 with the immediate flag.
        assert_eq!(one(V1, "not r1, r2"), 0x1700e2e1);
        assert_eq!(one(V3, "nop0 r1, r2, r3"), 0xa0e3e2e1);
        assert_eq!(one(V1, "scan r1, 100"), 0x2964e1e1);
    }

    #[test]
    fn clr_set_rewrite_to_the_arithmetic_layout() {
        assert_eq!(one(V1, "clr r1, 5"), 0x1d05e1e1);
        assert_eq!(one(V1, "clr r1, r2.t5"), 0x1d05e2e1);
        // Single-operand: the bit number rides as the third operand.
        assert_eq!(one(V1, "clr r1.t4"), 0x1d04e1e1);
        assert_eq!(one(V1, "set r1.t3"), 0x1f03e1e1);
        // The 3-argument variant parses as plain arithmetic.
        assert_eq!(one(V1, "clr r1, r2, r3"), 0x1ce3e2e1);
    }

    #[test]
    fn ldi_words_match_the_reference() {
        assert_eq!(one(V1, "ldi r1, 0x1234"), 0x241234e1);
        assert_eq!(one(V1, "ldi r1, &r5"), 0x240014e1);
    }

    #[test]
    fn mov_picks_ldi_or_and_like_the_reference() {
        assert_eq!(one(V1, "mov r1, r2"), 0x10e2e2e1);
        assert_eq!(one(V1, "mov r1.b0, 5"), 0x24000501);
        // A 32-bit destination with a big value: high half first.
        let (ok, words, messages) = assemble(V1, Endianness::Little, 0, "mov r1, 0x12345678");
        assert!(ok, "{messages:?}");
        assert_eq!(words, vec![0x241234c1, 0x24567881]);
        // And a small value stays one word.
        let (_, words, _) = assemble(V1, Endianness::Little, 0, "mov r1, 0xFFFF");
        assert_eq!(words, vec![0x24FFFFE1]);
    }

    #[test]
    fn mvi_register_forms_rewrite_to_and() {
        // The source field is clipped to the move size.
        assert_eq!(one(V1, "mvib r1.b0, r2.b1"), 0x10222201);
        // MVIB narrows w*/full sources to their byte.
        assert_eq!(one(V1, "mvib r1.b0, r2"), 0x10020201);
        // MVIW narrows a full source to w0.
        assert_eq!(one(V1, "mviw r1.w0, r2"), 0x10828281);
        // MVID does not narrow.
        assert_eq!(one(V1, "mvid r1, r2"), 0x10e2e2e1);
        // `*&addr` forms convert through Offset2Reg.
        assert_eq!(one(V1, "mvid *&r4, r2"), 0x10e2e2e4);
    }

    #[test]
    fn mvi_pointer_forms_match_the_reference() {
        assert_eq!(one(V2, "mvib *r1.b0++, *r1.b1++"), 0x2d402101);
        assert_eq!(one(V2, "mvib *r1.b0++, *r1.b3"), 0x2d206101);
        assert_eq!(one(V2, "mvib *r1.b2, *--r1.b0"), 0x2ce00141);
    }

    #[test]
    fn burst_words_match_the_reference() {
        assert_eq!(one(V1, "lbco r1, c31, 0, 4"), 0x91003f81);
        assert_eq!(one(V1, "lbbo r1.b3, r2, 0, b0"), 0xff00c261);
        assert_eq!(one(V1, "sbbo r1.b1, r2, 3, 4"), 0xe10322a1);
        // The BE remap of the destination field bits.
        assert_eq!(one(V1, "lbbo r1.b0, r2, 0, 4"), 0xf1002281);
        let (ok, words, messages) =
            assemble_with_lookup(V1, Endianness::Big, 0, "lbbo r1.b0, r2, 0, 4", &|_| Ok(0));
        assert!(ok, "{messages:?}");
        assert_eq!(words, vec![0xf10022e1]);
    }

    #[test]
    fn xfr_words_match_the_reference() {
        assert_eq!(one(V2, "xin 253, r1, 124"), 0x2efebd81);
        assert_eq!(one(V3, "sxin 3, r1, 2"), 0x2e81c081);
        // An `&rN` destination folds into the address bits.
        assert_eq!(one(V2, "xin 253, &r8, 4"), 0x2efe8188);
    }

    #[test]
    fn lfc_stc_words_match_the_reference() {
        assert_eq!(one(V0, "lfc r1, 5"), 0xb10005e1);
        assert_eq!(one(V0, "stc r1, 5"), 0xa06105e1);
        assert_eq!(one(V0, "stc r1.w0, 5"), 0xa1000581);
        // The 3-operand form writes the source register as the third field.
        assert_eq!(one(V0, "stc r1, 5, r2"), 0xa0e205e1);
    }

    #[test]
    fn jump_words_match_the_reference() {
        // Absolute immediates, register forms, and the return-register forms.
        assert_eq!(one(V1, "jmp #65535"), 0x21ffff00);
        assert_eq!(one(V1, "jmp r5.w2"), 0x20c50000);
        assert_eq!(one(V1, "jmp 10"), 0x21000a00);
        assert_eq!(one(V1, "jal r3, r4.w0"), 0x228400e3);
        assert_eq!(one(V1, "jal r3, 65535"), 0x23ffffe3);
        assert_eq!(one(V1, "ret"), 0x209e0000);
        assert_eq!(one(V1, "call 10"), 0x23000a9e);
    }

    #[test]
    fn quick_branches_are_relative_to_their_own_address() {
        let (ok, words, messages) = assemble(V1, Endianness::Little, 0, "qba 10");
        assert!(ok, "{messages:?}");
        assert_eq!(words, vec![0x7900000a]);
        let (ok, words, _) = assemble(V1, Endianness::Little, 1, "qba 10");
        assert!(ok);
        assert_eq!(words, vec![0x79000009]);
        // A negative offset: −3 & 0x3FF = 0x1FD with its high bits at 25.
        let (ok, words, _) = assemble(V1, Endianness::Little, 3, "qba 0");
        assert!(ok);
        assert_eq!(words, vec![0x7f0000fd]);
        assert_eq!(one(V1, "qbne 8, r1, r2"), 0x68e2e108);
        assert_eq!(one(V1, "qbbs 252, r1.t5"), 0xd105e1fc);
        assert_eq!(one(V1, "wbs r1.t3"), 0xc903e100);
        // WBC/WBS force a zero offset.
        assert_eq!(one(V1, "wbc r1.t2"), 0xd102e100);
    }

    #[test]
    fn loops_are_relative_with_a_register_or_immediate_count() {
        // ILOOP at offset 0, back-edge at 5, count in r2.
        assert_eq!(one(V3, "iloop 5, r2"), 0x30e28005);
        // LOOP with an immediate count: count−1 with the imm flag.
        assert_eq!(one(V3, "loop 5, 100"), 0x31630005);
    }

    #[test]
    fn slp_halt_and_zero_fill_words_match_the_reference() {
        assert_eq!(one(V1, "halt"), 0x2a000000);
        // V1/V2: two words; V3: one.
        let (ok, words, messages) = assemble(V1, Endianness::Little, 0, "slp 1");
        assert!(ok, "{messages:?}");
        assert_eq!(words, vec![0x3e800000, 0x10000000]);
        let (ok, words, _) = assemble(V3, Endianness::Little, 0, "slp 1");
        assert!(ok);
        assert_eq!(words, vec![0x3e800000]);
        // FILL/ZERO on V2+ are single XIN words.
        assert_eq!(one(V2, "fill 4, 4"), 0x2eff0181);
        assert_eq!(one(V2, "zero 0, 122"), 0x2effbc80);
        assert_eq!(one(V2, "zero 2, 2"), 0x2eff80c0);
    }

    #[test]
    fn v1_zero_emits_the_ldi_ladder_from_the_reference() {
        let (ok, words, messages) = assemble(V1, Endianness::Little, 0, "zero 1, 122");
        assert!(ok, "{messages:?}");
        let mut expected = vec![0x240000a0, 0x24000060];
        // regs 1..29 fully, then r30.w0 and r30.b2.
        for reg in 1..=0x1Du32 {
            expected.push(0x24000000 | reg | Field::Full.bits() << 5);
        }
        expected.push(0x24000000 | 0x1E | Field::W0.bits() << 5);
        expected.push(0x24000000 | 0x1E | Field::B2.bits() << 5);
        assert_eq!(words.len(), 33);
        assert_eq!(words, expected);
        // BE mirrors the field inside the register.
        let (ok, words, _) = assemble(V1, Endianness::Big, 0, "zero 0, 122");
        assert!(ok);
        let mut expected = Vec::new();
        for reg in 0..=0x1Du32 {
            expected.push(0x24000000 | reg | Field::Full.bits() << 5);
        }
        expected.push(0x24000000 | 0x1E | Field::W2.bits() << 5);
        assert_eq!(words.len(), 31);
        assert_eq!(words, expected);
    }

    #[test]
    fn version_gates_report_the_shared_message() {
        for (core, line) in [
            (V0, "lmbd r1, r2, 5"),
            (V2, "nopf r1, r2, r3"),
            (V0, "scan r1, 100"),
            (V2, "scan r1, 100"),
            (V0, "mvib r1.b0, r2.b1"),
            (V0, "halt"),
            (V0, "slp 1"),
            (V0, "zero 0, 4"),
            (V1, "xin 5, r1, 4"),
            (V2, "sxin 3, r1, 2"),
            (V2, "loop 5, 4"),
            (V2, "iloop 5, 4"),
            (V1, "lfc r1, 5"),
            (V1, "stc r1, 5"),
            (V1, "fill 0, 4"),
        ] {
            assert_eq!(
                err(core, line),
                "Instruction is illegal with the specified core version",
                "{line}"
            );
        }
        // The indirect MVIx form has its own wording.
        assert_eq!(
            err(V1, "mvib *r1.b0, r2"),
            "This form of MVIx is illegal with the specified core version"
        );
        assert_eq!(one(V2, "mvib *r1.b0, *r1.b1"), 0x2ca02101);
    }

    #[test]
    fn operand_count_checks_match_the_reference() {
        assert_eq!(err(V1, "add r1, r2"), "Expected 3 operands");
        assert_eq!(err(V1, "not r1"), "Expected 2 or 3 operands on NOT");
        assert_eq!(err(V1, "ldi r1"), "Expected 2 operands");
        assert_eq!(err(V1, "mov r1"), "Expected 2 operands");
        assert_eq!(err(V1, "jmp"), "Expected 1 operand");
        assert_eq!(err(V1, "halt r1"), "Expected no operands");
        assert_eq!(err(V1, "ret r1"), "Expected no operands");
        assert_eq!(err(V1, "qba"), "Expected 1 operand");
        assert_eq!(err(V1, "qbne 8, r1"), "Expected 3 operands");
        assert_eq!(err(V1, "clr r1, r2, r3, r4"), "Expected 1 to 3 operands");
        assert_eq!(err(V1, "zero 1"), "Expected 2 operands");
        assert_eq!(err(V2, "xin 5, r1"), "Expected 3 operands");
        assert_eq!(err(V1, "lbbo r1, r2, 0"), "Expected 4 operands");
        assert_eq!(
            err(V1, "qbbs 8, r1, r2, r3, r4"),
            "Expected 2 to 3 operands"
        );
        assert_eq!(err(V1, "wbc"), "Expected 1 to 2 operands");
        assert_eq!(err(V0, "stc r1"), "Expected 2 or 3 operands");
        assert_eq!(
            err(V1, "mvib r1, r2, b0"),
            "3 operand mode not supported on this core"
        );
    }

    #[test]
    fn instruction_specific_checks_match_the_reference() {
        assert_eq!(
            err(V1, "scan r1.b0, 100"),
            "Register fields not allowed on operand 1"
        );
        assert_eq!(
            err(V1, "lbbo r1.b0, r2.w0, 0, 4"),
            "Register fields not allowed on operand 2"
        );
        assert_eq!(err(V2, "xin 5, r31, 4"), "Operand 2 R31 is illegal");
        assert_eq!(
            err(V2, "mvib *r2.b0, *r1.b1"),
            "RegFile pointers must be R1.b0 through R1.b3"
        );
        // itype == 0: no indirection anywhere.
        assert_eq!(
            err(V2, "mvib r001, r2"),
            "No indirection specified (use MOV)"
        );
        assert_eq!(
            err(V1, "zero 120, 5"),
            "Clear length exceeds register file length"
        );
        assert_eq!(
            err(V2, "fill 120, 5"),
            "Length exceeds register file length"
        );
        assert_eq!(err(V1, "zero 0, 0"), "Zero length clear");
        assert_eq!(err(V2, "fill 0, 0"), "Zero length fill");
        assert_eq!(err(V3, "loop 5, 0"), "Null loop count");
        assert_eq!(
            err(V1, "clr r1"),
            "Single operand mode must specify .T field"
        );
        assert_eq!(
            err(V1, "qbbs 8, r1"),
            "Two operand mode must specify .T field"
        );
        assert_eq!(
            err(V1, "qbbs 8, r1.t5, 5"),
            "Three operand mode may not use .T field"
        );
        assert_eq!(err(V1, "zzz r1"), "Invalid opcode");
    }

    #[test]
    fn label_targets_flow_through_the_expression() {
        // A quick branch to a forward label, as the engine resolves it.
        let (ok, words, messages) =
            assemble_with_lookup(V1, Endianness::Little, 0, "qba target", &|name| {
                if name == "target" { Ok(10) } else { Err(()) }
            });
        assert!(ok, "{messages:?}");
        assert_eq!(words, vec![0x7900000a]);
    }
}

#[cfg(test)]
mod ldi32_tests {

    use super::*;

    fn one(core: u8, imm: &str) -> Vec<u32> {
        let mut diags = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let lookup: &LabelLookup<'_> = &|_| Err(());
        let env = OpEnv {
            core,
            endianness: Endianness::Little,
            pass: 2,
            code_offset: 0,
            ret_reg_value: 30,
            ret_reg_field: Field::W0,
            lookup,
        };
        let terms = vec![b"ldi32".to_vec(), b"r5".to_vec(), imm.as_bytes().to_vec()];
        let mut words = Vec::new();
        let ok = process_op(&env, &terms, &location, &mut diags, &mut |w| words.push(w));
        assert!(ok, "{imm}: unexpected failure");
        assert_eq!(diags.items().len(), 0, "{imm}: unexpected diagnostics");
        words
    }

    #[test]
    fn small_immediate_is_one_ldi() {
        // The same word `ldi r5, 1234` produces: the LDI default destination
        // field is W1 (`FIELDTYPE_15_8`).
        assert_eq!(one(3, "1234"), vec![0x2404_D2E5]);
    }

    #[test]
    fn wide_immediate_is_two_ldis_upper_first() {
        assert_eq!(
            one(3, "0x00123456"),
            vec![
                0x24 << 24 | 5 | Field::W2.bits() << 5 | 0x0012 << 8,
                0x24 << 24 | 5 | Field::W0.bits() << 5 | 0x3456 << 8,
            ]
        );
    }
}
