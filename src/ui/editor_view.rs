//! The editing surface. It reads the document's rope directly and lays out only
//! the lines on screen, so a large file costs about the same per keystroke as a
//! small one. egui's TextEdit, which this replaces, laid out the whole document
//! every frame.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{
    self, text::CCursor, Align, Color32, Event, EventFilter, FontId, Galley, Id, Key, Pos2, Rect,
    Sense, Vec2,
};

use crate::editor::document::Document;
use crate::editor::selection::Selection;
use crate::highlighting::{token_style, Highlights, Span};

/// Fonts for laying out the editor text.
#[derive(Clone, PartialEq)]
pub struct EditorFonts {
    pub regular: FontId,
    /// Used for keywords and tags. The same as `regular` when the font has no bold.
    pub bold: FontId,
}

pub struct Options {
    pub fonts: EditorFonts,
    pub word_wrap: bool,
    pub line_numbers: bool,
}

/// Colors and search matches for the whole document, as byte ranges of the text
/// at `revision`. They are ignored if the document has changed since.
pub struct Decorations<'a> {
    pub revision: u64,
    pub highlights: &'a Highlights,
    pub matches: &'a [Range<usize>],
    pub current: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reveal {
    /// Scroll just enough to show the cursor.
    Nearest,
    /// Put the selection in the middle of the view (used by Find).
    Center,
}

/// Per-document view state: scrolling requests, the column kept while moving up
/// and down, and line heights.
#[derive(Default)]
pub struct ViewState {
    pub reveal: Option<Reveal>,
    preferred_x: Option<f32>,
    /// Anchor of a mouse drag in progress.
    drag_anchor: Option<usize>,
    viewport_height: f32,
    heights: Heights,
}

/// Where each line starts vertically. Without word wrap every line is one row.
/// With it, lines laid out on screen are measured exactly and remembered by
/// content, and the others are estimated from their length.
#[derive(Default)]
struct Heights {
    revision: u64,
    style_key: u64,
    /// `tops[i]` is the top of line `i`; the last entry is the total height.
    tops: Vec<f32>,
    /// Longest line in characters, for the horizontal scroll width.
    longest_line: usize,
    measured: HashMap<u64, f32>,
    stale: bool,
}

/// The part of `view` that lays out lines, shared by input handling and painting.
struct Layout<'a> {
    ui: &'a egui::Ui,
    rope: &'a ropey::Rope,
    fonts: &'a EditorFonts,
    wrap_width: f32,
    row_height: f32,
    deco: Option<&'a Decorations<'a>>,
}

impl Layout<'_> {
    fn line_text(&self, line: usize) -> String {
        let mut s: String = self.rope.line(line).into();
        if s.ends_with('\n') {
            s.pop();
        }
        s
    }

    fn line_len(&self, line: usize) -> usize {
        let slice = self.rope.line(line);
        let len = slice.len_chars();
        if len > 0 && slice.char(len - 1) == '\n' {
            len - 1
        } else {
            len
        }
    }

    fn galley(&self, line: usize) -> Arc<Galley> {
        let text = self.line_text(line);
        let start = self.rope.line_to_byte(line);
        let empty = Highlights::default();
        let (highlights, matches, current) = match self.deco {
            Some(deco) => line_decorations(deco, start, start + text.len()),
            None => (empty, Vec::new(), None),
        };
        layout_line(
            self.ui,
            &text,
            self.wrap_width,
            self.fonts,
            &highlights,
            &matches,
            current,
        )
    }

    fn height_of(&self, galley: &Galley) -> f32 {
        galley.size().y.max(self.row_height)
    }
}

