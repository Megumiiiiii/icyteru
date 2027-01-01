//! The folders of the Hermes host beside the chat: what is in them, and what was
//! changed in their repository. Nothing here writes.

use std::{cell::RefCell, rc::Rc};

use serde_json::Value;
use slint::{ComponentHandle, Model, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    artifact,
    client::{Command, View, encode},
    code, find, media,
    ui::{AppWindow, SideLine},
};

/// More lines than this are not laid out; copying still takes all.
const LINES: usize = 5_000;
/// Chats whose folder is remembered.
const KEPT: usize = 200;
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// The tabs, as the window names them.
pub const MADE: &str = "made";
const FILES: &str = "files";
pub const CHANGES: &str = "changes";

const FOLDER: i32 = 0;
const FILE: i32 = 1;
const CHANGED: i32 = 2;
const PLAIN: i32 = 3;
const ADDED: i32 = 4;
const REMOVED: i32 = 5;
const HUNK: i32 = 6;

#[derive(Default)]
pub struct Browser {
    /// Empty until the chat's own is known.
    folder: String,
    /// The repository around the folder.
    root: String,
    /// The file or change that is open instead of the list.
    open: String,
    /// All of its text, for copying.
    text: String,
    /// All changes since the branch began, not only those without a commit.
    branch: bool,
    pub lines: Rc<VecModel<SideLine>>,
    /// Numbers what is asked, so only the newest answer counts.
    turn: u64,
}

enum Answer {
    Home(Result<Value, String>),
    List(Result<Value, String>),
    Text(Result<Value, String>),
    Root(Result<Value, String>),
    Changes(Result<Value, String>),
    Diff(Result<Value, String>),
}

thread_local!(static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) });

fn with_state(window: &AppWindow, act: impl FnOnce(&AppWindow, &mut State)) {
    if let Some(state) = STATE.with(|slot| slot.borrow().clone()) {
        act(window, &mut state.borrow_mut());
    }
}

/// The folder a path is in; the top of a disk is in itself.
fn parent(path: &str) -> String {
    let path = path.trim_end_matches(['/', '\\']);
    match path.rfind(['/', '\\']) {
        Some(0) | None => "/".into(),
        // `C:` alone would be the current folder of that disk.
        Some(at) if path[..at].ends_with(':') => path[..=at].into(),
        Some(at) => path[..at].into(),
    }
}

fn name_of(path: &str) -> &str {
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() { path } else { name }
}

fn join(folder: &str, name: &str) -> String {
    let separator = if folder.contains('\\') { '\\' } else { '/' };
    format!("{}{separator}{name}", folder.trim_end_matches(['/', '\\']))
}

fn ask(window: &AppWindow, state: &mut State, path: String, wrap: fn(Result<Value, String>) -> Answer) {
    state.browser.turn += 1;
    let (weak, turn) = (window.as_weak(), state.browser.turn);
    let done = move |answer| {
        let _ = weak.upgrade_in_event_loop(move |window| {
            with_state(&window, |window, state| {
                if state.browser.turn == turn {
                    take(window, state, wrap(answer));
                }
            });
        });
    };
    if let Some(commands) = &state.commands {
        let _ = commands.send(Command::Read(path, Box::new(done)));
    }
}

/// Read what the tab shows again. What is there stays until the answer comes.
fn load(window: &AppWindow, state: &mut State) {
    let browser = &state.browser;
    let profile = encode(&state.view.profile);
    window.set_browse_open(!browser.open.is_empty());
    window.set_browse_branch(browser.branch);
    let title = if browser.open.is_empty() { &browser.folder } else { &browser.open };
    window.set_browse_title(name_of(title).into());
    window.set_browse_path(title.as_str().into());
    if browser.lines.row_count() == 0 {
        window.set_browse_note("Loading…".into());
    }
    if browser.folder.is_empty() {
        return ask(window, state, format!("/api/fs/default-cwd?profile={profile}"), Answer::Home);
    }
    let folder = encode(&browser.folder);
    if window.get_side_place() == CHANGES {
        ask(window, state, format!("/api/fs/git-root?profile={profile}&path={folder}"), Answer::Root);
    } else {
        ask(window, state, format!("/api/fs/list?profile={profile}&path={folder}"), Answer::List);
    }
}

