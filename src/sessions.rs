//! The chat list: what it shows and in which order, its menu, and exporting a chat.

use std::{rc::Rc, sync::Arc};

use regex_lite::Regex;
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, Session},
    composer, media,
    settings::Settings,
    threads,
    transcript::{Message, Role, Transcript},
    ui::{AppWindow, Drag, ProfileItem, SessionItem, TabItem},
};

const GROUPS: [&str; 9] =
    ["Telegram", "Discord", "Slack", "WhatsApp", "Signal", "Desktop", "Local", "Terminal", "API"];

fn source_label(source: &str) -> String {
    let label = match source.to_lowercase().as_str() {
        "telegram" => "Telegram",
        "discord" => "Discord",
        "slack" => "Slack",
        "whatsapp" => "WhatsApp",
        "signal" => "Signal",
        "cli" | "tui" => "Terminal",
        "local" => "Local",
        "gui" | "desktop" => "Desktop",
        "api" => "API",
        "acp" => "Editor",
        "" => "Chat",
        _ => source,
    };
    label.into()
}

fn item(session: &Session, active: &str) -> SessionItem {
    let source = if session.source.is_empty() { String::new() } else { source_label(&session.source) };
    let model = session.model.rsplit('/').next().unwrap_or("");
    let detail =
        [source.as_str(), model].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    SessionItem {
        id: session.id.as_str().into(),
        title: session.title.as_str().into(),
        detail: detail.into(),
        active: session.id == active,
        running: session.running,
        pinned: session.pinned,
        ..Default::default()
    }
}

/// Names a chat with threads among the folded groups.
fn fold_key(id: &str) -> String {
    format!("thread:{id}")
}

/// Threads stand under the chat they came from. A search and a pin take them out.
fn nest(found: &[&Session], active: &str, needle: &str, settings: &Settings) -> Vec<SessionItem> {
    let above = |s: &Session| {
        let root = threads::root(&settings.threads, &s.id);
        let below =
            needle.is_empty() && !s.pinned && root != s.id && found.iter().any(|other| other.id == root);
        below.then(|| root.to_string())
    };
    let parents: Vec<Option<String>> = found.iter().map(|s| above(s)).collect();
    let mut out = Vec::new();
    for (session, _) in found.iter().zip(&parents).filter(|(_, parent)| parent.is_none()) {
        let own = || found.iter().zip(&parents).filter(|(_, parent)| parent.as_deref() == Some(&session.id));
        let count = own().count() as i32;
        let open = !settings.folded.contains(&fold_key(&session.id));
        // Folded away, their work still shows.
        let busy = !open && own().any(|(thread, _)| thread.running);
        let shown = item(session, active);
        out.push(SessionItem { threads: count, open, running: shown.running || busy, ..shown });
        if open {
            out.extend(own().map(|(thread, _)| SessionItem { below: true, ..item(thread, active) }));
        }
    }
    out
}

