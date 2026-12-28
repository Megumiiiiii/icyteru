//! Hermes hands: lets the connected Hermes use this computer.
//!
//! Runs the Python node of the hermes-hands plugin. It only dials out to the
//! relay at the gateway, so nothing listens here. The token stays in the
//! system's vault and travels in the environment, where no process list shows it.

use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use slint::ComponentHandle;

use crate::{app::Shared, settings, ui::AppWindow};

/// What Hermes calls this computer.
const DEVICE: &str = "icyteru-native";
const KEPT: usize = 160;
const SOURCE: &str = "https://raw.githubusercontent.com/Megumiiiiii/hermes-hands/main/client";
/// Name, contents, and words that a real copy has.
const FILES: [(&str, &str, &str); 3] = [
    ("hands_node.py", include_str!("../../src-tauri/resources/hands/hands_node.py"), "def main"),
    (
        "hands_helpers.py",
        include_str!("../../src-tauri/resources/hands/hands_helpers.py"),
        "def make_exec_namespace",
    ),
    ("requirements.txt", include_str!("../../src-tauri/resources/hands/requirements.txt"), "websockets"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Off,
    Starting,
    Connected,
    /// The relay is not there or refused; the node keeps trying.
    Lost,
}

#[derive(Default)]
struct Node {
    child: Option<Child>,
    /// Counts the starts, so words of an old node change nothing.
    run: u64,
    phase: Phase,
    note: String,
    log: VecDeque<String>,
}

static NODE: Mutex<Node> =
    Mutex::new(Node { child: None, run: 0, phase: Phase::Off, note: String::new(), log: VecDeque::new() });

fn node() -> MutexGuard<'static, Node> {
    NODE.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Where the relay is, and the secret that opens it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Relay {
    pub url: String,
    pub token: String,
}

impl Relay {
    fn check(&self) -> Result<(), String> {
        if !self.url.starts_with("ws://") && !self.url.starts_with("wss://") {
            return Err("The relay address starts with ws:// or wss://".into());
        }
        if self.token.is_empty() { Err("The relay token is missing.".into()) } else { Ok(()) }
    }
}

impl Node {
    /// Read one line of the node.
    fn heard(&mut self, line: &str) {
        let said = line.trim_start_matches("[hermes-hands] ");
        if said.starts_with("Connected!") {
            (self.phase, self.note) = (Phase::Connected, String::new());
        } else if let Some(rest) = said.strip_prefix("Disconnected (") {
            let why = rest.rsplit_once("). ").map_or(rest, |(why, _)| why);
            (self.phase, self.note) = (Phase::Lost, format!("Not connected: {why}"));
        } else if said.contains("ModuleNotFoundError") {
            let folder = folder().map(|f| f.display().to_string()).unwrap_or_default();
            self.note = format!(
                "Python lacks a package. Run once: pip install -r \"{folder}{}requirements.txt\"",
                std::path::MAIN_SEPARATOR
            );
        }
        self.log.push_back(line.to_string());
        let extra = self.log.len().saturating_sub(KEPT);
        self.log.drain(..extra);
    }

    fn ended(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
        if self.phase != Phase::Off && self.note.is_empty() {
            self.note = "The node stopped by itself; the log says why.".into();
        }
        self.phase = Phase::Off;
    }
}

fn folder() -> Option<PathBuf> {
    Some(settings::home()?.join("hands"))
}

/// Put the node's files in place; an updated copy is left alone.
fn unpack(folder: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    // Files that came with this version replace older ones that did too.
    let version = folder.join("bundled.txt");
    let own = env!("CARGO_PKG_VERSION").to_string() + "\n" + &checksum();
    let updated = folder.join("updated.txt").exists();
    let current = fs::read_to_string(&version).is_ok_and(|text| text == own);
    let whole = FILES.iter().all(|(name, ..)| folder.join(name).exists());
    if !whole || (!updated && !current) {
        for (name, body, _) in FILES {
            fs::write(folder.join(name), body).map_err(|e| format!("Could not write {name}: {e}"))?;
        }
        let _ = fs::remove_file(folder.join("updated.txt"));
        fs::write(version, own).map_err(|e| e.to_string())?;
    }
    Ok(folder.join(FILES[0].0))
}

fn checksum() -> String {
    use sha2::{Digest, Sha256};
    let mut sum = Sha256::new();
    FILES.iter().for_each(|(_, body, _)| sum.update(body));
    sum.finalize().iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// Without a console window of its own.
fn quiet(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn python() -> Option<(&'static str, &'static [&'static str])> {
    let known: [(&str, &[&str]); 3] = if cfg!(windows) {
        [("python", &[]), ("py", &["-3"]), ("python3", &[])]
    } else {
        [("python3", &[]), ("python", &[]), ("python3", &[])]
    };
    known.into_iter().find(|(program, first)| {
        let mut probe = quiet(program);
        probe.args(*first).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        probe.status().is_ok_and(|status| status.success())
    })
}

/// Let Windows end the node together with the app, however that ends.
#[cfg(windows)]
fn tie(child: &Child) {
    use std::{os::windows::io::AsRawHandle, sync::OnceLock};
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
    };
    // The handle is never closed by us; Windows does it when the app is gone.
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size)
            .ok()?;
        Some(job.0 as usize)
    });
    if let Some(job) = job {
        let _ = unsafe { AssignProcessToJobObject(HANDLE(*job as _), HANDLE(child.as_raw_handle())) };
    }
}

