//! The hermes-hands node: runs the bundled Python client on this PC and keeps its log.
//!
//! The relay lives in the Hermes gateway; this side only dials out, so no port is
//! opened on the laptop. The token travels in the environment, never in argv, so
//! it does not show up in a process list.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

/// Fixed device name: the gateway lists this PC as `icyteru-hand`.
const NODE_NAME: &str = "icyteru-hand";
const LOG_LINES: usize = 160;

#[derive(Default)]
pub struct Hands {
    child: Mutex<Option<Child>>,
    log: Arc<Mutex<VecDeque<String>>>,
}

#[derive(Serialize)]
pub struct HandsStatus {
    running: bool,
    lines: Vec<String>,
}

fn push(log: &Arc<Mutex<VecDeque<String>>>, line: String) {
    let mut lines = log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    lines.push_back(line);
    while lines.len() > LOG_LINES {
        lines.pop_front();
    }
}

fn read_stream<R: Read + Send + 'static>(stream: R, log: Arc<Mutex<VecDeque<String>>>) {
    thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            push(&log, line);
        }
    });
}

const HANDS_RAW_BASE: &str =
    "https://raw.githubusercontent.com/Megumiiiiii/hermes-hands/main/client";

fn override_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("hands"))
}

fn script_path(app: &AppHandle) -> Result<PathBuf, String> {
    let name = "hands_node.py";
    let mut candidates = Vec::new();
    // Prefer an in-app updated copy when both node and helpers are present.
    if let Some(dir) = override_dir(app) {
        if dir.join(name).exists() && dir.join("hands_helpers.py").exists() {
            return Ok(dir.join(name));
        }
        candidates.push(dir.join(name));
    }
    if let Ok(base) = app.path().resource_dir() {
        // Tauri keeps the configured relative path, so both layouts are possible
        // depending on how `bundle.resources` is read.
        candidates.push(base.join("hands").join(name));
        candidates.push(base.join("resources").join("hands").join(name));
    }
    // Development builds do not copy resources next to the binary.
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources").join("hands").join(name));
    for candidate in &candidates {
        if candidate.exists() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "Node script not found. Looked in: {}",
        candidates.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ")
    ))
}

/// Console children of a GUI app get a console window unless the flag says otherwise.
fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// The interpreter to run the node with: the user's own Python, first one that answers.
fn python_command() -> Option<(String, Vec<String>)> {
    let candidates: Vec<(String, Vec<String>)> = if cfg!(windows) {
        vec![
            ("python".into(), vec![]),
            ("py".into(), vec!["-3".into()]),
            ("python3".into(), vec![]),
        ]
    } else {
        vec![("python3".into(), vec![]), ("python".into(), vec![])]
    };
    for (program, prefix) in candidates {
        let mut command = Command::new(&program);
        command
            .args(&prefix)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut command);
        let ok = command
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if ok {
            return Some((program, prefix));
        }
    }
    None
}

#[tauri::command]
pub async fn hands_update_client(
    app: AppHandle,
    state: State<'_, Hands>,
) -> Result<String, String> {
    let dir = override_dir(&app)
        .ok_or_else(|| "Could not resolve local app data directory.".to_string())?;
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Could not create hands update directory: {err}"))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("icyteru-desktop")
        .build()
        .map_err(|err| format!("HTTP client error: {err}"))?;

    let files: &[(&str, &str)] = &[
        ("hands_node.py", "def main"),
        ("hands_helpers.py", "def make_exec_namespace"),
        ("requirements.txt", "websockets"),
    ];

    let mut fetched: Vec<(&str, String)> = Vec::with_capacity(files.len());
    for (name, marker) in files {
        let url = format!("{HANDS_RAW_BASE}/{name}");
        let res = client
            .get(&url)
            .send()
            .await
            .map_err(|err| format!("Failed to fetch {name}: {err}"))?;
        if !res.status().is_success() {
            return Err(format!("GitHub returned {} for {name}", res.status()));
        }
        let body = res
            .text()
            .await
            .map_err(|err| format!("Failed to read {name}: {err}"))?;
        if body.trim().is_empty() || !body.contains(marker) {
            return Err(format!("Downloaded {name} looks invalid; aborting update."));
        }
        fetched.push((*name, body));
    }

    for (name, body) in &fetched {
        let tmp = dir.join(format!("{name}.tmp"));
        let dst = dir.join(name);
        std::fs::write(&tmp, body.as_bytes())
            .map_err(|err| format!("Failed to write {name}: {err}"))?;
        std::fs::rename(&tmp, &dst)
            .map_err(|err| format!("Failed to replace {name}: {err}"))?;
    }

    let running = state
        .child
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
        .and_then(|child| child.try_wait().ok())
        .is_some_and(|status| status.is_none());

    let msg = if running {
        "Updated hermes-hands client. Stop and Connect again to apply.".to_string()
    } else {
        "Updated hermes-hands client to latest main.".to_string()
    };
    push(&state.log, format!("[icyteru] {msg}"));
    Ok(msg)
}

pub fn stop_on_exit(app: &AppHandle) {
    let Some(state) = app.try_state::<Hands>() else { return };
    let child = state
        .child
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[tauri::command]
pub async fn hands_start(
    app: AppHandle,
    state: State<'_, Hands>,
    url: String,
    token: String,
    read_only: Option<bool>,
) -> Result<String, String> {
    let read_only = read_only.unwrap_or(false);
    let url = url.trim().to_string();
    if !(url.starts_with("ws://") || url.starts_with("wss://")) {
        return Err("Relay URL must start with ws:// or wss://".into());
    }
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Relay token is empty".into());
    }
    let script = script_path(&app)?;
    if !script.exists() {
        return Err(format!("Node script not found: {}", script.display()));
    }
    {
        let mut slot = state.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(child) = slot.as_mut() {
            match child.try_wait() {
                Ok(None) => return Ok("already running".into()),
                _ => *slot = None,
            }
        }
    }
    let (python, prefix) = python_command().ok_or_else(|| {
        "Python 3 was not found. Install it (python.org) and run pip install -r requirements.txt in the hands folder.".to_string()
    })?;
    push(&state.log, format!(
        "[icyteru] starting {NODE_NAME} via {python}{}…",
        if read_only { " (read-only)" } else { "" }
    ));
    let mut command = Command::new(&python);
    command
        .args(&prefix)
        .arg(&script)
        .arg("--url")
        .arg(&url)
        .arg("--name")
        .arg(NODE_NAME)
        .env("HERMES_HANDS_TOKEN", &token)
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if read_only {
        command.arg("--read-only");
    }
    hide_console(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start the node: {error}"))?;
    if let Some(stdout) = child.stdout.take() {
        read_stream(stdout, state.log.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        read_stream(stderr, state.log.clone());
    }
    *state.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(child);
    Ok("started".into())
}

#[tauri::command]
pub fn hands_stop(state: State<'_, Hands>) -> Result<String, String> {
    let child = state
        .child
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    match child {
        Some(mut child) => {
            let _ = child.kill();
            let _ = child.wait();
            push(&state.log, "[icyteru] node stopped".into());
            Ok("stopped".into())
        }
        None => Ok("not running".into()),
    }
}

#[tauri::command]
pub fn hands_status(state: State<'_, Hands>) -> HandsStatus {
    let running = {
        let mut slot = state.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match slot.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                _ => {
                    *slot = None;
                    false
                }
            },
            None => false,
        }
    };
    let lines = state
        .log
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .cloned()
        .collect();
    HandsStatus { running, lines }
}