fn arrange(sessions: &[Session], needle: &str, active: &str, settings: &Settings) -> Vec<SessionItem> {
    let needle = needle.trim().to_lowercase();
    let mut found: Vec<&Session> = sessions
        .iter()
        .filter(|s| {
            let label = source_label(&s.source);
            [&s.title, &s.preview, &s.source, &label].iter().any(|text| text.to_lowercase().contains(&needle))
        })
        .collect();
    // Pinned chats keep the order they were dragged to; the rest stays as it came.
    let place = |s: &Session| settings.pins.iter().position(|id| *id == s.id).unwrap_or(usize::MAX);
    found.sort_by_key(|s| if s.pinned { (0, place(s)) } else { (1, 0) });
    if !settings.grouped {
        return nest(&found, active, &needle, settings);
    }
    let mut labels: Vec<String> = Vec::new();
    for session in &found {
        let label = source_label(&session.source);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    let rank = |label: &str| GROUPS.iter().position(|g| *g == label).unwrap_or(GROUPS.len());
    labels.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
    let mut out = Vec::new();
    for label in labels {
        let members: Vec<_> = found.iter().filter(|s| source_label(&s.source) == label).collect();
        // A search looks into closed groups as well.
        let open = !needle.is_empty() || !settings.folded.contains(&label);
        out.push(SessionItem {
            header: true,
            open,
            title: label.as_str().into(),
            detail: members.len().to_string().into(),
            running: members.iter().any(|s| s.running),
            ..Default::default()
        });
        if open {
            // The heading already names the source.
            let bare: Vec<Session> =
                members.into_iter().map(|s| Session { source: String::new(), ..(**s).clone() }).collect();
            out.extend(nest(&bare.iter().collect::<Vec<_>>(), active, &needle, settings));
        }
    }
    out
}

pub fn paint(window: &AppWindow, state: &State) {
    // Rows must stay where they are while one of them is renamed or dragged.
    if !window.get_renaming().is_empty() || !window.global::<Drag>().get_id().is_empty() {
        return;
    }
    let next = arrange(&state.view.sessions, &window.get_search(), &state.view.active, &state.settings);
    if state.sessions.row_count() != next.len() {
        return state.sessions.set_vec(next);
    }
    for (index, item) in next.into_iter().enumerate() {
        if state.sessions.row_data(index).as_ref() != Some(&item) {
            state.sessions.set_row_data(index, item);
        }
    }
}

/// Put `id` next to `over` in the order of the pinned chats.
fn move_pin(settings: &mut Settings, sessions: &[Session], id: &str, over: &str, after: bool) {
    let shown = arrange(sessions, "", "", &Settings { grouped: false, ..settings.clone() });
    let mut pins: Vec<String> = shown.iter().filter(|i| i.pinned).map(|i| i.id.to_string()).collect();
    if id == over || !pins.iter().any(|p| p == id) {
        return;
    }
    pins.retain(|p| p != id);
    let Some(at) = pins.iter().position(|p| p == over) else { return };
    pins.insert(at + usize::from(after), id.into());
    // Pins of other agents keep their places.
    pins.extend(
        std::mem::take(&mut settings.pins).into_iter().filter(|p| !sessions.iter().any(|s| s.id == *p)),
    );
    settings.pins = pins;
}

/// A round picture in the exact size it is drawn in; clipping and scaling are
/// both coarse without a GPU.
pub fn round(picture: &image::RgbaImage, size: u32) -> slint::Image {
    let mut small = image::imageops::resize(picture, size, size, image::imageops::FilterType::Triangle);
    let radius = size as f32 / 2.0;
    for (x, y, pixel) in small.enumerate_pixels_mut() {
        let away = (x as f32 + 0.5 - radius).hypot(y as f32 + 0.5 - radius);
        pixel[3] = (f32::from(pixel[3]) * (radius - away + 0.5).clamp(0.0, 1.0)) as u8;
    }
    slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(small.as_raw(), size, size))
}

pub fn paint_profiles(window: &AppWindow, state: &State) {
    let view = &state.view;
    let scale = window.window().scale_factor();
    let picture = |name: &str, size: f32| {
        view.avatars.get(name).map(|picture| round(picture, (size * scale).round() as u32))
    };
    let items = view.profiles.iter().map(|p| {
        let model = p.model.rsplit('/').next().unwrap_or("");
        let standard = if p.name == "default" { "Default" } else { "" };
        let detail = [standard, model].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        let shown = picture(&p.name, 46.0);
        ProfileItem {
            name: p.name.as_str().into(),
            label: p.label.as_str().into(),
            detail: detail.into(),
            initial: p.label.chars().next().unwrap_or('H').to_uppercase().to_string().into(),
            has_picture: shown.is_some(),
            picture: shown.unwrap_or_default(),
            current: p.name == view.profile,
            pinned: p.pinned,
            hidden: p.hidden,
        }
    });
    let (hidden, shown): (Vec<_>, Vec<_>) = items.partition(|p| p.hidden);
    let current = shown.iter().chain(&hidden).find(|p| p.current).cloned();
    window.set_assistant(current.as_ref().map_or("Hermes".into(), |p| p.label.clone()));
    window.set_assistant_initial(current.map_or("H".into(), |p| p.initial));
    let small = picture(&view.profile, 30.0);
    window.set_assistant_has_picture(small.is_some());
    window.set_assistant_picture(small.unwrap_or_default());
    // Cards stand in pairs.
    let pairs = |items: Vec<ProfileItem>| {
        let rows = items.chunks(2).map(|pair| ModelRc::from(Rc::new(VecModel::from(pair.to_vec()))));
        ModelRc::from(Rc::new(VecModel::from(rows.collect::<Vec<_>>())))
    };
    window.set_agent_count_shown(shown.len() as i32);
    window.set_hidden_agents(hidden.len() as i32);
    window.set_agent_cards(pairs(shown));
    window.set_hidden_cards(pairs(hidden));
}

