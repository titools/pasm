//! The `pasm` command-line wrapper: clap-parsed arguments over the library's
//! assembler.
//!
//! A few CLI deviations from pasm 0.87 are deliberate and documented in the
//! README: `-h`/`--help` prints real help, `-I dir`/`-I=dir` are accepted,
//! a repeated `-C` keeps the last name, and malformed values report one
//! error instead of pasm's two-token quirks.

#![forbid(unsafe_code)]

use std::env;
use std::fs::File;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use pasm::{AssembleError, CoreVersion, Diagnostics, Endianness, Level, Options};

/// The `pasm` command line.
#[derive(Debug, Parser)]
#[command(
    name = "pasm",
    about = "Assembler for the TI PRU (Programmable Real-time Unit), a Rust reimplementation of pasm 0.87",
    disable_version_flag = true
)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per pasm output flag bit"
)]
struct Cli {
    /// Main source file to assemble.
    input: PathBuf,

    /// Output base: artifact names derive from it. Defaults to the input's
    /// basename up to its first dot, in the current directory.
    output_base: Option<PathBuf>,

    /// Core version: 0, 1, 2 or 3 (default 1).
    #[arg(
        short = 'V',
        value_name = "0-3",
        value_parser = parse_core,
        conflicts_with_all = ["v0", "v2"]
    )]
    core: Option<CoreVersion>,

    /// Alias for `-V 0`.
    #[arg(short = 'x', conflicts_with_all = ["core", "v2"])]
    v0: bool,

    /// Alias for `-V 2`.
    #[arg(short = 'X', conflicts_with_all = ["core", "v0"])]
    v2: bool,

    /// Assemble for a big-endian core.
    #[arg(short = 'E')]
    big_endian: bool,

    /// Add DIR to the `#include <…>` search path (repeatable).
    #[arg(short = 'I', value_name = "DIR", action = clap::ArgAction::Append)]
    include: Vec<String>,

    /// Set equate NAME to 1, or to VALUE with `-D NAME=VALUE` (repeatable).
    #[arg(short = 'D', value_name = "NAME[=VALUE]", action = clap::ArgAction::Append)]
    defines: Vec<String>,

    /// Name the C/FreeBasic array symbol (default `PRUcode`). A repeat
    /// keeps the last occurrence.
    #[arg(short = 'C', value_name = "NAME", overrides_with = "c_name")]
    c_name: Option<String>,

    /// Write the little-endian binary `<base>.bin`.
    #[arg(short = 'b', overrides_with = "binary")]
    binary: bool,

    /// Write the big-endian binary `<base>.bib`.
    #[arg(short = 'B', overrides_with = "binary_big")]
    binary_big: bool,

    /// Write the C array `<base>_bin.h`.
    #[arg(short = 'c', overrides_with = "c_array")]
    c_array: bool,

    /// Write the image text `<base>.img`.
    #[arg(short = 'm', overrides_with = "image")]
    image: bool,

    /// Write the annotated source listing `<base>.txt`.
    #[arg(short = 'L', overrides_with = "source_listing")]
    source_listing: bool,

    /// Write the raw listing `<base>.lst`.
    #[arg(short = 'l', overrides_with = "listing")]
    listing: bool,

    /// Write the pView debug file `<base>.dbg`.
    #[arg(short = 'd', overrides_with = "debug")]
    debug: bool,

    /// Write the `FreeBasic` array `<base>.bi`.
    #[arg(short = 'f', overrides_with = "fb_array")]
    fb_array: bool,

    /// Write the ELF relocatable object `<base>.elf`.
    #[arg(short = 'e', overrides_with = "elf")]
    elf: bool,

    /// Enable debug messages on stdout.
    #[arg(short = 'z', overrides_with = "trace")]
    trace: bool,
}

/// Maps the `-V` value onto a core version.
fn parse_core(value: &str) -> Result<CoreVersion, String> {
    match value {
        "0" => Ok(CoreVersion::V0),
        "1" => Ok(CoreVersion::V1),
        "2" => Ok(CoreVersion::V2),
        "3" => Ok(CoreVersion::V3),
        other => Err(format!("expected a core version 0-3, got '{other}'")),
    }
}

/// A command-line failure: clap's parse error, or one of the driver-level
/// checks that prints `Error: <message>`.
#[derive(Debug)]
enum CliError {
    Clap(clap::Error),
    Driver(String),
}

/// What the parse produced.
#[derive(Debug)]
struct Parsed {
    /// Everything the library needs, with pasm's defaults applied.
    options: Options,
    /// `-z`.
    debug_trace: bool,
}

