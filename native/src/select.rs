//! Selecting text across several blocks of the chat.
//!
//! Slint selects only inside one text element. While a drag leaves its element,
//! the press is handed on to the element under the pointer, which then tracks the
//! pointer itself; the blocks in between are marked through the `Span` global, so
//! they keep their mark even when the list recycles them.

use std::{cell::RefCell, ops::ControlFlow, rc::Rc, time::Duration};

use i_slint_core::{
    item_rendering::RenderText,
    items::StyledTextItem,
    lengths::{LogicalPoint, LogicalSize, ScaleFactor},
    styled_text::get_raw_text,
    textlayout::sharedparley::byte_offset_under_cursor,
    window::WindowInner,
};
use slint::{
    ComponentHandle, Global, LogicalPosition, Model, Timer, TimerMode,
    platform::{PointerEventButton, WindowEvent},
};

use crate::{
    app::{Shared, State},
    browse, code, comment, platform,
    ui::{AppWindow, Row, RowKind, Span},
};

/// Rows of the panel beside the chat count from here.
pub const PANEL: i32 = 1_000_000;
const ALL: i32 = i32::MAX / 2;
/// Long enough for every element to answer a probe.
const SETTLE: Duration = Duration::from_millis(5);

#[derive(Clone, Copy)]
struct Block {
    row: i32,
    y: f32,
    height: f32,
    hovered: bool,
}

