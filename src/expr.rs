//! Expression evaluation.
//! `EXP_getValue`, `EXP_getOperation` and `GetRegisterOffset`.
//!
//! The algorithm: a flat scan fills two
//! parallel arrays (values and operators), then a reduction loop applies the
//! left-most highest-precedence operator until one value remains. Unary `-`/`~`
//! and parentheses are part of the value scanner, so they bind tighter than
//! every binary operator.
//!
//! Value model: 32-bit unsigned wrapping arithmetic on all platforms. `-` is
//! `wrapping_neg`, `>>` is logical, shifts are masked to `count & 31` (the C
//! UB pinned by the contract), division and modulo are unsigned and pass-1
//! yields `0` for a zero divisor with no diagnostic while pass 2 reports
//! `Divide by zero` / `Mod by zero`.
//!
//! Scan order matters: every value is resolved before any operator is applied,
//! so `1/0 + nosuch` on pass 2 reports `Not found: 'nosuch'` and never reaches
//! the division. An unknown label returns "end of expression" on pass 2 (one
//! diagnostic, the rest is not examined) and `0` on pass 1 (scan continues).
//! Parenthesised sub-expressions evaluate with no location, exactly as the
//! reference's location-less inner reports — do not thread the location through.

#![forbid(unsafe_code)]
use crate::diag::{Diagnostics, Level, Location};

/// 32 values, 31 operators.
pub const MAXTERM: usize = 32;

/// The binary operators.
/// The comparison tier is the clpru dialect's extension
/// (`clpru-conditional`): the pasm dialect never produces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Multiply,
    Divide,
    Mod,
    Add,
    Subtract,
    LeftShift,
    RightShift,
    And,
    Xor,
    Or,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    LogicalAnd,
    LogicalOr,
}

impl Op {
    /// `prec[]`: smaller is higher precedence. Comparisons bind looser than
    /// every pasm operator, C-style.
    fn precedence(self) -> u32 {
        match self {
            Self::Multiply | Self::Divide | Self::Mod => 1,
            Self::Add | Self::Subtract => 2,
            Self::LeftShift | Self::RightShift => 3,
            Self::And => 4,
            Self::Xor => 5,
            Self::Or => 6,
            Self::Equal
            | Self::NotEqual
            | Self::Less
            | Self::LessEqual
            | Self::Greater
            | Self::GreaterEqual => 7,
            Self::LogicalAnd => 8,
            Self::LogicalOr => 9,
        }
    }
}

/// Why an expression failed. `Reported` diagnostics are already recorded;
/// `Silent` matches the message-less −1 failures (the caller adds its
/// own wrapper diagnostic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprError {
    /// `Max term count exceeded`
    MaxTermCount,
    /// A silent failure (unbalanced values/ops, bad number, bad operator,
    /// unterminated parenthesis, unary on a failed value).
    Silent,
}

/// The evaluator's shared context, threaded through the scan.
struct ExprCx<'a> {
    /// The current pass.
    pass: u8,
    /// The diagnostic location, `None` inside parentheses.
    location: Option<&'a Location>,
    /// The run's diagnostics.
    diags: &'a mut Diagnostics,
    /// The label lookup.
    lookup: &'a LabelLookup<'a>,
    /// The core byte order.
    endianness: Endianness,
    /// The operator set.
    dialect: Dialect,
}

/// A label lookup for the expression: `Ok(value)` for a known label, `Err` for
/// an unknown one. The engine implements the pass asymmetry (pass 1: value 0
/// with no diagnostic; pass 2: `Not found: '%s'`).
pub type LabelLookup<'a> = dyn Fn(&str) -> Result<u32, ()> + 'a;

/// The core byte order (`-E`), mirroring `GetRegisterOffset`'s two layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endianness {
    /// `-E` absent: the field address counts from the low byte.
    Little,
    /// `-E`: the field address counts from the high byte.
    Big,
}

/// Every shift count is masked to its low five bits.
const SHIFT_MASK: u32 = 31;

/// The PRU register file holds `R0`–`R31`.
const REGISTER_COUNT: u32 = 32;

