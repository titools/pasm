//! `#include` parsing and path resolution: the port of `LoadInclude`
//! (`pasmpp.c` 773–854), `InitSourceFile`'s path part (140–199),
//! `get_absolute`/`add_include_dir`/`is_definite` (`path_utils.c`), and the
//! POSIX `dirname`/`basename` behaviour `get_dirname`/`get_basename` rely on.
//!
//! The oracle's rules, preserved exactly:
//!
//! - `#include "x"` is prefixed with the including file's directory and never
//!   consults `-I`; `#include <x>` searches the `-I` directories in order and
//!   takes the first that exists (an absolute or `.`-rooted name skips the
//!   search).
//! - A name starting with `/` (or `\`) resets any prefix already built.
//! - A `:` in the name is treated as a drive-letter separator and mangles the
//!   name on POSIX — ported as is (`PARITY-CONTRACT.md` keeps the oracle's
//!   behaviour here).
//! - `-I` strips trailing `/` (never `\`); an empty directory is allowed and
//!   yields `/name` (the oracle reads before its buffer here — see the
//!   contract's "Not reproduced").

#![forbid(unsafe_code)]

use crate::diag::{Diagnostics, Level, Location};

/// `SOURCE_BASE_DIR` (`pasm.h` 78): the include-name buffer, including NUL.
pub const SOURCE_BASE_DIR: usize = 256;

/// `pasm.h` 79: the longest basename (including NUL) before
/// `base filename too long`.
pub const SOURCE_NAME: usize = 64;

/// The parsed `#include` operand. The set is closed: the oracle knows exactly
/// two forms.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the two forms are fixed by the oracle and must stay closed"
)]
pub enum IncludeSpec {
    /// `#include "x"` — relative to the including file's directory.
    Quoted {
        /// The operand as `LoadInclude` built it (prefix included).
        path: String,
    },
    /// `#include <x>` — searched through the `-I` directories.
    Angle {
        /// The operand as `LoadInclude` built it.
        path: String,
    },
}

impl IncludeSpec {
    /// `term == '>'` is what tells `InitSourceFile` to search the include path.
    pub fn use_include_path(&self) -> bool {
        matches!(self, Self::Angle { .. })
    }

    /// The operand text (prefix included, as `LoadInclude` built it).
    pub fn path(&self) -> &str {
        match self {
            Self::Quoted { path } | Self::Angle { path } => path,
        }
    }
}

/// What `LoadInclude` found wrong with the operand (the exact oracle wording).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeParseError {
    /// The exact oracle diagnostic text.
    pub message: String,
}

fn report_include_error(
    diags: &mut Diagnostics,
    pass: u8,
    location: &Location,
    message: String,
) -> IncludeParseError {
    diags.report(pass, Level::Error, Some(location.clone()), message.clone());
    IncludeParseError { message }
}

/// Port of `LoadInclude`'s operand parsing (773–838). `line_after` is the
/// text after `#include`; diagnostics are reported at `location`.
/// Parses the text after `#include` and reports the oracle's diagnostics.
///
/// # Errors
/// Returns the exact oracle wording when the operand is malformed; the same
/// diagnostic is recorded into `diags` at `location`.
pub fn parse_include_operand(
    line_after: &[u8],
    base_dir: &str,
    location: &Location,
    pass: u8,
    diags: &mut Diagnostics,
) -> Result<IncludeSpec, IncludeParseError> {
    // Remove leading white space. The source is non-empty here in the oracle
    // (the dispatcher saw `#include …`); a missing operand hits the same
    // `Expected " or <` branch as a wrong one.
    let mut idx = 0usize;
    while idx < line_after.len() && (line_after[idx] == b' ' || line_after[idx] == 0x09) {
        idx += 1;
    }
    let Some(&first) = line_after.get(idx) else {
        return Err(report_include_error(
            diags,
            pass,
            location,
            r#"Expected " or < after #include"#.to_owned(),
        ));
    };

    let mut name = String::new();
    let term;
    if first == b'"' {
        term = b'"';
        name.push_str(base_dir);
        name.push('/');
        idx += 1;
    } else if first == b'<' {
        term = b'>';
        idx += 1;
    } else {
        return Err(report_include_error(
            diags,
            pass,
            location,
            r#"Expected " or < after #include"#.to_owned(),
        ));
    }

    // An absolute path resets whatever prefix was built.
    if line_after.get(idx) == Some(&b'/') || line_after.get(idx) == Some(&b'\\') {
        name.clear();
    }
    let prefix_len = name.len();

    let mut name_bytes: Vec<u8> = name.into_bytes();
    loop {
        let Some(&c) = line_after.get(idx) else {
            // The C loop would read the NUL terminator of `Src` and report
            // `Bad filename in #include`.
            return Err(report_include_error(
                diags,
                pass,
                location,
                "Bad filename in #include".to_owned(),
            ));
        };
        idx += 1;
        // A `:` is assumed to be a drive-letter separator: everything before
        // it (minus its last character) is dropped. Ported as is.
        if c == b':' && !name_bytes.is_empty() {
            let last = name_bytes[name_bytes.len() - 1];
            name_bytes.clear();
            name_bytes.push(last);
        }
        if c == term {
            break;
        }
        if c == 0 {
            return Err(report_include_error(
                diags,
                pass,
                location,
                "Bad filename in #include".to_owned(),
            ));
        }
        if name_bytes.len() >= SOURCE_BASE_DIR - 1 {
            return Err(report_include_error(
                diags,
                pass,
                location,
                "Filename too long in #include".to_owned(),
            ));
        }
        name_bytes.push(c);
    }

    // The line should be done now.
    if line_after.get(idx).is_some_and(|&c| c != 0) {
        let shown = String::from_utf8_lossy(&name_bytes).into_owned();
        return Err(report_include_error(
            diags,
            pass,
            location,
            format!("Expected EOL after '{shown}'"),
        ));
    }

    // Nothing copied past the prefix: a null filename.
    if name_bytes.len() == prefix_len {
        return Err(report_include_error(
            diags,
            pass,
            location,
            "Null filename in #include".to_owned(),
        ));
    }

    let path = String::from_utf8_lossy(&name_bytes).into_owned();
    Ok(if term == b'"' {
        IncludeSpec::Quoted { path }
    } else {
        IncludeSpec::Angle { path }
    })
}

