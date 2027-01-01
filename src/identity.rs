//! The name and the picture of an agent, and framing a new picture.

use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use slint::ComponentHandle;
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::Command,
    sessions,
    ui::AppWindow,
};

/// The picture as it is stored; the apps never show it larger.
const STORED: u32 = 512;
/// Enough for the largest zoom, and quick to redraw while it is dragged.
const WORKING: u32 = 1536;
pub const MAX_ZOOM: f32 = 3.0;

/// A picture and the square of it that is kept.
pub struct Frame {
    picture: RgbaImage,
    zoom: f32,
    /// The middle of the square, in pixels of the picture.
    middle: (f32, f32),
}

impl Frame {
    pub fn new(picture: DynamicImage) -> Self {
        let large = picture.width().max(picture.height()) > WORKING;
        let picture = if large { picture.thumbnail(WORKING, WORKING) } else { picture }.into_rgba8();
        let middle = (picture.width() as f32 / 2.0, picture.height() as f32 / 2.0);
        Self { picture, zoom: 1.0, middle }
    }

    fn side(&self) -> f32 {
        (self.picture.width().min(self.picture.height()) as f32 / self.zoom).max(1.0)
    }

    /// The square never leaves the picture, and a smaller picture never leaves the square.
    fn hold(&mut self) {
        let half = self.side() / 2.0;
        let inside = |at: f32, length: u32| {
            let other = length as f32 - half;
            at.clamp(half.min(other), half.max(other))
        };
        self.middle =
            (inside(self.middle.0, self.picture.width()), inside(self.middle.1, self.picture.height()));
    }

    /// Small enough to see all of the picture, and some room around a square one.
    fn least(&self) -> f32 {
        let (width, height) = (self.picture.width() as f32, self.picture.height() as f32);
        (width.min(height) / width.max(height)).clamp(0.1, 0.6)
    }

    /// Where the slider stands, 0 to 1. In the middle the picture just fills the square.
    pub fn slider(&self) -> f32 {
        let end = if self.zoom < 1.0 { 1.0 / self.least() } else { MAX_ZOOM };
        (self.zoom.ln() / end.ln() + 1.0) / 2.0
    }

    pub fn slide(&mut self, to: f32) {
        let to = to.clamp(0.0, 1.0) * 2.0 - 1.0;
        self.zoom(if to < 0.0 { self.least().powf(-to) } else { MAX_ZOOM.powf(to) });
    }

    pub fn zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(self.least(), MAX_ZOOM);
        self.hold();
    }

    /// Drag the picture by a part of the square.
    pub fn drag(&mut self, x: f32, y: f32) {
        let side = self.side();
        self.middle = (self.middle.0 - x * side, self.middle.1 - y * side);
        self.hold();
    }

    /// The square in this size; clear where the picture does not reach.
    pub fn cut(&self, size: u32) -> RgbaImage {
        let side = self.side();
        let scale = size as f32 / side;
        // Of one direction: the part of the picture that is seen, and where it goes.
        let part = |middle: f32, length: u32| {
            let start = middle - side / 2.0;
            let from = (start.max(0.0).round() as u32).min(length - 1);
            let to = ((start + side).round() as u32).clamp(from + 1, length);
            let at = ((-start).max(0.0) * scale).round().min(size as f32 - 1.0) as u32;
            let end = ((length as f32 - start).min(side) * scale).round() as u32;
            let long = end.clamp(at + 1, size) - at;
            (from, to - from, at, long)
        };
        let (left, wide, x, width) = part(self.middle.0, self.picture.width());
        let (top, high, y, height) = part(self.middle.1, self.picture.height());
        let seen = imageops::crop_imm(&self.picture, left, top, wide, high);
        let seen = imageops::resize(&*seen, width, height, imageops::FilterType::Triangle);
        if (width, height) == (size, size) {
            return seen;
        }
        let mut whole = RgbaImage::new(size, size);
        imageops::replace(&mut whole, &seen, x.into(), y.into());
        whole
    }
}

/// The picture upright: phones store it lying down with a note on how to turn it.
fn read(path: &Path) -> Result<DynamicImage, String> {
    let read = || -> image::ImageResult<DynamicImage> {
        let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let turned = decoder.orientation()?;
        let mut picture = DynamicImage::from_decoder(decoder)?;
        picture.apply_orientation(turned);
        Ok(picture)
    };
    read().map_err(|error| format!("Could not read that picture: {error}"))
}

/// Put a chosen picture into the open dialog.
pub fn picked(window: &AppWindow, state: &mut State, path: &Path) {
    match read(path) {
        Ok(picture) => {
            state.identity.frame = Some(Frame::new(picture));
            state.identity.removed = false;
            window.set_identity_note("".into());
            paint(window, state);
        }
        Err(error) => window.set_identity_note(error.into()),
    }
}

pub fn png(picture: RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let written = DynamicImage::from(picture).write_to(&mut bytes, image::ImageFormat::Png);
    written.map_err(|error| error.to_string())?;
    Ok(bytes.into_inner())
}

pub fn encode(picture: RgbaImage) -> Result<String, String> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(png(picture)?);
    Ok(format!("data:image/png;base64,{data}"))
}

/// What is being changed on an agent.
#[derive(Default)]
pub struct Editor {
    profile: String,
    frame: Option<Frame>,
    removed: bool,
}