/// Clips the document-wide decorations to one line, shifted to start at 0.
fn line_decorations(
    deco: &Decorations,
    start: usize,
    end: usize,
) -> (Highlights, Vec<Range<usize>>, Option<usize>) {
    let clip = |r: &Range<usize>| -> Option<Range<usize>> {
        let s = r.start.max(start);
        let e = r.end.min(end);
        (s < e).then(|| s - start..e - start)
    };
    let spans = &deco.highlights.spans;
    let first = spans.partition_point(|s| s.range.end <= start);
    let spans = spans[first..]
        .iter()
        .take_while(|s| s.range.start < end)
        .filter_map(|s| {
            clip(&s.range).map(|range| Span {
                range,
                token: s.token,
            })
        })
        .collect();
    let links = &deco.highlights.links;
    let first = links.partition_point(|r| r.end <= start);
    let links = links[first..]
        .iter()
        .take_while(|r| r.start < end)
        .filter_map(clip)
        .collect();
    let first = deco.matches.partition_point(|m| m.end <= start);
    let mut matches = Vec::new();
    let mut current = None;
    for (i, m) in deco.matches.iter().enumerate().skip(first) {
        if m.start >= end && !(m.is_empty() && m.start == end) {
            break;
        }
        if let Some(r) = clip(m) {
            if deco.current == Some(i) {
                current = Some(matches.len());
            }
            matches.push(r);
        }
    }
    (Highlights { spans, links }, matches, current)
}

/// Lays out one line: code colors, underlined links, and a background behind each
/// search match.
fn layout_line(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    fonts: &EditorFonts,
    highlights: &Highlights,
    matches: &[Range<usize>],
    current: Option<usize>,
) -> Arc<Galley> {
    let dark = ui.visuals().dark_mode;
    let text_color = ui.visuals().text_color();
    let (match_bg, current_bg) = if dark {
        (
            Color32::from_rgba_unmultiplied(220, 170, 0, 70),
            Color32::from_rgba_unmultiplied(255, 140, 0, 170),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(255, 210, 0, 110),
            Color32::from_rgba_unmultiplied(255, 140, 0, 190),
        )
    };
    let link_color = if dark {
        Color32::from_rgb(110, 170, 255)
    } else {
        Color32::from_rgb(20, 90, 200)
    };

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    if text.is_empty() {
        // An empty section still gives the row the font's height.
        job.append(
            "",
            0.0,
            egui::TextFormat::simple(fonts.regular.clone(), text_color),
        );
        return ui.fonts(|f| f.layout_job(job));
    }

    // Cut the text wherever any layer starts or ends, then style each piece.
    let mut cuts = vec![0, text.len()];
    for s in &highlights.spans {
        cuts.extend([s.range.start, s.range.end]);
    }
    for r in highlights.links.iter().chain(matches) {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let (mut si, mut li, mut mi) = (0, 0, 0);
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        while si < highlights.spans.len() && highlights.spans[si].range.end <= a {
            si += 1;
        }
        while li < highlights.links.len() && highlights.links[li].end <= a {
            li += 1;
        }
        while mi < matches.len() && matches[mi].end <= a {
            mi += 1;
        }
        let token = highlights
            .spans
            .get(si)
            .filter(|s| s.range.start <= a)
            .map(|s| s.token);
        let link = highlights.links.get(li).is_some_and(|r| r.start <= a);
        let found = matches
            .get(mi)
            .filter(|m| m.start <= a && !m.is_empty())
            .map(|_| mi);

        let mut format = egui::TextFormat::simple(fonts.regular.clone(), text_color);
        if let Some(token) = token {
            let (color, bold) = token_style(token, dark);
            format.color = color;
            if bold {
                format.font_id = fonts.bold.clone();
            }
        }
        if link {
            format.color = link_color;
            format.underline = egui::Stroke::new(1.0_f32, link_color);
        }
        if let Some(i) = found {
            if Some(i) == current {
                format.background = current_bg;
                // Dark text stays readable on the bright current-match color.
                format.color = Color32::BLACK;
                format.underline.color = Color32::BLACK;
            } else {
                format.background = match_bg;
            }
        }
        job.append(&text[a..b], 0.0, format);
    }
    ui.fonts(|f| f.layout_job(job))
}

fn hash_line(rope: &ropey::Rope, line: usize) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for chunk in rope.line(line).chunks() {
        chunk.hash(&mut h);
    }
    h.finish()
}