/// Show another list from its top.
fn fresh(window: &AppWindow, state: &mut State) {
    state.browser.open.clear();
    state.browser.text.clear();
    empty(window, state);
    load(window, state);
}

fn empty(window: &AppWindow, state: &mut State) {
    state.browser.lines.set_vec(vec![]);
    window.set_browse_note("".into());
    window.set_browse_summary("".into());
    window.set_browse_key(window.get_browse_key() + 1);
}

fn go(window: &AppWindow, state: &mut State, folder: String) {
    let kept = &mut state.settings.folders;
    if kept.len() >= KEPT
        && let Some(old) = kept.keys().next().cloned()
    {
        kept.remove(&old);
    }
    // A chat that is not begun yet has no name to keep it under.
    if !state.view.active.is_empty() {
        kept.insert(state.view.key(), folder.clone());
        let _ = state.settings.save();
    }
    state.browser.folder = folder;
    fresh(window, state);
}

fn say(window: &AppWindow, state: &mut State, note: impl Into<slint::SharedString>) {
    state.browser.lines.set_vec(vec![]);
    window.set_browse_summary("".into());
    window.set_browse_note(note.into());
    find::again(window, state);
}

fn put(window: &AppWindow, state: &mut State, lines: Vec<SideLine>, summary: String) {
    state.browser.lines.set_vec(lines);
    window.set_browse_note("".into());
    window.set_browse_summary(summary.into());
    find::again(window, state);
}

pub fn is_text(line: &SideLine) -> bool {
    matches!(line.kind, PLAIN | ADDED | REMOVED)
}

pub fn is_entry(line: &SideLine) -> bool {
    matches!(line.kind, FOLDER | FILE | CHANGED)
}

pub fn is_removed(line: &SideLine) -> bool {
    line.kind == REMOVED
}

/// The open file, for the agent to find.
pub fn open_name(state: &State, change: bool) -> String {
    let browser = &state.browser;
    match change {
        true => format!("the change of {}", join(&browser.root, &browser.open)),
        false => browser.open.clone(),
    }
}

/// Nothing was found in a new line.
fn blank() -> SideLine {
    SideLine { from: -1, to: -1, ..Default::default() }
}

fn count(number: usize, one: &str) -> String {
    format!("{number} {one}{}", if number == 1 { "" } else { "s" })
}

