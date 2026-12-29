//! Comments on what is selected in the panel. They gather in the composer and go
//! out with the next message, each with the place it is about.

use std::{rc::Rc, time::Duration};

use image::{Rgba, RgbaImage, imageops};
use slint::{
    ComponentHandle, Global, LogicalPosition, Model, Rgba8Pixel, SharedPixelBuffer, Timer, VecModel,
};

use crate::{
    app::{Shared, State},
    browse, composer, identity,
    ops::Attachment,
    select::{PANEL, Selection},
    ui::{AppWindow, Pointer, SideLine, Span},
};

/// More of a selection than this says no more about the place.
const QUOTED: usize = 60;

#[derive(Clone, Default, PartialEq)]
pub struct Comment {
    /// The place, in words.
    pub about: String,
    pub quote: String,
    pub words: String,
    /// The panel with a box around the place, where that shows no text.
    pub picture: Option<Attachment>,
}

/// Marking on a picture of the panel.
#[derive(Default)]
pub struct Boxes {
    /// The panel as it was when marking began.
    still: Option<RgbaImage>,
    /// Names the pictures apart.
    made: usize,
}

const FRAME: Rgba<u8> = Rgba([255, 45, 85, 255]);

/// A copy with a frame around a part, given in shares of the picture.
fn framed(still: &RgbaImage, left: f32, top: f32, right: f32, bottom: f32) -> RgbaImage {
    let mut picture = still.clone();
    let (width, height) = picture.dimensions();
    let at = |share: f32, all: u32| (share.clamp(0.0, 1.0) * all as f32) as u32;
    let (left, right) = (at(left, width), at(right, width));
    let (top, bottom) = (at(top, height), at(bottom, height));
    let thick = (width / 200).max(3);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let within = (left..right).contains(&x) && (top..bottom).contains(&y);
        let edge = x < left + thick || x + thick >= right || y < top + thick || y + thick >= bottom;
        if within && edge {
            *pixel = FRAME;
        }
    }
    picture
}

impl Comment {
    /// The place without the folders in front of it.
    pub fn short(&self) -> &str {
        match self.about.starts_with('"') {
            true => &self.about,
            false => self.about.rsplit(['/', '\\']).next().unwrap_or(&self.about),
        }
    }

    pub fn body(&self) -> String {
        if let Some(picture) = &self.picture {
            return format!(
                "On {}, the part framed in red in {}:\n\n{}",
                self.about, picture.name, self.words
            );
        }
        let mut quote: Vec<String> =
            self.quote.lines().take(QUOTED).map(|line| format!("> {line}").trim_end().to_string()).collect();
        let more = self.quote.lines().count().saturating_sub(QUOTED);
        if more > 0 {
            quote.push(format!("> … ({more} more lines)"));
        }
        format!("On {}:\n{}\n\n{}", self.about, quote.join("\n"), self.words)
    }
}

/// The lines the panel shows, unless it shows a laid out document.
pub fn lines(window: &AppWindow, state: &State) -> Option<Rc<VecModel<SideLine>>> {
    match window.get_side_place() == browse::MADE {
        true if window.get_side_code() => Some(state.side.lines.clone()),
        true => None,
        false => Some(state.browser.lines.clone()),
    }
}

/// "line 4", or "lines 4–9 (removed)".
fn place(lines: &[SideLine]) -> String {
    let texts: Vec<&SideLine> = lines.iter().filter(|line| browse::is_text(line)).collect();
    let (Some(first), Some(last)) = (texts.first(), texts.last()) else { return String::new() };
    let gone = if texts.iter().all(|line| browse::is_removed(line)) { " (removed)" } else { "" };
    if texts.len() == 1 {
        format!("line {}{gone}", first.number)
    } else {
        format!("lines {}–{}{gone}", first.number, last.number)
    }
}

/// What the panel shows, and which lines of it.
fn about(window: &AppWindow, state: &State, first: i32, last: i32) -> String {
    let made = window.get_side_place() == browse::MADE;
    let what = match made {
        true => format!("\"{}\", version {}", window.get_side_title(), window.get_side_version()),
        false => browse::open_name(state, window.get_side_place() == browse::CHANGES),
    };
    let numbers = lines(window, state).map(|lines| {
        let picked = (first..=last).filter_map(|row| lines.row_data((row - PANEL) as usize));
        place(&picked.collect::<Vec<_>>())
    });
    match numbers.filter(|numbers| !numbers.is_empty()) {
        Some(numbers) => format!("{what}, {numbers}"),
        None => what,
    }
}

