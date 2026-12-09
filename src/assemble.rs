//! The assembler engine: the driver and the line processing. Two full
//! passes over every source, as the language requires: pass 1 creates labels
//! (unknown labels read as 0), pass 2 alone
//! writes the image, enforces branch ranges and stops the file at its first
//! failing line. Counters are cumulative across passes; one `Pass N :`
//! summary is printed by the CLI edge. Labels survive between passes;
//! equates, structs and macros are rebuilt per pass.

#![forbid(unsafe_code)]
use std::collections::BTreeMap;
use std::iter;
use std::mem;
use std::path::Path;

use crate::diag::{Diagnostics, Level, Location};
use crate::diag_code::DiagCode;
use crate::dot::{self, DotEnv, DotRequest, DotResult, DotState};
use crate::encode::{self, OpEnv};
use crate::expr::Endianness;
use crate::include::{self, IncludeDirs, IncludeSpec, ResolveError, SourceFile};
use crate::isa::{self, Field};
use crate::r#macro::{BodyOutcome, Macros};
use crate::preprocess::{Directive, NameChecks, Preprocessor};
use crate::source::{GetLine, RAW_SOURCE_MAX, SourceReader};
use crate::srcline::{self, SRC_FLG_DOTCMD1, SRC_FLG_LABEL};
use crate::structs::{NameFlags, StructAssignNames, Structs};

/// The longest logical line the engine accepts.
const MAX_SOURCE_LINE: usize = 8192;
/// The lazy default code origin when the source never sets one (the
/// warning names it). `i32` rides the −1 unset sentinel.
const DEFAULT_CODE_ORIGIN: i32 = 8;
/// The instruction image bound.
pub const MAX_PROGRAM: usize = 16384;
/// The file registry bound.
const SOURCEFILE_MAX: usize = 64;
/// The open-file cap.
const OPEN_FILES_MAX: usize = 15;
/// The default return register.
pub const DEFAULT_RET_REG_VALUE: u32 = 30;
/// The V0 default-origin filler: `JMP #0x9`.
const V0_LEGACY_WORD: u32 = 0x2100_0900;
/// The open-file count that warns about `#include` recursion.
const OPEN_FILES_WARN: usize = 10;

/// Labels of 64+ bytes are rejected — the "Not reproduced" row for the
/// The `.dbg` name field is `char[64]`: the reference hangs on
/// them with `-d`, and the owner's decision is to reject them always.
const LABEL_STORE_LEN: usize = 64;

/// The record carries file/line info.
pub const CODEGEN_FLG_FILEINFO: u8 = 0x01;
/// The word came from a real instruction, so the
/// pView code map can attribute it.
pub const CODEGEN_FLG_CANMAP: u8 = 0x02;

/// One image word and where it came from — the `CODEGEN` record
///
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeEntry {
    /// The word.
    pub word: u32,
    /// The `FileIndex` of the source that produced it.
    pub file: u32,
    /// The physical line in that file.
    pub line: u32,
    /// `AddrOffset`: the word address the record was written at; zero for a
    /// slot the passes never touched (always zero-initialized).
    pub addr: u32,
    /// `CODEGEN_FLG_*` bits: `FILEINFO` for `GenOp` and the V0 legacy word,
    /// `CANMAP` only for `GenOp`.
    pub flags: u8,
}

impl CodeEntry {
    /// Did `GenOp` produce this word (as opposed to the V0 legacy filler)?
    #[must_use]
    pub const fn canmap(&self) -> bool {
        self.flags & CODEGEN_FLG_CANMAP != 0
    }

    /// Does the record carry file/line information?
    #[must_use]
    pub const fn has_file_info(&self) -> bool {
        self.flags & CODEGEN_FLG_FILEINFO != 0
    }
}

impl Default for CodeEntry {
    /// The pre-zeroed image: no file info, not mappable — the filler
    /// between origins.
    fn default() -> Self {
        Self {
            word: 0,
            file: 0,
            line: 0,
            addr: 0,
            flags: 0,
        }
    }
}

/// A label: name and the offset it names. Created in pass 1, read in pass 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// The name, case-sensitive.
    pub name: String,
    /// `CodeOffset` at creation — the value every later reference reads.
    pub offset: i32,
}

/// One file in the registry: the index is
/// the `FileIndex` the `.dbg` writer prints.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceRecord {
    file: SourceFile,
    in_use: bool,
}

/// Per-file context for the line loop: what `InitSourceFile` set up.
#[derive(Debug, Clone)]
struct FileCtx {
    file_index: u32,
    base_dir: String,
    /// `ccDepthIn`: the conditional depth when the file was opened.
    depth_in: usize,
}

/// The engine's configuration — the flags the driver reads.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// `-V#`: 0 = V0 … 3 = V3.
    pub core: u8,
    /// `-E`.
    pub endianness: Endianness,
    /// `-I` directories, in option order.
    pub include_dirs: IncludeDirs,
    /// `-Dname[=value]` command-line equates, re-created every pass.
    pub defines: Vec<(String, String)>,
    /// `-l`: collect listing lines in pass 2.
    pub listing: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            core: 1,
            endianness: Endianness::Little,
            include_dirs: IncludeDirs::new(),
            defines: Vec::new(),
            listing: false,
        }
    }
}

/// What one `next_line` produced — `GetSourceLine`'s contract (`-1`, `0` and
/// a positive length all map here, with the caller's loop doing the rest).
#[derive(Debug, Clone, PartialEq, Eq)]
enum LineOutcome {
    /// A preprocessed assembly line and where to report it.
    Line(Vec<u8>, Location),
    /// `GetSourceLine` returned −1 or an empty logical line: the file loop
    /// checks the abort condition and reads again.
    Skip,
    /// End of input.
    Eof,
}

/// What one `#include` did; the caller's reaction depends on the pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IncludeOutcome {
    /// The included file was read to EOF.
    Done,
    /// The file could not be resolved or opened (fatal already reported);
    /// `GetSourceLine` returns −1.
    Failed,
    /// The nested `ProcessSourceFile` stopped early — abort or a pass-2
    /// error.
    NestedFailed,
}

/// Which `.if`-family member an expression ride along with: both push or
/// re-test a level through the same evaluator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConditionalKind {
    /// `.if EXPR`.
    If,
    /// `.elseif EXPR`.
    Elseif,
}

/// Is this line one of the clpru conditionals (`clpru-conditional`)? Only a
/// directive that opens the line counts: inside a skipped region these must
/// still dispatch so `.if`/`.endif` stay balanced.
fn is_clpru_conditional(text: &[u8]) -> bool {
    let rest = match text.iter().position(|b| !b.is_ascii_whitespace()) {
        Some(start) => &text[start..],
        None => return false,
    };
    for cmd in [".if", ".elseif", ".else", ".endif"] {
        let Some(head) = rest.get(..cmd.len()) else {
            continue;
        };
        if !head.eq_ignore_ascii_case(cmd.as_bytes()) {
            continue;
        }
        // A word boundary: `.elseif` must not match the `.if` prefix, and
        // `.ifX` must not match `.if`.
        if rest[cmd.len()..]
            .first()
            .is_none_or(|b| b.is_ascii_whitespace() || *b == b',')
        {
            return true;
        }
    }
    false
}