#[cfg(not(windows))]
fn tie(_child: &Child) {}

type Changed = std::sync::Arc<dyn Fn() + Send + Sync>;

fn listen(
    stream: impl Read + Send + 'static,
    run: u64,
    token: String,
    changed: Changed,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let mut node = node();
            if node.run != run {
                return;
            }
            node.heard(&line.replace(&token, "<token>"));
            drop(node);
            changed();
        }
    })
}

fn launch(relay: &Relay, read_only: bool, run: u64, changed: &Changed) -> Result<(), String> {
    relay.check()?;
    let script = unpack(&folder().ok_or("No settings folder on this system.")?)?;
    let (program, first) = python().ok_or("Python 3 was not found. Install it from python.org first.")?;
    let mut command = quiet(program);
    command.args(first).arg(script).args(["--url", &relay.url, "--name", DEVICE]);
    if read_only {
        command.arg("--read-only");
    }
    command
        .env("HERMES_HANDS_TOKEN", &relay.token)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8");
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("Could not start Python: {e}"))?;
    tie(&child);
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let mut node = node();
    if node.run != run {
        // Stopped while Python was being looked for.
        let _ = child.kill();
        let _ = child.wait();
        return Ok(());
    }
    node.child = Some(child);
    drop(node);
    let err = err.map(|err| listen(err, run, relay.token.clone(), changed.clone()));
    let out = out.map(|out| listen(out, run, relay.token.clone(), changed.clone()));
    let changed = changed.clone();
    thread::spawn(move || {
        for reader in [out, err].into_iter().flatten() {
            let _ = reader.join();
        }
        let mut node = self::node();
        if node.run == run {
            node.ended();
            drop(node);
            changed();
        }
    });
    Ok(())
}

fn start(relay: Relay, read_only: bool, changed: Changed) {
    let run = {
        let mut node = node();
        if node.phase != Phase::Off {
            return;
        }
        node.run += 1;
        (node.phase, node.note) = (Phase::Starting, String::new());
        node.log.clear();
        node.run
    };
    changed();
    // Looking for Python takes a moment.
    thread::spawn(move || {
        if let Err(error) = launch(&relay, read_only, run, &changed) {
            let mut node = node();
            if node.run == run {
                (node.phase, node.note) = (Phase::Off, error);
            }
        }
        changed();
    });
}