fn take(window: &AppWindow, state: &mut State, answer: Answer) {
    let (Answer::Home(result)
    | Answer::List(result)
    | Answer::Text(result)
    | Answer::Root(result)
    | Answer::Changes(result)
    | Answer::Diff(result)) = &answer;
    let body = match result {
        Ok(body) => body.clone(),
        Err(error) => return say(window, state, format!("Could not read it: {error}")),
    };
    match answer {
        Answer::Home(_) => match body["cwd"].as_str().filter(|folder| !folder.is_empty()) {
            Some(folder) => {
                state.browser.folder = folder.into();
                load(window, state);
            }
            None => say(window, state, "Hermes has no folder for this chat."),
        },
        Answer::List(_) => match body["error"].as_str() {
            Some("ENOENT") => say(window, state, "This folder is not there any more."),
            Some("EACCES") => say(window, state, "Hermes may not read this folder."),
            Some(error) => say(window, state, format!("Could not read this folder: {error}")),
            None => {
                let lines = entries(&body);
                if lines.is_empty() {
                    return say(window, state, "Nothing to show in this folder.");
                }
                let folders = lines.iter().filter(|line| line.kind == FOLDER).count();
                let files = lines.len() - folders;
                put(window, state, lines, format!("{}, {}", count(folders, "folder"), count(files, "file")));
            }
        },
        Answer::Text(_) => {
            if body["binary"] == true {
                return say(window, state, "This is not a text file. Save it to open it in another app.");
            }
            let text = body["text"].as_str().unwrap_or("");
            state.browser.text = text.into();
            let lines = text_lines(text, code::lang_of(&state.browser.open));
            let total = text.lines().count();
            let cut = if total > LINES { format!(", the first {LINES} shown") } else { String::new() };
            if total == 0 {
                return say(window, state, "This file is empty.");
            }
            put(window, state, lines, format!("{}{cut}", count(total, "line")));
        }
        Answer::Root(_) => match body["root"].as_str().filter(|root| !root.is_empty()) {
            Some(root) => {
                state.browser.root = root.into();
                let scope = if state.browser.branch { "branch" } else { "uncommitted" };
                let path = format!("/api/git/review/list?path={}&scope={scope}", encode(root));
                window.set_browse_title(name_of(root).into());
                ask(window, state, path, Answer::Changes);
            }
            None => say(window, state, "This folder has no git repository. Pick a project above."),
        },
        Answer::Changes(_) => {
            let lines = changes(&body);
            if lines.is_empty() {
                return say(
                    window,
                    state,
                    match state.browser.branch {
                        true => "This branch is no different from the main one.",
                        false => "Everything is committed. Look under This branch for earlier work.",
                    },
                );
            }
            let (added, removed) =
                lines.iter().fold((0, 0), |(a, r), line| (a + line.added, r + line.removed));
            let summary = format!("{}, +{added} −{removed}", count(lines.len(), "file"));
            put(window, state, lines, summary);
        }
        Answer::Diff(_) => {
            let diff = body["diff"].as_str().unwrap_or("");
            state.browser.text = diff.into();
            let lines = diff_lines(diff, code::lang_of(&state.browser.open));
            if lines.is_empty() {
                return say(window, state, "There are no lines to compare in this file.");
            }
            let of = |kind| lines.iter().filter(|line| line.kind == kind).count();
            let cut =
                if lines.len() == LINES { format!(", the first {LINES} lines shown") } else { String::new() };
            let summary = format!("+{} −{}{cut}", of(ADDED), of(REMOVED));
            put(window, state, lines, summary);
        }
    }
}

fn entries(body: &Value) -> Vec<SideLine> {
    let rows = body["entries"].as_array().into_iter().flatten();
    rows.filter_map(|row| {
        let kind = if row["isDirectory"] == true { FOLDER } else { FILE };
        Some(SideLine {
            kind,
            text: row["name"].as_str()?.into(),
            path: row["path"].as_str()?.into(),
            ..blank()
        })
    })
    .collect()
}

fn changes(body: &Value) -> Vec<SideLine> {
    let rows = body["files"].as_array().into_iter().flatten();
    rows.filter_map(|row| {
        let path = row["path"].as_str()?;
        let folder = path.trim_end_matches('/').rsplit_once('/').map_or("", |(folder, _)| folder);
        Some(SideLine {
            kind: CHANGED,
            text: name_of(path).into(),
            detail: folder.into(),
            path: path.into(),
            number: match row["status"].as_str() {
                Some("?" | "A") => "new",
                Some("D") => "deleted",
                Some("R") => "renamed",
                Some("U") => "conflict",
                _ => "",
            }
            .into(),
            added: row["added"].as_i64().unwrap_or(0) as i32,
            removed: row["removed"].as_i64().unwrap_or(0) as i32,
            ..blank()
        })
    })
    .collect()
}

pub fn text_lines(text: &str, lang: &str) -> Vec<SideLine> {
    let shown = text.lines().take(LINES).collect::<Vec<_>>().join("\n");
    let numbered = code::lines(&shown, lang).into_iter().zip(text.lines()).enumerate();
    let line = |(index, (styled, text)): (usize, (_, &str))| SideLine {
        kind: PLAIN,
        text: text.into(),
        styled,
        number: (index + 1).to_string().into(),
        ..blank()
    };
    numbered.map(line).collect()
}

