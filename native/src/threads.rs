//! Chats that belong to another one: a task that moved out of it, or a branch.
//!
//! The gateway cannot link a new chat to another one, so the app remembers which
//! belongs where and shares it through the plugin on the server. There the agent
//! can also ask for a thread, which an app then starts. What a thread has to say is shown as a card in the chat it
//! came from; Hermes is not asked for it, so it costs nothing.

use std::{collections::HashMap, sync::Arc};

use serde_json::{Value, json};

use crate::{
    client::Session,
    gateway::Conn,
    notice::{Kind, Notice},
    ops::{Chat, Draft, SessionRef, Submit},
    rows::CHAT_LINK,
    transcript::{Message, Role, Transcript},
};

/// The chat each thread belongs to.
pub type Threads = HashMap<String, String>;

/// Where the server keeps them, for every app.
pub const SHARED: &str = "/api/plugins/icyteru-push/threads";

/// What a thread said last, and the state of the chat it was read in.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub updated: f64,
    pub text: String,
}

/// The chat at the top of a line of threads.
pub fn root<'a>(threads: &'a Threads, id: &'a str) -> &'a str {
    let mut at = id;
    // Bounded, in case the links ever run in a circle.
    for _ in 0..20 {
        match threads.get(at) {
            Some(parent) if parent != id => at = parent,
            _ => break,
        }
    }
    at
}

fn first_message(parent: SessionRef, task: &str) -> Draft {
    let about = "This chat is a thread of the one above. Look there only for details you need, \
                 and end with a short report of the result.";
    Draft { text: format!("{}\n\n{about}", task.trim()), refs: vec![parent], ..Draft::default() }
}

/// Start a chat for a task. Returns its id, and what went wrong on the side.
pub async fn start(
    conn: Arc<Conn>,
    mut create: Value,
    model_too: bool,
    parent: SessionRef,
    title: &str,
    task: &str,
) -> Result<(String, String), String> {
    let profile = parent.profile.clone();
    let resume = |id: &str| json!({ "session_id": id, "omit_messages": true, "profile": profile });
    // It works where the other chat does, and with the same model.
    let origin = conn.rpc("session.resume", resume(&parent.id)).await?;
    let info = &origin["info"];
    let text = |key: &str| info[key].as_str().map(str::trim).filter(|x| !x.is_empty());
    // Without a project or repository it is only where the gateway happens to run.
    let placed = info["project"].is_object() || text("branch").is_some();
    if let (true, Some(folder)) = (placed, text("cwd")) {
        create["cwd"] = folder.into();
        create["cwd_explicit"] = true.into();
    }
    if let (true, Some(model), Some(provider)) = (model_too, text("model"), text("provider")) {
        create["model"] = model.into();
        create["provider"] = provider.into();
    }
    // No title here: Hermes would open a chat that already has it.
    let created = conn.rpc("session.create", create).await?;
    let id = created["stored_session_id"].as_str().or_else(|| created["session_id"].as_str());
    let id = id.ok_or("Hermes did not return a session id.")?.to_string();
    let _ = conn.rpc("onboarding.skip", json!({ "session_id": id, "profile": profile })).await;
    let resumed = conn.rpc("session.resume", resume(&id)).await?;
    let live = resumed["session_id"].as_str().unwrap_or(&id).to_string();
    let named = crate::client::rename_session(&conn, &id, &profile, title).await;
    let chat = Chat { conn: conn.clone(), live: live.clone(), stored: id.clone(), profile: profile.clone() };
    let sent =
        chat.submit(&first_message(parent, task), &uuid::Uuid::new_v4().to_string(), Submit::default()).await;
    if let Some(subscription) = resumed["subscription_id"].as_str() {
        let params = json!({ "session_id": live, "subscription_id": subscription, "profile": profile });
        let _ = conn.rpc("session.detach", params).await;
    }
    sent?;
    let note = named.err().map(|error| format!("The thread runs, but could not be named: {error}"));
    Ok((id, note.unwrap_or_default()))
}

/// The last thing a thread said.
pub fn last_words(rows: &[Value]) -> String {
    let messages = Transcript::from_rows(rows).messages;
    let said = |m: &&Arc<Message>| m.role == Role::Assistant && !m.text.trim().is_empty();
    messages.iter().rev().find(said).map(|m| m.text.trim().to_string()).unwrap_or_default()
}

