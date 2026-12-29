//! The winit backend, with one addition: a copy can be caught on its way to the
//! clipboard. Slint gives out selected text no other way.
//! On Android, Slint uses `backend-android-activity-06` initialized in `android_main`.

use std::cell::RefCell;

thread_local!(static CAUGHT: RefCell<Option<String>> = const { RefCell::new(None) });

/// Copies made until `caught` is called stay out of the clipboard.
pub fn catch_copy() {
    CAUGHT.with(|slot| *slot.borrow_mut() = Some(String::new()));
}

/// The text copied since `catch_copy`; empty when nothing was.
pub fn caught() -> String {
    CAUGHT.with(|slot| slot.borrow_mut().take()).unwrap_or_default()
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::{rc::Rc, time::Duration};

    use i_slint_backend_winit::Backend;
    use i_slint_core::{InternalToken, SlintContextWeak};
    use slint::platform::{Clipboard, EventLoopProxy, Platform, PlatformError, WindowAdapter};

    use super::CAUGHT;

    struct Winit(Backend);

    pub fn start(renderer: &str) -> Result<(), String> {
        let backend = Backend::builder().with_renderer_name(renderer).build().map_err(|e| e.to_string())?;
        slint::platform::set_platform(Box::new(Winit(backend))).map_err(|e| e.to_string())
    }

    impl Platform for Winit {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            self.0.create_window_adapter()
        }
        fn run_event_loop(&self) -> Result<(), PlatformError> {
            self.0.run_event_loop()
        }
        fn bind_context(&self, context: SlintContextWeak, token: InternalToken) {
            self.0.bind_context(context, token);
        }
        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            self.0.new_event_loop_proxy()
        }
        fn duration_since_start(&self) -> Duration {
            self.0.duration_since_start()
        }
        fn click_interval(&self) -> Duration {
            self.0.click_interval()
        }
        fn cursor_flash_cycle(&self) -> Duration {
            self.0.cursor_flash_cycle()
        }
        fn set_clipboard_text(&self, text: &str, clipboard: Clipboard) {
            let catching = CAUGHT.with(|slot| {
                let mut slot = slot.borrow_mut();
                slot.as_mut().map(|caught| *caught = text.to_string()).is_some()
            });
            if !catching {
                self.0.set_clipboard_text(&crate::code::unspaced(text), clipboard);
            }
        }
        fn clipboard_text(&self, clipboard: Clipboard) -> Option<String> {
            self.0.clipboard_text(clipboard)
        }
        fn debug_log(&self, arguments: std::fmt::Arguments) {
            self.0.debug_log(arguments);
        }
        fn open_url(&self, url: &str) -> Result<(), PlatformError> {
            self.0.open_url(url)
        }
    }
}

#[cfg(not(target_os = "android"))]
pub use desktop::start;

#[cfg(target_os = "android")]
pub fn start(_renderer: &str) -> Result<(), String> {
    Ok(())
}
