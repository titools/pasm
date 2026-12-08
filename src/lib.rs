//! `pasm` — a Rust reimplementation of TI pasm 0.87, the assembler for the PRU
//! (Programmable Real-time Unit) cores of TI Sitara processors.
//!
//! The crate is a work in progress; the public assembler API lands with task
//! 3.14 (see `openspec/changes/rust-pru-assembler/tasks.md`).
#![forbid(unsafe_code)]

pub mod artifacts;
pub mod assemble;
pub mod diag;
pub mod dot;
pub mod encode;
pub mod expr;
pub mod include;
pub mod isa;
pub mod r#macro;
pub mod preprocess;
pub mod source;
pub mod srcline;
pub mod structs;

pub use diag::{Diagnostic, Diagnostics, Level, Location};
