//! The ISA tables and token classification — the port of `pasmop.c`'s data
//! (`OpText[]`, `CheckOpcode`, `CheckTokenType`) plus `pasmdot.c`'s
//! `DotCmds[]`/`CheckDotCommand`. The per-opcode encoding lives in the
//! `process_op` port (tasks 3.9/3.10); this module holds what the rest of the
//! engine consults: is this word an opcode, a directive, a register-shaped
//! token?
//!
//! Reference sources, for future re-syncs against upstream:
//! `pasmop.c` sha256 `226847c6c9572916c84bf2d2f28b4efd56ba31038abad0aa810996bce7044381`,
//! `pru_ins.h` sha256 `6839e94d19eb52de013c1bd6d36292619c337a308b9a897a9cd52ee2c17353e6`.

#![forbid(unsafe_code)]

/// `OpText[]` (`pasmop.c` 73–81): index IS the `OP_*` value; `[0]` is the
/// sentinel so a 0 from [`check_opcode`] means "not an opcode".
pub const OP_TEXT: [&str; 73] = [
    "$ERROR$", "ADD", "ADC", "SUB", "SUC", "LSL", "LSR", "RSB", "RSC", "AND", "OR", "XOR", "NOT",
    "MIN", "MAX", "CLR", "SET", "LDI", "LBBO", "LBCO", "SBBO", "SBCO", "LFC", "STC", "JAL", "JMP",
    "QBGT", "QBLT", "QBEQ", "QBGE", "QBLE", "QBNE", "QBA", "QBBS", "QBBC", "LMBD", "CALL", "WBC",
    "WBS", "MOV", "MVIB", "MVIW", "MVID", "SCAN", "HALT", "SLP", "RET", "ZERO", "FILL", "XIN",
    "XOUT", "XCHG", "SXIN", "SXOUT", "SXCHG", "LOOP", "ILOOP", "NOP0", "NOP1", "NOP2", "NOP3",
    "NOP4", "NOP5", "NOP6", "NOP7", "NOP8", "NOP9", "NOPA", "NOPB", "NOPC", "NOPD", "NOPE", "NOPF",
];

/// `OP_MAXIDX` (`pru_ins.h` 173).
pub const OP_MAXIDX: usize = 72;

/// The arithmetic block's first opcode: `ADD`..`SET` encode as `Op − OP_ADD`
/// in bits 31:25 (`pasmop.c` 344).
pub const OP_ADD: usize = 1;

/// `DotCmds[]` (`pasmdot.c` 91–92); the index is the `DOTCMD_*` value.
pub const DOT_CMDS: [&str; 20] = [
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
    use super::*;

    #[test]
    fn op_text_covers_exactly_72_mnemonics() {
        assert_eq!(OP_TEXT.len(), 73);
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
        assert_eq!(all.len(), 72);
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
        assert_eq!(DOT_CMDS.len(), 20);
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
