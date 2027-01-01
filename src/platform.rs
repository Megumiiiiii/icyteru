//! The winit backend, with one addition: a copy can be caught on its way to the
//! clipboard. Slint gives out selected text no other way.
//! On Android, Slint uses `backend-android-activity-06` initialized in `android_main`.

use std::cell::RefCell;

thread_local!(static CAUGHT: RefCell<Option<String>> = const { RefCell::new(None) });

/// Keyboards on phones hold the word being typed back until it is finished, and
/// a text field has it apart from its text. Whoever presses a button means it too.
pub fn commit_composition(window: &slint::Window) {
    use i_slint_core::{
        input::{InternalKeyEvent, KeyEvent, KeyEventType},
        items::TextInput,
        platform::WindowEvent,
        window::WindowInner,
    };
    let focused = WindowInner::from_pub(window).focus_item.borrow().upgrade();
    let Some(input) = focused.and_then(|item| item.downcast::<TextInput>()) else { return };
    let input = input.as_pin_ref();
    let word = input.preedit_text();
    if word.is_empty() {
        return;
    }
    let mut text = input.text().to_string();
    let at = text.floor_char_boundary((input.cursor_position_byte_offset().max(0) as usize).min(text.len()));
    text.insert_str(at, &word);
    let end = Some((at + word.len()) as i32);
    let mut key_event = KeyEvent::default();
    key_event.text = text.into();
    window.dispatch_event(WindowEvent::internal(InternalKeyEvent {
        event_type: KeyEventType::CommitComposition,
        replacement_range: Some(i32::MIN..i32::MAX),
        cursor_position: end,
        anchor_position: end,
        key_event,
        ..Default::default()
    }));
}

/// Measure all text again.
///
/// A renderer that lost its surface has thrown its text layouts away, and with
/// them the note of what depends on them: in Slint 1.19 a height worked out
/// before stays as it is whatever is written later. The scale does reach it.
pub fn measure_again(window: &slint::Window) {
    let scale = window.scale_factor();
    for scale_factor in [scale * 1.001, scale] {
        window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
    }
}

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

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use std::{
        rc::Rc,
        time::{Duration, Instant},
    };

    use futures_util::FutureExt;
    use i_slint_core::{
        input::{InternalKeyEvent, KeyEvent, KeyEventType, TouchPhase},
        lengths::LogicalPoint,
        platform::{InternalEvent, WindowEvent},
    };
    use slint::platform::{
        Platform, PlatformError, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };
    use slint_interpreter::{Compiler, ComponentHandle, ComponentInstance, Value};

    struct Phone(Rc<MinimalSoftwareWindow>, Instant);

    impl Platform for Phone {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.1.elapsed()
        }
    }

    /// Runs this source in the style that Android gets.
    fn show(source: &str) -> (Rc<MinimalSoftwareWindow>, ComponentInstance) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        slint::platform::set_platform(Box::new(Phone(window.clone(), Instant::now()))).unwrap();
        crate::fonts::complete();
        let mut compiler = Compiler::default();
        compiler.set_style("material".into());
        let compiled = compiler.build_from_source(source.into(), Default::default()).now_or_never().unwrap();
        let problems: Vec<_> = compiled.diagnostics().map(|d| d.to_string()).collect();
        let program = compiled.component("Test").unwrap_or_else(|| panic!("{problems:?}"));
        let program = program.create().unwrap();
        window.set_size(slint::PhysicalSize::new(300, 200));
        program.show().unwrap();
        (window, program)
    }

    fn touch(window: &MinimalSoftwareWindow, phase: TouchPhase, x: f32, y: f32) {
        window.dispatch_event(WindowEvent::internal(InternalEvent::Touch {
            id: 0,
            position: LogicalPoint::new(x, y),
            phase,
            event_time: None,
            history: Default::default(),
        }));
    }

    /// Where a finger that moved from 50 to 200 left a slider on a page.
    fn slide(width: &str) -> f64 {
        let source = format!(
            "import {{ ScrollView }} from \"std-widgets.slint\";
            export component Test inherits Window {{
                out property <length> at;
                ScrollView {{
                    width: 300px; height: 200px;
                    content-width: {width}; content-height: 900px;
                    TouchArea {{ y: 0px; height: 60px; moved => {{ if self.pressed {{ root.at = self.mouse-x; }} }} }}
                }}
            }}"
        );
        let (window, program) = show(&source);
        touch(&window, TouchPhase::Started, 50.0, 30.0);
        for step in 0..=30 {
            std::thread::sleep(Duration::from_millis(8));
            slint::platform::update_timers_and_animations();
            touch(&window, TouchPhase::Moved, 50.0 + 5.0 * step as f32, 30.0);
        }
        touch(&window, TouchPhase::Ended, 200.0, 30.0);
        match program.get_property("at") {
            Ok(Value::Number(at)) => at,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_finger_moves_a_slider_on_a_page() {
        assert_eq!(slide("self.visible-width"), 200.0);
    }

    #[test]
    fn a_page_wider_than_seen_takes_the_finger_away() {
        assert!(slide("self.width") < 200.0, "then the page may say `self.width` again");
    }

    #[test]
    fn a_pressed_button_gets_the_word_being_typed() {
        let (window, program) = show(
            "export component Test inherits Window {
                in-out property <string> text <=> input.text;
                out property <string> word: input.preedit-text;
                out property <int> edits;
                init => { input.focus(); }
                input := TextInput { edited => { root.edits += 1; } }
            }",
        );
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let type_word = |text: &str, word: &str| {
            let mut key_event = KeyEvent::default();
            key_event.text = text.into();
            window.dispatch_event(WindowEvent::internal(InternalKeyEvent {
                event_type: KeyEventType::UpdateComposition,
                preedit_text: word.into(),
                preedit_selection: Some(0..word.len() as i32),
                replacement_range: Some(i32::MIN..i32::MAX),
                cursor_position: Some(text.len() as i32),
                anchor_position: Some(text.len() as i32),
                key_event,
                ..Default::default()
            }));
        };
        let read = |name: &str| match program.get_property(name) {
            Ok(Value::String(text)) => text.to_string(),
            other => panic!("{other:?}"),
        };
        type_word("halo ", "sayang♡");
        assert_eq!((read("text"), read("word")), ("halo ".into(), "sayang♡".into()));
        super::commit_composition(window.window());
        assert_eq!((read("text"), read("word")), ("halo sayang♡".into(), String::new()));
        // Nothing is held back now, so nothing happens.
        super::commit_composition(window.window());
        assert_eq!(read("text"), "halo sayang♡");
    }
}
