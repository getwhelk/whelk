mod http;
mod inference;
mod server_api;

use std::process::ExitCode;

const USAGE: &str = "Usage:
  whelk-mock inference [--port N] [--delay MS] [--resume-delay MS]
  whelk-mock server [--port N] [--token T] [--archive FILE] [--alias PHRASE=TRIGGER]
                    [--delegate-step MS] [--output-step MS] [--output-hold MS] [--no-mcp-servers]";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let outcome = match args.first().map(String::as_str) {
        Some("inference") => inference::run(inference::Config::from_args(rest)).await,
        Some("server") => match server_api::Config::from_args(rest) {
            Ok(config) => server_api::run(config).await,
            Err(problem) => Err(problem),
        },
        _ => Err(USAGE.to_string()),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(2)
        }
    }
}
