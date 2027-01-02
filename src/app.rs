//! Glue between the Slint window and the client actor.

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tokio::sync::mpsc;

use crate::{
    agents, alerts, artifact, browse,
    client::{self, Command, Phase, Prompt, PromptKind, View},
    comment,
    composer::{self, Composer},
    connection, context, diary, find,
    gateway::Credentials,
    groups, hands, identity, inbox, insights, inspector,
    instance::{self, Request},
    media, newagent, pet, platform, registry, report,
    rows::{self, CHAT_LINK, Look, Rows, Source, spent, sync},
    select::Selection,
    sessions,
    settings::{self, Settings},
    theme, toast,
    transcript::{self, tool_family},
    tray, tune,
    ui::{AppWindow, Choice, Drag, RowItem, SessionItem, Theme, Touch},
    update, usage, wiki,
};

pub type Shared = Rc<RefCell<State>>;

pub struct State {
    pub settings: Settings,
    pub composer: Composer,
    pub group: groups::Writing,
    pub identity: identity::Editor,
    pub pet: pet::Keeper,
    pub side: artifact::Side,
    pub browser: browse::Browser,
    pub tuner: tune::Tuner,
    /// The same as in the settings, to hand on cheaply.
    pub reactions: Rc<HashMap<String, String>>,
    pub finder: find::Finder,
    pub diary: diary::Diary,
    /// Selected inside one text of the panel, as last asked.
    pub marked: Option<String>,
    /// The comment that is being written.
    pub comment: comment::Comment,
    pub boxes: comment::Boxes,
    pub connection: connection::Progress,
    pub preview: Option<media::Preview>,
    pub player: Option<crate::player::Player>,
    pub inspector: inspector::Inspector,
    pub alerts: alerts::Alerts,
    pub backdrop: theme::Backdrop,
    /// When the app was started; tells its alerts from earlier ones.
    pub started: f64,
    tasks: Rc<VecModel<RowItem>>,
    turn_started: Option<Instant>,
    notice_timer: slint::Timer,
    pub rows: Rows,
    pub split_rows: Rows,
    split_epoch: u64,
    selection: Option<Selection>,
    pub sessions: Rc<VecModel<SessionItem>>,
    pub open_tabs: Vec<String>,
    pub view: View,
    prompt: Option<Arc<Prompt>>,
    prompts: Vec<Arc<Prompt>>,
    prompt_index: usize,
    answers: Vec<String>,
    selected: BTreeSet<usize>,
    /// Kept only until the gateway accepts them.
    unsaved: Option<Credentials>,
    pub commands: Option<mpsc::UnboundedSender<Command>>,
    /// Number of the last news that was announced.
    pub news_seen: u64,
    /// The skill whose text was asked for last.
    pub skill_asked: String,
}

impl State {
    /// Whether the open chat shows what the model thinks.
    pub fn thoughts(&self) -> bool {
        self.settings.thoughts_of.get(&self.view.key()).copied().unwrap_or(self.settings.thoughts)
    }

    fn look(&self) -> Look {
        Look { bubbles: self.settings.bubbles, plain: self.settings.plain }
    }
}

/// Draw the chat again after a setting of it changed.
pub fn repaint(state: &mut State) {
    let (thoughts, links, look) = (state.thoughts(), state.settings.links, state.look());
    let reviews = if state.settings.reviews { state.view.reviews.clone() } else { vec![] };
    state.rows.keep(state.reactions.clone(), reviews);
    state.rows.show(thoughts, links, look);
}

#[cfg(target_os = "android")]
pub fn run_android() -> Result<(), String> {
    run()
}

