//! The ELF relocatable-object writer — `<base>.elf` behind `-e`
//! (`elf-output` change).
//!
//! A fixed 64-bit little-endian `ET_REL` object with `EM_TI_PRU` (144, the
//! BFD/LLVM machine number): `.text` holds the image, `.symtab` carries every
//! label as a LOCAL `NOTYPE` symbol plus a GLOBAL `__start` at the entry
//! point, and `.strtab`/`.shstrtab` close the file. No relocations: pasm
//! resolves every reference internally.

#![forbid(unsafe_code)]
use std::fs::File;
use std::io::{self, BufWriter, Write as _};
use std::path::Path;

use crate::artifacts::open_sink;
use crate::assemble::{Label, RunSummary};

/// `EM_TI_PRU`: the TI Programmable Realtime Unit machine number in the BFD
/// and LLVM registries (binutils `elf/common.h`; 164 is Hexagon).
const EM_TI_PRU: u16 = 144;
/// `ET_REL`: a relocatable object.
const ET_REL: u16 = 1;
/// `ELFCLASS64`: the 64-bit object format.
const ELFCLASS64: u8 = 2;
/// `ELFDATA2LSB`: little-endian.
const ELFDATA2LSB: u8 = 1;
/// The size of the 64-bit ELF header.
const EH_SIZE: u64 = 64;
/// The size of one 64-bit section header.
const SHENT_SIZE: u64 = 64;
/// The size of one 64-bit symbol table entry.
const SYMENT_SIZE: u64 = 24;
/// Section types: `SHT_PROGBITS`, `SHT_SYMTAB`, `SHT_STRTAB`.
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
/// Section flags: `SHF_ALLOC | SHF_EXECINSTR` (executable code).
const SHF_ALLOC_EXEC: u64 = 0x6;
/// Symbol binding and type: `STB_LOCAL << 4` and `STB_GLOBAL << 4`, both with
/// `STT_NOTYPE`.
const STB_LOCAL_NOTYPE: u8 = 0x00;
const STB_GLOBAL_NOTYPE: u8 = 0x10;
/// `STT_SECTION`: the section symbol's type.
const STT_SECTION: u8 = 0x3;
/// The generic GNU ld default entry symbol.
const ENTRY_SYMBOL: &str = "__start";