/// A `.` is legal only as part of `..`.
fn has_single_dot(outfile: &str) -> bool {
    let bytes = outfile.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'.' {
            if index + 1 < bytes.len() && bytes[index + 1] == b'.' {
                index += 1;
            } else {
                return true;
            }
        }
        index += 1;
    }
    false
}

/// The command line into [`Parsed`], with pasm's defaults applied.
fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let cli = Cli::try_parse_from(std::iter::once("pasm").chain(args.iter().map(String::as_str)))
        .map_err(CliError::Clap)?;

    if let Some(base) = &cli.output_base
        && has_single_dot(&base.to_string_lossy())
    {
        return Err(CliError::Driver(
            "Outfile should be basename only - no '.'".to_owned(),
        ));
    }

    let mut options = Options::new(cli.input.clone());
    if let Some(base) = &cli.output_base {
        options.output_base(base);
    }
    if let Some(core) = cli.core {
        options.core(core);
    }
    if cli.v0 {
        options.core(CoreVersion::V0);
    }
    if cli.v2 {
        options.core(CoreVersion::V2);
    }
    if cli.big_endian {
        options.endianness(Endianness::Big);
    }
    for dir in &cli.include {
        options.include_dir(dir);
    }
    for raw in &cli.defines {
        if let Some((name, value)) = raw.split_once('=') {
            options.define(name, value);
        } else {
            options.define(raw, "1");
        }
    }
    if let Some(name) = &cli.c_name {
        options.c_name(name);
    }
    options.binary(cli.binary);
    options.binary_big(cli.binary_big);
    options.c_array(cli.c_array);
    options.fb_array(cli.fb_array);
    options.image(cli.image);
    options.debug(cli.debug);
    options.listing(cli.listing);
    options.source_listing(cli.source_listing);
    options.elf(cli.elf);

    Ok(Parsed {
        options,
        debug_trace: cli.trace,
    })
}

/// Does the main source pass the path checks and open? The library reports
/// the failure; this only decides whether the `-z` line and the
/// default-output note are printed first.
fn source_opens(name: &str) -> bool {
    let spec = pasm::include::IncludeSpec::Quoted {
        path: name.to_owned(),
    };
    match pasm::include::resolve_source(name, &spec, &pasm::include::IncludeDirs::new()) {
        Ok(resolved) => File::open(resolved.open_path).is_ok(),
        Err(_) => false,
    }
}

/// Installs the `-z` subscriber: `tracing` on stdout, deterministic format.
fn install_trace() {
    let _ = tracing_subscriber::fmt()
        .with_writer(io::stdout)
        .with_ansi(false)
        .without_time()
        .with_target(false)
        .try_init();
}

