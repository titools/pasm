//! The output-artifact writers — the port of `pasm.c` 469–739 and its
//! `ListFile` / `PrintLine` helpers (1299–1411).
//!
//! The gate is the caller's: with errors or zero words nothing but the
//! already-streamed `.lst` is written (`pasm.c` 463–464). Everything here is
//! deterministic: same summary and options give the same bytes.

#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use crate::assemble::{CodeEntry, RunSummary};

/// `DBGFILE_FILEID_VER3` (`pasmdbg.h` 70).
const DBGFILE_FILEID_VER3: u32 = 0x1015_0003;
/// `DBGFILE_HEADER` size (`pasmdbg.h` 68–78).
const DBGFILE_HEADER_LEN: u32 = 36;
/// `DBGFILE_LABEL` size.
const DBGFILE_LABEL_LEN: u32 = 68;
/// `DBGFILE_FILE` size.
const DBGFILE_FILE_LEN: u32 = 64;
/// The fixed NUL-padded name fields of the `.dbg` records.
const DBGFILE_NAMELEN: usize = 64;
/// `PROCESSOR_NAME_STRING` (`pasm.c` 105).
const PROCESSOR_NAME: &str = "PRU";
/// The default C/FreeBasic symbol: `PROCESSOR_NAME_STRING` + `"code"`.
const DEFAULT_SYMBOL: &str = "PRUcode";

/// Which post-pass artifacts to write and how — the driver's `Options` bits
/// that reach the writers.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per pasm option bit; splitting it would obscure the mapping"
)]
#[derive(Debug, Clone)]
pub struct ArtifactRequest {
    /// The output base as given (`OutFileBase`) or derived from the input's
    /// basename — every suffix is appended to it.
    pub out_base: PathBuf,
    /// `-b`: `<base>.bin`.
    pub binary: bool,
    /// `-B`: `<base>.bib`.
    pub binary_big: bool,
    /// `-c`: `<base>_bin.h`.
    pub c_array: bool,
    /// `-f`: `<base>.bi`.
    pub fb_array: bool,
    /// `-m`: `<base>.img`.
    pub image: bool,
    /// `-d`: `<base>.dbg`.
    pub debug: bool,
    /// `-L`: `<base>.txt`.
    pub source_listing: bool,
    /// `-e`: `<base>.elf`, the ELF relocatable object (`elf-output`).
    pub elf: bool,
    /// `-E`: only the `.dbg` header flag, not the file byte order.
    pub big_endian: bool,
    /// `-Cname`: the C/FreeBasic symbol; `PRUcode` when absent.
    pub symbol: Option<String>,
}

impl ArtifactRequest {
    /// A request with every writer off — the CLI fills in the flags.
    #[must_use]
    pub fn new(out_base: PathBuf) -> Self {
        Self {
            out_base,
            binary: false,
            binary_big: false,
            c_array: false,
            fb_array: false,
            image: false,
            debug: false,
            source_listing: false,
            elf: false,
            big_endian: false,
            symbol: None,
        }
    }

    /// What `-C` selects: the exact symbol, else the default.
    #[must_use]
    pub fn c_symbol(&self) -> &str {
        self.symbol.as_deref().unwrap_or(DEFAULT_SYMBOL)
    }
}

/// One writer's outcome: the path it tried and the failure, if any. The
/// driver reports `Unable to open output file: <path>` and keeps going.
#[derive(Debug)]
pub struct ArtifactOutcome {
    /// The artifact path.
    pub path: PathBuf,
    /// The I/O failure, already carrying the path context.
    pub error: Option<io::Error>,
}

