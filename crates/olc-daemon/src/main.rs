//! Entry point for the `olcd` headless lighting console daemon.

use std::process::ExitCode;

use olc_core::CoreApp;
use olc_daemon::{BoundDaemon, CliAction, help_text, parse_cli_args, version_text};
use olc_files::read_olc_file;
use olc_show::Lightshow;
use tokio::sync::watch;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse_cli_args(&args) {
        Ok(CliAction::PrintVersion) => {
            println!("{}", version_text());
            return ExitCode::SUCCESS;
        }
        Ok(CliAction::PrintHelp) => {
            println!("{}", help_text());
            return ExitCode::SUCCESS;
        }
        Ok(CliAction::Run(cfg)) => *cfg,
        Err(err) => {
            eprintln!("olcd: {err}\n\n{}", help_text());
            return ExitCode::FAILURE;
        }
    };

    let show = match &cfg.show_path {
        Some(path) => match read_olc_file(path) {
            Ok(doc) => doc.show,
            Err(err) => {
                eprintln!("olcd: failed to load {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => Lightshow::default(),
    };

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("olcd: failed to initialize Tokio runtime: {err}");
            return ExitCode::FAILURE;
        }
    };

    let result = runtime.block_on(async move {
        let daemon = BoundDaemon::bind(cfg, CoreApp::new(show)).await?;
        eprintln!(
            "olcd listening: PUB={}, REP={}",
            daemon.pub_endpoint, daemon.rep_endpoint
        );

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = shutdown_tx.send(true);
        });

        daemon.run(shutdown_rx).await
    });

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("olcd: runtime error: {err}");
            ExitCode::FAILURE
        }
    }
}
