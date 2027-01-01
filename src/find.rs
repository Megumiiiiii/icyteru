//! Ctrl+F in the panel: every line with the words is tinted, and the current
//! place can be commented on without selecting it.

use std::time::Duration;

use slint::{ComponentHandle, Model, Timer};

use crate::{
    app::{Shared, State},
    artifact, browse, code, comment,
    select::{PANEL, Selection},
    ui::AppWindow,
};

/// A long file is approached in steps, as far rows have no known height.
const STEPS: u8 = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    row: usize,
    /// Where it is in the text as shown.
    from: usize,
    to: usize,
}

#[derive(Default)]
pub struct Finder {
    hits: Vec<Hit>,
    at: usize,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// All places of `needle` in `text`, in any case.
fn places(text: &str, needle: &str) -> Vec<(usize, usize)> {
    let needle: Vec<char> = needle.chars().map(fold).collect();
    let chars: Vec<(usize, char)> = text.char_indices().map(|(at, c)| (at, fold(c))).collect();
    let (mut found, mut index) = (Vec::new(), 0);
    while !needle.is_empty() && index + needle.len() <= chars.len() {
        let end = index + needle.len();
        if chars[index..end].iter().map(|(_, c)| c).eq(&needle) {
            found.push((chars[index].0, chars.get(end).map_or(text.len(), |(at, _)| *at)));
            index = end;
        } else {
            index += 1;
        }
    }
    found
}

/// Tint what was found; `marks` also selects the current place.
fn paint(window: &AppWindow, state: &State, marks: bool) {
    let finder = &state.finder;
    let current = finder.hits.get(finder.at);
    window.set_find_count(finder.hits.len() as i32);
    window.set_find_at(finder.at as i32 + 1);
    let Some(lines) = comment::lines(window, state) else { return };
    let can = current.and_then(|hit| lines.row_data(hit.row)).is_some_and(|line| browse::is_text(&line));
    window.set_find_can_comment(can);
    let mut hits = finder.hits.iter().peekable();
    for row in 0..lines.row_count() {
        let mut found = 0;
        while hits.next_if(|hit| hit.row == row).is_some() {
            found = 1;
        }
        let (mut from, mut to) = (-1, -1);
        if let Some(hit) = current.filter(|hit| hit.row == row) {
            found = 2;
            if marks {
                (from, to) = (hit.from as i32, hit.to as i32);
            }
        }
        let Some(mut line) = lines.row_data(row) else { continue };
        if (line.found, line.from, line.to) != (found, from, to) {
            (line.found, line.from, line.to) = (found, from, to);
            lines.set_row_data(row, line);
        }
    }
}

/// Search again, as the words or the lines are others now.
pub fn again(window: &AppWindow, state: &mut State) {
    let old = state.finder.hits.get(state.finder.at).map_or(0, |hit| hit.row);
    let needle = window.get_find_text();
    let lines = comment::lines(window, state).filter(|_| window.get_find_open() && !needle.is_empty());
    let mut hits = Vec::new();
    for (row, line) in lines.iter().flat_map(|lines| lines.iter()).enumerate() {
        // The start of a part of a change is not a line of the file.
        if browse::is_text(&line) || browse::is_entry(&line) {
            hits.extend(places(&line.text, &needle).into_iter().map(|(from, to)| Hit {
                row,
                from: code::shown(&line.text[..from]),
                to: code::shown(&line.text[..to]),
            }));
        }
    }
    let at = hits.iter().position(|hit| hit.row >= old).unwrap_or(0);
    state.finder = Finder { hits, at };
    paint(window, state, true);
}

/// A press starts a selection of its own.
pub fn rest(window: &AppWindow, state: &State) {
    if window.get_find_open() {
        paint(window, state, false);
    }
}

/// Ctrl+F: true when there is something to search in.
pub fn open(window: &AppWindow, state: &Shared, selection: &Selection) -> bool {
    if !window.get_side_open() || !window.get_page().is_empty() {
        return false;
    }
    let mut state = state.borrow_mut();
    if window.get_side_place() == browse::MADE && !window.get_side_code() {
        // Showing the source would end an app that runs.
        if window.get_side_live() || window.get_side_count() == 0 {
            return false;
        }
        window.set_side_code(true);
        artifact::show(window, &mut state);
    }
    window.set_find_open(true);
    window.set_find_asks(window.get_find_asks().wrapping_add(1));
    again(window, &mut state);
    reveal(window, &state, selection);
    true
}

fn reveal(window: &AppWindow, state: &State, selection: &Selection) {
    if let Some(hit) = state.finder.hits.get(state.finder.at) {
        approach(window.as_weak(), selection.clone(), PANEL + hit.row as i32, STEPS);
    }
}

fn approach(weak: slint::Weak<AppWindow>, selection: Selection, row: i32, left: u8) {
    if left == 0 {
        return;
    }
    let again = selection.clone();
    selection.seen(move |seen| {
        let window = weak.unwrap();
        let top = window.get_side_body_top();
        let height = window.get_side_body_height();
        let target = top + height / 3.0;
        let by = match seen.iter().find(|(index, ..)| *index == row) {
            Some((_, y, tall)) if *y >= top && y + tall <= top + height => return,
            Some((_, y, _)) => y - target,
            None => {
                let near = seen
                    .iter()
                    .filter(|(index, ..)| *index >= PANEL)
                    .min_by_key(|(index, ..)| (index - row).abs());
                near.map_or(0.0, |(index, y, tall)| y - target + (row - index) as f32 * tall)
            }
        };
        if by != 0.0 {
            window.set_side_nudge(by);
            window.set_side_nudges(window.get_side_nudges().wrapping_add(1));
        }
        Timer::single_shot(Duration::from_millis(35), move || approach(weak, again, row, left - 1));
    });
}

pub fn wire(window: &AppWindow, state: &Shared, selection: &Selection) {
    let (weak, shared, chosen) = (window.as_weak(), state.clone(), selection.clone());
    window.on_find_edited(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        again(&window, &mut state);
        reveal(&window, &state, &chosen);
    });
    let (weak, shared, chosen) = (window.as_weak(), state.clone(), selection.clone());
    window.on_find_step(move |by| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let count = state.finder.hits.len() as i32;
        if count > 0 {
            state.finder.at = (state.finder.at as i32 + by).rem_euclid(count) as usize;
            paint(&window, &state, true);
            reveal(&window, &state, &chosen);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_find_close(move || {
        let window = weak.unwrap();
        window.set_find_open(false);
        again(&window, &mut shared.borrow_mut());
        window.invoke_focus_composer();
    });
    let (weak, shared, chosen) = (window.as_weak(), state.clone(), selection.clone());
    window.on_find_comment(move || {
        let (weak, shared) = (weak.clone(), shared.clone());
        chosen.seen(move |seen| {
            let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
            let Some(row) = state.finder.hits.get(state.finder.at).map(|hit| hit.row) else { return };
            let below =
                seen.iter().find(|(index, ..)| *index == PANEL + row as i32).map(|(_, y, tall)| y + tall);
            comment::begin(&window, &mut state, row, below.unwrap_or_else(|| window.get_side_body_top()));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_in_any_case() {
        assert_eq!(places("Halo halo HALO", "halo"), [(0, 4), (5, 9), (10, 14)]);
        assert_eq!(places("aaaa", "aa"), [(0, 2), (2, 4)]);
        assert_eq!(places("x é É y", "É"), [(2, 4), (5, 7)]);
        assert!(places("abc", "").is_empty() && places("ab", "abc").is_empty());
    }
}
