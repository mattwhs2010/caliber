//! Small tokenizers for HTML, CSS and JavaScript.
//!
//! They scan bytes and only ever start or end a span on an ASCII character (or the
//! end of the text), so every span is a valid `str` range even in text with
//! accents or emoji. Unfinished code (an open string or comment) colors to the end
//! of the line or text instead of failing.

use std::ops::Range;

use super::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Comment,
    String,
    Keyword,
    Number,
    /// HTML tag names and their angle brackets.
    Tag,
    /// HTML attribute names.
    Attribute,
    /// CSS property names.
    Property,
    /// CSS selectors.
    Selector,
    /// CSS at-rules such as `@media`.
    AtRule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub token: Token,
}

/// Colored spans of `text`, sorted and not overlapping. Text outside every span
/// uses the normal text color.
pub fn highlight(language: Language, text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    match language {
        Language::Html => html(text, 0, &mut out),
        Language::Css => css(text, 0, &mut out),
        Language::JavaScript => js(text, 0, &mut out),
        _ => {}
    }
    out
}

fn push(out: &mut Vec<Span>, start: usize, end: usize, token: Token) {
    if end > start {
        out.push(Span {
            range: start..end,
            token,
        });
    }
}

fn starts_with_at(b: &[u8], i: usize, pat: &[u8]) -> bool {
    b.get(i..i + pat.len()) == Some(pat)
}

/// Index of the first `pat` at or after `from`.
fn find(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    (from..=b.len().saturating_sub(pat.len())).find(|&i| starts_with_at(b, i, pat))
}

/// Like [`find`], ignoring ASCII case. `pat` must be lowercase.
fn find_ignore_case(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    (from..=b.len().saturating_sub(pat.len())).find(|&i| {
        b.get(i..i + pat.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(pat))
    })
}

fn line_end(b: &[u8], from: usize) -> usize {
    b[from..]
        .iter()
        .position(|&c| c == b'\n')
        .map_or(b.len(), |p| from + p)
}

/// End of a block comment starting at `from` (which points at `/*`).
fn block_comment_end(b: &[u8], from: usize) -> usize {
    find(b, from + 2, b"*/").map_or(b.len(), |p| p + 2)
}

/// End of a string starting at `from` (which points at the quote). A string that
/// is not closed ends at the end of its line, or for `multiline` at the end of text.
fn string_end(b: &[u8], from: usize, multiline: bool) -> usize {
    let quote = b[from];
    let mut j = from + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            c if c == quote => return j + 1,
            b'\n' if !multiline => return j,
            _ => j += 1,
        }
    }
    b.len()
}

// ----------------------------------------------------------------------------
// JavaScript

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

fn is_js_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'$'
}

fn is_js_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

fn js(text: &str, base: usize, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if c == b'/' && next == Some(b'/') {
            let end = line_end(b, i);
            push(out, base + i, base + end, Token::Comment);
            i = end;
        } else if c == b'/' && next == Some(b'*') {
            let end = block_comment_end(b, i);
            push(out, base + i, base + end, Token::Comment);
            i = end;
        } else if matches!(c, b'"' | b'\'' | b'`') {
            let end = string_end(b, i, c == b'`');
            push(out, base + i, base + end, Token::String);
            i = end;
        } else if c.is_ascii_digit() || (c == b'.' && next.is_some_and(|n| n.is_ascii_digit())) {
            // Covers 42, 3.14, 0xFF, 1e9, 1_000 and 10n.
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') {
                j += 1;
            }
            push(out, base + i, base + j, Token::Number);
            i = j;
        } else if is_js_ident_start(c) {
            let mut j = i + 1;
            while j < b.len() && is_js_ident(b[j]) {
                j += 1;
            }
            // `obj.default` is a property, not the keyword.
            let after_dot = i > 0 && b[i - 1] == b'.';
            if !after_dot && JS_KEYWORDS.contains(&&text[i..j]) {
                push(out, base + i, base + j, Token::Keyword);
            }
            i = j;
        } else {
            i += 1;
        }
    }
}

// ----------------------------------------------------------------------------
// CSS

fn is_css_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_'
}

