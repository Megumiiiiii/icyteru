//! What a reply hands over to be looked at: pages, drawings, diagrams and
//! documents, in a panel beside the chat.
//!
//! Diagrams are laid out by a short-lived second process of this app. A strange
//! one can then neither take the app down nor leave its fonts in memory.

use std::{
    io::{Read, Write},
    process::{Command as Process, Stdio},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, VecModel};

use crate::{
    app::{Shared, State},
    browse,
    client::View,
    find,
    live::{Act, Look, News, Program, Size},
    markdown::{self, Block},
    media, rows,
    transcript::{Message, Role},
    ui::{AppWindow, Row, SideLine, Theme},
};

/// Makes a start of the app draw one diagram and end.
const DRAW: &str = "--draw-diagram";
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Drawing,
    Diagram,
    Document,
    /// A small program in Slint, which runs right in the panel.
    App,
    /// A block of code that was enlarged by hand; it is only ever shown as code.
    Source,
}

impl Kind {
    pub fn of(lang: &str) -> Self {
        match lang {
            "svg" => Self::Drawing,
            "mermaid" => Self::Diagram,
            "markdown" | "md" => Self::Document,
            "slint" => Self::App,
            "html" | "html-preview" | "widget" => Self::Page,
            _ => Self::Source,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Page => "HTML page",
            Self::Drawing => "Drawing",
            Self::Diagram => "Diagram",
            Self::Document => "Document",
            Self::App => "App",
            Self::Source => "Code",
        }
    }

    fn lang(self) -> &'static str {
        match self {
            Self::Page => "html",
            Self::Drawing => "svg",
            Self::Diagram => "mermaid",
            Self::Document => "markdown",
            Self::App => "slint",
            Self::Source => "txt",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Diagram => "mmd",
            Self::Document => "md",
            other => other.lang(),
        }
    }
}

/// The name the reply gave it, if any. The same name again is a new version.
pub fn title(kind: Kind, source: &str) -> Option<String> {
    let title = match kind {
        Kind::Page | Kind::Drawing => source
            .split_once("<title>")
            .and_then(|(_, rest)| rest.split_once("</title>"))
            .map(|(title, _)| title),
        Kind::Diagram => source.lines().take(12).find_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("title:").or_else(|| line.strip_prefix("title "));
            rest.or_else(|| line.strip_prefix("pie title "))
        }),
        Kind::Document => source.lines().find_map(|line| line.strip_prefix("# ")),
        Kind::Source => None,
        Kind::App => source
            .lines()
            .take(5)
            .find_map(|line| line.trim().strip_prefix("//")?.trim().strip_prefix("title:")),
    };
    let title = title?.trim().trim_matches('"').trim();
    (!title.is_empty()).then(|| title.chars().take(80).collect())
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    kind: Kind,
    title: String,
    named: bool,
    /// What it is written in.
    lang: String,
    /// Not from a reply, so it stays until the chat is left.
    kept: bool,
    versions: Vec<Arc<str>>,
}

/// Everything of that sort in a chat, a name once with all its versions.
fn collect(messages: &[Arc<Message>]) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for message in messages.iter().filter(|m| m.role == Role::Assistant && m.text.contains("```")) {
        for block in markdown::parse(&message.text) {
            if let Block::Artifact { lang, text } = block {
                add(&mut items, Kind::of(&lang), &lang, &text);
            }
        }
    }
    items
}

/// Where it is now: which one, and which version of it.
fn add(items: &mut Vec<Item>, kind: Kind, lang: &str, source: &str) -> (usize, usize) {
    if let Some(at) = find(items, source) {
        return at;
    }
    let name = title(kind, source);
    let known =
        items.iter().position(|item| item.named && item.kind == kind && Some(&item.title) == name.as_ref());
    if let Some(index) = known {
        items[index].versions.push(source.into());
        return (index, items[index].versions.len() - 1);
    }
    let same = items.iter().filter(|item| !item.named && item.kind == kind).count();
    let title = match (&name, same) {
        (Some(name), _) => name.clone(),
        (None, 0) => kind.name().to_string(),
        (None, before) => format!("{} {}", kind.name(), before + 1),
    };
    items.push(Item {
        kind,
        title,
        named: name.is_some(),
        lang: lang.into(),
        kept: false,
        versions: vec![source.into()],
    });
    (items.len() - 1, 0)
}

