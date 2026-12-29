//! The diary: notes and links the user keeps. They are Markdown files on the Hermes
//! host, one for each year, so they outlive this app and an agent can read them.

use std::{rc::Rc, time::Duration};

use chrono::{DateTime, Local, NaiveDate};
use serde_json::json;
use slint::{ComponentHandle, Timer, VecModel};

use crate::{
    app::{Shared, State},
    client::{Command, encode},
    comment::Comment,
    composer, gateway,
    gateway::Conn,
    rows,
    ui::{AppWindow, DiaryItem},
};

pub const FOLDER: &str = "~/.hermes/icyteru-diary";
const MARK: &str = "<!-- note ";
/// So long after the last key a note is saved.
const PAUSE: Duration = Duration::from_millis(1200);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub id: String,
    /// Seconds since the epoch.
    pub made: i64,
    pub pinned: bool,
    pub title: String,
    pub body: String,
}

/// What to do before the notes are read back.
pub enum Work {
    Load,
    Put(Note),
    Drop(Note),
}

fn local(seconds: i64) -> DateTime<Local> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default().with_timezone(&Local)
}

impl Note {
    fn new(text: &str) -> Self {
        let text = text.trim();
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        let link = link_in(first).filter(|link| *link == first.trim());
        let (title, body) = match link {
            Some(link) => (place(link).1, text.to_string()),
            None if first.chars().count() <= 90 => (first.trim().to_string(), rest.trim().to_string()),
            None => (first.chars().take(60).chain(['…']).collect(), text.to_string()),
        };
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        Self { id, made: crate::transcript::now() as i64, pinned: false, title, body }
    }

    fn file(&self) -> String {
        format!("{FOLDER}/{}.md", local(self.made).format("%Y"))
    }

    /// The words behind a `#`, in the order they are written.
    fn tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = Vec::new();
        for word in self.title.split_whitespace().chain(self.body.split_whitespace()) {
            let Some(tag) = word.strip_prefix('#') else { continue };
            let tag: String = tag.chars().take_while(|c| c.is_alphanumeric() || "-_".contains(*c)).collect();
            let tag = tag.to_lowercase();
            // "#12" is a number, not a subject.
            if tag.chars().any(char::is_alphabetic) && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags
    }

    fn link(&self) -> Option<&str> {
        link_in(&self.title).or_else(|| link_in(&self.body))
    }
}

fn link_in(text: &str) -> Option<&str> {
    let word = text.split_whitespace().find(|word| word.contains("://"))?;
    let at = word.find("https://").or_else(|| word.find("http://"))?;
    let link = word[at..].trim_end_matches([')', '>', ',', '.', '"', '\'', ']']);
    url::Url::parse(link).is_ok_and(|url| url.host_str().is_some()).then_some(link)
}

/// Where a link leads: a short sign for the site, and a name.
fn place(link: &str) -> (&'static str, String) {
    let Ok(url) = url::Url::parse(link) else { return ("", link.into()) };
    let host = url.host_str().unwrap_or("").trim_start_matches("www.").trim_start_matches("m.").to_string();
    let parts: Vec<&str> = url.path().split('/').filter(|part| !part.is_empty()).collect();
    match (host.as_str(), parts.as_slice()) {
        ("github.com", [owner, name, ..]) => ("GH", format!("{owner}/{name}")),
        ("github.com" | "gist.github.com", _) => ("GH", "GitHub".into()),
        ("x.com" | "twitter.com", [user, "status", ..]) => ("X", format!("@{user} on X")),
        ("x.com" | "twitter.com", [user]) => ("X", format!("@{user} on X")),
        ("x.com" | "twitter.com", _) => ("X", "X".into()),
        ("youtube.com" | "youtu.be", _) => ("YT", "YouTube video".into()),
        ("reddit.com" | "old.reddit.com", ["r", name, ..]) => ("RE", format!("r/{name}")),
        (host, []) => ("WWW", host.into()),
        (host, [.., last]) => ("WWW", format!("{host}, {}", last.replace(['-', '_'], " "))),
    }
}