fn css(text: &str, base: usize, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || matches!(c, b'{' | b'}' | b';') {
            i += 1;
            continue;
        }
        if starts_with_at(b, i, b"/*") {
            let end = block_comment_end(b, i);
            push(out, base + i, base + end, Token::Comment);
            i = end;
            continue;
        }
        // A statement runs to the next `;`, `{` or `}`. One that opens a block is a
        // selector or at-rule (`a:hover {`, `@media (...) {`); anything else is a
        // declaration (`color: red;`) or a statement at-rule (`@import "x";`).
        let end = css_statement_end(b, i);
        if b.get(end) == Some(&b'{') {
            css_selector(b, i, end, base, out);
        } else {
            css_declaration(b, i, end, base, out);
        }
        i = end;
    }
}

fn css_statement_end(b: &[u8], from: usize) -> usize {
    let mut j = from;
    let mut parens = 0usize;
    while j < b.len() {
        match b[j] {
            b'"' | b'\'' => j = string_end(b, j, false),
            b'/' if b.get(j + 1) == Some(&b'*') => j = block_comment_end(b, j),
            b'(' => {
                parens += 1;
                j += 1;
            }
            b')' => {
                parens = parens.saturating_sub(1);
                j += 1;
            }
            b';' | b'{' | b'}' if parens == 0 => return j,
            _ => j += 1,
        }
    }
    b.len()
}

fn css_selector(b: &[u8], start: usize, end: usize, base: usize, out: &mut Vec<Span>) {
    let mut j = start;
    while j < end {
        let c = b[j];
        if c.is_ascii_whitespace() {
            j += 1;
        } else if starts_with_at(b, j, b"/*") {
            let e = block_comment_end(b, j).min(end);
            push(out, base + j, base + e, Token::Comment);
            j = e;
        } else if c == b'"' || c == b'\'' {
            let e = string_end(b, j, false).min(end);
            push(out, base + j, base + e, Token::String);
            j = e;
        } else if c == b'@' {
            let mut e = j + 1;
            while e < end && is_css_ident(b[e]) {
                e += 1;
            }
            push(out, base + j, base + e, Token::AtRule);
            // The rest of an at-rule's prelude reads like values: (min-width: 600px).
            css_values(b, e, end, base, out);
            return;
        } else {
            let mut e = j + 1;
            while e < end
                && !b[e].is_ascii_whitespace()
                && !matches!(b[e], b'"' | b'\'')
                && !starts_with_at(b, e, b"/*")
            {
                e += 1;
            }
            push(out, base + j, base + e, Token::Selector);
            j = e;
        }
    }
}

fn css_declaration(b: &[u8], start: usize, end: usize, base: usize, out: &mut Vec<Span>) {
    let mut j = start;
    while j < end && b[j].is_ascii_whitespace() {
        j += 1;
    }
    if b.get(j) == Some(&b'@') {
        let mut e = j + 1;
        while e < end && is_css_ident(b[e]) {
            e += 1;
        }
        push(out, base + j, base + e, Token::AtRule);
        css_values(b, e, end, base, out);
        return;
    }
    // `name: value`. Without a colon there is no property to color.
    let Some(colon) = (j..end).find(|&k| b[k] == b':') else {
        css_values(b, j, end, base, out);
        return;
    };
    let mut name_end = colon;
    while name_end > j && b[name_end - 1].is_ascii_whitespace() {
        name_end -= 1;
    }
    push(out, base + j, base + name_end, Token::Property);
    css_values(b, colon + 1, end, base, out);
}

fn css_values(b: &[u8], start: usize, end: usize, base: usize, out: &mut Vec<Span>) {
    let mut j = start;
    while j < end {
        let c = b[j];
        let next = b.get(j + 1).copied().filter(|_| j + 1 < end);
        if starts_with_at(b, j, b"/*") {
            let e = block_comment_end(b, j).min(end);
            push(out, base + j, base + e, Token::Comment);
            j = e;
        } else if c == b'"' || c == b'\'' {
            let e = string_end(b, j, false).min(end);
            push(out, base + j, base + e, Token::String);
            j = e;
        } else if c == b'#' && next.is_some_and(|n| n.is_ascii_alphanumeric()) {
            // Hex colors: #fff, #1e90ff.
            let mut e = j + 1;
            while e < end && b[e].is_ascii_alphanumeric() {
                e += 1;
            }
            push(out, base + j, base + e, Token::Number);
            j = e;
        } else if c.is_ascii_digit()
            || (matches!(c, b'.' | b'-' | b'+') && next.is_some_and(|n| n.is_ascii_digit()))
        {
            // Numbers with units: 12px, 1.5em, -2rem, 50%.
            let mut e = j + 1;
            while e < end && (b[e].is_ascii_alphanumeric() || matches!(b[e], b'.' | b'%')) {
                e += 1;
            }
            push(out, base + j, base + e, Token::Number);
            j = e;
        } else if c == b'!' && next.is_some_and(|n| n.is_ascii_alphabetic()) {
            let mut e = j + 1;
            while e < end && b[e].is_ascii_alphabetic() {
                e += 1;
            }
            push(out, base + j, base + e, Token::Keyword);
            j = e;
        } else if is_css_ident(c) {
            // Skip whole words, so the 1 in `h1` or `grid-area-2` is not a number.
            while j < end && is_css_ident(b[j]) {
                j += 1;
            }
        } else {
            j += 1;
        }
    }
}