impl Heights {
    /// Recomputes line tops if the text, fonts or width changed, or a line on
    /// screen turned out a different height than estimated.
    fn update(&mut self, layout: &Layout, revision: u64, style_key: u64, avg_char: f32) {
        if style_key != self.style_key {
            self.measured.clear();
            self.style_key = style_key;
            self.stale = true;
        }
        if revision != self.revision {
            self.revision = revision;
            self.stale = true;
        }
        if !self.stale {
            return;
        }
        self.stale = false;
        let rope = layout.rope;
        let lines = rope.len_lines();
        let wrap = layout.wrap_width.is_finite();
        self.tops.clear();
        self.tops.reserve(lines + 1);
        self.longest_line = 0;
        let mut y = 0.0;
        for line in 0..lines {
            self.tops.push(y);
            let len = layout.line_len(line);
            self.longest_line = self.longest_line.max(len);
            let height = if wrap {
                self.measured
                    .get(&hash_line(rope, line))
                    .copied()
                    .unwrap_or_else(|| {
                        let rows = (len as f32 * avg_char / layout.wrap_width).ceil().max(1.0);
                        rows * layout.row_height
                    })
            } else {
                layout.row_height
            };
            y += height;
        }
        self.tops.push(y);
        // Keep the cache from growing without bound as text is edited.
        if self.measured.len() > 4 * lines + 1024 {
            self.measured.clear();
        }
    }

    /// Remembers the real height of a line on screen.
    fn measured(&mut self, rope: &ropey::Rope, line: usize, height: f32) {
        let key = hash_line(rope, line);
        let estimated = self.tops[line + 1] - self.tops[line];
        if self.measured.insert(key, height) != Some(height) && (estimated - height).abs() > 0.5 {
            self.stale = true;
        }
    }