/// The notes of a file. What stands before the first one is left alone.
fn parse(text: &str) -> (String, Vec<Note>) {
    let (mut head, mut notes) = (String::new(), Vec::<Note>::new());
    let mut words: Vec<&str> = Vec::new();
    let finish = |notes: &mut Vec<Note>, head: &mut String, words: &mut Vec<&str>| {
        let text = words.join("\n");
        words.clear();
        match notes.last_mut() {
            None => *head = text,
            Some(note) => {
                let text = text.trim();
                let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
                match first.strip_prefix("# ") {
                    Some(title) => (note.title, note.body) = (title.trim().into(), rest.trim().into()),
                    None => note.body = text.into(),
                }
            }
        }
    };
    for line in text.lines() {
        let Some(about) = line.strip_prefix(MARK).and_then(|line| line.strip_suffix("-->")) else {
            words.push(line);
            continue;
        };
        finish(&mut notes, &mut head, &mut words);
        let mut parts = about.split_whitespace();
        let id = parts.next().unwrap_or("").to_string();
        let mut note = Note { id, ..Note::default() };
        for part in parts {
            match part.split_once('=') {
                Some(("made", at)) => {
                    note.made = DateTime::parse_from_rfc3339(at).map_or(0, |at| at.timestamp());
                }
                None if part == "pinned" => note.pinned = true,
                _ => {}
            }
        }
        notes.push(note);
    }
    finish(&mut notes, &mut head, &mut words);
    (head, notes)
}

fn write(head: &str, notes: &[Note]) -> String {
    let mut out = String::new();
    if !head.trim().is_empty() {
        out.push_str(head.trim_end());
        out.push_str("\n\n");
    }
    for note in notes {
        let made = local(note.made).to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        out += &format!("{MARK}{} made={made}{} -->\n", note.id, if note.pinned { " pinned" } else { "" });
        out += &format!("# {}\n\n", note.title.replace('\n', " ").trim());
        // Such a line would end the note when it is read again.
        let body = note.body.trim().lines().map(|line| match line.starts_with(MARK) {
            true => format!(" {line}\n"),
            false => format!("{line}\n"),
        });
        out.extend(body);
        out.push('\n');
    }
    out
}

/// Do one thing with the files. They are read right before they are written, so
/// what was added elsewhere stays.
pub async fn run(conn: &Conn, work: Work) -> Result<Vec<Note>, String> {
    // One after the other, or the second would write over the first.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    let list = conn.get_json(&format!("/api/fs/list?path={}", encode(FOLDER))).await?;
    let fresh = list["error"] == "ENOENT";
    if let Some(error) = list["error"].as_str().filter(|_| !fresh) {
        return Err(format!("The folder of the diary cannot be read: {error}"));
    }
    let mut files: Vec<(String, String, Vec<Note>)> = Vec::new();
    for entry in list["entries"].as_array().into_iter().flatten() {
        let name = entry["name"].as_str().unwrap_or("");
        if entry["isDirectory"] == true || !name.ends_with(".md") {
            continue;
        }
        let path = format!("{FOLDER}/{name}");
        let body = conn.get_json(&format!("/api/fs/read-text?full=true&path={}", encode(&path))).await?;
        // Writing back a part of a file would lose the rest.
        if body["truncated"] == true || body["binary"] == true || !body["text"].is_string() {
            return Err(format!("{name} could not be read completely."));
        }
        let (head, notes) = parse(body["text"].as_str().unwrap_or(""));
        files.push((path, head, notes));
    }
    let (note, put) = match work {
        Work::Load => return Ok(files.into_iter().flat_map(|(_, _, notes)| notes).collect()),
        Work::Put(note) => (note, true),
        Work::Drop(note) => (note, false),
    };
    let held = files.iter().position(|(_, _, notes)| notes.iter().any(|old| old.id == note.id));
    let at = match held {
        Some(at) => at,
        None if !put => return Ok(files.into_iter().flat_map(|(_, _, notes)| notes).collect()),
        None => files.iter().position(|(path, ..)| *path == note.file()).unwrap_or_else(|| {
            files.push((note.file(), String::new(), vec![]));
            files.len() - 1
        }),
    };
    let (path, head, notes) = &mut files[at];
    match (notes.iter().position(|old| old.id == note.id), put) {
        (Some(place), true) => notes[place] = note,
        (Some(place), false) => drop(notes.remove(place)),
        (None, _) => notes.push(note),
    }
    if fresh {
        conn.post_json("/api/files/mkdir", &json!({ "path": FOLDER })).await?;
    }
    conn.post_json("/api/fs/write-text", &json!({ "path": path, "content": write(head, notes) })).await?;
    Ok(files.into_iter().flat_map(|(_, _, notes)| notes).collect())
}

