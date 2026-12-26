//! The right-click menu, and quoting a selection with Ctrl+L.
//!
//! Slint shows a selection but does not hand out its text, only `copy()`. So the
//! text is taken through the clipboard, whose content is put back right after.

use std::{cell::RefCell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Global, SharedString, Timer, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::Shared,
    client::Command,
    composer,
    ui::{AppWindow, MenuItem, Pointer},
};

enum Saved {
    Text(String),
    Picture(arboard::ImageData<'static>),
}

#[derive(Default)]
struct Ask {
    saved: Option<Saved>,
    /// Message and text of the selection.
    selection: Option<(String, String)>,
    /// What is under the pointer: its kind and id.
    target: Option<(String, String)>,
}

fn save_clipboard() -> Option<Saved> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    clipboard.get_text().map(Saved::Text).or_else(|_| clipboard.get_image().map(Saved::Picture)).ok()
}

fn take_copy(saved: Option<Saved>) -> Option<String> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let text = clipboard.get_text().ok();
    let _ = match saved {
        Some(Saved::Text(text)) => clipboard.set_text(text),
        Some(Saved::Picture(picture)) => clipboard.set_image(picture),
        None => clipboard.clear(),
    };
    text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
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

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let ask = Rc::new(RefCell::new(Ask::default()));
    let pointer = Pointer::get(window);

    let shared = ask.clone();
    pointer.on_before_copy(move || shared.borrow_mut().saved = save_clipboard());
    let shared = ask.clone();
    pointer.on_selected(move |id| {
        let mut ask = shared.borrow_mut();
        let saved = ask.saved.take();
        ask.selection = take_copy(saved).map(|text| (id.into(), text));
    });
    let shared = ask.clone();
    pointer.on_target(move |kind, id| shared.borrow_mut().target = Some((kind.into(), id.into())));

    let (weak, shared) = (window.as_weak(), ask.clone());
    window.on_ask(move |quoting| {
        let window = weak.unwrap();
        *shared.borrow_mut() = Ask::default();
        let pointer = Pointer::get(&window);
        pointer.set_asks(pointer.get_asks().wrapping_add(1));
        let (weak, shared) = (weak.clone(), shared.clone());
        // The answers arrive while the window handles this change.
        Timer::single_shot(Duration::from_millis(20), move || {
            let window = weak.unwrap();
            let ask = shared.borrow();
            if quoting {
                if let Some((_, text)) = &ask.selection {
                    quote(&window, text);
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
                Some("message") => {
                    let items = [("reply", "Reply"), ("quote", "Quote message"), ("copy", "Copy message")];
                    show(&window, &items);
                }
                Some("media") => show(&window, &[("open", "Open"), ("save", "Save as…")]),
                Some("session") => {
                    show(&window, &[("open", "Open chat"), ("mention", "Mention in this chat")])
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
            ("session", "open") => drop(tx.send(Command::Open(id))),
            ("session", _) => composer::mention(&window, &state, &id),
            (_, action) => {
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
                    _ => window.invoke_copy(text.into()),
                }
            }
        }
    });
}
