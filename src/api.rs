//! The library entry point: `pasm::assemble`.
//!
//! It runs the two passes and writes the same artifact bytes the CLI would,
//! then returns what it wrote. Nothing here prints: diagnostics come back
//! structured, so a `build.rs` consumer never has to capture stdout.

#![forbid(unsafe_code)]

use std::fmt;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::artifacts::{self, ArtifactRequest};
use crate::assemble::{Assembler, EngineConfig};
use crate::diag::{Diagnostic, Diagnostics, Level};
use crate::expr::Endianness;

/// The PRU core version, `-V0` … `-V3`.
#[expect(
    clippy::exhaustive_enums,
    reason = "the ISA versions are a closed set fixed by the oracle"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CoreVersion {
    /// `-V0` / `-x`.
    V0,
    /// `-V1`, the default.
    #[default]
    V1,
    /// `-V2` / `-X`.
    V2,
    /// `-V3`.
    V3,
}

impl CoreVersion {
    /// The engine's numeric core: 0 = V0 … 3 = V3.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::V0 => 0,
            Self::V1 => 1,
            Self::V2 => 2,
            Self::V3 => 3,
        }
    }
}

/// Which artifacts to write. All flags are independent, exactly like the CLI's.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per pasm option bit; splitting it would obscure the mapping"
)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Outputs {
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
    /// `-l`: `<base>.lst`.
    pub listing: bool,
    /// `-L`: `<base>.txt`.
    pub source_listing: bool,
    /// `-e`: `<base>.elf`, the ELF relocatable object (`elf-output`).
    pub elf: bool,
}

impl Outputs {
    /// Do any of `-b -B -c -m -d -f` request a post-pass artifact? `-l`/`-L`
    /// do not count: with only those, pasm still defaults to `-c`.
    #[must_use]
    pub const fn any_artifact(&self) -> bool {
        self.binary
            || self.binary_big
            || self.c_array
            || self.fb_array
            || self.image
            || self.debug
            || self.elf
    }
}

/// Everything one assembly run needs — the driver's flags as a value.
#[derive(Debug, Clone)]
pub struct Options {
    /// The main source path, as the user would type it. Its basename and the
    /// directory part follow pasm's `InitSourceFile` rules.
    pub input: PathBuf,
    /// `OutFileBase`; when absent, the input's basename up to its first dot.
    pub output_base: Option<PathBuf>,
    /// `-V#`.
    pub core: CoreVersion,
    /// `-E`: big-endian core. This also sets the `.dbg` header flag.
    pub endianness: Endianness,
    /// `-I` directories, searched in order.
    pub include_dirs: Vec<PathBuf>,
    /// `-Dname[=value]` command-line equates.
    pub defines: Vec<(String, String)>,
    /// Which artifacts to write.
    pub outputs: Outputs,
    /// `-Cname`: the C/FreeBasic symbol; `PRUcode` when absent.
    pub c_name: Option<String>,
}

impl Options {
    /// A run with pasm's defaults: `-V1`, little-endian, no equates or
    /// include directories, the default `-c` artifact.
    #[must_use]
    pub fn new(input: impl Into<PathBuf>) -> Self {
        Self {
            input: input.into(),
            output_base: None,
            core: CoreVersion::V1,
            endianness: Endianness::Little,
            include_dirs: Vec::new(),
            defines: Vec::new(),
            outputs: Outputs::default(),
            c_name: None,
        }
    }
}

/// What a successful run produced.
#[derive(Debug)]
pub struct Assembly {
    /// The artifact paths actually written, in pasm's write order.
    pub artifacts: Vec<PathBuf>,
    /// `CodeOffset`: the words in the image.
    pub word_count: usize,
    /// The run's diagnostics; a successful run has warnings and notes only.
    pub diagnostics: Diagnostics,
}

impl Assembly {
    /// The warnings, in report order.
    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .items()
            .iter()
            .filter(|item| matches!(item.level, Level::Warn1 | Level::Warn2))
    }

    /// The cumulative warning count (`Warnings`).
    #[must_use]
    pub fn warning_count(&self) -> u32 {
        self.diagnostics.warnings()
    }
}

