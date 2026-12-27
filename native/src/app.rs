//! Glue between the Slint window and the client actor.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tokio::sync::mpsc;

use crate::{
    agents,
    client::{self, Command, Phase, Profile, Prompt, PromptKind, Session, View},
    composer::{self, Composer},
    connection, context,
    gateway::Credentials,
    inspector, media, platform,
    rows::{CHAT_LINK, Rows, Source, spent, sync},
    select::Selection,
    settings::{self, Settings},
    transcript::{self, tool_family},
    ui::{AppWindow, Choice, RowItem, SessionItem, Theme},
};

pub type Shared = Rc<RefCell<State>>;

pub struct State {
    pub settings: Settings,
    pub composer: Composer,
    pub connection: connection::Progress,
    pub preview: Option<media::Preview>,
    pub player: Option<crate::player::Player>,
    pub inspector: inspector::Inspector,
    tasks: Rc<VecModel<RowItem>>,
    turn_started: Option<Instant>,
    notice_timer: slint::Timer,
    pub rows: Rows,
    selection: Option<Selection>,
    sessions: Rc<VecModel<SessionItem>>,
    pub view: View,
    prompt: Option<Arc<Prompt>>,
    answers: Vec<String>,
    selected: BTreeSet<usize>,
    /// Kept only until the gateway accepts them.
    unsaved: Option<Credentials>,
    commands: Option<mpsc::UnboundedSender<Command>>,
}

pub fn run() -> Result<(), String> {
    let settings = Settings::load();
    let software = settings.software_renderer && !std::env::args().any(|a| a == "--gpu");
    let start =
        |renderer: &str| platform::start(renderer).and_then(|_| AppWindow::new().map_err(|e| e.to_string()));
    let renderer = if software { "software" } else { "femtovg" };
    let window = start(renderer).map_err(|e| format!("Could not open the window ({renderer}): {e}"))?;
    window.set_renderer(if software { "CPU" } else { "GPU (OpenGL)" }.into());

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (commands, receiver) = mpsc::unbounded_channel();

    let state = Rc::new(RefCell::new(State {
        settings,
        composer: Composer::default(),
        connection: Default::default(),
        preview: None,
        player: None,
        inspector: Default::default(),
        tasks: Default::default(),
        turn_started: None,
        notice_timer: slint::Timer::default(),
        rows: Rows::default(),
        selection: None,
        sessions: Rc::new(VecModel::default()),
        view: View::default(),
        prompt: None,
        answers: vec![],
        selected: BTreeSet::new(),
        unsaved: None,
        commands: Some(commands.clone()),
    }));
    prepare(&window, &state);
    let place = state.borrow().settings.window;
    crate::window::restore(&window, place);
    let selection = Selection::new(&window, &state);
    state.borrow_mut().selection = Some(selection.clone());
    let keeper = crate::window::Keeper::new(&window, &state);
    watch_window(&window, selection.clone(), keeper);
    wire(&window, &state, &commands, &selection);

    // The state is UI-thread only; the hop below always lands on that thread.
    thread_local!(static UI: RefCell<Option<(slint::Weak<AppWindow>, Rc<RefCell<State>>)>> = const { RefCell::new(None) });
    UI.with(|ui| *ui.borrow_mut() = Some((window.as_weak(), state.clone())));
    runtime.spawn(client::run(receiver, |view| {
        let _ = slint::invoke_from_event_loop(move || {
            let target = UI.with(|ui| ui.borrow().clone());
            if let Some((window, state)) = target
                && let Some(window) = window.upgrade()
            {
                paint(&window, &state, view);
            }
        });
    }));

    // Compression reports no progress, only time.
    let (weak, shared) = (window.as_weak(), state.clone());
    let clock = slint::Timer::default();
    clock.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_compress_running() {
            window.set_compress_text(composer::compress_text(&shared.borrow().view).into());
        }
        // Running times go on while nothing else changes.
        if window.get_streaming() {
            let mut state = shared.borrow_mut();
            window.set_status(status_line(&state.view, state.turn_started).into());
            state.rows.refresh();
        } else if window.get_agents_working() > 0 {
            shared.borrow_mut().rows.refresh();
        }
        if window.get_tasks_working() {
            paint_tasks(&window, &shared.borrow());
        }
        if window.get_agents_open() {
            let mut state = shared.borrow_mut();
            if let Some(tx) = state.commands.clone() {
                inspector::paint(&window, &mut state, &tx);
            }
        }
    });

    let _ = commands.send(Command::ShowThoughts(state.borrow().settings.thoughts));
    if let Some(creds) = settings::load_credentials() {
        window.set_url(creds.url.as_str().into());
        window.set_username(creds.username.as_str().into());
        let profile = state.borrow().settings.profile.clone();
        let _ = commands.send(Command::Connect { creds, profile });
    }
    let result = window.run().map_err(|e| e.to_string());
    state.borrow_mut().player = None;
    state.borrow_mut().commands = None;
    drop(commands);
    runtime.shutdown_timeout(Duration::from_millis(300));
    result
}