    fn total(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    /// The line at height `y` (clamped to the document).
    fn line_at(&self, y: f32) -> usize {
        let lines = self.tops.len().saturating_sub(1);
        self.tops[..lines]
            .partition_point(|&top| top <= y)
            .saturating_sub(1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

/// Start of the word before `idx` (skipping spaces first), as Ctrl+Left does.
pub fn word_left(rope: &ropey::Rope, mut idx: usize) -> usize {
    while idx > 0 && class(rope.char(idx - 1)) == CharClass::Space {
        idx -= 1;
    }
    if idx == 0 {
        return 0;
    }
    let c = class(rope.char(idx - 1));
    while idx > 0 && class(rope.char(idx - 1)) == c {
        idx -= 1;
    }
    idx
}

/// End of the word after `idx` (skipping spaces after it), as Ctrl+Right does.
pub fn word_right(rope: &ropey::Rope, mut idx: usize) -> usize {
    let len = rope.len_chars();
    if idx >= len {
        return len;
    }
    let c = class(rope.char(idx));
    while idx < len && class(rope.char(idx)) == c {
        idx += 1;
    }
    if c != CharClass::Space {
        while idx < len && rope.char(idx) != '\n' && class(rope.char(idx)) == CharClass::Space {
            idx += 1;
        }
    }
    idx
}

/// The word (or run of spaces or punctuation) at `idx`, for double-click.
pub fn word_at(rope: &ropey::Rope, idx: usize) -> Range<usize> {
    let len = rope.len_chars();
    let probe = if idx < len && rope.char(idx) != '\n' {
        idx
    } else if idx > 0 {
        idx - 1
    } else {
        return idx..idx;
    };
    let c = class(rope.char(probe));
    let mut start = probe;
    while start > 0 && rope.char(start - 1) != '\n' && class(rope.char(start - 1)) == c {
        start -= 1;
    }
    let mut end = probe + 1;
    while end < len && rope.char(end) != '\n' && class(rope.char(end)) == c {
        end += 1;
    }
    start..end
}

/// Sizes that depend on the fonts, the window width and the document.
struct Metrics {
    row_height: f32,
    avg_char: f32,
    gutter: f32,
    text_width: f32,
    wrap_width: f32,
    style_key: u64,
}

fn metrics(ui: &egui::Ui, doc: &Document, options: &Options) -> Metrics {
    let fonts = &options.fonts;
    let (row_height, digit_width, avg_char) = ui.fonts(|f| {
        (
            f.row_height(&fonts.regular),
            f.glyph_width(&fonts.regular, '0'),
            f.glyph_width(&fonts.regular, 'n'),
        )
    });
    let gutter = if options.line_numbers {
        let digits = doc.buffer.len_lines().to_string().len().max(3) as f32;
        digits * digit_width + 18.0
    } else {
        8.0
    };
    let scrollbar = ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin * 2.0;
    let text_width = (ui.available_width() - gutter - scrollbar - 4.0).max(60.0);
    let wrap_width = if options.word_wrap {
        text_width
    } else {
        f32::INFINITY
    };
    let style_key = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        fonts.regular.hash(&mut h);
        fonts.bold.hash(&mut h);
        wrap_width.to_bits().hash(&mut h);
        h.finish()
    };
    Metrics {
        row_height,
        avg_char,
        gutter,
        text_width,
        wrap_width,
        style_key,
    }
}

/// Applies this frame's typing and editing keys to the document. Call it before
/// computing the decorations passed to [`show`], so they describe the new text.
/// Returns true if the text changed.
pub fn handle_input(
    ui: &egui::Ui,
    id: Id,
    doc: &mut Document,
    view: &mut ViewState,
    options: &Options,
) -> bool {
    if !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    let m = metrics(ui, doc, options);
    ui.memory_mut(|mem| mem.set_focus_lock_filter(id, KEY_FILTER));
    let mut changed = false;
    for event in ui.input(|i| i.filtered_events(&KEY_FILTER)) {
        let command = {
            let layout = Layout {
                ui,
                rope: doc.buffer.rope(),
                fonts: &options.fonts,
                wrap_width: m.wrap_width,
                row_height: m.row_height,
                deco: None,
            };
            command_for(event, &layout, view, doc.selection)
        };
        if let Some(command) = command {
            changed |= apply(ui, doc, view, command);
        }
    }
    changed
}

/// Draws the document and handles the mouse.
pub fn show(
    ui: &mut egui::Ui,
    id: Id,
    doc: &mut Document,
    view: &mut ViewState,
    options: &Options,
    deco: &Decorations,
) {
    let fonts = &options.fonts;
    let Metrics {
        row_height,
        avg_char,
        gutter,
        text_width,
        wrap_width,
        style_key,
    } = metrics(ui, doc, options);

    // Decorations describe the text they were computed for. If it has changed
    // since, they would point at the wrong places: draw plain and try again.
    let deco = (deco.revision == doc.revision()).then_some(deco);
    if deco.is_none() {
        ui.ctx().request_repaint();
    }

    let output = egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        // Following the cursor should be instant; an animated scroll redraws the
        // window for several frames after every key press.
        .animated(false)
        .show_viewport(ui, |ui, viewport| {
            {
                let layout = Layout {
                    ui,
                    rope: doc.buffer.rope(),
                    fonts,
                    wrap_width,
                    row_height,
                    deco,
                };
                view.heights
                    .update(&layout, doc.revision(), style_key, avg_char);
            }
            view.viewport_height = viewport.height();

            let content_width = if options.word_wrap {
                gutter + text_width
            } else {
                gutter + (view.heights.longest_line as f32 + 4.0) * avg_char
            };
            let content = Vec2::new(content_width, view.heights.total() + row_height * 2.0);
            ui.set_min_size(content);
            let origin = ui.min_rect().min;
            let full = Rect::from_min_size(origin, content.max(viewport.size()));
            let response = ui
                .interact(full, id, Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::Text);
            let layout = Layout {
                ui,
                rope: doc.buffer.rope(),
                fonts,
                wrap_width,
                row_height,
                deco,
            };

            // Lay out and paint the lines on screen.
            let painter = ui.painter_at(viewport.translate(origin.to_vec2()));
            let visuals = ui.visuals().clone();
            let rope = doc.buffer.rope();
            let lines = rope.len_lines();
            let first = view.heights.line_at(viewport.min.y);
            let mut y = view.heights.tops[first];
            let mut shown: Vec<(usize, f32, Arc<Galley>)> = Vec::new();
            let selection = doc.selection;
            let cursor_line = rope.char_to_line(selection.cursor.min(rope.len_chars()));
            for line in first..lines {
                if y > viewport.max.y {
                    break;
                }
                let galley = layout.galley(line);
                let height = layout.height_of(&galley);
                if options.word_wrap {
                    view.heights.measured(rope, line, height);
                }
                let top_left = origin + Vec2::new(gutter, y);
                paint_selection(
                    &painter, &galley, top_left, rope, line, selection, &visuals, avg_char,
                );
                painter.galley(top_left, galley.clone(), visuals.text_color());
                if options.line_numbers {
                    let color = if line == cursor_line {
                        visuals.text_color()
                    } else {
                        visuals.weak_text_color()
                    };
                    painter.text(
                        origin + Vec2::new(gutter - 10.0, y),
                        egui::Align2::RIGHT_TOP,
                        line + 1,
                        fonts.regular.clone(),
                        color,
                    );
                }
                shown.push((line, y, galley));
                y += height;
            }
            if view.heights.stale {
                ui.ctx().request_repaint();
            }
            if options.line_numbers {
                let x = origin.x + gutter - 4.0;
                painter.vline(
                    x,
                    (origin.y + viewport.min.y)..=(origin.y + viewport.max.y),
                    visuals.widgets.noninteractive.bg_stroke,
                );
            }

            // Where a char index is on screen, in this frame's geometry.
            let char_rect = |idx: usize| -> Rect {
                let idx = idx.min(rope.len_chars());
                let line = rope.char_to_line(idx);
                let col = idx - rope.line_to_char(line);
                let (top, galley) = match shown.iter().find(|(l, _, _)| *l == line) {
                    Some((_, top, galley)) => (*top, galley.clone()),
                    None => (view.heights.tops[line], layout.galley(line)),
                };
                galley
                    .pos_from_ccursor(CCursor::new(col))
                    .translate(origin.to_vec2() + Vec2::new(gutter, top))
            };
            // The char index under a point on screen.
            let char_at = |pos: Pos2| -> usize {
                let local = pos - origin;
                let hit = shown
                    .iter()
                    .find(|(_, top, g)| local.y >= *top && local.y < *top + layout.height_of(g));
                let (line, top, galley) = match hit {
                    Some((line, top, galley)) => (*line, *top, galley.clone()),
                    None => {
                        let line = view.heights.line_at(local.y.max(0.0));
                        (line, view.heights.tops[line], layout.galley(line))
                    }
                };
                let y = (local.y - top).clamp(0.0, layout.height_of(&galley) - 1.0);
                let col = galley
                    .cursor_from_pos(Vec2::new(local.x - gutter, y))
                    .ccursor
                    .index
                    .min(layout.line_len(line));
                rope.line_to_char(line) + col
            };

            // Mouse: click places the cursor, drag selects, double-click selects a
            // word and triple-click a line.
            let mut moved_by_mouse = false;
            if let Some(pos) = response.interact_pointer_pos() {
                let idx = char_at(pos);
                let shift = ui.input(|i| i.modifiers.shift);
                if response.triple_clicked() {
                    let line = rope.char_to_line(idx);
                    let start = rope.line_to_char(line);
                    let end = (start + layout.line_len(line) + 1).min(rope.len_chars());
                    doc.selection = Selection {
                        anchor: start,
                        cursor: end,
                    };
                    moved_by_mouse = true;
                } else if response.double_clicked() {
                    let word = word_at(rope, idx);
                    doc.selection = Selection {
                        anchor: word.start,
                        cursor: word.end,
                    };
                    moved_by_mouse = true;
                } else if ui.input(|i| i.pointer.primary_pressed()) {
                    response.request_focus();
                    let anchor = if shift { doc.selection.anchor } else { idx };
                    doc.selection = Selection {
                        anchor,
                        cursor: idx,
                    };
                    view.drag_anchor = Some(anchor);
                    moved_by_mouse = true;
                } else if response.dragged() {
                    if let Some(anchor) = view.drag_anchor {
                        doc.selection = Selection {
                            anchor,
                            cursor: idx,
                        };
                        view.reveal = Some(Reveal::Nearest);
                        moved_by_mouse = true;
                    }
                }
            }
            if !response.is_pointer_button_down_on() {
                view.drag_anchor = None;
            }
            if moved_by_mouse {
                view.preferred_x = None;
                ui.ctx().request_repaint();
            }

            // Text cursor.
            let focused = response.has_focus();
            let cursor_rect = char_rect(doc.selection.cursor);
            if focused {
                let stroke = visuals.text_cursor.stroke;
                painter.line_segment(
                    [cursor_rect.center_top(), cursor_rect.center_bottom()],
                    egui::Stroke::new(stroke.width.max(1.5), stroke.color),
                );
                // Lets the operating system place its input-method window.
                ui.ctx().output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput {
                        rect: viewport.translate(origin.to_vec2()),
                        cursor_rect,
                    })
                });
            }

            if let Some(reveal) = view.reveal.take() {
                let rect = if reveal == Reveal::Center && !doc.selection.is_empty() {
                    char_rect(doc.selection.start()).union(char_rect(doc.selection.end()))
                } else {
                    cursor_rect
                };
                // Scroll only when the target is not already fully on screen.
                let visible = viewport.translate(origin.to_vec2());
                if !visible.contains_rect(rect) {
                    let align = (reveal == Reveal::Center).then_some(Align::Center);
                    let margin = Vec2::new(avg_char * 2.0, row_height * 0.5);
                    let content_rect = Rect::from_min_size(origin, content);
                    ui.scroll_to_rect(rect.expand2(margin).intersect(content_rect), align);
                }
            }
            response
        });