/// Evaluates `text` (one term, `#` already stripped) into `result`.
///
/// `pass` is 1 or 2; `location` is attached to diagnostics — except inside
/// parentheses, where the report carries no location.
///
/// # Errors
/// `ExprError::MaxTermCount` (`Max term count exceeded`) or
/// `ExprError::Silent` for the message-less failures.
pub fn expression(
    text: &str,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
) -> Result<u32, ExprError> {
    expression_at(
        text,
        pass,
        Some(location),
        diags,
        lookup,
        endianness,
        Dialect::Pasm,
    )
}

/// Evaluates one `.if`/`.elseif` term (`clpru-conditional`): the pasm
/// operators plus the comparison tier — `=`, `==`, `!=`, `<`, `<=`, `>`,
/// `>=`, a non-zero comparison being 1 and a zero one 0.
///
/// # Errors
/// Same contract as [`expression`].
pub fn expression_clpru(
    text: &str,
    pass: u8,
    location: &Location,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
) -> Result<u32, ExprError> {
    expression_at(
        text,
        pass,
        Some(location),
        diags,
        lookup,
        endianness,
        Dialect::Clpru,
    )
}

/// Which operator set the scanner accepts: the pasm ten, or the
/// clpru extension with the comparison tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    Pasm,
    Clpru,
}

/// The evaluator with the location as an `Option`: `None` is the
/// `Expression(0, …)` call that evaluates a parenthesised sub-expression, so
/// every diagnostic it raises is unlocated.
fn expression_at(
    text: &str,
    pass: u8,
    location: Option<&Location>,
    diags: &mut Diagnostics,
    lookup: &LabelLookup<'_>,
    endianness: Endianness,
    dialect: Dialect,
) -> Result<u32, ExprError> {
    let bytes = text.as_bytes();
    let mut values = [0u32; MAXTERM];
    // Entries above `opidx` are never read.
    let mut ops = [Op::Or; MAXTERM];
    let mut validx = 0usize;
    let mut opidx = 0usize;
    let mut idx = 0usize;

    let mut last_rc = 0i32;

    // 1. The scan loop: alternate value and operation. The 32nd value still
    // reads its trailing operation: `Max term count exceeded` fires only when
    // a 33rd value would be needed (the loop's `i` is the last operation's
    // return code).
    let mut cx = ExprCx {
        pass,
        location,
        diags,
        lookup,
        endianness,
        dialect,
    };
    while validx < MAXTERM {
        let rc = exp_get_value(bytes, &mut idx, &mut values[validx], &mut cx);
        last_rc = rc;
        if rc < 0 {
            return Err(ExprError::Silent);
        }
        if rc == 0 {
            break;
        }
        validx += 1;
        let rc = exp_get_operation(bytes, &mut idx, &mut ops[opidx], dialect);
        last_rc = rc;
        if rc < 0 {
            return Err(ExprError::Silent);
        }
        if rc == 0 {
            break;
        }
        opidx += 1;
    }

    // 2. The loop exited with a pending operator: a 33rd value would be needed.
    if last_rc != 0 {
        diags.report(
            pass,
            Level::Error,
            location.cloned(),
            "Max term count exceeded".to_owned(),
        );
        return Err(ExprError::MaxTermCount);
    }

    // 4. Balance check: no diagnostic.
    if opidx >= validx || validx == 0 {
        return Err(ExprError::Silent);
    }

    // 5–7. Reduction: left-most highest-precedence operator, gaps closed.
    while opidx > 0 {
        let mut maxprec = 0usize;
        for i in 1..opidx {
            if ops[i].precedence() < ops[maxprec].precedence() {
                maxprec = i;
            }
        }
        let left = values[maxprec];
        let right = values[maxprec + 1];
        let applied = apply(ops[maxprec], left, right, pass, location, diags)?;
        values[maxprec] = applied;
        values.copy_within(maxprec + 2.., maxprec + 1);
        ops.copy_within(maxprec + 1.., maxprec);
        opidx -= 1;
        validx -= 1;
    }

    if validx != 1 {
        diags.report(
            pass,
            Level::Error,
            location.cloned(),
            "Exp internal error".to_owned(),
        );
        return Err(ExprError::Silent);
    }

    Ok(values[0])
}

