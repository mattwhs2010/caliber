//! Editor fonts. Six free fonts (SIL Open Font License, see assets/fonts) are
//! built into the app: three for writing and three for code, each with a bold face
//! for keywords and tags.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
// Names written to config.toml. Changing one resets that choice for everyone who
// saved it, so add an alias instead.
pub enum EditorFont {
    #[default]
    #[serde(rename = "source-sans")]
    SourceSans,
    #[serde(rename = "source-serif")]
    SourceSerif,
    #[serde(rename = "atkinson-hyperlegible")]
    AtkinsonHyperlegible,
    // Development builds saved "jet-brains-mono".
    #[serde(rename = "jetbrains-mono", alias = "jet-brains-mono")]
    JetBrainsMono,
    #[serde(rename = "fira-code")]
    FiraCode,
    #[serde(rename = "source-code-pro")]
    SourceCodePro,
    /// egui's own monospace font (Hack). It has no bold face.
    #[serde(rename = "hack")]
    BuiltIn,
}

impl EditorFont {
    /// Fonts for prose, in menu order.
    pub const WRITING: [EditorFont; 3] = [
        EditorFont::SourceSans,
        EditorFont::SourceSerif,
        EditorFont::AtkinsonHyperlegible,
    ];

    /// Fixed-width fonts, where every character is the same width so code and
    /// tables line up.
    pub const CODE: [EditorFont; 4] = [
        EditorFont::JetBrainsMono,
        EditorFont::FiraCode,
        EditorFont::SourceCodePro,
        EditorFont::BuiltIn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EditorFont::SourceSans => "Source Sans 3",
            EditorFont::SourceSerif => "Source Serif 4",
            EditorFont::AtkinsonHyperlegible => "Atkinson Hyperlegible",
            EditorFont::JetBrainsMono => "JetBrains Mono",
            EditorFont::FiraCode => "Fira Code",
            EditorFont::SourceCodePro => "Source Code Pro",
            EditorFont::BuiltIn => "Hack (no bold)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            EditorFont::SourceSans => "Clean sans-serif for everyday writing",
            EditorFont::SourceSerif => "Book-style serif for long reading",
            EditorFont::AtkinsonHyperlegible => {
                "Designed for low vision: letters that are hard to mix up"
            }
            EditorFont::JetBrainsMono => "Fixed-width, made for code",
            EditorFont::FiraCode => "Fixed-width, made for code",
            EditorFont::SourceCodePro => "Fixed-width, made for code",
            EditorFont::BuiltIn => "Caliber's original font, fixed-width, no bold",
        }
    }

    /// The family names this font is registered under: regular, then bold.
    fn families(self) -> Option<(&'static str, &'static str)> {
        match self {
            EditorFont::SourceSans => Some(("source-sans", "source-sans-bold")),
            EditorFont::SourceSerif => Some(("source-serif", "source-serif-bold")),
            EditorFont::AtkinsonHyperlegible => Some(("atkinson", "atkinson-bold")),
            EditorFont::JetBrainsMono => Some(("jetbrains-mono", "jetbrains-mono-bold")),
            EditorFont::FiraCode => Some(("fira-code", "fira-code-bold")),
            EditorFont::SourceCodePro => Some(("source-code-pro", "source-code-pro-bold")),
            EditorFont::BuiltIn => None,
        }
    }

    /// Regular and bold font ids at `size`. Without a bold face both are the same.
    pub fn ids(self, size: f32) -> (FontId, FontId) {
        match self.families() {
            None => {
                let id = FontId::monospace(size);
                (id.clone(), id)
            }
            Some((regular, bold)) => (
                FontId::new(size, FontFamily::Name(regular.into())),
                FontId::new(size, FontFamily::Name(bold.into())),
            ),
        }
    }
}

macro_rules! font_file {
    ($name:literal, $file:literal) => {
        ($name, include_bytes!(concat!("../../assets/fonts/", $file)))
    };
}

const FONT_FILES: [(&str, &[u8]); 12] = [
    font_file!("source-sans", "SourceSans3-Regular.ttf"),
    font_file!("source-sans-bold", "SourceSans3-Bold.ttf"),
    font_file!("source-serif", "SourceSerif4-Regular.ttf"),
    font_file!("source-serif-bold", "SourceSerif4-Bold.ttf"),
    font_file!("atkinson", "AtkinsonHyperlegible-Regular.ttf"),
    font_file!("atkinson-bold", "AtkinsonHyperlegible-Bold.ttf"),
    font_file!("jetbrains-mono", "JetBrainsMono-Regular.ttf"),
    font_file!("jetbrains-mono-bold", "JetBrainsMono-Bold.ttf"),
    font_file!("fira-code", "FiraCode-Regular.ttf"),
    font_file!("fira-code-bold", "FiraCode-Bold.ttf"),
    font_file!("source-code-pro", "SourceCodePro-Regular.ttf"),
    font_file!("source-code-pro-bold", "SourceCodePro-Bold.ttf"),
];

/// Registers the bundled fonts with egui. Each gets its own family, followed by
/// egui's monospace fonts so characters it lacks (emoji, symbols) still show.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in FONT_FILES {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
        let mut family = vec![name.to_owned()];
        family.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Saved {
        font: EditorFont,
    }

    #[test]
    fn saved_names_are_stable() {
        let names = [
            (EditorFont::SourceSans, "source-sans"),
            (EditorFont::SourceSerif, "source-serif"),
            (EditorFont::AtkinsonHyperlegible, "atkinson-hyperlegible"),
            (EditorFont::JetBrainsMono, "jetbrains-mono"),
            (EditorFont::FiraCode, "fira-code"),
            (EditorFont::SourceCodePro, "source-code-pro"),
            (EditorFont::BuiltIn, "hack"),
        ];
        for (font, name) in names {
            let text = toml::to_string(&Saved { font }).unwrap();
            assert_eq!(text.trim(), format!("font = \"{name}\""));
            assert_eq!(toml::from_str::<Saved>(&text).unwrap().font, font);
        }
        let old: Saved = toml::from_str("font = \"jet-brains-mono\"").unwrap();
        assert_eq!(old.font, EditorFont::JetBrainsMono);
    }
}