/// `is_definite` (`path_utils.c`): the name carries its own directory, so the
/// `-I` search is skipped.
/// `is_definite` (`path_utils.c`): the name carries its own directory, so the
/// `-I` search is skipped.
pub fn is_definite(name: &str) -> bool {
    name.starts_with('/') || name.starts_with('.')
}

/// `add_include_dir`: strips trailing `/` (never `\`). The oracle's read
/// before its buffer on an empty directory is a "Not reproduced" row; the
/// port keeps the empty directory.
/// The `-I` include directories, in option order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeDirs {
    dirs: Vec<String>,
}

impl IncludeDirs {
    /// No directories yet.
    pub fn new() -> Self {
        Self { dirs: Vec::new() }
    }

    /// Adds one `-Idir` entry, stripping trailing slashes.
    pub fn add(&mut self, dir: &str) {
        let mut dir = dir.to_owned();
        while dir.ends_with('/') {
            dir.pop();
        }
        self.dirs.push(dir);
    }

    /// The search order is the option order.
    pub fn dirs(&self) -> &[String] {
        &self.dirs
    }

    /// `get_absolute`: the first `-I` directory where `dir/name` exists,
    /// joined as `dir + '/' + name`.
    ///
    /// # Errors
    /// `Err(Some(()))` — a join would exceed `limit`
    /// (`Absolute pathname too long …`); `Err(None)` — not found.
    pub fn find(&self, name: &str, limit: usize) -> Result<String, Option<()>> {
        for dir in &self.dirs {
            let joined = format!("{dir}/{name}");
            if joined.len() >= limit {
                return Err(Some(()));
            }
            if std::path::Path::new(&joined).is_file() {
                return Ok(joined);
            }
        }
        Err(None)
    }
}

impl Default for IncludeDirs {
    fn default() -> Self {
        Self::new()
    }
}

/// POSIX `dirname`, pinned to what `get_dirname` relies on: trailing slashes
/// stripped, no slash → `.`, all slashes → `/`.
/// POSIX `dirname`, pinned to what `get_dirname` relies on: trailing slashes
/// stripped, no slash → `.`, all slashes → `/`.
pub fn posix_dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        // All slashes (or empty): POSIX gives `/` for all slashes and `.` for
        // the empty string; `dirname("")` is implementation-defined and the
        // oracle never sees an empty main path, so `. ` is the pinned result.
        return if path.starts_with('/') {
            "/".to_owned()
        } else {
            ".".to_owned()
        };
    }
    match trimmed.rfind('/') {
        None => ".".to_owned(),
        Some(0) => "/".to_owned(),
        Some(i) => trimmed[..i].to_owned(),
    }
}

