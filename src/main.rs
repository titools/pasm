//! The `pasm` command-line wrapper: pasm 0.87's argument grammar and console
//! output, over the library's assembler.
//!
//! Everything printed here is the compatibility contract, so the strings are
//! fixed byte-for-byte console lines. The only
//! intended difference is the banner (`pasm <version>`, no TI copyright).

#![forbid(unsafe_code)]

use std::env;
use std::fs::File;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pasm::{AssembleError, CoreVersion, Diagnostics, Endianness, Level, Options, Outputs};

/// The `-D`/`-C` name bound, shared with the term bound.
const EQUATE_NAME_LEN: usize = 128;
/// The `-D` value bound.
const EQUATE_DATA_LEN: usize = 256;
/// The command-line equate cap.
const MAX_CMD_EQUATE: usize = 8;
/// The output-base path bound; the base may not exceed `MAXFILE - 5`.
const MAX_OUTFILE: usize = 251;

/// A command-line failure, in its three shapes.
#[derive(Debug)]
enum CliError {
    /// No message: `Usage:` block only (`argc < 2`, no input, third positional).
    Usage,
    /// `\n<message>\n\n` followed by the usage block.
    Framed(Vec<u8>),
    /// `Error: <message>\n\n` with no usage (the output-base checks).
    Driver(Vec<u8>),
}

/// What the scans produced.
#[derive(Debug)]
struct Parsed {
    /// Everything the library needs, with pasm's defaults applied.
    options: Options,
    /// `-z`.
    debug_trace: bool,
}

/// One `\n<message>\n\n` frame, as every flag error prints it.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = vec![b'\n'];
    out.extend_from_slice(message);
    out.extend_from_slice(b"\n\n");
    out
}

/// `argv[0]` after its last `/` or `\`.
fn program_name(argv0: &str) -> &str {
    match argv0.rfind(['/', '\\']) {
        Some(index) => &argv0[index + 1..],
        None => argv0,
    }
}

/// The usage block, byte for byte.
fn usage(program: &str) -> Vec<u8> {
    let mut out = format!(
        "Usage: {program} [-V#EBbcemLldfz] [-Idir] [-Dname=value] [-Cname] InFile [OutFileBase]\n\n"
    );
    out.push_str("    V# - Specify core version (V0,V1,V2,V3). (Default is V1)\n");
    out.push_str("    E  - Assemble for big endian core\n");
    out.push_str("    B  - Create big endian binary output (*.bib)\n");
    out.push_str("    b  - Create little endian binary output (*.bin)\n");
    out.push_str("    c  - Create 'C array' binary output (*_bin.h)\n");
    out.push_str("    m  - Create 'image' binary output (*.img)\n");
    out.push_str("    L  - Create annotated source file style listing (*.txt)\n");
    out.push_str("    l  - Create raw listing file (*.lst)\n");
    out.push_str("    d  - Create pView debug file (*.dbg)\n");
    out.push_str("    f  - Create 'FreeBasic array' binary output (*.bi)\n");
    out.push_str("    e  - Create ELF relocatable object (*.elf)\n");
    out.push_str("    z  - Enable debug messages\n");
    out.push_str("    I  - Add the directory dir to search path for \n");
    out.push_str("         #include <filename> type of directives (where \n");
    out.push_str("         angled brackets are used instead of quotes).\n");
    out.push_str("\n    D  - Set equate 'name' to 1 using '-Dname', or to any\n");
    out.push_str("         value using '-Dname=value'\n");
    out.push_str("    C  - Name the C array in 'C array' binary output\n");
    out.push_str("         to 'name' using '-Cname'\n");
    out.push('\n');
    out.into_bytes()
}

/// A `.` is legal only as part of `..`.
fn has_single_dot(outfile: &[u8]) -> bool {
    let mut index = 0;
    while index < outfile.len() {
        if outfile[index] == b'.' {
            if index + 1 < outfile.len() && outfile[index + 1] == b'.' {
                index += 1;
            } else {
                return true;
            }
        }
        index += 1;
    }
    false
}

