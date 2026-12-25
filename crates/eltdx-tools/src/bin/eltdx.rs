#[path = "cli/mod.rs"]
mod cli;
mod connection_args;

fn main() -> std::process::ExitCode {
    cli::main()
}