fn find(items: &[Item], source: &str) -> Option<(usize, usize)> {
    items.iter().enumerate().find_map(|(index, item)| {
        let version = item.versions.iter().rposition(|version| **version == *source)?;
        Some((index, version))
    })
}

/// The panel.
#[derive(Default)]
pub struct Side {
    items: Vec<Item>,
    shown: (usize, usize),
    pub rows: Rc<VecModel<Row>>,
    /// Its source, while that is on show.
    pub lines: Rc<VecModel<SideLine>>,
    program: Option<Program>,
    /// The agent showed something in this turn: what the reply holds must not cover it.
    pub presented: bool,
    /// Numbers what is drawn, so a late drawing of something else is dropped.
    drawn: i32,
}

impl Side {
    fn current(&self) -> Option<(&Item, &Arc<str>)> {
        let item = self.items.get(self.shown.0)?;
        Some((item, item.versions.get(self.shown.1)?))
    }
}

#[derive(Serialize, Deserialize)]
struct Order {
    source: String,
    ink: String,
    muted: String,
    line: String,
    accent: String,
    card: String,
}

fn lay_out(order: &Order) -> Result<String, String> {
    use mermaid_rs_renderer::{RenderOptions, Theme, render_strict};
    let theme = Theme {
        font_family: "Segoe UI, Noto Sans, DejaVu Sans, sans-serif".into(),
        background: "none".into(),
        primary_color: order.card.clone(),
        secondary_color: order.card.clone(),
        tertiary_color: order.card.clone(),
        primary_text_color: order.ink.clone(),
        text_color: order.ink.clone(),
        primary_border_color: order.accent.clone(),
        line_color: order.muted.clone(),
        edge_label_background: order.card.clone(),
        cluster_background: "none".into(),
        cluster_border: order.line.clone(),
        sequence_actor_fill: order.card.clone(),
        sequence_actor_border: order.accent.clone(),
        sequence_actor_line: order.muted.clone(),
        sequence_note_fill: order.card.clone(),
        sequence_note_border: order.muted.clone(),
        sequence_activation_fill: order.card.clone(),
        sequence_activation_border: order.accent.clone(),
        pie_title_text_color: order.ink.clone(),
        pie_legend_text_color: order.ink.clone(),
        ..Theme::dark()
    };
    let options = RenderOptions { theme, ..RenderOptions::default() };
    render_strict(&order.source, options).map_err(|error| error.to_string())
}

/// For `main`: whether this start was only for one diagram, which is done then.
pub fn helped() -> bool {
    if std::env::args().nth(1).as_deref() != Some(DRAW) {
        return false;
    }
    let mut order = String::new();
    let drawn = match std::io::stdin().read_to_string(&mut order) {
        Ok(_) => serde_json::from_str(&order).map_err(|e| e.to_string()).and_then(|order| lay_out(&order)),
        Err(error) => Err(error.to_string()),
    };
    let _ = std::io::stdout().write_all(serde_json::json!(drawn).to_string().as_bytes());
    true
}

/// Have a second process draw it (or render in-process on Android).
fn draw(order: &Order) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        return lay_out(order);
    }
    #[cfg(not(target_os = "android"))]
    {
        let failed = |error: std::io::Error| error.to_string();
        let mut process = Process::new(std::env::current_exe().map_err(failed)?);
        process.arg(DRAW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            process.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = process.spawn().map_err(failed)?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let order = serde_json::to_vec(order).map_err(|error| error.to_string())?;
        let answer = std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(&order);
            }
            let mut answer = String::new();
            stdout.map(|mut stdout| stdout.read_to_string(&mut answer));
            answer
        });
        let start = Instant::now();
        let ended = loop {
            match child.try_wait().map_err(failed)? {
                Some(status) => break status.success(),
                None if start.elapsed() > PATIENCE => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("It took too long to draw.".into());
                }
                None => std::thread::sleep(Duration::from_millis(15)),
            }
        };
        let answer: Option<Result<String, String>> =
            answer.join().ok().filter(|_| ended).and_then(|answer| serde_json::from_str(&answer).ok());
        answer.unwrap_or_else(|| Err("It could not be drawn.".into()))
    }
}