    // Clicking empty space under a short document still focuses the editor.
    if output.inner.clicked() {
        output.inner.request_focus();
    }
    // Start typing straight away in a new or just-opened document.
    if ui.memory(|m| m.focused().is_none()) {
        ui.memory_mut(|m| m.request_focus(id));
    }
}

/// Paints the selection behind the part of `line` it covers, row by row.
#[allow(clippy::too_many_arguments)]
fn paint_selection(
    painter: &egui::Painter,
    galley: &Galley,
    top_left: Pos2,
    rope: &ropey::Rope,
    line: usize,
    selection: Selection,
    visuals: &egui::Visuals,
    avg_char: f32,
) {
    if selection.is_empty() {
        return;
    }
    let line_start = rope.line_to_char(line);
    let line_len = galley.text().chars().count();
    let start = selection.start().saturating_sub(line_start);
    let end = selection.end().saturating_sub(line_start);
    if selection.end() <= line_start || start > line_len {
        return;
    }
    // A selection running past the end of the line includes its line break.
    let past_end = end > line_len;
    let end = end.min(line_len);
    let color = visuals.selection.bg_fill;
    let mut row_start = 0;
    let rows = galley.rows.len();
    for (r, row) in galley.rows.iter().enumerate() {
        let count = row.char_count_excluding_newline();
        let row_end = row_start + count;
        let last = r + 1 == rows;
        if start <= row_end && end >= row_start && !(start == row_end && !last && end > row_end) {
            let a = start.max(row_start) - row_start;
            let b = end.min(row_end) - row_start;
            let x0 = row.x_offset(a);
            let mut x1 = row.x_offset(b);
            if (past_end && last) || (end > row_end && !last) {
                x1 = x1.max(row.rect.max.x) + if last { avg_char * 0.5 } else { 0.0 };
            }
            if x1 > x0 {
                let rect = Rect::from_x_y_ranges(x0..=x1, row.rect.y_range())
                    .translate(top_left.to_vec2());
                painter.rect_filled(rect, 0.0, color);
            }
        }
        row_start = row_end;
    }
}

