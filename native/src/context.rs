//! The right-click menu, and quoting a selection with Ctrl+L.
//!
//! The selected text is caught from a copy that never reaches the clipboard.

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Global, LogicalPosition, Model, SharedString, Timer, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::Shared,
    client::Command,
    code, platform,
    select::{self, Selection},
    sessions,
    ui::{AppWindow, MenuItem, Pointer},
};

#[derive(Default)]
struct Ask {
    /// Message and text of the selection.
    selection: Option<(String, String)>,
    /// What is under the pointer: its kind and id.
    target: Option<(String, String)>,
}

fn show(window: &AppWindow, items: &[(&str, &str)]) {
    let item = |(action, label): &(&str, &str)| MenuItem { action: (*action).into(), label: (*label).into() };
    window.set_context_items(Rc::new(VecModel::from(items.iter().map(item).collect::<Vec<_>>())).into());
}

fn show_text(window: &AppWindow, items: &[(&str, &str)]) {
    let item = |(action, label): &(&str, &str)| MenuItem { action: (*action).into(), label: (*label).into() };
    window.set_text_items(Rc::new(VecModel::from(items.iter().map(item).collect::<Vec<_>>())).into());
}

fn quote(window: &AppWindow, text: &str) {
    let quoted: Vec<String> = text.lines().map(|line| format!("> {line}")).collect();
    let draft = window.get_draft();
    let before = if draft.trim().is_empty() { String::new() } else { format!("{}\n\n", draft.trim_end()) };
    window.set_draft(format!("{before}{}\n\n", quoted.join("\n")).into());
    window.invoke_focus_composer();
}