fn paint(window: &AppWindow, state: &State) {
    let editor = &state.identity;
    let pixels = (160.0 * window.window().scale_factor()).round() as u32;
    let kept = state.view.avatars.get(&editor.profile).filter(|_| !editor.removed);
    let picture = match &editor.frame {
        Some(frame) => Some(sessions::round(&frame.cut(pixels), pixels)),
        None => kept.map(|picture| sessions::round(picture, pixels)),
    };
    window.set_identity_framing(editor.frame.is_some());
    window.set_identity_zoom(editor.frame.as_ref().map_or(0.5, Frame::slider));
    window.set_identity_has_picture(picture.is_some());
    window.set_identity_picture(picture.unwrap_or_default());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_identity_open(move |name| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let Some(label) =
            state.view.profiles.iter().find(|p| p.name == name.as_str()).map(|p| p.label.clone())
        else {
            return;
        };
        state.identity = Editor { profile: name.to_string(), ..Editor::default() };
        window.set_identity_initial(label.chars().next().unwrap_or('H').to_uppercase().to_string().into());
        window.set_identity_label(label.into());
        window.set_identity_note("".into());
        paint(&window, &state);
        window.set_identity_name(name);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_identity_pick(move || {
        #[cfg(target_os = "android")]
        {
            let _ = (&weak, &shared);
            crate::android::pick_image("avatar");
        }
        #[cfg(not(target_os = "android"))]
        {
            let dialog = rfd::FileDialog::new().set_title("Choose a picture");
            let Some(path) = dialog.add_filter("Pictures", &["png", "jpg", "jpeg", "webp"]).pick_file()
            else {
                return;
            };
            picked(&weak.unwrap(), &mut shared.borrow_mut(), &path);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_identity_remove(move || {
        let mut state = shared.borrow_mut();
        (state.identity.frame, state.identity.removed) = (None, true);
        paint(&weak.unwrap(), &state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_identity_drag(move |x, y| {
        let mut state = shared.borrow_mut();
        if let Some(frame) = &mut state.identity.frame {
            frame.drag(x, y);
            paint(&weak.unwrap(), &state);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_identity_set_zoom(move |zoom| {
        let mut state = shared.borrow_mut();
        if let Some(frame) = &mut state.identity.frame {
            frame.slide(zoom);
            paint(&weak.unwrap(), &state);
        }
    });
    let shared = state.clone();
    // A large picture is not kept around.
    window.on_identity_closed(move || shared.borrow_mut().identity = Editor::default());
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_identity_save(move || {
        let (window, state) = (weak.unwrap(), shared.borrow());
        let editor = &state.identity;
        let label = window.get_identity_label().trim().to_string();
        let old = state.view.profiles.iter().find(|p| p.name == editor.profile);
        if !label.is_empty() && old.is_some_and(|p| p.label != label) {
            let _ = tx.send(Command::RenameProfile(editor.profile.clone(), label));
        }
        let had = state.view.avatars.contains_key(&editor.profile);
        if editor.frame.is_some() || (editor.removed && had) {
            let picture = editor.frame.as_ref().map(|frame| frame.cut(STORED));
            let _ = tx.send(Command::SetAvatar(editor.profile.clone(), picture));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red on the left half, blue on the right one.
    fn halves(width: u32, height: u32) -> DynamicImage {
        let pick = |x: u32| if x < width / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
        RgbaImage::from_fn(width, height, |x, _| image::Rgba(pick(x))).into()
    }

    #[test]
    fn a_wide_picture_is_cut_and_not_squeezed() {
        let mut frame = Frame::new(halves(400, 100));
        let cut = frame.cut(50);
        assert_eq!(
            (cut.dimensions(), cut[(2, 25)].0, cut[(47, 25)].0),
            ((50, 50), [255, 0, 0, 255], [0, 0, 255, 255])
        );
        // Dragged far to the right, the left end shows and nothing beyond it.
        frame.drag(50.0, 50.0);
        assert_eq!(frame.middle, (50.0, 50.0));
        assert!(frame.cut(50).pixels().all(|p| p.0 == [255, 0, 0, 255]));
        frame.zoom(9.0);
        assert_eq!(frame.zoom, MAX_ZOOM);
        frame.zoom(1.0);
        assert_eq!(frame.middle, (50.0, 50.0));
    }

    #[test]
    fn a_picture_can_be_made_smaller_than_the_square() {
        let mut frame = Frame::new(halves(400, 100));
        assert_eq!(frame.slider(), 0.5);
        frame.slide(0.0);
        let clear = |cut: &RgbaImage, x, y| cut[(x, y)].0[3] == 0;
        // All of the width is seen, a quarter of the height is filled.
        let cut = frame.cut(60);
        assert!(frame.slider().abs() < 0.001);
        assert!(clear(&cut, 30, 5) && clear(&cut, 30, 55) && !clear(&cut, 1, 30) && !clear(&cut, 58, 30));
        frame.drag(0.0, 9.0);
        let cut = frame.cut(60);
        assert!(clear(&cut, 30, 30) && !clear(&cut, 30, 58));
        frame.slide(1.0);
        assert!((frame.zoom - MAX_ZOOM).abs() < 0.001 && (frame.slider() - 1.0).abs() < 0.001);
        assert!(frame.cut(60).pixels().all(|p| p.0[3] == 255));
    }

    #[test]
    fn large_and_tiny_pictures_work() {
        assert_eq!(Frame::new(halves(5000, 3000)).picture.width(), WORKING);
        let mut dot = Frame::new(halves(1, 1));
        dot.zoom(3.0);
        dot.drag(1.0, -1.0);
        assert_eq!(dot.cut(8).dimensions(), (8, 8));
        assert!(encode(dot.cut(8)).unwrap().starts_with("data:image/png;base64,"));
    }
}