#[derive(Clone, Copy)]
struct TextArea {
    row: i32,
    cell: bool,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl TextArea {
    fn contains(&self, at: LogicalPosition) -> bool {
        (self.x..self.x + self.width).contains(&at.x) && (self.y..self.y + self.height).contains(&at.y)
    }
}

/// One end of the span: its row, the offset there, and the text of that row.
#[derive(Clone, Default)]
struct End {
    row: i32,
    offset: usize,
    text: Option<String>,
}

#[derive(Default)]
struct Drag {
    /// Set while the left button is down on a text.
    held: bool,
    /// Set by a press on a text, until the next one.
    pressed: bool,
    /// Where in its text area the press was.
    press: (f32, f32),
    anchor: End,
    /// Whether `anchor.offset` was read yet.
    anchored: bool,
    /// Row that tracks the pointer now.
    live: i32,
    pointer: Option<LogicalPosition>,
    /// Set once the drag left its first row, until the next press.
    spanning: bool,
    focus: End,
    working: bool,
    blocks: Vec<Block>,
    areas: Vec<TextArea>,
    /// Selected and whole text of the row last read.
    read: (String, String),
}

/// A word held by a finger on a phone, and how far it was dragged since.
#[derive(Clone)]
struct Mark {
    /// The word it started at.
    row: i32,
    start: usize,
    end: usize,
    raw: String,
    /// What is marked now.
    first: i32,
    first_offset: usize,
    last: i32,
    last_offset: usize,
    text: String,
}

/// The text under a point of the window: its row, its text and the offset there.
struct Found {
    row: i32,
    raw: String,
    offset: usize,
    /// A table cell is only ever marked whole.
    cell: bool,
}

#[derive(Clone)]
pub struct Selection {
    drag: Rc<RefCell<Drag>>,
    mark: Rc<RefCell<Option<Mark>>>,
    scroller: Rc<Timer>,
    window: slint::Weak<AppWindow>,
    state: Shared,
}

/// The byte range of the word around `offset` in `text`.
///
/// A position not on a word takes the word next to it; if there is none, the
/// character there.
pub fn word_range(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = text[..offset].char_indices().next_back();
    let after = text[offset..].chars().next().map(|c| (offset, c));
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
    let Some((mut start, _)) = [after, before].into_iter().flatten().find(|(_, c)| word(*c)) else {
        if let Some((at, c)) = after.or(before) {
            return (at, at + c.len_utf8());
        }
        return (offset, offset);
    };
    while let Some((at, c)) = text[..start].char_indices().next_back() {
        if word(c) {
            start = at;
        } else {
            break;
        }
    }
    let mut end = start;
    for (at, c) in text[start..].char_indices() {
        if word(c) {
            end = start + at + c.len_utf8();
        } else {
            break;
        }
    }
    (start, end)
}

/// The text under `at` among the chat rows in `areas`.
fn found_text(window: &slint::Window, at: LogicalPosition, areas: &[TextArea]) -> Option<Found> {
    let inner = WindowInner::from_pub(window);
    let root = inner.window_item_rc()?;
    let adapter = inner.window_adapter();
    let scale = window.scale_factor();
    let cache = adapter.renderer().text_layout_cache();
    let mut best: Option<(f32, f32, Found)> = None;
    root.visit_descendants(|item| -> ControlFlow<()> {
        let Some(styled) = item.downcast::<StyledTextItem>() else {
            return ControlFlow::Continue(());
        };
        if !item.is_visible() {
            return ControlFlow::Continue(());
        }
        let styled = styled.as_pin_ref();
        let geometry = item.geometry();
        // The item's own place is in `geometry`, which `map_to_window` does not add.
        let origin = item.map_to_window(geometry.origin);
        let (left, top) = (origin.x, origin.y);
        let (right, bottom) = (left + geometry.width(), top + geometry.height());
        let Some(area) = areas
            .iter()
            .filter(|a| (0..PANEL).contains(&a.row))
            .filter(|a| {
                (a.x - left).abs() < 2.0
                    && (a.y - top).abs() < 2.0
                    && (a.width - geometry.width()).abs() < 2.0
            })
            .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
        else {
            return ControlFlow::Continue(());
        };
        let closest = LogicalPoint::new(at.x.clamp(left, right - 1.0), at.y.clamp(top, bottom - 1.0));
        let distance = ((at.x - closest.x).powi(2) + (at.y - closest.y).powi(2)).sqrt();
        if best.as_ref().is_some_and(|(best_distance, _, _)| *best_distance < distance) {
            return ControlFlow::Continue(());
        }
        let size = LogicalSize::from_lengths(styled.width(), styled.height());
        let cursor = LogicalPoint::new(closest.x - left, closest.y - top) * ScaleFactor::new(scale);
        let text: std::pin::Pin<&dyn RenderText> = styled;
        let offset =
            byte_offset_under_cursor(ScaleFactor::new(scale), text, &item, size, cursor, window, cache);
        let Some(offset) = offset else {
            return ControlFlow::Continue(());
        };
        let raw = get_raw_text(&styled.text()).into_owned();
        let subject = area.width * area.height;
        if best.as_ref().is_none_or(|(d, a, _)| (distance, subject) < (*d, *a)) {
            best = Some((distance, subject, Found { row: area.row, raw, offset, cell: area.cell }));
        }
        ControlFlow::Continue(())
    });
    best.map(|(_, _, found)| found)
}

fn whole(row: &Row) -> Option<String> {
    let text = row.text.to_string();
    match row.kind {
        RowKind::Item => Some(format!("{}{} {text}", "  ".repeat(row.depth.max(0) as usize), row.label)),
        RowKind::User
        | RowKind::Text
        | RowKind::Heading
        | RowKind::Quote
        | RowKind::Code
        | RowKind::Table => Some(text),
        _ => None,
    }
}

/// Lists and tables stay together, everything else is its own paragraph.
fn join(parts: Vec<(RowKind, String)>) -> String {
    let mut out = String::new();
    let mut last = None;
    for (kind, text) in parts.into_iter().filter(|(_, text)| !text.trim().is_empty()) {
        if let Some(last) = last {
            let tight = last == kind && matches!(kind, RowKind::Item | RowKind::Table);
            out.push_str(if tight { "\n" } else { "\n\n" });
        }
        out.push_str(text.trim_end());
        last = Some(kind);
    }
    out
}

/// The text of a whole message as it is shown.
pub fn message(state: &State, id: &str) -> String {
    let rows = state.rows.model.iter().filter(|row| row.id == id);
    code::unspaced(&join(rows.filter_map(|row| Some((row.kind, whole(&row)?))).collect()))
}

impl Selection {
    pub fn new(window: &AppWindow, state: &Shared) -> Self {
        let this = Self {
            drag: Rc::default(),
            mark: Rc::default(),
            scroller: Rc::default(),
            window: window.as_weak(),
            state: state.clone(),
        };
        let span = Span::get(window);
        let drag = this.drag.clone();
        span.on_block(move |row, y, height, hovered| {
            // Below zero: a text that only selects by itself.
            if row >= 0 {
                drag.borrow_mut().blocks.push(Block { row, y, height, hovered });
            }
        });
        let drag = this.drag.clone();
        span.on_area(move |row, cell, x, y, width, height| {
            if row >= 0 {
                drag.borrow_mut().areas.push(TextArea { row, cell, x, y, width, height });
            }
        });
        span.on_catch(platform::catch_copy);
        let drag = this.drag.clone();
        span.on_part(move || drag.borrow_mut().read.0 = platform::caught());
        let drag = this.drag.clone();
        span.on_whole(move || drag.borrow_mut().read.1 = platform::caught());
        this
    }

