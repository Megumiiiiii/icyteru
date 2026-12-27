//! The Inbox: results of scheduled jobs, and Telegram and Discord chats with news.

use slint::{ComponentHandle, VecModel};
use tokio::sync::mpsc;

use crate::{
    alerts,
    app::{Shared, State},
    client::{Command, View},
    settings::Settings,
    transcript::now,
    ui::{AppWindow, InboxItem, JobItem},
};

const SOURCES: [&str; 4] = ["Routine", "Telegram", "Discord", "System"];

struct Entry {
    id: String,
    title: String,
    source: &'static str,
    at: f64,
    preview: String,
    unread: bool,
    running: bool,
}

/// Where a chat with outside people comes from; others do not belong here.
fn social(source: &str) -> Option<&'static str> {
    SOURCES[1..3].iter().find(|s| s.eq_ignore_ascii_case(source)).copied()
}

fn key(view: &View, id: &str) -> String {
    format!("{}:{id}", view.profile)
}

/// Chats seen for the first time count as read, and so does the open one.
/// Tells whether anything changed.
fn note_seen(view: &View, settings: &mut Settings) -> bool {
    let mut changed = false;
    for session in view.sessions.iter().filter(|s| social(&s.source).is_some()) {
        let key = key(view, &session.id);
        let known = settings.seen.get(&key).copied();
        if known.is_none() || (session.id == view.active && known < Some(session.updated)) {
            settings.seen.insert(key, session.updated);
            changed = true;
        }
    }
    changed
}

fn entries(view: &View, settings: &Settings) -> Vec<Entry> {
    let routines = view.inbox.iter().map(|item| Entry {
        id: item.id.clone(),
        title: item.name.clone(),
        source: SOURCES[0],
        at: item.at,
        preview: item.preview.split_whitespace().collect::<Vec<_>>().join(" "),
        unread: item.unread,
        running: item.running,
    });
    let chats = view.sessions.iter().filter_map(|session| {
        Some(Entry {
            id: session.id.clone(),
            title: session.title.clone(),
            source: social(&session.source)?,
            at: session.updated,
            preview: session.preview.clone(),
            unread: settings.seen.get(&key(view, &session.id)).is_some_and(|seen| session.updated > *seen),
            running: session.running,
        })
    });
    let notices = settings.notices.iter().map(|notice| Entry {
        id: notice.id.clone(),
        title: notice.text.clone(),
        source: SOURCES[3],
        at: notice.at,
        preview: notice.detail.split_whitespace().collect::<Vec<_>>().join(" "),
        unread: !notice.read,
        running: false,
    });
    let mut all: Vec<Entry> = routines.chain(chats).chain(notices).collect();
    all.sort_by(|a, b| b.at.total_cmp(&a.at));
    all
}

