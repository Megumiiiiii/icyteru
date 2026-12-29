//! What went wrong, kept on this computer until the user reports it.
//!
//! A crash counts only when the app itself wrote it down while it broke. Being
//! closed, updated, killed or switched off leaves nothing behind, so none of
//! those is ever mistaken for one.

use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use regex_lite::Regex;

/// One older file of the same size is kept as well.
const MOST: u64 = 512 * 1024;
const LINES: usize = 200;

static SEEN: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);
static ABOUT: OnceLock<String> = OnceLock::new();

pub fn folder() -> Option<PathBuf> {
    Some(crate::settings::home()?.join("logs"))
}

fn file(name: &str) -> Option<PathBuf> {
    Some(folder()?.join(name))
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Takes out what could tell who or what this is about.
pub fn clean(text: &str) -> String {
    static RULES: OnceLock<Vec<(Regex, &str)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        [
            (r"(?i)\bbearer\s+\S+", "<hidden>"),
            (r#"(?i)\b(password|passwd|token|secret|api[_-]?key|authorization|cookie)\b["']?\s*[:=]\s*\S+"#, "$1=<hidden>"),
            (r"[\w.+-]+@[\w-]+\.[\w.-]+", "<email>"),
            (r#"\b(https?|wss?)://[^\s"'<>)]+"#, "<address>"),
            (r#"\b[A-Za-z]:[\\/][^"'<>|:*?\n]*"#, "<path>"),
            (r#"(^|[\s"'(=])(~|/(home|Users|root|tmp|var|mnt|media|opt|srv|etc))/[^\s"'<>)]*"#, "$1<path>"),
            (r"[A-Za-z0-9_+=-]{24,}", "<hidden>"),
            (r"\b\d{1,3}(\.\d{1,3}){3}(:\d+)?\b", "<address>"),
        ]
        .into_iter()
        .map(|(rule, with)| (Regex::new(rule).expect("a fixed rule"), with))
        .collect()
    });
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for (rule, with) in rules {
        text = rule.replace_all(&text, *with).into_owned();
    }
    text.chars().take(300).collect()
}

/// Write down one event. What repeats is written at its 1st, 10th, 100th... time.
pub fn note(kind: &str, text: &str) {
    let line = format!("{kind}: {}", clean(text));
    let count = {
        let mut seen = SEEN.lock().unwrap_or_else(|broken| broken.into_inner());
        // Nothing is kept before `start`, for example in tests.
        let Some(seen) = seen.as_mut() else { return };
        if seen.len() > 500 {
            seen.clear();
        }
        let count = seen.entry(line.clone()).or_default();
        *count += 1;
        *count
    };
    if !10u32.pow(count.ilog10()).eq(&count) {
        return;
    }
    let times = if count > 1 { format!(" ({count} times)") } else { String::new() };
    let write = || -> Option<()> {
        let path = file("native.log")?;
        if fs::metadata(&path).is_ok_and(|info| info.len() > MOST) {
            let _ = fs::rename(&path, file("native.old.log")?);
        }
        let mut log = fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        writeln!(log, "{} {line}{times}", stamp()).ok()
    };
    write();
}

fn write_crash(what: &str) {
    if let Some(path) = file("crash.txt") {
        let about = ABOUT.get().map(String::as_str).unwrap_or("");
        let _ = fs::write(path, format!("{}\n{about}\n{what}\n", stamp()));
    }
}

/// Addresses as offsets into the program, which the symbols of the build explain.
#[cfg(windows)]
fn stack() -> String {
    use windows::Win32::System::{
        Diagnostics::Debug::RtlCaptureStackBackTrace, LibraryLoader::GetModuleHandleW,
    };
    let mut frames = [std::ptr::null_mut(); 48];
    let count = unsafe { RtlCaptureStackBackTrace(0, &mut frames, None) } as usize;
    let base = unsafe { GetModuleHandleW(None) }.map_or(0, |module| module.0 as usize);
    let offsets = frames[..count].iter().map(|frame| (*frame as usize).wrapping_sub(base));
    // Those of other modules mean nothing here.
    let own: Vec<String> = offsets.filter(|at| *at < 1 << 28).map(|at| format!("+{at:x}")).collect();
    format!("stack: {}", own.join(" "))
}

#[cfg(not(windows))]
fn stack() -> String {
    format!("stack:\n{}", std::backtrace::Backtrace::force_capture())
}

#[cfg(windows)]
unsafe extern "system" fn broke(
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
    if let Some(record) = record {
        let base = unsafe { GetModuleHandleW(None) }.map_or(0, |module| module.0 as usize);
        let at = (record.ExceptionAddress as usize).wrapping_sub(base);
        let what = format!("exception {:08x} at +{at:x}", record.ExceptionCode.0);
        write_crash(&what);
        // Looking at the stack can fail as well, so the rest is safe by now.
        write_crash(&format!("{what}\n{}", stack()));
    }
    // Let Windows go on with what it does for a broken program.
    0
}

/// From here on trouble is written down. Returns whether the app crashed since
/// this was last asked, so the user hears of each crash once.
pub fn start(renderer: &str) -> bool {
    let Some(folder) = folder() else { return false };
    let _ = fs::create_dir_all(&folder);
    *SEEN.lock().unwrap_or_else(|broken| broken.into_inner()) = Some(HashMap::new());
    let version = crate::update::VERSION.unwrap_or(env!("CARGO_PKG_VERSION"));
    let about =
        format!("Icyteru Native {version}, {}, drawing with {renderer}", crate::registry::system_version());
    let _ = ABOUT.set(about.clone());

    std::panic::set_hook(Box::new(|info| {
        let message = info.payload_as_str().unwrap_or("no message");
        let place = info.location().map(|at| format!("{}:{}", at.file(), at.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        eprintln!("panicked at {place}: {message}");
        write_crash(&format!("panic in thread {thread} at {place}: {}\n{}", clean(message), stack()));
    }));
    #[cfg(windows)]
    unsafe {
        windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(broke));
    }

    let crashed = fs::rename(folder.join("crash.txt"), folder.join("last-crash.txt")).is_ok();
    note("start", &about);
    if crashed {
        note("start", "the run before this one crashed");
    }
    watch();
    crashed
}

static BEAT: AtomicU64 = AtomicU64::new(0);

fn running() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The window is alive. Called every second from its own thread.
pub fn beat() {
    BEAT.store(running(), Ordering::Relaxed);
}

/// Notes when the window stops answering.
fn watch() {
    const LONG: u64 = 6_000;
    std::thread::spawn(|| {
        let mut stuck = None;
        let mut last = running();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = running();
            // This thread was held up too, so the whole computer slept.
            if now - last > 4_000 {
                beat();
                stuck = None;
            }
            last = now;
            let since = BEAT.load(Ordering::Relaxed);
            // Not before the window has started.
            if since == 0 {
                continue;
            }
            match stuck {
                None if now.saturating_sub(since) > LONG => {
                    stuck = Some(since);
                    note("window", "stopped answering");
                }
                Some(from) if since > from => {
                    note("window", &format!("answers again after {} s", (since - from) / 1000));
                    stuck = None;
                }
                _ => {}
            }
        }
    });
}

/// What a report says. It is shown before anything is sent.
pub fn compose(hermes: &str) -> String {
    let read = |name: &str| file(name).and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    let mut text = ABOUT.get().cloned().unwrap_or_default();
    if !hermes.is_empty() {
        text.push_str(&format!(", Hermes {hermes}"));
    }
    text.push_str(&format!("\nwritten {}, running for {} min", stamp(), running() / 60_000));
    if let Some(memory) = crate::registry::memory_in_use() {
        text.push_str(&format!(", {memory} MB in use"));
    }
    let crash = read("last-crash.txt");
    if !crash.is_empty() {
        text.push_str(&format!("\n\n== last crash\n{}", crash.trim()));
    }
    let log = read("native.old.log") + &read("native.log");
    let lines: Vec<&str> = log.lines().collect();
    text.push_str("\n\n== log\n");
    text.push_str(&lines[lines.len().saturating_sub(LINES)..].join("\n"));
    text
}

/// Lets an automated run break the app on purpose.
pub fn break_on_request() {
    let Some(how) = std::env::args().find_map(|arg| arg.strip_prefix("--break=").map(str::to_string)) else {
        return;
    };
    if !crate::settings::is_isolated() {
        return;
    }
    slint::Timer::single_shot(Duration::from_secs(3), move || match how.as_str() {
        "panic" => panic!("broken on purpose, token=abc C:\\Users\\someone\\secret plan.txt"),
        "thread" => drop(std::thread::spawn(|| panic!("a thread broken on purpose"))),
        "fault" => unsafe { std::ptr::null_mut::<u32>().wrapping_add(4).write_volatile(1) },
        "freeze" => std::thread::sleep(Duration::from_secs(9)),
        _ => {}
    });
}

pub fn wire(window: &crate::ui::AppWindow, state: &crate::app::Shared, crashed: bool) {
    use slint::ComponentHandle;

    use crate::{
        client::Command,
        ops::{Attachment, Draft},
    };

    window.set_crashed(crashed);
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_open_report(move || {
        let window = weak.unwrap();
        window.set_crashed(false);
        window.set_report_text(compose(&shared.borrow().view.version).into());
        window.set_report_open(true);
    });
    window.on_show_log(|| {
        #[cfg(not(target_os = "android"))]
        if let Some(folder) = folder() {
            let _ = open::that_detached(folder);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_send_report(move |note| {
        let window = weak.unwrap();
        // Exactly what was shown.
        let bytes = window.get_report_text().as_bytes().to_vec();
        let file = Attachment {
            name: "icyteru-native-report.txt".into(),
            mime: "text/plain".into(),
            bytes: std::sync::Arc::new(bytes),
        };
        let mut text = "Problem report from the Icyteru Native app.".to_string();
        if !note.trim().is_empty() {
            text.push_str(&format!("\n\n{}", note.trim()));
        }
        text.push_str("\n\nThe attached file is the app's own log. Tell me what went wrong and what can be done about it.");
        if let Some(commands) = &shared.borrow().commands {
            let _ = commands.send(Command::NewChat);
            let _ = commands.send(Command::Send(Draft { text, files: vec![file], ..Draft::default() }));
        }
        window.set_page("".into());
        window.set_report_open(false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_things_stay_out() {
        let cases = [
            ("session.cwd.set: unknown method", "session.cwd.set: unknown method"),
            ("cannot open C:\\Users\\meg\\Rencana rahasia.txt", "cannot open <path>"),
            ("No such file: /home/ubuntu/proyek/a.rs (os error 2)", "No such file: <path> (os error 2)"),
            ("get https://hermes.example.com/api?x=1 failed", "get <address> failed"),
            ("connect 158.220.113.78:443 refused", "connect <address> refused"),
            ("password: hunter2 wrong", "password=<hidden> wrong"),
            ("Authorization: Bearer abc.def", "Authorization=<hidden>"),
            ("the token expired", "the token expired"),
            (r"at C:\\Users\\meg\\secret plan.txt", "at <path>"),
            ("mail meg@example.com", "mail <email>"),
            ("session local-8f801786c1e464c1b9aa2911087201353d", "session <hidden>"),
            ("two\nlines", "two lines"),
        ];
        for (text, wanted) in cases {
            assert_eq!(clean(text), wanted);
        }
        assert_eq!(clean(&"a ".repeat(900)).chars().count(), 300);
    }
}
