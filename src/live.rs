//! Small programs a reply wrote in Slint, running inside the panel.
//!
//! Each runs in a second process of this app that has no window: it sends
//! pictures and gets the pointer and the keys. Whatever such a program does, a
//! crash or an endless loop, stays there, and closing it gives all of its
//! memory back.

use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command as Process, Stdio},
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use slint::{
    LogicalPosition, PhysicalSize, Rgb8Pixel, SharedPixelBuffer,
    platform::{
        Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

/// Makes a start of the app run one program and end with it.
const RUN: &str = "--run-artifact";
/// The least time between two pictures.
const FRAME: Duration = Duration::from_millis(33);
const PICTURE: u8 = b'P';
const TROUBLE: u8 = b'T';

pub type Picture = SharedPixelBuffer<Rgb8Pixel>;

/// The colours of the theme, by the names a program uses.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Look {
    pub background: String,
    pub ink: String,
    pub muted: String,
    pub line: String,
    pub card: String,
    pub accent: String,
    pub accent_ink: String,
    pub dark: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    /// In real pixels.
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Serialize, Deserialize)]
struct Start {
    source: String,
    look: Look,
    size: Size,
}

/// What the user does; places are in lengths of the program.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Act {
    Move(f32, f32),
    Press(f32, f32),
    Release(f32, f32),
    Wheel(f32, f32, f32),
    Leave,
    KeyDown(String),
    KeyUp(String),
    Resize(Size),
}

/// The program with the colours in front, all in one line of their own.
fn with_look(source: &str, look: &Look) -> String {
    let colours = [
        ("background", &look.background),
        ("ink", &look.ink),
        ("muted", &look.muted),
        ("line", &look.line),
        ("card", &look.card),
        ("accent", &look.accent),
        ("accent-ink", &look.accent_ink),
    ];
    let list: String =
        colours.iter().map(|(name, value)| format!("out property <color> {name}: {value}; ")).collect();
    format!("global Look {{ {list}}}\n{source}")
}

fn compile(start: &Start) -> Result<slint_interpreter::ComponentDefinition, String> {
    let mut compiler = slint_interpreter::Compiler::default();
    compiler.set_style(if start.look.dark { "fluent-dark" } else { "fluent-light" }.into());
    // It is one file. Nothing of this computer is read for it.
    compiler.set_file_loader(|path| {
        let error = std::io::Error::other(format!("{} cannot be imported here", path.display()));
        Box::pin(async move { Some(Err(error)) })
    });
    let source = with_look(&start.source, &start.look);
    let mut work = Box::pin(compiler.build_from_source(source, "artifact.slint".into()));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let result = loop {
        if let std::task::Poll::Ready(result) = work.as_mut().poll(&mut context) {
            break result;
        }
    };
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .take(6)
        .map(|d| {
            let (line, column) = d.line_column();
            format!("Line {}, column {column}: {}", line.saturating_sub(1).max(1), d.message())
        })
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    // The last one that is exported, as Slint itself takes it.
    let name = result.component_names().last().map(String::from).ok_or("Nothing in it is exported.")?;
    result.component(&name).ok_or_else(|| "It could not be started.".into())
}

struct Stage {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
}

impl Platform for Stage {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

fn send(kind: u8, size: (u32, u32), data: &[u8]) {
    let mut out = std::io::stdout().lock();
    let mut head = vec![kind];
    head.extend(size.0.to_le_bytes());
    head.extend(size.1.to_le_bytes());
    let sent = out.write_all(&head).and_then(|_| out.write_all(data)).and_then(|_| out.flush());
    if sent.is_err() {
        std::process::exit(0);
    }
}

/// For `main`: whether this start was only for a program, which has ended then.
pub fn hosted() -> bool {
    if std::env::args().nth(1).as_deref() != Some(RUN) {
        return false;
    }
    host();
    true
}

/// The same for Android, where another program opens this library (android/host.c).
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "C" fn icyteru_host() {
    host();
}

fn host() {
    let mut input = BufReader::new(std::io::stdin());
    let mut line = String::new();
    let start = input.read_line(&mut line).ok().and_then(|_| serde_json::from_str::<Start>(&line).ok());
    let Some(start) = start else { return };
    let (tx, acts) = mpsc::channel();
    std::thread::spawn(move || {
        for line in input.lines().map_while(Result::ok) {
            if let Ok(act) = serde_json::from_str::<Act>(&line) {
                let _ = tx.send(act);
            }
        }
        // The app is gone or done with it, whatever the program is busy with.
        std::process::exit(0);
    });
    if let Err(error) = perform(&start, &acts) {
        send(TROUBLE, (error.len() as u32, 0), error.as_bytes());
    }
}

fn perform(start: &Start, acts: &mpsc::Receiver<Act>) -> Result<(), String> {
    use slint_interpreter::ComponentHandle;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let stage = Stage { window: window.clone(), start: Instant::now() };
    slint::platform::set_platform(Box::new(stage)).map_err(|error| error.to_string())?;
    crate::fonts::complete();
    let program = compile(start)?.create().map_err(|error| error.to_string())?;
    let resize = |size: Size| {
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: size.scale });
        window.set_size(PhysicalSize::new(size.width, size.height));
    };
    resize(start.size);
    program.show().map_err(|error| error.to_string())?;
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    resize(start.size);
    let mut picture = Picture::new(start.size.width, start.size.height);
    let mut next = Instant::now();
    loop {
        slint::platform::update_timers_and_animations();
        if Instant::now() >= next {
            let size = window.size();
            if (size.width, size.height) != (picture.width(), picture.height()) {
                picture = Picture::new(size.width, size.height);
                window.request_redraw();
            }
            let drawn = window.draw_if_needed(|renderer| {
                let stride = picture.width() as usize;
                renderer.render(picture.make_mut_slice(), stride);
            });
            if drawn {
                next = Instant::now() + FRAME;
                send(PICTURE, (picture.width(), picture.height()), picture.as_bytes());
            }
        }
        let idle = if window.has_active_animations() { FRAME } else { Duration::from_millis(250) };
        let timer = slint::platform::duration_until_next_timer_update().unwrap_or(idle);
        // A picture held back by the frame limit must not wait for the next act.
        let held = next.saturating_duration_since(Instant::now());
        let wait = if held.is_zero() { idle.min(timer) } else { idle.min(timer).min(held) };
        let wait = wait.max(Duration::from_millis(1));
        let Ok(first) = acts.recv_timeout(wait) else { continue };
        for act in std::iter::once(first).chain(acts.try_iter()) {
            let at = LogicalPosition::new;
            let button = PointerEventButton::Left;
            window.dispatch_event(match act {
                Act::Move(x, y) => WindowEvent::PointerMoved { position: at(x, y) },
                Act::Press(x, y) => WindowEvent::PointerPressed { position: at(x, y), button },
                Act::Release(x, y) => WindowEvent::PointerReleased { position: at(x, y), button },
                Act::Wheel(x, y, delta_y) => {
                    WindowEvent::PointerScrolled { position: at(x, y), delta_x: 0.0, delta_y }
                }
                Act::Leave => WindowEvent::PointerExited,
                Act::KeyDown(text) => WindowEvent::KeyPressed { text: text.into() },
                Act::KeyUp(text) => WindowEvent::KeyReleased { text: text.into() },
                Act::Resize(size) => {
                    resize(size);
                    continue;
                }
            });
        }
    }
}

