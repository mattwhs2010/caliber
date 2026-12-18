//! Find and replace over a document's text. Works on byte ranges of the LF-normalized
//! text, the same text the editor shows.

use std::ops::Range;

use regex::{Regex, RegexBuilder};

/// Matches beyond this many are not collected, so a search for "e" in a huge file
/// stays responsive. Replace All is not limited.
pub const MAX_MATCHES: usize = 100_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
}

#[derive(Debug, Clone)]
pub struct Query {
    regex: Regex,
    /// In regex mode the replacement may use $1, ${name}, \n and \t.
    expand: bool,
}

impl Query {
    /// Compiles a search. The pattern must not be empty.
    pub fn new(pattern: &str, options: SearchOptions) -> Result<Self, String> {
        if pattern.is_empty() {
            return Err("Nothing to find.".into());
        }
        let mut source = if options.regex {
            pattern.to_owned()
        } else {
            regex::escape(pattern)
        };
        if options.whole_word {
            // Half boundaries: no word character just outside the match, which also
            // works for patterns that start or end with punctuation.
            source = format!(r"\b{{start-half}}(?:{source})\b{{end-half}}");
        }
        let regex = RegexBuilder::new(&source)
            .case_insensitive(!options.match_case)
            .multi_line(true)
            .size_limit(32 * 1024 * 1024)
            .build()
            .map_err(|e| match e {
                regex::Error::Syntax(msg) => {
                    // The last line of the message says what is wrong.
                    let reason = msg.lines().last().unwrap_or("").trim();
                    let reason = reason.strip_prefix("error: ").unwrap_or(reason);
                    format!("Invalid pattern: {reason}")
                }
                regex::Error::CompiledTooBig(_) => "Pattern is too large.".to_owned(),
                _ => "Invalid pattern.".to_owned(),
            })?;
        Ok(Self {
            regex,
            expand: options.regex,
        })
    }

    /// Every match, in order, up to [`MAX_MATCHES`]. Empty matches (from patterns
    /// such as `^`) are included.
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.regex
            .find_iter(text)
            .take(MAX_MATCHES)
            .map(|m| m.range())
            .collect()
    }

    /// The text that would replace the match at `range`, or None if `range` is not a
    /// match of this query in `text`.
    pub fn replacement_for(
        &self,
        text: &str,
        range: Range<usize>,
        replacement: &str,
    ) -> Option<String> {
        // Searching from the match start keeps the text before it visible to \b and ^.
        let caps = self.regex.captures_at(text, range.start)?;
        if caps.get(0)?.range() != range {
            return None;
        }
        if !self.expand {
            return Some(replacement.to_owned());
        }
        let mut out = String::new();
        caps.expand(&unescape(replacement), &mut out);
        Some(out)
    }

    /// Replaces every match. Returns the new text and the number of replacements.
    pub fn replace_all(&self, text: &str, replacement: &str) -> (String, usize) {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut count = 0;
        if self.expand {
            let replacement = unescape(replacement);
            for caps in self.regex.captures_iter(text) {
                let m = caps.get(0).expect("group 0 always matches");
                out.push_str(&text[last..m.start()]);
                caps.expand(&replacement, &mut out);
                last = m.end();
                count += 1;
            }
        } else {
            for m in self.regex.find_iter(text) {
                out.push_str(&text[last..m.start()]);
                out.push_str(replacement);
                last = m.end();
                count += 1;
            }
        }
        out.push_str(&text[last..]);
        (out, count)
    }
}