pub fn wire(
    window: &AppWindow,
    state: &Shared,
    commands: &mpsc::UnboundedSender<Command>,
    selection: &Selection,
) {
    let ask = Rc::new(RefCell::new(Ask::default()));
    let pointer = Pointer::get(window);

    pointer.on_before_copy(platform::catch_copy);
    let shared = ask.clone();
    let rows = state.clone();
    pointer.on_selected(move |id| {
        let text = platform::caught();
        if id == "panel" {
            rows.borrow_mut().marked = Some(code::unspaced(&text));
            return;
        }
        let text = code::unspaced(text.trim());
        shared.borrow_mut().selection = (!text.is_empty()).then(|| (id.into(), text));
    });
    let shared = ask.clone();
    pointer.on_target(move |kind, id| shared.borrow_mut().target = Some((kind.into(), id.into())));

    // A finger held on a message selects its word at once, as in Telegram. The
    // menu of what can be done with it follows.
    let (weak, shared, spans, rows) = (window.as_weak(), ask.clone(), selection.clone(), state.clone());
    window.on_hold_text(move |x, y| {
        *shared.borrow_mut() = Ask::default();
        let (weak, shared, rows) = (weak.clone(), shared.clone(), rows.clone());
        spans.select_word(LogicalPosition::new(x, y), move |_, found| {
            let window = weak.unwrap();
            let Some((line, text)) = found else {
                window.set_context_x(x);
                window.set_context_y(y);
                window.invoke_ask(false);
                return;
            };
            let id = rows
                .borrow()
                .rows
                .model
                .row_data(line as usize)
                .map(|row| row.id.to_string())
                .unwrap_or_default();
            let mut ask = shared.borrow_mut();
            ask.target = Some(("message".into(), id.clone()));
            ask.selection = Some((id, text));
            drop(ask);
            window.set_text_x(x);
            window.set_text_y(y);
            let items = [("copy", "Copy"), ("reply", "Reply"), ("quote", "Quote"), ("all", "Select all")];
            show_text(&window, &items);
        });
    });

    // The finger moves after the hold: the same word or more text is marked. On a phone
    // the row that went down keeps the finger, and tells where it is; a mouse sends it
    // straight to the window.
    let drag = {
        let (shared, spans) = (ask.clone(), selection.clone());
        move |x: f32, y: f32| {
            let Some(text) = spans.extend(LogicalPosition::new(x, y)) else {
                return;
            };
            let id = shared.borrow().selection.as_ref().map(|(id, _)| id.clone());
            if let Some(id) = id {
                shared.borrow_mut().selection = Some((id, text));
            }
        }
    };
    window.on_drag_text(move |x, y| drag(x, y));

    let (shared, spans) = (ask.clone(), selection.clone());
    window.on_drag_handle(move |is_start, x, y| {
        let Some(text) = spans.drag_handle(is_start, LogicalPosition::new(x, y)) else {
            return;
        };
        let id = shared.borrow().selection.as_ref().map(|(id, _)| id.clone());
        if let Some(id) = id {
            shared.borrow_mut().selection = Some((id, text));
        }
    });

    let (weak, shared, spans) = (window.as_weak(), ask.clone(), selection.clone());
    window.on_pick_text(move |action| {
        let window = weak.unwrap();
        match action.as_str() {
            "dismiss" => {
                spans.dismiss();
                show_text(&window, &[]);
                *shared.borrow_mut() = Ask::default();
            }
            "all" => {
                let id = shared.borrow().target.as_ref().map(|(_, id)| id.clone()).unwrap_or_default();
                if let Some(text) = spans.select_all(&id) {
                    shared.borrow_mut().selection = Some((id, text));
                }
            }
            action => {
                let Ask { selection, .. } = std::mem::take(&mut *shared.borrow_mut());
                spans.dismiss();
                show_text(&window, &[]);
                let Some((id, text)) = selection else {
                    return;
                };
                match action {
                    "copy" => window.invoke_copy(text.into()),
                    "reply" => {
                        window.invoke_reply(id.into(), text.into());
                        window.invoke_focus_composer();
                    }
                    "quote" => quote(&window, &text),
                    _ => {}
                }
            }
        }
    });

    let (weak, shared) = (window.as_weak(), ask.clone());
    let (spans, rows) = (selection.clone(), state.clone());
    window.on_ask(move |quoting| {
        let window = weak.unwrap();
        *shared.borrow_mut() = Ask::default();
        let pointer = Pointer::get(&window);
        pointer.set_asks(pointer.get_asks().wrapping_add(1));
        let (weak, shared, spans, rows) = (weak.clone(), shared.clone(), spans.clone(), rows.clone());
        // The answers arrive while the window handles this change.
        Timer::single_shot(Duration::from_millis(20), move || {
            let window = weak.unwrap();
            let mut ask = shared.borrow_mut();
            if let Some((row, text)) = spans.text() {
                let id = rows.borrow().rows.model.row_data(row as usize).map(|row| row.id.to_string());
                ask.selection = Some((id.unwrap_or_default(), text));
            }
            if quoting {
                if let Some((_, text)) = &ask.selection {
                    quote(&window, text);
                    spans.clear();
                }
                return;
            }
            match ask.target.as_ref().map(|(kind, _)| kind.as_str()) {
                Some("message") if ask.selection.is_some() => {
                    show(
                        &window,
                        &[("reply", "Reply"), ("quote", "Quote (Ctrl+L)"), ("copy", "Copy (Ctrl+C)")],
                    );
                }
                Some("message") if window.get_on_android() => {
                    // Dragging a finger scrolls, so text is picked on a page of its own.
                    let items = [
                        ("reply", "Reply"),
                        ("quote", "Quote message"),
                        ("copy", "Copy message"),
                        ("select", "Select text"),
                    ];
                    show(&window, &items);
                }
                Some("message") => {
                    let items = [("reply", "Reply"), ("quote", "Quote message"), ("copy", "Copy message")];
                    show(&window, &items);
                }
                Some("media") => show(&window, &[("open", "Open"), ("save", "Save as…")]),
                Some("session") => {
                    let id = ask.target.as_ref().map_or("", |(_, id)| id.as_str());
                    show(&window, &sessions::menu(&rows.borrow(), id));
                }
                _ if window.get_over_composer() => {
                    let items = [
                        ("cut", "Cut"),
                        ("copy-draft", "Copy"),
                        ("paste", "Paste"),
                        ("select-all", "Select all"),
                    ];
                    show(&window, &items);
                }
                _ => {}
            }
        });
    });

    let (weak, state, tx) = (window.as_weak(), state.clone(), commands.clone());
    let spans = selection.clone();
    window.on_context_pick(move |action| {
        let window = weak.unwrap();
        let Ask { selection, target, .. } = std::mem::take(&mut *ask.borrow_mut());
        let Some((kind, id)) = target else { return };
        match (kind.as_str(), action.as_str()) {
            ("media", action) => {
                let name: SharedString = id.rsplit(['/', '\\']).next().unwrap_or(&id).into();
                if action == "open" {
                    window.invoke_open_media(id.into());
                } else {
                    window.invoke_save_media(id.into(), name);
                }
            }
            ("session", action) => sessions::pick(&window, &state, &tx, action, id),
            (_, action) => {
                if action == "select" {
                    let text = select::message(&state.borrow(), &id);
                    return window.set_select_text(text.into());
                }
                let whole = |id: &str| {
                    let state = state.borrow();
                    state.view.messages.iter().find(|m| m.id == id).map(|m| m.text.clone())
                };
                let Some((id, text)) = selection.or_else(|| Some((id.clone(), whole(&id)?))) else { return };
                match action {
                    "reply" => {
                        window.invoke_reply(id.into(), text.into());
                        window.invoke_focus_composer();
                    }
                    "quote" => quote(&window, &text),
                    _ => return window.invoke_copy(text.into()),
                }
                spans.clear();
            }
        }
    });
}