/// What came from a program.
pub enum News {
    Picture(Picture),
    /// It has mistakes, or it ended by itself.
    Trouble(String),
}

/// A running program; it ends with this.
pub struct Program {
    child: Child,
    input: Option<ChildStdin>,
    /// The newest picture, until it is taken.
    fresh: Arc<Mutex<Option<News>>>,
}

impl Program {
    /// `wake` is called, off the UI thread, when there is something to take.
    pub fn start(
        source: &str,
        look: Look,
        size: Size,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let failed = |error: std::io::Error| error.to_string();
        #[cfg(target_os = "android")]
        let mut process = crate::android::host()?;
        #[cfg(not(target_os = "android"))]
        let mut process = {
            let mut process = Process::new(std::env::current_exe().map_err(failed)?);
            process.arg(RUN);
            process
        };
        process.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            process.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = process.spawn().map_err(failed)?;
        let output = child.stdout.take().ok_or("It has no output.")?;
        let mut program = Self { input: child.stdin.take(), child, fresh: Default::default() };
        program.tell(&Start { source: source.into(), look, size });
        let fresh = program.fresh.clone();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let news = read(&mut output);
                let last = !matches!(news, News::Picture(_));
                // Only the newest one counts; the UI may be slower than the program.
                let waiting = fresh.lock().unwrap().replace(news).is_some();
                if !waiting {
                    wake();
                }
                if last {
                    return;
                }
            }
        });
        Ok(program)
    }

    fn tell(&mut self, what: &impl Serialize) {
        let Some(input) = &mut self.input else { return };
        let Ok(mut line) = serde_json::to_vec(what) else { return };
        line.push(b'\n');
        if input.write_all(&line).and_then(|_| input.flush()).is_err() {
            self.input = None;
        }
    }

    pub fn act(&mut self, act: &Act) {
        self.tell(act);
    }

    pub fn take(&self) -> Option<News> {
        self.fresh.lock().unwrap().take()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read(output: &mut impl Read) -> News {
    let ended = || News::Trouble("The program ended by itself.".into());
    let mut head = [0; 9];
    if output.read_exact(&mut head).is_err() {
        return ended();
    }
    let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (width, height) = (number(1), number(5));
    if width > 10_000 || height > 10_000 {
        return ended();
    }
    if head[0] == PICTURE {
        let mut picture = Picture::new(width, height);
        return match output.read_exact(picture.make_mut_bytes()) {
            Ok(()) => News::Picture(picture),
            Err(_) => ended(),
        };
    }
    let mut text = vec![0; width as usize];
    match output.read_exact(&mut text) {
        Ok(()) => News::Trouble(String::from_utf8_lossy(&text).into_owned()),
        Err(_) => ended(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(source: &str) -> Start {
        let hex = String::from("#102030");
        let look = Look {
            background: hex.clone(),
            ink: hex.clone(),
            muted: hex.clone(),
            line: hex.clone(),
            card: hex.clone(),
            accent: hex.clone(),
            accent_ink: hex,
            dark: true,
        };
        Start { source: source.into(), look, size: Size { width: 100, height: 80, scale: 1.0 } }
    }

    #[test]
    fn mistakes_are_told_with_their_line() {
        let good = "import { Button } from \"std-widgets.slint\";\nexport component A inherits Window { background: Look.accent; Button { text: \"a\"; } }";
        assert!(compile(&start(good)).is_ok());
        let error =
            compile(&start("export component A inherits Window {\n  Text { txt: \"a\"; }\n}")).err().unwrap();
        assert!(error.starts_with("Line 2, "), "{error}");
        let error =
            compile(&start("import { X } from \"/etc/passwd.slint\";\nexport component A inherits X { }"))
                .err()
                .unwrap();
        assert!(error.contains("import"), "{error}");
        assert!(compile(&start("// nothing")).is_err());
    }
}
