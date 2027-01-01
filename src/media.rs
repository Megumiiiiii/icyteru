//! Files inside messages: thumbnails, opening and saving.

use std::{cell::RefCell, collections::HashSet, path::Path, rc::Rc, sync::Arc, time::Duration};

use slint::ComponentHandle;
use tokio::sync::mpsc;

use crate::{
    app::State,
    client::{Command, Fetched},
    player::{Player, Update},
    ui::AppWindow,
};

type Shared = Rc<RefCell<State>>;
type Commands = mpsc::UnboundedSender<Command>;
type Pixels = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

/// The file in the preview, kept until it closes.
pub struct Preview {
    name: String,
    /// Empty for a file that is played: its player holds it on disk.
    bytes: Arc<Vec<u8>>,
}

/// The only places outside of the gateway pictures are loaded from.
pub const SITE_ICONS: &str = "https://www.google.com/s2/favicons?sz=32&domain=";
pub const VIDEO_THUMBS: &str = "https://i.ytimg.com/vi/";

/// Counts previews, so a slow download cannot open over a later one.
fn turn() -> u64 {
    thread_local!(static TURN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    TURN.with(|turn| {
        turn.set(turn.get() + 1);
        turn.get()
    })
}

/// Formats handed to the system's decoders, by the endings they are known under.
pub fn is_playable(name: &str) -> bool {
    const ENDINGS: [&str; 13] =
        ["mp4", "m4v", "mov", "webm", "mkv", "avi", "mp3", "m4a", "aac", "wav", "ogg", "opus", "flac"];
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase());
    ending.is_some_and(|ending| ENDINGS.contains(&ending.as_str()))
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

fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let hours = if hours > 0 { format!("{hours}:{minutes:02}") } else { minutes.to_string() };
    format!("{hours}:{:02}", seconds % 60)
}

/// Clear the preview for the next file, which may still be on its way.
fn begin(window: &AppWindow, name: &str) {
    if let Some(state) = STATE.with(|slot| slot.borrow().clone()) {
        let mut state = state.borrow_mut();
        (state.preview, state.player) = (None, None);
    }
    window.set_preview_name(name.into());
    window.set_preview_detail("Loading…".into());
    window.set_preview_has_picture(false);
    window.set_preview_picture(slint::Image::default());
    window.set_preview_text("".into());
    window.set_preview_can_open(false);
    window.set_preview_can_save(false);
    window.set_preview_playable(false);
    window.set_preview_loading(true);
    window.set_preview_visible(true);
}

fn play(
    window: &AppWindow,
    state: &Shared,
    name: String,
    bytes: &[u8],
    can_save: bool,
) -> Result<(), String> {
    let folder = std::env::temp_dir().join("icyteru-native");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    // The decoder goes by the ending; the rest of the name is ours.
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase()).unwrap_or_default();
    let path = folder.join(format!("play-{}.{ending}", uuid::Uuid::new_v4().simple()));
    write(&path, bytes)?;

    let size = size_label(bytes.len());
    let volume = state.borrow().settings.volume;
    window.set_preview_detail(size.as_str().into());
    window.set_preview_playable(true);
    window.set_preview_can_save(can_save);
    window.set_player_note("".into());
    window.set_player_video(false);
    window.set_player_playing(false);
    window.set_player_time("0:00".into());
    window.set_player_progress(0.0);
    window.set_player_volume(volume);

    let scale = window.window().scale_factor();
    let limit = ((720.0 * scale) as u32, (480.0 * scale) as u32);
    let weak = window.as_weak();
    let total = std::sync::Mutex::new(Duration::ZERO);
    let id = window.get_player_id() + 1;
    window.set_player_id(id);
    let player = Player::start(path, limit, volume, move |update| {
        if let Update::Ready { duration, .. } = &update {
            *total.lock().unwrap() = *duration;
        }
        let (total, size) = (*total.lock().unwrap(), size.clone());
        let _ = weak.upgrade_in_event_loop(move |window| {
            // Late news of a player that was closed.
            if window.get_player_id() != id {
                return;
            }
            match update {
                Update::Ready { duration, video } => {
                    window.set_player_video(video);
                    window.set_preview_detail(format!("{}, {size}", clock(duration)).into());
                    window.set_player_total(clock(duration).into());
                    window.set_player_seconds(duration.as_secs_f32());
                }
                Update::Failed(error) => window.set_player_note(error.into()),
                Update::Frame(frame) => {
                    window.set_preview_picture(slint::Image::from_rgb8(frame));
                }
                Update::Position(at) => {
                    window.set_player_time(clock(at).into());
                    window.set_player_progress(at.as_secs_f32() / total.as_secs_f32().max(0.001));
                }
                Update::Playing(playing) => window.set_player_playing(playing),
            }
        });
    });
    let mut state = state.borrow_mut();
    state.player = Some(player);
    state.preview = Some(Preview { name, bytes: Arc::default() });
    Ok(())
}