/// The run's outcome, for the CLI edge and the artifact writers.
#[derive(Debug)]
pub struct RunSummary {
    /// Cumulative diagnostics; `rendered_for_pass` gives the streams.
    pub diags: Diagnostics,
    /// The words, indexed by offset; `code_offset` says how many are real.
    pub image: Vec<CodeEntry>,
    /// `CodeOffset` after pass 2 (−1 when pass 2 never ran).
    pub code_offset: i32,
    /// `EntryPoint`.
    pub entry_point: i32,
    /// The number of the last pass that ran (0 when the file never opened).
    pub pass: u8,
    /// The collected listing lines (empty without the option).
    pub listing: Vec<Vec<u8>>,
    /// `CodeOffsetPass1` for the "Offset changed" comparison.
    pub code_offset_pass1: i32,
    /// Every allocated source record, in `FileIndex` order — the `.dbg` and
    /// `-L` writers need the names, including records no longer in use.
    pub sources: Vec<SourceFile>,
    /// Labels in creation order; the `.dbg` writer reverses them, because
    /// the writer prepends to its list.
    pub labels: Vec<Label>,
    /// The names declared with `.global`/`.def` (clpru), deduplicated in
    /// declaration order — the ELF writer binds those labels `STB_GLOBAL`.
    pub declared_global: Vec<String>,
}

/// The assembler — one run over one main source.
#[derive(Debug)]
pub struct Assembler {
    config: EngineConfig,
    pass: u8,
    diags: Diagnostics,
    // Run-wide state:
    image: Vec<CodeEntry>,
    dot: DotState,
    labels: Vec<Label>,
    sources: Vec<SourceRecord>,
    open_files: usize,
    /// The `.global`/`.def` names, deduplicated in declaration order.
    declared_global: Vec<String>,
    // Per-pass state:
    structs: Structs,
    macros: Macros,
    pp: Preprocessor,
    /// The name → offset index over `labels`; lookup without the O(n) scan.
    /// Iteration stays on `labels`, whose creation order the `.dbg` writer
    /// and the summary need.
    label_index: BTreeMap<String, i32>,
    // Output collection:
    listing: Vec<Vec<u8>>,
}

/// The label lookup every `Expression` consults: known labels read their
/// offset, unknown ones fail (the evaluator maps that to 0 in pass 1 and to
/// `Not found` in pass 2).
fn label_lookup(labels: &BTreeMap<String, i32>) -> impl Fn(&str) -> Result<u32, ()> + '_ {
    move |name: &str| labels.get(name).map(|&offset| offset as u32).ok_or(())
}

impl Assembler {
    /// A fresh engine: no image, no labels, no files registered.
    #[must_use]
    pub fn new(config: EngineConfig) -> Self {
        Self {
            config,
            pass: 0,
            diags: Diagnostics::new(),
            image: Vec::new(),
            dot: DotState::default(),
            labels: Vec::new(),
            label_index: BTreeMap::new(),
            sources: Vec::new(),
            open_files: 0,
            declared_global: Vec::new(),
            structs: Structs::new(Endianness::Little, 1),
            macros: Macros::new(),
            pp: Preprocessor::new(),
            listing: Vec::new(),
        }
    }

    /// The engine's `CheckName` probes for a name about to be created.
    fn name_flags(&self, name: &str) -> NameFlags {
        NameFlags {
            is_reserved: !isa::check_token_type(name).is_unreserved(),
            is_label: self.label_index.contains_key(name),
            is_equate: self.pp.has(name),
            is_struct_or_scope: self.structs.check_struct(name),
            is_macro: self.macros.check_macro(name),
        }
    }

    /// Name validation with the full message set, for label creation.
    /// Returns false (reporting) on a collision.
    fn check_name_report(&mut self, name: &str, location: &Location) -> bool {
        fn report_taken(
            diags: &mut Diagnostics,
            pass: u8,
            location: &Location,
            code: DiagCode,
            message: impl Into<String>,
        ) {
            diags.report(code, pass, Level::Error, Some(location.clone()), message);
        }
        let pass = self.pass;
        let flags = self.name_flags(name);
        if flags.is_reserved {
            report_taken(
                &mut self.diags,
                pass,
                location,
                DiagCode::E085,
                format!("Illegal use of reserved word '{name}'"),
            );
            return false;
        }
        if flags.is_label {
            report_taken(
                &mut self.diags,
                pass,
                location,
                DiagCode::E081,
                format!("'{name}' is already a label"),
            );
            return false;
        }
        if flags.is_equate {
            report_taken(
                &mut self.diags,
                pass,
                location,
                DiagCode::E082,
                format!("'{name}' is already an equate"),
            );
            return false;
        }
        if flags.is_struct_or_scope {
            report_taken(
                &mut self.diags,
                pass,
                location,
                DiagCode::E083,
                format!("'{name}' is already a structure or scope"),
            );
            return false;
        }
        if flags.is_macro {
            report_taken(
                &mut self.diags,
                pass,
                location,
                DiagCode::E084,
                format!("'{name}' is already a macro"),
            );
            return false;
        }
        true
    }

    /// Creates a label, pass-1 only, always reported at
    /// the label's line. Labels of 64+ bytes are rejected per the contract.
    fn label_create(&mut self, name: &str, value: i32, location: &Location) -> bool {
        let pass = self.pass;
        if name.len() >= LABEL_STORE_LEN {
            self.diags.report(
                DiagCode::E078,
                pass,
                Level::Error,
                Some(location.clone()),
                "Label too long",
            );
            self.diags
                .annotate_last_label("labels are limited to 63 characters");
            return false;
        }
        if !self.check_name_report(name, location) {
            return false;
        }
        tracing::debug!(name, offset = value, "label");
        self.label_index.insert(name.to_owned(), value);
        self.labels.push(Label {
            name: name.to_owned(),
            offset: value,
        });
        true
    }

    /// Validates the code offset: the lazy default origin of 8
    /// (warned off V0), the V0 legacy `JMP #0x9` word, and the size bound.
    fn validate_offset(&mut self, location: &Location, file_index: u32) -> bool {
        let pass = self.pass;
        if self.dot.code_offset == -1 {
            self.dot.code_offset = DEFAULT_CODE_ORIGIN;
            if self.dot.entry_point < 0 {
                self.dot.entry_point = DEFAULT_CODE_ORIGIN;
            }
            if self.config.core != 0 {
                self.diags.report(
                    DiagCode::W_DEFAULT_ORIGIN,
                    pass,
                    Level::Warning,
                    Some(location.clone()),
                    "Using default code origin of 8",
                );
            } else {
                let opcode = V0_LEGACY_WORD;
                if self.config.listing && pass == 2 {
                    let line = format!(
                        "{}({:5}) : 0x{:04x} = 0x{:08x} :     JMP      #0x9 // Legacy Mode\n",
                        location.file, location.line, self.dot.code_offset, opcode
                    )
                    .into_bytes();
                    self.listing.push(line);
                }
                self.store_word(opcode, location, file_index, CODEGEN_FLG_FILEINFO);
            }
        }
        if self.dot.code_offset as usize >= MAX_PROGRAM {
            self.diags.report(
                DiagCode::E130,
                pass,
                Level::Fatal,
                Some(location.clone()),
                "Max program size exceeded",
            );
            return false;
        }
        true
    }