/// An edit or cursor move asked for by the keyboard.
enum Command {
    Insert(String),
    /// Delete the selection, or this char range if there is none.
    Delete(Range<usize>),
    Select(Selection),
    Undo,
    Redo,
    Copy,
    Cut,
}

const KEY_FILTER: EventFilter = EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: false,
};

/// Turns one input event into a command, given the current selection.
fn command_for(
    event: Event,
    layout: &Layout,
    view: &mut ViewState,
    current: Selection,
) -> Option<Command> {
    let rope = layout.rope;
    let mac = cfg!(target_os = "macos");
    let (key, modifiers) = match event {
        Event::Text(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
            return Some(Command::Insert(text));
        }
        Event::Ime(egui::ImeEvent::Commit(text)) if !text.is_empty() => {
            return Some(Command::Insert(text));
        }
        Event::Copy => return Some(Command::Copy),
        Event::Cut => return Some(Command::Cut),
        Event::Paste(text) => return Some(Command::Insert(text)),
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => (key, modifiers),
        _ => return None,
    };
    let word = if mac { modifiers.alt } else { modifiers.ctrl };
    let line_mod = mac && modifiers.mac_cmd;
    let cmd = modifiers.command;
    let extend = modifiers.shift;
    let len = rope.len_chars();
    let c = current.cursor.min(len);
    let line = rope.char_to_line(c);
    let line_start = rope.line_to_char(line);
    let line_end = line_start + layout.line_len(line);
    let move_to = |to: usize| {
        let anchor = if extend { current.anchor } else { to };
        Some(Command::Select(Selection { anchor, cursor: to }))
    };
    let vertical = matches!(
        key,
        Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown
    );
    let command = match key {
        Key::A if cmd => Some(Command::Select(Selection {
            anchor: 0,
            cursor: len,
        })),
        Key::Z if cmd && modifiers.shift => Some(Command::Redo),
        Key::Z if cmd => Some(Command::Undo),
        Key::Y if cmd && !mac => Some(Command::Redo),
        Key::Enter => {
            // Keep the indentation of the current line.
            let indent: String = rope
                .slice(line_start..c)
                .chars()
                .take_while(|ch| *ch == ' ' || *ch == '\t')
                .collect();
            Some(Command::Insert(format!("\n{indent}")))
        }
        Key::Tab if !modifiers.shift && !cmd => Some(Command::Insert("\t".into())),
        Key::Backspace => {
            let from = if word {
                word_left(rope, c)
            } else if line_mod {
                line_start
            } else {
                c.saturating_sub(1)
            };
            Some(Command::Delete(from..c))
        }
        Key::Delete => {
            let to = if word {
                word_right(rope, c)
            } else if line_mod {
                line_end
            } else {
                (c + 1).min(len)
            };
            Some(Command::Delete(c..to))
        }
        Key::ArrowLeft => {
            let to = if line_mod {
                line_start
            } else if word {
                word_left(rope, c)
            } else if !current.is_empty() && !extend {
                current.start()
            } else {
                c.saturating_sub(1)
            };
            move_to(to)
        }
        Key::ArrowRight => {
            let to = if line_mod {
                line_end
            } else if word {
                word_right(rope, c)
            } else if !current.is_empty() && !extend {
                current.end()
            } else {
                (c + 1).min(len)
            };
            move_to(to)
        }
        Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown => {
            let down = matches!(key, Key::ArrowDown | Key::PageDown);
            let page = matches!(key, Key::PageUp | Key::PageDown);
            let to = if line_mod && !page {
                if down {
                    len
                } else {
                    0
                }
            } else {
                let rows = if page {
                    ((view.viewport_height / layout.row_height) as usize)
                        .saturating_sub(1)
                        .max(1)
                } else {
                    1
                };
                let (to, x) = move_vertical(layout, c, down, rows, view.preferred_x);
                view.preferred_x = Some(x);
                to
            };
            move_to(to)
        }
        Key::Home => {
            let to = if cmd {
                0
            } else {
                // First press goes to the first non-blank character, the second
                // to the start of the line.
                let first_text = line_start
                    + rope
                        .slice(line_start..line_end)
                        .chars()
                        .take_while(|ch| *ch == ' ' || *ch == '\t')
                        .count();
                if c == first_text {
                    line_start
                } else {
                    first_text
                }
            };
            move_to(to)
        }
        Key::End => move_to(if cmd { len } else { line_end }),
        _ => None,
    };
    if let Some(Command::Select(_)) = command {
        view.reveal = Some(Reveal::Nearest);
        if !vertical {
            view.preferred_x = None;
        }
    }
    command
}