/// Raw window events: which way the wheel turned, and dropped files.
fn watch_window(window: &AppWindow, selection: Selection, keeper: crate::window::Keeper) {
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
            keyboard::Key,
        },
    };
    let weak = window.as_weak();
    let mut control = false;
    let mut pointer = slint::LogicalPosition::default();
    window.window().on_winit_window_event(move |handle, event| {
        match event {
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => keeper.changed(),
            WindowEvent::CloseRequested => keeper.save(),
            _ => {}
        }
        if let WindowEvent::CursorMoved { position, .. } = event {
            let at = position.to_logical::<f32>(f64::from(handle.scale_factor()));
            pointer = slint::LogicalPosition::new(at.x, at.y);
            selection.moved(pointer);
        }
        if let Some(window) = weak.upgrade() {
            match event {
                WindowEvent::ModifiersChanged(keys) => control = keys.state().control_key(),
                WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                    ElementState::Pressed => selection.press(pointer),
                    ElementState::Released => selection.release(),
                },
                WindowEvent::CursorMoved { position, .. } if window.get_context_items().row_count() == 0 => {
                    let at = position.to_logical::<f32>(f64::from(handle.scale_factor()));
                    window.set_context_x(at.x);
                    window.set_context_y(at.y);
                }
                WindowEvent::MouseInput {
                    state: ElementState::Pressed, button: MouseButton::Right, ..
                } if window.get_context_items().row_count() == 0 => {
                    window.invoke_ask(false);
                }
                WindowEvent::KeyboardInput { event: key, .. }
                    if control && key.state.is_pressed() && !key.repeat =>
                {
                    let Key::Character(letter) = &key.logical_key else { return EventResult::Propagate };
                    if letter.eq_ignore_ascii_case("l") {
                        window.invoke_ask(true);
                    } else if letter.eq_ignore_ascii_case("c")
                        && let Some((_, text)) = selection.text()
                    {
                        window.invoke_copy(text.into());
                        return EventResult::PreventDefault;
                    }
                }
                _ => {}
            }
        }
        // A press may start dragging the scroll bar, which has its own direction.
        if let (WindowEvent::MouseInput { .. }, Some(window)) = (event, weak.upgrade()) {
            window.set_wheel_down(false);
        }
        if let (WindowEvent::MouseWheel { delta, .. }, Some(window)) = (event, weak.upgrade()) {
            let y = match delta {
                MouseScrollDelta::LineDelta(_, y) => f64::from(*y),
                MouseScrollDelta::PixelDelta(position) => position.y,
            };
            if y != 0.0 {
                window.set_wheel_down(y < 0.0);
            }
        }
        if let Some(window) = weak.upgrade() {
            match event {
                WindowEvent::HoveredFile(_) => window.set_drop_active(true),
                WindowEvent::HoveredFileCancelled => window.set_drop_active(false),
                WindowEvent::DroppedFile(path) => {
                    window.set_drop_active(false);
                    composer::add_paths(&window, vec![path.clone()]);
                }
                _ => {}
            }
        }
        EventResult::Propagate
    });
}

