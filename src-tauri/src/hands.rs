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

fn script_path(app: &AppHandle) -> Result<PathBuf, String> {
    let name = "hands_node.py";
    let mut candidates = Vec::new();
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