/// A press in the panel: true when it is on the comment itself.
pub fn holds(window: &AppWindow, at: LogicalPosition) -> bool {
    let (x, y) = (window.get_mark_left(), window.get_mark_top());
    window.get_mark_stage() > 0
        && (x..x + window.get_mark_width()).contains(&at.x)
        && (y..y + window.get_mark_height()).contains(&at.y)
}

/// After a drag in the panel: offer to comment on what it selected.
pub fn offer(window: &AppWindow, state: &Shared, selection: &Selection, at: LogicalPosition) {
    let (weak, state, selection) = (window.as_weak(), state.clone(), selection.clone());
    // The end of a selection across lines is still being read.
    Timer::single_shot(Duration::from_millis(60), move || {
        let window = weak.unwrap();
        state.borrow_mut().marked = None;
        let pointer = Pointer::get(&window);
        pointer.set_asks(pointer.get_asks().wrapping_add(1));
        Timer::single_shot(Duration::from_millis(20), move || {
            let window = weak.unwrap();
            let Some((first, last)) = selection.place().filter(|(first, _)| *first >= PANEL) else { return };
            let across = selection.text().map(|(_, text)| text);
            let within = state.borrow_mut().marked.take();
            let Some(quote) = across.or(within).filter(|text| !text.trim().is_empty()) else { return };
            let about = about(&window, &state.borrow(), first, last);
            window.set_mark_quote(quote.trim().into());
            window.set_mark_about(about.as_str().into());
            state.borrow_mut().comment = Comment { about, quote, ..Comment::default() };
            window.set_mark_x(at.x);
            window.set_mark_y(at.y);
            window.set_mark_stage(1);
        });
    });
}

fn image_of(picture: &SharedPixelBuffer<Rgba8Pixel>) -> Option<RgbaImage> {
    RgbaImage::from_raw(picture.width(), picture.height(), picture.as_bytes().to_vec())
}

/// What the panel shows right now, without its bars.
fn still(window: &AppWindow) -> Option<RgbaImage> {
    if window.get_side_live() {
        return image_of(&window.get_side_frame().to_rgba8()?);
    }
    let all = image_of(&window.window().take_snapshot().ok()?)?;
    let scale = window.window().scale_factor();
    let pixels = |length: f32| (length * scale).round() as u32;
    let (width, height) = (pixels(window.get_side_body_width()), pixels(window.get_side_body_height()));
    let left = all.width().saturating_sub(width);
    Some(imageops::crop_imm(&all, left, pixels(window.get_side_body_top()), width, height).to_image())
}

