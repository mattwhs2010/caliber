use eframe::egui;

use crate::configuration::ThemeMode;

pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
    match mode {
        ThemeMode::Dark => ctx.set_visuals(egui::Visuals::dark()),
        ThemeMode::Light => ctx.set_visuals(egui::Visuals::light()),
        ThemeMode::System => {
            // Best-effort system default. egui does not expose a single cross-platform
            // "follow OS theme" API here, so we default to light unless the current
            // visuals are already dark (preserving a dark startup default where present).
            let current_dark = ctx.style().visuals.dark_mode;
            if current_dark {
                ctx.set_visuals(egui::Visuals::dark());
            } else {
                ctx.set_visuals(egui::Visuals::light());
            }
        }
    }
}