/// Moves `rows` visual rows up or down from char `idx`, keeping the horizontal
/// position `x` when given. Returns the new index and the x to keep.
fn move_vertical(
    layout: &Layout,
    idx: usize,
    down: bool,
    rows: usize,
    x: Option<f32>,
) -> (usize, f32) {
    let rope = layout.rope;
    let lines = rope.len_lines();
    let mut line = rope.char_to_line(idx);
    let mut galley = layout.galley(line);
    let col = idx - rope.line_to_char(line);
    let mut cursor = galley.from_ccursor(CCursor::new(col));
    let x = x.unwrap_or_else(|| galley.pos_from_ccursor(CCursor::new(col)).min.x);
    for _ in 0..rows {
        let row = cursor.rcursor.row;
        if down {
            if row + 1 < galley.rows.len() {
                let y = galley.rows[row + 1].rect.center().y;
                cursor = galley.cursor_from_pos(Vec2::new(x, y));
            } else if line + 1 < lines {
                line += 1;
                galley = layout.galley(line);
                let y = galley.rows[0].rect.center().y;
                cursor = galley.cursor_from_pos(Vec2::new(x, y));
            } else {
                return (rope.len_chars(), x);
            }
        } else if row > 0 {
            let y = galley.rows[row - 1].rect.center().y;
            cursor = galley.cursor_from_pos(Vec2::new(x, y));
        } else if line > 0 {
            line -= 1;
            galley = layout.galley(line);
            let y = galley.rows.last().map_or(0.0, |r| r.rect.center().y);
            cursor = galley.cursor_from_pos(Vec2::new(x, y));
        } else {
            return (0, x);
        }
    }
    let col = cursor.ccursor.index.min(layout.line_len(line));
    (rope.line_to_char(line) + col, x)
}

