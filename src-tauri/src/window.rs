//! Window chrome preferences: what the X button does, plus the tray icon that
//! keeps a hidden window reachable.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

pub const QUIT: &str = "quit";
pub const TRAY: &str = "tray";

/// Handles the tray menu needs to keep updating after the app is running.
pub struct Tray {
    open: MenuItem<tauri::Wry>,
}

fn shorten(text: &str) -> String {
    let trimmed = text.trim();
    let mut out: String = trimmed.chars().take(48).collect();
    if trimmed.chars().count() > 48 {
        out.push('…');
    }
    out
}

/// Called for every notification: an OS toast cannot be clicked, so the tray
/// menu carries the actionable entry and the taskbar button flashes.
pub fn note_notification(app: &AppHandle, title: &str) {
    if let Some(tray) = app.try_state::<Tray>() {
        let label = if title.trim().is_empty() {
            "Open last notification".to_string()
        } else {
            format!("Open: {}", shorten(title))
        };
        let _ = tray.open.set_text(label);
        let _ = tray.open.set_enabled(true);
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

#[derive(Default)]
pub struct WindowPrefs {
    stored: Mutex<Option<Stored>>,
    quitting: AtomicBool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    behavior: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default)]
    maximized: Option<bool>,
}

fn prefs_path(app: &AppHandle) -> Option<PathBuf> {
    let directory = app.path().app_config_dir().ok()?;
    let _ = fs::create_dir_all(&directory);
    Some(directory.join("window.json"))
}

fn normalize(value: &str) -> String {
    if value == TRAY {
        TRAY.to_string()
    } else {
        QUIT.to_string()
    }
}

impl WindowPrefs {
    fn load_locked<'a>(&self, app: &AppHandle, slot: &'a mut Option<Stored>) -> &'a mut Stored {
        if slot.is_none() {
            let mut stored = prefs_path(app)
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
                .unwrap_or_default();
            stored.behavior = normalize(&stored.behavior);
            *slot = Some(stored);
        }
        slot.as_mut().expect("stored window prefs initialized")
    }

    fn write_disk(app: &AppHandle, stored: &Stored) -> Result<(), String> {
        if let Some(path) = prefs_path(app) {
            let payload = serde_json::to_vec_pretty(stored).map_err(|error| error.to_string())?;
            fs::write(path, payload).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Read once, then keep in memory: the close handler runs on every click.
    fn behavior(&self, app: &AppHandle) -> String {
        let mut slot = self
            .stored
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.load_locked(app, &mut slot).behavior.clone()
    }

    fn set(&self, app: &AppHandle, value: &str) -> Result<String, String> {
        let next = normalize(value);
        let snapshot = {
            let mut slot = self
                .stored
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let stored = self.load_locked(app, &mut slot);
            stored.behavior = next.clone();
            stored.clone()
        };
        Self::write_disk(app, &snapshot)?;
        Ok(next)
    }

    fn snapshot(&self, app: &AppHandle) -> Stored {
        let mut slot = self
            .stored
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.load_locked(app, &mut slot).clone()
    }

    fn capture_window(&self, window: &tauri::Window, flush: bool) {
        if window.is_minimized().unwrap_or(false) {
            return;
        }
        let app = window.app_handle();
        let maximized = window.is_maximized().unwrap_or(false);
        let size = window.inner_size().ok();
        let pos = window.outer_position().ok();
        let snapshot = {
            let mut slot = self
                .stored
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let stored = self.load_locked(app, &mut slot);
            stored.maximized = Some(maximized);
            if !maximized {
                if let Some(size) = size {
                    if size.width >= 400 && size.height >= 300 {
                        stored.width = Some(size.width);
                        stored.height = Some(size.height);
                    }
                }
                if let Some(pos) = pos {
                    if pos.x > -10_000 && pos.y > -10_000 {
                        stored.x = Some(pos.x);
                        stored.y = Some(pos.y);
                    }
                }
            }
            stored.clone()
        };
        if flush {
            let _ = Self::write_disk(app, &snapshot);
        }
    }

    fn flush(&self, app: &AppHandle) {
        let snapshot = self.snapshot(app);
        let _ = Self::write_disk(app, &snapshot);
    }
}

pub fn restore_bounds(window: &tauri::WebviewWindow) {
    let app = window.app_handle();
    let Some(prefs) = app.try_state::<WindowPrefs>() else {
        return;
    };
    let saved = prefs.snapshot(app);
    if let (Some(width), Some(height)) = (saved.width, saved.height) {
        if width >= 880 && height >= 620 {
            let _ = window.set_size(tauri::PhysicalSize::new(width, height));
        }
    }
    if let (Some(x), Some(y)) = (saved.x, saved.y) {
        let on_screen = window
            .available_monitors()
            .ok()
            .map(|monitors| {
                monitors.is_empty()
                    || monitors.iter().any(|monitor| {
                        let origin = monitor.position();
                        let size = monitor.size();
                        let max_x = origin.x + size.width as i32;
                        let max_y = origin.y + size.height as i32;
                        x >= origin.x - 120
                            && x <= max_x - 120
                            && y >= origin.y - 40
                            && y <= max_y - 120
                    })
            })
            .unwrap_or(false);
        if on_screen {
            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
    }
    if saved.maximized == Some(true) {
        let _ = window.maximize();
    }
}

#[tauri::command]
pub fn get_close_behavior(app: AppHandle, state: tauri::State<'_, WindowPrefs>) -> String {
    state.behavior(&app)
}

#[tauri::command]
pub fn set_close_behavior(
    app: AppHandle,
    state: tauri::State<'_, WindowPrefs>,
    value: String,
) -> Result<String, String> {
    state.set(&app, &value)
}

pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        #[cfg(target_os = "windows")]
        {
            // Briefly toggle always-on-top so Windows's foreground lock cannot
            // trap Icyteru behind another active window on toast activation.
            let _ = window.set_always_on_top(true);
            let _ = window.set_always_on_top(false);
        }
        let _ = window.set_focus();
        let _ = app.emit("icyteru-window-visible", true);
    }
}