#[derive(Default)]
pub struct Diary {
    notes: Vec<Note>,
    /// The note on show, with what was typed since.
    open: Option<Note>,
    /// Typed but not saved.
    dirty: bool,
    busy: bool,
    pause: Timer,
}

fn day_name(day: NaiveDate) -> String {
    let today = Local::now().date_naive();
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..7 => "This week".into(),
        _ => day.format("%B %Y").to_string(),
    }
}

fn excerpt(note: &Note) -> String {
    let words = crate::markdown::plain(&note.body).split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(120).collect()
}

/// The list as it is searched and filtered: headings and notes, newest first.
fn listed(notes: &[Note], filter: &str, words: &str) -> Vec<DiaryItem> {
    let words = words.trim().to_lowercase();
    let mut found: Vec<&Note> = notes
        .iter()
        .filter(|note| match filter {
            "" => true,
            "notes" => note.link().is_none(),
            "links" => note.link().is_some(),
            tag => note.tags().iter().any(|own| *own == tag.trim_start_matches('#')),
        })
        .filter(|note| {
            words.is_empty()
                || note.title.to_lowercase().contains(&words)
                || note.body.to_lowercase().contains(&words)
        })
        .collect();
    found.sort_by_key(|note| (!note.pinned, std::cmp::Reverse(note.made)));
    let (mut out, mut last) = (Vec::new(), String::new());
    for note in found {
        let at = local(note.made);
        let part = if note.pinned { "Pinned".into() } else { day_name(at.date_naive()) };
        if part != last {
            out.push(DiaryItem { header: true, title: part.as_str().into(), ..Default::default() });
            last = part;
        }
        let near = (Local::now().date_naive() - at.date_naive()).num_days() < 2;
        out.push(DiaryItem {
            header: false,
            id: note.id.as_str().into(),
            title: if note.title.is_empty() { "Untitled".into() } else { note.title.as_str().into() },
            note: excerpt(note).into(),
            time: at.format(if near { "%H:%M" } else { "%-d %b" }).to_string().into(),
            sign: note.link().map_or("", |link| place(link).0).into(),
        });
    }
    out
}

fn paint_list(window: &AppWindow, state: &State) {
    let diary = &state.diary;
    let items = listed(&diary.notes, &window.get_diary_filter(), &window.get_diary_search());
    let note = match (items.is_empty(), diary.notes.is_empty()) {
        (false, _) => "",
        (true, true) if diary.busy => "Loading…",
        (true, true) => "Nothing here yet. Write a note or paste a link above.",
        (true, false) => "Nothing found",
    };
    window.set_diary_note(note.into());
    window.set_diary_items(Rc::new(VecModel::from(items)).into());
    let mut tags: Vec<(String, usize)> = Vec::new();
    for tag in diary.notes.iter().flat_map(Note::tags) {
        match tags.iter_mut().find(|(known, _)| *known == tag) {
            Some((_, count)) => *count += 1,
            None => tags.push((tag, 1)),
        }
    }
    tags.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let tags = tags.into_iter().take(12).map(|(tag, _)| slint::SharedString::from(format!("#{tag}")));
    window.set_diary_tags(Rc::new(VecModel::from(tags.collect::<Vec<_>>())).into());
}

fn paint_note(window: &AppWindow, state: &State) {
    let Some(note) = &state.diary.open else {
        window.set_diary_open("".into());
        window.set_diary_lines(Default::default());
        return;
    };
    window.set_diary_open(note.id.as_str().into());
    window.set_diary_title(note.title.as_str().into());
    window.set_diary_body(note.body.as_str().into());
    window.set_diary_pinned(note.pinned);
    window.set_diary_when(local(note.made).format("%A, %-d %B %Y at %H:%M").to_string().into());
    window.set_diary_link(note.link().unwrap_or("").into());
    let mut lines = rows::document(&note.body);
    lines.extend(rows::linked(&note.body));
    window.set_diary_lines(Rc::new(VecModel::from(lines)).into());
}