/// Its names and numbers, without touching what is on show.
fn label(window: &AppWindow, side: &Side) {
    let titles = side.items.iter().map(|item| item.title.as_str().into());
    window.set_side_titles(Rc::new(VecModel::from(titles.collect::<Vec<slint::SharedString>>())).into());
    let Some((item, _)) = side.current() else { return };
    window.set_side_title(item.title.as_str().into());
    window.set_side_kind(item.kind.name().into());
    window.set_side_index(side.shown.0 as i32);
    window.set_side_version(side.shown.1 as i32 + 1);
    window.set_side_versions(item.versions.len() as i32);
}

/// Let go of everything that is on show.
fn clear(window: &AppWindow, side: &mut Side) {
    side.drawn += 1;
    side.program = None;
    side.rows.set_vec(vec![]);
    side.lines.set_vec(vec![]);
    window.set_side_key(side.drawn);
    window.set_side_live(false);
    window.set_side_trouble(false);
    window.set_side_note("".into());
    window.set_side_picture(Default::default());
    window.set_side_frame(Default::default());
    window.invoke_box_end();
}

fn hex(colour: slint::Color) -> String {
    format!("#{:02x}{:02x}{:02x}", colour.red(), colour.green(), colour.blue())
}

/// How large a program can be: all of the panel between its two bars.
fn room(window: &AppWindow) -> Size {
    let scale = window.window().scale_factor();
    let pixels = |length: f32| (length * scale).round().clamp(1.0, 8000.0) as u32;
    Size { width: pixels(window.get_side_body_width()), height: pixels(window.get_side_body_height()), scale }
}

fn run(window: &AppWindow, source: &str) -> Result<Program, String> {
    let theme = window.global::<Theme>();
    let line = theme.get_line();
    let look = Look {
        background: hex(theme.get_bg()),
        ink: hex(theme.get_ink()),
        muted: hex(theme.get_muted()),
        line: format!("{}{:02x}", hex(line), line.alpha()),
        card: hex(theme.get_solid()),
        accent: hex(theme.get_accent()),
        accent_ink: hex(theme.get_accent_ink()),
        dark: theme.get_dark(),
    };
    let weak = window.as_weak();
    Program::start(source, look, room(window), move || {
        let _ = weak.upgrade_in_event_loop(|window| window.invoke_side_fresh());
    })
}

pub fn show(window: &AppWindow, state: &mut State) {
    clear(window, &mut state.side);
    label(window, &state.side);
    let Some((item, source)) = state.side.current().map(|(item, source)| (item.clone(), source.clone()))
    else {
        return;
    };
    let source = &source;
    let side = &mut state.side;
    let code = window.get_side_code() || item.kind == Kind::Source;
    window.set_side_code(code);
    window.set_side_source(item.kind == Kind::Source);
    window.set_side_page(item.kind == Kind::Page);
    window.set_side_address(is_address(source));
    if code {
        side.lines.set_vec(browse::text_lines(
            source,
            if item.kind == Kind::Source { &item.lang } else { item.kind.lang() },
        ));
        return find::again(window, state);
    }
    side.rows.set_vec(match item.kind {
        Kind::Document => rows::document(source),
        _ => vec![],
    });
    match item.kind {
        Kind::Drawing => match slint::Image::load_from_svg_data(source.as_bytes()) {
            Ok(picture) => window.set_side_picture(picture),
            Err(_) => window.set_side_note("This drawing has a mistake in it.".into()),
        },
        Kind::Diagram => {
            window.set_side_note("Drawing…".into());
            let theme = window.global::<Theme>();
            let order = Order {
                source: source.to_string(),
                ink: hex(theme.get_ink()),
                muted: hex(theme.get_muted()),
                line: hex(theme.get_muted()),
                accent: hex(theme.get_accent()),
                card: hex(theme.get_solid()),
            };
            let (weak, key) = (window.as_weak(), side.drawn);
            std::thread::spawn(move || {
                let drawn = draw(&order);
                let _ = weak.upgrade_in_event_loop(move |window| {
                    if window.get_side_key() != key {
                        return;
                    }
                    let picture = drawn.and_then(|svg| {
                        slint::Image::load_from_svg_data(svg.as_bytes())
                            .map_err(|_| "It could not be drawn.".to_string())
                    });
                    match picture {
                        Ok(picture) => {
                            window.set_side_picture(picture);
                            window.set_side_note("".into());
                        }
                        Err(error) => window.set_side_note(error.into()),
                    }
                });
            });
        }
        Kind::App => match run(window, source) {
            Ok(program) => {
                side.program = Some(program);
                window.set_side_live(true);
            }
            Err(error) => window.set_side_note(format!("It could not be started: {error}").into()),
        },
        _ => {}
    }
}