/// The lines of the change of one file, numbered as in the file.
fn diff_lines(diff: &str, lang: &str) -> Vec<SideLine> {
    let mut rows: Vec<(i32, String, &str)> = Vec::new();
    let (mut old, mut new) = (0, 0);
    // What stands before the first part only names the file.
    for line in diff.lines().skip_while(|line| !line.starts_with("@@")).take(LINES) {
        if line.starts_with("@@") {
            let start = |sign: char| {
                let numbers = line.split(' ').find_map(|part| part.strip_prefix(sign))?;
                numbers.split(',').next()?.parse::<usize>().ok()
            };
            (old, new) = (start('-').unwrap_or(1), start('+').unwrap_or(1));
            let place = line.splitn(3, "@@").nth(2).unwrap_or("").trim();
            rows.push((HUNK, new.to_string(), place));
            continue;
        }
        let rest = line.get(1..).unwrap_or("");
        match line.as_bytes().first() {
            Some(b'+') => {
                rows.push((ADDED, new.to_string(), rest));
                new += 1;
            }
            Some(b'-') => {
                rows.push((REMOVED, old.to_string(), rest));
                old += 1;
            }
            // "No newline at end of file".
            Some(b'\\') => {}
            _ => {
                rows.push((PLAIN, new.to_string(), rest));
                (old, new) = (old + 1, new + 1);
            }
        }
    }
    let source = rows.iter().map(|(_, _, text)| *text).collect::<Vec<_>>().join("\n");
    let styled = code::lines(&source, lang);
    let line = |((kind, number, text), styled): ((i32, String, &str), _)| SideLine {
        kind,
        styled,
        text: text.into(),
        number: number.into(),
        ..blank()
    };
    rows.into_iter().zip(styled).map(line).collect()
}

/// Bring up what a tab other than the artifacts shows.
pub fn show(window: &AppWindow, state: &mut State) {
    if window.get_side_place() != MADE {
        fresh(window, state);
    }
}

/// The folder of the open chat: the one picked for it, or where it works.
fn home(state: &State) -> String {
    let picked = state.settings.folders.get(&state.view.key()).filter(|_| !state.view.active.is_empty());
    picked.unwrap_or(&state.view.place.folder).clone()
}

/// Files the panel can do more with than list their lines.
fn made_of(name: &str) -> Option<&'static str> {
    match code::lang_of(name) {
        "html" | "htm" => Some("html"),
        "svg" => Some("svg"),
        "md" | "markdown" => Some("markdown"),
        "mmd" | "mermaid" => Some("mermaid"),
        "slint" => Some("slint"),
        _ => None,
    }
}

/// Bring up what the agent wants to be seen.
fn present(window: &AppWindow, state: &mut State, place: &str, label: &str) {
    state.side.presented = state.view.streaming;
    if artifact::is_address(place) {
        return artifact::open(window, state, "html", place, if label.is_empty() { place } else { label });
    }
    let path = place.strip_prefix("file://").unwrap_or(place).to_string();
    let name = name_of(&path).to_lowercase();
    if PICTURES.contains(&code::lang_of(&name)) || media::is_playable(&name) {
        return fetch(window, state, path, |window, name, bytes| {
            media::preview(window, name, bytes.into(), true)
        });
    }
    let Some(lang) = made_of(&name) else {
        window.set_side_place(FILES.into());
        window.set_side_open(true);
        state.browser.folder = parent(&path);
        return pick(window, state, SideLine { kind: FILE, text: name.into(), path: path.into(), ..blank() });
    };
    let label = if label.is_empty() { name_of(&path).to_string() } else { label.to_string() };
    let address = format!("/api/fs/read-text?profile={}&path={}", encode(&state.view.profile), encode(&path));
    let weak = window.as_weak();
    let done = move |answer: Result<Value, String>| {
        let _ = weak.upgrade_in_event_loop(move |window| match answer {
            Ok(body) => with_state(&window, |window, state| {
                artifact::open(window, state, lang, body["text"].as_str().unwrap_or(""), &label);
            }),
            Err(error) => window.set_notice(format!("Could not open {path}: {error}").into()),
        });
    };
    if let Some(commands) = &state.commands {
        let _ = commands.send(Command::Read(address, Box::new(done)));
    }
}

