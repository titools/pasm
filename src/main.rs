#![forbid(unsafe_code)]
// A binary exports no public API, so the crate-level doc that `missing_docs`
// asks for has nothing to describe.
#![expect(missing_docs, reason = "a binary has no public surface to document")]

#[expect(
    clippy::print_stderr,
    reason = "the CLI's output is the compatibility contract"
)]
fn main() {
    eprintln!("pasm 0.0.0 is a placeholder; the assembler is not implemented yet");
    std::process::exit(1);
}