    /// The `ProgramImage[CodeOffset++] = …` tail of `GenOp`, without the
    /// listing (the callers that list do it themselves).
    fn store_word(&mut self, word: u32, location: &Location, file_index: u32, flags: u8) {
        let offset = self.dot.code_offset as usize;
        while self.image.len() <= offset {
            self.image.push(CodeEntry::default());
        }
        self.image[offset] = CodeEntry {
            word,
            file: file_index,
            line: location.line,
            addr: offset as u32,
            flags,
        };
        self.dot.code_offset += 1;
    }

    /// Stores one generated word: validate, list (pass 2), store.
    fn gen_op_listed(
        &mut self,
        word: u32,
        terms: &[Vec<u8>],
        location: &Location,
        file_index: u32,
    ) {
        if !self.validate_offset(location, file_index) {
            return;
        }
        if self.config.listing && self.pass == 2 {
            let mut line = format!(
                "{}({:5}) : 0x{:04x} = 0x{:08x} :     ",
                location.file, location.line, self.dot.code_offset, word
            )
            .into_bytes();
            if let Some(term) = terms.first() {
                line.extend_from_slice(term);
                line.extend(iter::repeat_n(b' ', 8usize.saturating_sub(term.len())));
                line.push(b' ');
            }
            for (i, term) in terms.iter().enumerate().skip(1) {
                if i > 1 {
                    line.extend_from_slice(b", ");
                }
                line.extend_from_slice(term);
            }
            if word == 0xFFFF_FFFF {
                line.extend_from_slice(b"  // *** ERROR ***");
            }
            line.push(b'\n');
            self.listing.push(line);
        }
        self.store_word(
            word,
            location,
            file_index,
            CODEGEN_FLG_FILEINFO | CODEGEN_FLG_CANMAP,
        );
    }

    /// Reads one logical line: directives
    /// processed, equates expanded. `#include` recurses inline, exactly as
    /// `LoadInclude` runs a nested `ProcessSourceFile`.
    fn next_line(&mut self, reader: &mut SourceReader, ctx: &FileCtx) -> LineOutcome {
        loop {
            match reader.get_text_line(RAW_SOURCE_MAX, self.pass, &mut self.diags) {
                GetLine::Dropped => return LineOutcome::Skip,
                GetLine::Eof => {
                    if self.pp.depth() != ctx.depth_in {
                        let location = Location {
                            file: reader.basename().to_owned(),
                            line: reader.current_line(),
                        };
                        self.diags.report(
                            DiagCode::E136,
                            self.pass,
                            Level::Error,
                            Some(location),
                            "#endif mismatch in file".to_owned(),
                        );
                    }
                    return LineOutcome::Eof;
                }
                GetLine::Line(logical) => {
                    let location = Location {
                        file: reader.basename().to_owned(),
                        line: logical.line,
                    };
                    self.diags
                        .note_source_line(&location.file, location.line, &logical.text);
                    // Process any `#` directive.
                    if logical.text.first() == Some(&b'#') {
                        match self.pp_dispatch(&logical.text, ctx, &location) {
                            PpOutcome::Handled => continue,
                            PpOutcome::Include(spec) => {
                                match self.do_include(&spec, &location) {
                                    IncludeOutcome::Failed => return LineOutcome::Skip,
                                    IncludeOutcome::NestedFailed if self.pass == 2 => {
                                        return LineOutcome::Skip;
                                    }
                                    IncludeOutcome::Done | IncludeOutcome::NestedFailed => {}
                                }
                                continue;
                            }
                        }
                    }
                    // A false conditional swallows plain lines.
                    if self.pp.in_false_block() {
                        continue;
                    }
                    // A false clpru conditional swallows plain lines too, but
                    // its own `.if`/`.elseif`/`.else`/`.endif` still dispatch:
                    // they are plain text to the `#`-preprocessor and must
                    // stay balanced inside a skipped region.
                    if self.pp.in_false_clpru_block() && !is_clpru_conditional(&logical.text) {
                        continue;
                    }
                    // Equate expansion; a failure ends the file silently
                    // (the C's `_RETURN(0)`).
                    match self.pp.parse_source(
                        &logical.text,
                        MAX_SOURCE_LINE,
                        &location,
                        self.pass,
                        &mut self.diags,
                    ) {
                        Some(expanded) => return LineOutcome::Line(expanded, location),
                        None => return LineOutcome::Eof,
                    }
                }
            }
        }
    }

    /// The `#`-directive step of `GetSourceLine`, with the engine's tables
    /// behind the `CheckName` probes.
    fn pp_dispatch(&mut self, line: &[u8], ctx: &FileCtx, location: &Location) -> PpOutcome {
        let labels = &self.label_index;
        let structs = &self.structs;
        let macros = &self.macros;
        let is_label = |name: &str| labels.contains_key(name);
        let is_struct_or_scope = |name: &str| structs.check_struct(name);
        let is_macro = |name: &str| macros.check_macro(name);
        let reserved = |name: &str| !isa::check_token_type(name).is_unreserved();
        let checks = NameChecks {
            reserved: &reserved,
            is_label: &is_label,
            is_struct_or_scope: &is_struct_or_scope,
            is_macro: &is_macro,
        };
        let pass = self.pass;
        match self.pp.dispatch(
            line,
            &ctx.base_dir,
            location,
            pass,
            &mut self.diags,
            &checks,
        ) {
            Directive::Include(spec) => PpOutcome::Include(spec),
            Directive::Handled => PpOutcome::Handled,
        }
    }