/// Applies one operator. Division and modulo by zero are pass-2 errors with
/// no location inside parentheses; pass 1 yields 0 silently.
fn apply(
    op: Op,
    left: u32,
    right: u32,
    pass: u8,
    location: Option<&Location>,
    diags: &mut Diagnostics,
) -> Result<u32, ExprError> {
    fn report_zero(
        diags: &mut Diagnostics,
        pass: u8,
        location: Option<&Location>,
        what: &str,
    ) -> Result<u32, ExprError> {
        // Inside parentheses the report carries
        // no location.
        if pass == 2 {
            diags.report(pass, Level::Error, location.cloned(), what.to_owned());
            Err(ExprError::Silent)
        } else {
            Ok(0)
        }
    }
    Ok(match op {
        Op::Multiply => left.wrapping_mul(right),
        Op::Divide => {
            if right == 0 {
                return report_zero(diags, pass, location, "Divide by zero");
            }
            left / right
        }
        Op::Mod => {
            if right == 0 {
                return report_zero(diags, pass, location, "Mod by zero");
            }
            left % right
        }
        Op::Add => left.wrapping_add(right),
        Op::Subtract => left.wrapping_sub(right),
        Op::LeftShift => left.wrapping_shl(right & SHIFT_MASK),
        Op::RightShift => left.wrapping_shr(right & SHIFT_MASK),
        Op::And => left & right,
        Op::Xor => left ^ right,
        Op::Or => left | right,
        // The clpru comparison tier (`clpru-conditional`): 1 or 0, unsigned.
        Op::Equal => u32::from(left == right),
        Op::NotEqual => u32::from(left != right),
        Op::Less => u32::from(left < right),
        Op::LessEqual => u32::from(left <= right),
        Op::Greater => u32::from(left > right),
        Op::GreaterEqual => u32::from(left >= right),
        // The clpru logical tier: non-zero is true, the result is 1/0.
        Op::LogicalAnd => u32::from(left != 0 && right != 0),
        Op::LogicalOr => u32::from(left != 0 || right != 0),
    })
}