/// Appends `suffix` to the base, like `strcat` — never replaces an extension.
#[must_use]
pub fn artifact_path(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// The pre-zeroed image entry at `index` — `ProgramImage[index]` before any
/// write, and for every index past the vector's end.
fn entry_at(summary: &RunSummary, index: usize) -> CodeEntry {
    summary.image.get(index).copied().unwrap_or_default()
}

/// `CodeOffset` as the loops here use it.
fn word_count(summary: &RunSummary) -> usize {
    (summary.code_offset).max(0) as usize
}

/// The word at `index`, zero for an unwritten slot.
fn word_at(summary: &RunSummary, index: usize) -> u32 {
    entry_at(summary, index).word
}

/// Runs the six post-pass writers in the oracle's order: `_bin.h`, `.bi`,
/// `.img`, `.dbg`, `.txt`, `.bin`, `.bib` (`pasm.c` 469–739).
///
/// The `.lst` is not here: it is opened before the passes and written from
/// [`RunSummary::listing`] by the driver.
#[must_use]
pub fn write_artifacts(summary: &RunSummary, request: &ArtifactRequest) -> Vec<ArtifactOutcome> {
    let mut outcomes = Vec::new();
    if request.c_array {
        outcomes.push(write_one(
            artifact_path(&request.out_base, "_bin.h"),
            |path| write_c_array(summary, path, request.c_symbol()),
        ));
    }
    if request.fb_array {
        outcomes.push(write_one(artifact_path(&request.out_base, ".bi"), |path| {
            write_fb_array(summary, path, request.c_symbol())
        }));
    }
    if request.image {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".img"),
            |path| write_image(summary, path),
        ));
    }
    if request.debug {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".dbg"),
            |path| {
                let endianness = if request.big_endian {
                    crate::expr::Endianness::Big
                } else {
                    crate::expr::Endianness::Little
                };
                write_debug(summary, path, endianness)
            },
        ));
    }
    if request.source_listing {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".txt"),
            |path| write_source_listing(summary, path),
        ));
    }
    if request.binary {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".bin"),
            |path| write_binary(summary, path, BinaryOrder::Little),
        ));
    }
    if request.binary_big {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".bib"),
            |path| write_binary(summary, path, BinaryOrder::Big),
        ));
    }
    if request.elf {
        outcomes.push(write_one(
            artifact_path(&request.out_base, ".elf"),
            |path| crate::elf::write_elf(summary, path),
        ));
    }
    outcomes
}

/// Runs one writer, keeping the path on failure.
fn write_one(path: PathBuf, write: impl FnOnce(&Path) -> io::Result<()>) -> ArtifactOutcome {
    let error = write(&path).err();
    ArtifactOutcome { path, error }
}

/// The raw `.lst` bytes: exactly the lines the engine collected in pass 2.
#[must_use]
pub fn listing_bytes(summary: &RunSummary) -> Vec<u8> {
    summary.listing.concat()
}

/// The two `.bin` layouts: the little-endian `.bin` and the big-endian
/// `.bib`.
#[expect(
    clippy::exhaustive_enums,
    reason = "the two layouts are fixed by the oracle and must stay closed"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOrder {
    /// `-b`: least significant byte first.
    Little,
    /// `-B`: most significant byte first.
    Big,
}

/// `<base>.bin` or `<base>.bib`: four bytes per word, no header (`pasm.c`
/// 686–739).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_binary(summary: &RunSummary, path: &Path, order: BinaryOrder) -> io::Result<()> {
    let mut out = open_sink(path)?;
    for index in 0..word_count(summary) {
        let word = word_at(summary, index);
        let bytes = match order {
            BinaryOrder::Little => word.to_le_bytes(),
            BinaryOrder::Big => word.to_be_bytes(),
        };
        out.write_all(&bytes)?;
    }
    out.flush()
}

/// `<base>.img`: one lowercase `%08x` word per line, no header
/// (`pasm.c` 519–533).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_image(summary: &RunSummary, path: &Path) -> io::Result<()> {
    let mut out = open_sink(path)?;
    for index in 0..word_count(summary) {
        writeln!(out, "{:08x}", word_at(summary, index))?;
    }
    out.flush()
}