/// Take over what is in the fields.
fn read_fields(window: &AppWindow, state: &mut State) {
    if !window.get_diary_editing() {
        return;
    }
    let (title, body) = (window.get_diary_title().to_string(), window.get_diary_body().to_string());
    if let Some(note) = &mut state.diary.open
        && (note.title != title || note.body != body)
    {
        (note.title, note.body) = (title, body);
        state.diary.dirty = true;
    }
}

fn work(window: &AppWindow, shared: &Shared, state: &mut State, work: Work) {
    state.diary.busy = true;
    let saving = !matches!(work, Work::Load);
    if saving {
        window.set_diary_status("Saving…".into());
    }
    let weak = window.as_weak();
    // The state lives on the UI thread; the answer finds it there.
    SHARED.with(|slot| *slot.borrow_mut() = Some(shared.clone()));
    let done = move |answer: Result<Vec<Note>, String>| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            let Some(shared) = SHARED.with(|slot| slot.borrow().clone()) else { return };
            let mut state = shared.borrow_mut();
            state.diary.busy = false;
            match answer {
                Ok(notes) => {
                    state.diary.notes = notes;
                    window.set_diary_status(if saving { "Saved" } else { "" }.into());
                    window.set_diary_failed(false);
                }
                Err(error) => {
                    // Nothing typed is given up.
                    state.diary.dirty |= saving && state.diary.open.is_some();
                    window.set_diary_failed(true);
                    let what = if saving { "Not saved" } else { "Could not read the diary" };
                    window.set_diary_status(format!("{what}: {error}").into());
                }
            }
            paint_list(&window, &state);
            // More was typed while this went out.
            if !window.get_diary_failed() && state.diary.dirty {
                save(&window, &shared, &mut state);
            }
        });
    };
    match &state.commands {
        Some(commands) => drop(commands.send(Command::Diary(work, Box::new(done)))),
        None => state.diary.busy = false,
    }
}

thread_local!(static SHARED: std::cell::RefCell<Option<Shared>> = const { std::cell::RefCell::new(None) });

/// Save the open note if there is anything new in it.
fn save(window: &AppWindow, shared: &Shared, state: &mut State) {
    read_fields(window, state);
    state.diary.pause.stop();
    if state.diary.busy || !state.diary.dirty {
        return;
    }
    let Some(note) = state.diary.open.clone() else { return };
    state.diary.dirty = false;
    // A new note nobody wrote anything in is not worth keeping.
    if note.title.trim().is_empty() && note.body.trim().is_empty() {
        return;
    }
    work(window, shared, state, Work::Put(note));
}

fn open(window: &AppWindow, state: &mut State, note: Option<Note>, editing: bool) {
    (state.diary.open, state.diary.dirty) = (note, false);
    window.set_diary_editing(editing);
    window.set_diary_sure(false);
    window.set_diary_status("".into());
    window.set_diary_failed(false);
    paint_note(window, state);
}