/// POSIX `basename`, pinned to what `get_basename` relies on: trailing
/// slashes stripped, no slash → the whole name, all slashes → `/`.
/// POSIX `basename`, pinned to what `get_basename` relies on: trailing
/// slashes stripped, no slash → the whole name, all slashes → `/`.
pub fn posix_basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.starts_with('/') {
            "/".to_owned()
        } else {
            ".".to_owned()
        };
    }
    match trimmed.rfind('/') {
        None => trimmed.to_owned(),
        Some(i) => trimmed[i + 1..].to_owned(),
    }
}

/// One registered source file: the `SourceName` / `SourceBaseDir` pair the
/// `.dbg` and `-L` writers print. The registry index is the `FileIndex`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// `SourceName` — the basename.
    pub basename: String,
    /// `SourceBaseDir` — un-normalized, written verbatim into `.dbg`.
    pub base_dir: String,
}

/// The path part of `InitSourceFile`: the resolved name split into the
/// (un-normalized) base directory and the basename, with the oracle's bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    /// The name as it should be opened.
    pub open_path: String,
    /// `SourceBaseDir` — un-normalized, written verbatim into `.dbg`.
    pub base_dir: String,
    /// `SourceName`.
    pub basename: String,
}

/// Why `InitSourceFile`'s path part failed; the variants carry the name for
/// the exact oracle message.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the failure set is fixed by the oracle and must stay closed"
)]
pub enum ResolveError {
    /// `Could not find '%s' in include paths`
    NotFound(String),
    /// `Absolute pathname too long in [include-dirs]/'%s'`
    IncludePathTooLong(String),
    /// `Dirname too long in '%s'`
    DirnameTooLong(String),
    /// `base filename too long in '%s'`
    BasenameTooLong(String),
}