/// One pass's diagnostics, on their exact streams, in the rustc-style format
/// with colors only on a terminal.
fn render(diagnostics: &Diagnostics, pass: u8) {
    let colors = if io::stderr().is_terminal() {
        pasm::render::Colors::On
    } else {
        pasm::render::Colors::Off
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    pasm::render::render_for_pass(diagnostics, pass, colors, &mut stdout, &mut stderr);
    write_stdout(&stdout);
    write_stderr(&stderr);
}

/// `printf`/`fprintf` to the real streams; a broken pipe is not the
/// assembler's failure to report.
fn write_stdout(bytes: &[u8]) {
    let _ = io::stdout().lock().write_all(bytes);
}

/// See [`write_stdout`].
fn write_stderr(bytes: &[u8]) {
    let _ = io::stderr().lock().write_all(bytes);
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    write_stdout(format!("\n\npasm {}\n\n", env!("CARGO_PKG_VERSION")).as_bytes());

    let parsed = match parse(args.get(1..).unwrap_or(&[])) {
        Ok(parsed) => parsed,
        Err(CliError::Clap(error)) => {
            let _ = error.print();
            return if error.use_stderr() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            };
        }
        Err(CliError::Driver(message)) => {
            write_stderr(b"Error: ");
            write_stderr(message.as_bytes());
            write_stderr(b"\n\n");
            return ExitCode::FAILURE;
        }
    };

    let mut options = parsed.options;
    let input_name = options.source_path().to_string_lossy().into_owned();
    if source_opens(&input_name) {
        if parsed.debug_trace {
            install_trace();
            tracing::debug!(
                output_base = %output_base(&options).display(),
                "output base filename"
            );
        }
        if !options.any_artifact() {
            write_stdout(b"Note: Using default output '-c' (C array *_bin.h)\n\n");
            options.select_default_c_array();
        }
    }

    match options.assemble() {
        Ok(assembly) => {
            let diagnostics = &assembly.diagnostics;
            render(diagnostics, 1);
            render(diagnostics, 2);
            write_stdout(&diagnostics.pass_summary(2));
            write_stdout(
                format!("Writing Code Image of {} word(s)\n\n", assembly.word_count).as_bytes(),
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            let diagnostics = error.diagnostics();
            render(diagnostics, 1);
            render(diagnostics, 2);
            if error.pass() > 0 {
                write_stdout(&diagnostics.pass_summary(error.pass()));
            }
            if let AssembleError::Diagnostics {
                diagnostics,
                pass,
                word_count,
            } = &error
            {
                let errors_are_driver_level = diagnostics.items().iter().all(|item| {
                    !matches!(item.level, Level::Error | Level::Fatal) || item.pass == 0
                });
                if *pass > 0 && *word_count > 0 && errors_are_driver_level {
                    write_stdout(
                        format!("Writing Code Image of {word_count} word(s)\n\n").as_bytes(),
                    );
                }
            }
            render(diagnostics, 0);
            ExitCode::FAILURE
        }
    }
}

/// The output base: `OutFileBase` when given, else the input's basename
/// up to its first dot.
fn output_base(options: &Options) -> PathBuf {
    options
        .output_base_path()
        .map_or_else(|| options.default_output_base(), Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn include_dir_forms_all_resolve_to_the_value() {
        let parsed = parse(&args(&["-Idir", "m.p"])).unwrap();
        assert_eq!(parsed.options.include_dirs(), [PathBuf::from("dir")]);
        assert_eq!(parsed.options.source_path(), Path::new("m.p"));

        // A deviation from pasm: the space form names the include directory.
        let parsed = parse(&args(&["-I", "inc", "m.p"])).unwrap();
        assert_eq!(parsed.options.include_dirs(), [PathBuf::from("inc")]);
        assert_eq!(parsed.options.source_path(), Path::new("m.p"));

        // A deviation from pasm: the leading `=` is stripped.
        let parsed = parse(&args(&["-I=dir", "m.p"])).unwrap();
        assert_eq!(parsed.options.include_dirs(), [PathBuf::from("dir")]);
    }

    #[test]
    fn core_selection_forms() {
        let parsed = parse(&args(&["-V3", "m.p"])).unwrap();
        assert_eq!(parsed.options.core_version(), CoreVersion::V3);

        // A deviation from pasm: the space form names the version.
        let parsed = parse(&args(&["-V", "2", "m.p"])).unwrap();
        assert_eq!(parsed.options.core_version(), CoreVersion::V2);

        let parsed = parse(&args(&["-x", "m.p"])).unwrap();
        assert_eq!(parsed.options.core_version(), CoreVersion::V0);

        let parsed = parse(&args(&["-X", "m.p"])).unwrap();
        assert_eq!(parsed.options.core_version(), CoreVersion::V2);
    }

    #[test]
    fn core_conflicts_and_bad_values_are_errors() {
        assert!(parse(&args(&["-V1", "-x", "m.p"])).is_err());
        assert!(parse(&args(&["-x", "-X", "m.p"])).is_err());
        // A deviation from pasm: one invalid-value error instead of pasm's
        // two-token `Unknown flag '4'`.
        assert!(parse(&args(&["-V34", "m.p"])).is_err());
    }

    #[test]
    fn output_flags_cluster() {
        let parsed = parse(&args(&["-bBme", "m.p"])).unwrap();
        assert!(parsed.options.binary_flag());
        assert!(parsed.options.binary_big_flag());
        assert!(parsed.options.image_flag());
        assert!(parsed.options.elf_flag());
        assert!(!parsed.options.c_array_flag());
    }

    #[test]
    fn repeated_c_name_last_wins() {
        // A deviation from pasm: the legacy zeroed-buffer tail is gone.
        let parsed = parse(&args(&["-Cabc", "-CX", "m.p"])).unwrap();
        assert_eq!(parsed.options.c_symbol(), Some("X"));
    }

    #[test]
    fn help_goes_to_stdout_and_errors_go_to_stderr() {
        // A deviation from pasm: `-h`/`--help` print real help, exit 0.
        let error = parse(&args(&["--help"])).unwrap_err();
        assert!(matches!(&error, CliError::Clap(e) if !e.use_stderr()));

        let error = parse(&args(&["--foo", "m.p"])).unwrap_err();
        assert!(matches!(&error, CliError::Clap(e) if e.use_stderr()));
    }

    #[test]
    fn excess_positionals_are_errors() {
        assert!(parse(&args(&["m.p", "o1", "o2"])).is_err());
    }

    #[test]
    fn outfile_dots_follow_the_reference() {
        assert!(parse(&args(&["m.p", "a..b"])).is_ok());
        assert!(matches!(
            parse(&args(&["m.p", "a.b"])),
            Err(CliError::Driver(message)) if message == "Outfile should be basename only - no '.'"
        ));
    }
}