/// Turns \n, \t and \\ in a regex replacement into the characters they name. Other
/// backslashes are kept as typed.
fn unescape(replacement: &str) -> String {
    let mut out = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Where a Find Next or Find Previous starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepFrom {
    /// The match shown as current, by its index in the match list.
    Match(usize),
    /// The editor selection, as byte offsets. Next looks at or after `end`, previous
    /// before `start`; an empty selection is the cursor.
    Selection { start: usize, end: usize },
}

/// The match to go to and whether the search wrapped past the end (or start).
pub fn step(matches: &[Range<usize>], from: StepFrom, forward: bool) -> Option<(usize, bool)> {
    let last = matches.len().checked_sub(1)?;
    let found = match (from, forward) {
        (StepFrom::Match(i), true) => (i < last).then(|| i + 1),
        (StepFrom::Match(i), false) => i.checked_sub(1),
        (StepFrom::Selection { end, .. }, true) => matches.iter().position(|m| m.start >= end),
        (StepFrom::Selection { start, .. }, false) => matches.iter().rposition(|m| m.start < start),
    };
    Some(match found {
        Some(i) => (i, false),
        None if forward => (0, true),
        None => (last, true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(match_case: bool, whole_word: bool, regex: bool) -> SearchOptions {
        SearchOptions {
            match_case,
            whole_word,
            regex,
        }
    }

    fn found<'a>(text: &'a str, pattern: &str, o: SearchOptions) -> Vec<&'a str> {
        let q = Query::new(pattern, o).unwrap();
        q.find_all(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn literal_ignores_case_by_default_and_escapes_metacharacters() {
        let text = "Foo foo FOO f.o";
        assert_eq!(
            found(text, "foo", opts(false, false, false)),
            ["Foo", "foo", "FOO"]
        );
        assert_eq!(found(text, "foo", opts(true, false, false)), ["foo"]);
        assert_eq!(found(text, "f.o", opts(false, false, false)), ["f.o"]);
    }

    #[test]
    fn whole_word_handles_punctuation_edges() {
        let text = "cat concat cat_ -x a-x";
        assert_eq!(found(text, "cat", opts(false, true, false)), ["cat"]);
        // "-x" starts with punctuation: a plain \b would reject the one after a space,
        // and the one glued to "a" is part of a longer word.
        let q = Query::new("-x", opts(false, true, false)).unwrap();
        assert_eq!(q.find_all(text), [16..18]);
    }

    #[test]
    fn regex_lines_and_captures() {
        let text = "a1\nb2\nc3";
        assert_eq!(
            found(text, r"^\w", opts(false, false, true)),
            ["a", "b", "c"]
        );
        let q = Query::new(r"(\w)(\d)", opts(false, false, true)).unwrap();
        assert_eq!(q.replace_all(text, "$2$1").0, "1a\n2b\n3c");
        assert_eq!(q.replace_all(text, r"${1}\t").0, "a\t\nb\t\nc\t");
    }

    #[test]
    fn literal_replacement_is_not_expanded() {
        let q = Query::new("x", opts(false, false, false)).unwrap();
        assert_eq!(q.replace_all("x x", r"$0\n"), (r"$0\n $0\n".to_owned(), 2));
    }

    #[test]
    fn invalid_regex_is_an_error_message() {
        let err = Query::new("(", opts(false, false, true)).unwrap_err();
        assert!(err.starts_with("Invalid pattern"), "{err}");
        assert!(Query::new("", SearchOptions::default()).is_err());
    }

    #[test]
    fn replacement_for_checks_the_range_is_a_match() {
        let text = "one two one";
        let q = Query::new("one", opts(false, true, false)).unwrap();
        assert_eq!(q.replacement_for(text, 8..11, "1").as_deref(), Some("1"));
        assert_eq!(q.replacement_for(text, 4..7, "1"), None);
        // Whole word must still see the text before the match.
        assert_eq!(q.replacement_for("xone", 1..4, "1"), None);
    }

    #[test]
    fn non_ascii_text_uses_byte_ranges() {
        let text = "héllo HÉLLO";
        let q = Query::new("héllo", SearchOptions::default()).unwrap();
        assert_eq!(q.find_all(text), [0..6, 7..13]);
    }

    #[test]
    fn step_moves_and_wraps() {
        let m = [2..4, 6..8, 10..12];
        let sel = |start, end| StepFrom::Selection { start, end };
        assert_eq!(step(&m, StepFrom::Match(0), true), Some((1, false)));
        assert_eq!(step(&m, StepFrom::Match(2), true), Some((0, true)));
        assert_eq!(step(&m, StepFrom::Match(0), false), Some((2, true)));
        // From the cursor: a match starting at the cursor counts as next.
        assert_eq!(step(&m, sel(6, 6), true), Some((1, false)));
        // A selected match is skipped going forward.
        assert_eq!(step(&m, sel(6, 8), true), Some((2, false)));
        assert_eq!(step(&m, sel(6, 8), false), Some((0, false)));
        assert_eq!(step(&m, sel(11, 11), true), Some((0, true)));
        assert_eq!(step(&[], sel(0, 0), true), None);
    }

    #[test]
    fn empty_matches_still_advance() {
        let q = Query::new("^", opts(false, false, true)).unwrap();
        let m = q.find_all("a\nb");
        assert_eq!(m, [0..0, 2..2]);
        assert_eq!(step(&m, StepFrom::Match(0), true), Some((1, false)));
    }
}
