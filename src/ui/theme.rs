use eframe::egui;

use crate::configuration::ThemeMode;

/// Sets the theme. System follows the operating system's light or dark setting,
/// including when it changes while Caliber is open.
pub fn apply(ctx: &egui::Context, mode: ThemeMode) {
    ctx.set_theme(match mode {
        ThemeMode::Dark => egui::ThemePreference::Dark,
        ThemeMode::Light => egui::ThemePreference::Light,
        ThemeMode::System => egui::ThemePreference::System,
    });
}