/// `<base>_bin.h`: the C array with the three comment lines (`pasm.c`
/// 469–493).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_c_array(summary: &RunSummary, path: &Path, symbol: &str) -> io::Result<()> {
    let count = word_count(summary);
    if count == 0 {
        return Ok(());
    }
    let mut out = open_sink(path)?;
    out.write_all(b"\n\n")?;
    writeln!(
        out,
        "/* This file contains the {PROCESSOR_NAME} instructions in a C array which are to  */"
    )?;
    writeln!(
        out,
        "/* be downloaded from the host CPU to the {PROCESSOR_NAME} instruction memory.     */"
    )?;
    writeln!(
        out,
        "/* This file is generated by the {PROCESSOR_NAME} assembler.                       */"
    )?;
    out.write_all(b"\n")?;
    writeln!(out, "const unsigned int {symbol}[] =  {{")?;
    for index in 0..count - 1 {
        writeln!(out, "     0x{:08x},", word_at(summary, index))?;
    }
    writeln!(out, "     0x{:08x} }};\n", word_at(summary, count - 1))?;
    out.flush()
}

/// `<base>.bi`: the `FreeBasic` array (`pasm.c` 494–518).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_fb_array(summary: &RunSummary, path: &Path, symbol: &str) -> io::Result<()> {
    let count = word_count(summary);
    if count == 0 {
        return Ok(());
    }
    let mut out = open_sink(path)?;
    out.write_all(b"\n\n")?;
    writeln!(
        out,
        "' This file contains the {PROCESSOR_NAME} instructions in a FB array which are  "
    )?;
    writeln!(
        out,
        "' to be downloaded from the host CPU to the {PROCESSOR_NAME} instruction memory."
    )?;
    writeln!(
        out,
        "' This file is generated by the {PROCESSOR_NAME} assembler.                     "
    )?;
    out.write_all(b"\n")?;
    writeln!(out, "STATIC SHARED AS UINTEGER {symbol}(...) = {{ _")?;
    for index in 0..count - 1 {
        writeln!(out, "  &H{:08x}, _", word_at(summary, index))?;
    }
    writeln!(out, "  &H{:08x} }}\n", word_at(summary, count - 1))?;
    out.flush()
}

/// `<base>.dbg`: the pView debug file (`pasm.c` 534–650).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_debug(
    summary: &RunSummary,
    path: &Path,
    endianness: crate::expr::Endianness,
) -> io::Result<()> {
    let label_count = summary.labels.len() as u32;
    let file_count = summary.sources.len() as u32;
    let code_count = summary.code_offset as u32;
    let label_offset = DBGFILE_HEADER_LEN;
    let file_offset = label_offset + DBGFILE_LABEL_LEN * label_count;
    let code_offset = file_offset + DBGFILE_FILE_LEN * file_count;

    let mut out = open_sink(path)?;
    push_u32(&mut out, DBGFILE_FILEID_VER3)?;
    push_u32(&mut out, label_count)?;
    push_u32(&mut out, label_offset)?;
    push_u32(&mut out, file_count)?;
    push_u32(&mut out, file_offset)?;
    push_u32(&mut out, code_count)?;
    push_u32(&mut out, code_offset)?;
    push_u32(&mut out, summary.entry_point as u32)?;
    push_u32(
        &mut out,
        (endianness == crate::expr::Endianness::Big) as u32,
    )?;

    // `LabelCreate` prepends; the writer walks the list, i.e. reverse creation.
    for label in summary.labels.iter().rev() {
        push_u32(&mut out, label.offset as u32)?;
        push_name(&mut out, &label.name)?;
    }
    for file in &summary.sources {
        push_name(&mut out, &debug_file_name(file))?;
    }
    for index in 0..word_count(summary) {
        let entry = entry_at(summary, index);
        out.write_all(&[entry.flags, 0])?;
        out.write_all(&(entry.file as u16).to_le_bytes())?;
        push_u32(&mut out, entry.line)?;
        push_u32(&mut out, entry.addr)?;
        push_u32(&mut out, entry.word)?;
    }
    out.flush()
}