/// `EXP_getValue` (248–412). Returns 0 = end of string, 1 = a value was
/// stored, −1 = silent error. `idx` always advances like the reference's
/// `*pIdx`.
fn exp_get_value(src: &[u8], idx: &mut usize, value: &mut u32, cx: &mut ExprCx) -> i32 {
    skip_blanks(src, idx);
    let Some(&c) = src.get(*idx) else {
        return 0;
    };

    // Name, `&name`, or `.`: the label/register-address scan.
    if c == b'&' || c == b'.' || label_char(c, true) {
        let mut lbl = Vec::new();
        let mut j = *idx;
        lbl.push(c);
        j += 1;
        while let Some(&n) = src.get(j) {
            if n == b'.' || label_char(n, false) {
                lbl.push(n);
                j += 1;
            } else {
                break;
            }
        }
        *idx = j;

        let lblstr = String::from_utf8_lossy(&lbl).into_owned();
        if let Some(rest) = lblstr.strip_prefix('&') {
            // A register address: `&r5[.Wb][.Bc]` (never `.T`).
            if let Some(offset) = get_register_offset(rest, cx.endianness) {
                *value = offset;
                return 1;
            }
        }
        // Label cx.lookup: cx.pass 1 unknown → 0 silently; cx.pass 2 → `Not found`,
        // which ends the expression (return 0, not −1).
        match (cx.lookup)(&lblstr) {
            Ok(v) => {
                *value = v;
                1
            }
            Err(()) if cx.pass == 1 => {
                *value = 0;
                1
            }
            Err(()) => {
                cx.diags.report(
                    cx.pass,
                    Level::Error,
                    cx.location.cloned(),
                    format!("Not found: '{lblstr}'"),
                );
                0
            }
        }
    } else if c == b'-' {
        // Unary minus: the negation applies only when the inner scan
        // succeeded (`if (i<0) rc = i; else tval = -tval;`).
        *idx += 1;
        let mut tval = 0u32;
        let rc = exp_get_value(src, idx, &mut tval, cx);
        if rc < 0 {
            return rc;
        }
        *value = tval.wrapping_neg();
        rc
    } else if c == b'~' {
        // Unary not: the same conditional application.
        *idx += 1;
        let mut tval = 0u32;
        let rc = exp_get_value(src, idx, &mut tval, cx);
        if rc < 0 {
            return rc;
        }
        *value = !tval;
        rc
    } else if c == b'(' {
        // Parenthesised sub-expression, evaluated with no cx.location.
        let mut depth = 0usize;
        let mut j = *idx;
        let mut closed = None;
        while let Some(&n) = src.get(j) {
            if n == b'(' {
                depth += 1;
            } else if n == b')' {
                depth -= 1;
                if depth == 0 {
                    closed = Some(j);
                    break;
                }
            }
            j += 1;
        }
        let Some(close) = closed else {
            // NUL before the matching `)`.
            return -1;
        };
        // The reference overwrites the `)` with NUL and evaluates the inside
        // recursively with `ps == NULL` — inner diagnostics carry no cx.location.
        let inner = String::from_utf8_lossy(&src[*idx + 1..close]).into_owned();
        match expression_at(
            &inner,
            cx.pass,
            None,
            cx.diags,
            cx.lookup,
            cx.endianness,
            cx.dialect,
        ) {
            Ok(v) => {
                *value = v;
                *idx = close + 1;
                1
            }
            // The inner diagnostics are already recorded; the reference
            // propagates a plain -1 and leaves `*pIdx` meaningless.
            Err(_) => -1,
        }
    } else if c.is_ascii_digit() {
        // Number: the first digit is `c` itself; `0` followed by `x`/`b`
        // selects the base (lower-case prefixes only), a bare `0` is octal,
        // anything else is decimal. A digit ≥ base fails; a long literal
        // wraps.
        let mut tval = (c - b'0') as u32;
        let mut base: u32 = 10;
        let mut j = *idx + 1;
        if tval == 0 {
            match src.get(j) {
                Some(&b'x') => {
                    base = 16;
                    j += 1;
                }
                Some(&b'b') => {
                    base = 2;
                    j += 1;
                }
                _ => base = 8,
            }
        }
        while let Some(&d) = src.get(j) {
            let digit = if d.is_ascii_digit() {
                (d - b'0') as u32
            } else if base == 16 && d.is_ascii_hexdigit() {
                (d.to_ascii_lowercase() - b'a' + 10) as u32
            } else {
                break;
            };
            if digit >= base {
                return -1;
            }
            tval = tval.wrapping_mul(base).wrapping_add(digit);
            j += 1;
        }
        *value = tval;
        *idx = j;
        1
    } else {
        -1
    }
}

