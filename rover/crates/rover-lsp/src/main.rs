use std::process::ExitCode;
use std::sync::Arc;

use rover_core::persistent_caches::PersistentCaches;
use rover_db::RoverDb;
use rover_lsp::{Connection, RoverEngine, ServerOptions};
use tracing_subscriber::EnvFilter;

#[cfg(all(feature = "jemalloc", not(target_env = "msvc")))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

const USAGE: &str = "\
Usage: rover-lsp [--stdio | --print-config-schema]

Runs the Rover language server, speaking LSP over stdin and stdout.

Options:
      --stdio                Communicate over stdin and stdout (the default)
      --print-config-schema  Print the JSON schema of the initialization options
  -V, --version              Print the version
  -h, --help                 Print this help

Logs go to stderr; the filter is read from ROVER_LOG (default: info).";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("rover-lsp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--print-config-schema" => {
                let schema = serde_json::to_string_pretty(&rover_lsp::config::schema())
                    .expect("the schema serializes to JSON");
                println!("{schema}");
                return ExitCode::SUCCESS;
            }
            "--stdio" => {}
            _ => {
                eprintln!("unknown argument `{arg}`\n\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(arg) = args.next() {
        eprintln!("unexpected argument `{arg}`\n\n{USAGE}");
        return ExitCode::FAILURE;
    }

    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(
            EnvFilter::try_from_env("ROVER_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    match serve() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            tracing::error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> anyhow::Result<bool> {
    tracing::info!("starting rover-lsp {}", env!("CARGO_PKG_VERSION"));
    let (connection, io_threads) = Connection::stdio();
    let db = Arc::new(RoverDb::new());
    let clean = rover_lsp::run(
        connection,
        db.clone(),
        Arc::new(RoverEngine::new()),
        ServerOptions::default(),
    )?;
    PersistentCaches::save_attached(&db);
    io_threads.join()?;
    Ok(clean)
}
