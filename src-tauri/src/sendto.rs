//! Windows Explorer right-click "Send to Icyteru" integration (HKCU registry,
//! no Administrator privileges required) + pending file intake queue.

use std::{path::Path, sync::Mutex};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub struct PendingFiles {
    paths: Mutex<Vec<String>>,
}

#[derive(Clone, Serialize)]
pub struct StagedFile {
    pub name: String,
    pub mime: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Extract all file paths passed via `--send-file <path>` from CLI arguments.
pub fn extract_send_files(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--send-file" {
            if let Some(next) = args.get(i + 1) {
                if !next.trim().is_empty() {
                    out.push(next.clone());
                }
                i += 2;
                continue;
            }
        } else if let Some(rest) = arg.strip_prefix("--send-file=") {
            if !rest.trim().is_empty() {
                out.push(rest.to_string());
            }
        }
        i += 1;
    }
    out
}

pub fn enqueue_paths(app: &AppHandle, paths: Vec<String>) -> bool {
    if paths.is_empty() {
        return false;
    }
    if let Some(state) = app.try_state::<PendingFiles>() {
        let mut guard = state.paths.lock().unwrap_or_else(|e| e.into_inner());
        guard.extend(paths);
        return true;
    }
    false
}

pub fn enqueue_and_emit(app: &AppHandle, paths: Vec<String>) {
    if enqueue_paths(app, paths) {
        let _ = app.emit("icyteru-send-files", true);
    }
}

fn guess_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        // Images
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        // Audio
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        "flac" => "audio/flac",
        "opus" => "audio/opus",
        // Video
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        // Documents
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "rtf" => "application/rtf",
        // Text & Code
        "txt" | "log" | "ini" | "cfg" | "conf" | "env" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        "ts" | "tsx" | "jsx" => "text/plain",
        "json" | "jsonc" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" | "toml" | "py" | "rs" | "go" | "java" | "c" | "cpp" | "h" | "hpp"
        | "cs" | "rb" | "php" | "sh" | "ps1" | "bat" | "sql" => "text/plain",
        // Archives
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        _ => "application/octet-stream",
    }
}

fn read_staged(raw_path: &str) -> StagedFile {
    let path = Path::new(raw_path);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file")
        .to_string();
    let mime = guess_mime(path).to_string();
    let is_image = mime.starts_with("image/");
    let limit: u64 = if is_image {
        20 * 1024 * 1024
    } else {
        50 * 1024 * 1024
    };

    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => {
            return StagedFile {
                name,
                mime,
                base64: None,
                error: Some("Could not access file.".to_string()),
            };
        }
    };
    if !meta.is_file() {
        return StagedFile {
            name,
            mime,
            base64: None,
            error: Some("Only files can be attached to chat.".to_string()),
        };
    }
    if meta.len() > limit {
        return StagedFile {
            name,
            mime,
            base64: None,
            error: Some(format!(
                "File is larger than {} MB.",
                if is_image { 20 } else { 50 }
            )),
        };
    }
    match std::fs::read(path) {
        Ok(bytes) => StagedFile {
            name,
            mime,
            base64: Some(STANDARD.encode(bytes)),
            error: None,
        },
        Err(_) => StagedFile {
            name,
            mime,
            base64: None,
            error: Some("Could not read file.".to_string()),
        },
    }
}

#[tauri::command]
pub fn take_pending_files(state: tauri::State<'_, PendingFiles>) -> Vec<StagedFile> {
    let drained = {
        let mut guard = state.paths.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    drained.into_iter().map(|p| read_staged(&p)).collect()
}

#[cfg(target_os = "windows")]
mod win_reg {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SHELL_KEY: &str = r"HKCU\Software\Classes\*\shell\SendToIcyteru";
    const CMD_KEY: &str = r"HKCU\Software\Classes\*\shell\SendToIcyteru\command";

    fn run_reg(args: &[&str]) -> Result<bool, String> {
        let status = Command::new("reg.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        Ok(status.success())
    }

    pub fn is_registered() -> bool {
        run_reg(&["query", SHELL_KEY]).unwrap_or(false)
    }

    pub fn register() -> Result<bool, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_str = exe.to_string_lossy();
        let icon_val = format!("\"{exe_str}\",0");
        let cmd_val = format!("\"{exe_str}\" --send-file \"%1\"");

        if !run_reg(&["add", SHELL_KEY, "/ve", "/d", "Send to Icyteru", "/f"])? {
            return Err("Could not register Explorer menu entry.".to_string());
        }
        let _ = run_reg(&["add", SHELL_KEY, "/v", "Icon", "/d", &icon_val, "/f"]);
        if !run_reg(&["add", CMD_KEY, "/ve", "/d", &cmd_val, "/f"])? {
            return Err("Could not register Explorer command entry.".to_string());
        }
        Ok(true)
    }

    pub fn unregister() -> Result<bool, String> {
        let _ = run_reg(&["delete", SHELL_KEY, "/f"])?;
        Ok(false)
    }
}

/// If the user has enabled "Send to Icyteru", refresh the exe path on startup
/// so moving or updating Icyteru never leaves a stale Explorer entry.
pub fn sync_if_enabled() {
    #[cfg(target_os = "windows")]
    if win_reg::is_registered() {
        let _ = win_reg::register();
    }
}

#[tauri::command]
pub fn get_explorer_context_menu() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        Ok(win_reg::is_registered())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(false)
    }
}

#[tauri::command]
pub fn set_explorer_context_menu(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        if enabled {
            win_reg::register()
        } else {
            win_reg::unregister()
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
        Ok(false)
    }
}