/// The `.dbg` file-name rule (`pasm.c` 615–624): the basename alone when the
/// base directory is `"."`/`"./."` or the joined name would not fit the
/// 64-byte field.
fn debug_file_name(file: &crate::include::SourceFile) -> String {
    if file.base_dir == "."
        || file.base_dir == "./."
        || file.basename.len() + file.base_dir.len() >= DBGFILE_NAMELEN
    {
        file.basename.clone()
    } else {
        format!("{}/{}", file.base_dir, file.basename)
    }
}

/// Writes a fixed 64-byte name field: the first 64 bytes, NUL-padded.
fn push_name(out: &mut impl io::Write, name: &str) -> io::Result<()> {
    let bytes = name.as_bytes();
    let take = bytes.len().min(DBGFILE_NAMELEN);
    out.write_all(&bytes[..take])?;
    for _ in take..DBGFILE_NAMELEN {
        out.write_all(&[0])?;
    }
    Ok(())
}

/// Appends one little-endian `u32`.
fn push_u32(out: &mut impl io::Write, value: u32) -> io::Result<()> {
    out.write_all(&value.to_le_bytes())
}

/// Opens the streaming sink for one artifact.
pub(crate) fn open_sink(path: &Path) -> io::Result<BufWriter<File>> {
    Ok(BufWriter::new(File::create(path)?))
}

/// `<base>.txt`: the annotated source listing (`pasm.c` 651–685, 1299–1411).
///
/// Re-reads every registered source file at write time, exactly like the
/// oracle; a file that is gone prints its `(File Not Found …)` line instead.
///
/// # Errors
/// The output file cannot be created or written.
pub fn write_source_listing(summary: &RunSummary, path: &Path) -> io::Result<()> {
    let mut out = open_sink(path)?;
    for (index, file) in summary.sources.iter().enumerate() {
        write!(out, "Source File {} : '{}' ", index + 1, file.basename)?;
        let full_path = format!("{}/{}", file.base_dir, file.basename);
        match File::open(&full_path) {
            Ok(source) => {
                list_source(&mut out, summary, index, &mut BufReader::new(source))?;
                out.write_all(b"\n\n")?;
            }
            Err(_) => {
                write!(out, "(File Not Found '{full_path}')\n\n")?;
            }
        }
    }
    out.flush()
}

/// `ListFile` (`pasm.c` 1345–1411) for one file.
fn list_source(
    out: &mut impl io::Write,
    summary: &RunSummary,
    file_index: usize,
    source: &mut impl io::BufRead,
) -> io::Result<()> {
    let count = (0..word_count(summary))
        .filter(|&addr| {
            let entry = entry_at(summary, addr);
            entry.addr == addr as u32 && entry.file == file_index as u32
        })
        .count();
    let mut cursor = SourceCursor { source, line: 1 };
    if count == 0 {
        out.write_all(b"(No Output Generated)\n\n")?;
        loop {
            write!(out, "{:5} :                   : ", cursor.line)?;
            if !cursor.print_line(out)? {
                return Ok(());
            }
        }
    }
    write!(out, "({count} Instructions Generated)\n\n")?;
    loop {
        let mut output = false;
        let cline = cursor.line;
        for addr in 0..word_count(summary) {
            let entry = entry_at(summary, addr);
            if entry.addr != addr as u32 {
                continue;
            }
            if entry.file != file_index as u32 || entry.line < cline {
                continue;
            }
            if entry.line == cline {
                if output {
                    writeln!(out, "      : 0x{:04x} 0x{:08x} : ", addr, entry.word)?;
                } else {
                    write!(
                        out,
                        "{:5} : 0x{:04x} 0x{:08x} : ",
                        entry.line, addr, entry.word
                    )?;
                    if !cursor.print_line(out)? {
                        return Ok(());
                    }
                    output = true;
                }
            }
        }
        if !output {
            write!(out, "{:5} :                   : ", cursor.line)?;
            if !cursor.print_line(out)? {
                return Ok(());
            }
        }
    }
}