/// Writes `<path>` as an ELF relocatable object over `summary`'s image.
///
/// # Errors
/// The file cannot be created or written.
pub fn write_elf(summary: &RunSummary, path: &Path) -> io::Result<()> {
    let text_size = word_count(summary) as u64 * 4;

    // `.strtab`: NUL, one entry per label, then the entry symbol.
    let mut strtab: Vec<u8> = vec![0];
    let mut label_name_offsets = Vec::with_capacity(summary.labels.len());
    for label in &summary.labels {
        label_name_offsets.push(strtab.len() as u32);
        strtab.extend_from_slice(label.name.as_bytes());
        strtab.push(0);
    }
    let start_name_offset = strtab.len() as u32;
    strtab.extend_from_slice(ENTRY_SYMBOL.as_bytes());
    strtab.push(0);

    // The labels declared `.global`/`.def` move into the global block, in
    // their label order; the rest stay local.
    let is_global = |name: &str| summary.declared_global.iter().any(|d| d == name);
    let global_labels: Vec<&Label> = summary
        .labels
        .iter()
        .filter(|l| is_global(&l.name))
        .collect();
    let local_labels: Vec<&Label> = summary
        .labels
        .iter()
        .filter(|l| !is_global(&l.name))
        .collect();

    // `.shstrtab`: the section names.
    let mut shstrtab: Vec<u8> = vec![0];
    let text_name = append_sh_name(&mut shstrtab, ".text");
    let symtab_name = append_sh_name(&mut shstrtab, ".symtab");
    let strtab_name = append_sh_name(&mut shstrtab, ".strtab");
    let shstrtab_name = append_sh_name(&mut shstrtab, ".shstrtab");

    // Layout: header, .text, (pad 8), .symtab, .strtab, .shstrtab, headers.
    let symtab_entries = 2 + summary.labels.len() as u64 + 1;
    let symtab_size = symtab_entries * SYMENT_SIZE;
    let text_offset = EH_SIZE;
    let symtab_offset = align8(text_offset + text_size);
    let strtab_offset = symtab_offset + symtab_size;
    let shstrtab_offset = strtab_offset + strtab.len() as u64;
    let sh_offset = align8(shstrtab_offset + shstrtab.len() as u64);
    let shnum = 5u16;
    // null + section + local labels = the first global slot.
    let first_global = 2 + local_labels.len() as u32;
    let entry = summary.entry_point.max(0) as u64;

    // The strtab offset of each label's name, by name lookup for the
    // re-ordered symbol blocks.
    let name_offset_of = |name: &str| -> u32 {
        for (label, offset) in summary.labels.iter().zip(&label_name_offsets) {
            if label.name == name {
                return *offset;
            }
        }
        0
    };

    let mut out = open_sink(path)?;

    // ELF header (64 bytes).
    let ident: [u8; 16] = [
        0x7f,
        b'E',
        b'L',
        b'F',
        ELFCLASS64,
        ELFDATA2LSB,
        1,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    out.write_all(&ident)?;
    out.write_all(&ET_REL.to_le_bytes())?;
    out.write_all(&EM_TI_PRU.to_le_bytes())?;
    out.write_all(&1u32.to_le_bytes())?; // e_version
    out.write_all(&entry.to_le_bytes())?; // e_entry
    out.write_all(&0u64.to_le_bytes())?; // e_phoff
    out.write_all(&sh_offset.to_le_bytes())?;
    out.write_all(&0u32.to_le_bytes())?; // e_flags
    out.write_all(&(EH_SIZE as u16).to_le_bytes())?;
    out.write_all(&0u16.to_le_bytes())?; // e_phentsize
    out.write_all(&0u16.to_le_bytes())?; // e_phnum
    out.write_all(&(SHENT_SIZE as u16).to_le_bytes())?;
    out.write_all(&shnum.to_le_bytes())?;
    out.write_all(&4u16.to_le_bytes())?; // e_shstrndx

    // .text: the image, one little-endian word per address, then pad to the
    // aligned symtab: the write is sequential, so the cursor and
    // `symtab_offset` must agree.
    for index in 0..word_count(summary) {
        out.write_all(&word_at(summary, index).to_le_bytes())?;
    }
    let text_cursor = text_offset + text_size;
    for _ in 0..(symtab_offset - text_cursor) {
        out.write_all(&[0u8])?;
    }

    // .symtab: null, section, local labels, global labels, __start.
    write_sym(&mut out, 0, 0, 0, 0, 0, 0)?;
    write_sym(
        &mut out,
        0,
        STB_LOCAL_NOTYPE | (STT_SECTION << 4),
        0,
        1,
        0,
        0,
    )?;
    for label in &local_labels {
        write_sym(
            &mut out,
            name_offset_of(&label.name),
            STB_LOCAL_NOTYPE,
            0,
            1,
            label.offset.max(0) as u64,
            0,
        )?;
    }
    for label in &global_labels {
        write_sym(
            &mut out,
            name_offset_of(&label.name),
            STB_GLOBAL_NOTYPE,
            0,
            1,
            label.offset.max(0) as u64,
            0,
        )?;
    }
    write_sym(
        &mut out,
        start_name_offset,
        STB_GLOBAL_NOTYPE,
        0,
        1,
        entry,
        0,
    )?;

    // .strtab, .shstrtab, then pad to the aligned section headers: the
    // write is sequential, so the cursor and the header's `e_shoff` must
    // agree.
    out.write_all(&strtab)?;
    out.write_all(&shstrtab)?;
    let cursor = shstrtab_offset + shstrtab.len() as u64;
    let pad = (sh_offset - cursor) as usize;
    for _ in 0..pad {
        out.write_all(&[0u8])?;
    }

    // Section headers.
    write_shdr(&mut out, &Shdr::default())?;
    write_shdr(
        &mut out,
        &Shdr {
            name: text_name,
            sh_type: SHT_PROGBITS,
            flags: SHF_ALLOC_EXEC,
            addr: 0,
            offset: text_offset,
            size: text_size,
            link: 0,
            info: 0,
            addralign: 4,
            entsize: 0,
        },
    )?;
    write_shdr(
        &mut out,
        &Shdr {
            name: symtab_name,
            sh_type: SHT_SYMTAB,
            flags: 0,
            addr: 0,
            offset: symtab_offset,
            size: symtab_size,
            link: 3,
            info: first_global,
            addralign: 8,
            entsize: SYMENT_SIZE,
        },
    )?;
    write_shdr(
        &mut out,
        &Shdr {
            name: strtab_name,
            sh_type: SHT_STRTAB,
            flags: 0,
            addr: 0,
            offset: strtab_offset,
            size: strtab.len() as u64,
            link: 0,
            info: 0,
            addralign: 1,
            entsize: 0,
        },
    )?;
    write_shdr(
        &mut out,
        &Shdr {
            name: shstrtab_name,
            sh_type: SHT_STRTAB,
            flags: 0,
            addr: 0,
            offset: shstrtab_offset,
            size: shstrtab.len() as u64,
            link: 0,
            info: 0,
            addralign: 1,
            entsize: 0,
        },
    )?;
    out.flush()
}

/// The word count of the image, clamped at zero (`code_offset` is an `i32`
/// and −1 means "nothing").
fn word_count(summary: &RunSummary) -> usize {
    summary.code_offset.max(0) as usize
}

/// The word at `index`, zero for an unwritten slot.
fn word_at(summary: &RunSummary, index: usize) -> u32 {
    summary.image.get(index).map_or(0, |entry| entry.word)
}

/// Appends a section name and returns its `.shstrtab` offset.
fn append_sh_name(shstrtab: &mut Vec<u8>, name: &str) -> u32 {
    let offset = shstrtab.len() as u32;
    shstrtab.extend_from_slice(name.as_bytes());
    shstrtab.push(0);
    offset
}

/// Appends one 24-byte symbol.
fn write_sym(
    out: &mut BufWriter<File>,
    name: u32,
    info: u8,
    other: u8,
    shndx: u16,
    value: u64,
    size: u64,
) -> io::Result<()> {
    out.write_all(&name.to_le_bytes())?;
    out.write_all(&[info, other])?;
    out.write_all(&shndx.to_le_bytes())?;
    out.write_all(&value.to_le_bytes())?;
    out.write_all(&size.to_le_bytes())
}

/// Appends one 64-byte section header.
fn write_shdr(out: &mut BufWriter<File>, hdr: &Shdr) -> io::Result<()> {
    out.write_all(&hdr.name.to_le_bytes())?;
    out.write_all(&hdr.sh_type.to_le_bytes())?;
    out.write_all(&hdr.flags.to_le_bytes())?;
    out.write_all(&hdr.addr.to_le_bytes())?;
    out.write_all(&hdr.offset.to_le_bytes())?;
    out.write_all(&hdr.size.to_le_bytes())?;
    out.write_all(&hdr.link.to_le_bytes())?;
    out.write_all(&hdr.info.to_le_bytes())?;
    out.write_all(&hdr.addralign.to_le_bytes())?;
    out.write_all(&hdr.entsize.to_le_bytes())
}

/// One section-header record, field by field.
#[derive(Debug, Default)]
struct Shdr {
    /// Section name offset in `.strtab`.
    name: u32,
    /// Section type.
    sh_type: u32,
    /// Section flags.
    flags: u64,
    /// Virtual address.
    addr: u64,
    /// File offset.
    offset: u64,
    /// Section size.
    size: u64,
    /// Linked section index.
    link: u32,
    /// Section-specific info.
    info: u32,
    /// Required alignment.
    addralign: u64,
    /// Entry size.
    entsize: u64,
}

/// Rounds `v` up to the next multiple of 8.
const fn align8(v: u64) -> u64 {
    (v + 7) & !7
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::assemble::{Assembler, EngineConfig};
    use std::fs;

    /// A two-word program with a label at 0 and the default entry (8).
    fn summary() -> RunSummary {
        Assembler::new(EngineConfig::default())
            .run("m.p", b".origin 0\nstart:\nqba start\n.codeword 5\n")
    }

    /// A program with two labels, one declared `.global`.
    fn summary_with_global() -> RunSummary {
        Assembler::new(EngineConfig::default()).run(
            "m.p",
            b".origin 0\n.global main\nmain:\nnop\nhelper:\nnop\n",
        )
    }

    #[test]
    fn header_pins_the_machine_and_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.elf");
        write_elf(&summary(), &path).unwrap();
        let bytes = fs::read(&path).unwrap();

        assert_eq!(&bytes[..4], b"\x7fELF");
        assert_eq!(bytes[4], ELFCLASS64);
        assert_eq!(bytes[5], ELFDATA2LSB);
        assert_eq!(bytes[6], 1); // e_version in the ident
        let e_type = u16::from_le_bytes([bytes[16], bytes[17]]);
        let e_machine = u16::from_le_bytes([bytes[18], bytes[19]]);
        assert_eq!(e_type, ET_REL);
        assert_eq!(e_machine, EM_TI_PRU);
        assert_eq!(
            u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
            1
        );

        let e_entry = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
        assert_eq!(e_entry, 0); // `.origin 0` set the entry point to 0

        let e_shoff = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
        let e_shentsize = u16::from_le_bytes([bytes[58], bytes[59]]);
        let e_shnum = u16::from_le_bytes([bytes[60], bytes[61]]);
        let e_shstrndx = u16::from_le_bytes([bytes[62], bytes[63]]);
        assert_eq!(e_shentsize, SHENT_SIZE as u16);
        assert_eq!(e_shnum, 5);
        assert_eq!(e_shstrndx, 4);

        // Section header 1 is .text: offset 64, size 8, align 4.
        let sh1 = &bytes[e_shoff as usize + 64..e_shoff as usize + 128];
        let sh_offset = u64::from_le_bytes(sh1[24..32].try_into().unwrap());
        let sh_size = u64::from_le_bytes(sh1[32..40].try_into().unwrap());
        let sh_flags = u64::from_le_bytes(sh1[8..16].try_into().unwrap());
        assert_eq!(sh_offset, EH_SIZE);
        assert_eq!(sh_size, 8);
        assert_eq!(sh_flags, SHF_ALLOC_EXEC);

        // .text holds the words: `qba start` (to 0) then `.codeword 5`.
        assert_eq!(&bytes[64..68], &0x7900_0000u32.to_le_bytes());
        assert_eq!(u32::from_le_bytes(bytes[68..72].try_into().unwrap()), 5);
    }

    #[test]
    fn symbols_bind_labels_and_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.elf");
        write_elf(&summary(), &path).unwrap();
        let bytes = fs::read(&path).unwrap();

        // Walk the section table to find .symtab (index 2) and .strtab (3).
        let e_shoff = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
        let shdr = |i: u16| -> (u64, u64, u32, u32) {
            let at = e_shoff as usize + i as usize * 64;
            let offset = u64::from_le_bytes(bytes[at + 24..at + 32].try_into().unwrap());
            let size = u64::from_le_bytes(bytes[at + 32..at + 40].try_into().unwrap());
            let link = u32::from_le_bytes(bytes[at + 40..at + 44].try_into().unwrap());
            let info = u32::from_le_bytes(bytes[at + 44..at + 48].try_into().unwrap());
            (offset, size, link, info)
        };
        let (symtab_off, _, symtab_link, symtab_info) = shdr(2);
        let (strtab_off, strtab_size, _, _) = shdr(3);
        assert_eq!(symtab_link, 3);
        // null + section + 1 label + __start → first global at index 3.
        assert_eq!(symtab_info, 3);

        let strtab = &bytes[strtab_off as usize..(strtab_off + strtab_size) as usize];
        let sym = |i: u64| -> (u32, u8, u16, u64) {
            let at = symtab_off as usize + i as usize * 24;
            let name = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let info = bytes[at + 4];
            let shndx = u16::from_le_bytes([bytes[at + 6], bytes[at + 7]]);
            let value = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap());
            (name, info, shndx, value)
        };

        // Label `start` = symbol 2: LOCAL NOTYPE, shndx 1, address 0.
        let (name, info, shndx, value) = sym(2);
        assert_eq!(
            &strtab[name as usize
                ..strtab[name as usize..]
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap()
                    + name as usize],
            b"start"
        );
        assert_eq!(info, STB_LOCAL_NOTYPE);
        assert_eq!(shndx, 1);
        assert_eq!(value, 0);

        // `__start` = symbol 3: GLOBAL NOTYPE at the entry (0).
        let (name, info, shndx, value) = sym(3);
        let name_str = &strtab[name as usize
            ..strtab[name as usize..]
                .iter()
                .position(|&b| b == 0)
                .unwrap()
                + name as usize];
        assert_eq!(name_str, b"__start");
        assert_eq!(info, STB_GLOBAL_NOTYPE);
        assert_eq!(shndx, 1);
        assert_eq!(value, 0);
    }

    #[test]
    fn the_object_is_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.elf");
        let b = dir.path().join("b.elf");
        write_elf(&summary(), &a).unwrap();
        write_elf(&summary(), &b).unwrap();
        assert_eq!(fs::read(a).unwrap(), fs::read(b).unwrap());
    }

    /// Walks `.symtab` and returns `(name, info, shndx, value)` per index.
    /// Panics if `.symtab`'s `sh_link` is not the `.strtab` index.
    fn symtab(bytes: &[u8]) -> Vec<(String, u8, u16, u64)> {
        let e_shoff = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
        let shdr = |i: u16| -> (u64, u64, u32, u32) {
            let at = e_shoff as usize + i as usize * 64;
            let offset = u64::from_le_bytes(bytes[at + 24..at + 32].try_into().unwrap());
            let size = u64::from_le_bytes(bytes[at + 32..at + 40].try_into().unwrap());
            let link = u32::from_le_bytes(bytes[at + 40..at + 44].try_into().unwrap());
            let info = u32::from_le_bytes(bytes[at + 44..at + 48].try_into().unwrap());
            (offset, size, link, info)
        };
        let (symtab_off, symtab_size, symtab_link, _) = shdr(2);
        let (strtab_off, strtab_size, _, _) = shdr(3);
        assert_eq!(symtab_link, 3, "symtab links strtab");
        let strtab = &bytes[strtab_off as usize..(strtab_off + strtab_size) as usize];
        let count = symtab_size / 24;
        let mut out = Vec::new();
        for i in 0..count {
            let at = symtab_off as usize + i as usize * 24;
            let name = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let info = bytes[at + 4];
            let shndx = u16::from_le_bytes([bytes[at + 6], bytes[at + 7]]);
            let value = u64::from_le_bytes(bytes[at + 8..at + 16].try_into().unwrap());
            let name_str = &strtab[name as usize
                ..strtab[name as usize..]
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap()
                    + name as usize];
            out.push((
                String::from_utf8_lossy(name_str).into_owned(),
                info,
                shndx,
                value,
            ));
        }
        out
    }

    #[test]
    fn declared_labels_bind_global_and_the_rest_stays_local() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.elf");
        let summary = summary_with_global();
        assert_eq!(summary.declared_global, ["main"]);
        write_elf(&summary, &path).unwrap();
        let bytes = fs::read(&path).unwrap();

        let syms = symtab(&bytes);
        // null + section + helper (local) + main (global) + __start.
        assert_eq!(
            syms,
            vec![
                (String::new(), 0, 0, 0),
                (String::new(), STB_LOCAL_NOTYPE | (STT_SECTION << 4), 1, 0),
                ("helper".to_owned(), STB_LOCAL_NOTYPE, 1, 1),
                ("main".to_owned(), STB_GLOBAL_NOTYPE, 1, 0),
                ("__start".to_owned(), STB_GLOBAL_NOTYPE, 1, 0),
            ]
        );

        // `sh_info` points at the first global: null, section, helper = 3.
        let e_shoff = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
        let at = e_shoff as usize + 2 * 64;
        let info = u32::from_le_bytes(bytes[at + 44..at + 48].try_into().unwrap());
        assert_eq!(info, 3);
    }

    #[test]
    fn declarations_without_labels_have_no_effect() {
        let config = EngineConfig {
            core: 3,
            ..EngineConfig::default()
        };
        let plain = Assembler::new(config.clone()).run("m.p", b".origin 0\nnop\n");
        let declared =
            Assembler::new(config).run("m.p", b".origin 0\n.global nosuch\n.ref external\nnop\n");
        assert!(declared.declared_global.contains(&"nosuch".to_owned()));

        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.elf");
        let b = dir.path().join("b.elf");
        write_elf(&plain, &a).unwrap();
        write_elf(&declared, &b).unwrap();
        let syms = symtab(&fs::read(&b).unwrap());
        assert!(!syms.iter().any(|(name, _, _, _)| name == "nosuch"));
        assert!(!syms.iter().any(|(name, _, _, _)| name == "external"));
        // The undecorated symbol tables are identical.
        assert_eq!(symtab(&fs::read(&a).unwrap()), syms);
        // Unknown names are silent: no diagnostics on the declared run.
        assert_eq!(declared.diags.errors(), 0);
    }

    #[test]
    fn duplicate_declarations_collapse() {
        let summary = Assembler::new(EngineConfig::default()).run(
            "m.p",
            b".origin 0\n.global main\n.def main\n.global main\nmain:\nnop\n",
        );
        assert_eq!(summary.declared_global, ["main"]);
    }

    #[test]
    fn declared_output_stays_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.elf");
        let b = dir.path().join("b.elf");
        write_elf(&summary_with_global(), &a).unwrap();
        write_elf(&summary_with_global(), &b).unwrap();
        assert_eq!(fs::read(a).unwrap(), fs::read(b).unwrap());
    }
}