/// Keep up with the chat, once a reply is complete.
pub fn update(window: &AppWindow, state: &mut State, previous: &View) {
    let view = &state.view;
    let last = |view: &View| view.messages.last().cloned();
    let same = view.active == previous.active
        && view.messages.len() == previous.messages.len()
        && match (last(view), last(previous)) {
            (Some(new), Some(old)) => Arc::ptr_eq(&new, &old),
            (new, old) => new.is_none() && old.is_none(),
        };
    if view.streaming || (same && !previous.streaming) {
        return;
    }
    let other = view.active != previous.active && !previous.active.is_empty();
    let presented = std::mem::take(&mut state.side.presented);
    let mut items = collect(&view.messages);
    // What was enlarged by hand is in no reply as an artifact.
    if !other {
        items.extend(state.side.items.iter().filter(|item| item.kept).cloned());
    }
    if items == state.side.items && !other {
        return;
    }
    let was = state.side.current().map(|(_, source)| source.clone());
    let old = std::mem::replace(&mut state.side.items, items);
    let side = &state.side;
    window.set_side_count(side.items.len() as i32);
    let newest = side.items.iter().enumerate().rev().find_map(|(index, item)| {
        let source = item.versions.last()?;
        find(&old, source).is_none().then_some((index, item.versions.len() - 1))
    });
    let shown = old.get(state.side.shown.0).and_then(|item| item.versions.get(state.side.shown.1));
    let kept = shown.and_then(|source| find(&side.items, source));
    // Older messages that were loaded are no news.
    let grown = previous.streaming && !other && !presented;
    let shown = match (newest, kept) {
        // A program at work only makes room for its own next version.
        (Some(newest), kept)
            if grown && (side.program.is_none() || kept.is_none_or(|kept| kept.0 == newest.0)) =>
        {
            newest
        }
        (_, Some(kept)) => kept,
        _ => {
            (side.items.len().saturating_sub(1), side.items.last().map_or(0, |item| item.versions.len() - 1))
        }
    };
    state.side.shown = shown;
    if other {
        window.set_mark_stage(0);
        if window.get_side_open() {
            clear(window, &mut state.side);
            window.set_side_open(false);
        }
        return;
    }
    let source = |side: &Side| side.current().map(|(_, source)| source.clone());
    if window.get_side_open() {
        if source(&state.side) == was {
            // A program that runs goes on running.
            label(window, &state.side);
        } else {
            show(window, state);
        }
    } else if newest.is_some() && grown && state.settings.side_auto && !window.get_side_over() {
        window.set_side_place(browse::MADE.into());
        window.set_side_code(false);
        window.set_side_open(true);
        show(window, state);
    }
}

fn file_name(item: &Item) -> String {
    let safe = |c: char| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' };
    let name: String = item.title.chars().map(safe).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let known = item.lang.len() <= 4 && item.lang.chars().all(char::is_alphanumeric) && !item.lang.is_empty();
    let ending = if item.kind == Kind::Source && known { &item.lang } else { item.kind.extension() };
    format!("{}.{ending}", if name.is_empty() { "artifact" } else { &name })
}

