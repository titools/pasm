#![forbid(unsafe_code)]

#[expect(
    clippy::print_stderr,
    reason = "the CLI's output is the compatibility contract"
)]
fn main() {
    eprintln!("pasm 0.0.0 is a placeholder; the assembler is not implemented yet");
    std::process::exit(1);
}