    /// Resolves and opens an include, plus the nested
    /// `ProcessSourceFile`: resolve, open, register, recurse, close.
    fn do_include(&mut self, spec: &IncludeSpec, location: &Location) -> IncludeOutcome {
        let pass = self.pass;
        if self.open_files == OPEN_FILES_MAX {
            self.diags.report(
                DiagCode::E132,
                pass,
                Level::Fatal,
                Some(location.clone()),
                "Too many open files",
            );
            return IncludeOutcome::Failed;
        }
        let name = spec.path().to_owned();
        let resolved = match include::resolve_source(&name, spec, &self.config.include_dirs) {
            Ok(resolved) => resolved,
            Err(error) => {
                let (code, message) = match error {
                    ResolveError::NotFound(name) => (
                        DiagCode::E126,
                        format!("Could not find '{name}' in include paths"),
                    ),
                    ResolveError::IncludePathTooLong(name) => (
                        DiagCode::E127,
                        format!("Absolute pathname too long in [include-dirs]/'{name}'"),
                    ),
                    ResolveError::DirnameTooLong(name) => {
                        (DiagCode::E128, format!("Dirname too long in '{name}'"))
                    }
                    ResolveError::BasenameTooLong(name) => (
                        DiagCode::E129,
                        format!("base filename too long in '{name}'"),
                    ),
                };
                self.diags
                    .report(code, pass, Level::Fatal, Some(location.clone()), message);
                self.diags.annotate_last_help(
                    "quoted forms resolve against the including file's directory first, then the `-I` paths",
                );
                return IncludeOutcome::Failed;
            }
        };
        let Ok(reader) =
            SourceReader::from_path(&resolved.basename, Path::new(&resolved.open_path))
        else {
            self.diags.report(
                DiagCode::E125,
                pass,
                Level::Fatal,
                Some(location.clone()),
                format!("Can't open source file '{}'", resolved.open_path),
            );
            self.diags
                .annotate_last_label("the resolved file does not exist on disk");
            return IncludeOutcome::Failed;
        };
        // The file registry: reuse a matching, unused slot so `FileIndex`
        // stays stable across passes. Only the name and directory count —
        // the record's `in_use` is what makes it a candidate.
        let record = SourceRecord {
            file: SourceFile {
                basename: resolved.basename.clone(),
                base_dir: resolved.base_dir.clone(),
            },
            in_use: true,
        };
        let index = if let Some(index) = self.sources.iter().position(|r| {
            !r.in_use
                && r.file.basename == record.file.basename
                && r.file.base_dir == record.file.base_dir
        }) {
            self.sources[index].in_use = true;
            index
        } else {
            if self.sources.len() == SOURCEFILE_MAX {
                self.diags.report(
                    DiagCode::E131,
                    pass,
                    Level::Fatal,
                    Some(location.clone()),
                    "Max source files exceeded",
                );
                return IncludeOutcome::Failed;
            }
            self.sources.push(record);
            self.sources.len() - 1
        };
        self.open_files += 1;
        if self.open_files > OPEN_FILES_WARN {
            self.diags.report(
                DiagCode::E132,
                pass,
                Level::Warning,
                Some(location.clone()),
                format!(
                    "{} open files - possible #include recursion",
                    self.open_files
                ),
            );
        }
        let mut reader = reader;
        let ctx = FileCtx {
            file_index: index as u32,
            base_dir: resolved.base_dir,
            depth_in: self.pp.depth(),
        };
        let completed = self.process_source_file(&mut reader, &ctx);
        self.sources[index].in_use = false;
        self.open_files -= 1;
        if completed {
            IncludeOutcome::Done
        } else {
            IncludeOutcome::NestedFailed
        }
    }

    /// The per-file line loop with the
    /// disaster check; a failing line ends the file in pass 2.
    fn process_source_file(&mut self, reader: &mut SourceReader, ctx: &FileCtx) -> bool {
        loop {
            // Abort on a total disaster — the driver's plain fprintf.
            if self.diags.must_abort() {
                self.diags.report_raw(self.pass, "Aborting...");
                return false;
            }
            match self.next_line(reader, ctx) {
                LineOutcome::Line(text, location) => {
                    if !self.process_source_line(&text, reader, ctx, &location) && self.pass == 2 {
                        return false;
                    }
                }
                LineOutcome::Skip => {}
                LineOutcome::Eof => return true,
            }
        }
    }

    /// One source line: parse, label, the struct-term
    /// rewrite, then the dot-command / macro / opcode dispatch.
    fn process_source_line(
        &mut self,
        src: &[u8],
        reader: &mut SourceReader,
        ctx: &FileCtx,
        location: &Location,
    ) -> bool {
        // The `.proc`/`.ret` replacement re-enters here with the same
        // location, like the C's `goto REPEAT`.
        let mut src = src.to_vec();
        loop {
            self.diags
                .note_source_line(&location.file, location.line, &src);
            let Some(sl) = srcline::parse_source_line(&src, self.pass, location, &mut self.diags)
            else {
                return false;
            };

            // Process the label first.
            if sl.flags & SRC_FLG_LABEL != 0 {
                if !self.validate_offset(location, ctx.file_index) {
                    return false;
                }
                if self.pass == 1 {
                    let name = String::from_utf8_lossy(&sl.label).into_owned();
                    self.label_create(&name, self.dot.code_offset, location);
                }
                if self.config.listing && self.pass == 2 {
                    let mut line = format!(
                        "{}({:5}) : 0x{:04x} = Label      : ",
                        location.file, location.line, self.dot.code_offset
                    )
                    .into_bytes();
                    line.extend_from_slice(&sl.label);
                    line.extend_from_slice(b":\n");
                    self.listing.push(line);
                }
            }

            if sl.terms == 0 {
                return true;
            }
            let mut terms: Vec<Vec<u8>> = sl.term[..sl.terms].to_vec();

            // The struct-term rewrite runs for every term of a non-macro
            // line, including the command word.
            if !self.macros.check_macro(&String::from_utf8_lossy(&terms[0])) {
                for (i, term) in terms.iter_mut().enumerate() {
                    let text = String::from_utf8_lossy(term).into_owned();
                    let rewritten = self.structs.param_process(
                        &text,
                        i as u32,
                        self.pass,
                        location,
                        &mut self.diags,
                    );
                    if let Ok(rewritten) = rewritten {
                        *term = rewritten.into_bytes();
                    } else {
                        let pass = self.pass;
                        self.diags.report(
                            DiagCode::E134,
                            pass,
                            Level::Error,
                            Some(location.clone()),
                            format!("Error in struct parsing parameter {i}"),
                        );
                        return false;
                    }
                }
            }

            // clpru writes `name .set value` with the name in term 0, so the
            // directive does not open the line; dispatch it here, before the
            // opcode path, with term 0 as the equate name.
            if terms.len() >= 3 && terms[1].eq_ignore_ascii_case(b".set") {
                let name = String::from_utf8_lossy(&terms[0]).into_owned();
                let value = terms[2..]
                    .iter()
                    .map(|t| String::from_utf8_lossy(t).into_owned())
                    .collect::<Vec<_>>()
                    .join(", ");
                return self.define_equate(&name, &value, false, location);
            }

            // clpru writes `name .macro params` with the name in term 0; the
            // same-line parameters become a synthetic `.mparam` prelude
            // (`clpru-conditional`). This must run before the macro dispatch:
            // the name in term 0 would expand an existing macro of that name.
            if terms.len() >= 2 && terms[1].eq_ignore_ascii_case(b".macro") {
                let name = String::from_utf8_lossy(&terms[0]).into_owned();
                let params = terms[2..]
                    .iter()
                    .map(|t| String::from_utf8_lossy(t).into_owned())
                    .collect::<Vec<_>>()
                    .join(", ");
                let prelude = (!params.is_empty()).then(|| format!(".mparam {params}"));
                return self.define_macro(&name, prelude.as_deref(), reader, ctx, location);
            }

            // The dot command dispatch. The line's label rides along: the
            // clpru `.set` names its equate from the label slot.
            if sl.flags & SRC_FLG_DOTCMD1 != 0 {
                let line_label = if sl.flags & SRC_FLG_LABEL != 0 {
                    Some(String::from_utf8_lossy(&sl.label).into_owned())
                } else {
                    None
                };
                let result = {
                    let lookup = label_lookup(&self.label_index);
                    let pp = &self.pp;
                    // `.eval`'s self-reference: an equate resolves to its
                    // numeric value; non-numeric or unknown names stay
                    // unknown (pass 1 reads 0, pass 2 reports).
                    let equate_lookup = move |name: &str| -> Result<u32, ()> {
                        let raw = pp.equate_value(name).ok_or(())?;
                        raw.trim().parse::<u32>().map_err(|_| ())
                    };
                    let env = DotEnv {
                        core: self.config.core,
                        pass: self.pass,
                        endianness: self.config.endianness,
                        lookup: &lookup,
                        equate_lookup: &equate_lookup,
                        source_name: location.file.as_str(),
                        base_dir: ctx.base_dir.as_str(),
                        spans: &sl.term_span,
                    };
                    dot::dot_command(
                        &mut self.dot,
                        &env,
                        &terms,
                        line_label.as_deref(),
                        location,
                        &mut self.diags,
                    )
                };
                match result {
                    DotResult::Failed => return false,
                    DotResult::Done => return true,
                    DotResult::Line(replacement) => {
                        src = replacement.into_bytes();
                        continue;
                    }
                    DotResult::Request(request) => {
                        return self.run_dot_request(request, &terms, reader, ctx, location);
                    }
                }
            }

            // The macro dispatch.
            if self.macros.check_macro(&String::from_utf8_lossy(&terms[0])) {
                return self.expand_macro(&terms, reader, ctx, location);
            }

            // The opcode path: parse, and on failure the filler word.
            if let Ok(words) = self.assemble_opcode(&terms, location) {
                for word in words {
                    self.gen_op_listed(word, &terms, location, ctx.file_index);
                }
                return true;
            }
            // Token-granular spans: an `Operand N` failure underlines term N,
            // everything else underlines the command word (`lexer-rework`).
            // The number is the message's second word — `Operand 3 …` or
            // `Operand 3, …`.
            if let Some(last) = self.diags.items().last() {
                let operand = last
                    .message
                    .split_whitespace()
                    .nth(1)
                    .and_then(|word| word.trim_end_matches(',').parse::<usize>().ok());
                let span = operand
                    .and_then(|n| sl.term_span.get(n).copied())
                    .filter(|span| span.1 > span.0)
                    .unwrap_or_else(|| sl.term_span[0]);
                self.diags.annotate_last_span(span);
            }
            self.gen_op_listed(0xFFFF_FFFF, &terms, location, ctx.file_index);
            return false;
        }
    }