/// Show a file over the chat, decoded off the UI thread.
pub fn preview(window: &AppWindow, name: String, bytes: Arc<Vec<u8>>, can_save: bool) {
    begin(window, &name);
    let turn = turn();
    window.set_preview_turn(turn as i32);
    if is_playable(&name) {
        window.set_preview_loading(false);
        let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
        if let Err(error) = play(window, &state, name, &bytes, can_save) {
            window.set_preview_detail(error.into());
        }
        return;
    }
    let weak = window.as_weak();
    let size = window.window().size();
    std::thread::spawn(move || {
        let image = image::load_from_memory(&bytes).ok();
        let mut detail = size_label(bytes.len());
        if let Some(image) = &image {
            detail = format!("{} × {}, {detail}", image.width(), image.height());
        }
        let picture = image.map(|image| {
            // More than fits, for zooming in.
            let most = size.width.max(size.height).saturating_mul(2).clamp(1, 4096);
            let large = image.width() > most || image.height() > most;
            pixels(if large { image.thumbnail(most, most) } else { image })
        });
        let text = if picture.is_none() { excerpt(&bytes) } else { None };
        let viewable = image::guess_format(&bytes).is_ok();
        let _ = weak.upgrade_in_event_loop(move |window| {
            let Some(state) = STATE.with(|slot| slot.borrow().clone()) else { return };
            if window.get_preview_turn() != turn as i32 {
                return;
            }
            window.set_preview_loading(false);
            window.set_preview_detail(detail.into());
            window.set_preview_has_picture(picture.is_some());
            window.set_preview_picture(picture.map(slint::Image::from_rgba8).unwrap_or_default());
            window.set_preview_text(text.unwrap_or_default().into());
            window.set_preview_can_open(viewable);
            window.set_preview_can_save(can_save);
            state.borrow_mut().preview = Some(Preview { name, bytes });
        });
    });
}

/// Ask where to save a file; downloads go to the Downloads folder by default.
pub fn pick_target(name: &str) -> Option<std::path::PathBuf> {
    #[cfg(not(target_os = "android"))]
    {
        let dialog = rfd::FileDialog::new().set_file_name(name);
        let dialog = match dirs::download_dir() {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        };
        dialog.save_file()
    }
    #[cfg(target_os = "android")]
    {
        // On the way to the Downloads of the phone; see `saved_note`.
        let folder = std::env::temp_dir().join("saving");
        let _ = std::fs::create_dir_all(&folder);
        Some(folder.join(name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")))
    }
}

/// The last step of every save.
pub fn saved_note(target: &Path, saved: Result<(), String>) -> String {
    #[cfg(target_os = "android")]
    return match saved.and_then(|()| crate::android::publish(target)) {
        Ok(()) => format!("Saved to Downloads: {}", target.file_name().unwrap_or_default().to_string_lossy()),
        Err(error) => format!("Could not save that file: {error}"),
    };
    #[cfg(not(target_os = "android"))]
    match saved {
        Ok(()) => format!("Saved to {}", target.display()),
        Err(error) => format!("Could not save that file: {error}"),
    }
}

pub fn notify(window: &slint::Weak<AppWindow>, text: String) {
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
    #[cfg(not(target_os = "android"))]
    {
        open::that_detached(&path).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    {
        crate::android::open_file(&path, format.to_mime_type())
    }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &Commands) {
    STATE.with(|slot| *slot.borrow_mut() = Some(state.clone()));
    // Left behind when the app was killed while playing.
    let folder = std::env::temp_dir().join("icyteru-native");
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().starts_with("play-") {
            let _ = std::fs::remove_file(file.path());
        }
    }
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
                        let mut state = state.borrow_mut();
                        state.inspector.show_picture(&key, picture.clone());
                        state.rows.show_picture(&key, picture);
                    }
                });
            });
            fetch(&state, &tx, &path, done);
        });
    });

    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_open_media(move |path| {
        let window = weak.unwrap();
        let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
        begin(&window, &name);
        let turn = turn();
        window.set_preview_turn(turn as i32);
        let weak = weak.clone();
        let done: Fetched = Box::new(move |result| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                // Closed, or another file was opened, while this one was loading.
                if window.get_preview_turn() != turn as i32 {
                    return;
                }
                match result {
                    Ok(bytes) => preview(&window, name, Arc::new(bytes), true),
                    Err(error) => {
                        window.set_preview_loading(false);
                        window.set_preview_detail(format!("Could not open that file: {error}").into());
                    }
                }
            });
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
        window.set_preview_turn(turn() as i32);
        window.set_player_id(window.get_player_id() + 1);
        let mut state = shared.borrow_mut();
        (state.preview, state.player) = (None, None);
        drop(state);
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
        let Some(target) = pick_target(&name) else { return };
        let saved = match &shared.borrow().player {
            Some(player) => std::fs::copy(player.path(), &target).map(drop).map_err(|e| e.to_string()),
            None => write(&target, &bytes),
        };
        weak.unwrap().set_notice(saved_note(&target, saved).into());
    });

    let shared = state.clone();
    window.on_player_toggle(move || {
        if let Some(player) = &shared.borrow().player {
            player.toggle();
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_player_seek(move |fraction| {
        if let Some(player) = &shared.borrow().player {
            let total = weak.unwrap().get_player_seconds();
            player.seek(Duration::from_secs_f32(total * fraction.clamp(0.0, 1.0)));
        }
    });
    let shared = state.clone();
    window.on_player_set_volume(move |volume, done| {
        let mut state = shared.borrow_mut();
        let volume = volume.clamp(0.0, 1.0);
        if let Some(player) = &state.player {
            player.volume(volume);
        }
        state.settings.volume = volume;
        if done {
            let _ = state.settings.save();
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
    fn players_are_chosen_by_ending() {
        assert!(is_playable("Rekaman.MP4") && is_playable("a.b.ogg"));
        assert!(!is_playable("mp4") && !is_playable("a.mp4.exe"));
        assert_eq!([5, 65, 3725].map(|s| clock(Duration::from_secs(s))), ["0:05", "1:05", "1:02:05"]);
    }

    #[test]
    fn only_text_gets_a_text_preview() {
        assert_eq!(excerpt("halo ♡".as_bytes()).unwrap(), "halo ♡");
        assert!(excerpt(b"MZ\x90\0\xff").is_none());
        // The limit falls inside a character here.
        assert!(excerpt("a♡".repeat(9000).as_bytes()).unwrap().ends_with('…'));
    }
}