/// What a page says of itself, put into the note of its link.
fn named(note: &mut Note, link: &str, says: &str) {
    let says = says.split_whitespace().collect::<Vec<_>>().join(" ");
    let (sign, _) = place(link);
    match (sign, says.strip_prefix("GitHub - ").unwrap_or(&says).split_once(": ")) {
        ("GH", Some((name, about))) => {
            note.title = name.chars().take(90).collect();
            note.body = format!("{link}\n\n{about}");
        }
        // X tells nothing without signing in.
        ("X", _) => {}
        _ if says.is_empty() => {}
        _ => note.title = says.chars().take(90).collect(),
    }
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_visible(move |shown| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        if shown {
            work(&window, &shared, &mut state, Work::Load);
            paint_list(&window, &state);
        } else {
            save(&window, &shared, &mut state);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_changed(move || paint_list(&weak.unwrap(), &shared.borrow()));
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_pick(move |id| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        save(&window, &shared, &mut state);
        // What could not be saved must not be thrown away by a click.
        if state.diary.dirty {
            return window.set_diary_status("Not saved yet. Wait a moment, or try again.".into());
        }
        let note = state.diary.notes.iter().find(|note| note.id == id.as_str()).cloned();
        open(&window, &mut state, note, false);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_add(move |text| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        save(&window, &shared, &mut state);
        if state.diary.dirty || state.diary.busy {
            window.set_diary_status("One moment, still saving…".into());
            return false;
        }
        let note = Note::new(&text);
        let link = note.link().filter(|link| *link == text.trim()).map(str::to_string);
        let blank = text.trim().is_empty();
        open(&window, &mut state, Some(note.clone()), blank);
        if blank {
            return true;
        }
        // Seen at once, wherever the files are.
        state.diary.notes.push(note.clone());
        paint_list(&window, &state);
        let Some(link) = link else {
            work(&window, &shared, &mut state, Work::Put(note));
            return true;
        };
        state.diary.busy = true;
        window.set_diary_status("Reading the page…".into());
        SHARED.with(|slot| *slot.borrow_mut() = Some(shared.clone()));
        let weak = window.as_weak();
        let done = move |says: String| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                let Some(shared) = SHARED.with(|slot| slot.borrow().clone()) else { return };
                let mut state = shared.borrow_mut();
                state.diary.busy = false;
                read_fields(&window, &mut state);
                let mut note = note;
                match state.diary.open.clone().filter(|open| open.id == note.id) {
                    // Written in since: that counts more than the page.
                    Some(open) if state.diary.dirty => note = open,
                    open => {
                        named(&mut note, &link, &says);
                        if open.is_some() {
                            state.diary.open = Some(note.clone());
                            paint_note(&window, &state);
                        }
                    }
                }
                state.diary.dirty = false;
                work(&window, &shared, &mut state, Work::Put(note));
            });
        };
        if let Some(commands) = &state.commands {
            let _ = commands.send(Command::PageTitle(text.trim().into(), Box::new(done)));
        }
        true
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_edited(move || {
        weak.unwrap().set_diary_status("".into());
        let (weak, again) = (weak.clone(), shared.clone());
        let state = shared.borrow();
        state.diary.pause.start(slint::TimerMode::SingleShot, PAUSE, move || {
            save(&weak.unwrap(), &again, &mut again.borrow_mut());
        });
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_edit(move |editing| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        if editing {
            return window.set_diary_editing(true);
        }
        save(&window, &shared, &mut state);
        window.set_diary_editing(false);
        paint_note(&window, &state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_pin(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        read_fields(&window, &mut state);
        if let Some(note) = &mut state.diary.open {
            note.pinned = !note.pinned;
            window.set_diary_pinned(note.pinned);
            state.diary.dirty = true;
        }
        save(&window, &shared, &mut state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_remove(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        if state.diary.busy {
            return window.set_diary_status("One moment, still saving…".into());
        }
        let Some(note) = state.diary.open.clone() else { return };
        open(&window, &mut state, None, false);
        work(&window, &shared, &mut state, Work::Drop(note));
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_diary_discuss(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        save(&window, &shared, &mut state);
        let Some(note) = state.diary.open.clone() else { return };
        let about = format!("\"{}\", a note in my diary ({})", note.title, note.file());
        let quote = if note.body.trim().is_empty() { note.title } else { note.body };
        composer::comment(&window, &mut state, Comment { about, quote, words: String::new(), picture: None });
        window.set_page("".into());
        window.invoke_focus_composer();
    });
}

/// The name a web page gives itself; empty when it gives none.
pub async fn page_title(link: &str) -> String {
    let Ok(page) = gateway::page(link).await else { return String::new() };
    title_in(&page)
}

fn title_in(page: &str) -> String {
    let lower = page.to_ascii_lowercase();
    let meta = lower.find("property=\"og:title\"").and_then(|at| {
        let start = lower[..at].rfind('<')?;
        let end = at + lower[at..].find('>')?;
        let tag = &page[start..end];
        let from = tag.to_ascii_lowercase().find("content=\"")? + "content=\"".len();
        Some(tag[from..].split('"').next().unwrap_or("").to_string())
    });
    let title = || {
        let start = lower.find("<title")?;
        let from = start + lower[start..].find('>')? + 1;
        let end = from + lower[from..].find("</title>")?;
        Some(page[from..end].to_string())
    };
    let words = meta.filter(|title| !title.trim().is_empty()).or_else(title).unwrap_or_default();
    let marks = [
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ];
    marks.iter().fold(words.trim().to_string(), |text, (mark, letter)| text.replace(mark, letter))
}

/// Used by the tests of the client.
pub fn note(text: &str) -> Note {
    Note::new(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_survive_being_written() {
        let mut one = Note::new("Belanja\nsusu #rumah\n\n## Nanti\nkopi #12 #Rumah");
        one.pinned = true;
        one.body += "\n<!-- note palsu -->";
        let two = Note { title: String::new(), body: "tanpa judul".into(), ..Note::new("x") };
        let text = write("# Diary\n\nTulisan lain.", &[one.clone(), two.clone()]);
        let (head, notes) = parse(&text);
        assert_eq!(head.trim(), "# Diary\n\nTulisan lain.");
        assert_eq!(notes.len(), 2);
        assert_eq!((notes[0].id.as_str(), notes[0].made, notes[0].pinned), (one.id.as_str(), one.made, true));
        assert_eq!((notes[0].title.as_str(), notes[1].body.as_str()), ("Belanja", "tanpa judul"));
        assert!(notes[0].body.contains("## Nanti\nkopi") && notes[0].body.ends_with("<!-- note palsu -->"));
        assert_eq!(notes[0].tags(), ["rumah"]);
        // Again and again it stays the same.
        assert_eq!(parse(&write(&head, &notes)).1[1], notes[1]);
        assert!(parse("").1.is_empty());
    }

    #[test]
    fn links_are_known_by_their_place() {
        assert_eq!(place("https://github.com/slint-ui/slint/issues"), ("GH", "slint-ui/slint".into()));
        assert_eq!(place("https://x.com/megumii/status/1?s=20"), ("X", "@megumii on X".into()));
        assert_eq!(place("https://www.example.com/a/my-post"), ("WWW", "example.com, my post".into()));
        let note = Note::new("https://github.com/slint-ui/slint");
        assert_eq!(
            (note.title.as_str(), note.body.as_str()),
            ("slint-ui/slint", "https://github.com/slint-ui/slint")
        );
        assert_eq!(link_in("lihat (https://a.b/c)."), Some("https://a.b/c"));
        assert_eq!(link_in("bukan://"), None);
        let mut note = note;
        named(&mut note, "https://github.com/slint-ui/slint", "GitHub - slint-ui/slint: A GUI toolkit");
        assert_eq!((note.title.as_str(), note.body.ends_with("A GUI toolkit")), ("slint-ui/slint", true));
    }

    #[test]
    fn the_list_is_filtered_and_grouped() {
        let mut old = Note::new("Lama #ide");
        old.made -= 86_400 * 400;
        let mut pinned = Note::new("https://github.com/a/b");
        pinned.pinned = true;
        let notes = [old, Note::new("Baru"), pinned];
        let titles = |filter: &str, words: &str| {
            listed(&notes, filter, words).iter().map(|item| item.title.to_string()).collect::<Vec<_>>()
        };
        let all = titles("", "");
        assert_eq!(all[..4], ["Pinned", "a/b", "Today", "Baru"]);
        assert_eq!(all.len(), 6);
        assert_eq!(titles("links", "")[1..], ["a/b"]);
        assert_eq!(titles("#ide", "")[1..], ["Lama #ide"]);
        assert_eq!(titles("notes", "BAR")[1..], ["Baru"]);
    }

    #[test]
    fn pages_name_themselves() {
        let page =
            "<html><head><title>Lain</title><meta property=\"og:title\" content=\"Tom &amp; Jerry\"></head>";
        assert_eq!(title_in(page), "Tom & Jerry");
        assert_eq!(title_in("<TITLE lang=en> Satu\n</TITLE>"), "Satu");
        assert_eq!(title_in("kosong"), "");
    }
}