fn ago(at: f64) -> String {
    let minutes = ((now() - at) / 60.0) as i64;
    match minutes {
        _ if at <= 0.0 => String::new(),
        ..1 => "just now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        1440..2880 => "yesterday".into(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

fn ahead(at: f64) -> String {
    use chrono::{Local, TimeZone};
    let minutes = ((at - now()) / 60.0).ceil() as i64;
    let Some(time) = Local.timestamp_opt(at as i64, 0).single().filter(|_| at > 0.0) else {
        return String::new();
    };
    match minutes {
        ..1 => "due now".into(),
        1..60 => format!("in {minutes}m"),
        _ if time.date_naive() == Local::now().date_naive() => time.format("today at %H:%M").to_string(),
        _ => time.format("%-d %b at %H:%M").to_string(),
    }
}

fn paint_jobs(window: &AppWindow, view: &View) {
    let paused = window.get_jobs_paused_shown();
    window.set_jobs_active(view.jobs.iter().filter(|j| j.active).count() as i32);
    window.set_jobs_paused(view.jobs.iter().filter(|j| !j.active).count() as i32);
    let items = view.jobs.iter().filter(|j| j.active || paused).map(|job| JobItem {
        id: job.id.as_str().into(),
        name: job.name.as_str().into(),
        schedule: job.schedule.as_str().into(),
        next: if job.active { ahead(job.next) } else { "Paused".into() }.into(),
        active: job.active,
        running: job.running,
        failed: job.failed,
    });
    window.set_jobs(std::rc::Rc::new(VecModel::from(items.collect::<Vec<_>>())).into());
}

pub fn paint(window: &AppWindow, state: &mut State) {
    if note_seen(&state.view, &mut state.settings) {
        let _ = state.settings.save();
    }
    let all = entries(&state.view, &state.settings);
    window.set_inbox_unread(all.iter().filter(|e| e.unread).count() as i32);
    if window.get_page() != "inbox" {
        return;
    }
    paint_jobs(window, &state.view);
    let read = window.get_inbox_read();
    let listed: Vec<&Entry> = all.iter().filter(|e| read || e.unread).collect();
    let count = |source: &str| listed.iter().filter(|e| e.source == source).count() as i32;
    window.set_inbox_counts(
        std::rc::Rc::new(VecModel::from(vec![
            listed.len() as i32,
            count(SOURCES[0]),
            count(SOURCES[1]),
            count(SOURCES[2]),
            count(SOURCES[3]),
        ]))
        .into(),
    );
    let only = usize::try_from(window.get_inbox_filter() - 1).ok().and_then(|at| SOURCES.get(at));
    let items = listed.into_iter().filter(|e| only.is_none_or(|only| e.source == *only)).map(|e| InboxItem {
        id: e.id.as_str().into(),
        title: e.title.as_str().into(),
        source: e.source.into(),
        time: ago(e.at).into(),
        preview: if e.preview.is_empty() { "No details" } else { e.preview.as_str() }.into(),
        unread: e.unread,
        running: e.running,
    });
    window.set_inbox(std::rc::Rc::new(VecModel::from(items.collect::<Vec<_>>())).into());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_inbox_changed(move |again| {
        paint(&weak.unwrap(), &mut shared.borrow_mut());
        if again {
            let _ = tx.send(Command::LoadInbox);
        }
    });

    let tx = commands.clone();
    window.on_run_job(move |id| drop(tx.send(Command::RunJob(id.into()))));

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_inbox_mark(move |id, read| {
        let mut state = shared.borrow_mut();
        if alerts::mark(&mut state, &id, read) {
            return paint(&weak.unwrap(), &mut state);
        }
        if state.view.inbox.iter().any(|item| item.id == id.as_str()) {
            let _ = tx.send(Command::ReadInbox(id.into(), read));
            return;
        }
        let Some(updated) = state.view.sessions.iter().find(|s| s.id == id.as_str()).map(|s| s.updated)
        else {
            return;
        };
        let key = key(&state.view, &id);
        state.settings.seen.insert(key, if read { updated } else { 0.0 });
        let _ = state.settings.save();
        paint(&weak.unwrap(), &mut state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::sessions_from;
    use serde_json::json;

    #[test]
    fn only_news_since_the_last_look_is_unread() {
        let chats = |at: f64| {
            let rows = json!([
                {"id": "t", "source": "telegram", "last_active": at}, {"id": "l", "source": "local", "last_active": at}
            ]);
            View { sessions: std::sync::Arc::new(sessions_from(&rows)), ..View::default() }
        };
        let mut settings = Settings::default();
        let unread = |view: &View, settings: &Settings| -> Vec<bool> {
            entries(view, settings).iter().map(|e| e.unread).collect()
        };
        assert!(note_seen(&chats(5.0), &mut settings));
        assert_eq!(unread(&chats(5.0), &settings), [false]);
        assert!(!note_seen(&chats(9.0), &mut settings));
        assert_eq!(unread(&chats(9.0), &settings), [true]);
        let open = View { active: "t".into(), ..chats(9.0) };
        assert!(note_seen(&open, &mut settings));
        assert_eq!(unread(&open, &settings), [false]);
    }
}