// ----------------------------------------------------------------------------
// HTML

fn html(text: &str, base: usize, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if starts_with_at(b, i, b"<!--") {
            let end = find(b, i + 4, b"-->").map_or(b.len(), |p| p + 3);
            push(out, base + i, base + end, Token::Comment);
            i = end;
        } else if c == b'<'
            && next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, b'/' | b'!' | b'?'))
        {
            let tag = html_tag(b, i, base, out);
            i = tag.end;
            // Color the code inside <script> and <style> with its own language.
            let embedded = if tag.closing || tag.self_closing {
                None
            } else if tag.name.eq_ignore_ascii_case(b"script") {
                Some((b"</script".as_slice(), Language::JavaScript))
            } else if tag.name.eq_ignore_ascii_case(b"style") {
                Some((b"</style".as_slice(), Language::Css))
            } else {
                None
            };
            if let Some((close, language)) = embedded {
                let content_end = find_ignore_case(b, i, close).unwrap_or(b.len());
                let content = &text[i..content_end];
                match language {
                    Language::Css => css(content, base + i, out),
                    _ => js(content, base + i, out),
                }
                i = content_end;
            }
        } else if c == b'&' {
            // Character references: &amp; &#169; &#x1F600;
            let mut e = i + 1;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b[e] == b'#') {
                e += 1;
            }
            if e > i + 1 && b.get(e) == Some(&b';') {
                push(out, base + i, base + e + 1, Token::Keyword);
                i = e + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
}

struct HtmlTag<'a> {
    name: &'a [u8],
    closing: bool,
    self_closing: bool,
    end: usize,
}

