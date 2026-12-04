//! Small JSON sidecar for UI settings that must survive a reinstall.
//!
//! The web layer keeps its preferences in `localStorage`, which lives inside the
//! WebView profile and is wiped often enough (fresh install, profile reset, a
//! canary added beside the release build) that the user had to re-enter the
//! workspace endpoints after every update. This file sits in the app config dir
//! instead, so an upgrade keeps it.

use std::fs;
use std::path::PathBuf;

use tauri::{AppHandle, Manager};

const MAX_BYTES: u64 = 64 * 1024;

fn store_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir.join("workspace.json"))
}

#[tauri::command]
pub fn workspace_load(app: AppHandle) -> Result<String, String> {
    let path = store_path(&app)?;
    match fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub fn workspace_save(app: AppHandle, json: String) -> Result<(), String> {
    if json.len() as u64 > MAX_BYTES {
        return Err("settings payload is too large".to_string());
    }
    let path = store_path(&app)?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, json.as_bytes()).map_err(|error| error.to_string())?;
    fs::rename(&temp, &path).map_err(|error| error.to_string())?;
    Ok(())
}
