//! The right-click menu, and quoting a selection with Ctrl+L.
//!
//! The selected text is caught from a copy that never reaches the clipboard.

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Global, Model, SharedString, Timer, VecModel};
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