/// `argv[1..]` through the two flag scans.
#[expect(
    clippy::too_many_lines,
    reason = "two linear scans, one per flag family, in flag order"
)]
fn parse(args: &[String]) -> Result<Parsed, CliError> {
    if args.is_empty() {
        return Err(CliError::Usage);
    }

    // Scan 1: positionals, before any flag is validated.
    let mut infile: Option<&str> = None;
    let mut outfile: Option<&str> = None;
    for arg in args {
        if !arg.starts_with('-') {
            if infile.is_none() {
                infile = Some(arg);
            } else if outfile.is_none() {
                outfile = Some(arg);
            } else {
                return Err(CliError::Usage);
            }
        }
    }

    // Scan 2: flag clusters.
    let mut core: Option<CoreVersion> = None;
    let mut outputs = Outputs::default();
    let mut endianness = Endianness::Little;
    let mut include_dirs: Vec<String> = Vec::new();
    let mut defines: Vec<(String, String)> = Vec::new();
    let mut c_name = [0u8; EQUATE_DATA_LEN];
    let mut c_name_set = false;
    let mut debug_trace = false;

    for arg in args {
        let bytes = arg.as_bytes();
        if bytes.first() != Some(&b'-') {
            continue;
        }
        let mut index = 1usize;
        while index < bytes.len() {
            match bytes[index] {
                b'I' => {
                    include_dirs.push(arg[index + 1..].to_owned());
                    break;
                }
                b'D' => {
                    index += 1;
                    if defines.len() == MAX_CMD_EQUATE {
                        return Err(CliError::Framed(framed(b"Too many command line equates")));
                    }
                    let name_start = index;
                    while index < bytes.len() && bytes[index] != b'=' {
                        index += 1;
                    }
                    let name = &arg[name_start..index];
                    if name.len() >= EQUATE_NAME_LEN {
                        return Err(CliError::Framed(framed(
                            b"Command line equate name too long",
                        )));
                    }
                    let mut value = "1";
                    if index < bytes.len() && bytes[index] == b'=' {
                        index += 1;
                        value = &arg[index..];
                        if value.len() >= EQUATE_DATA_LEN {
                            return Err(CliError::Framed(framed(
                                b"Command line equate data too long",
                            )));
                        }
                    }
                    defines.push((name.to_owned(), value.to_owned()));
                    break;
                }
                b'C' => {
                    let name = &bytes[index + 1..];
                    if name.len() >= EQUATE_DATA_LEN {
                        return Err(CliError::Framed(framed(b"CArray name too long")));
                    }
                    // The reference copies into a zeroed 256-byte global without
                    // clearing it: a repeated `-C` leaves the earlier tail.
                    c_name[..name.len()].copy_from_slice(name);
                    c_name_set = true;
                    break;
                }
                b'V' => {
                    index += 1;
                    let digit = bytes.get(index).copied().unwrap_or(0);
                    if !(b'0'..=b'3').contains(&digit) {
                        return Err(CliError::Framed(framed(
                            b"Expected a number (0-3) after option 'V'",
                        )));
                    }
                    if core.is_some() {
                        return Err(CliError::Framed(framed(
                            b"Do not specify more than one core version or use -V with -X or -x",
                        )));
                    }
                    core = Some(match digit {
                        b'0' => CoreVersion::V0,
                        b'1' => CoreVersion::V1,
                        b'2' => CoreVersion::V2,
                        _ => CoreVersion::V3,
                    });
                }
                b'x' => {
                    if core.is_some() {
                        return Err(CliError::Framed(framed(b"Do not use -x with -X or -V")));
                    }
                    core = Some(CoreVersion::V0);
                }
                b'X' => {
                    if core.is_some() {
                        return Err(CliError::Framed(framed(b"Do not use -X with -x or -V")));
                    }
                    core = Some(CoreVersion::V2);
                }
                b'E' => endianness = Endianness::Big,
                b'b' => outputs.binary = true,
                b'B' => outputs.binary_big = true,
                b'c' => outputs.c_array = true,
                b'm' => outputs.image = true,
                b'l' => outputs.listing = true,
                b'L' => outputs.source_listing = true,
                b'd' => outputs.debug = true,
                b'e' => outputs.elf = true,
                b'f' => outputs.fb_array = true,
                b'z' => debug_trace = true,
                other => {
                    let mut message = b"\nUnknown flag '".to_vec();
                    message.push(other);
                    message.extend_from_slice(b"'\n\n");
                    return Err(CliError::Framed(message));
                }
            }
            index += 1;
        }
    }

    let Some(infile) = infile else {
        return Err(CliError::Usage);
    };

    if let Some(outfile) = outfile {
        if outfile.len() > MAX_OUTFILE {
            return Err(CliError::Driver(b"Outfile name too long".to_vec()));
        }
        if has_single_dot(outfile.as_bytes()) {
            return Err(CliError::Driver(
                b"Outfile should be basename only - no '.'".to_vec(),
            ));
        }
    }

    let symbol = if c_name_set {
        let end = c_name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(EQUATE_DATA_LEN);
        Some(String::from_utf8_lossy(&c_name[..end]).into_owned())
    } else {
        None
    };

    let mut options = Options::new(infile);
    if let Some(outfile) = outfile {
        options.output_base(outfile);
    }
    options.core(core.unwrap_or(CoreVersion::V1));
    options.endianness(endianness);
    for dir in include_dirs {
        options.include_dir(dir);
    }
    for (name, value) in defines {
        options.define(name, value);
    }
    if let Some(symbol) = symbol {
        options.c_name(symbol);
    }
    let outputs = outputs;
    options.binary(outputs.binary);
    options.binary_big(outputs.binary_big);
    options.c_array(outputs.c_array);
    options.fb_array(outputs.fb_array);
    options.image(outputs.image);
    options.debug(outputs.debug);
    options.listing(outputs.listing);
    options.source_listing(outputs.source_listing);
    options.elf(outputs.elf);

    Ok(Parsed {
        options,
        debug_trace,
    })
}

