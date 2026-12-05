//! `galata-mcp serve --config <file>` and `galata-mcp bridge --client <name>`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use galata_mcp::app::{App, Clock};
use galata_mcp::bridge::{self, Bridge};
use galata_mcp::config::Config;
use galata_mcp::server;

const USAGE: &str = "usage: galata-mcp serve --config <file>\n       galata-mcp secrets --config <file>\n       galata-mcp bridge --client <name> [--url http://127.0.0.1:<port>/mcp] [--token-file <path>]";

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

async fn run(args: Vec<String>) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("serve") => {
            let path = match &args[1..] {
                [flag, path] if flag == "--config" => PathBuf::from(path),
                _ => return Err(USAGE.to_string()),
            };
            let text = std::fs::read_to_string(&path).map_err(|e| format!("the configuration `{}` cannot be read: {e}", path.display()))?;
            let config = Config::parse(&text, path.parent().unwrap_or(Path::new(".")))?;
            let secrets = config.secrets(&env)?;
            let app = App::new(config, secrets, Clock::system())?;
            server::serve(Arc::new(app)).await
        }
        // The names of the secrets a configuration needs, one a line, and never a value:
        // what a launcher asks the vault for. A configuration the service refuses is refused here too.
        Some("secrets") => {
            let path = match &args[1..] {
                [flag, path] if flag == "--config" => PathBuf::from(path),
                _ => return Err(USAGE.to_string()),
            };
            let text = std::fs::read_to_string(&path).map_err(|e| format!("the configuration `{}` cannot be read: {e}", path.display()))?;
            let config = Config::parse(&text, path.parent().unwrap_or(Path::new(".")))?;
            for name in config.secret_names() {
                println!("{name}");
            }
            Ok(())
        }
        Some("bridge") => {
            let parsed = bridge::parse_args(&args[1..])?;
            let token = bridge::token(&parsed, &env)?;
            Bridge::new(parsed.url, parsed.client, token).run().await
        }
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("galata-mcp: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("galata-mcp: {why}");
            ExitCode::FAILURE
        }
    }
}
