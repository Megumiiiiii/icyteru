//! The Memory Wiki: what was talked about, what Hermes remembers, and its skills.
//!
//! The pages about chats are made on the server once an hour; skills and the
//! soul are read as they are.

use std::{rc::Rc, sync::Arc};

use serde_json::Value;
use slint::{ComponentHandle, Model, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, View, rows_of},
    rows,
    ui::{AppWindow, Row, WikiLine, WikiTopic},
};

/// Subjects, terms, days, recent chats, memory, skills.
const CHAPTERS: usize = 6;
const MEMORY: usize = 4;
const SKILLS: usize = 5;
const SOUL: &str = "SOUL.md";

/// A place in a chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub chat: String,
    pub title: String,
    pub at: f64,
    pub text: String,
}

/// One line of the index, and the page it opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topic {
    pub name: String,
    pub note: String,
    /// Markdown above the entries.
    pub text: String,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wiki {
    /// Only while its page is shown; it is dropped afterwards.
    pub open: bool,
    /// Why there are no pages about chats.
    pub error: String,
    pub skills_error: String,
    pub generated: String,
    pub chapters: [Vec<Topic>; CHAPTERS],
    waiting: [bool; CHAPTERS],
    /// The skill that was read last, or why it could not be.
    pub skill: Option<(String, Result<String, String>)>,
}

/// An answer of the gateway.
pub enum Part {
    Pages(Result<Value, String>),
    Soul(Result<Value, String>),
    Skills(Result<Value, String>),
    Skill(String, Result<Value, String>),
}

fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").trim().to_string()
}

fn count(number: &Value, noun: &str) -> String {
    let number = number.as_u64().unwrap_or(0);
    format!("{number} {noun}{}", if number == 1 { "" } else { "s" })
}

