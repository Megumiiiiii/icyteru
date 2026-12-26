//! Files inside messages: thumbnails, opening and saving.

use std::{cell::RefCell, collections::HashSet, path::Path, rc::Rc, sync::Arc};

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

/// The file in the preview, kept until it closes.
pub struct Preview {
    name: String,
    bytes: Arc<Vec<u8>>,
}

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

pub fn pixels(image: image::DynamicImage) -> Pixels {
    let image = image.into_rgba8();
    Pixels::clone_from_slice(image.as_raw(), image.width(), image.height())
}

/// Crop to the middle and scale down so that the picture fills `width` x `height`.
pub fn cover(image: image::DynamicImage, width: u32, height: u32) -> image::DynamicImage {
    let (w, h) = (image.width().max(1), image.height().max(1));
    if w <= width && h <= height {
        return image;
    }
    let scale = (f64::from(width) / f64::from(w)).max(f64::from(height) / f64::from(h));
    let part = |target: u32, whole: u32| ((f64::from(target) / scale) as u32).clamp(1, whole);
    let (cut_w, cut_h) = (part(width, w), part(height, h));
    let cut = image.crop_imm((w - cut_w) / 2, (h - cut_h) / 2, cut_w, cut_h);
    if scale >= 1.0 { cut } else { cut.thumbnail_exact(width, height) }
}

/// The chat shows pictures 180 px high and 120 to 320 px wide.
fn thumbnail(bytes: &[u8], scale: f32) -> Option<Pixels> {
    let image = image::load_from_memory(bytes).ok()?;
    let width = (180.0 * image.width() as f32 / image.height().max(1) as f32).clamp(120.0, 320.0);
    Some(pixels(cover(image, (width * scale) as u32, (180.0 * scale) as u32)))
}

fn size_label(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// Beginning of a text file; `None` for anything else.
fn excerpt(bytes: &[u8]) -> Option<String> {
    const LIMIT: usize = 20_000;
    let head = &bytes[..bytes.len().min(LIMIT)];
    let valid = match std::str::from_utf8(head) {
        Ok(text) => text,
        // Only a character cut off by the limit is acceptable.
        Err(e) if e.error_len().is_none() && bytes.len() > LIMIT => {
            std::str::from_utf8(&head[..e.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let more = if bytes.len() > LIMIT { "\n…" } else { "" };
    (!valid.contains('\0') && !valid.trim().is_empty()).then(|| format!("{valid}{more}"))
}

/// Show a file over the chat, decoded off the UI thread.
pub fn preview(window: &AppWindow, name: String, bytes: Arc<Vec<u8>>, can_save: bool) {
    let weak = window.as_weak();
    let size = window.window().size();
    std::thread::spawn(move || {
        let image = image::load_from_memory(&bytes).ok();
        let mut detail = size_label(bytes.len());
        if let Some(image) = &image {
            detail = format!("{} × {}, {detail}", image.width(), image.height());
        }
        let picture = image.map(|image| {
            let large = image.width() > size.width || image.height() > size.height;
            pixels(if large { image.thumbnail(size.width.max(1), size.height.max(1)) } else { image })
        });
        let text = if picture.is_none() { excerpt(&bytes) } else { None };
        let viewable = image::guess_format(&bytes).is_ok();
        let _ = weak.upgrade_in_event_loop(move |window| {
            let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
            window.set_preview_name(name.as_str().into());
            window.set_preview_detail(detail.into());
            window.set_preview_has_picture(picture.is_some());
            window.set_preview_picture(picture.map(slint::Image::from_rgba8).unwrap_or_default());
            window.set_preview_text(text.unwrap_or_default().into());
            window.set_preview_can_open(viewable);
            window.set_preview_can_save(can_save);
            state.borrow_mut().preview = Some(Preview { name, bytes });
            window.set_preview_visible(true);
        });
    });
}

/// Ask where to save a file; downloads go to the Downloads folder by default.
fn pick_target(name: &str) -> Option<std::path::PathBuf> {
    let dialog = rfd::FileDialog::new().set_file_name(name);
    let dialog = match dirs::download_dir() {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    };
    dialog.save_file()
}

fn saved_note(target: &Path, saved: Result<(), String>) -> String {
    match saved {
        Ok(()) => format!("Saved to {}", target.display()),
        Err(error) => format!("Could not save that file: {error}"),
    }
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
        let scale = weak.unwrap().window().scale_factor();
        // Rows ask while they are being built, when the state may be in use.
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
            let key = path.to_string();
            let done: Fetched = Box::new(move |result| {
                let pixels = result.ok().and_then(|bytes| thumbnail(&bytes, scale));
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
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
        let done: Fetched = Box::new(move |result| match result {
            Ok(bytes) => {
                let show = move |window: AppWindow| preview(&window, name, Arc::new(bytes), true);
                let _ = weak.upgrade_in_event_loop(show);
            }
            Err(error) => notify(&weak, format!("Could not open that file: {error}")),
        });
        fetch(&shared, &tx, &path, done);
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_preview_close(move || {
        let window = weak.unwrap();
        window.set_preview_visible(false);
        // Nothing decoded outlives the preview.
        window.set_preview_picture(slint::Image::default());
        window.set_preview_text("".into());
        shared.borrow_mut().preview = None;
        window.invoke_focus_composer();
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_preview_open(move || {
        let state = shared.borrow();
        let Some(file) = &state.preview else { return };
        if let Err(error) = open_picture(&file.bytes) {
            weak.unwrap().set_notice(format!("Could not open that picture: {error}").into());
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_preview_save(move || {
        let file = shared.borrow().preview.as_ref().map(|file| (file.name.clone(), file.bytes.clone()));
        let Some((name, bytes)) = file else { return };
        if let Some(target) = pick_target(&name) {
            weak.unwrap().set_notice(saved_note(&target, write(&target, &bytes)).into());
        }
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_save_media(move |path, name| {
        let Some(target) = pick_target(&name) else { return };
        weak.unwrap().set_notice(format!("Saving {name}…").into());
        let weak = weak.clone();
        let done: Fetched = Box::new(move |result| {
            let saved = result.and_then(|bytes| write(&target, &bytes));
            notify(&weak, saved_note(&target, saved));
        });
        fetch(&shared, &tx, &path, done);
    });
}

fn write(target: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(target, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fill_their_frame() {
        let picture = |w, h| image::DynamicImage::new_rgb8(w, h);
        let size = |image: image::DynamicImage| (image.width(), image.height());
        assert_eq!(size(cover(picture(1920, 1080), 64, 64)), (64, 64));
        assert_eq!(size(cover(picture(32, 32), 64, 64)), (32, 32));
        assert_eq!(size(cover(picture(4000, 10), 320, 180)), (17, 10));
    }

    #[test]
    fn only_text_gets_a_text_preview() {
        assert_eq!(excerpt("halo ♡".as_bytes()).unwrap(), "halo ♡");
        assert!(excerpt(b"MZ\x90\0\xff").is_none());
        // The limit falls inside a character here.
        assert!(excerpt("a♡".repeat(9000).as_bytes()).unwrap().ends_with('…'));
    }
}
