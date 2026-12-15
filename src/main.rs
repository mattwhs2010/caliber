#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]
#![forbid(unsafe_code)]

mod app;
mod configuration;
mod editor;
mod filesystem;
mod highlighting;
mod security;
mod ui;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    // args_os: file names on Linux are not always valid UTF-8, and args() would panic.
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([520.0, 360.0])
            // Lets Linux desktops match the window to caliber.desktop.
            .with_app_id("caliber"),
        // winit's default macOS menu binds Cmd+Q to an immediate terminate, which
        // would skip the unsaved-changes prompt. Without it, Cmd+Q reaches the app.
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };

    eframe::run_native(
        "Caliber",
        options,
        Box::new(|cc| Ok(Box::new(app::TextEditorApp::new(cc, initial_path)))),
    )
}