/// Most subjects are a single chat, so only more than one is worth telling.
fn subject_note(row: &Value, last: f64) -> String {
    let chats = Some(count(&row["sessions"], "chat")).filter(|_| row["sessions"].as_u64() > Some(1));
    let day = chrono::DateTime::from_timestamp(last as i64, 0).filter(|_| last > 0.0);
    let day = day.map(|at| at.with_timezone(&chrono::Local).format("%-d %b").to_string());
    [chats, Some(count(&row["msgs"], "message")), day].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn named(title: String) -> String {
    if title.is_empty() { "Untitled chat".into() } else { title }
}

fn entries(list: &Value) -> Vec<Entry> {
    let entry = |row: &Value| Entry {
        chat: text(row, "sid"),
        title: named(text(row, "t")),
        at: row["ts"].as_f64().unwrap_or(0.0),
        text: text(row, "x").split_whitespace().collect::<Vec<_>>().join(" "),
    };
    list.as_array().into_iter().flatten().map(entry).collect()
}

fn day(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map_or_else(|_| date.to_string(), |day| day.format("%A, %-d %B").to_string())
}

/// Without the block of settings a skill starts with.
fn body(source: &str) -> &str {
    let rest = source.trim_start().strip_prefix("---\n");
    rest.and_then(|rest| rest.split_once("\n---")).map_or(source, |(_, body)| body).trim()
}

impl Wiki {
    pub fn opened(&self) -> Self {
        Self { open: true, waiting: [true; CHAPTERS], ..Self::default() }
    }

    pub fn take(&mut self, part: Part) {
        match part {
            Part::Pages(Ok(pages)) => {
                self.take_pages(&pages);
                self.waiting[..MEMORY].fill(false);
            }
            Part::Pages(Err(error)) => {
                self.error = error;
                self.waiting[..MEMORY].fill(false);
            }
            Part::Soul(answer) => {
                self.waiting[MEMORY] = false;
                let soul = answer.map(|body| text(&body, "content")).unwrap_or_default();
                if !soul.is_empty() {
                    let topic = Topic {
                        name: SOUL.into(),
                        note: "Its character".into(),
                        text: soul,
                        entries: vec![],
                    };
                    self.chapters[MEMORY].push(topic);
                }
            }
            Part::Skills(answer) => {
                self.waiting[SKILLS] = false;
                match answer {
                    Ok(skills) => self.chapters[SKILLS] = skills_from(&skills),
                    Err(error) => self.skills_error = error,
                }
            }
            Part::Skill(name, answer) => {
                self.skill = Some((name, answer.map(|answer| body(&text(&answer, "content")).to_string())));
            }
        }
        // The soul may arrive before the memory.
        self.chapters[MEMORY].sort_by_key(|topic| topic.name == SOUL);
    }

    /// What the open wiki calls a chat.
    pub fn title_of(&self, chat: &str) -> Option<&str> {
        let mut entries = self.chapters[..MEMORY].iter().flatten().flat_map(|topic| &topic.entries);
        entries.find(|entry| entry.chat == chat).map(|entry| entry.title.as_str())
    }

    fn take_pages(&mut self, pages: &Value) {
        let list = |key: &str| pages[key].as_array().cloned().unwrap_or_default();
        self.generated = text(pages, "generated");
        self.chapters[0] = list("titles")
            .iter()
            .map(|row| {
                let (title, last) = (named(text(row, "title")), row["last"].as_f64().unwrap_or(0.0));
                let chats = row["ids"].as_array().into_iter().flatten().filter_map(Value::as_str);
                Topic {
                    note: subject_note(row, last),
                    entries: chats
                        .map(|id| Entry {
                            chat: id.into(),
                            title: title.clone(),
                            at: last,
                            ..Entry::default()
                        })
                        .collect(),
                    name: title,
                    text: String::new(),
                }
            })
            .collect();
        self.chapters[1] = list("terms")
            .iter()
            .map(|row| Topic {
                name: text(row, "term"),
                note: format!("{} in {}", count(&row["hits"], "mention"), count(&row["sessions"], "chat")),
                text: String::new(),
                entries: entries(&row["msgs"]),
            })
            .collect();
        self.chapters[2] = list("days")
            .iter()
            .map(|row| {
                let chats = row["sessions"].as_array().map_or(0, Vec::len);
                Topic {
                    name: day(&text(row, "date")),
                    note: format!("{} in {}", count(&row["count"], "message"), count(&chats.into(), "chat")),
                    text: String::new(),
                    entries: entries(&row["items"]),
                }
            })
            .collect();
        self.chapters[3] = list("recent")
            .iter()
            .map(|row| {
                let (title, last) = (named(text(row, "title")), row["last"].as_f64().unwrap_or(0.0));
                let model = text(row, "model");
                Topic {
                    note: format!("{}, {}", text(row, "source"), count(&row["msgs"], "message")),
                    text: String::new(),
                    entries: vec![Entry {
                        chat: text(row, "id"),
                        title: title.clone(),
                        at: last,
                        text: model,
                    }],
                    name: title,
                }
            })
            .collect();
        self.chapters[MEMORY].retain(|topic| topic.name == SOUL);
        for (name, words) in pages["memory"].as_object().into_iter().flatten() {
            let kept: Vec<&str> =
                words.as_str().unwrap_or("").split('§').map(str::trim).filter(|x| !x.is_empty()).collect();
            let about = match name.as_str() {
                "MEMORY.md" => "Notes, ",
                "USER.md" => "About you, ",
                _ => "",
            };
            let noun = if kept.len() == 1 { "entry" } else { "entries" };
            self.chapters[MEMORY].push(Topic {
                name: name.clone(),
                note: format!("{about}{} {noun}", kept.len()),
                text: kept.join("\n\n---\n\n"),
                entries: vec![],
            });
        }
    }

    /// The topics of a chapter that hold these words.
    fn found(&self, chapter: usize, words: &str) -> Vec<&Topic> {
        let words = words.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&words);
        let topics = self.chapters.get(chapter).into_iter().flatten();
        topics
            .filter(|topic| {
                words.is_empty()
                    || holds(&topic.name)
                    || holds(&topic.text)
                    || topic.entries.iter().any(|entry| holds(&entry.text) || holds(&entry.title))
            })
            .collect()
    }

    /// The page to show: the picked one, or else the first. A skill is only
    /// read once it is picked.
    fn shown(&self, chapter: usize, words: &str, picked: &str) -> Option<&Topic> {
        let known = self.chapters.get(chapter)?.iter().find(|topic| topic.name == picked);
        known.or_else(|| self.found(chapter, words).first().copied().filter(|_| chapter != SKILLS))
    }
}

