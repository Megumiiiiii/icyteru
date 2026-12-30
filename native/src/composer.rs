//! The composer: draft, attachments, prompt history, slash menu and model menu.

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

use slint::{ComponentHandle, Model, SharedString, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::State,
    client::{self, Command, QueueState, View},
    comment::Comment,
    groups, listing, media,
    ops::{self, Attachment, Draft, ModelChoice, ReplyTo, SessionRef},
    rows, sessions,
    transcript::Role,
    ui::{AppWindow, CommentChip, FileChip, ModelRow, ProjectItem, QueueItem, SlashItem},
};

const COMMANDS: [(&str, &str); 8] = [
    ("/thread", "Give a task its own chat, which reports back here"),
    ("/branch", "Go on in a copy of this chat"),
    ("/compress", "Summarize older turns to free context window"),
    ("/status", "Show gateway and session status"),
    ("/model", "Inspect or switch the active model"),
    ("/reasoning", "Inspect or change reasoning effort"),
    ("/goal", "Set, check or clear this chat goal"),
    ("/help", "Show available Hermes commands"),
];

#[derive(Default)]
pub struct Composer {
    pub files: Vec<Attachment>,
    pub reply: Option<ReplyTo>,
    pub refs: Vec<SessionRef>,
    pub comments: Vec<Comment>,
    /// Position in the prompt history, and the draft it was entered from.
    recalled: Option<usize>,
    stash: String,
    restored: u64,
    /// The chat this belongs to, and what was typed in the others.
    chat: String,
    drafts: HashMap<String, Draft>,
}

type Shared = Rc<RefCell<State>>;
type Commands = mpsc::UnboundedSender<Command>;

fn model<T: Clone + 'static>(items: Vec<T>) -> slint::ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

fn paint_files(window: &AppWindow, files: &[Attachment]) {
    let chips = files.iter().map(|file| {
        // Only a small square is kept decoded.
        let side = (64.0 * window.window().scale_factor()) as u32;
        let picture = file.is_image().then(|| image::load_from_memory(&file.bytes).ok()).flatten();
        let picture =
            picture.map(|image| slint::Image::from_rgba8(media::pixels(media::cover(image, side, side))));
        FileChip {
            name: file.name.as_str().into(),
            badge: if media::is_playable(&file.name) { "play".into() } else { rows::badge(&file.name) },
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
        }
    });
    window.set_files(model(chips.collect()));
}

fn paint_reply(window: &AppWindow, reply: &Option<ReplyTo>) {
    let label = reply.as_ref().map(|reply| {
        format!("Replying to{}: {}", if reply.from_user { " yourself" } else { "" }, reply.excerpt)
    });
    window.set_reply_label(label.unwrap_or_default().into());
}

fn paint_refs(window: &AppWindow, refs: &[SessionRef]) {
    window.set_refs(model(refs.iter().map(|r| r.title.as_str().into()).collect()));
}

fn paint_comments(window: &AppWindow, comments: &[Comment]) {
    let chip = |c: &Comment| CommentChip { words: c.words.as_str().into(), about: c.short().into() };
    window.set_comments(model(comments.iter().map(chip).collect()));
}

/// Keep a comment for the next message.
pub fn comment(window: &AppWindow, state: &mut State, comment: Comment) {
    state.composer.comments.push(comment);
    paint_comments(window, &state.composer.comments);
}

/// Attach another chat to the draft, for Hermes to read.
pub fn mention(window: &AppWindow, state: &Shared, id: &str) {
    let mut state = state.borrow_mut();
    let Some(session) = state.view.sessions.iter().find(|s| s.id == id) else { return };
    let (id, title) = (session.id.clone(), session.title.clone());
    let chat = SessionRef { id, title, profile: state.view.profile.clone() };
    if !state.composer.refs.contains(&chat) {
        state.composer.refs.push(chat);
    }
    paint_refs(window, &state.composer.refs);
    window.invoke_focus_composer();
}

