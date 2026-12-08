//! `pasm` — a Rust reimplementation of pasm 0.87, the assembler for the PRU
//! (Programmable Real-time Unit) cores of TI Sitara processors.
//!
//! [`assemble`] runs the two passes, writes the artifact files and reports the
//! structured diagnostics; it never prints. The `pasm` binary is a thin CLI
//! wrapper over it.
//!
//! # Example
//!
//! Writing the default C array into `OUT_DIR` from a `build.rs`:
//!
//! ```no_run
//! # fn main() -> Result<(), pasm::AssembleError> {
//! let options = pasm::Options {
//!     output_base: Some("/tmp/out/firmware".into()),
//!     ..pasm::Options::new("firmware.p")
//! };
//! let assembly = pasm::assemble(&options)?;
//! println!("{} word(s) in {:?}", assembly.word_count, assembly.artifacts);
//! # Ok(())
//! # }
//! ```
#![forbid(unsafe_code)]

mod api;
pub mod artifacts;
pub mod assemble;
pub mod diag;
pub mod dot;
pub mod elf;
pub mod encode;
pub mod expr;
pub mod include;
pub mod isa;
pub mod lexer;
pub mod r#macro;
pub mod preprocess;
pub mod render;
pub mod source;
pub mod srcline;
pub mod structs;

pub use api::{AssembleError, Assembly, CoreVersion, Options, Outputs, assemble};
pub use diag::{Diagnostic, Diagnostics, Level, Location};
pub use expr::Endianness;