fn skills_from(payload: &Value) -> Vec<Topic> {
    let mut skills: Vec<Topic> = rows_of(payload, &["skills"])
        .iter()
        .filter(|row| row["name"].is_string())
        .map(|row| {
            let category = text(row, "category");
            let kind = if category.is_empty() { "skill".into() } else { category };
            Topic {
                name: text(row, "name"),
                note: if row["enabled"] == false { format!("Off, {kind}") } else { kind },
                text: text(row, "description"),
                entries: vec![],
            }
        })
        .collect();
    skills.sort_by_key(|skill| skill.name.to_lowercase());
    skills
}

fn line(row: Row) -> WikiLine {
    WikiLine { row, ..WikiLine::default() }
}

fn page(view: &View, chapter: usize, topic: &Topic) -> Vec<WikiLine> {
    let mut lines: Vec<WikiLine> =
        rows::document(&format!("# {}", topic.name)).into_iter().map(line).collect();
    if chapter == SKILLS {
        let read = view.wiki.skill.as_ref().filter(|(name, _)| *name == topic.name);
        let (above, below) = match read {
            None => (topic.text.as_str(), "Loading…".to_string()),
            Some((_, Ok(text))) => (topic.text.as_str(), text.clone()),
            Some((_, Err(error))) => (topic.text.as_str(), format!("Could not read this skill: {error}")),
        };
        lines.extend(rows::quoted(above).map(line));
        lines.extend(rows::document(&below).into_iter().map(line));
        return lines;
    }
    lines.extend(rows::document(&topic.text).into_iter().map(line));
    lines.extend(topic.entries.iter().map(|entry| {
        // The index of subjects only knows the chats by number.
        let chat = view.sessions.iter().find(|session| session.id == entry.chat);
        let words = match (entry.text.as_str(), chat) {
            ("", Some(chat)) => chat.preview.as_str(),
            (words, _) => words,
        };
        WikiLine {
            entry: true,
            chat: entry.chat.as_str().into(),
            // A subject also holds the threads of its chat, which have names of their own.
            title: chat.map_or(entry.title.as_str(), |chat| chat.title.as_str()).into(),
            time: rows::time_label(entry.at),
            text: words.into(),
            ..WikiLine::default()
        }
    }));
    lines
}

pub fn paint(window: &AppWindow, state: &mut State) {
    let (view, wiki) = (&state.view, &state.view.wiki);
    let chapter = window.get_wiki_chapter().max(0) as usize;
    let words = window.get_wiki_search();
    let found = wiki.found(chapter, &words);
    let shown = wiki.shown(chapter, &words, &window.get_wiki_picked());

    let error = if chapter == SKILLS { &wiki.skills_error } else { &wiki.error };
    let note = match () {
        _ if !found.is_empty() => String::new(),
        _ if wiki.waiting.get(chapter) == Some(&true) => "Loading…".into(),
        _ if error.starts_with("Hermes returned") => format!("Not available on this Hermes: {error}"),
        _ if !error.is_empty() => error.clone(),
        _ if !words.trim().is_empty() => "Nothing found".into(),
        _ => "Nothing here yet".into(),
    };
    window.set_wiki_note(note.into());
    let made = chrono::NaiveDateTime::parse_from_str(&wiki.generated, "%Y-%m-%dT%H:%M:%S");
    window.set_wiki_made(
        made.map(|at| at.format("Updated %-d %b at %H:%M").to_string()).unwrap_or_default().into(),
    );
    window.set_wiki_shown(shown.map(|topic| topic.name.as_str()).unwrap_or("").into());

    let ask = shown.filter(|topic| {
        chapter == SKILLS && state.skill_asked != topic.name && {
            wiki.skill.as_ref().is_none_or(|(name, _)| *name != topic.name)
        }
    });
    let ask = ask.map(|topic| topic.name.clone());
    let topics = found
        .into_iter()
        .map(|topic| WikiTopic { name: topic.name.as_str().into(), note: topic.note.as_str().into() });
    let topics: Vec<WikiTopic> = topics.collect();
    // A new list would scroll back to its top.
    if !window.get_wiki_topics().iter().eq(topics.iter().cloned()) {
        window.set_wiki_topics(Rc::new(VecModel::from(topics)).into());
    }
    let lines = shown.map(|topic| page(view, chapter, topic)).unwrap_or_default();
    window.set_wiki_lines(Rc::new(VecModel::from(lines)).into());

    if let (Some(name), Some(tx)) = (ask, &state.commands) {
        let _ = tx.send(Command::ReadSkill(name.clone()));
        state.skill_asked = name;
    }
}

