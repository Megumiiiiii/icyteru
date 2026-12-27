//! The chat list: what it shows and in which order, its menu, and exporting a chat.

use std::sync::Arc;

use regex_lite::Regex;
use slint::{ComponentHandle, Model};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, Session},
    composer, media,
    settings::Settings,
    transcript::{Message, Role, Transcript},
    ui::{AppWindow, SessionItem},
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

fn arrange(sessions: &[Session], needle: &str, active: &str, settings: &Settings) -> Vec<SessionItem> {
    let needle = needle.trim().to_lowercase();
    let found: Vec<&Session> = sessions
        .iter()
        .filter(|s| {
            let label = source_label(&s.source);
            [&s.title, &s.preview, &s.source, &label].iter().any(|text| text.to_lowercase().contains(&needle))
        })
        .collect();
    if !settings.grouped {
        return found.into_iter().map(|s| item(s, active)).collect();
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
            out.extend(
                members
                    .into_iter()
                    .map(|s| item(&Session { source: String::new(), ..(**s).clone() }, active)),
            );
        }
    }
    out
}

pub fn paint(window: &AppWindow, state: &State) {
    // Rows must stay where they are while one of them is being renamed.
    if !window.get_renaming().is_empty() {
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

/// What a right click on a chat offers.
pub fn menu(state: &State, id: &str) -> Vec<(&'static str, &'static str)> {
    let pinned = state.view.sessions.iter().any(|s| s.id == id && s.pinned);
    vec![
        ("open", "Open chat"),
        ("mention", "Mention in this chat"),
        if pinned { ("unpin", "Unpin") } else { ("pin", "Pin to the top") },
        ("rename", "Rename"),
        ("export", "Export as Markdown…"),
    ]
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
        let text = secrets.hide(message.text.trim());
        if text.is_empty() && message.tools.is_empty() && message.media.is_empty() {
            continue;
        }
        out += if message.role == Role::User { "\n## User\n" } else { "\n## Assistant\n" };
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

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    window.set_group_chats(state.borrow().settings.grouped);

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