pub fn stop() {
    let mut node = node();
    node.run += 1;
    (node.phase, node.note) = (Phase::Off, String::new());
    if let Some(mut child) = node.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Fetch the newest node. All files or none.
fn update() -> Result<(), String> {
    let folder = folder().ok_or("No settings folder on this system.")?;
    unpack(&folder)?;
    let runtime =
        tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let fetched = runtime.block_on(async {
        let web = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("icyteru-native")
            .build()
            .map_err(|e| e.to_string())?;
        let mut fetched = Vec::new();
        for (name, _, mark) in FILES {
            let answer = web.get(format!("{SOURCE}/{name}")).send().await.map_err(|e| e.to_string())?;
            let body = answer.error_for_status().map_err(|e| e.to_string())?.text().await;
            let body = body.map_err(|e| e.to_string())?;
            if !body.contains(mark) {
                return Err(format!("What came as {name} is something else."));
            }
            fetched.push((name, body));
        }
        Ok::<_, String>(fetched)
    })?;
    for (name, body) in &fetched {
        fs::write(folder.join(format!("{name}.new")), body).map_err(|e| e.to_string())?;
    }
    for (name, _) in &fetched {
        fs::rename(folder.join(format!("{name}.new")), folder.join(name)).map_err(|e| e.to_string())?;
    }
    fs::write(folder.join("updated.txt"), "").map_err(|e| e.to_string())
}

fn paint(window: &AppWindow) {
    let node = node();
    let state = match node.phase {
        Phase::Off => "off",
        Phase::Starting => "starting",
        Phase::Connected => "connected",
        Phase::Lost => "lost",
    };
    window.set_hands_state(state.into());
    window.set_hands_note(node.note.as_str().into());
    let lines: Vec<&str> = node.log.iter().rev().take(40).rev().map(String::as_str).collect();
    window.set_hands_log(lines.join("\n").into());
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let weak = window.as_weak();
    let changed: Changed = std::sync::Arc::new(move || {
        let _ = weak.upgrade_in_event_loop(|window| paint(&window));
    });

    let relay = settings::load_relay();
    {
        let state = state.borrow();
        window.set_hands_url(relay.url.as_str().into());
        window.set_hands_token(relay.token.as_str().into());
        window.set_hands_read_only(state.settings.hands_read_only);
        window.set_hands_auto(state.settings.hands_auto);
        if state.settings.hands_auto && relay.check().is_ok() {
            start(relay, state.settings.hands_read_only, changed.clone());
        }
    }

    let (weak, tell) = (window.as_weak(), changed.clone());
    window.on_hands_start(move || {
        let window = weak.unwrap();
        let relay = Relay {
            url: window.get_hands_url().trim().to_string(),
            token: window.get_hands_token().trim().to_string(),
        };
        if let Err(error) = relay.check() {
            node().note = error;
            return paint(&window);
        }
        if let Err(error) = settings::save_relay(&relay) {
            window.set_notice(error.into());
        }
        start(relay, window.get_hands_read_only(), tell.clone());
    });
    let weak = window.as_weak();
    window.on_hands_stop(move || {
        stop();
        paint(&weak.unwrap());
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_hands_changed(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        state.settings.hands_read_only = window.get_hands_read_only();
        state.settings.hands_auto = window.get_hands_auto();
        if let Err(error) = state.settings.save() {
            window.set_notice(format!("Could not save the settings: {error}").into());
        }
    });
    window.on_hands_update(move || {
        node().note = "Fetching the newest version…".into();
        changed();
        let changed = changed.clone();
        thread::spawn(move || {
            let done = update();
            let mut node = node();
            node.note = match done {
                Ok(()) if node.phase == Phase::Off => "The client is up to date.".into(),
                Ok(()) => "The client is up to date. Stop and connect again to use it.".into(),
                Err(error) => format!("The update failed: {error}"),
            };
            drop(node);
            changed();
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_node_tells_its_state() {
        let mut node = Node { phase: Phase::Starting, ..Node::default() };
        node.heard("[hermes-hands] Connecting to wss://x as 'icyteru-native'...");
        assert_eq!(node.phase, Phase::Starting);
        node.heard("[hermes-hands] Connected! (1920x1080, uiautomation=True)");
        assert_eq!((node.phase, node.note.as_str()), (Phase::Connected, ""));
        node.heard("[hermes-hands] Disconnected (HTTP 502 (Bad)). Reconnecting in 2s...");
        assert_eq!((node.phase, node.note.as_str()), (Phase::Lost, "Not connected: HTTP 502 (Bad)"));
        for _ in 0..KEPT * 2 {
            node.heard("x");
        }
        assert_eq!(node.log.len(), KEPT);
        node.phase = Phase::Starting;
        node.note.clear();
        node.heard("ModuleNotFoundError: No module named 'websockets'");
        node.ended();
        assert!(node.phase == Phase::Off && node.note.contains("pip install -r"));
    }

    #[test]
    fn an_updated_client_is_kept() {
        let folder = std::env::temp_dir().join(format!("icyteru-hands-{}", uuid::Uuid::new_v4()));
        let script = unpack(&folder).unwrap();
        fs::write(&script, "old").unwrap();
        unpack(&folder).unwrap();
        assert_eq!(fs::read_to_string(&script).unwrap(), "old", "nothing to do for the same version");
        fs::write(folder.join("bundled.txt"), "before").unwrap();
        unpack(&folder).unwrap();
        assert!(fs::read_to_string(&script).unwrap().contains("def main"));
        fs::write(folder.join("bundled.txt"), "before").unwrap();
        fs::write(folder.join("updated.txt"), "").unwrap();
        fs::write(&script, "newer").unwrap();
        unpack(&folder).unwrap();
        assert_eq!(fs::read_to_string(&script).unwrap(), "newer");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_relay_needs_an_address_and_a_token() {
        let relay = |url: &str, token: &str| Relay { url: url.into(), token: token.into() }.check().is_ok();
        assert!(relay("wss://x", "t") && !relay("https://x", "t") && !relay("wss://x", ""));
    }
}