pub fn run() -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let request = Request::from_args(std::env::args().skip(1));
    let Some(listener) = runtime.block_on(async { instance::claim(&request) }) else {
        return Ok(());
    };
    let (settings, trouble) = Settings::load();
    let software = settings.software_renderer && !std::env::args().any(|a| a == "--gpu");
    let start =
        |renderer: &str| platform::start(renderer).and_then(|_| AppWindow::new().map_err(|e| e.to_string()));
    let renderer = if software { "software" } else { "femtovg" };
    let window = start(renderer).map_err(|e| format!("Could not open the window ({renderer}): {e}"))?;
    crate::fonts::complete();
    let crashed = report::start(if software { "CPU" } else { "GPU" });
    if let Some(trouble) = trouble {
        report::note("settings", &trouble);
        window.set_notice(trouble.into());
    }
    window.set_renderer(if software { "CPU" } else { "GPU (OpenGL)" }.into());
    // To try the layout for fingers without a phone.
    let touch = cfg!(target_os = "android")
        || (cfg!(debug_assertions) && std::env::var_os("ICYTERU_TOUCH").is_some());
    window.set_on_android(touch);
    let weak = window.as_weak();
    window.global::<Touch>().on_commit(move || platform::commit_composition(weak.unwrap().window()));

    let (commands, receiver) = mpsc::unbounded_channel();
    #[cfg(target_os = "android")]
    crate::android::bind_window(window.as_weak(), commands.clone());

    let reactions = Rc::new(settings.reactions.clone());
    let state = Rc::new(RefCell::new(State {
        settings,
        composer: Composer::default(),
        group: groups::Writing::default(),
        identity: identity::Editor::default(),
        pet: pet::Keeper::default(),
        side: artifact::Side::default(),
        browser: browse::Browser::default(),
        tuner: tune::Tuner::default(),
        reactions,
        finder: find::Finder::default(),
        diary: diary::Diary::default(),
        marked: None,
        comment: comment::Comment::default(),
        boxes: comment::Boxes::default(),
        connection: Default::default(),
        preview: None,
        player: None,
        inspector: Default::default(),
        alerts: Default::default(),
        backdrop: Default::default(),
        started: transcript::now(),
        tasks: Default::default(),
        turn_started: None,
        notice_timer: slint::Timer::default(),
        rows: Rows::default(),
        split_rows: Rows::default(),
        split_epoch: 0,
        selection: None,
        sessions: Rc::new(VecModel::default()),
        open_tabs: vec![],
        view: View::default(),
        prompt: None,
        prompts: vec![],
        prompt_index: 0,
        answers: vec![],
        selected: BTreeSet::new(),
        unsaved: None,
        commands: Some(commands.clone()),
        news_seen: 0,
        skill_asked: String::new(),
    }));
    prepare(&window, &state);
    let place = state.borrow().settings.window;
    crate::window::restore(&window, place);
    let selection = Selection::new(&window, &state);
    state.borrow_mut().selection = Some(selection.clone());
    let keeper = crate::window::Keeper::new(&window, &state);
    watch_window(&window, &state, selection.clone(), keeper);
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

    let _ = commands.send(Command::KnowThreads(state.borrow().settings.threads.clone()));
    registry::introduce();
    report::wire(&window, &state, crashed);
    report::break_on_request();
    update::wire(&window, runtime.handle());
    let tray = tray::wire(&window, &state)?;
    if let Some(listener) = listener {
        runtime.spawn(instance::listen(listener, |request| {
            let _ = slint::invoke_from_event_loop(move || {
                let target = UI.with(|ui| ui.borrow().clone());
                if let Some((window, state)) = target
                    && let Some(window) = window.upgrade()
                {
                    tray::answer(&window, &state, request);
                }
            });
        }));
    }

    // Compression reports no progress, only time.
    let (weak, shared) = (window.as_weak(), state.clone());
    let clock = slint::Timer::default();
    clock.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        report::beat();
        let Some(window) = weak.upgrade() else { return };
        if window.get_compress_running() {
            window.set_compress_text(composer::compress_text(&shared.borrow().view).into());
        }
        alerts::tick(&mut shared.borrow_mut());
        // Running times go on while nothing else changes.
        if window.get_streaming() {
            let mut state = shared.borrow_mut();
            window.set_status(status_line(&state.view, state.turn_started).into());
            window.set_usage_pace(state.view.usage.pace_label().into());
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

    if let Some(creds) = settings::load_credentials() {
        window.set_url(creds.url.as_str().into());
        window.set_username(creds.username.as_str().into());
        let profile = state.borrow().settings.profile.clone();
        window.set_waiting(true);
        let _ = commands.send(Command::Connect { creds, profile, saved: true });
    }
    let _ = commands.send(Command::ShowThoughts(state.borrow().settings.thoughts));
    let hidden = request.hidden;
    if !hidden {
        window.show().map_err(|e| e.to_string())?;
        tray::answer(&window, &state, request);
    }
    let result = slint::run_event_loop_until_quit().map_err(|e| e.to_string());
    let _ = window.hide();
    hands::stop();
    drop(tray);
    state.borrow_mut().player = None;
    state.borrow_mut().commands = None;
    drop(commands);
    runtime.shutdown_timeout(Duration::from_millis(300));
    result
}