pub fn clear_notification_tray(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.open.set_text("No new notifications");
        let _ = tray.open.set_enabled(false);
    }
}

pub fn activate_from_notification(app: &AppHandle, session_id: Option<&str>) {
    let pending = crate::feed::take_pending(app);
    clear_notification_tray(app);
    show_main(app);
    let target = session_id
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .or(pending);
    if let Some(session) = target.filter(|id| !id.is_empty()) {
        let _ = app.emit("icyteru-feed-open", session);
    }
}

/// Returning true means the close was swallowed and the window now sits in the tray.
pub fn intercept_close(window: &tauri::Window) -> bool {
    let app = window.app_handle();
    let state = app.state::<WindowPrefs>();
    if state.quitting.load(Ordering::Relaxed) || state.behavior(app) != TRAY {
        return false;
    }
    let _ = app.emit("icyteru-window-visible", false);
    let _ = window.hide();
    true
}

pub fn install(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "No new notifications", false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show Icyteru", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Icyteru", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &show, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .or_else(|| tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png")).ok());
    let mut builder = TrayIconBuilder::with_id("icyteru")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Icyteru")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => activate_from_notification(app, None),
            "show" => show_main(app),
            "quit" => {
                if let Some(state) = app.try_state::<WindowPrefs>() {
                    state.flush(app);
                    state.quitting.store(true, Ordering::Relaxed);
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    app.manage(Tray { open });
    Ok(())
}

/// Keep the tray icon working even when the window closes for real, and turn a
/// notification into a session switch when the user comes back.
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    match event {
        WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
            let file_paths: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !file_paths.is_empty() {
                crate::sendto::enqueue_and_emit(window.app_handle(), file_paths);
            }
        }
        WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
            if let Some(prefs) = window.app_handle().try_state::<WindowPrefs>() {
                prefs.capture_window(window, false);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            if let Some(prefs) = window.app_handle().try_state::<WindowPrefs>() {
                prefs.capture_window(window, true);
            }
            if intercept_close(window) {
                api.prevent_close();
            }
        }
        WindowEvent::Focused(true) => {
            let app = window.app_handle();
            if crate::feed::take_pending(app).is_some() {
                clear_notification_tray(app);
            }
        }
        _ => {}
    }
}