/// The cards of a chat's threads, oldest first.
pub fn cards(
    chat: &str,
    profile: &str,
    threads: &Threads,
    sessions: &[Session],
    reports: &HashMap<String, Report>,
) -> Vec<Arc<Message>> {
    let own = sessions.iter().filter(|s| threads.get(&s.id).is_some_and(|parent| parent == chat));
    let mut cards: Vec<_> = own
        .map(|thread| {
            let report = reports.get(&thread.id).map(|r| r.text.as_str()).filter(|_| !thread.running);
            let link = format!("[Open this thread](<{CHAT_LINK}{profile}/{}>)", thread.id);
            let title = match (thread.running, report) {
                (true, _) => format!("Thread working: {}", thread.title),
                (_, Some(text)) if !text.is_empty() => format!("Thread report: {}", thread.title),
                _ => format!("Thread: {}", thread.title),
            };
            let words = report.unwrap_or("");
            let notice = Notice {
                kind: Kind::Thread,
                title,
                // One plain line, without the marks of Markdown.
                about: words
                    .split_whitespace()
                    .map(|word| word.replace(['*', '`', '#'], ""))
                    .filter(|word| !word.is_empty())
                    .take(40)
                    .collect::<Vec<_>>()
                    .join(" "),
                body: format!("{words}\n\n{link}").trim().into(),
                failed: false,
                open: false,
            };
            Arc::new(Message::notice(format!("thread-{}", thread.id), thread.updated, notice))
        })
        .collect();
    cards.sort_by(|a, b| a.timestamp.total_cmp(&b.timestamp));
    cards
}

/// Put the cards where they belong in time.
pub fn place(messages: &mut Vec<Arc<Message>>, cards: &[Arc<Message>], has_more: bool) {
    for card in cards {
        // A message without a time is still being written.
        let after = |m: &Arc<Message>| m.pending || m.timestamp > card.timestamp;
        let at = messages.iter().position(after).unwrap_or(messages.len());
        // It belongs to a part of the chat that is not loaded yet.
        if at > 0 || !has_more {
            messages.insert(at, card.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::sessions_from;

    #[test]
    fn a_card_tells_how_a_thread_is_doing() {
        let sessions = sessions_from(&json!([
            {"id": "a", "title": "Utama", "last_active": 5},
            {"id": "b", "title": "Satu", "last_active": 20},
            {"id": "c", "title": "Dua", "last_active": 10, "running": true},
        ]));
        let threads: Threads =
            [("b", "a"), ("c", "a"), ("gone", "a")].map(|(x, y)| (x.into(), y.into())).into();
        let reports =
            HashMap::from([("b".to_string(), Report { updated: 20.0, text: "Beres **semua**.".into() })]);
        let cards = cards("a", "rin", &threads, &sessions, &reports);
        let titles: Vec<_> = cards.iter().map(|c| c.notice.as_ref().unwrap().title.as_str()).collect();
        assert_eq!(titles, ["Thread working: Dua", "Thread report: Satu"]);
        assert_eq!(cards[1].notice.as_ref().unwrap().about, "Beres semua.");
        let body = &cards[1].notice.as_ref().unwrap().body;
        assert_eq!(body, "Beres **semua**.\n\n[Open this thread](<icyteru-session:rin/b>)");

        let rows = [
            json!({"role": "user", "content": "x", "timestamp": 1}),
            json!({"role": "assistant", "content": "y", "timestamp": 15}),
        ];
        let ids = |has_more: bool, rows: &[Value]| {
            let mut messages = Transcript::from_rows(rows).messages;
            place(&mut messages, &cards, has_more);
            messages.iter().map(|m| m.timestamp as i64).collect::<Vec<_>>()
        };
        assert_eq!(ids(false, &rows), [1, 10, 15, 20]);
        assert_eq!(ids(true, &rows[1..]), [15, 20]);
    }

    #[test]
    fn threads_of_threads_lead_to_one_chat() {
        let mut threads: Threads = [("b", "a"), ("c", "b")].map(|(x, y)| (x.into(), y.into())).into();
        assert_eq!((root(&threads, "c"), root(&threads, "a")), ("a", "a"));
        threads.insert("a".into(), "c".into());
        root(&threads, "c");
    }

    #[test]
    fn the_last_words_are_the_report() {
        let rows = [
            json!({"role": "assistant", "content": "Laporan", "timestamp": 1}),
            json!({"role": "user", "content": "makasih", "timestamp": 2}),
        ];
        assert_eq!(last_words(&rows), "Laporan");
    }
}