/// Colors one tag starting at `start` (a `<`) and returns where it ends.
fn html_tag<'a>(b: &'a [u8], start: usize, base: usize, out: &mut Vec<Span>) -> HtmlTag<'a> {
    let mut j = start + 1;
    let closing = b.get(j) == Some(&b'/');
    if closing {
        j += 1;
    }
    let name_start = j;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b':' | b'!' | b'?'))
    {
        j += 1;
    }
    let name = &b[name_start..j];
    push(out, base + start, base + j, Token::Tag);

    let mut self_closing = false;
    while j < b.len() {
        let c = b[j];
        if c.is_ascii_whitespace() {
            j += 1;
        } else if c == b'>' {
            push(out, base + j, base + j + 1, Token::Tag);
            j += 1;
            break;
        } else if c == b'/' && b.get(j + 1) == Some(&b'>') {
            push(out, base + j, base + j + 2, Token::Tag);
            j += 2;
            self_closing = true;
            break;
        } else if c == b'<' {
            // An unfinished tag; let the caller carry on from the next one.
            break;
        } else if c == b'"' || c == b'\'' {
            let e = string_end(b, j, true);
            push(out, base + j, base + e, Token::String);
            j = e;
        } else if c == b'=' {
            j += 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            match b.get(j) {
                Some(b'"' | b'\'') => {
                    let e = string_end(b, j, true);
                    push(out, base + j, base + e, Token::String);
                    j = e;
                }
                _ => {
                    // Unquoted value: <input value=yes>
                    let mut e = j;
                    while e < b.len() && !b[e].is_ascii_whitespace() && b[e] != b'>' {
                        e += 1;
                    }
                    push(out, base + j, base + e, Token::String);
                    j = e;
                }
            }
        } else {
            let mut e = j + 1;
            while e < b.len()
                && !b[e].is_ascii_whitespace()
                && !matches!(b[e], b'=' | b'>' | b'<' | b'"' | b'\'')
                && !(b[e] == b'/' && b.get(e + 1) == Some(&b'>'))
            {
                e += 1;
            }
            push(out, base + j, base + e, Token::Attribute);
            j = e;
        }
    }
    HtmlTag {
        name,
        closing,
        self_closing,
        end: j,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(language: Language, text: &str) -> Vec<(&str, Token)> {
        highlight(language, text)
            .into_iter()
            .map(|s| (&text[s.range], s.token))
            .collect()
    }

    /// Spans must be in order, not overlap, and fall on character boundaries.
    fn assert_valid(language: Language, text: &str) {
        let spans = highlight(language, text);
        let mut last = 0;
        for s in &spans {
            assert!(
                s.range.start >= last,
                "{language:?} overlap in {text:?}: {spans:?}"
            );
            assert!(s.range.start < s.range.end && s.range.end <= text.len());
            assert!(text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end));
            last = s.range.end;
        }
    }

    #[test]
    fn javascript() {
        use Token::*;
        let t = tokens(
            Language::JavaScript,
            "const n = 0x1F; // hi\nlet s = 'a\\'b' + `x${y}`; /* c */ obj.default = null;",
        );
        assert_eq!(
            t,
            [
                ("const", Keyword),
                ("0x1F", Number),
                ("// hi", Comment),
                ("let", Keyword),
                ("'a\\'b'", String),
                ("`x${y}`", String),
                ("/* c */", Comment),
                ("null", Keyword),
            ]
        );
    }

    #[test]
    fn css_rules_declarations_and_at_rules() {
        use Token::*;
        let t = tokens(
            Language::Css,
            "/* x */\n@media (min-width: 600px) {\n  a:hover, .nav > li { color: #1e90ff; margin: -2px 1.5em !important }\n}\n@import \"theme.css\";",
        );
        assert_eq!(
            t,
            [
                ("/* x */", Comment),
                ("@media", AtRule),
                ("600px", Number),
                ("a:hover,", Selector),
                (".nav", Selector),
                (">", Selector),
                ("li", Selector),
                ("color", Property),
                ("#1e90ff", Number),
                ("margin", Property),
                ("-2px", Number),
                ("1.5em", Number),
                ("!important", Keyword),
                ("@import", AtRule),
                ("\"theme.css\"", String),
            ]
        );
    }

    #[test]
    fn css_word_digits_are_not_numbers() {
        let t = tokens(Language::Css, "h1 { grid-area: area2; }");
        assert_eq!(t, [("h1", Token::Selector), ("grid-area", Token::Property)]);
    }

    #[test]
    fn html_tags_attributes_and_embedded_code() {
        use Token::*;
        let t = tokens(
            Language::Html,
            "<!-- c --><a href=\"/x\" hidden>Tom &amp; Jerry</a><br/>\n<style>p { color: red }</style><script>let x = 1;</script>",
        );
        assert_eq!(
            t,
            [
                ("<!-- c -->", Comment),
                ("<a", Tag),
                ("href", Attribute),
                ("\"/x\"", String),
                ("hidden", Attribute),
                (">", Tag),
                ("&amp;", Keyword),
                ("</a", Tag),
                (">", Tag),
                ("<br", Tag),
                ("/>", Tag),
                ("<style", Tag),
                (">", Tag),
                ("p", Selector),
                ("color", Property),
                ("</style", Tag),
                (">", Tag),
                ("<script", Tag),
                (">", Tag),
                ("let", Keyword),
                ("1", Number),
                ("</script", Tag),
                (">", Tag),
            ]
        );
    }

    #[test]
    fn less_than_in_text_is_not_a_tag() {
        assert!(tokens(Language::Html, "if a < b and 3 <= 4").is_empty());
    }

    #[test]
    fn every_prefix_of_unfinished_code_is_valid() {
        let samples = [
            (
                Language::Html,
                "<!DOCTYPE html><p class='é'>Ünïcode 🎉 &copy;<script>const s = \"🙂\"; /* x</script><style>a{color:#fff}</style><!-- open",
            ),
            (
                Language::Css,
                "@font-face { src: url(\"a;b\") } .é::after { content: \"→\"; width: calc(100% - 2px) } /* open",
            ),
            (
                Language::JavaScript,
                "let é = `multi\nline ${1}` + 'open\nconst n = .5e3; obj.if; // ✓\n/* open",
            ),
        ];
        for (language, sample) in samples {
            for (i, _) in sample.char_indices().chain([(sample.len(), ' ')]) {
                assert_valid(language, &sample[..i]);
            }
        }
    }
}
