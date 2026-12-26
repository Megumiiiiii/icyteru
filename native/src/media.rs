//! Files inside messages: thumbnails, opening and saving.

use std::{cell::RefCell, collections::HashSet, path::Path, rc::Rc};

use slint::ComponentHandle;
use tokio::sync::mpsc;

use crate::{
    app::State,
    client::{Command, Fetched},
    ui::AppWindow,
};

type Shared = Rc<RefCell<State>>;
type Commands = mpsc::UnboundedSender<Command>;
type Pixels = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

// Results arrive on other threads; the state they update lives on this one.
thread_local!(static STATE: RefCell<Option<Shared>> = const { RefCell::new(None) });

/// Get a file from the message that still holds it, or from the gateway.
fn fetch(state: &Shared, commands: &Commands, path: &str, done: Fetched) {
    let state = state.borrow();
    let mut files = state.view.messages.iter().flat_map(|m| m.media.iter());
    match files.find(|m| m.path == path).and_then(|m| m.bytes.clone()) {
        Some(bytes) => drop(std::thread::spawn(move || done(Ok(bytes.to_vec())))),
        None => drop(commands.send(Command::Fetch(path.to_string(), done))),
    }
}

fn thumbnail(bytes: &[u8]) -> Option<Pixels> {
    let image = image::load_from_memory(bytes).ok()?;
    let image = if image.width() > 720 || image.height() > 400 { image.thumbnail(720, 400) } else { image };
    let image = image.into_rgba8();
    Some(Pixels::clone_from_slice(image.as_raw(), image.width(), image.height()))
}

fn notify(window: &slint::Weak<AppWindow>, text: String) {
    let _ = window.upgrade_in_event_loop(move |window| window.set_notice(text.into()));
}

/// Show a picture in the system viewer. Only decoded picture formats get here,
/// under a name of our own, so a file can never start a program.
fn open_picture(bytes: &[u8]) -> Result<(), String> {
    let format = image::guess_format(bytes).map_err(|_| "That file is not a picture.".to_string())?;
    let extension = format.extensions_str().first().copied().unwrap_or("png");
    let folder = std::env::temp_dir().join("icyteru-native");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(format!("picture-{}.{extension}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    open::that_detached(&path).map_err(|e| e.to_string())
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &Commands) {
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
    let loading = Rc::new(RefCell::new(HashSet::<String>::new()));
    thread_local!(static LOADING: RefCell<Option<Rc<RefCell<HashSet<String>>>>> = const { RefCell::new(None) });
    LOADING.with(|slot| *slot.borrow_mut() = Some(loading.clone()));

    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_load_media(move |path| {
        if !loading.borrow_mut().insert(path.to_string()) {
            return;
        }
        let (weak, tx) = (weak.clone(), tx.clone());
        // Rows ask while they are being built, when the state may be in use.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
            let key = path.to_string();
            let done: Fetched = Box::new(move |result| {
                let pixels = result.ok().and_then(|bytes| thumbnail(&bytes));
                let _ = weak.upgrade_in_event_loop(move |_| {
                    LOADING.with(|slot| {
                        if let Some(loading) = slot.borrow().as_ref() {
                            loading.borrow_mut().remove(&key);
                        }
                    });
                    if let Some(state) = STATE.with(|slot| slot.borrow().clone()) {
                        let picture = pixels.map(slint::Image::from_rgba8);
                        state.borrow_mut().rows.show_picture(&key, picture);
                    }
                });
            });
            fetch(&state, &tx, &path, done);
        });
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_open_media(move |path| {
        let weak = weak.clone();
        let done: Fetched = Box::new(move |result| {
            if let Err(error) = result.and_then(|bytes| open_picture(&bytes)) {
                notify(&weak, format!("Could not open that picture: {error}"));
            }
        });
        fetch(&shared, &tx, &path, done);
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_save_media(move |path, name| {
        let dialog = rfd::FileDialog::new().set_file_name(name.as_str());
        let dialog = match dirs::download_dir() {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        };
        let Some(target) = dialog.save_file() else { return };
        weak.unwrap().set_notice(format!("Saving {name}…").into());
        let weak = weak.clone();
        let done: Fetched = Box::new(move |result| {
            let saved = result.and_then(|bytes| write(&target, &bytes));
            notify(
                &weak,
                match saved {
                    Ok(()) => format!("Saved to {}", target.display()),
                    Err(error) => format!("Could not save that file: {error}"),
                },
            );
        });
        fetch(&shared, &tx, &path, done);
    });
}

fn write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(target, bytes).map_err(|e| e.to_string())
}