/// The output base: `OutFileBase` when given, else the input's basename
/// up to its first dot.
fn output_base(options: &Options) -> PathBuf {
    options
        .output_base_path()
        .map_or_else(|| options.default_output_base(), Path::to_path_buf)
}

/// Does the main source pass `InitSourceFile`'s path checks and open? The
/// library reports the failure; this only decides whether the `-z` line and
/// the default-output note are printed first.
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
    let program = args.first().map_or("pasm", |argv0| program_name(argv0));

    write_stdout(format!("\n\npasm {}\n\n", env!("CARGO_PKG_VERSION")).as_bytes());

    let parsed = match parse(args.get(1..).unwrap_or(&[])) {
        Ok(parsed) => parsed,
        Err(CliError::Usage) => {
            write_stderr(&usage(program));
            return ExitCode::FAILURE;
        }
        Err(CliError::Framed(message)) => {
            write_stderr(&message);
            write_stderr(&usage(program));
            return ExitCode::FAILURE;
        }
        Err(CliError::Driver(message)) => {
            write_stderr(b"Error: ");
            write_stderr(&message);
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

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use rstest::rstest;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn framed_message(error: &CliError) -> &[u8] {
        match error {
            CliError::Framed(message) => message,
            CliError::Usage | CliError::Driver(_) => panic!("expected a framed flag error"),
        }
    }

    #[test]
    fn values_are_attached_and_the_rest_is_a_positional() {
        let parsed = parse(&args(&["-I", "inc"])).unwrap();
        assert_eq!(parsed.options.include_dirs(), [PathBuf::from("")]);
        assert_eq!(parsed.options.source_path(), Path::new("inc"));
    }

    #[test]
    fn a_leading_equals_stays_in_the_value() {
        let parsed = parse(&args(&["-I=dir", "m.p"])).unwrap();
        assert_eq!(parsed.options.include_dirs(), [PathBuf::from("=dir")]);
    }

    #[rstest]
    #[case::two_digit_version(&["-V34", "m.p"], &b"\nUnknown flag '4'\n\n"[..])]
    #[case::no_help(&["-h", "m.p"], &b"\nUnknown flag 'h'\n\n"[..])]
    #[case::no_long_options(&["--help", "m.p"], &b"\nUnknown flag '-'\n\n"[..])]
    fn flag_errors_carry_the_framed_message(#[case] argv: &[&str], #[case] message: &[u8]) {
        let error = parse(&args(argv)).unwrap_err();
        assert_eq!(framed_message(&error), message);
    }

    #[test]
    fn a_cluster_continues_after_the_core_digit() {
        let parsed = parse(&args(&["-V3b", "m.p"])).unwrap();
        assert_eq!(parsed.options.core_version(), CoreVersion::V3);
        assert!(parsed.options.binary_flag());
    }

    #[test]
    fn the_third_positional_wins_over_an_unknown_flag() {
        assert!(matches!(
            parse(&args(&["-q", "m.p", "o1", "o2"])),
            Err(CliError::Usage)
        ));
    }

    #[test]
    fn the_elf_flag_selects_the_object() {
        let parsed = parse(&args(&["-e", "m.p"])).unwrap();
        assert!(parsed.options.elf_flag());
        assert!(!parsed.options.c_array_flag());
    }

    #[test]
    fn a_repeated_c_name_keeps_the_earlier_tail() {
        let parsed = parse(&args(&["-Cabc", "-CX", "m.p"])).unwrap();
        assert_eq!(parsed.options.c_symbol(), Some("Xbc"));
    }

    #[test]
    fn outfile_dots_follow_the_reference() {
        assert!(parse(&args(&["m.p", "a..b"])).is_ok());
        assert!(matches!(
            parse(&args(&["m.p", "a.b"])),
            Err(CliError::Driver(message)) if message == b"Outfile should be basename only - no '.'"
        ));
    }
}