pub fn update(window: &AppWindow, state: &mut State, previous: &Arc<Wiki>) {
    if window.get_page() == "wiki" && !Arc::ptr_eq(&state.view.wiki, previous) {
        paint(window, state);
    }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_wiki_changed(move || paint(&weak.unwrap(), &mut shared.borrow_mut()));

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_wiki_visible(move |open| {
        let _ = tx.send(Command::ShowWiki(open));
        let window = weak.unwrap();
        shared.borrow_mut().skill_asked.clear();
        window.set_wiki_topics(Default::default());
        window.set_wiki_lines(Default::default());
        window.set_wiki_shown("".into());
        window.set_wiki_note(if open { "Loading…" } else { "" }.into());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wiki() -> Wiki {
        let mut wiki = Wiki::default().opened();
        wiki.take(Part::Soul(Ok(json!({"content": "Ceria", "exists": true}))));
        wiki.take(Part::Pages(Ok(json!({
            "generated": "2026-12-28T10:15:40",
            "titles": [{"title": "kirame", "sessions": 1, "msgs": 12, "ids": ["a"]}, {"title": "evmlp", "sessions": 2, "msgs": 3, "last": 1798426800, "ids": ["b", "c"]}],
            "terms": [{"term": "rust", "sessions": 1, "hits": 4, "msgs": [{"t": "", "sid": "a", "x": "pakai\nwgpu"}]}],
            "days": [{"date": "2026-12-28", "count": 1, "sessions": ["kirame"], "items": [{"sid": "a", "t": "kirame", "ts": 5.0, "x": "gas"}]}],
            "recent": [{"id": "a", "title": "kirame", "source": "local", "model": "m", "msgs": 12, "last": 9.0}],
            "memory": {"USER.md": "Suka osu!", "MEMORY.md": "satu\n§\ndua"},
        }))));
        wiki
    }

    #[test]
    fn pages_become_topics() {
        let wiki = wiki();
        assert_eq!(wiki.chapters[0][0].note, "12 messages");
        assert_eq!(wiki.chapters[0][1].note, "2 chats, 3 messages, 28 Dec");
        assert_eq!(wiki.chapters[0][1].entries.len(), 2);
        assert_eq!(
            (wiki.chapters[1][0].entries[0].title.as_str(), wiki.chapters[1][0].entries[0].text.as_str()),
            ("Untitled chat", "pakai wgpu")
        );
        assert_eq!(wiki.chapters[2][0].name, "Monday, 28 December");
        let memory: Vec<_> =
            wiki.chapters[MEMORY].iter().map(|t| (t.name.as_str(), t.note.as_str())).collect();
        assert!(memory.contains(&("MEMORY.md", "Notes, 2 entries")));
        assert_eq!(memory.last().unwrap().0, SOUL);
    }

    #[test]
    fn a_picked_page_stays_while_searching() {
        let mut wiki = wiki();
        assert_eq!(wiki.found(0, "KIRA").len(), 1);
        assert_eq!(wiki.found(1, "wgpu").len(), 1);
        assert_eq!(wiki.shown(0, "evm", "").unwrap().name, "evmlp");
        assert_eq!(wiki.shown(0, "evm", "kirame").unwrap().name, "kirame");
        assert!(wiki.shown(0, "zzz", "").is_none());

        wiki.take(Part::Skills(Ok(
            json!([{"name": "b", "description": "d", "enabled": false, "category": "x"}, {"name": "A"}]),
        )));
        let skills: Vec<_> =
            wiki.chapters[SKILLS].iter().map(|t| (t.name.as_str(), t.note.as_str())).collect();
        assert_eq!(skills, [("A", "skill"), ("b", "Off, x")]);
        assert!(wiki.shown(SKILLS, "", "").is_none());
        wiki.take(Part::Skill("b".into(), Ok(json!({"content": "---\nname: b\n---\n\n# B"}))));
        assert_eq!(wiki.skill, Some(("b".into(), Ok("# B".into()))));
    }

    #[test]
    fn a_hermes_without_the_plugin_still_has_a_soul() {
        let mut wiki = Wiki::default().opened();
        wiki.take(Part::Pages(Err("404".into())));
        wiki.take(Part::Soul(Ok(json!({"content": "Ceria"}))));
        assert_eq!((wiki.error.as_str(), wiki.chapters[MEMORY].len()), ("404", 1));
    }
}