    /// Ask every visible element where it is, then go on with `next`.
    fn probe(&self, next: impl FnOnce(&Self) + 'static) {
        let window = self.window.unwrap();
        {
            let mut drag = self.drag.borrow_mut();
            drag.blocks.clear();
            drag.areas.clear();
        }
        let span = Span::get(&window);
        span.set_probes(span.get_probes().wrapping_add(1));
        let this = self.clone();
        Timer::single_shot(SETTLE, move || next(&this));
    }

    /// Row, top and height of every row that is laid out now.
    pub fn seen(&self, next: impl FnOnce(Vec<(i32, f32, f32)>) + 'static) {
        self.probe(move |this| {
            let seen = this.drag.borrow().blocks.iter().map(|b| (b.row, b.y, b.height)).collect();
            next(seen);
        });
    }

    /// Read the selected and the whole text of a row.
    fn read(&self, row: i32, next: impl FnOnce(&Self, String, String) + 'static) {
        self.drag.borrow_mut().read = Default::default();
        let window = self.window.unwrap();
        let span = Span::get(&window);
        span.set_read_row(row);
        span.set_reads(span.get_reads().wrapping_add(1));
        let this = self.clone();
        Timer::single_shot(SETTLE, move || {
            let (part, all) = std::mem::take(&mut this.drag.borrow_mut().read);
            next(&this, part, all);
        });
    }