/// Commands the app carries out itself. False when it is not one of them.
fn own_command(
    window: &AppWindow,
    state: &Shared,
    commands: &mpsc::UnboundedSender<Command>,
    text: &str,
) -> bool {
    let text = text.trim();
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    if !matches!(name, "/thread" | "/branch") {
        return false;
    }
    let chat = state.borrow().view.active.clone();
    if chat.is_empty() {
        window.set_notice("Send a first message here before splitting the chat.".into());
        return true;
    }
    window.set_draft("".into());
    if name == "/thread" {
        sessions::ask_thread(window, &chat, rest.trim());
    } else {
        let _ = commands.send(Command::Branch(chat));
    }
    true
}

/// Files read on another thread come back through a hook, because the state
/// lives on the UI thread.
fn receive_files(window: &AppWindow, state: &Shared) {
    let (weak, state) = (window.as_weak(), state.clone());
    let add: AddFiles = Box::new(move |files, error| {
        let Some(window) = weak.upgrade() else { return };
        if !files.is_empty() {
            let mut state = state.borrow_mut();
            if window.get_page() == "groups" {
                groups::add_files(&window, &mut state, files);
            } else {
                state.composer.files.extend(files);
                paint_files(&window, &state.composer.files);
                window.invoke_focus_composer();
            }
        }
        if let Some(error) = error {
            window.set_notice(error.into());
        }
    });
    ADD.with(|hook| *hook.borrow_mut() = Some(add));
}

type AddFiles = Box<dyn Fn(Vec<Attachment>, Option<String>)>;

thread_local!(static ADD: RefCell<Option<AddFiles>> = const { RefCell::new(None) });

/// Read files off the UI thread, then add them to the draft.
pub fn add_paths(window: &AppWindow, paths: Vec<PathBuf>) {
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut files = Vec::new();
        let mut error = None;
        for path in paths {
            match ops::read_file(&path) {
                Ok(file) => files.push(file),
                Err(reason) => error = Some(reason),
            }
        }
        let _ = weak.upgrade_in_event_loop(move |_| {
            ADD.with(|add| {
                if let Some(add) = add.borrow().as_ref() {
                    add(files, error);
                }
            });
        });
    });
}

/// Take files or a picture from the clipboard; false leaves the paste to the text field.
fn paste(window: &AppWindow, state: &Shared) -> bool {
    #[cfg(target_os = "android")]
    {
        let _ = (window, state);
        return false;
    }
    #[cfg(not(target_os = "android"))]
    {
        let Ok(mut clipboard) = arboard::Clipboard::new() else { return false };
        if let Ok(paths) = clipboard.get().file_list()
            && !paths.is_empty()
        {
            add_paths(window, paths);
            return true;
        }
        // Programs often offer text together with a rendering of it; prefer the text.
        if clipboard.get_text().is_ok_and(|text| !text.is_empty()) {
            return false;
        }
        let Ok(picture) = clipboard.get_image() else { return false };
        let (width, height) = (picture.width as u32, picture.height as u32);
        let Some(picture) = image::RgbaImage::from_raw(width, height, picture.bytes.into_owned()) else {
            return false;
        };
        let mut bytes = std::io::Cursor::new(Vec::new());
        if picture.write_to(&mut bytes, image::ImageFormat::Png).is_err() {
            return false;
        }
        let count = state.borrow().composer.files.len() + 1;
        let file = Attachment {
            name: format!("pasted-{count}.png"),
            mime: "image/png".into(),
            bytes: Arc::new(bytes.into_inner()),
        };
        let mut state = state.borrow_mut();
        if window.get_page() == "groups" {
            groups::add_files(window, &mut state, vec![ops::compress_image(file)]);
            return true;
        }
        state.composer.files.push(ops::compress_image(file));
        paint_files(window, &state.composer.files);
        true
    }
}

/// Empty the composer into a draft.
fn take(window: &AppWindow, state: &Shared, text: &str) -> Draft {
    let mut state = state.borrow_mut();
    let mut draft = Draft {
        text: text.to_string(),
        files: std::mem::take(&mut state.composer.files),
        reply: state.composer.reply.take(),
        refs: std::mem::take(&mut state.composer.refs),
        comments: std::mem::take(&mut state.composer.comments),
    };
    draft.attach_marks();
    state.composer.recalled = None;
    state.settings.remember_prompt(text);
    let _ = state.settings.save();
    window.set_draft("".into());
    window.set_slash(model(vec![]));
    paint_files(window, &[]);
    paint_reply(window, &None);
    paint_refs(window, &[]);
    paint_comments(window, &[]);
    draft
}

