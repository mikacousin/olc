//! Entry point for the unified `olc` lighting console & remote visualizer GUI.

use std::process::ExitCode;

use eframe::egui;
use olc_files::read_olc_file;
use olc_show::Lightshow;
use olc_ui::{AppMode, CliAction, OlcApp, apply_theme, help_text, parse_cli_args, version_text};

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
        Ok(CliAction::Run(cfg)) => cfg,
        Err(err) => {
            eprintln!("olc: {err}\n\n{}", help_text());
            return ExitCode::FAILURE;
        }
    };

    olc_i18n::init(cfg.lang.as_deref());

    let show = match &cfg.show_path {
        Some(path) => match read_olc_file(path) {
            Ok(doc) => doc.show,
            Err(err) => {
                eprintln!("olc: failed to load {}: {err}", path.display());
                return ExitCode::FAILURE;
            }
        },
        None => Lightshow::default(),
    };

    let title = match cfg.mode {
        AppMode::Console => format!("OpenLightingConsole {}", env!("OLC_VERSION")),
        AppMode::Visualizer => format!("OpenLightingConsole Visualizer {}", env!("OLC_VERSION")),
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title.clone())
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([800.0, 540.0])
            .with_maximized(true),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        &title,
        native_options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(OlcApp::new(cfg, show)))
        }),
    ) {
        eprintln!("olc: GUI startup failed: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