/// What a right click on a chat offers.
pub fn menu(state: &State, id: &str) -> Vec<(&'static str, &'static str)> {
    let pinned = state.view.sessions.iter().any(|s| s.id == id && s.pinned);
    let thoughts = state.settings.thoughts_of.get(&format!("{}/{id}", state.view.profile));
    vec![
        ("open", "Open chat"),
        ("mention", "Mention in this chat"),
        if pinned { ("unpin", "Unpin") } else { ("pin", "Pin to the top") },
        ("rename", "Rename"),
        ("thread", "New thread…"),
        ("branch", "Branch this chat"),
        if thoughts.copied().unwrap_or(state.settings.thoughts) {
            ("hide-thoughts", "Hide reasoning in this chat")
        } else {
            ("show-thoughts", "Show reasoning in this chat")
        },
        ("copy-id", "Copy session ID"),
        ("export", "Export as Markdown…"),
    ]
}

/// Ask what a new thread of this chat should do.
pub fn ask_thread(window: &AppWindow, parent: &str, title: &str) {
    window.set_thread_parent(parent.into());
    window.set_thread_title(title.into());
    window.set_menu("thread".into());
}

pub fn pick(
    window: &AppWindow,
    state: &Shared,
    commands: &mpsc::UnboundedSender<Command>,
    action: &str,
    id: String,
) {
    match action {
        "open" => drop(commands.send(Command::Open(id))),
        "mention" => composer::mention(window, state, &id),
        "pin" | "unpin" => drop(commands.send(Command::Pin(id, action == "pin"))),
        "rename" => window.set_renaming(id.into()),
        "thread" => ask_thread(window, &id, ""),
        "copy-id" => window.invoke_copy(id.into()),
        "show-thoughts" | "hide-thoughts" => {
            let mut state = state.borrow_mut();
            let (key, show) = (format!("{}/{id}", state.view.profile), action == "show-thoughts");
            // Only what differs from the setting is kept.
            if show == state.settings.thoughts {
                state.settings.thoughts_of.remove(&key);
            } else {
                state.settings.thoughts_of.insert(key, show);
            }
            let _ = state.settings.save();
            if state.view.active == id {
                let _ = commands.send(Command::ShowThoughts(show));
                crate::app::repaint(&mut state);
            }
        }
        "branch" => drop(commands.send(Command::Branch(id))),
        _ => export(window, state, commands, id),
    }
}

fn export(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>, id: String) {
    let Some(session) = state.borrow().view.sessions.iter().find(|s| s.id == id).cloned() else { return };
    let Some(target) = media::pick_target(&file_name(&session)) else { return };
    window.set_notice("Exporting the chat…".into());
    let weak = window.as_weak();
    let done = Box::new(move |rows: Result<Vec<serde_json::Value>, String>| {
        let saved = rows.and_then(|rows| {
            let text = markdown(&session, &Transcript::from_rows(&rows).messages);
            std::fs::write(&target, text).map_err(|e| e.to_string())
        });
        media::notify(&weak, media::saved_note(&target, saved));
    });
    let _ = commands.send(Command::ReadWhole(id, done));
}