fn prepare(window: &AppWindow, state: &Rc<RefCell<State>>) {
    let state = state.borrow();
    let theme = window.global::<Theme>();
    theme.set_dark(state.settings.dark);
    crate::code::set_dark(state.settings.dark);
    theme.set_glass(state.settings.glass);
    #[cfg(not(windows))]
    theme.set_mono("monospace".into());
    window.invoke_apply_scheme();
    window.set_software_renderer(state.settings.software_renderer);
    window.set_show_thoughts(state.settings.thoughts);
    window.set_show_links(state.settings.links);
    window.set_version(env!("CARGO_PKG_VERSION").into());
    window.set_rows(ModelRc::from(state.rows.model.clone()));
    window.set_sessions(ModelRc::from(state.sessions.clone()));
    if !state.settings.background.is_empty() {
        load_background(window, PathBuf::from(&state.settings.background));
    }
}

/// Decode off the UI thread and keep only as many pixels as a window needs:
/// a 4K wallpaper would otherwise hold 33 MB on its own.
fn load_background(window: &AppWindow, path: PathBuf) {
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let decoded = decode_background(&path);
        let _ = weak.upgrade_in_event_loop(move |window| match decoded {
            Ok(pixels) => {
                window.set_background_image(slint::Image::from_rgb8(pixels));
                window.global::<Theme>().set_has_background(true);
            }
            Err(error) => window.set_notice(format!("Could not open that background: {error}").into()),
        });
    });
}

