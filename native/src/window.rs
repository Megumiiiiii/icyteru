//! Remembers where the window was, across restarts.

use std::{cell::RefCell, rc::Rc, time::Duration};

use serde::{Deserialize, Serialize};
use slint::{
    ComponentHandle, LogicalSize, PhysicalPosition, Timer, TimerMode, winit_030::WinitWindowAccessor,
};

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

/// A rectangle in physical pixels: left, top, width, height.
type Area = (i32, i32, i32, i32);

/// Moves a window that ended up outside every screen, for example because one
/// was unplugged, onto the first screen. `None` when it can stay.
fn rescued(window: Area, screens: &[Area]) -> Option<Area> {
    const VISIBLE: i32 = 80;
    let (x, y, width, height) = window;
    let reachable = screens.iter().any(|&(left, top, w, h)| {
        let across = (x + width).min(left + w) - x.max(left);
        // The title bar is what the window is moved by.
        across >= VISIBLE && y >= top - 8 && y <= top + h - VISIBLE
    });
    let &(left, top, w, h) = screens.first().filter(|_| !reachable)?;
    let (width, height) = (width.min(w), height.min(h));
    Some((left + (w - width) / 2, top + (h - height) / 2, width, height))
}

/// Call before the window is shown.
pub fn restore(window: &AppWindow, place: Option<Place>) {
    let Some(place) = place.filter(|p| p.width >= 200.0 && p.height >= 200.0) else { return };
    let handle = window.window();
    handle.set_size(LogicalSize::new(place.width, place.height));
    handle.set_position(PhysicalPosition::new(place.x, place.y));
    handle.set_maximized(place.maximized);

    let weak = window.as_weak();
    let check = async move {
        let Some(window) = weak.upgrade() else { return };
        let Ok(native) = window.window().winit_window().await else { return };
        let (Ok(at), size) = (native.outer_position(), native.inner_size()) else { return };
        let screens: Vec<Area> = native
            .available_monitors()
            .map(|m| (m.position().x, m.position().y, m.size().width as i32, m.size().height as i32))
            .collect();
        let area = (at.x, at.y, size.width as i32, size.height as i32);
        if let Some((x, y, width, height)) = rescued(area, &screens).filter(|_| !native.is_maximized()) {
            window.window().set_position(PhysicalPosition::new(x, y));
            window.window().set_size(slint::PhysicalSize::new(width as u32, height as u32));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_window_comes_back() {
        let screens = [(0, 0, 1920, 1080), (1920, 0, 1920, 1080)];
        assert_eq!(rescued((100, 100, 900, 700), &screens), None);
        assert_eq!(rescued((2500, 40, 900, 700), &screens), None);
        assert_eq!(rescued((2500, 40, 900, 700), &screens[..1]), Some((510, 190, 900, 700)));
        assert_eq!(rescued((-32000, -32000, 2400, 700), &screens[..1]), Some((0, 190, 1920, 700)));
        assert_eq!(rescued((5, 5, 5, 5), &[]), None);
    }
}