/// A page on the web instead of a source.
pub fn is_address(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// Bring something up in the panel, from the chat or from elsewhere.
pub fn open(window: &AppWindow, state: &mut State, lang: &str, source: &str, label: &str) {
    let (kind, known) = (Kind::of(lang), find(&state.side.items, source).is_some());
    state.side.shown = add(&mut state.side.items, kind, lang, source);
    if !known {
        let item = &mut state.side.items[state.side.shown.0];
        // A new version of something in the chat is already as lasting as that.
        item.kept |= item.versions.len() == 1;
        if !label.is_empty() {
            item.title = label.into();
        }
    }
    window.set_side_place(browse::MADE.into());
    window.set_side_code(false);
    window.set_side_count(state.side.items.len() as i32);
    window.set_side_open(true);
    show(window, state);
}

pub fn wire(window: &AppWindow, state: &Shared) {
    window.set_side_rows(state.borrow().side.rows.clone().into());
    window.set_side_lines(state.borrow().side.lines.clone().into());
    window.set_side_width(state.borrow().settings.side);
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_open_artifact(move |lang, source| {
        open(&weak.unwrap(), &mut shared.borrow_mut(), &lang, &source, "");
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_toggle(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let open = !window.get_side_open();
        window.set_side_open(open);
        if open {
            // The one tab that can have nothing in it.
            if state.side.items.is_empty() && window.get_side_place() == browse::MADE {
                window.set_side_place("files".into());
            }
            show(&window, &mut state);
            browse::show(&window, &mut state);
        } else {
            clear(&window, &mut state.side);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_turn(move |place| {
        let window = weak.unwrap();
        window.set_side_place(place);
        let mut state = shared.borrow_mut();
        browse::show(&window, &mut state);
        find::again(&window, &mut state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_pick(move |index, version| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let Some(item) = state.side.items.get(index as usize) else { return };
        let last = item.versions.len() - 1;
        // Below zero: the newest.
        let version = usize::try_from(version - 1).map_or(last, |version| version.min(last));
        state.side.shown = (index as usize, version);
        if window.get_side_source() {
            window.set_side_code(false);
        }
        show(&window, &mut state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_tab(move |code| {
        let window = weak.unwrap();
        window.set_side_code(code);
        show(&window, &mut shared.borrow_mut());
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_copy(move || {
        let source = shared.borrow().side.current().map(|(_, source)| source.to_string());
        if let Some(source) = source {
            weak.unwrap().invoke_copy(source.into());
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_save(move || {
        let Some((name, source)) =
            shared.borrow().side.current().map(|(item, source)| (file_name(item), source.clone()))
        else {
            return;
        };
        if let Some(target) = media::pick_target(&name) {
            let saved = std::fs::write(&target, source.as_bytes()).map_err(|error| error.to_string());
            weak.unwrap().set_notice(media::saved_note(&target, saved).into());
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_browse(move || {
        let source = shared.borrow().side.current().map(|(_, source)| source.clone());
        if let Some(Err(error)) = source.map(|source| match is_address(&source) {
            #[cfg(not(target_os = "android"))]
            true => open::that_detached(&*source).map_err(|error| error.to_string()),
            #[cfg(target_os = "android")]
            true => crate::android::open_url(&source),
            false => crate::app::open_artifact(&source),
        }) {
            weak.unwrap().set_notice(format!("Could not open the page: {error}").into());
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_fresh(move || {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        match state.side.program.as_ref().and_then(Program::take) {
            Some(News::Picture(picture)) => window.set_side_frame(slint::Image::from_rgb8(picture)),
            Some(News::Trouble(error)) => {
                state.side.program = None;
                window.set_side_live(false);
                window.set_side_trouble(true);
                window.set_side_note(error.into());
            }
            None => {}
        }
    });
    let shared = state.clone();
    let act = move |act: Act| {
        if let Some(program) = &mut shared.borrow_mut().side.program {
            program.act(&act);
        }
    };
    let (weak, tell) = (window.as_weak(), act.clone());
    window.on_side_fit(move || tell(Act::Resize(room(&weak.unwrap()))));
    let tell = act.clone();
    window.on_side_pointer(move |kind, x, y| {
        tell(match kind {
            0 => Act::Move(x, y),
            1 => Act::Press(x, y),
            2 => Act::Release(x, y),
            _ => Act::Leave,
        })
    });
    let tell = act.clone();
    window.on_side_wheel(move |x, y, by| tell(Act::Wheel(x, y, by)));
    window.on_side_typed(move |text, down| {
        act(if down { Act::KeyDown(text.into()) } else { Act::KeyUp(text.into()) })
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_again(move || show(&weak.unwrap(), &mut shared.borrow_mut()));
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_ask(move || {
        let (window, state) = (weak.unwrap(), shared.borrow());
        let Some((item, _)) = state.side.current() else { return };
        let ask = format!("\"{}\" does not run:\n{}\n\nPlease fix it.", item.title, window.get_side_note());
        let draft = window.get_draft();
        window.set_draft(if draft.is_empty() { ask.into() } else { format!("{draft}\n\n{ask}").into() });
        window.invoke_focus_composer();
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_side_resized(move || {
        let mut state = shared.borrow_mut();
        state.settings.side = weak.unwrap().get_side_width();
        let _ = state.settings.save();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Arc<Message> {
        let mut t = crate::transcript::Transcript::default();
        t.apply("message.start", &serde_json::json!({}));
        t.apply("message.complete", &serde_json::json!({ "text": text }));
        t.messages.last().unwrap().clone()
    }

    #[test]
    fn the_same_name_is_a_new_version() {
        let page = |title: &str, body: &str| format!("Ini:\n```html\n<title>{title}</title>{body}\n```\n");
        let items = collect(&[
            said(&page("Tea", "1")),
            said("```mermaid\nflowchart TD\nA-->B\n```\n\n```mermaid\nflowchart TD\nA-->C\n```"),
            said(&page("Tea", "2")),
            said(&page("Tea", "2")),
            said(&page("Kopi", "2")),
        ]);
        let seen: Vec<_> = items.iter().map(|i| (i.title.as_str(), i.versions.len())).collect();
        assert_eq!(seen, [("Tea", 2), ("Diagram", 1), ("Diagram 2", 1), ("Kopi", 1)]);
        assert_eq!(find(&items, "<title>Tea</title>2"), Some((0, 1)));
        assert_eq!(file_name(&items[0]), "Tea.html");
    }

    #[test]
    fn names_are_found_in_every_kind() {
        let name = |lang: &str, source: &str| title(Kind::of(lang), source);
        assert_eq!(name("mermaid", "---\ntitle: Alur\n---\nflowchart TD").as_deref(), Some("Alur"));
        assert_eq!(name("mermaid", "pie title RAM\n\"a\": 1").as_deref(), Some("RAM"));
        assert_eq!(name("md", "x\n# Rencana\n").as_deref(), Some("Rencana"));
        assert_eq!(
            name("slint", "// title: Tea Timer\nexport component A { }").as_deref(),
            Some("Tea Timer")
        );
        assert_eq!(name("svg", "<svg><title> </title></svg>"), None);
        let odd = Item {
            kind: Kind::Diagram,
            title: "a/b: \"c\"?".into(),
            named: true,
            lang: String::new(),
            kept: false,
            versions: vec![],
        };
        assert_eq!(file_name(&odd), "a b c.mmd");
    }

    #[test]
    fn a_diagram_is_drawn_in_the_colours_of_the_theme() {
        let order = |source: &str| Order {
            source: source.into(),
            ink: "#f4effc".into(),
            muted: "#b3a6c9".into(),
            line: "#b3a6c9".into(),
            accent: "#c79bff".into(),
            card: "#1f1830".into(),
        };
        let svg = lay_out(&order("flowchart TD\nA[Satu] --> B[Dua]")).unwrap();
        assert!(svg.contains("Satu") && svg.contains("#c79bff") && !svg.contains("foreignObject"));
        assert!(lay_out(&order("ini bukan diagram")).is_err());
    }
}
