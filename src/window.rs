//! Remembers where the window was, across restarts.
//! On Android, the OS owns activity sizing, so `restore` and `Keeper` are no-ops.

use serde::{Deserialize, Serialize};

use crate::{app::Shared, ui::AppWindow};

/// Where the window is when it is neither maximized nor minimized. The size is
/// in logical pixels, so it keeps its look on a screen with another scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use slint::{
        ComponentHandle, LogicalSize, PhysicalPosition, Timer, TimerMode,
        winit_030::{WinitWindowAccessor, winit::monitor::MonitorHandle},
    };

    use super::*;

    /// A rectangle in physical pixels: left, top, width, height.
    type Area = (i32, i32, i32, i32);

    /// Moves a window that ended up outside every screen, for example because one
    /// was unplugged, onto the first screen, and one whose end is below its screen
    /// up again: that is where one writes. `None` when it can stay.
    pub(super) fn rescued(window: Area, screens: &[Area]) -> Option<Area> {
        const VISIBLE: i32 = 80;
        /// Windows counts an unseen border as part of the window.
        const BORDER: i32 = 12;
        let (x, y, width, height) = window;
        let across = |&(left, _, w, _): &Area| (x + width).min(left + w) - x.max(left);
        let reachable = screens
            .iter()
            // The title bar is what the window is moved by.
            .filter(|screen| {
                across(screen) >= VISIBLE && y >= screen.1 - BORDER && y <= screen.1 + screen.3 - VISIBLE
            })
            .max_by_key(|screen| across(screen));
        if let Some(&(left, top, w, h)) = reachable {
            if y + height <= top + h + BORDER && width <= w + 2 * BORDER {
                return None;
            }
            let (width, height) = (width.min(w), height.min(h));
            let x = if width == w { left } else { x };
            return Some((x, y.min(top + h - height).max(top), width, height));
        }
        let &(left, top, w, h) = screens.first()?;
        let (width, height) = (width.min(w), height.min(h));
        Some((left + (w - width) / 2, top + (h - height) / 2, width, height))
    }

    /// What windows may cover of a screen: all but the task bar.
    fn free(screen: &MonitorHandle) -> Area {
        #[cfg(windows)]
        {
            use slint::winit_030::winit::platform::windows::MonitorHandleExtWindows;
            use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            // SAFETY: the structure is ours and says how large it is.
            if unsafe { GetMonitorInfoW(HMONITOR(screen.hmonitor() as _), &mut info) }.as_bool() {
                let work = info.rcWork;
                return (work.left, work.top, work.right - work.left, work.bottom - work.top);
            }
        }
        (screen.position().x, screen.position().y, screen.size().width as i32, screen.size().height as i32)
    }

    /// Call before the window is shown.
    pub fn restore(window: &AppWindow, place: Option<Place>) {
        if let Some(place) = place.filter(|p| p.width >= 200.0 && p.height >= 200.0) {
            let handle = window.window();
            handle.set_size(LogicalSize::new(place.width, place.height));
            handle.set_position(PhysicalPosition::new(place.x, place.y));
            handle.set_maximized(place.maximized);
        }

        let weak = window.as_weak();
        let check = async move {
            let Some(window) = weak.upgrade() else { return };
            let Ok(native) = window.window().winit_window().await else { return };
            let (Ok(at), size, inner) = (native.outer_position(), native.outer_size(), native.inner_size())
            else {
                return;
            };
            let screens: Vec<Area> = native.available_monitors().map(|screen| free(&screen)).collect();
            let area = (at.x, at.y, size.width as i32, size.height as i32);
            if let Some((x, y, width, height)) = rescued(area, &screens).filter(|_| !native.is_maximized()) {
                // The size is set without the frame around it.
                let frame =
                    (size.width.saturating_sub(inner.width), size.height.saturating_sub(inner.height));
                let (width, height) =
                    ((width as u32).saturating_sub(frame.0), (height as u32).saturating_sub(frame.1));
                window.window().set_position(PhysicalPosition::new(x, y));
                window.window().set_size(slint::PhysicalSize::new(width, height));
            }
        };
        let _ = slint::spawn_local(check);
    }

    fn current(window: &AppWindow, last: Option<Place>) -> Option<Place> {
        let place = window.window().with_winit_window(|native| {
            if native.is_minimized() == Some(true) || native.fullscreen().is_some() {
                return last;
            }
            if native.is_maximized() {
                // Keep the size to go back to.
                return last.map(|place| Place { maximized: true, ..place });
            }
            let at = native.outer_position().ok()?;
            let size = native.inner_size().to_logical::<f32>(native.scale_factor());
            Some(Place { x: at.x, y: at.y, width: size.width, height: size.height, maximized: false })
        });
        place.flatten().or(last)
    }

    #[derive(Clone)]
    pub struct Keeper {
        timer: Rc<Timer>,
        window: slint::Weak<AppWindow>,
        state: Shared,
        last: Rc<RefCell<Option<Place>>>,
    }

    impl Keeper {
        pub fn new(window: &AppWindow, state: &Shared) -> Self {
            let last = Rc::new(RefCell::new(state.borrow().settings.window));
            Self { timer: Rc::default(), window: window.as_weak(), state: state.clone(), last }
        }

        /// The window was moved or resized; note it once that is over.
        pub fn changed(&self) {
            let this = self.clone();
            self.timer.start(TimerMode::SingleShot, Duration::from_millis(400), move || this.save());
        }

        pub fn save(&self) {
            let Some(window) = self.window.upgrade() else { return };
            let place = current(&window, *self.last.borrow());
            if place != *self.last.borrow() {
                *self.last.borrow_mut() = place;
                let mut state = self.state.borrow_mut();
                state.settings.window = place;
                let _ = state.settings.save();
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
pub use desktop::{Keeper, restore};

#[cfg(target_os = "android")]
pub fn restore(_window: &AppWindow, _place: Option<Place>) {}

#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct Keeper;

#[cfg(target_os = "android")]
impl Keeper {
    pub fn new(_window: &AppWindow, _state: &Shared) -> Self {
        Self
    }
    pub fn changed(&self) {}
    pub fn save(&self) {}
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::desktop::rescued;

    #[test]
    fn a_lost_window_comes_back() {
        let screens = [(0, 0, 1920, 1080), (1920, 0, 1920, 1080)];
        assert_eq!(rescued((100, 100, 900, 700), &screens), None);
        assert_eq!(rescued((2500, 40, 900, 700), &screens), None);
        assert_eq!(rescued((2500, 40, 900, 700), &screens[..1]), Some((510, 190, 900, 700)));
        assert_eq!(rescued((-32000, -32000, 2400, 700), &screens[..1]), Some((0, 190, 1920, 700)));
        assert_eq!(rescued((5, 5, 5, 5), &[]), None);
        // Its end is under the task bar, or it is larger than the screen.
        let small = [(0, 0, 1536, 824)];
        assert_eq!(rescued((100, 60, 1180, 780), &small), Some((100, 44, 1180, 780)));
        assert_eq!(rescued((100, 60, 1180, 900), &small), Some((100, 0, 1180, 824)));
        assert_eq!(rescued((-7, 0, 1550, 831), &small), None);
    }
}