    /// Compute the window-space bottom-edge anchor `(x, y)` for `offset` inside `row`.
    /// When `at_end` is true and `offset` sits on a wrapped line break, prefer the previous line's end.
    fn point_for_offset(
        window: &slint::Window,
        areas: &[TextArea],
        row: i32,
        offset: usize,
        at_end: bool,
    ) -> Option<(f32, f32)> {
        let inner = WindowInner::from_pub(window);
        let root = inner.window_item_rc()?;
        let adapter = inner.window_adapter();
        let scale = window.scale_factor();
        let cache = adapter.renderer().text_layout_cache();
        let mut found: Option<(f32, f32)> = None;
        root.visit_descendants(|item| -> ControlFlow<()> {
            if found.is_some() {
                return ControlFlow::Break(());
            }
            let Some(styled) = item.downcast::<StyledTextItem>() else {
                return ControlFlow::Continue(());
            };
            if !item.is_visible() {
                return ControlFlow::Continue(());
            }
            let styled = styled.as_pin_ref();
            let geometry = item.geometry();
            let origin = item.map_to_window(geometry.origin);
            let (left, top) = (origin.x, origin.y);
            let (width, height) = (geometry.width(), geometry.height());
            let (right, bottom) = (left + width, top + height);
            let Some(area) = areas.iter().find(|a| {
                a.row == row
                    && (a.x - left).abs() < 2.0
                    && (a.y - top).abs() < 2.0
                    && (a.width - width).abs() < 2.0
            }) else {
                return ControlFlow::Continue(());
            };
            if area.cell {
                found = Some((if at_end { right } else { left }, bottom));
                return ControlFlow::Break(());
            }
            let raw = get_raw_text(&styled.text()).into_owned();
            let target = offset.min(raw.len());
            let size = LogicalSize::from_lengths(styled.width(), styled.height());
            let text: std::pin::Pin<&dyn RenderText> = styled;
            let sample = |x: f32, y: f32| {
                let cursor = LogicalPoint::new(x, y) * ScaleFactor::new(scale);
                byte_offset_under_cursor(ScaleFactor::new(scale), text, &item, size, cursor, window, cache)
            };
            let mut line_y = None;
            let mut y = 6.0_f32;
            let max_y = (height - 2.0).max(6.0);
            while y <= max_y {
                let (Some(start_off), Some(end_off)) = (sample(0.0, y), sample((width - 1.0).max(0.0), y)) else {
                    y += 10.0;
                    continue;
                };
                let in_line = if at_end {
                    target >= start_off && target <= end_off && (target > start_off || start_off == 0)
                } else {
                    target >= start_off && target < end_off
                };
                if in_line {
                    line_y = Some((y, start_off));
                    break;
                }
                y += 10.0;
            }
            let Some((mut cur_y, line_start)) = line_y.or_else(|| {
                let fallback_y = if target == 0 { 6.0 } else { max_y };
                sample(0.0, fallback_y).map(|s| (fallback_y, s))
            }) else {
                return ControlFlow::Continue(());
            };
            // Binary search X within the matched line.
            let mut lo = 0.0_f32;
            let mut hi = width.max(0.0);
            for _ in 0..10 {
                let mid = (lo + hi) * 0.5;
                if let Some(off) = sample(mid, cur_y) {
                    if off < target {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                } else {
                    break;
                }
            }
            let handle_x = left + (lo + hi) * 0.5;
            // Walk down in 4px steps to find the bottom of this line.
            let mut handle_y = top + cur_y;
            while cur_y + 4.0 <= height {
                cur_y += 4.0;
                if let Some(off) = sample(0.0, cur_y) {
                    if off > line_start {
                        handle_y = top + cur_y;
                        break;
                    }
                }
                handle_y = top + cur_y;
            }
            found = Some((handle_x, handle_y.min(bottom)));
            ControlFlow::Break(())
        });
        found
    }

    fn update_handles(&self, window: &AppWindow) {
        let span = Span::get(window);
        let Some((first, first_offset, last, last_offset)) = self
            .mark
            .borrow()
            .as_ref()
            .map(|m| (m.first, m.first_offset, m.last, m.last_offset))
        else {
            span.set_handles(false);
            return;
        };
        let areas = self.drag.borrow().areas.clone();
        let w = window.window();
        let start = Self::point_for_offset(&w, &areas, first, first_offset, false);
        let end = Self::point_for_offset(&w, &areas, last, last_offset, true);
        if let (Some((sx, sy)), Some((ex, ey))) = (start, end) {
            span.set_start_x(sx);
            span.set_start_y(sy);
            span.set_end_x(ex);
            span.set_end_y(ey);
            span.set_handles(true);
        } else {
            span.set_handles(false);
        }
    }

    pub fn clear(&self) {
        self.scroller.stop();
        let was = std::mem::take(&mut *self.drag.borrow_mut());
        let marked = self.mark.borrow_mut().take().is_some();
        if was.spanning || marked {
            let window = self.window.unwrap();
            let span = Span::get(&window);
            span.set_active(false);
            span.set_handles(false);
            span.set_version(span.get_version().wrapping_add(1));
        }
    }

    fn apply(&self, window: &AppWindow, first: i32, first_offset: usize, last: i32, last_offset: usize) {
        let span = Span::get(window);
        span.set_first_row(first);
        span.set_first_offset(first_offset as i32);
        span.set_last_row(last);
        span.set_last_offset(last_offset as i32);
        span.set_live_row(-1);
        span.set_active(true);
        span.set_version(span.get_version().wrapping_add(1));
    }

    fn find(&self, window: &AppWindow, at: LogicalPosition) -> Option<Found> {
        let areas = self.drag.borrow().areas.clone();
        found_text(&window.window(), at, &areas)
    }

    /// Marks the word under `at`; `next` gets its row and text.
    ///
    /// A finger on a phone holds a message instead of clicking it: this is the
    /// first thing that happens then, as in Telegram.
    pub fn select_word(
        &self,
        at: LogicalPosition,
        next: impl FnOnce(&Self, Option<(i32, String)>) + 'static,
    ) {
        self.probe(move |this| {
            let window = this.window.unwrap();
            let result = this.find(&window, at).and_then(|found| {
                let (start, end) =
                    if found.cell { (0, found.raw.len()) } else { word_range(&found.raw, found.offset) };
                if start >= end {
                    return None;
                }
                let text = found.raw[start..end].to_string();
                *this.mark.borrow_mut() = Some(Mark {
                    row: found.row,
                    start,
                    end,
                    raw: found.raw,
                    first: found.row,
                    first_offset: start,
                    last: found.row,
                    last_offset: end,
                    text: text.clone(),
                });
                this.apply(&window, found.row, start, found.row, end);
                this.update_handles(&window);
                Some((found.row, text))
            });
            next(this, result);
        });
    }

    /// Grows the marked word to where the finger is now; returns the text marked now.
    pub fn extend(&self, at: LogicalPosition) -> Option<String> {
        // Called on every move of a finger on a message; most of the time nothing is chosen.
        if self.mark.borrow().is_none() {
            return None;
        }
        let window = self.window.upgrade()?;
        let found = self.find(&window, at)?;
        let (first, first_offset, last, last_offset, text) = {
            let mut held = self.mark.borrow_mut();
            let mark = held.as_mut()?;
            let (first, first_offset, last, last_offset) = if found.row == mark.row {
                if found.cell {
                    (mark.row, 0, mark.row, found.raw.len())
                } else if found.offset < mark.start {
                    (mark.row, word_range(&found.raw, found.offset).0, mark.row, mark.end)
                } else {
                    (mark.row, mark.start, mark.row, word_range(&found.raw, found.offset).1.max(mark.end))
                }
            } else if found.row > mark.row {
                let end = if found.cell { found.raw.len() } else { word_range(&found.raw, found.offset).1 };
                (mark.row, mark.start, found.row, end)
            } else {
                let start = if found.cell { 0 } else { word_range(&found.raw, found.offset).0 };
                (found.row, start, mark.row, mark.end)
            };
            let text = self.marked_text(mark, &found, first, first_offset, last, last_offset);
            mark.first = first;
            mark.first_offset = first_offset;
            mark.last = last;
            mark.last_offset = last_offset;
            mark.text = text.clone();
            (first, first_offset, last, last_offset, text)
        };
        self.apply(&window, first, first_offset, last, last_offset);
        self.update_handles(&window);
        Some(text)
    }

    /// Moves either the start (`is_start = true`) or end (`is_start = false`) selection handle to `at`.
    pub fn drag_handle(&self, is_start: bool, at: LogicalPosition) -> Option<String> {
        if self.mark.borrow().is_none() {
            return None;
        }
        let window = self.window.upgrade()?;
        let found = self.find(&window, at)?;
        let (first, first_offset, last, last_offset, text) = {
            let mut held = self.mark.borrow_mut();
            let mark = held.as_mut()?;
            let (mut first, mut first_offset, mut last, mut last_offset) =
                (mark.first, mark.first_offset, mark.last, mark.last_offset);
            if is_start {
                let next_offset = if found.cell { 0 } else { word_range(&found.raw, found.offset).0 };
                if (found.row, next_offset) < (last, last_offset) {
                    first = found.row;
                    first_offset = next_offset;
                }
            } else {
                let next_offset = if found.cell {
                    found.raw.len()
                } else {
                    word_range(&found.raw, found.offset).1
                };
                if (found.row, next_offset) > (first, first_offset) {
                    last = found.row;
                    last_offset = next_offset;
                }
            }
            let text = self.marked_text(mark, &found, first, first_offset, last, last_offset);
            mark.first = first;
            mark.first_offset = first_offset;
            mark.last = last;
            mark.last_offset = last_offset;
            mark.text = text.clone();
            (first, first_offset, last, last_offset, text)
        };
        self.apply(&window, first, first_offset, last, last_offset);
        self.update_handles(&window);
        Some(text)
    }

    /// The text between two ends: what the marked row or rows show now.
    fn marked_text(
        &self,
        mark: &Mark,
        found: &Found,
        first: i32,
        first_offset: usize,
        last: i32,
        last_offset: usize,
    ) -> String {
        if first == last {
            let (raw, cell) = if first == found.row { (&found.raw, found.cell) } else { (&mark.raw, false) };
            if cell {
                return code::unspaced(raw);
            }
            return code::unspaced(&raw[first_offset.min(raw.len())..last_offset.min(raw.len())]);
        }
        let state = self.state.borrow();
        let mut parts = Vec::new();
        for row in first..=last {
            let raw = if row == found.row {
                Some(found.raw.as_str())
            } else if row == mark.row {
                Some(mark.raw.as_str())
            } else {
                None
            };
            let text = match raw {
                Some(raw) if row == first => raw[first_offset.min(raw.len())..].to_string(),
                Some(raw) if row == last => raw[..last_offset.min(raw.len())].to_string(),
                Some(raw) => raw.to_string(),
                None => {
                    state.rows.model.row_data(row as usize).and_then(|row| whole(&row)).unwrap_or_default()
                }
            };
            parts.push(text);
        }
        code::unspaced(&parts.join("\n"))
    }

    /// Marks every text of a message; returns its text.
    pub fn select_all(&self, id: &str) -> Option<String> {
        let state = self.state.borrow();
        let mut first = None;
        let mut last = None;
        for (index, row) in state.rows.model.iter().enumerate() {
            if row.id == id && whole(&row).is_some() {
                if first.is_none() {
                    first = Some(index as i32);
                }
                last = Some(index as i32);
            }
        }
        let (first, last) = (first?, last?);
        let text = message(&state, id);
        drop(state);
        let window = self.window.upgrade()?;
        if let Some(mark) = self.mark.borrow_mut().as_mut() {
            mark.first = first;
            mark.first_offset = 0;
            mark.last = last;
            mark.last_offset = ALL as usize;
            mark.text = text.clone();
        }
        self.apply(&window, first, 0, last, ALL as usize);
        self.update_handles(&window);
        Some(text)
    }

    /// Takes the mark away, and the highlight with it.
    pub fn dismiss(&self) {
        if self.mark.borrow_mut().take().is_none() {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let span = Span::get(&window);
        span.set_active(false);
        span.set_handles(false);
        span.set_version(span.get_version().wrapping_add(1));
    }

    /// Text and first row of a finished selection across blocks.
    pub fn text(&self) -> Option<(i32, String)> {
        let drag = self.drag.borrow();
        if !drag.spanning || drag.held || drag.focus.row == drag.anchor.row {
            return None;
        }
        let down = drag.focus.row > drag.anchor.row;
        let (first, last) = if down { (&drag.anchor, &drag.focus) } else { (&drag.focus, &drag.anchor) };
        let state = self.state.borrow();
        let lines = comment::lines(&self.window.unwrap(), &state);
        let parts = (first.row..=last.row).filter_map(|index| {
            let (kind, all) = if index >= PANEL {
                let index = (index - PANEL) as usize;
                match &lines {
                    Some(lines) => {
                        // Where a part of a change starts is not in the file.
                        let line = lines.row_data(index).filter(browse::is_text)?;
                        (RowKind::Table, Some(line.text.to_string()))
                    }
                    None => state.side.rows.row_data(index).map(|row| (row.kind, whole(&row)))?,
                }
            } else {
                state.rows.model.row_data(index as usize).map(|row| (row.kind, whole(&row)))?
            };
            let text = match (&first.text, &last.text) {
                (Some(text), _) if index == first.row && first.offset > 0 => {
                    text.get(first.offset..)?.to_string()
                }
                (_, Some(text)) if index == last.row && last.offset < text.len() => {
                    text.get(..last.offset)?.to_string()
                }
                _ => all?,
            };
            Some((kind, text))
        });
        let text = match lines.is_some() && first.row >= PANEL {
            // Source: empty lines and the space at the start of a line count.
            true => parts.map(|(_, text)| text).collect::<Vec<_>>().join("\n"),
            false => join(parts.collect()),
        };
        Some((first.row, code::unspaced(&text))).filter(|(_, text)| !text.is_empty())
    }

    /// First and last row of the last press or drag that was on a text.
    pub fn place(&self) -> Option<(i32, i32)> {
        let drag = self.drag.borrow();
        let last = if drag.spanning { drag.focus.row } else { drag.anchor.row };
        drag.pressed.then(|| (drag.anchor.row.min(last), drag.anchor.row.max(last)))
    }

    /// Top and bottom of the list the drag is in.
    fn edges(&self, window: &AppWindow) -> (f32, f32) {
        if self.drag.borrow().anchor.row >= PANEL {
            let top = window.get_side_body_top();
            return (top, top + window.get_side_body_height());
        }
        (window.get_chat_top(), window.get_chat_bottom())
    }

    /// Whether a link under the pointer must not be followed.
    pub fn is_dragging(&self) -> bool {
        self.drag.borrow().spanning
    }

    pub fn press(&self, at: LogicalPosition) {
        self.clear();
        self.probe(move |this| {
            let mut drag = this.drag.borrow_mut();
            let hovered = |row| drag.blocks.iter().any(|b| b.row == row && b.hovered);
            let Some(area) = drag.areas.iter().find(|a| a.contains(at) && hovered(a.row)).copied() else {
                return;
            };
            drag.held = true;
            drag.pressed = true;
            drag.press = (at.x - area.x, at.y - area.y);
            drag.anchor = End { row: area.row, ..End::default() };
            drag.anchored = area.cell;
            drag.live = area.row;
            drop(drag);
            let scrolling = this.clone();
            this.scroller.start(TimerMode::Repeated, Duration::from_millis(40), move || scrolling.scroll());
        });
    }

    pub fn moved(&self, at: LogicalPosition) {
        let mut drag = self.drag.borrow_mut();
        drag.pointer = Some(at);
        if drag.held && !drag.working {
            drag.working = true;
            drop(drag);
            self.probe(|this| this.follow());
        }
    }

    /// Scroll while the pointer is held at the top or bottom of the chat.
    fn scroll(&self) {
        let window = self.window.unwrap();
        let (top, bottom) = self.edges(&window);
        let Some(at) = self.drag.borrow().pointer else { return };
        let over = if at.y < top + 20.0 { at.y - top - 20.0 } else { (at.y - bottom + 20.0).max(0.0) };
        if over == 0.0 {
            return;
        }
        let by = over.clamp(-60.0, 60.0) * 0.6;
        let moved = if self.drag.borrow().anchor.row >= PANEL {
            window.set_side_nudge(by);
            window.set_side_nudges(window.get_side_nudges().wrapping_add(1));
            true
        } else {
            window.invoke_scroll_chat(by)
        };
        if moved {
            let _ = window.window().dispatch_event_with_result(WindowEvent::PointerMoved { position: at });
            self.moved(at);
        }
    }

    fn send(&self, event: WindowEvent) {
        let _ = self.window.unwrap().window().dispatch_event_with_result(event);
    }

    /// Hand the drag on when the pointer reached another row.
    fn follow(&self) {
        let window = self.window.unwrap();
        let (top, bottom) = self.edges(&window);
        let mut drag = self.drag.borrow_mut();
        let Some(at) = drag.pointer.filter(|_| drag.held) else { return drag.working = false };
        let y = at.y.clamp(top + 1.0, bottom - 1.0);
        let panel = drag.anchor.row >= PANEL;
        drag.blocks.retain(|b| (b.row >= PANEL) == panel);
        let under = drag.blocks.iter().find(|b| (b.y..b.y + b.height).contains(&y)).map(|b| b.row);
        // Below the last row there is nothing more to reach.
        let last = drag.blocks.iter().max_by_key(|b| b.row).filter(|b| y >= b.y).map(|b| b.row);
        let Some(row) = under.or(last).filter(|row| *row != drag.live) else { return drag.working = false };
        let area = drag.areas.iter().find(|a| a.row == drag.live && !a.cell).copied();
        let down = row > drag.live;
        drop(drag);
        if let Some(area) = area {
            // Select up to the edge the pointer left through, then let go.
            let (x, y) = if down { (area.width + 2000.0, area.height - 2.0) } else { (-50.0, 1.0) };
            let position = LogicalPosition::new(area.x + x, area.y + y);
            self.send(WindowEvent::PointerMoved { position });
        }
        let anchored = self.drag.borrow().anchored;
        if anchored {
            return self.enter(row, area);
        }
        let live = self.drag.borrow().live;
        self.read(live, move |this, part, all| {
            let mut drag = this.drag.borrow_mut();
            drag.anchor.offset = if down { all.len().saturating_sub(part.len()) } else { part.len() };
            drag.anchor.text = Some(all);
            drag.anchored = true;
            drop(drag);
            this.enter(row, area);
        });
    }

    fn enter(&self, row: i32, from: Option<TextArea>) {
        let window = self.window.unwrap();
        let mut drag = self.drag.borrow_mut();
        drag.working = false;
        let Some(at) = drag.pointer.filter(|_| drag.held) else { return };
        drag.live = row;
        drag.spanning = true;
        let anchor = drag.anchor.clone();
        let area = drag.areas.iter().find(|a| a.row == row && !a.cell).copied();
        let press = drag.press;
        drop(drag);

        if let Some(from) = from {
            let position = LogicalPosition::new(from.x + from.width + 2000.0, from.y);
            self.send(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        }
        if let Some(area) = area {
            let (x, y) = match row {
                _ if row == anchor.row => press,
                _ if row > anchor.row => (0.5, 2.0),
                _ => (area.width - 1.0, area.height - 2.0),
            };
            let position = LogicalPosition::new(area.x + x, area.y + y);
            self.send(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
            self.send(WindowEvent::PointerMoved { position: at });
        }

        let span = Span::get(&window);
        // An anchor inside a table marks its whole row, whichever way the drag goes.
        let offset = anchor.text.is_some().then_some(anchor.offset as i32);
        let (first, last) = ((anchor.row, offset.unwrap_or(0)), (anchor.row, offset.unwrap_or(ALL)));
        let (first, last) = if row >= anchor.row { (first, (row, ALL)) } else { ((row, 0), last) };
        span.set_first_row(first.0);
        span.set_first_offset(first.1);
        span.set_last_row(last.0);
        span.set_last_offset(last.1);
        span.set_live_row(if area.is_some() { row } else { -1 });
        span.set_active(true);
        span.set_version(span.get_version().wrapping_add(1));
    }

    pub fn release(&self) {
        self.scroller.stop();
        // The hand-over may still be under way.
        let this = self.clone();
        Timer::single_shot(SETTLE * 4, move || {
            let mut drag = this.drag.borrow_mut();
            if !std::mem::take(&mut drag.held) || !drag.spanning {
                return;
            }
            let row = drag.live;
            let down = row > drag.anchor.row;
            let position = drag.pointer.unwrap_or_default();
            drop(drag);
            // The real release may have come before the press was handed on.
            this.send(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
            let mut drag = this.drag.borrow_mut();
            drag.focus = End { row, offset: if down { usize::MAX } else { 0 }, text: None };
            let native = drag.areas.iter().any(|a| a.row == row && !a.cell);
            if row == drag.anchor.row || !native {
                return;
            }
            drop(drag);
            this.read(row, move |this, part, all| {
                let offset = if down { part.len() } else { all.len().saturating_sub(part.len()) };
                let window = this.window.unwrap();
                let span = Span::get(&window);
                if down {
                    span.set_last_offset(offset as i32);
                } else {
                    span.set_first_offset(offset as i32);
                }
                this.drag.borrow_mut().focus = End { row, offset, text: Some(all) };
                span.set_live_row(-1);
                span.set_version(span.get_version().wrapping_add(1));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_around_the_finger() {
        let text = "Halo sayang, ini kode dan tautan";
        // On a letter, and on the space or comma right after a word: that word.
        assert_eq!(word_range(text, 2), (0, 4));
        assert_eq!(word_range(text, 0), (0, 4));
        assert_eq!(word_range(text, 4), (0, 4));
        assert_eq!(word_range(text, 5), (5, 11));
        assert_eq!(word_range(text, 11), (5, 11));
        assert_eq!(word_range(text, 13), (13, 16));
        assert_eq!(word_range(text, text.len()), (26, 32));
    }

    #[test]
    fn a_word_keeps_its_whole_characters() {
        // A letter with an accent, a kana and a kanji are one character each.
        let text = "hai (づ￣ ³￣)づ♡";
        assert_eq!(word_range(text, 0), (0, 3));
        assert_eq!(word_range(text, 5), (5, 8));
        assert_eq!(word_range(text, 18), (18, 21));
        assert_eq!(word_range("日本語 です", 3), (0, 9));
        assert_eq!(word_range("日本語 です", 10), (10, 16));
    }

    #[test]
    fn nothing_to_hold_takes_the_character() {
        // Punctuation with no word beside it.
        assert_eq!(word_range(" , ", 1), (1, 2));
        assert_eq!(word_range("", 0), (0, 0));
        // A position inside a character steps back to its start.
        assert_eq!(word_range("づ", 1), (0, 3));
    }

    #[test]
    fn lists_stay_together_when_copied() {
        let part = |kind, text: &str| (kind, text.to_string());
        let parts = vec![
            part(RowKind::Text, "awal\n"),
            part(RowKind::Item, "1. satu"),
            part(RowKind::Item, "2. dua"),
            part(RowKind::Quote, " "),
            part(RowKind::Text, "akhir"),
        ];
        assert_eq!(join(parts), "awal\n\n1. satu\n2. dua\n\nakhir");
    }
}