    /// The `ProcessOp` call plus the deferred word emission.
    fn assemble_opcode(&mut self, terms: &[Vec<u8>], location: &Location) -> Result<Vec<u32>, ()> {
        let lookup = label_lookup(&self.label_index);
        let env = OpEnv {
            core: self.config.core,
            endianness: self.config.endianness,
            pass: self.pass,
            code_offset: self.dot.code_offset as u32,
            ret_reg_value: self.dot.ret_reg_value,
            ret_reg_field: self.dot.ret_reg_field,
            lookup: &lookup,
        };
        let mut words = Vec::new();
        if encode::process_op(&env, terms, location, &mut self.diags, &mut |word| {
            words.push(word);
        }) {
            Ok(words)
        } else {
            Err(())
        }
    }

    /// The macro-expansion driver: `expansion_start`, the rewritten lines
    /// through this same line processor, and `expansion_end`.
    fn expand_macro(
        &mut self,
        terms: &[Vec<u8>],
        reader: &mut SourceReader,
        ctx: &FileCtx,
        location: &Location,
    ) -> bool {
        let Ok(handle) = self
            .macros
            .expansion_start(terms, self.pass, location, &mut self.diags)
        else {
            return false;
        };
        for cidx in 0..self.macros.expansion_len(handle) {
            let Some(expanded) = self.macros.expansion_line(
                handle,
                cidx,
                terms,
                self.pass,
                location,
                &mut self.diags,
            ) else {
                // D11/D12 already reported; `InUse` was cleared inside.
                return false;
            };
            if !expanded.is_empty() && !self.process_expanded_line(&expanded, reader, ctx, location)
            {
                self.macros.expansion_failed(
                    handle,
                    cidx,
                    &expanded,
                    self.pass,
                    location,
                    &mut self.diags,
                );
                return false;
            }
        }
        self.macros.expansion_end(handle);
        true
    }

    /// One expanded line back through the full line processor — the
    /// the re-entrant line processor. The
    /// reader stays with the invocation site: a `.macro` inside an expansion
    /// reads its body from there too. A false clpru conditional swallows the
    /// expanded lines except the four directives, like `next_line` does for
    /// file lines.
    fn process_expanded_line(
        &mut self,
        line: &str,
        reader: &mut SourceReader,
        ctx: &FileCtx,
        invocation: &Location,
    ) -> bool {
        if self.pp.in_false_clpru_block() && !is_clpru_conditional(line.as_bytes()) {
            return true;
        }
        self.process_source_line(line.as_bytes(), reader, ctx, invocation)
    }