/// Why `assemble` failed.
#[derive(Debug)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the two failure modes are fixed by the oracle's exit rule"
)]
pub enum AssembleError {
    /// The run reported at least one error. `pass` is the last pass that ran;
    /// 0 means the failure happened before pass 1 (the main source or `.lst`
    /// could not be opened).
    Diagnostics {
        /// The run's diagnostics, including the errors.
        diagnostics: Diagnostics,
        /// The last pass that ran.
        pass: u8,
        /// `CodeOffset`: the words in the image. Nonzero after a writer failed,
        /// so the CLI can still print `Writing Code Image`.
        word_count: usize,
    },
    /// The source assembled to zero words: pasm exits 1 and writes no
    /// artifact (a requested `.lst` is still written).
    NoCode {
        /// The last pass that ran.
        pass: u8,
        /// The run's diagnostics (warnings only).
        diagnostics: Diagnostics,
    },
}

impl AssembleError {
    /// The diagnostics of either failure mode.
    #[must_use]
    pub const fn diagnostics(&self) -> &Diagnostics {
        match self {
            Self::Diagnostics { diagnostics, .. } | Self::NoCode { diagnostics, .. } => diagnostics,
        }
    }

    /// The last pass that ran; 0 when the failure was before pass 1.
    #[must_use]
    pub const fn pass(&self) -> u8 {
        match self {
            Self::Diagnostics { pass, .. } | Self::NoCode { pass, .. } => *pass,
        }
    }
}

impl fmt::Display for AssembleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Diagnostics { diagnostics, .. } => {
                write!(f, "assembly failed with {} error(s)", diagnostics.errors())
            }
            Self::NoCode { .. } => f.write_str("the source assembled to zero words"),
        }
    }
}

impl std::error::Error for AssembleError {}