/// Follow the open chat, and its work once a turn is over.
pub fn update(window: &AppWindow, state: &mut State, previous: &View) {
    if state.view.shown != previous.shown
        && let Some(shown) = state.view.shown.clone()
    {
        present(window, state, &shown.place, &shown.label);
    }
    let shown = window.get_side_open() && window.get_side_place() != MADE;
    let begun = previous.active.is_empty() && state.view.streaming;
    let moved = state.view.key() != previous.key() && !begun;
    if moved || (state.view.place != previous.place && !begun) {
        let home = home(state);
        if moved || home != state.browser.folder {
            state.browser.folder = home;
            state.browser.open.clear();
            state.browser.text.clear();
            empty(window, state);
            // Whatever is on its way belongs to the chat before.
            state.browser.turn += 1;
            if shown {
                load(window, state);
            }
        }
    } else if shown && previous.streaming && !state.view.streaming && state.browser.open.is_empty() {
        load(window, state);
    }
}

fn pick(window: &AppWindow, state: &mut State, line: SideLine) {
    let profile = encode(&state.view.profile);
    match line.kind {
        FOLDER => go(window, state, line.path.into()),
        FILE => {
            let name = line.text.to_lowercase();
            let picture = PICTURES.contains(&code::lang_of(&name));
            if picture || media::is_playable(&name) {
                return fetch(window, state, line.path.into(), |window, name, bytes| {
                    media::preview(window, name, bytes.into(), true);
                });
            }
            state.browser.open = line.path.to_string();
            let path = format!("/api/fs/read-text?profile={profile}&path={}", encode(&line.path));
            opened(window, state);
            ask(window, state, path, Answer::Text);
        }
        CHANGED if line.path.ends_with('/') => {
            let folder = join(&state.browser.root, line.path.trim_end_matches('/'));
            window.set_side_place(FILES.into());
            go(window, state, folder);
        }
        CHANGED => {
            let (root, file) = (encode(&state.browser.root), encode(&line.path));
            state.browser.open = line.path.to_string();
            let path = match state.browser.branch {
                true => format!("/api/git/review/diff?path={root}&file={file}&scope=branch"),
                // Against the last commit, whether it is staged or not.
                false => format!("/api/git/file-diff?path={root}&file={file}"),
            };
            opened(window, state);
            ask(window, state, path, Answer::Diff);
        }
        _ => {}
    }
}

fn opened(window: &AppWindow, state: &mut State) {
    empty(window, state);
    let open = state.browser.open.as_str();
    window.set_browse_open(true);
    window.set_browse_title(name_of(open).into());
    window.set_browse_path(open.into());
    window.set_browse_note("Loading…".into());
}