    /// Runs one delegate request from the dot ladder with the engine's own
    /// tables and diagnostics.
    fn run_dot_request(
        &mut self,
        request: DotRequest,
        terms: &[Vec<u8>],
        reader: &mut SourceReader,
        ctx: &FileCtx,
        location: &Location,
    ) -> bool {
        let pass = self.pass;
        match request {
            DotRequest::StructNew { name } => {
                let flags = self.name_flags(&name);
                self.structs
                    .struct_new(&name, flags, pass, location, &mut self.diags)
                    .is_ok()
            }
            DotRequest::StructEnd => self
                .structs
                .struct_end(pass, location, &mut self.diags)
                .is_ok(),
            DotRequest::StructAddElement {
                name,
                size,
                is_reserved,
            } => self
                .structs
                .add_element(&name, size, is_reserved, pass, location, &mut self.diags)
                .is_ok(),
            DotRequest::StructAssign {
                template,
                rs,
                re,
                instance,
            } => {
                let flags = self.name_flags(&instance);
                let names = StructAssignNames {
                    template_name: &template,
                    rs_name: &rs,
                    re_name: &re,
                    def_name: &instance,
                };
                self.structs
                    .assign(names, flags, pass, location, &mut self.diags)
                    .is_ok()
            }
            DotRequest::ScopeEnter { name } => {
                let flags = self.name_flags(&name);
                self.structs
                    .enter(&name, flags, pass, location, &mut self.diags)
                    .is_ok()
            }
            DotRequest::ScopeLeave { name } => self
                .structs
                .leave(&name, pass, location, &mut self.diags)
                .is_ok(),
            DotRequest::ScopeUsing { name } => self
                .structs
                .using(&name, pass, location, &mut self.diags)
                .is_ok(),
            DotRequest::MacroDefine { name } => {
                self.define_macro(&name, None, reader, ctx, location)
            }
            DotRequest::CodeWord { value } => {
                self.gen_op_listed(value, terms, location, ctx.file_index);
                true
            }
            DotRequest::Define {
                name,
                value,
                redefinable,
            } => {
                // `name .set value` / `.asg replacement, name`: the same
                // `#define` path — grammar, `CheckName` duplicates, per-pass
                // re-creation — with the line's location on every diagnostic.
                self.define_equate(&name, &value, redefinable, location)
            }
            DotRequest::DeclareVars { names } => {
                let labels = &self.label_index;
                let structs = &self.structs;
                let macros = &self.macros;
                let is_label = |probe: &str| labels.contains_key(probe);
                let is_struct_or_scope = |probe: &str| structs.check_struct(probe);
                let is_macro = |probe: &str| macros.check_macro(probe);
                let reserved = |probe: &str| !isa::check_token_type(probe).is_unreserved();
                let checks = NameChecks {
                    reserved: &reserved,
                    is_label: &is_label,
                    is_struct_or_scope: &is_struct_or_scope,
                    is_macro: &is_macro,
                };
                self.pp
                    .declare_vars(&names, location, pass, &mut self.diags, &checks);
                true
            }
            DotRequest::DeclareGlobal { names } => {
                for name in names {
                    if !self.declared_global.contains(&name) {
                        self.declared_global.push(name);
                    }
                }
                true
            }
            DotRequest::EmitWords { words } => {
                for word in words {
                    self.gen_op_listed(word, terms, location, ctx.file_index);
                }
                true
            }
            DotRequest::Include { spec } => {
                self.do_include(&spec, location);
                true
            }
            DotRequest::ClpruIf { expr } => {
                self.run_clpru_conditional(&expr, location, ConditionalKind::If);
                true
            }
            DotRequest::ClpruElseif { expr } => {
                self.run_clpru_conditional(&expr, location, ConditionalKind::Elseif);
                true
            }
            DotRequest::ClpruElse => {
                self.pp.clpru_else(location, pass, &mut self.diags);
                true
            }
            DotRequest::ClpruEndif => {
                self.pp.clpru_endif(location, pass, &mut self.diags);
                true
            }
        }
    }

    /// Evaluates one `.if`/`.elseif` expression and drives the preprocessor's
    /// clpru stack with the engine's label lookup.
    fn run_clpru_conditional(&mut self, expr: &str, location: &Location, kind: ConditionalKind) {
        let lookup = label_lookup(&self.label_index);
        let pass = self.pass;
        match kind {
            ConditionalKind::If => self.pp.clpru_if(
                expr,
                location,
                pass,
                &mut self.diags,
                &lookup,
                self.config.endianness,
            ),
            ConditionalKind::Elseif => self.pp.clpru_elseif(
                expr,
                location,
                pass,
                &mut self.diags,
                &lookup,
                self.config.endianness,
            ),
        }
    }

    /// `name .set value` / `.asg replacement, name` through the `#define`
    /// path: grammar, `CheckName` duplicates and per-pass re-creation, with
    /// the line's location on every diagnostic.
    fn define_equate(
        &mut self,
        name: &str,
        value: &str,
        redefinable: bool,
        location: &Location,
    ) -> bool {
        let mut args = name.to_owned().into_bytes();
        args.push(b' ');
        args.extend_from_slice(value.as_bytes());
        let labels = &self.label_index;
        let structs = &self.structs;
        let macros = &self.macros;
        let is_label = |probe: &str| labels.contains_key(probe);
        let is_struct_or_scope = |probe: &str| structs.check_struct(probe);
        let is_macro = |probe: &str| macros.check_macro(probe);
        let reserved = |probe: &str| !isa::check_token_type(probe).is_unreserved();
        let checks = NameChecks {
            reserved: &reserved,
            is_label: &is_label,
            is_struct_or_scope: &is_struct_or_scope,
            is_macro: &is_macro,
        };
        let pass = self.pass;
        self.pp
            .define(&args, location, pass, &mut self.diags, &checks, redefinable)
    }

    /// Opens a macro definition, with the engine's line loop:
    /// `macro_start`, an optional synthetic `.mparam` prelude (the clpru
    /// `name .macro params` orientation), the body through `next_line`,
    /// `Missing .endm` at EOF, `.endm` to finish.
    fn define_macro(
        &mut self,
        name: &str,
        prelude: Option<&str>,
        reader: &mut SourceReader,
        ctx: &FileCtx,
        location: &Location,
    ) -> bool {
        let flags = self.name_flags(name);
        let Ok(handle) = self.macros.macro_start(
            name,
            flags,
            location,
            self.pass,
            self.config.core,
            &mut self.diags,
        ) else {
            return false;
        };
        if let Some(prelude) = prelude {
            match self.macros.macro_body_line(
                handle,
                prelude.as_bytes(),
                location,
                self.pass,
                &mut self.diags,
            ) {
                BodyOutcome::Continue => {}
                BodyOutcome::End => return true,
            }
        }
        loop {
            // Abort on a total disaster, silently (the line loop prints the
            // `Aborting...` line at its next iteration).
            if self.diags.must_abort() {
                return false;
            }
            match self.next_line(reader, ctx) {
                LineOutcome::Line(text, line_location) => {
                    match self.macros.macro_body_line(
                        handle,
                        &text,
                        &line_location,
                        self.pass,
                        &mut self.diags,
                    ) {
                        BodyOutcome::Continue => {}
                        BodyOutcome::End => return true,
                    }
                }
                LineOutcome::Skip => {}
                LineOutcome::Eof => {
                    let eof_location = Location {
                        file: reader.basename().to_owned(),
                        line: reader.current_line(),
                    };
                    self.diags.report(
                        DiagCode::E086,
                        self.pass,
                        Level::Error,
                        Some(eof_location),
                        "Missing .endm on macro",
                    );
                    self.diags.annotate_last_label(
                        "the file ends before the macro body is closed".to_owned(),
                    );
                    self.diags
                        .annotate_last_help("close the macro body with `.endm`");
                    return false;
                }
            }
        }
    }

    /// The main source's reader: over the file when a path is known (lazy),
    /// over in-memory bytes otherwise (the unit tests).
    fn main_reader(basename: &str, source: &MainSource<'_>) -> SourceReader {
        match source {
            MainSource::Path(path) => {
                if let Ok(reader) = SourceReader::from_path(basename, path) {
                    return reader;
                }
                SourceReader::new(basename, Vec::new())
            }
            MainSource::Bytes(bytes) => SourceReader::new(basename, bytes.to_vec()),
        }
    }