/// Assembles `options.input`, writes the requested artifacts next to
/// `options.output_base`, and reports what was written.
///
/// The default artifact (`-c`, `<base>_bin.h`) is selected when no post-pass
/// output is requested, exactly like the CLI.
///
/// # Errors
/// [`AssembleError::Diagnostics`] when any diagnostic was an error — including
/// a source file or artifact that could not be opened — and
/// [`AssembleError::NoCode`] when the program has no words. Both leave the
/// requested `.lst` behind, as pasm does.
#[expect(
    clippy::too_many_lines,
    reason = "one linear port of the driver's prerequisite and writer sequence"
)]
pub fn assemble(options: &Options) -> Result<Assembly, AssembleError> {
    let input_name = options.input.to_string_lossy().into_owned();
    // `InitSourceFile(0, infile, 0)`: the path bounds come before the open.
    let plain = crate::include::IncludeSpec::Quoted {
        path: input_name.clone(),
    };
    let resolved = match crate::include::resolve_source(
        &input_name,
        &plain,
        &crate::include::IncludeDirs::new(),
    ) {
        Ok(resolved) => resolved,
        Err(error) => {
            let message = match error {
                crate::include::ResolveError::NotFound(name) => {
                    format!("Could not find '{name}' in include paths")
                }
                crate::include::ResolveError::IncludePathTooLong(name) => {
                    format!("Absolute pathname too long in [include-dirs]/'{name}'")
                }
                crate::include::ResolveError::DirnameTooLong(name) => {
                    format!("Dirname too long in '{name}'")
                }
                crate::include::ResolveError::BasenameTooLong(name) => {
                    format!("base filename too long in '{name}'")
                }
            };
            let mut diagnostics = Diagnostics::new();
            diagnostics.report(0, Level::Fatal, None, message);
            return Err(AssembleError::Diagnostics {
                diagnostics,
                pass: 0,
                word_count: 0,
            });
        }
    };
    // The source is opened for real before the passes, matching the oracle's
    // `InitSourceFile` order; the reads themselves stay lazy (`run_path`).
    if File::open(&resolved.open_path).is_err() {
        let mut diagnostics = Diagnostics::new();
        diagnostics.report(
            0,
            Level::Fatal,
            None,
            format!("Can't open source file '{input_name}'"),
        );
        return Err(AssembleError::Diagnostics {
            diagnostics,
            pass: 0,
            word_count: 0,
        });
    }

    let out_base = options
        .output_base
        .clone()
        .unwrap_or_else(|| default_output_base(&options.input));
    let mut outputs = options.outputs;
    if !outputs.any_artifact() {
        outputs.c_array = true;
    }

    // The `.lst` is opened before the passes, so an unopenable one fails the
    // run without a Pass line; its content is written after them.
    let lst_path = artifacts::artifact_path(&out_base, ".lst");
    let mut lst_file = if outputs.listing {
        let Ok(file) = File::create(&lst_path) else {
            let mut diagnostics = Diagnostics::new();
            diagnostics.report(
                0,
                Level::Error,
                None,
                format!("Unable to open output file: {}", lst_path.display()),
            );
            return Err(AssembleError::Diagnostics {
                diagnostics,
                pass: 0,
                word_count: 0,
            });
        };
        Some(file)
    } else {
        None
    };

    let mut engine_config = EngineConfig {
        core: options.core.as_u8(),
        endianness: options.endianness,
        include_dirs: crate::include::IncludeDirs::new(),
        defines: options.defines.clone(),
        listing: outputs.listing,
    };
    for dir in &options.include_dirs {
        engine_config.include_dirs.add(&dir.to_string_lossy());
    }
    let summary =
        Assembler::new(engine_config).run_path(&input_name, Path::new(&resolved.open_path));

    if let Some(mut file) = lst_file.take() {
        // `fprintf` results are ignored by the oracle too.
        let _ = file.write_all(&artifacts::listing_bytes(&summary));
    }

    if summary.diags.errors() > 0 {
        return Err(AssembleError::Diagnostics {
            diagnostics: summary.diags,
            pass: summary.pass,
            word_count: (summary.code_offset).max(0) as usize,
        });
    }
    let word_count = summary.code_offset.max(0) as usize;
    if word_count == 0 {
        return Err(AssembleError::NoCode {
            pass: summary.pass,
            diagnostics: summary.diags,
        });
    }

    let request = ArtifactRequest {
        out_base,
        binary: outputs.binary,
        binary_big: outputs.binary_big,
        c_array: outputs.c_array,
        fb_array: outputs.fb_array,
        image: outputs.image,
        debug: outputs.debug,
        source_listing: outputs.source_listing,
        elf: outputs.elf,
        big_endian: options.endianness == Endianness::Big,
        symbol: options.c_name.clone(),
    };
    let outcomes = artifacts::write_artifacts(&summary, &request);
    let mut artifacts = Vec::new();
    let mut io_failed = false;
    let mut diagnostics = summary.diags;
    for outcome in outcomes {
        if outcome.error.is_some() {
            io_failed = true;
            diagnostics.report(
                0,
                Level::Error,
                None,
                format!("Unable to open output file: {}", outcome.path.display()),
            );
        } else {
            artifacts.push(outcome.path);
        }
    }
    if io_failed {
        return Err(AssembleError::Diagnostics {
            diagnostics,
            pass: summary.pass,
            word_count,
        });
    }

    Ok(Assembly {
        artifacts,
        word_count,
        diagnostics,
    })
}

/// The default output base: the input's basename up to its first dot, in the
/// current directory (`pasm.c` 384–390).
fn default_output_base(input: &Path) -> PathBuf {
    let name = input
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = name.split('.').next().unwrap_or("");
    PathBuf::from(base)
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
    fn the_default_base_cuts_at_the_first_dot() {
        assert_eq!(
            default_output_base(Path::new("dir/prog.p")),
            PathBuf::from("prog")
        );
        assert_eq!(default_output_base(Path::new("a.b.p")), PathBuf::from("a"));
    }

    #[test]
    fn core_versions_map_to_the_engine_numbers() {
        assert_eq!(CoreVersion::V0.as_u8(), 0);
        assert_eq!(CoreVersion::V1.as_u8(), 1);
        assert_eq!(CoreVersion::V2.as_u8(), 2);
        assert_eq!(CoreVersion::V3.as_u8(), 3);
    }

    #[test]
    fn listing_and_source_listing_do_not_count_as_outputs() {
        let outputs = Outputs {
            listing: true,
            source_listing: true,
            ..Outputs::default()
        };
        assert!(!outputs.any_artifact());
    }
}
