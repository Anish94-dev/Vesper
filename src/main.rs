#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod blocker;
mod config;
mod events;
mod pages;
mod platform;
mod storage;
mod theme;
mod webview_host;

use app::{BrowserApp, LaunchOptions};
use config::{app_data_root, cleanup_stale_private, new_private_dir, APP_NAME, VERSION};
use std::path::PathBuf;
use std::sync::Arc;

struct Args {
    private: bool,
    private_dir: Option<PathBuf>,
    start_url: Option<String>,
    show_help: bool,
    show_version: bool,
}

fn parse_args() -> Args {
    let mut out = Args {
        private: false,
        private_dir: None,
        start_url: None,
        show_help: false,
        show_version: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--private" => out.private = true,
            "--private-dir" => out.private_dir = args.next().map(PathBuf::from),
            "--url" => out.start_url = args.next(),
            "-h" | "--help" => out.show_help = true,
            "-V" | "--version" => out.show_version = true,
            other if other.starts_with("--") => {
                // Unknown switches are ignored so a newer launcher can call an older build.
            }
            other => {
                if out.start_url.is_none() {
                    out.start_url = Some(other.to_string());
                }
            }
        }
    }
    out
}

fn main() {
    let args = parse_args();
    if args.show_help {
        println!(
            "{APP_NAME} {VERSION} — a private, local-first desktop browser\n\n\
             USAGE:\n  vesper [OPTIONS] [ADDRESS]\n\n\
             OPTIONS:\n  --private              Open a private window with a temporary profile\n  \
             --private-dir <PATH>   Use this profile folder (internal, used by private windows)\n  \
             --url <ADDRESS>        Open an address or search on startup\n  \
             -V, --version          Print the version\n  -h, --help             Print this help"
        );
        return;
    }
    if args.show_version {
        println!("{APP_NAME} {VERSION}");
        return;
    }

    let data_root = app_data_root();
    let private_root = data_root.join("private");
    if args.private {
        let private_dir = match &args.private_dir {
            Some(dir) => dir.clone(),
            None => match new_private_dir(&private_root) {
                Ok(dir) => dir,
                Err(e) => {
                    eprintln!("Vesper could not create a private profile: {e}");
                    return;
                }
            },
        };
        if let Err(e) = std::fs::create_dir_all(&private_dir) {
            eprintln!("Vesper could not prepare its private profile: {e}");
            return;
        }
        launch(LaunchOptions {
            private: true,
            private_dir: Some(private_dir),
            start_url: args.start_url,
        });
    } else {
        cleanup_stale_private(&private_root);
        launch(LaunchOptions {
            private: false,
            private_dir: None,
            start_url: args.start_url,
        });
    }
}

fn launch(options: LaunchOptions) {
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(APP_NAME)
        .with_decorations(false)
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([960.0, 620.0])
        .with_icon(Arc::new(theme::window_icon()));

    let native_options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    let result = eframe::run_native(
        APP_NAME,
        native_options,
        Box::new(move |cc| Ok(Box::new(BrowserApp::new(cc, options)))),
    );
    if let Err(error) = result {
        eprintln!("Vesper could not start: {error}");
    }
}
