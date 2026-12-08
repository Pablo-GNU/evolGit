//! `evolgit-agent`: serves the read-only repository methods over JSON-RPC 2.0
//! on stdin/stdout. Logs go to stderr only; stdout carries responses.

mod framing;
mod methods;
mod protocol;
mod server;

use std::{
    ffi::OsString,
    io::{self, BufReader},
    process::ExitCode,
};

const USAGE: &str = "usage: evolgit-agent --stdio | --version";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--stdio" => match serve_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("evolgit-agent: transport error: {error}");
                ExitCode::FAILURE
            }
        },
        [flag] if flag == "--version" => {
            println!("evolgit-agent {}", server::AGENT_VERSION);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn serve_stdio() -> io::Result<()> {
    server::serve(
        BufReader::new(io::stdin().lock()),
        io::stdout().lock(),
        &mut server::AgentHandler::default(),
    )
}
