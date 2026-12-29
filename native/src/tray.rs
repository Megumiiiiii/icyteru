//! The icon beside the clock, and what closing the window does.
//! On Android there is no tray; `looking` reports whether the activity is in the foreground.

use crate::{app::Shared, client::Command, composer, instance::Request, ui::AppWindow};

#[cfg(not(target_os = "android"))]
mod desktop {
    use slint::{CloseRequestResponse, ComponentHandle};

    use super::*;
    use crate::{registry, tray_ui::Tray};

    /// Bring the window back from the tray, the taskbar or behind other windows.
    pub fn show(window: &AppWindow) {
        use slint::winit_030::WinitWindowAccessor;
        let _ = window.show();
        window.window().with_winit_window(|native| {
            native.set_minimized(false);
            native.focus_window();
        });
    }

    /// Whether the user has the window in front of them.
    pub fn looking(window: &AppWindow) -> bool {
        use slint::winit_030::WinitWindowAccessor;
        let here = |native: &slint::winit_030::winit::window::Window| {
            native.has_focus() && native.is_minimized() != Some(true)
        };
        window.window().is_visible() && window.window().with_winit_window(here).unwrap_or(false)
    }

    /// Let the taskbar button light up until the user comes back.
    pub fn call(window: &AppWindow) {
        use slint::winit_030::{WinitWindowAccessor, winit::window::UserAttentionType};
        if window.window().is_visible() && !looking(window) {
            window.window().with_winit_window(|native| {
                native.request_user_attention(Some(UserAttentionType::Informational));
            });
        }
    }

    pub fn wire(window: &AppWindow, state: &Shared) -> Result<Tray, String> {
        let tray = Tray::new().map_err(|error| error.to_string())?;
        let weak = window.as_weak();
        tray.on_show_window(move || show(&weak.unwrap()));
        tray.on_quit(|| {
            crate::report::note("quit", "from the tray");
            let _ = slint::quit_event_loop();
        });

        let shared = state.clone();
        window.window().on_close_requested(move || {
            if !shared.borrow().settings.stay {
                crate::report::note("quit", "the window was closed");
                let _ = slint::quit_event_loop();
            }
            CloseRequestResponse::HideWindow
        });

        window.set_on_windows(cfg!(windows));
        window.set_stay(state.borrow().settings.stay);
        window.set_toasts_on(state.borrow().settings.toasts);
        window.set_explorer(registry::in_explorer());
        window.set_autostart(registry::starts_with_windows());
        let (weak, shared) = (window.as_weak(), state.clone());
        window.on_system_changed(move || {
            let window = weak.unwrap();
            let (start, explorer) = (window.get_autostart(), window.get_explorer());
            let mut done = Ok(());
            if start != registry::starts_with_windows() {
                done = registry::start_with_windows(start);
            }
            if explorer != registry::in_explorer() {
                done = done.and(registry::show_in_explorer(explorer));
            }
            if let Err(error) = done {
                window.set_notice(format!("Windows did not take the change: {error}").into());
            }
            window.set_autostart(registry::starts_with_windows());
            window.set_explorer(registry::in_explorer());
            let mut state = shared.borrow_mut();
            state.settings.stay = window.get_stay();
            state.settings.toasts = window.get_toasts_on();
            if let Err(error) = state.settings.save() {
                window.set_notice(error.into());
            }
        });
        Ok(tray)
    }
}

#[cfg(not(target_os = "android"))]
pub use desktop::{call, looking, show, wire};

#[cfg(target_os = "android")]
pub fn show(_window: &AppWindow) {}

#[cfg(target_os = "android")]
pub fn looking(_window: &AppWindow) -> bool {
    crate::android::is_foreground()
}

#[cfg(target_os = "android")]
pub fn call(_window: &AppWindow) {}

#[cfg(target_os = "android")]
pub fn wire(window: &AppWindow, state: &Shared) -> Result<(), String> {
    use slint::ComponentHandle;
    window.set_on_windows(false);
    window.set_stay(false);
    window.set_toasts_on(state.borrow().settings.toasts);
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_system_changed(move || {
        let window = weak.unwrap();
        let mut state = shared.borrow_mut();
        state.settings.toasts = window.get_toasts_on();
        if let Err(error) = state.settings.save() {
            window.set_notice(error.into());
        }
    });
    Ok(())
}

/// Do what a start of the app asked for.
pub fn answer(window: &AppWindow, state: &Shared, request: Request) {
    if request.hidden {
        return;
    }
    show(window);
    if !request.files.is_empty() {
        composer::add_paths(window, request.files);
    }
    if !request.session.is_empty()
        && let Some(commands) = &state.borrow().commands
    {
        window.set_page("".into());
        let _ = commands.send(Command::Visit { session: request.session, profile: request.profile });
    }
}
