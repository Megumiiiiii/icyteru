//! Selecting text across several blocks of the chat.
//!
//! Slint selects only inside one text element. While a drag leaves its element,
//! the press is handed on to the element under the pointer, which then tracks the
//! pointer itself; the blocks in between are marked through the `Span` global, so
//! they keep their mark even when the list recycles them.

use std::{cell::RefCell, rc::Rc, time::Duration};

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

#[derive(Clone)]
pub struct Selection {
    drag: Rc<RefCell<Drag>>,
    scroller: Rc<Timer>,
    window: slint::Weak<AppWindow>,
    state: Shared,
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

    pub fn clear(&self) {
        self.scroller.stop();
        let was = std::mem::take(&mut *self.drag.borrow_mut());
        if was.spanning {
            let window = self.window.unwrap();
            let span = Span::get(&window);
            span.set_active(false);
            span.set_version(span.get_version().wrapping_add(1));
        }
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
