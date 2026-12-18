//! Language detection by file extension, and light syntax coloring for HTML, CSS
//! and JavaScript. The tokenizers are small and forgiving on purpose: they color
//! comments, strings, keywords, numbers, tags and properties, and never fail on
//! half-typed code.

mod tokenize;

use std::ops::Range;

use eframe::egui;

pub use tokenize::{highlight, Span, Token};

/// Files larger than this are shown without colors, to keep typing smooth.
pub const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;

/// What to draw over the plain text of a document.
#[derive(Default)]
pub struct Highlights {
    /// Code colors. Empty for languages Caliber does not color.
    pub spans: Vec<Span>,
    /// Web links (http:// and https://), underlined in every kind of file.
    pub links: Vec<Range<usize>>,
}

/// Remembers the highlights of the last text it saw, so an unchanged document is
/// not scanned again every frame.
#[derive(Default)]
pub struct Highlighter {
    cache: Option<(u64, Language, Highlights)>,
}

impl Highlighter {
    /// Highlights for `text`. `key` must change whenever the text does (the
    /// document revision), so unchanged text is not scanned again.
    pub fn highlights(&mut self, key: u64, language: Language, text: &str) -> &Highlights {
        static EMPTY: Highlights = Highlights {
            spans: Vec::new(),
            links: Vec::new(),
        };
        if text.len() > MAX_HIGHLIGHT_BYTES {
            return &EMPTY;
        }
        let fresh = matches!(&self.cache, Some((k, l, _)) if *k == key && *l == language);
        if !fresh {
            let spans = if language.has_highlighting() {
                highlight(language, text)
            } else {
                Vec::new()
            };
            let links = find_links(text);
            self.cache = Some((key, language, Highlights { spans, links }));
        }
        &self.cache.as_ref().expect("just filled").2
    }
}

/// Byte ranges of http:// and https:// links. A link ends at whitespace, a quote
/// or a bracket, and trailing punctuation such as a full stop is left out.
pub fn find_links(text: &str) -> Vec<Range<usize>> {
    let b = text.as_bytes();
    let mut links = Vec::new();
    let mut from = 0;
    while let Some(pos) = text[from..].find("http") {
        let start = from + pos;
        let rest = &b[start..];
        let scheme = if rest.starts_with(b"https://") {
            8
        } else if rest.starts_with(b"http://") {
            7
        } else {
            from = start + 4;
            continue;
        };
        // "xhttp://" is not a link start.
        let word_before = start > 0 && b[start - 1].is_ascii_alphanumeric();
        let mut end = start + scheme;
        while end < b.len()
            && !b[end].is_ascii_whitespace()
            && !matches!(
                b[end],
                b'"' | b'\'' | b'`' | b'<' | b'>' | b'(' | b')' | b'[' | b']' | b'{' | b'}'
            )
        {
            end += 1;
        }
        while end > start + scheme && matches!(b[end - 1], b'.' | b',' | b';' | b':' | b'!' | b'?')
        {
            end -= 1;
        }
        // Non-ASCII bytes are kept whole: `end` only stops on ASCII bytes.
        if !word_before && end > start + scheme {
            links.push(start..end);
        }
        from = end.max(start + scheme);
    }
    links
}

/// The color, and whether to draw in bold, for a token in the dark or light theme.
pub fn token_style(token: Token, dark: bool) -> (egui::Color32, bool) {
    use egui::Color32 as C;
    let rgb = |r, g, b| C::from_rgb(r, g, b);
    let (color, bold) = match (token, dark) {
        (Token::Comment, true) => (rgb(118, 160, 100), false),
        (Token::Comment, false) => (rgb(60, 128, 60), false),
        (Token::String, true) => (rgb(214, 157, 133), false),
        (Token::String, false) => (rgb(163, 21, 21), false),
        (Token::Keyword, true) => (rgb(98, 160, 234), true),
        (Token::Keyword, false) => (rgb(0, 70, 200), true),
        (Token::Number, true) => (rgb(181, 206, 168), false),
        (Token::Number, false) => (rgb(9, 128, 88), false),
        (Token::Tag, true) => (rgb(98, 160, 234), true),
        (Token::Tag, false) => (rgb(128, 0, 0), true),
        (Token::Attribute, true) => (rgb(156, 220, 254), false),
        (Token::Attribute, false) => (rgb(200, 60, 40), false),
        (Token::Property, true) => (rgb(156, 220, 254), false),
        (Token::Property, false) => (rgb(4, 81, 165), false),
        (Token::Selector, true) => (rgb(215, 186, 125), false),
        (Token::Selector, false) => (rgb(128, 0, 0), false),
        (Token::AtRule, true) => (rgb(197, 134, 192), true),
        (Token::AtRule, false) => (rgb(160, 0, 200), true),
    };
    (color, bold)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    PlainText,
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Json,
    Toml,
    Yaml,
    Markdown,
    Html,
    Css,
    Sql,
    PowerShell,
    Shell,
    Xml,
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Language::PlainText => "Plain Text",
            Language::Rust => "Rust",
            Language::Python => "Python",
            Language::JavaScript => "JavaScript",
            Language::TypeScript => "TypeScript",
            Language::Json => "JSON",
            Language::Toml => "TOML",
            Language::Yaml => "YAML",
            Language::Markdown => "Markdown",
            Language::Html => "HTML",
            Language::Css => "CSS",
            Language::Sql => "SQL",
            Language::PowerShell => "PowerShell",
            Language::Shell => "Shell",
            Language::Xml => "XML",
        }
    }

    /// Whether Caliber colors this language.
    pub fn has_highlighting(self) -> bool {
        matches!(self, Language::Html | Language::Css | Language::JavaScript)
    }

    pub fn from_path(path: &std::path::Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "rs" => Language::Rust,
            "py" => Language::Python,
            "js" | "mjs" | "cjs" => Language::JavaScript,
            "ts" | "tsx" => Language::TypeScript,
            "json" => Language::Json,
            "toml" => Language::Toml,
            "yml" | "yaml" => Language::Yaml,
            "md" | "markdown" => Language::Markdown,
            "html" | "htm" => Language::Html,
            "css" => Language::Css,
            "sql" => Language::Sql,
            "ps1" | "psm1" => Language::PowerShell,
            "sh" | "bash" | "zsh" => Language::Shell,
            "xml" | "svg" => Language::Xml,
            _ => Language::PlainText,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(text: &str) -> Vec<&str> {
        find_links(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn finds_links_and_trims_punctuation() {
        assert_eq!(
            links("See https://example.com/a?b=1. Or (http://x.org/é), not xhttp://no."),
            ["https://example.com/a?b=1", "http://x.org/é"]
        );
        assert_eq!(links("<a href=\"https://a.b/c\">"), ["https://a.b/c"]);
        assert!(links("http:// and https://").is_empty());
    }
}