    /// The driver over an already-read main source: two passes, then the
    /// "Offset changed" comparison. The unit-test form — reads stay in memory.
    pub fn run(&mut self, name: &str, bytes: &[u8]) -> RunSummary {
        self.run_source(name, MainSource::Bytes(bytes))
    }

    /// The driver over a main source read lazily from `path` — every pass
    /// reopens the file through a `BufReader`, nothing buffers the whole input.
    ///
    /// `name` is the path as given (the basename/base-dir split follows
    /// `InitSourceFile`); `path` is what gets opened, normally the same file.
    pub fn run_path(&mut self, name: &str, path: &Path) -> RunSummary {
        self.run_source(name, MainSource::Path(path))
    }

    /// The driver: two passes over the main source, then the "Offset
    /// changed" comparison. Returns the run's summary.
    fn run_source(&mut self, name: &str, source: MainSource<'_>) -> RunSummary {
        self.pass = 0;
        self.diags = Diagnostics::new();
        self.image.clear();
        self.labels.clear();
        self.label_index.clear();
        self.sources.clear();
        self.listing.clear();
        self.open_files = 0;
        self.declared_global.clear();
        self.dot = DotState::default();
        self.structs = Structs::new(self.config.endianness, self.config.core);
        self.macros = Macros::new();
        self.pp = Preprocessor::new();

        // Register the main file: the path split of `InitSourceFile` with
        // `use_include_path == 0`, i.e. never through the `-I` search.
        let plain = IncludeSpec::Quoted {
            path: name.to_owned(),
        };
        let (basename, base_dir) =
            match include::resolve_source(name, &plain, &self.config.include_dirs) {
                Ok(resolved) => (resolved.basename, resolved.base_dir),
                Err(_) => (include::posix_basename(name), include::posix_dirname(name)),
            };
        self.sources.push(SourceRecord {
            file: SourceFile {
                basename: basename.clone(),
                base_dir: base_dir.clone(),
            },
            in_use: true,
        });
        self.open_files = 1;

        let mut code_offset_pass1 = -1;
        while self.diags.errors() == 0 && self.pass < 2 {
            self.pass += 1;
            // Per-pass reset: the offset state; the label list persists.
            self.dot.code_offset = -1;
            self.dot.entry_point = -1;
            self.dot.have_entry = false;
            self.dot.ret_reg_value = DEFAULT_RET_REG_VALUE;
            self.dot.ret_reg_field = Field::W0;
            self.dot.ret_reg_set = false;
            // The PP/DOT tables are rebuilt; command-line equates re-created.
            self.pp = Preprocessor::new();
            let defines = self.config.defines.clone();
            for (define_name, define_value) in &defines {
                self.pp
                    .define_cmd_line(define_name, define_value, &mut self.diags);
            }
            self.structs = Structs::new(self.config.endianness, self.config.core);
            self.macros = Macros::new();
            self.declared_global.clear();

            let mut reader = Self::main_reader(&basename, &source);
            let ctx = FileCtx {
                file_index: 0,
                base_dir: base_dir.clone(),
                depth_in: self.pp.depth(),
            };
            self.process_source_file(&mut reader, &ctx);

            if self.pass == 1 {
                code_offset_pass1 = self.dot.code_offset;
            }
        }

        // The "Offset changed" comparison — raw stderr, counted.
        if code_offset_pass1 != self.dot.code_offset {
            self.diags.report_raw_counted(
                self.pass,
                "Error: Offset changed between pass 1 and pass 2".to_owned(),
            );
        }

        RunSummary {
            code_offset_pass1,
            diags: mem::take(&mut self.diags),
            image: mem::take(&mut self.image),
            code_offset: self.dot.code_offset,
            entry_point: self.dot.entry_point,
            pass: self.pass,
            listing: mem::take(&mut self.listing),
            sources: self.sources.iter().map(|r| r.file.clone()).collect(),
            labels: self.labels.clone(),
            declared_global: self.declared_global.clone(),
        }
    }
}