fn decode_background(path: &Path) -> Result<slint::SharedPixelBuffer<slint::Rgb8Pixel>, String> {
    let image = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let image = if image.width() > 1920 || image.height() > 1200 {
        image.resize(1920, 1200, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let image = image.into_rgb8();
    Ok(slint::SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height()))
}

fn wire(
    window: &AppWindow,
    state: &Rc<RefCell<State>>,
    commands: &mpsc::UnboundedSender<Command>,
    selection: &Selection,
) {
    let simple = |command: fn() -> Command| {
        let commands = commands.clone();
        move || {
            let _ = commands.send(command());
        }
    };
    window.on_new_chat(simple(|| Command::NewChat));
    window.on_stop(simple(|| Command::Stop));
    window.on_test_approval(simple(|| Command::TestApproval));
    window.on_load_earlier(simple(|| Command::LoadEarlier));

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_connect(move || {
        let window = weak.unwrap();
        let creds = Credentials {
            url: window.get_url().trim().to_string(),
            token: window.get_token().to_string(),
            username: window.get_username().to_string(),
            password: window.get_password().to_string(),
        };
        let mut state = shared.borrow_mut();
        state.unsaved = window.get_remember().then(|| creds.clone());
        if !window.get_remember() {
            settings::clear_credentials();
        }
        let _ = tx.send(Command::Connect { creds, profile: state.settings.profile.clone() });
    });

    let tx = commands.clone();
    window.on_disconnect(move || {
        settings::clear_credentials();
        let _ = tx.send(Command::Disconnect);
    });

    let weak = window.as_weak();
    window.on_clear_notice({
        let tx = commands.clone();
        move || {
            weak.unwrap().set_notice("".into());
            let _ = tx.send(Command::ClearNotice);
        }
    });

    let (shared, tx) = (state.clone(), commands.clone());
    window.on_select_profile(move |index| {
        let mut state = shared.borrow_mut();
        let Some(profile) = state.view.profiles.get(index as usize).map(|p| p.name.clone()) else { return };
        state.settings.profile = profile.clone();
        let _ = state.settings.save();
        let _ = tx.send(Command::SelectProfile(profile));
    });

    let tx = commands.clone();
    window.on_open_session(move |id| {
        let _ = tx.send(Command::Open(id.into()));
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_search_changed(move || paint_sessions(&weak.unwrap(), &shared.borrow()));

    let (shared, selecting) = (state.clone(), selection.clone());
    window.on_toggle_row(move |key, open| {
        // Rows move, and the selection counts them.
        selecting.clear();
        shared.borrow_mut().rows.toggle(&key, open) as i32
    });

    composer::wire(window, state, commands);
    media::wire(window, state, commands);
    connection::wire(window, state, commands);
    context::wire(window, state, commands, selection);
    inspector::wire(window, state, commands);
    window.set_tasks(ModelRc::from(state.borrow().tasks.clone()));

    let weak = window.as_weak();
    window.on_copy(move |text| {
        let copied = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string()));
        if let Err(error) = copied {
            weak.unwrap().set_notice(format!("Could not copy: {error}").into());
        }
    });

    let (tx, selecting) = (commands.clone(), selection.clone());
    window.on_open_link(move |link| {
        if selecting.is_dragging() {
            return;
        }
        if let Some((profile, id)) = link.strip_prefix(CHAT_LINK).and_then(|l| l.split_once('/')) {
            // Does nothing when that profile is already the open one.
            let _ = tx.send(Command::SelectProfile(profile.into()));
            let _ = tx.send(Command::Open(id.into()));
            return;
        }
        // Replies are untrusted: a link may open a page, never a program.
        if ["https://", "http://", "mailto:"].iter().any(|s| link.starts_with(s)) {
            let _ = open::that_detached(link.as_str());
        }
    });

    let weak = window.as_weak();
    window.on_open_artifact(move |_, source| {
        if let Err(error) = open_artifact(&source) {
            weak.unwrap().set_notice(format!("Could not open the artifact: {error}").into());
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_prompt_choose(move |index| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let Some(prompt) = state.prompt.clone() else { return };
        let index = index as usize;
        if prompt.kind == PromptKind::Approval {
            if let Some(choice) = prompt.choices.get(index) {
                let reason = window.get_prompt_text().to_string();
                state.answers = vec![choice.clone()];
                answer(&window, &mut state, &tx, reason);
            }
            return;
        }
        let Some(question) = prompt.questions.get(state.answers.len()) else { return };
        if question.multi {
            if !state.selected.remove(&index) {
                state.selected.insert(index);
            }
            paint_prompt(&window, &state);
        } else if let Some(choice) = question.choices.get(index) {
            answer(&window, &mut state, &tx, choice.clone());
        }
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_prompt_deny(move || {
        let prompt = shared.borrow().prompt.clone();
        if let Some(index) = prompt.and_then(|p| p.choices.iter().position(|c| c == "deny")) {
            weak.unwrap().invoke_prompt_choose(index as i32);
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_prompt_submit(move |text| {
        let mut state = shared.borrow_mut();
        // The gateway reads several picks as 1-based positions.
        let picks = state.selected.iter().map(|i| (i + 1).to_string()).collect::<Vec<_>>().join(", ");
        let text = if text.trim().is_empty() { picks } else { text.trim().to_string() };
        if !text.is_empty() {
            answer(&weak.unwrap(), &mut state, &tx, text);
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_prompt_secret_submit(move |send| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let Some(prompt) = state.prompt.take() else { return };
        let secret = window.get_prompt_secret_text().to_string();
        let answers = match (send, prompt.kind) {
            (false, _) => vec![],
            (true, PromptKind::Login) => vec![window.get_prompt_text().into(), secret],
            (true, _) => vec![secret],
        };
        let _ = tx.send(Command::Answer(prompt, answers));
        window.set_prompt_text("".into());
        window.set_prompt_secret_text("".into());
        paint_prompt(&window, &state);
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_pick_background(move || {
        let picked = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp"]).pick_file();
        if let Some(path) = picked {
            let mut state = shared.borrow_mut();
            state.settings.background = path.to_string_lossy().into_owned();
            let _ = state.settings.save();
            load_background(&weak.unwrap(), path);
        }
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_clear_background(move || {
        let window = weak.unwrap();
        window.global::<Theme>().set_has_background(false);
        window.set_background_image(slint::Image::default());
        let mut state = shared.borrow_mut();
        state.settings.background.clear();
        let _ = state.settings.save();
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_settings_changed(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let dark = window.global::<Theme>().get_dark();
        if state.settings.dark != dark {
            state.settings.dark = dark;
            state.rows.recolor(dark);
        }
        state.settings.glass = window.global::<Theme>().get_glass();
        state.settings.software_renderer = window.get_software_renderer();
        if state.settings.thoughts != window.get_show_thoughts() {
            state.settings.thoughts = window.get_show_thoughts();
            let _ = tx.send(Command::ShowThoughts(state.settings.thoughts));
        }
        state.settings.links = window.get_show_links();
        let (thoughts, links) = (state.settings.thoughts, state.settings.links);
        state.rows.show(thoughts, links);
        if let Err(error) = state.settings.save() {
            window.set_notice(format!("Could not save settings: {error}").into());
        }
    });
}

fn answer(window: &AppWindow, state: &mut State, tx: &mpsc::UnboundedSender<Command>, text: String) {
    let Some(prompt) = state.prompt.clone() else { return };
    state.answers.push(text);
    state.selected.clear();
    window.set_prompt_text("".into());
    if prompt.kind == PromptKind::Approval || state.answers.len() >= prompt.questions.len() {
        let _ = tx.send(Command::Answer(prompt, std::mem::take(&mut state.answers)));
        state.prompt = None;
    }
    paint_prompt(window, state);
}

/// Artifacts run in the default browser, outside this process.
fn open_artifact(source: &str) -> Result<(), String> {
    let folder = std::env::temp_dir().join("icyteru-native");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let svg = source.trim_start().starts_with("<svg") || source.trim_start().starts_with("<?xml");
    let id = uuid::Uuid::new_v4().simple();
    let path = folder.join(format!("artifact-{id}.{}", if svg { "svg" } else { "html" }));
    let page = if svg || source.to_lowercase().contains("<html") {
        source.to_string()
    } else {
        // The app theme variables that inline previews are written against.
        format!(
            "<!doctype html><meta charset=\"utf-8\"><style>:root{{color-scheme:dark;--background:#14101f;--foreground:#f4effc;--muted-foreground:#b3a6c9;--accent:#c79bff;--border:#ffffff1f;--card:#1f1830}}body{{margin:24px;background:var(--background);color:var(--foreground);font-family:system-ui}}</style>{source}"
        )
    };
    std::fs::write(&path, page).map_err(|e| e.to_string())?;
    open::that_detached(&path).map_err(|e| e.to_string())
}

fn set_strings(model: &ModelRc<SharedString>, next: &[Profile]) -> Option<ModelRc<SharedString>> {
    let same = model.row_count() == next.len() && model.iter().zip(next).all(|(a, b)| a == b.label.as_str());
    (!same).then(|| {
        let labels: Vec<SharedString> = next.iter().map(|p| p.label.as_str().into()).collect();
        Rc::new(VecModel::from(labels)).into()
    })
}

fn paint(window: &AppWindow, shared: &Rc<RefCell<State>>, view: View) {
    let mut state = shared.borrow_mut();
    if view.phase == Phase::Ready
        && let Some(creds) = state.unsaved.take()
    {
        window.set_password("".into());
        window.set_token("".into());
        if let Err(error) = settings::save_credentials(&creds) {
            window.set_notice(error.into());
        }
    }
    let previous = std::mem::replace(&mut state.view, view);
    let view = &state.view;

    window.set_signed_in(matches!(view.phase, Phase::Ready | Phase::Reconnecting));
    window.set_busy(view.phase == Phase::Connecting);
    window.set_online(view.phase == Phase::Ready);
    if view.notice != previous.notice {
        window.set_notice(view.notice.as_str().into());
        // Connection trouble stays visible; anything else is a passing remark.
        if !view.notice.is_empty() && view.phase == Phase::Ready {
            let weak = window.as_weak();
            state.notice_timer.start(slint::TimerMode::SingleShot, Duration::from_secs(8), move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_clear_notice();
                }
            });
        }
    }
    window.set_chat_title(view.title.as_str().into());
    window.set_model(view.model.rsplit('/').next().unwrap_or("").into());
    window.set_streaming(view.streaming);
    window.set_loading(view.loading);
    let started = match (view.streaming, previous.streaming && view.active == previous.active) {
        (true, true) => state.turn_started,
        (true, false) => Some(Instant::now()),
        _ => None,
    };
    window.set_status(status_line(view, started).into());
    if view.version != previous.version {
        window.set_version(format!("{}, Hermes {}", env!("CARGO_PKG_VERSION"), view.version).into());
    }
    if let Some(profiles) = set_strings(&window.get_profiles(), &view.profiles) {
        window.set_profiles(profiles);
    }
    if let Some(index) = view.profiles.iter().position(|p| p.name == view.profile) {
        window.set_profile_index(index as i32);
    }
    if !Arc::ptr_eq(&view.sessions, &previous.sessions) || view.active != previous.active {
        paint_sessions(window, &state);
    }

    state.turn_started = started;
    composer::paint(window, &mut state, &previous);
    let (messages, has_more, epoch) = (state.view.messages.clone(), state.view.has_more, state.view.epoch);
    let sessions = state.view.sessions.clone();
    let source = Source {
        messages,
        has_more,
        sessions,
        streaming: state.view.streaming,
        thoughts: state.settings.thoughts,
        links: state.settings.links,
        steers: state.view.steers.clone(),
        live: state.view.agents.clone(),
        children: state.view.children.clone(),
    };
    let added = state.rows.update(source);
    if epoch != previous.epoch {
        inspector::close(window, &mut state);
    }
    if let Some(tx) = state.commands.clone() {
        inspector::paint(window, &mut state, &tx);
    }
    paint_tasks(window, &state);
    let opened = epoch != previous.epoch || (previous.messages.is_empty() && !state.view.messages.is_empty());
    if state.view.connection != previous.connection {
        let card = state.view.connection.clone();
        connection::paint(window, &mut state.connection, card.as_deref());
    }
    if state.view.prompt != state.prompt && state.view.prompt != previous.prompt {
        window.set_prompt_text("".into());
        state.prompt = state.view.prompt.clone();
        state.answers.clear();
        state.selected.clear();
        paint_prompt(window, &state);
    }
    let selection = state.selection.clone().filter(|_| opened || added > 0);
    drop(state);
    if let Some(selection) = selection {
        // Its row numbers no longer fit.
        selection.clear();
    }
    if opened {
        window.invoke_jump_to_end();
    } else if added > 0 {
        window.invoke_show_row(added as i32);
    } else {
        window.invoke_rows_changed();
    }
}

/// Background commands: those at work, and those this turn started.
fn paint_tasks(window: &AppWindow, state: &State) {
    let since = state.turn_started.map(|at| transcript::now() - at.elapsed().as_secs_f64() - 5.0);
    let recent = |task: &&agents::Task| {
        task.state == agents::RUNNING || since.is_some_and(|since| task.started >= since)
    };
    let shown: Vec<&agents::Task> = state.view.tasks.iter().filter(recent).collect();
    let running = shown.iter().filter(|task| task.state == agents::RUNNING).count();
    let label = match (running, shown.len()) {
        (0, _) => "finished".into(),
        (1, 1) => "running".into(),
        (running, all) => format!("{running} of {all} running"),
    };
    window.set_tasks_label(label.into());
    window.set_tasks_working(running > 0);
    let next = shown.into_iter().map(|task| RowItem {
        id: task.id.as_str().into(),
        label: task.command.split_whitespace().collect::<Vec<_>>().join(" ").into(),
        note: task.note.as_str().into(),
        detail: task.detail.as_str().into(),
        output: task.output.as_str().into(),
        time: match (task.state, task.exit) {
            (agents::FAILED, Some(code)) => format!("exit {code}").into(),
            (agents::FAILED, None) => "failed".into(),
            _ => spent(task.state, task.started, task.ended - task.started),
        },
        state: task.state,
        ..RowItem::default()
    });
    sync(&state.tasks, next.collect());
}

/// What Hermes is doing, and for how long.
fn status_line(view: &View, started: Option<Instant>) -> String {
    let last = view.messages.last().filter(|m| m.pending);
    let running = last.and_then(|m| m.tools.iter().rev().find(|t| t.running));
    let doing = match (view.status.as_str(), running, last) {
        (status, _, _) if !status.is_empty() => status,
        (_, Some(tool), _) if tool_family(&tool.name) == "edit" => "Writing file",
        (_, Some(_), _) => "Working",
        (_, _, Some(message)) if !message.text.is_empty() => "Typing",
        _ => "Thinking",
    };
    let seconds = started.map(|at| at.elapsed().as_secs()).unwrap_or(0);
    format!("{doing}… {seconds}s")
}

fn session_item(session: &Session, active: &str) -> SessionItem {
    let model = session.model.rsplit('/').next().unwrap_or("");
    let detail =
        [session.source.as_str(), model].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    SessionItem {
        id: session.id.as_str().into(),
        title: session.title.as_str().into(),
        detail: detail.into(),
        active: session.id == active,
        running: session.running,
        pinned: session.pinned,
    }
}

fn paint_sessions(window: &AppWindow, state: &State) {
    let needle = window.get_search().trim().to_lowercase();
    let next: Vec<SessionItem> = state
        .view
        .sessions
        .iter()
        .filter(|s| needle.is_empty() || s.title.to_lowercase().contains(&needle))
        .map(|s| session_item(s, &state.view.active))
        .collect();
    if state.sessions.row_count() == next.len() {
        for (index, item) in next.into_iter().enumerate() {
            if state.sessions.row_data(index).as_ref() != Some(&item) {
                state.sessions.set_row_data(index, item);
            }
        }
    } else {
        state.sessions.set_vec(next);
    }
}

fn paint_prompt(window: &AppWindow, state: &State) {
    let Some(prompt) = &state.prompt else {
        window.set_prompt_visible(false);
        return;
    };
    let (title, choices, multi) = if prompt.kind == PromptKind::Approval {
        let labels = prompt.choices.iter().map(|c| match c.as_str() {
            "once" => "Approve once".to_string(),
            "session" => "Approve for this session".to_string(),
            "always" => "Always allow".to_string(),
            "deny" => "Deny".to_string(),
            other => other.to_string(),
        });
        (prompt.title.clone(), labels.collect(), false)
    } else if prompt.kind != PromptKind::Clarify {
        (prompt.title.clone(), vec![], false)
    } else {
        let Some(question) = prompt.questions.get(state.answers.len()) else { return };
        let source = if prompt.is_remote() { format!("{}: ", prompt.title) } else { String::new() };
        (format!("{source}{}", question.text), question.choices.clone(), question.multi)
    };
    let choices: Vec<Choice> = choices
        .into_iter()
        .enumerate()
        .map(|(index, label)| Choice { label: label.into(), selected: state.selected.contains(&index) })
        .collect();
    window.set_prompt_approval(prompt.kind == PromptKind::Approval);
    window.set_prompt_remote(prompt.is_remote());
    window.set_prompt_reason(prompt.takes_reason());
    window.set_prompt_title(title.into());
    window.set_prompt_body(prompt.body.as_str().into());
    window.set_prompt_multi(multi);
    window.set_prompt_choices(Rc::new(VecModel::from(choices)).into());
    window.set_prompt_secret(matches!(prompt.kind, PromptKind::Secret | PromptKind::Login));
    window.set_prompt_login(prompt.kind == PromptKind::Login);
    window.set_prompt_visible(true);
}