/// Applies a command. Returns true if the text changed.
fn apply(ui: &egui::Ui, doc: &mut Document, view: &mut ViewState, command: Command) -> bool {
    let before = doc.revision();
    match command {
        Command::Insert(text) => doc.insert_text(&text),
        Command::Delete(range) => doc.delete(range.start, range.end),
        Command::Select(selection) => doc.selection = selection,
        Command::Undo => doc.undo(),
        Command::Redo => doc.redo(),
        Command::Copy | Command::Cut => {
            let sel = doc.selection;
            if !sel.is_empty() {
                ui.ctx().copy_text(doc.buffer.slice(sel.start(), sel.end()));
                if matches!(command, Command::Cut) {
                    doc.delete(sel.start(), sel.end());
                }
            }
        }
    }
    let changed = doc.revision() != before;
    if changed {
        view.preferred_x = None;
        view.reveal = Some(Reveal::Nearest);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_movement() {
        let rope = ropey::Rope::from_str("let foo_bar = 42;  // hi\nnext");
        assert_eq!(word_right(&rope, 0), 4);
        assert_eq!(word_right(&rope, 4), 12);
        assert_eq!(word_left(&rope, 12), 4);
        assert_eq!(word_left(&rope, 4), 0);
        assert_eq!(word_at(&rope, 6), 4..11);
        // Double-clicking at the end of a line takes the word before it.
        assert_eq!(word_at(&rope, 24), 22..24);
    }

    #[test]
    fn decorations_are_clipped_to_the_line() {
        let highlights = Highlights {
            spans: vec![
                Span {
                    range: 0..3,
                    token: crate::highlighting::Token::Keyword,
                },
                Span {
                    range: 5..12,
                    token: crate::highlighting::Token::Comment,
                },
            ],
            links: vec![],
        };
        let matches = [1..2, 6..7, 9..10];
        let deco = Decorations {
            revision: 1,
            highlights: &highlights,
            matches: &matches,
            current: Some(2),
        };
        // Line two is bytes 8..14.
        let (h, m, current) = line_decorations(&deco, 8, 14);
        assert_eq!(h.spans.len(), 1);
        assert_eq!(h.spans[0].range, 0..4);
        assert_eq!(m, [1..2]);
        assert_eq!(current, Some(0));
    }
}