fn wire_boxes(window: &AppWindow, state: &Shared) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_box_toggle(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        if window.get_box_on() {
            return window.invoke_box_end();
        }
        let Some(still) = still(&window) else {
            return window.set_notice("Could not take a picture of the panel.".into());
        };
        let (width, height) = still.dimensions();
        let shown = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(still.as_raw(), width, height);
        window.set_box_still(slint::Image::from_rgba8(shown));
        window.set_box_on(true);
        state.boxes.still = Some(still);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_box_ended(move || {
        shared.borrow_mut().boxes.still = None;
        weak.unwrap().set_box_still(Default::default());
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_box_drawn(move |left, top, right, bottom| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let boxes = &mut state.boxes;
        let Some(still) = &boxes.still else { return };
        let (width, height) = (window.get_side_body_width(), window.get_side_body_height());
        let picture = framed(still, left / width, top / height, right / width, bottom / height);
        let bytes = match identity::png(picture) {
            Ok(bytes) => bytes,
            Err(error) => return window.set_notice(format!("Could not keep the picture: {error}").into()),
        };
        boxes.made += 1;
        let name = format!("marked-{}.png", boxes.made);
        let about = format!("\"{}\", version {}", window.get_side_title(), window.get_side_version());
        window.set_mark_about(about.as_str().into());
        window.set_mark_quote("The framed part, sent as a picture".into());
        let picture = Some(Attachment { name, mime: "image/png".into(), bytes: bytes.into() });
        state.comment = Comment { about, picture, ..Comment::default() };
        window.set_mark_x(window.get_width_of_window() - width + left + 20.0);
        window.set_mark_y(window.get_side_body_top() + bottom);
        window.set_mark_stage(2);
    });
}

/// Write about one line right away.
pub fn begin(window: &AppWindow, state: &mut State, row: usize, below: f32) {
    let Some(line) = lines(window, state).and_then(|lines| lines.row_data(row)) else { return };
    let index = PANEL + row as i32;
    let (about, quote) = (about(window, state, index, index), line.text.to_string());
    window.set_mark_quote(quote.trim().into());
    window.set_mark_about(about.as_str().into());
    state.comment = Comment { about, quote, ..Comment::default() };
    window.set_mark_x(window.get_chat_end() + 60.0);
    window.set_mark_y(below);
    window.set_mark_stage(2);
}

pub fn wire(window: &AppWindow, state: &Shared, selection: &Selection) {
    wire_boxes(window, state);
    let weak = window.as_weak();
    window.on_mark_opened(move || {
        let weak = weak.clone();
        // The text that had the focus drops its own mark when the field takes it.
        Timer::single_shot(Duration::from_millis(30), move || {
            let window = weak.unwrap();
            let span = Span::get(&window);
            span.set_version(span.get_version().wrapping_add(1));
        });
    });
    let selection = selection.clone();
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_mark_add(move |words| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        window.set_mark_stage(0);
        let comment = Comment { words: words.trim().into(), ..std::mem::take(&mut state.comment) };
        if !comment.words.is_empty() && !comment.about.is_empty() {
            composer::comment(&window, &mut state, comment);
        }
        drop(state);
        selection.clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_says_where_it_belongs() {
        let line = |kind, number: &str| SideLine { kind, number: number.into(), ..Default::default() };
        assert_eq!(place(&[line(3, "4")]), "line 4");
        assert_eq!(place(&[line(6, "1"), line(5, "4"), line(4, "4"), line(3, "9")]), "lines 4–9");
        assert_eq!(place(&[line(5, "7"), line(5, "8")]), "lines 7–8 (removed)");
        assert_eq!(place(&[]), "");
        let comment = Comment {
            about: "a.rs, line 4".into(),
            quote: "a\n\nb".into(),
            words: "ganti".into(),
            picture: None,
        };
        assert_eq!(comment.body(), "On a.rs, line 4:\n> a\n>\n> b\n\nganti");
        assert_eq!(
            Comment { about: "the change of /a/b.rs, line 2".into(), ..comment.clone() }.short(),
            "b.rs, line 2"
        );
        let long = Comment { quote: "x\n".repeat(QUOTED + 5), ..comment };
        assert!(long.body().contains("> … (5 more lines)"));
    }

    #[test]
    fn a_box_is_drawn_on_a_copy() {
        let still = RgbaImage::from_pixel(100, 50, Rgba([0, 0, 0, 255]));
        let framed = framed(&still, 0.2, 0.2, 0.6, 0.8);
        for (x, y, red) in [(20, 10, true), (59, 39, true), (40, 25, false), (19, 10, false), (60, 39, false)]
        {
            assert_eq!(*framed.get_pixel(x, y) == FRAME, red, "{x} {y}");
        }
        let picture =
            Attachment { name: "marked-1.png".into(), mime: "image/png".into(), bytes: vec![].into() };
        let comment = Comment {
            about: "\"Dino\", version 1".into(),
            words: "kecil".into(),
            picture: Some(picture),
            ..Comment::default()
        };
        assert_eq!(
            comment.body(),
            "On \"Dino\", version 1, the part framed in red in marked-1.png:\n\nkecil"
        );
        // It goes out as a file, once, also when the message comes back.
        let mut draft = crate::ops::Draft { comments: vec![comment], ..Default::default() };
        draft.attach_marks();
        draft.attach_marks();
        assert_eq!(draft.files.len(), 1);
        assert!(draft.comments[0].body().contains("marked-1.png"));
    }
}