fn file_name(session: &Session) -> String {
    let mut slug = String::new();
    for letter in session.title.to_lowercase().chars() {
        if letter.is_alphanumeric() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.chars().take(48).collect();
    let slug = slug.trim_end_matches('-');
    let id: String = session.id.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    format!("{}-{id}.md", if slug.is_empty() { "chat" } else { slug })
}

fn markdown(session: &Session, messages: &[Arc<Message>]) -> String {
    let mut out = format!("# {}\n\n- Chat ID: `{}`\n", session.title, session.id);
    if !session.model.is_empty() {
        out += &format!("- Model: `{}`\n", session.model);
    }
    out += &format!("- Exported: {}\n- Redacted: true\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    let secrets = Secrets::new();
    for message in messages {
        let notice = message.notice.as_ref();
        let text = secrets.hide(notice.map_or(message.text.trim(), |notice| &notice.body));
        if text.is_empty() && message.tools.is_empty() && message.media.is_empty() {
            continue;
        }
        out += &match (message.role, notice) {
            (_, Some(notice)) => format!("\n## {}\n", notice.title),
            (Role::User, _) => "\n## User\n".into(),
            _ => "\n## Assistant\n".into(),
        };
        if !text.is_empty() {
            out += &format!("\n{text}\n");
        }
        if !message.media.is_empty() || !message.tools.is_empty() {
            out.push('\n');
        }
        for file in &message.media {
            out += &format!("- File: `{}`\n", file.name);
        }
        for tool in &message.tools {
            out += &format!("- Tool: `{}`\n", tool.name);
        }
    }
    out
}

/// Keeps keys and passwords out of exported files, like the main app.
struct Secrets(Vec<(Regex, &'static str)>);

impl Secrets {
    fn new() -> Self {
        let patterns = [
            (
                r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
                "[redacted private key]",
            ),
            (r"\b(?:sk|rk)-(?:ant-)?[A-Za-z0-9_-]{16,}", "[redacted key]"),
            (r"\b(?:ghp|gho|ghs|ghu|github_pat)_[A-Za-z0-9_]{16,}", "[redacted token]"),
            (r"\bxox[baprs]-[A-Za-z0-9-]{10,}", "[redacted token]"),
            (r"\bAKIA[0-9A-Z]{16}\b", "[redacted key]"),
            (r"\bAIza[0-9A-Za-z_-]{35}", "[redacted key]"),
            (r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}", "[redacted jwt]"),
            (r"(?i)\bbearer\s+[A-Za-z0-9._-]{20,}", "Bearer [redacted]"),
            (r"(?i)([?&](?:token|ticket|api_key)=)[^&\s]+", "${1}[redacted]"),
            (
                r#"(?i)\b(password|passwd|passphrase|secret|token|api[_-]?key|private[_-]?key)\b(\s*[:=]\s*)("[^"]*"|'[^']*'|[^\s,;]+)"#,
                "${1}${2}[redacted]",
            ),
        ];
        Self(patterns.map(|(pattern, with)| (Regex::new(pattern).unwrap(), with)).into())
    }

    fn hide(&self, text: &str) -> String {
        self.0
            .iter()
            .fold(text.to_string(), |text, (pattern, with)| pattern.replace_all(&text, *with).into_owned())
    }
}

pub fn paint_tabs(window: &AppWindow, state: &State) {
    let items: Vec<TabItem> = state
        .open_tabs
        .iter()
        .map(|id| {
            let row = state.view.sessions.iter().find(|s| s.id == *id);
            let title = row
                .map(|s| s.title.as_str())
                .filter(|t| !t.is_empty())
                .or_else(|| (state.view.active == *id).then_some(state.view.title.as_str()))
                .unwrap_or("Chat");
            let running =
                row.is_some_and(|s| s.running) || (state.view.active == *id && state.view.streaming);
            TabItem { id: id.as_str().into(), title: title.into(), active: state.view.active == *id, running }
        })
        .collect();
    window.set_open_tabs(Rc::new(VecModel::from(items)).into());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    window.set_group_chats(state.borrow().settings.grouped);
    window.set_sidebar_width(state.borrow().settings.sidebar.clamp(200.0, 440.0));
    window.set_split_ratio(state.borrow().settings.split.clamp(0.2, 0.8));

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_sidebar_resized(move || {
        let mut state = shared.borrow_mut();
        state.settings.sidebar = weak.unwrap().get_sidebar_width();
        let _ = state.settings.save();
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_split_resized(move || {
        let mut state = shared.borrow_mut();
        state.settings.split = weak.unwrap().get_split_ratio().clamp(0.2, 0.8);
        let _ = state.settings.save();
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_session_dropped(move |zone| {
        let window = weak.unwrap();
        let drag = window.global::<Drag>();
        let (id, over, after) = (drag.get_id(), drag.get_over(), drag.get_after());
        drag.set_id("".into());
        drag.set_over("".into());
        if zone == 1 {
            return composer::mention(&window, &shared, &id);
        }
        if zone == 3 && !id.is_empty() {
            let _ = tx.send(Command::OpenSplit(id.to_string()));
            return;
        }
        let mut state = shared.borrow_mut();
        if zone == 2 && !id.is_empty() {
            if !state.view.active.is_empty() && !state.open_tabs.iter().any(|t| t == &state.view.active) {
                let active = state.view.active.clone();
                state.open_tabs.push(active);
            }
            if !state.open_tabs.iter().any(|t| t == id.as_str()) {
                state.open_tabs.push(id.to_string());
            }
            paint_tabs(&window, &state);
            let _ = tx.send(Command::Open(id.to_string()));
            return;
        }
        if !over.is_empty() {
            let sessions = state.view.sessions.clone();
            move_pin(&mut state.settings, &sessions, &id, &over, after);
            let _ = state.settings.save();
        }
        paint(&window, &state);
    });

    let (shared, tx) = (state.clone(), commands.clone());
    window.on_tab_select(move |id| {
        let active = shared.borrow().view.active.clone();
        if !id.is_empty() && id.as_str() != active {
            let _ = tx.send(Command::Open(id.to_string()));
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_tab_close(move |id| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let Some(pos) = state.open_tabs.iter().position(|t| t == id.as_str()) else { return };
        let closing_active = state.view.active == id.as_str();
        state.open_tabs.remove(pos);
        let next = if closing_active && !state.open_tabs.is_empty() {
            let idx = pos.min(state.open_tabs.len() - 1);
            Some(state.open_tabs[idx].clone())
        } else {
            None
        };
        if state.open_tabs.len() <= 1 {
            state.open_tabs.clear();
        }
        paint_tabs(&window, &state);
        if let Some(target) = next {
            let _ = tx.send(Command::Open(target));
        }
    });

    let tx = commands.clone();
    window.on_tab_new(move || {
        let _ = tx.send(Command::NewChat);
    });

    let (shared, tx) = (state.clone(), commands.clone());
    window.on_select_profile(move |name| {
        let mut state = shared.borrow_mut();
        state.settings.profile = name.to_string();
        let _ = state.settings.save();
        let _ = tx.send(Command::SelectProfile(name.into()));
    });

    let tx = commands.clone();
    window.on_pin_agent(move |name, pinned| drop(tx.send(Command::PinProfile(name.into(), pinned))));

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_hide_agent(move |name, hidden| {
        let _ = tx.send(Command::HideProfile(name.to_string(), hidden));
        // The open agent leaves the list, so another one takes its place.
        let view = &shared.borrow().view;
        let next = view.profiles.iter().find(|p| !p.hidden && p.name != name.as_str());
        if let (true, Some(next)) = (hidden && view.profile == name.as_str(), next) {
            let (weak, next) = (weak.clone(), next.name.clone());
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                weak.unwrap().invoke_select_profile(next.into());
            });
        }
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_search_changed(move || paint(&weak.unwrap(), &shared.borrow()));

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_toggle_group(move |label| {
        let mut state = shared.borrow_mut();
        let folded = &mut state.settings.folded;
        match folded.iter().position(|f| *f == label.as_str()) {
            Some(index) => drop(folded.remove(index)),
            None => folded.push(label.into()),
        }
        let _ = state.settings.save();
        paint(&weak.unwrap(), &state);
    });

    let tx = commands.clone();
    window.on_start_thread(move |parent, title, task| {
        let title: String = title.trim().chars().take(100).collect();
        drop(tx.send(Command::NewThread { parent: parent.into(), title, task: task.trim().into() }));
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_renamed(move |id, title| {
        let window = weak.unwrap();
        window.set_renaming("".into());
        let title: String = title.trim().chars().take(200).collect();
        let state = shared.borrow();
        let changed = state.view.sessions.iter().any(|s| s.id == id.as_str() && s.title != title);
        if changed && !title.is_empty() {
            let _ = tx.send(Command::Rename(id.into(), title));
        }
        paint(&window, &state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::sessions_from;
    use serde_json::json;

    fn chats() -> Vec<Session> {
        sessions_from(&json!([
            {"id": "a", "title": "Satu", "source": "local", "preview": "soal kucing"},
            {"id": "b", "title": "Dua", "source": "telegram", "running": true},
            {"id": "c", "title": "Laporan", "source": "cron", "message_count": 9},
            {"id": "d", "title": "Kerja", "source": "oneshot"},
        ]))
    }

    fn titles(needle: &str, settings: &Settings) -> Vec<String> {
        arrange(&chats(), needle, "", settings).iter().map(|i| i.title.to_string()).collect()
    }

    #[test]
    fn only_conversations_are_listed_and_found() {
        let settings = Settings::default();
        assert_eq!(titles("", &settings), ["Satu", "Dua"]);
        assert_eq!(titles("KUCING", &settings), ["Satu"]);
        assert_eq!(titles("telegram", &settings), ["Dua"]);
    }

    #[test]
    fn groups_fold_but_a_search_opens_them() {
        let settings = Settings { grouped: true, folded: vec!["Telegram".into()], ..Settings::default() };
        assert_eq!(titles("", &settings), ["Telegram", "Local", "Satu"]);
        assert_eq!(titles("dua", &settings), ["Telegram", "Dua"]);
    }

    #[test]
    fn threads_stand_under_their_chat() {
        let chats = sessions_from(&json!([
            {"id": "t2", "title": "T2", "running": true}, {"id": "x", "title": "X"}, {"id": "t1", "title": "T1"},
            {"id": "a", "title": "A"}, {"id": "lost", "title": "L"},
        ]));
        let threads = [("t1", "a"), ("t2", "t1"), ("lost", "gone")].map(|(x, y)| (x.into(), y.into()));
        let mut settings = Settings { threads: threads.into(), ..Settings::default() };
        let shown = |needle: &str, settings: &Settings| -> Vec<(String, bool, bool)> {
            let items = arrange(&chats, needle, "", settings);
            items.iter().map(|i| (i.id.to_string(), i.below, i.running)).collect()
        };
        let row = |id: &str, below, running| (id.to_string(), below, running);
        let open =
            [row("x", false, false), row("a", false, false), row("t2", true, true), row("t1", true, false)];
        assert_eq!(shown("", &settings), [&open[..], &[row("lost", false, false)]].concat());
        assert_eq!(shown("t1", &settings), [row("t1", false, false)]);
        settings.folded.push(fold_key("a"));
        assert_eq!(
            shown("", &settings),
            [row("x", false, false), row("a", false, true), row("lost", false, false)]
        );
    }

    #[test]
    fn pinned_chats_stay_where_they_were_dragged() {
        let mut settings = Settings { pins: vec!["elsewhere".into()], ..Settings::default() };
        let chats = sessions_from(&json!([
            {"id": "a", "pinned": true}, {"id": "b", "pinned": true}, {"id": "c", "pinned": true}, {"id": "d"},
        ]));
        let ids = |settings: &Settings| -> Vec<String> {
            arrange(&chats, "", "", settings).iter().map(|i| i.id.to_string()).collect()
        };
        move_pin(&mut settings, &chats, "c", "a", false);
        assert_eq!(ids(&settings), ["c", "a", "b", "d"]);
        move_pin(&mut settings, &chats, "c", "b", true);
        assert_eq!(ids(&settings), ["a", "b", "c", "d"]);
        // One that is not pinned has no place of its own.
        move_pin(&mut settings, &chats, "d", "a", false);
        assert_eq!(settings.pins, ["a", "b", "c", "elsewhere"]);
    }

    #[test]
    fn an_export_is_readable_and_keeps_no_secrets() {
        let rows = [
            json!({"role": "user", "content": "password: rahasia123 dan sk-abcdefghijklmnopqrst"}),
            json!({"role": "tool", "name": "terminal", "content": "ok"}),
            json!({"role": "assistant", "content": "Beres."}),
        ];
        let session = Session { title: "Cek: harga / tiket?".into(), ..chats().remove(0) };
        let text = markdown(&session, &Transcript::from_rows(&rows).messages);
        assert!(!text.contains("rahasia123") && !text.contains("sk-abc"), "{text}");
        assert!(text.contains("## User") && text.contains("- Tool: `terminal`") && text.contains("Beres."));
        assert_eq!(file_name(&session), "cek-harga-tiket-a.md");
    }
}