/// What was typed but not sent.
fn typed(window: &AppWindow, composer: &mut Composer) -> Draft {
    Draft {
        text: window.get_draft().into(),
        files: std::mem::take(&mut composer.files),
        reply: composer.reply.take(),
        refs: std::mem::take(&mut composer.refs),
        comments: std::mem::take(&mut composer.comments),
    }
}

fn show(window: &AppWindow, composer: &mut Composer, draft: Draft) {
    if window.get_draft() != draft.text.as_str() {
        window.set_draft(draft.text.into());
        window.invoke_end_draft();
    }
    (composer.files, composer.reply, composer.refs) = (draft.files, draft.reply, draft.refs);
    composer.recalled = None;
    paint_files(window, &composer.files);
    paint_reply(window, &composer.reply);
    paint_refs(window, &composer.refs);
    composer.comments = draft.comments;
    paint_comments(window, &composer.comments);
    paint_slash(window);
}

/// Put a returned message in front of what was typed since.
fn merge(returned: &Draft, typed: Draft) -> Draft {
    let mut out = returned.clone();
    if !typed.text.trim().is_empty() {
        out.text = format!("{}\n{}", returned.text, typed.text);
    }
    out.files.extend(typed.files);
    out.reply = typed.reply.or(out.reply);
    out.comments.extend(typed.comments);
    out.refs.extend(typed.refs.into_iter().filter(|r| !returned.refs.contains(r)));
    out
}

fn paint_slash(window: &AppWindow) {
    let draft = window.get_draft();
    let query =
        draft.strip_prefix('/').filter(|q| q.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)));
    let items = match query.map(str::to_lowercase) {
        Some(query) => COMMANDS
            .iter()
            .filter(|(name, detail)| name[1..].starts_with(&query) || detail.to_lowercase().contains(&query))
            .map(|(name, detail)| SlashItem { command: (*name).into(), detail: (*detail).into() })
            .collect(),
        None => vec![],
    };
    window.set_slash_index(0);
    window.set_slash(model(items));
}

fn favorite_key(choice: &ModelChoice) -> String {
    format!("{}:{}", choice.provider_id, choice.id)
}

fn paint_models(window: &AppWindow, state: &State) {
    let models = &state.view.models;
    let mut providers: Vec<&str> = Vec::new();
    for choice in models.iter() {
        if !providers.contains(&choice.provider.as_str()) {
            providers.push(&choice.provider);
        }
    }
    let labels: Vec<SharedString> =
        ["All providers", "Favorites"].iter().chain(providers.iter()).map(|p| (*p).into()).collect();
    if window.get_providers().iter().ne(labels.iter().cloned()) {
        window.set_providers(model(labels));
        window.set_provider_index(0);
    }
    let picked = window.get_provider_index();
    let needle = window.get_model_search().trim().to_lowercase();
    let rows = models.iter().enumerate().filter_map(|(index, choice)| {
        let favorite = state.settings.favorites.contains(&favorite_key(choice));
        let shown = match picked {
            ..=0 => true,
            1 => favorite,
            index => providers.get(index as usize - 2) == Some(&choice.provider.as_str()),
        };
        let text = format!("{} {} {}", choice.label, choice.provider, choice.id).to_lowercase();
        (shown && text.contains(&needle)).then(|| ModelRow {
            index: index as i32,
            label: choice.label.as_str().into(),
            provider: choice.provider.as_str().into(),
            current: choice.is_current(&state.view.model, &state.view.provider),
            favorite,
        })
    });
    window.set_models(model(rows.collect()));

    let provider = match picked {
        ..=1 => state.view.provider.to_lowercase(),
        index => {
            let name = providers.get(index as usize - 2);
            let choice = models.iter().find(|c| Some(&c.provider.as_str()) == name);
            choice.map(|c| c.provider_id.to_lowercase()).unwrap_or_default()
        }
    };
    let quota = state.view.quotas.iter().find(|q| q.provider == provider);
    let text = quota.map(|q| {
        let resets = chrono::DateTime::parse_from_rfc3339(&q.resets).ok();
        let resets =
            resets.map(|at| at.with_timezone(&chrono::Local).format(", resets %-d %b at %H:%M").to_string());
        format!("{}: {}% left{}", q.provider, q.remaining, resets.unwrap_or_default())
    });
    window.set_quota_text(text.unwrap_or_default().into());
    window.set_quota_left(quota.map_or(0.0, |q| f32::from(q.remaining) / 100.0));
}

