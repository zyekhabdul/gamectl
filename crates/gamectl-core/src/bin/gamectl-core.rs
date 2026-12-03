mod cli;

use std::future::Future;
use std::process::ExitCode;

use gamectl_core::{CoreError, Result};

fn run_async<F: Future<Output = Result<()>>>(fut: F) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(fut)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h" | "help") {
        cli::common::print_usage();
        return ExitCode::SUCCESS;
    }

    let res: Result<()> = match args[0].as_str() {
        "scan" => cli::scan::handle_scan(&args[1..]),
        "epic" => run_async(cli::epic::handle_epic(&args[1..])),
        "gog" => run_async(cli::gog::handle_gog(&args[1..])),
        "--version" | "-v" => {
            println!("gamectl-core v{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(CoreError::InvalidInput(format!(
            "unknown subcommand '{other}'"
        ))),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[ERROR] {err}");
            ExitCode::FAILURE
        }
    }
}