/// `EXP_getOperation` (420–479). Returns 0 = end of string, 1 = an operator
/// was stored, −1 = silent error. The clpru cx.dialect additionally accepts the
/// comparison tier: `=`, `==`, `!=`, `<`, `<=`, `>`, `>=`.
fn exp_get_operation(src: &[u8], idx: &mut usize, op: &mut Op, dialect: Dialect) -> i32 {
    skip_blanks(src, idx);
    let Some(&c) = src.get(*idx) else {
        return 0;
    };
    let known = match c {
        b'*' => Some(Op::Multiply),
        b'/' => Some(Op::Divide),
        b'%' => Some(Op::Mod),
        b'+' => Some(Op::Add),
        b'-' => Some(Op::Subtract),
        // `&&`/`||` (clpru) before the single-char bitwise forms.
        b'&' | b'|' if dialect == Dialect::Clpru && src.get(*idx + 1) == Some(&c) => {
            *idx += 1;
            Some(if c == b'&' {
                Op::LogicalAnd
            } else {
                Op::LogicalOr
            })
        }
        b'&' => Some(Op::And),
        b'^' => Some(Op::Xor),
        b'|' => Some(Op::Or),
        b'<' | b'>' | b'=' | b'!' if dialect == Dialect::Clpru => {
            // `<<`/`>>` stay shifts; then the two-char comparisons; the
            // single-char remainder is the comparison itself (`=` is TI's
            // equality spelling). Every two-char match advances past its
            // second character here; the caller adds the common step.
            let next = src.get(*idx + 1);
            let mut advance = 0usize;
            let two = match (c, next) {
                (o @ (b'<' | b'>'), Some(n)) if *n == o => {
                    advance = 1;
                    Some(if o == b'<' {
                        Op::LeftShift
                    } else {
                        Op::RightShift
                    })
                }
                (b'<', Some(b'=')) => {
                    advance = 1;
                    Some(Op::LessEqual)
                }
                (b'>', Some(b'=')) => {
                    advance = 1;
                    Some(Op::GreaterEqual)
                }
                (b'=', Some(b'=')) => {
                    advance = 1;
                    Some(Op::Equal)
                }
                (b'!', Some(b'=')) => {
                    advance = 1;
                    Some(Op::NotEqual)
                }
                _ => None,
            };
            *idx += advance;
            if let Some(o) = two {
                Some(o)
            } else {
                match c {
                    b'=' => Some(Op::Equal),
                    b'!' => return -1,
                    b'<' => Some(Op::Less),
                    _ => Some(Op::Greater),
                }
            }
        }
        b'<' | b'>' => {
            let shifted = if c == b'<' {
                Op::LeftShift
            } else {
                Op::RightShift
            };
            // `<<`/`>>`: the second char must match; on failure the scanner
            // leaves `*pIdx` after the first char.
            if src.get(*idx + 1) == Some(&c) {
                *idx += 1;
                Some(shifted)
            } else {
                *idx += 1;
                return -1;
            }
        }
        _ => None,
    };
    match known {
        Some(o) => {
            *idx += 1;
            *op = o;
            1
        }
        None => -1,
    }
}

fn skip_blanks(src: &[u8], idx: &mut usize) {
    while matches!(src.get(*idx), Some(b' ' | 0x09)) {
        *idx += 1;
    }
}

/// Label characters, ASCII only; `first` restricts to a letter
/// or `_`.
fn label_char(c: u8, first: bool) -> bool {
    // `?` extends the C's `LabelChar` for the TI local-label convention
    // (`SKIP?` renamed to `_SKIP?_<id>_<n>_` by macro expansion,
    // `clpru-conditional`).
    if first {
        matches!(c, b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'?')
    } else {
        matches!(c, b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'?' | b'0'..=b'9')
    }
}