/// Where the main source comes from.
#[derive(Debug, Clone, Copy)]
enum MainSource<'a> {
    /// The bytes, already read (the unit-test form).
    Bytes(&'a [u8]),
    /// The file to reopen every pass (the lazy library form).
    Path(&'a Path),
}

/// The `#`-directive step outcome inside `GetSourceLine`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PpOutcome {
    Handled,
    Include(IncludeSpec),
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::fs;

    fn run(source: &str) -> RunSummary {
        Assembler::new(EngineConfig::default()).run("m.p", source.as_bytes())
    }

    fn messages(summary: &RunSummary) -> Vec<&str> {
        summary
            .diags
            .items()
            .iter()
            .map(|d| d.message.as_str())
            .collect()
    }

    fn words(summary: &RunSummary) -> Vec<u32> {
        summary.image.iter().map(|e| e.word).collect()
    }

    #[test]
    fn forward_label_is_zero_in_pass1_and_real_in_pass2() {
        let summary = run(".origin 0\nback:\n.codeword back\n.codeword fwd\nfwd:\n");
        assert_eq!(words(&summary), vec![0, 2]);
        assert_eq!(summary.code_offset, 2);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn default_origin_warns_once_and_pads_to_eight() {
        let summary = run(".codeword 1\n");
        assert_eq!(messages(&summary), vec!["Using default code origin of 8"]);
        assert_eq!(summary.diags.warnings(), 1);
        assert_eq!(summary.entry_point, 8);
        assert_eq!(summary.code_offset, 9);
        assert_eq!(summary.image.len(), 9);
        assert_eq!(summary.image[8].word, 1);
        assert!(summary.image[8].has_file_info());
        assert!(summary.image[8].canmap());
        assert!(!summary.image[0].has_file_info());
    }

    #[test]
    fn origin_sets_the_code_offset() {
        let summary = run(".origin 4\n.codeword 7\n");
        assert_eq!(summary.code_offset, 5);
        assert_eq!(words(&summary), vec![0, 0, 0, 0, 7]);
    }

    #[test]
    fn changed_offset_between_passes_is_an_error() {
        let summary = run(".origin fwd\n.codeword 1\nfwd:\n");
        assert_eq!(summary.diags.errors(), 1);
        let last = summary.diags.items().last().unwrap();
        assert_eq!(
            last.message,
            "Error: Offset changed between pass 1 and pass 2"
        );
        assert!(last.raw);
        assert_eq!(summary.code_offset_pass1, 1);
        assert_eq!(summary.code_offset, 2);
    }

    #[test]
    fn twenty_five_errors_abort_the_pass() {
        let mut source = String::from(".origin 0\n");
        for _ in 0..30 {
            source.push_str("bogus\n");
        }
        let summary = run(&source);
        assert_eq!(summary.diags.errors(), 25);
        assert_eq!(summary.pass, 1);
        assert_eq!(messages(&summary).last(), Some(&"Aborting..."));
        assert_eq!(summary.image.len(), 25);
        assert_eq!(summary.image[0].word, 0xFFFF_FFFF);
    }

    #[test]
    fn missing_quoted_include_is_fatal() {
        let summary = run(".origin 0\n#include \"gone.hp\"\n.codeword 1\n");
        assert_eq!(
            messages(&summary),
            vec!["Can't open source file './gone.hp'", "Aborting..."]
        );
        assert_eq!(summary.diags.errors(), 1);
        assert_eq!(summary.pass, 1);
        assert_eq!(summary.code_offset, 0);
    }

    #[test]
    fn missing_angle_include_uses_the_search_paths() {
        let summary = run(".origin 0\n#include <gone.hp>\n");
        assert_eq!(
            messages(&summary),
            vec!["Could not find 'gone.hp' in include paths", "Aborting..."]
        );
    }

    #[test]
    fn include_is_read_through_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("part.p");
        fs::write(&part, ".codeword 5\n").unwrap();
        let mut config = EngineConfig::default();
        config.include_dirs.add(dir.path().to_str().unwrap());
        let summary = Assembler::new(config).run("m.p", b".origin 0\n#include <part.p>\n");
        assert_eq!(words(&summary), vec![5]);
        assert_eq!(summary.sources.len(), 2);
        assert_eq!(summary.sources[1].basename, "part.p");
    }

    #[test]
    fn macro_body_reaches_the_opcode_path() {
        let summary =
            run(".origin 0\n.macro twice\n.mparam x\nmov r1, x\nmov r1, x\n.endm\ntwice r2\n");
        assert_eq!(words(&summary), vec![0x10E2_E2E1, 0x10E2_E2E1]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn proc_and_ret_rewrite_lines_and_emit_the_return_jump() {
        let summary = run(".origin 0\n.proc foo\n.codeword .foo\n.ret\n");
        assert_eq!(words(&summary), vec![0, 0x209E_0000]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn labels_of_64_bytes_are_rejected() {
        let long = "a".repeat(64);
        let summary = run(&format!(".origin 0\n{long}:\n"));
        assert_eq!(messages(&summary), vec!["Label too long"]);
        assert_eq!(summary.diags.errors(), 1);
    }

    #[test]
    fn listing_records_labels_and_words() {
        let config = EngineConfig {
            listing: true,
            ..EngineConfig::default()
        };
        let summary = Assembler::new(config).run("m.p", b".origin 0\nlab:\nmov r1, r2\n");
        let listing: Vec<String> = summary
            .listing
            .iter()
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect();
        assert_eq!(
            listing,
            vec![
                "m.p(    2) : 0x0000 = Label      : lab:\n",
                "m.p(    3) : 0x0000 = 0x10e2e2e1 :     mov      r1, r2\n",
            ]
        );
    }

    #[test]
    fn v0_default_origin_emits_the_legacy_jump() {
        let config = EngineConfig {
            core: 0,
            ..EngineConfig::default()
        };
        let summary = Assembler::new(config).run("m.p", b".codeword 1\n");
        assert_eq!(messages(&summary), Vec::<&str>::new());
        assert_eq!(summary.diags.warnings(), 0);
        assert_eq!(summary.code_offset, 10);
        assert_eq!(summary.image[8].word, 0x2100_0900);
        assert!(!summary.image[8].canmap());
        assert!(summary.image[8].has_file_info());
        assert_eq!(summary.image[9].word, 1);
    }

    #[test]
    fn equates_are_rebuilt_each_pass() {
        let summary = run(".origin 0\n#define N 3\n.codeword N\n");
        assert_eq!(words(&summary), vec![3]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn an_empty_source_leaves_no_words() {
        let summary = run("");
        assert_eq!(summary.pass, 2);
        assert_eq!(summary.code_offset, -1);
        assert_eq!(summary.image.len(), 0);
        assert_eq!(summary.diags.errors(), 0);
    }

    // clpru conditional assembly (`clpru-conditional`), the spec scenarios.

    #[test]
    fn the_else_branch_is_taken_when_the_if_is_false() {
        let summary = run(".origin 0\n.if 0\n.codeword 1\n.else\n.codeword 7\n.endif\n");
        assert_eq!(words(&summary), vec![7]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn a_nested_false_if_assembles_only_the_outer_branch() {
        let summary = run(".origin 0\n.if 1\n.if 0\n.codeword 2\n.endif\n.codeword 9\n.endif\n");
        assert_eq!(words(&summary), vec![9]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn a_defined_guard_assembles_its_block_once() {
        // The `.set` inside the guard defines `G`; a second inclusion of the
        // same guard must be skipped.
        let summary = run(
            ".origin 0\n.if !$defined(\"G\")\nG .set 1\n.codeword 3\n.endif\n\
             .if !$defined(\"G\")\n.codeword 4\n.endif\n",
        );
        assert_eq!(words(&summary), vec![3]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn isdefed_quoted_and_the_not_operator_agree() {
        let summary = run(
            ".origin 0\nN .set 5\n.if $isdefed(\"N\")\nLDI r30, 1\n.endif\n\
             .if $isdefed(\"M\")\nLDI r30, 2\n.endif\n\
             .if !$isdefed(\"M\")\nLDI r30, 3\n.endif\n",
        );
        let expected = run(".origin 0\nLDI r30, 1\nLDI r30, 3\n");
        assert_eq!(words(&summary), words(&expected));
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn a_macro_parameter_comparison_gates_the_body() {
        let summary = run(
            ".origin 0\ngate .macro sections\n.if sections > 0\nLDI r30, sections\n.endif\n.endm\n\
             gate 3\ngate 0\n",
        );
        let expected = run(".origin 0\nLDI r30, 3\n");
        assert_eq!(words(&summary), words(&expected));
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn the_clpru_macro_orientation_binds_the_parameters() {
        let summary =
            run(".origin 0\nm_add .macro a, b\nLDI r30, a\nLDI r31, b\n.endm\nm_add 10, 11\n");
        let expected = run(".origin 0\nLDI r30, 10\nLDI r31, 11\n");
        assert_eq!(words(&summary), words(&expected));
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn elseif_takes_the_first_true_branch_only() {
        let summary = run(
            ".origin 0\n.if 0\n.codeword 1\n.elseif 1\n.codeword 2\n.elseif 1\n.codeword 3\n\
             .else\n.codeword 4\n.endif\n",
        );
        assert_eq!(words(&summary), vec![2]);
        assert_eq!(summary.diags.errors(), 0);
    }

    #[test]
    fn unbalanced_directives_report_errors() {
        let summary = run(".origin 0\n.else\n");
        assert!(messages(&summary).contains(&".else without .if".to_string().as_str()));
        let summary = run(".origin 0\n.endif\n");
        assert!(messages(&summary).contains(&".endif without .if".to_string().as_str()));
        let summary = run(".origin 0\n.elseif 1\n");
        assert!(messages(&summary).contains(&".elseif without .if".to_string().as_str()));
    }
}