/// Raw window events: which way the wheel turned, and dropped files.
#[cfg(target_os = "android")]
fn watch_window(_window: &AppWindow, _state: &Shared, _selection: Selection, _keeper: crate::window::Keeper) {
}

#[cfg(not(target_os = "android"))]
fn watch_window(window: &AppWindow, state: &Shared, selection: Selection, keeper: crate::window::Keeper) {
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
            keyboard::Key,
        },
    };
    let weak = window.as_weak();
    let (mut control, mut shift, mut command) = (false, false, false);
    let mut pointer = slint::LogicalPosition::default();
    let shared = state.clone();
    let mut fresh = true;
    window.window().on_winit_window_event(move |handle, event| {
        // The title bar and the scale can only be set once the window exists, and
        // the system may change both later.
        if std::mem::take(&mut fresh)
            || matches!(event, WindowEvent::ScaleFactorChanged { .. } | WindowEvent::ThemeChanged(_))
        {
            let (weak, shared) = (weak.clone(), shared.clone());
            slint::Timer::single_shot(Duration::ZERO, move || {
                let Some(window) = weak.upgrade() else { return };
                let mut state = shared.borrow_mut();
                theme::zoom(&window, &state);
                theme::paint(&window, &mut state);
            });
        }
        match event {
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => keeper.changed(),
            WindowEvent::CloseRequested => keeper.save(),
            _ => {}
        }
        // Only a held button counts as a finger, for trying the phone layout with a mouse.
        if let WindowEvent::MouseInput { state, button: MouseButton::Left, .. } = event
            && let Some(window) = weak.upgrade()
        {
            window.global::<Touch>().set_held(*state == ElementState::Pressed);
        }
        if let WindowEvent::CursorMoved { position, .. } = event {
            let at = position.to_logical::<f32>(f64::from(handle.scale_factor()));
            pointer = slint::LogicalPosition::new(at.x, at.y);
            selection.moved(pointer);
        }
        if let (WindowEvent::KeyboardInput { event: key, .. }, Some(window)) = (event, weak.upgrade())
            && key.state.is_pressed()
            && !command
        {
            crate::sound::typed(&window, key, shift);
        }
        if let Some(window) = weak.upgrade() {
            match event {
                WindowEvent::ModifiersChanged(keys) => {
                    let keys = keys.state();
                    control = keys.control_key();
                    shift = keys.shift_key();
                    command = control || keys.alt_key() || keys.super_key();
                }
                WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                    // Pages have texts of their own, over the chat.
                    ElementState::Pressed if !window.get_page().is_empty() || window.get_pet_hovered() => {}
                    ElementState::Pressed if comment::holds(&window, pointer) => {}
                    ElementState::Pressed => {
                        window.set_mark_stage(0);
                        find::rest(&window, &shared.borrow());
                        // Between them is the edge that is dragged.
                        let end = window.get_chat_end();
                        if pointer.x < end || pointer.x > end + 10.0 {
                            selection.press(pointer);
                        }
                    }
                    ElementState::Released => {
                        selection.release();
                        if pointer.x > window.get_chat_end() && window.get_mark_stage() == 0 {
                            comment::offer(&window, &shared, &selection, pointer);
                        }
                        // A dragged chat whose row was scrolled away never hears of this.
                        let weak = weak.clone();
                        slint::Timer::single_shot(Duration::from_millis(50), move || {
                            let Some(window) = weak.upgrade() else { return };
                            if !window.global::<Drag>().get_id().is_empty() {
                                window.invoke_session_dropped(0);
                            }
                        });
                    }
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
                    } else if letter.eq_ignore_ascii_case("f") {
                        if find::open(&window, &shared, &selection) {
                            return EventResult::PreventDefault;
                        }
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
    let mut state = state.borrow_mut();
    let theme = window.global::<Theme>();
    theme.set_glass(state.settings.glass);
    theme.set_tint(state.settings.tint);
    theme.set_dim(state.settings.dim);
    window.set_blur(state.settings.blur);
    #[cfg(not(windows))]
    theme.set_mono("monospace".into());
    window.set_software_renderer(state.settings.software_renderer);
    window.set_show_thoughts(state.settings.thoughts);
    window.set_show_links(state.settings.links);
    window.set_show_reviews(state.settings.reviews);
    window.set_reply_bubbles(state.settings.bubbles);
    window.set_plain_replies(state.settings.plain);
    window.set_side_auto(state.settings.side_auto);
    window.set_version(update::VERSION.unwrap_or(env!("CARGO_PKG_VERSION")).into());
    window.set_rows(ModelRc::from(state.rows.model.clone()));
    window.set_split_rows(ModelRc::from(state.split_rows.model.clone()));
    window.set_sessions(ModelRc::from(state.sessions.clone()));
    theme::paint(window, &mut state);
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
        let _ = tx.send(Command::Connect { creds, profile: state.settings.profile.clone(), saved: false });
    });

    let tx = commands.clone();
    window.on_disconnect(move || {
        settings::clear_credentials();
        let _ = tx.send(Command::Disconnect);
    });

    window.on_cancel_connect(simple(|| Command::Disconnect));

    let weak = window.as_weak();
    window.on_clear_notice({
        let tx = commands.clone();
        move || {
            weak.unwrap().set_notice("".into());
            let _ = tx.send(Command::ClearNotice);
        }
    });

    let tx = commands.clone();
    window.on_open_session(move |id| {
        let _ = tx.send(Command::Open(id.into()));
    });

    let (shared, selecting) = (state.clone(), selection.clone());
    window.on_toggle_row(move |key, open| {
        // Rows move, and the selection counts them.
        selecting.clear();
        shared.borrow_mut().rows.toggle(&key, open) as i32
    });

    let shared = state.clone();
    window.on_split_toggle_row(move |key, open| {
        shared.borrow_mut().split_rows.toggle(&key, open) as i32
    });

    let tx = commands.clone();
    window.on_open_split(move |id| {
        let _ = tx.send(Command::OpenSplit(id.into()));
    });

    let tx = commands.clone();
    window.on_split_close(move || {
        let _ = tx.send(Command::CloseSplit);
    });

    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_split_send(move |text| {
        let text = text.to_string();
        if text.trim().is_empty() {
            return;
        }
        weak.unwrap().set_split_draft("".into());
        let _ = tx.send(Command::SendSplit(text));
    });

    let tx = commands.clone();
    window.on_split_stop(move || {
        let _ = tx.send(Command::InterruptSplit);
    });

    composer::wire(window, state, commands);
    sessions::wire(window, state, commands);
    theme::wire(window, state);
    media::wire(window, state, commands);
    connection::wire(window, state, commands);
    context::wire(window, state, commands, selection);
    inspector::wire(window, state, commands);
    inbox::wire(window, state, commands);
    wiki::wire(window, state, commands);
    usage::wire(window, state, commands);
    #[cfg(not(target_os = "android"))]
    hands::wire(window, state);
    groups::wire(window, state, commands);
    identity::wire(window, state, commands);
    pet::wire(window, state, commands);
    artifact::wire(window, state);
    browse::wire(window, state, commands);
    tune::wire(window, state);
    insights::wire(window, state);
    diary::wire(window, state);
    crate::kanban::wire(window, state);
    newagent::wire(window, state);
    crate::sound::wire(window, state);
    comment::wire(window, state, selection);
    find::wire(window, state, selection);
    alerts::wire(window, state);
    window.set_tasks(ModelRc::from(state.borrow().tasks.clone()));

    #[cfg(target_os = "android")]
    {
        let (weak, shared) = (window.as_weak(), state.clone());
        window.on_picture_picked(move |purpose, path| {
            let (window, path) = (weak.unwrap(), std::path::PathBuf::from(path.as_str()));
            let mut state = shared.borrow_mut();
            match purpose.as_str() {
                "avatar" => identity::picked(&window, &mut state, &path),
                _ => theme::picked_copy(&window, &mut state, &path),
            }
            let _ = std::fs::remove_file(path);
        });
    }

    let weak = window.as_weak();
    window.on_copy(move |text| {
        #[cfg(not(target_os = "android"))]
        let copied = arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string()));
        #[cfg(target_os = "android")]
        let copied = crate::android::copy_text(&text);
        if let Err(error) = copied {
            weak.unwrap().set_notice(format!("Could not copy: {error}").into());
        }
    });

    let (tx, selecting, held) = (commands.clone(), selection.clone(), window.as_weak());
    window.on_open_link(move |link| {
        // A held finger asked for the menu, not for the link below it.
        if selecting.is_dragging() || held.upgrade().is_some_and(|w| w.get_context_items().row_count() > 0) {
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
            #[cfg(not(target_os = "android"))]
            let _ = open::that_detached(link.as_str());
            #[cfg(target_os = "android")]
            let _ = crate::android::open_url(link.as_str());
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
        let Some(prompt) = state.prompt.clone() else { return };
        let secret = window.get_prompt_secret_text().to_string();
        let answers = match (send, prompt.kind) {
            (false, _) => vec![],
            (true, PromptKind::Login) => vec![window.get_prompt_text().into(), secret],
            (true, _) => vec![secret],
        };
        let _ = tx.send(Command::Answer(prompt.clone(), answers));
        advance_prompt(&window, &mut state, &prompt);
        paint_prompt(&window, &state);
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_prompt_step(move |delta| {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        let len = state.prompts.len();
        if len <= 1 {
            return;
        }
        let next = (state.prompt_index as isize + delta as isize).rem_euclid(len as isize) as usize;
        state.prompt_index = next;
        state.prompt = state.prompts.get(next).cloned();
        state.answers.clear();
        state.selected.clear();
        window.set_prompt_text("".into());
        window.set_prompt_secret_text("".into());
        paint_prompt(&window, &state);
    });

    let shared = state.clone();
    window.on_react(move |text, mark| {
        let mut state = shared.borrow_mut();
        let key = rows::reaction_key(&text);
        // The same one again takes it back.
        if mark.is_empty() || state.settings.reactions.get(&key).is_some_and(|old| *old == mark.as_str()) {
            state.settings.reactions.remove(&key);
        } else {
            state.settings.reactions.insert(key, mark.into());
        }
        let _ = state.settings.save();
        state.reactions = Rc::new(state.settings.reactions.clone());
        repaint(&mut state);
    });
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_settings_changed(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        state.settings.software_renderer = window.get_software_renderer();
        if state.settings.thoughts != window.get_show_thoughts() {
            state.settings.thoughts = window.get_show_thoughts();
            state.settings.thoughts_of.clear();
            let _ = tx.send(Command::ShowThoughts(state.settings.thoughts));
        }
        state.settings.links = window.get_show_links();
        state.settings.reviews = window.get_show_reviews();
        state.settings.bubbles = window.get_reply_bubbles();
        state.settings.plain = window.get_plain_replies();
        state.settings.side_auto = window.get_side_auto();
        if state.settings.grouped != window.get_group_chats() {
            state.settings.grouped = window.get_group_chats();
            sessions::paint(&window, &state);
        }
        repaint(&mut state);
        if let Err(error) = state.settings.save() {
            window.set_notice(format!("Could not save settings: {error}").into());
        }
    });
}

fn advance_prompt(window: &AppWindow, state: &mut State, answered: &Prompt) {
    let key = answered.key();
    state.prompts.retain(|p| p.key() != key);
    if state.prompts.is_empty() {
        state.prompt_index = 0;
        state.prompt = None;
    } else {
        if state.prompt_index >= state.prompts.len() {
            state.prompt_index = state.prompts.len() - 1;
        }
        state.prompt = state.prompts.get(state.prompt_index).cloned();
    }
    state.answers.clear();
    state.selected.clear();
    window.set_prompt_text("".into());
    window.set_prompt_secret_text("".into());
}

fn answer(window: &AppWindow, state: &mut State, tx: &mpsc::UnboundedSender<Command>, text: String) {
    let Some(prompt) = state.prompt.clone() else { return };
    state.answers.push(text);
    state.selected.clear();
    window.set_prompt_text("".into());
    if prompt.kind == PromptKind::Approval || state.answers.len() >= prompt.questions.len() {
        let _ = tx.send(Command::Answer(prompt.clone(), std::mem::take(&mut state.answers)));
        advance_prompt(window, state, &prompt);
    }
    paint_prompt(window, state);
}

/// Artifacts run in the default browser, outside this process.
/// Show a page in the browser.
pub fn open_artifact(source: &str) -> Result<(), String> {
    let folder = std::env::temp_dir().join("icyteru");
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
    #[cfg(not(target_os = "android"))]
    {
        open::that_detached(&path).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = path;
        Err("Opening standalone artifacts in an external browser is not supported on Android yet.".into())
    }
}

fn paint(window: &AppWindow, shared: &Rc<RefCell<State>>, view: View) {
    let mut state = shared.borrow_mut();
    if view.phase == Phase::Ready && state.view.phase != Phase::Ready {
        // Whether remembered or not, the form must not offer them after signing out.
        window.set_password("".into());
        window.set_token("".into());
        if let Some(creds) = state.unsaved.take()
            && let Err(error) = settings::save_credentials(&creds)
        {
            window.set_notice(error.into());
        }
    }
    let previous = std::mem::replace(&mut state.view, view);
    let view = &state.view;

    window.set_signed_in(matches!(view.phase, Phase::Ready | Phase::Reconnecting));
    window.set_busy(view.phase == Phase::Connecting);
    window.set_waiting(view.phase == Phase::Connecting && view.saved);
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
    window.set_usage_pace(view.usage.pace_label().into());
    if view.version != previous.version {
        window.set_version(
            format!("{}, Hermes {}", update::VERSION.unwrap_or(env!("CARGO_PKG_VERSION")), view.version)
                .into(),
        );
    }
    if !Arc::ptr_eq(&view.avatars, &previous.avatars)
        || view.profiles != previous.profiles
        || view.profile != previous.profile
    {
        sessions::paint_profiles(window, &state);
    }
    if !Arc::ptr_eq(&view.threads, &previous.threads)
        && view.threads.iter().any(|(id, parent)| state.settings.threads.get(id) != Some(parent))
    {
        let known = view.threads.clone();
        state.settings.threads.extend(known.iter().map(|(id, parent)| (id.clone(), parent.clone())));
        let _ = state.settings.save();
        sessions::paint(window, &state);
    }
    let view = &state.view;
    if !Arc::ptr_eq(&view.sessions, &previous.sessions) || view.active != previous.active {
        sessions::paint(window, &state);
    }
    if !Arc::ptr_eq(&view.sessions, &previous.sessions)
        || !Arc::ptr_eq(&view.inbox, &previous.inbox)
        || !Arc::ptr_eq(&view.jobs, &previous.jobs)
        || !Arc::ptr_eq(&view.alerts, &previous.alerts)
        || view.active != previous.active
    {
        alerts::update(window, &mut state);
        inbox::paint(window, &mut state);
    }
    wiki::update(window, &mut state, &previous.wiki);
    groups::update(window, &mut state, &previous.groups);
    pet::update(window, &mut state, &previous);
    artifact::update(window, &mut state, &previous);
    browse::update(window, &mut state, &previous);
    if state.view.profile != previous.profile {
        state.open_tabs.clear();
    }
    if !state.open_tabs.is_empty()
        && !state.view.active.is_empty()
        && !state.open_tabs.iter().any(|id| id == &state.view.active)
    {
        let active = state.view.active.clone();
        state.open_tabs.push(active);
    }
    if state.view.profile != previous.profile
        || state.view.active != previous.active
        || state.view.streaming != previous.streaming
        || !Arc::ptr_eq(&state.view.sessions, &previous.sessions)
    {
        sessions::paint_tabs(window, &state);
    }
    if state.view.usage != previous.usage || state.view.active != previous.active {
        usage::paint(window, &state.view);
    }
    if !Arc::ptr_eq(&state.view.news, &previous.news) {
        toast::update(window, &mut state);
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
        thoughts: state.thoughts(),
        links: state.settings.links,
        look: state.look(),
        reactions: state.reactions.clone(),
        steers: state.view.steers.clone(),
        reviews: if state.settings.reviews { state.view.reviews.clone() } else { vec![] },
        live: state.view.agents.clone(),
        children: state.view.children.clone(),
    };
    let added = state.rows.update(source);
    let mut split_opened = false;
    if let Some(split) = state.view.split.clone() {
        window.set_split_open(true);
        window.set_split_title(split.title.as_str().into());
        window.set_split_streaming(split.streaming);
        window.set_split_loading(split.loading);
        let split_source = Source {
            messages: split.messages.clone(),
            has_more: false,
            sessions: state.view.sessions.clone(),
            streaming: split.streaming,
            thoughts: state.thoughts(),
            links: state.settings.links,
            look: state.look(),
            reactions: state.reactions.clone(),
            steers: vec![],
            reviews: vec![],
            live: Default::default(),
            children: Default::default(),
        };
        state.split_rows.update(split_source);
        if split.epoch != state.split_epoch {
            state.split_epoch = split.epoch;
            split_opened = true;
        }
    } else if window.get_split_open() {
        window.set_split_open(false);
        state.split_epoch = 0;
    }
    if state.view.key() != previous.key() && !state.settings.thoughts_of.is_empty() {
        let wanted = state.thoughts();
        if let Some(tx) = &state.commands {
            let _ = tx.send(Command::ShowThoughts(wanted));
        }
    }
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
    if state.view.prompts != previous.prompts || state.view.prompt != previous.prompt {
        let current_key = state.prompt.as_ref().map(|p| p.key().to_string());
        state.prompts = state.view.prompts.clone();
        if let Some(key) = current_key.as_deref()
            && let Some(pos) = state.prompts.iter().position(|p| p.key() == key)
        {
            state.prompt_index = pos;
        } else if state.prompt_index >= state.prompts.len() {
            state.prompt_index = state.prompts.len().saturating_sub(1);
        }
        let next = state.prompts.get(state.prompt_index).cloned();
        let changed = next.as_ref().map(|p| p.key()) != current_key.as_deref();
        state.prompt = next;
        if changed {
            window.set_prompt_text("".into());
            window.set_prompt_secret_text("".into());
            state.answers.clear();
            state.selected.clear();
        }
        paint_prompt(window, &state);
    }
    let selection = state.selection.clone().filter(|_| opened || added > 0);
    drop(state);
    if let Some(selection) = selection {
        // Its row numbers no longer fit.
        selection.clear();
        if opened {
            window.set_text_items(slint::ModelRc::default());
        }
    }
    if split_opened {
        window.invoke_split_jump_to_end();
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

fn paint_prompt(window: &AppWindow, state: &State) {
    let Some(prompt) = &state.prompt else {
        window.set_prompt_count(0);
        window.set_prompt_index(1);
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
    window.set_prompt_count(state.prompts.len() as i32);
    window.set_prompt_index((state.prompt_index + 1) as i32);
    window.set_prompt_visible(true);
}