/// `GetRegisterOffset` (491–584): `R<num>[.W<num>][.B<num>]` — no `.T`. The
/// value is the byte address of the field: little-endian `reg*4 + offset`;
/// big-endian mirrors the field inside the word. V0 never has register
/// addresses (the caller checks the core).
fn get_register_offset(rest: &str, endianness: Endianness) -> Option<u32> {
    let b = rest.as_bytes();
    let mut i = 0usize;
    let first = *b.first()?;
    if first.eq_ignore_ascii_case(&b'R') {
        i += 1;
    } else {
        return None;
    }
    let mut reg: u32 = 0;
    let mut digits = 0;
    while let Some(&d) = b.get(i) {
        if d.is_ascii_digit() {
            reg = reg.wrapping_mul(10).wrapping_add((d - b'0') as u32);
            digits += 1;
            i += 1;
        } else {
            break;
        }
    }
    if digits == 0 || reg >= REGISTER_COUNT {
        return None;
    }

    let mut width: u32 = 32;
    let mut offset: u32 = 0;
    while b.get(i) == Some(&b'.') {
        i += 1;
        let kind = *b.get(i)?;
        let kind = kind.to_ascii_uppercase();
        if kind != b'W' && kind != b'B' {
            return None;
        }
        i += 1;
        let mut val: u32 = 0;
        let mut sub_digits = 0;
        while let Some(&d) = b.get(i) {
            if d.is_ascii_digit() {
                val = val.wrapping_mul(10).wrapping_add((d - b'0') as u32);
                sub_digits += 1;
                i += 1;
            } else {
                break;
            }
        }
        if sub_digits == 0 {
            return None;
        }
        if kind == b'W' {
            if val * 8 + 16 > width {
                return None;
            }
            width = 16;
            offset += val;
        } else {
            if val * 8 + 8 > width {
                return None;
            }
            width = 8;
            offset += val;
        }
    }

    if endianness == Endianness::Big {
        width /= 8;
        offset = 4 - offset - width;
    }
    Some(reg * 4 + offset)
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    /// The label lookup closure the evaluator consumes.
    type Lookup<'a> = Box<dyn Fn(&str) -> Result<u32, ()> + 'a>;

    /// The lookup closure plus the unknown names it recorded.
    struct Table {
        lookup: Lookup<'static>,
        unknown: Rc<RefCell<Vec<String>>>,
    }

    /// A lookup from a fixed table; unknown names are recorded for the
    /// pass-asymmetry assertions.
    fn table(names: &[(&str, u32)]) -> Table {
        let unknown: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let map: BTreeMap<String, u32> = names
            .iter()
            .map(|(n, v)| (n.to_ascii_lowercase(), *v))
            .collect();
        let unknown2 = Rc::clone(&unknown);
        Table {
            lookup: Box::new(move |name: &str| {
                if let Some(&v) = map.get(name) {
                    Ok(v)
                } else {
                    unknown2.borrow_mut().push(name.to_owned());
                    Err(())
                }
            }),
            unknown,
        }
    }

    fn eval(src: &str, pass: u8) -> Result<u32, ExprError> {
        let table = table(&[]);
        let mut diags = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        expression(
            src,
            pass,
            &location,
            &mut diags,
            &table.lookup,
            Endianness::Little,
        )
    }

    fn eval_clpru(src: &str) -> Result<u32, ExprError> {
        let table = table(&[]);
        let mut diags = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        expression_clpru(
            src,
            2,
            &location,
            &mut diags,
            &table.lookup,
            Endianness::Little,
        )
    }

    type EvalWith = (Result<u32, ExprError>, Vec<String>);

    fn eval_with(src: &str, pass: u8, names: &[(&str, u32)]) -> EvalWith {
        let table = table(names);
        let mut diags = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let r = expression(
            src,
            pass,
            &location,
            &mut diags,
            &table.lookup,
            Endianness::Little,
        );
        (r, table.unknown.borrow().clone())
    }

    fn messages(pp: &Diagnostics) -> Vec<String> {
        pp.items().iter().map(|d| d.message.clone()).collect()
    }

    #[test]
    fn reference_operator_examples() {
        assert_eq!(eval("20-5-3", 2), Ok(12));
        assert_eq!(eval("64/4/2", 2), Ok(8));
        assert_eq!(eval("100/10*10", 2), Ok(100));
        assert_eq!(eval("(2+3)*4", 2), Ok(20));
    }

    #[test]
    fn unsigned_semantics() {
        assert_eq!(eval("-1 >> 1", 2), Ok(0x7fff_ffff));
        assert_eq!(eval("(0-5)/3", 2), Ok(0x5555_5553));
        assert_eq!(eval("(0-5)%3", 2), Ok(2));
        assert_eq!(eval("-1", 2), Ok(0xffff_ffff));
        assert_eq!(eval("~0", 2), Ok(0xffff_ffff));
    }

    #[test]
    fn shifts_mask_to_five_bits() {
        assert_eq!(eval("1<<32", 2), Ok(1));
        assert_eq!(eval("1<<33", 2), Ok(2));
        assert_eq!(eval("1<<35", 2), Ok(8));
        assert_eq!(eval("1>>32", 2), Ok(1));
    }

    #[test]
    fn number_formats() {
        assert_eq!(eval("0x1f", 2), Ok(31));
        assert_eq!(eval("0x1F", 2), Ok(31));
        assert_eq!(eval("010", 2), Ok(8));
        assert_eq!(eval("007", 2), Ok(7));
        assert_eq!(eval("0b101", 2), Ok(5));
        assert_eq!(eval("0x", 2), Ok(0));
        assert_eq!(eval("0b", 2), Ok(0));
        // `0X` — upper-case prefix is an error (silent).
        assert_eq!(eval("0X1f", 2), Err(ExprError::Silent));
        assert_eq!(eval("0B11", 2), Err(ExprError::Silent));
        // `08` — 8 is not an octal digit.
        assert_eq!(eval("08", 2), Err(ExprError::Silent));
    }

    #[test]
    fn and_is_lower_than_shift_xor_below_or() {
        // `&` binds looser than `<<`: 1 << 1 & 1 == (1<<1) & 1 == 0.
        assert_eq!(eval("1<<1&1", 2), Ok(0));
        // `^` binds looser than `&`: 2 & 3 ^ 3 == (2&3)^3 == 1.
        assert_eq!(eval("2&3^3", 2), Ok(1));
        // `|` lowest: 1 | 2 ^ 2 == 1 | (2^2) == 1.
        assert_eq!(eval("1|2^2", 2), Ok(1));
    }

    // The clpru comparison tier (`clpru-conditional`): only the clpru
    // dialect accepts it, and it binds looser than every pasm operator.

    #[test]
    fn clpru_comparisons_yield_one_or_zero() {
        assert_eq!(eval_clpru("7 = 7"), Ok(1));
        assert_eq!(eval_clpru("7 == 7"), Ok(1));
        assert_eq!(eval_clpru("7 != 8"), Ok(1));
        assert_eq!(eval_clpru("2 < 3"), Ok(1));
        assert_eq!(eval_clpru("3 <= 3"), Ok(1));
        assert_eq!(eval_clpru("3 > 0"), Ok(1));
        assert_eq!(eval_clpru("2 >= 3"), Ok(0));
        assert_eq!(eval_clpru("7 = 8"), Ok(0));
        assert_eq!(eval_clpru("1 != 1"), Ok(0));
        // Unsigned: -1 is the largest value.
        assert_eq!(eval_clpru("-1 > 0"), Ok(1));
    }

    #[test]
    fn comparisons_bind_looser_than_the_pasm_operators() {
        assert_eq!(eval_clpru("1 + 1 = 2"), Ok(1));
        assert_eq!(eval_clpru("2 * 3 > 5"), Ok(1));
        assert_eq!(eval_clpru("1 << 4 = 16"), Ok(1));
        // Left-associative: (3 > 2) = 1 → 1 = 1 → 1.
        assert_eq!(eval_clpru("3 > 2 = 1"), Ok(1));
    }

    #[test]
    fn the_pasm_dialect_still_rejects_comparisons() {
        assert_eq!(eval("3 > 0", 2), Err(ExprError::Silent));
        assert_eq!(eval("1 = 1", 2), Err(ExprError::Silent));
        // `<<`/`>>` still work there.
        assert_eq!(eval("1 << 4", 2), Ok(16));
    }

    #[test]
    fn divide_by_zero_is_pass_2_only() {
        // Pass 1: 0, silent.
        assert_eq!(eval("1/0", 1), Ok(0));
        let (r, _) = eval_with("1/0", 1, &[]);
        assert_eq!(r, Ok(0));
        // Pass 2: error with the exact message.
        let mut pp = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let table = table(&[]);
        let r = expression(
            "1/0",
            2,
            &location,
            &mut pp,
            &table.lookup,
            Endianness::Little,
        );
        assert_eq!(r, Err(ExprError::Silent));
        assert_eq!(messages(&pp), ["Divide by zero"]);
    }

    #[test]
    fn unknown_label_pass_asymmetry() {
        // Pass 1: 0 silently, scan continues.
        let (r, _) = eval_with("nosuch", 1, &[]);
        assert_eq!(r, Ok(0));
        // Pass 2: one `Not found`, then the expression ends (returns -1).
        let (r, unknown) = eval_with("nosuch", 2, &[]);
        assert_eq!(r, Err(ExprError::Silent));
        assert_eq!(unknown, ["nosuch".to_owned()]);
    }

    #[test]
    fn not_found_beats_the_division() {
        // Values resolve first: the unknown label wins over 1/0 on pass 2.
        let mut pp = Diagnostics::new();
        let table = table(&[]);
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let r = expression(
            "1/0 + nosuch",
            2,
            &location,
            &mut pp,
            &table.lookup,
            Endianness::Little,
        );
        assert_eq!(r, Err(ExprError::Silent));
        assert_eq!(messages(&pp), ["Not found: 'nosuch'"]);
    }

    #[test]
    fn max_term_count_at_33_values() {
        let src = "1+".repeat(33);
        let mut pp = Diagnostics::new();
        let table = table(&[]);
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let r = expression(
            &src,
            2,
            &location,
            &mut pp,
            &table.lookup,
            Endianness::Little,
        );
        assert_eq!(r, Err(ExprError::MaxTermCount));
        assert_eq!(messages(&pp), ["Max term count exceeded"]);
        // 32 values are fine.
        let src32 = format!("{}1", "1+".repeat(31));
        assert_eq!(eval(&src32, 2), Ok(32));
    }

    #[test]
    fn unbalanced_silent_failures() {
        assert_eq!(eval("1+", 2), Err(ExprError::Silent));
        assert_eq!(eval("()", 2), Err(ExprError::Silent));
        assert_eq!(eval("(1+2", 2), Err(ExprError::Silent));
        assert_eq!(eval("5 */ 3", 2), Err(ExprError::Silent));
        assert_eq!(eval("1 < 2", 2), Err(ExprError::Silent));
    }

    #[test]
    fn parentheses_report_without_location() {
        let mut pp = Diagnostics::new();
        let table = table(&[]);
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let r = expression(
            "(1/0) + 1",
            2,
            &location,
            &mut pp,
            &table.lookup,
            Endianness::Little,
        );
        assert_eq!(r, Err(ExprError::Silent));
        let msgs = messages(&pp);
        assert_eq!(msgs[0], "Divide by zero");
        assert_eq!(pp.items()[0].location, None);
    }

    #[test]
    fn register_offsets_little_endian() {
        let cases = [
            ("&r5", 20u32),
            ("&r5.w1", 21),
            ("&r5.w2", 22),
            ("&r1.b2", 6),
            ("&r5.b3", 23),
            ("&r5.w1.b1", 22),
            ("&r5.w2.b1", 23),
            ("&r31", 124),
        ];
        for (src, expected) in cases {
            assert_eq!(eval(src, 2), Ok(expected), "{src}");
        }
    }

    #[test]
    fn register_offsets_rejected() {
        for src in [
            "&r32",
            "&r5.w3",
            "&r5.b4",
            "&r5.t3",
            "&r5.x1",
            "&r5.",
            "&r",
            "&r5..b1",
            "&b1",
            "&t3",
            "&w1",
            "&r5.b2.w1",
        ] {
            // Rejected as a register address → label lookup → not found on
            // pass 2 → silent end.
            assert_eq!(eval(src, 2), Err(ExprError::Silent), "{src}");
        }
    }

    #[test]
    fn register_offsets_big_endian() {
        let mut pp = Diagnostics::new();
        let table = table(&[]);
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        let cases = [
            ("&r5.w1", 21u32),
            ("&r5.w2", 20),
            ("&r5.b1", 22),
            ("&r5.b3", 20),
            ("&r0.b3", 0),
        ];
        for (src, expected) in cases {
            let r = expression(src, 2, &location, &mut pp, &table.lookup, Endianness::Big);
            assert_eq!(r, Ok(expected), "{src}");
        }
    }

    #[test]
    fn registers_are_not_values() {
        let (r, unknown) = eval_with("r5", 2, &[]);
        assert_eq!(r, Err(ExprError::Silent));
        assert_eq!(unknown, ["r5".to_owned()]);
    }

    #[test]
    fn digit_at_least_base_is_an_error() {
        // `1abc`: `a` is a hex digit at decimal base 10 — the reference's number
        // loop reports a silent failure (the C code, not the note's guess).
        let (r, unknown) = eval_with("1abc", 2, &[]);
        assert_eq!(r, Err(ExprError::Silent));
        assert_eq!(unknown, Vec::<String>::new());
    }
}