/// Resolves `name` the way `InitSourceFile` does: `-I` search for angle
/// includes that are not definite, then the `dirname`/`basename` split.
///
/// # Errors
/// The oracle's four path failures: not found in include paths, the
/// `dir/name` join too long, the dirname too long, or the basename too long.
// The two `clone`s inside `map_err` look redundant to clippy, but `name`
// is moved into `Ok(ResolvedSource)` on the success path — the clone is
// what keeps both branches readable.
#[expect(
    clippy::redundant_clone,
    reason = "clippy misses the later move of `name`"
)]
pub fn resolve_source(
    name: &str,
    spec: &IncludeSpec,
    dirs: &IncludeDirs,
) -> Result<ResolvedSource, ResolveError> {
    let mut name = name.to_owned();
    if spec.use_include_path() && !is_definite(&name) {
        name = dirs.find(&name, SOURCE_BASE_DIR).map_err(|too_long| {
            if too_long.is_some() {
                ResolveError::IncludePathTooLong(name.clone())
            } else {
                ResolveError::NotFound(name.clone())
            }
        })?;
    }

    let base_dir = posix_dirname(&name);
    if base_dir.len() >= SOURCE_BASE_DIR {
        return Err(ResolveError::DirnameTooLong(name));
    }
    let basename = posix_basename(&name);
    if basename.len() >= SOURCE_NAME {
        return Err(ResolveError::BasenameTooLong(name.clone()));
    }

    Ok(ResolvedSource {
        open_path: name,
        base_dir,
        basename,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "test code asserts with unwrap/expect"
    )]
    use super::*;
    use crate::diag::Level;
    use rstest::rstest;

    fn spec_quoted() -> IncludeSpec {
        IncludeSpec::Quoted {
            path: String::new(),
        }
    }

    fn spec_angle() -> IncludeSpec {
        IncludeSpec::Angle {
            path: String::new(),
        }
    }

    fn parse(after: &[u8], base_dir: &str) -> Result<IncludeSpec, String> {
        let mut diags = Diagnostics::new();
        let location = Location {
            file: "t.p".to_owned(),
            line: 1,
        };
        parse_include_operand(after, base_dir, &location, 1, &mut diags).map_err(|e| e.message)
    }

    #[test]
    fn quoted_includes_the_base_dir_prefix() {
        let spec = parse(br#""s.p""#, "n/s").unwrap();
        assert_eq!(
            spec,
            IncludeSpec::Quoted {
                path: "n/s/s.p".to_owned()
            }
        );
        assert!(!spec.use_include_path());
    }

    #[test]
    fn angle_includes_stay_bare() {
        let spec = parse(b"<defs.p>", "anywhere").unwrap();
        assert_eq!(
            spec,
            IncludeSpec::Angle {
                path: "defs.p".to_owned()
            }
        );
        assert!(spec.use_include_path());
    }

    #[test]
    fn absolute_path_resets_the_prefix() {
        let spec = parse(br#""/abs/s.p""#, "n").unwrap();
        assert_eq!(
            spec,
            IncludeSpec::Quoted {
                path: "/abs/s.p".to_owned()
            }
        );
        let spec = parse(b"</abs/s.p>", "").unwrap();
        assert_eq!(
            spec,
            IncludeSpec::Angle {
                path: "/abs/s.p".to_owned()
            }
        );
    }

    #[test]
    fn drive_letter_rule_mangles_the_name() {
        // `NewFileName[0] = NewFileName[idx-1]; idx = 1` — the name restarts
        // with the last character before the `:`. For a one-character prefix
        // that is a no-op (`a:b.p` stays `a:b.p`); for `ab:c.p` it becomes
        // `b:c.p` — mangled, ported as is.
        let spec = parse(b"<a:b.p>", "").unwrap();
        assert_eq!(spec.path(), "a:b.p");
        let spec = parse(b"<ab:c.p>", "").unwrap();
        assert_eq!(spec.path(), "b:c.p");
    }

    #[rstest]
    #[case::not_quoted(b"x.p".as_slice(), r#"Expected " or < after #include"#)]
    #[case::empty(b"", r#"Expected " or < after #include"#)]
    #[case::null_name(br#""""#, "Null filename in #include")]
    #[case::trailing_text(br#""s.p" extra"#, "Expected EOL after '/s.p'")]
    fn include_operand_errors(#[case] after: &[u8], #[case] message: &str) {
        assert_eq!(parse(after, ""), Err(message.to_owned()));
    }

    #[test]
    fn include_operand_too_long_matches_the_oracle() {
        let long = "a".repeat(255);
        assert_eq!(
            parse(format!(r#""{long}""#).as_bytes(), ""),
            Err("Filename too long in #include".to_owned())
        );
    }

    #[test]
    fn posix_dirname_and_basename() {
        assert_eq!(posix_dirname("n/m.p"), "n");
        assert_eq!(posix_dirname("m.p"), ".");
        assert_eq!(posix_dirname("/x.p"), "/");
        assert_eq!(posix_dirname("n/s/../n2/b.p"), "n/s/../n2");
        assert_eq!(posix_basename("n/m.p"), "m.p");
        assert_eq!(posix_basename("m.p"), "m.p");
        assert_eq!(posix_basename("/x.p"), "x.p");
    }

    #[test]
    fn include_dirs_strip_trailing_slash_and_search_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let inc = dir.path().join("inc");
        std::fs::create_dir_all(&inc).unwrap();
        std::fs::write(inc.join("defs.p"), b"").unwrap();
        let mut dirs = IncludeDirs::new();
        // The trailing slash exercises the strip rule; the path is absolute
        // and process-private, so parallel runs cannot collide.
        dirs.add(&format!("{}/", inc.to_string_lossy()));
        dirs.add(&dir.path().join("lib2").to_string_lossy());
        let found = dirs.find("defs.p", SOURCE_BASE_DIR).unwrap();
        assert_eq!(found, inc.join("defs.p").to_string_lossy().into_owned());
        assert_eq!(dirs.find("missing.p", SOURCE_BASE_DIR), Err(None));
    }

    #[test]
    fn resolve_searches_include_dirs_for_angle_only() {
        // A tempdir keeps the test parallel-safe: the include search joins the
        // directory with the name relative to the process cwd, so the fixture
        // must live under an absolute, process-private path.
        let dir = tempfile::tempdir().unwrap();
        let inc = dir.path().join("inc");
        let mut dirs = IncludeDirs::new();
        dirs.add(inc.to_str().unwrap());
        std::fs::create_dir_all(&inc).unwrap();
        std::fs::write(inc.join("defs.p"), b"").unwrap();
        let resolved = resolve_source("defs.p", &spec_angle(), &dirs).unwrap();
        assert_eq!(
            resolved.open_path,
            inc.join("defs.p").to_string_lossy().into_owned()
        );
        assert_eq!(resolved.base_dir, inc.to_string_lossy().into_owned());
        assert_eq!(resolved.basename, "defs.p");
    }

    #[test]
    fn resolve_reports_the_oracle_bounds() {
        let dirs = IncludeDirs::new();
        let long_dir = format!("/{}", "d".repeat(300));
        let err = resolve_source(&format!("{long_dir}/x.p"), &spec_quoted(), &dirs).unwrap_err();
        assert!(matches!(err, ResolveError::DirnameTooLong(_)));
        let err =
            resolve_source(&format!("{}.p", "b".repeat(80)), &spec_quoted(), &dirs).unwrap_err();
        assert!(matches!(err, ResolveError::BasenameTooLong(_)));
        let err = resolve_source("nowhere.p", &spec_angle(), &dirs).unwrap_err();
        assert!(matches!(err, ResolveError::NotFound(_)));
        let _ = Level::Info;
    }
}