fn fetch(
    window: &AppWindow,
    state: &State,
    path: String,
    then: impl FnOnce(&AppWindow, String, Vec<u8>) + Send + 'static,
) {
    let (weak, name) = (window.as_weak(), name_of(&path).to_string());
    let done = move |bytes: Result<Vec<u8>, String>| {
        let _ = weak.upgrade_in_event_loop(move |window| match bytes {
            Ok(bytes) => then(&window, name, bytes),
            Err(error) => window.set_notice(format!("Could not load {name}: {error}").into()),
        });
    };
    if let Some(commands) = &state.commands {
        let _ = commands.send(Command::Fetch(path, Box::new(done)));
    }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
    window.set_browse_lines(state.borrow().browser.lines.clone().into());
    let act = |act: fn(&AppWindow, &mut State)| {
        let weak = window.as_weak();
        move || with_state(&weak.unwrap(), act)
    };
    window.on_browse_again(act(load));
    window.on_browse_back(act(|window, state| {
        if state.browser.open.is_empty() {
            let up = parent(&state.browser.folder);
            go(window, state, up);
        } else {
            fresh(window, state);
        }
    }));
    window.on_browse_copy(act(|window, state| {
        let text = match state.browser.open.is_empty() {
            true => &state.browser.folder,
            false => &state.browser.text,
        };
        window.invoke_copy(text.as_str().into());
    }));
    window.on_browse_save(act(|window, state| {
        fetch(window, state, state.browser.open.clone(), |window, name, bytes| {
            if let Some(target) = media::pick_target(&name) {
                let saved = std::fs::write(&target, bytes).map_err(|error| error.to_string());
                window.set_notice(media::saved_note(&target, saved).into());
            }
        });
    }));
    let weak = window.as_weak();
    window.on_browse_pick(move |index| {
        with_state(&weak.unwrap(), |window, state| {
            if let Some(line) = state.browser.lines.row_data(index as usize) {
                pick(window, state, line);
            }
        });
    });
    let weak = window.as_weak();
    window.on_browse_folder(move |folder| {
        with_state(&weak.unwrap(), |window, state| {
            // Nothing: back to where the chat works.
            if folder.is_empty() {
                state.settings.folders.remove(&state.view.key());
                let _ = state.settings.save();
                state.browser.folder = state.view.place.folder.clone();
                fresh(window, state);
            } else {
                go(window, state, folder.into());
            }
        });
    });
    let weak = window.as_weak();
    window.on_browse_scope(move |branch| {
        with_state(&weak.unwrap(), |window, state| {
            state.browser.branch = branch;
            fresh(window, state);
        });
    });
    let tx = commands.clone();
    window.on_browse_projects(move || drop(tx.send(Command::LoadProjects)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn folders_go_up_to_the_top() {
        assert_eq!(parent("/home/u/repo/"), "/home/u");
        assert_eq!(parent("/home"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("C:\\Users\\u"), "C:\\Users");
        assert_eq!(parent("C:\\Users"), "C:\\");
        assert_eq!((name_of("/home/u/"), name_of("/")), ("u", "/"));
        assert_eq!((join("/a/", "b"), join("C:\\a", "b")), ("/a/b".into(), "C:\\a\\b".into()));
    }

    #[test]
    fn a_change_is_numbered_as_in_the_file() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -10,3 +10,4 @@ fn main\n a\n-b\n+c\n+d\n\n\\ No newline at end of file\n@@ -40 +41 @@\n-x\n+y\n";
        let lines = diff_lines(diff, "rs");
        let seen: Vec<_> = lines.iter().map(|line| (line.kind, line.number.as_str())).collect();
        assert_eq!(
            seen,
            [
                (HUNK, "10"),
                (PLAIN, "10"),
                (REMOVED, "11"),
                (ADDED, "11"),
                (ADDED, "12"),
                (PLAIN, "13"),
                (HUNK, "41"),
                (REMOVED, "40"),
                (ADDED, "41"),
            ]
        );
        assert_eq!(lines[0].text, "fn main");
        assert!(diff_lines("Binary files a/x and b/x differ", "png").is_empty());
    }

    #[test]
    fn lists_are_read() {
        let body = json!({ "files": [
            { "path": "src/a.rs", "added": 4, "removed": 1, "status": "M", "staged": false },
            { "path": "new/", "added": 0, "removed": 0, "status": "?", "staged": false } ] });
        let lines = changes(&body);
        assert_eq!((lines[0].text.as_str(), lines[0].detail.as_str(), lines[0].added), ("a.rs", "src", 4));
        assert_eq!((lines[1].text.as_str(), lines[1].number.as_str()), ("new", "new"));
        assert_eq!(text_lines("a\n\nb\n", "").len(), 3);
    }
}