fn effort_label(level: &str) -> &str {
    match level {
        "none" => "Off",
        "minimal" => "Min",
        "low" => "Low",
        "" | "medium" => "Med",
        "high" => "High",
        "xhigh" => "XHigh",
        "max" => "Max",
        "ultra" => "Ultra",
        other => other,
    }
}

pub fn compress_text(view: &View) -> String {
    match &view.compress {
        Some(c) if c.running => format!("{} {}s", c.message, c.started.elapsed().as_secs()),
        Some(c) => c.message.clone(),
        None => String::new(),
    }
}

pub fn paint(window: &AppWindow, state: &mut State, previous: &View) {
    let view = state.view.clone();
    let composer = &mut state.composer;
    let chat = view.key();
    if chat != composer.chat {
        // A new chat that just got its id keeps what is being typed.
        if view.epoch != previous.epoch {
            let left = typed(window, composer);
            if !left.is_empty() || left.reply.is_some() {
                composer.drafts.insert(composer.chat.clone(), left);
            }
            let next = composer.drafts.remove(&chat).unwrap_or_default();
            show(window, composer, next);
        }
        composer.chat = chat;
    }
    for (number, chat, draft) in &view.restore {
        if *number <= composer.restored {
            continue;
        }
        composer.restored = *number;
        if *chat == composer.chat {
            let typed = typed(window, composer);
            show(window, composer, merge(draft, typed));
        } else {
            let typed = composer.drafts.remove(chat).unwrap_or_default();
            composer.drafts.insert(chat.clone(), merge(draft, typed));
        }
    }
    if view.queued != previous.queued {
        let items = view.queued.iter().map(|entry| {
            let parts = [entry.text.clone()].into_iter().chain(entry.files.iter().cloned());
            QueueItem {
                id: entry.id.as_str().into(),
                text: parts.filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
                note: match entry.state {
                    QueueState::Queued => "",
                    QueueState::Unknown => "Gateway status unknown",
                    QueueState::Failed => "Hermes could not run this message.",
                }
                .into(),
                failed: entry.state == QueueState::Failed,
                busy: entry.state == QueueState::Unknown,
            }
        });
        window.set_queue(model(items.collect()));
        let editing = window.get_editing_id();
        if !view.queued.iter().any(|entry| entry.id == editing.as_str()) {
            window.set_editing_id("".into());
        }
    }
    let compress = view.compress.as_ref().filter(|c| c.session == view.active);
    window.set_compress_visible(compress.is_some());
    window.set_compress_running(compress.is_some_and(|c| c.running));
    window.set_compress_failed(compress.is_some_and(|c| c.failed));
    window.set_compress_text(compress_text(&view).into());

    let effort = if view.reasoning.is_empty() { &view.global_reasoning } else { &view.reasoning };
    window.set_reasoning(if effort.is_empty() { "medium" } else { effort }.into());
    window.set_reasoning_label(effort_label(effort).into());
    window.set_place(view.place.name.as_str().into());
    window.set_branch(view.place.branch.as_str().into());
    window.set_chat_started(!view.active.is_empty());
    window.set_projects_loaded(view.projects.is_some());
    window.set_project_busy(view.making.busy);
    window.set_project_error(view.making.error.as_str().into());
    if view.making.done != previous.making.done && window.get_menu() == "new-project" {
        window.set_menu("".into());
        window.invoke_focus_composer();
    }
    if view.projects != previous.projects || view.place != previous.place {
        let items = view.projects.iter().flat_map(|all| all.iter()).map(|project| ProjectItem {
            name: project.name.as_str().into(),
            path: project.path.as_str().into(),
            current: project.path == view.place.project,
        });
        window.set_projects(model(items.collect()));
    }
    window.set_model_confirm(view.model_confirm.as_str().into());
    if !view.model_confirm.is_empty() && previous.model_confirm.is_empty() {
        window.set_menu("model".into());
    }
    let changed = !Arc::ptr_eq(&view.models, &previous.models)
        || view.model != previous.model
        || view.provider != previous.provider
        || !Arc::ptr_eq(&view.quotas, &previous.quotas);
    if changed {
        window.set_models_loaded(!view.models.is_empty());
        paint_models(window, state);
    }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &Commands) {
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_send(move |text| {
        let window = weak.unwrap();
        if own_command(&window, &shared, &tx, &text) {
            return;
        }
        let draft = take(&window, &shared, &text);
        if !draft.is_empty() {
            let _ = tx.send(Command::Send(draft));
            window.invoke_jump_to_end();
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_send_as(move |how| {
        let window = weak.unwrap();
        if own_command(&window, &shared, &tx, &window.get_draft()) {
            return;
        }
        let draft = take(&window, &shared, &window.get_draft());
        if draft.is_empty() {
            return;
        }
        // Steering carries only text; files can still go through the queue.
        let _ = tx.send(match how.as_str() {
            "interrupt" => Command::InterruptAndSend(draft),
            "steer" if draft.files.is_empty() => Command::Steer(draft.body()),
            "redirect" if draft.files.is_empty() => Command::Redirect(draft.body()),
            _ => Command::Queue(draft),
        });
        window.invoke_focus_composer();
        window.invoke_jump_to_end();
    });

    receive_files(window, state);
    let weak = window.as_weak();
    window.on_attach(move || {
        #[cfg(not(target_os = "android"))]
        if let Some(paths) = rfd::FileDialog::new().set_title("Attach files").pick_files() {
            add_paths(&weak.unwrap(), paths);
        }
        #[cfg(target_os = "android")]
        {
            let _ = &weak;
            crate::android::pick_files();
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_paste(move || paste(&weak.unwrap(), &shared));
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_remove_file(move |index| {
        let mut state = shared.borrow_mut();
        if (index as usize) < state.composer.files.len() {
            state.composer.files.remove(index as usize);
        }
        paint_files(&weak.unwrap(), &state.composer.files);
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_remove_ref(move |index| {
        let mut state = shared.borrow_mut();
        if (index as usize) < state.composer.refs.len() {
            state.composer.refs.remove(index as usize);
        }
        paint_refs(&weak.unwrap(), &state.composer.refs);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_remove_comment(move |index| {
        let mut state = shared.borrow_mut();
        if (index as usize) < state.composer.comments.len() {
            state.composer.comments.remove(index as usize);
        }
        paint_comments(&weak.unwrap(), &state.composer.comments);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_open_file(move |index| {
        let file = shared.borrow().composer.files.get(index as usize).cloned();
        if let Some(file) = file {
            media::preview(&weak.unwrap(), file.name, file.bytes, false);
        }
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_reply(move |id, text| {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let excerpt: String = line.chars().take(280).collect();
        let row_id = id.strip_prefix("row-").and_then(|id| id.parse().ok());
        let mut state = shared.borrow_mut();
        let from_user = state.view.messages.iter().any(|m| m.id == id.as_str() && m.role == Role::User);
        state.composer.reply = Some(ReplyTo { from_user, excerpt, row_id });
        paint_reply(&weak.unwrap(), &state.composer.reply);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_clear_reply(move || {
        shared.borrow_mut().composer.reply = None;
        paint_reply(&weak.unwrap(), &None);
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_retry(move |id| {
        let state = shared.borrow();
        if state.view.streaming {
            return;
        }
        let messages = &state.view.messages;
        let end = messages.iter().position(|m| m.id == id.as_str()).unwrap_or(messages.len());
        let Some(prompt) = messages[..end].iter().rev().find(|m| m.role != Role::Assistant) else { return };
        if prompt.role == Role::Notice {
            weak.unwrap().set_notice("That reply answered a notification, not a message of yours.".into());
            return;
        }
        let text = &prompt.text;
        if text.trim().is_empty() {
            weak.unwrap().set_notice("That message only had files. Attach them again to resend it.".into());
            return;
        }
        let _ = tx.send(Command::Send(text.trim().into()));
        weak.unwrap().invoke_jump_to_end();
    });

    let breaking = window.as_weak();
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_break_line(move |text, caret| {
        match listing::next(&text, caret.max(0) as usize) {
            Some(listing::Next::End(start)) => start as i32,
            Some(listing::Next::Item(marker)) => {
                // Typed after the break itself, so undo treats both like any other typing.
                let weak = breaking.clone();
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    let Some(window) = weak.upgrade() else { return };
                    let text = slint::SharedString::from(marker);
                    let window = window.window();
                    window.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
                    window.dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
                });
                -1
            }
            None => -1,
        }
    });

    window.on_draft_changed(move || {
        shared.borrow_mut().composer.recalled = None;
        paint_slash(&weak.unwrap());
    });
    let weak = window.as_weak();
    let tx = commands.clone();
    let picking = state.clone();
    window.on_slash_pick(move |index| {
        let window = weak.unwrap();
        let picked = window.get_slash().row_data(index.max(0) as usize).filter(|_| index >= 0);
        window.set_slash(model(vec![]));
        match picked.map(|item| item.command) {
            Some(command) if command == "/compress" => {
                window.set_draft("".into());
                let _ = tx.send(Command::Compress);
            }
            Some(command) if own_command(&window, &picking, &tx, &command) => {}
            Some(command) => {
                window.set_draft(format!("{command} ").into());
                window.invoke_focus_composer();
            }
            None => {}
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_history(move |older| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let next = match (state.composer.recalled, older) {
            (None, true) => Some(0),
            (Some(index), true) => Some(index + 1),
            (Some(index), false) => index.checked_sub(1),
            (None, false) => return,
        };
        if next.is_some_and(|index| index >= state.settings.history.len()) {
            return;
        }
        if state.composer.recalled.is_none() {
            state.composer.stash = window.get_draft().into();
        }
        state.composer.recalled = next;
        let text = match next {
            Some(index) => state.settings.history[index].clone(),
            None => std::mem::take(&mut state.composer.stash),
        };
        drop(state);
        window.set_draft(text.into());
        window.invoke_focus_composer();
    });

    let tx = commands.clone();
    window.on_queue_action(move |action, id| {
        let _ = tx.send(match action.as_str() {
            "now" => Command::SendQueuedNow(id.into()),
            "remove" => Command::RemoveQueued(id.into()),
            _ => Command::ResumeQueue,
        });
    });
    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_queue_save(move |id, text| {
        if !text.trim().is_empty() {
            weak.unwrap().set_editing_id("".into());
            let _ = tx.send(Command::EditQueued(id.into(), text.into()));
        }
    });

    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_open_models(move || {
        weak.unwrap().set_model_search("".into());
        let _ = tx.send(Command::LoadModels);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_models_changed(move || paint_models(&weak.unwrap(), &shared.borrow()));
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_pick_model(move |index| {
        let state = shared.borrow();
        let Some(choice) = state.view.models.get(index as usize) else { return };
        weak.unwrap().set_menu("".into());
        let _ = tx.send(Command::SetModel { model: choice.id.clone(), provider: choice.provider_id.clone() });
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_favorite_model(move |index| {
        let mut state = shared.borrow_mut();
        let Some(key) = state.view.models.get(index as usize).map(favorite_key) else { return };
        let favorites = &mut state.settings.favorites;
        match favorites.iter().position(|f| *f == key) {
            Some(at) => drop(favorites.remove(at)),
            None => favorites.push(key),
        }
        let _ = state.settings.save();
        paint_models(&weak.unwrap(), &state);
    });
    let tx = commands.clone();
    window.on_confirm_model(move |yes| {
        let _ = tx.send(Command::ConfirmModel(yes));
    });
    let tx = commands.clone();
    window.on_open_projects(move || drop(tx.send(Command::LoadProjects)));
    let shared = state.clone();
    window.on_suggest_folder(move |name| {
        let state = shared.borrow();
        let known = state.view.projects.as_deref().map_or(&[][..], Vec::as_slice);
        client::suggest_folder(known, &name).into()
    });
    let tx = commands.clone();
    window.on_make_project(move |name, folder| {
        drop(tx.send(Command::MakeProject { name: name.into(), folder: folder.into() }));
    });
    let tx = commands.clone();
    window.on_pick_project(move |path| drop(tx.send(Command::SetProject(path.into()))));
    let tx = commands.clone();
    window.on_pick_reasoning(move |level| {
        let _ = tx.send(Command::SetReasoning(level.into()));
    });
}