/// `PrintLine` (`pasm.c` 1299–1321): copies bytes until LF, dropping CR,
/// counting lines.
struct SourceCursor<'a, S: io::BufRead> {
    source: &'a mut S,
    line: u32,
}

impl<S: io::BufRead> SourceCursor<'_, S> {
    /// Prints the next source line; false at EOF. An I/O error surfaces so the
    /// caller can report it instead of looping forever.
    fn print_line(&mut self, out: &mut impl io::Write) -> io::Result<bool> {
        loop {
            let buf = self.source.fill_buf()?;
            if buf.is_empty() {
                return Ok(false);
            }
            let byte = buf[0];
            self.source.consume(1);
            if byte == 0x0d {
                continue;
            }
            if byte == 0x0a {
                self.line += 1;
                out.write_all(b"\n")?;
                return Ok(true);
            }
            out.write_all(&[byte])?;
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
    use crate::assemble::{Assembler, EngineConfig};
    use std::fs;
    use std::sync::Mutex;

    /// The writers embed paths relative to the process cwd (`SourceBaseDir`),
    /// exactly like the oracle, so the recorded-entry test must run from the
    /// entry's directory. Unit tests do not otherwise depend on the cwd.
    static CWD: Mutex<()> = Mutex::new(());

    fn corpus_entry(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/corpus")
            .join(name)
    }

    #[test]
    fn recorded_all_flags_entry_matches() {
        let entry = corpus_entry("syn_art_all_flags");
        let _guard = CWD.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::copy(entry.join("m.p"), dir.path().join("m.p")).unwrap();
        fs::copy(entry.join("inc.hp"), dir.path().join("inc.hp")).unwrap();
        let source = fs::read(dir.path().join("m.p")).unwrap();

        let previous = std::env::current_dir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        let config = EngineConfig {
            core: 3,
            listing: true,
            ..EngineConfig::default()
        };
        let summary = Assembler::new(config).run("m.p", &source);
        let request = ArtifactRequest {
            binary: true,
            binary_big: true,
            c_array: true,
            fb_array: true,
            image: true,
            debug: true,
            source_listing: true,
            ..ArtifactRequest::new(dir.path().join("out"))
        };
        let outcomes = write_artifacts(&summary, &request);
        fs::write(dir.path().join("out.lst"), listing_bytes(&summary)).unwrap();
        std::env::set_current_dir(previous).unwrap();

        for outcome in &outcomes {
            assert!(
                outcome.error.is_none(),
                "{}: {:?}",
                outcome.path.display(),
                outcome.error
            );
        }
        for name in [
            "out_bin.h",
            "out.bi",
            "out.img",
            "out.dbg",
            "out.txt",
            "out.bin",
            "out.bib",
            "out.lst",
        ] {
            let expected = fs::read(entry.join("expected/files").join(name)).unwrap();
            let actual = fs::read(dir.path().join(name)).unwrap();
            assert_eq!(actual, expected, "{name} differs from the recorded bytes");
        }
    }

    #[test]
    fn artifact_path_appends_the_suffix() {
        assert_eq!(
            artifact_path(Path::new("out"), "_bin.h"),
            PathBuf::from("out_bin.h")
        );
        assert_eq!(
            artifact_path(Path::new("a.b"), ".bin"),
            PathBuf::from("a.b.bin")
        );
    }

    #[test]
    fn source_cursor_drops_cr_and_counts_lines() {
        let mut source = io::BufReader::new(&b"a\r\nb"[..]);
        let mut cursor = SourceCursor {
            source: &mut source,
            line: 1,
        };
        let mut out = Vec::new();
        assert!(cursor.print_line(&mut out).unwrap());
        assert_eq!(out, b"a\n");
        assert_eq!(cursor.line, 2);
        assert!(!cursor.print_line(&mut out).unwrap());
        assert_eq!(out, b"a\nb");
    }
}
