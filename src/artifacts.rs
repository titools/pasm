//! The output-artifact writers — the port of `pasm.c` 469–739 and its
//! `ListFile` / `PrintLine` helpers (1299–1411).
//!
//! The gate is the caller's: with errors or zero words nothing but the
//! already-streamed `.lst` is written (`pasm.c` 463–464). Everything here is
//! deterministic: same summary and options give the same bytes.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::fs;
use std::io;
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
    usize::try_from(summary.code_offset).unwrap_or(0)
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
    let mut out = Vec::with_capacity(word_count(summary) * 4);
    for index in 0..word_count(summary) {
        let word = word_at(summary, index);
        let bytes = match order {
            BinaryOrder::Little => word.to_le_bytes(),
            BinaryOrder::Big => word.to_be_bytes(),
        };
        out.extend_from_slice(&bytes);
    }
    fs::write(path, out)
}

/// `<base>.img`: one lowercase `%08x` word per line, no header
/// (`pasm.c` 519–533).
///
/// # Errors
/// The file cannot be created or written.
pub fn write_image(summary: &RunSummary, path: &Path) -> io::Result<()> {
    let mut out = String::with_capacity(word_count(summary) * 9);
    for index in 0..word_count(summary) {
        let _ = writeln!(out, "{:08x}", word_at(summary, index));
    }
    fs::write(path, out)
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
    let mut out = String::new();
    out.push_str("\n\n");
    let _ = writeln!(
        out,
        "/* This file contains the {PROCESSOR_NAME} instructions in a C array which are to  */"
    );
    let _ = writeln!(
        out,
        "/* be downloaded from the host CPU to the {PROCESSOR_NAME} instruction memory.     */"
    );
    let _ = writeln!(
        out,
        "/* This file is generated by the {PROCESSOR_NAME} assembler.                       */"
    );
    out.push('\n');
    let _ = writeln!(out, "const unsigned int {symbol}[] =  {{");
    for index in 0..count - 1 {
        let _ = writeln!(out, "     0x{:08x},", word_at(summary, index));
    }
    let _ = writeln!(out, "     0x{:08x} }};\n", word_at(summary, count - 1));
    fs::write(path, out)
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
    let mut out = String::new();
    out.push_str("\n\n");
    let _ = writeln!(
        out,
        "' This file contains the {PROCESSOR_NAME} instructions in a FB array which are  "
    );
    let _ = writeln!(
        out,
        "' to be downloaded from the host CPU to the {PROCESSOR_NAME} instruction memory."
    );
    let _ = writeln!(
        out,
        "' This file is generated by the {PROCESSOR_NAME} assembler.                     "
    );
    out.push('\n');
    let _ = writeln!(out, "STATIC SHARED AS UINTEGER {symbol}(...) = {{ _");
    for index in 0..count - 1 {
        let _ = writeln!(out, "  &H{:08x}, _", word_at(summary, index));
    }
    let _ = writeln!(out, "  &H{:08x} }}\n", word_at(summary, count - 1));
    fs::write(path, out)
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
    let label_count = u32::try_from(summary.labels.len()).unwrap_or(u32::MAX);
    let file_count = u32::try_from(summary.sources.len()).unwrap_or(u32::MAX);
    let code_count = summary.code_offset.cast_unsigned();
    let label_offset = DBGFILE_HEADER_LEN;
    let file_offset = label_offset + DBGFILE_LABEL_LEN * label_count;
    let code_offset = file_offset + DBGFILE_FILE_LEN * file_count;

    let capacity =
        usize::try_from(code_offset).unwrap_or(0) + 16 * usize::try_from(code_count).unwrap_or(0);
    let mut out = Vec::with_capacity(capacity);
    push_u32(&mut out, DBGFILE_FILEID_VER3);
    push_u32(&mut out, label_count);
    push_u32(&mut out, label_offset);
    push_u32(&mut out, file_count);
    push_u32(&mut out, file_offset);
    push_u32(&mut out, code_count);
    push_u32(&mut out, code_offset);
    push_u32(&mut out, summary.entry_point.cast_unsigned());
    push_u32(
        &mut out,
        u32::from(matches!(endianness, crate::expr::Endianness::Big)),
    );

    // `LabelCreate` prepends; the writer walks the list, i.e. reverse creation.
    for label in summary.labels.iter().rev() {
        push_u32(&mut out, label.offset.cast_unsigned());
        push_name(&mut out, &label.name);
    }
    for file in &summary.sources {
        push_name(&mut out, &debug_file_name(file));
    }
    for index in 0..word_count(summary) {
        let entry = entry_at(summary, index);
        out.push(entry.flags);
        out.push(0);
        out.extend_from_slice(&u16::try_from(entry.file).unwrap_or(u16::MAX).to_le_bytes());
        push_u32(&mut out, entry.line);
        push_u32(&mut out, entry.addr);
        push_u32(&mut out, entry.word);
    }
    fs::write(path, out)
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
fn push_name(out: &mut Vec<u8>, name: &str) {
    let bytes = name.as_bytes();
    let take = bytes.len().min(DBGFILE_NAMELEN);
    out.extend_from_slice(&bytes[..take]);
    out.extend(std::iter::repeat_n(0, DBGFILE_NAMELEN - take));
}

/// Appends one little-endian `u32`.
fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// `<base>.txt`: the annotated source listing (`pasm.c` 651–685, 1299–1411).
///
/// Re-reads every registered source file at write time, exactly like the
/// oracle; a file that is gone prints its `(File Not Found …)` line instead.
///
/// # Errors
/// The output file cannot be created or written.
pub fn write_source_listing(summary: &RunSummary, path: &Path) -> io::Result<()> {
    let mut out = Vec::new();
    for (index, file) in summary.sources.iter().enumerate() {
        out.extend_from_slice(
            format!("Source File {} : '{}' ", index + 1, file.basename).as_bytes(),
        );
        let full_path = format!("{}/{}", file.base_dir, file.basename);
        match fs::read(&full_path) {
            Ok(bytes) => {
                list_source(&mut out, summary, index, &bytes);
                out.extend_from_slice(b"\n\n");
            }
            Err(_) => {
                out.extend_from_slice(format!("(File Not Found '{full_path}')\n\n").as_bytes());
            }
        }
    }
    fs::write(path, out)
}

/// `ListFile` (`pasm.c` 1345–1411) for one file.
fn list_source(out: &mut Vec<u8>, summary: &RunSummary, file_index: usize, bytes: &[u8]) {
    let count = (0..word_count(summary))
        .filter(|&addr| {
            let entry = entry_at(summary, addr);
            usize::try_from(entry.addr).ok() == Some(addr)
                && usize::try_from(entry.file).ok() == Some(file_index)
        })
        .count();
    let mut cursor = SourceCursor {
        bytes,
        pos: 0,
        line: 1,
    };
    if count == 0 {
        out.extend_from_slice(b"(No Output Generated)\n\n");
        loop {
            out.extend_from_slice(format!("{:5} :                   : ", cursor.line).as_bytes());
            if !cursor.print_line(out) {
                return;
            }
        }
    }
    out.extend_from_slice(format!("({count} Instructions Generated)\n\n").as_bytes());
    loop {
        let mut output = false;
        let cline = cursor.line;
        for addr in 0..word_count(summary) {
            let entry = entry_at(summary, addr);
            if usize::try_from(entry.addr).ok() != Some(addr) {
                continue;
            }
            if usize::try_from(entry.file).ok() != Some(file_index) || entry.line < cline {
                continue;
            }
            if entry.line == cline {
                if output {
                    out.extend_from_slice(
                        format!("      : 0x{:04x} 0x{:08x} : \n", addr, entry.word).as_bytes(),
                    );
                } else {
                    out.extend_from_slice(
                        format!("{:5} : 0x{:04x} 0x{:08x} : ", entry.line, addr, entry.word)
                            .as_bytes(),
                    );
                    if !cursor.print_line(out) {
                        return;
                    }
                    output = true;
                }
            }
        }
        if !output {
            out.extend_from_slice(format!("{:5} :                   : ", cursor.line).as_bytes());
            if !cursor.print_line(out) {
                return;
            }
        }
    }
}

/// `PrintLine` (`pasm.c` 1299–1321): copies bytes until LF, dropping CR,
/// counting lines.
struct SourceCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    line: u32,
}

impl SourceCursor<'_> {
    /// Prints the next source line; false at EOF.
    fn print_line(&mut self, out: &mut Vec<u8>) -> bool {
        loop {
            let Some(&byte) = self.bytes.get(self.pos) else {
                return false;
            };
            self.pos += 1;
            if byte == 0x0d {
                continue;
            }
            if byte == 0x0a {
                self.line += 1;
                out.push(b'\n');
                return true;
            }
            out.push(byte);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assemble::{Assembler, EngineConfig};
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
        let mut cursor = SourceCursor {
            bytes: b"a\r\nb",
            pos: 0,
            line: 1,
        };
        let mut out = Vec::new();
        assert!(cursor.print_line(&mut out));
        assert_eq!(out, b"a\n");
        assert_eq!(cursor.line, 2);
        assert!(!cursor.print_line(&mut out));
        assert_eq!(out, b"a\nb");
    }
}
