//! The small sounds of osu!lazer for clicks, typing and news, as in the main app.
//!
//! The device is only held while something was heard lately: an open stream
//! costs a little CPU all the time.

use std::{
    sync::{Arc, Mutex, OnceLock, mpsc},
    time::{Duration, Instant},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use i_slint_core::{items::TextInput, window::WindowInner};
use serde::{Deserialize, Serialize};
use slint::ComponentHandle;
#[cfg(not(target_os = "android"))]
use slint::winit_030::winit::{
    event::KeyEvent,
    keyboard::{Key, NamedKey},
};

use crate::{
    app::Shared,
    ui::{AppWindow, Sfx},
};

/// The sounds are stored as interleaved stereo at this rate.
const RATE: f64 = 44_100.0;
/// So long after the last sound the device is given back.
const HOLD: Duration = Duration::from_secs(20);
/// More at once is only noise.
const VOICES: usize = 12;

macro_rules! clip {
    ($name:literal) => {
        include_bytes!(concat!("../assets/sfx/", $name, ".pcm")).as_slice()
    };
}

const KEYS: [&[u8]; 4] =
    [clip!("key-press-1"), clip!("key-press-2"), clip!("key-press-3"), clip!("key-press-4")];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
    pub on: bool,
    /// In percent.
    pub volume: f32,
    pub clicks: bool,
    pub typing: bool,
    pub hover: bool,
    pub chime: bool,
}

impl Default for Sounds {
    fn default() -> Self {
        Self { on: true, volume: 55.0, clicks: true, typing: true, hover: true, chime: true }
    }
}

struct Voice {
    clip: &'static [u8],
    /// In pairs of samples.
    at: f64,
    speed: f64,
    gain: f32,
}

impl Voice {
    /// The next pair, or `None` at the end.
    fn next(&mut self, step: f64) -> Option<(f32, f32)> {
        let index = self.at as usize;
        let pair = |index: usize| {
            let raw = self.clip.get(index * 4..index * 4 + 4)?;
            let sample = |at: usize| f32::from(i16::from_le_bytes([raw[at], raw[at + 1]])) / 32_768.0;
            Some((sample(0), sample(2)))
        };
        let (from, to) = (pair(index)?, pair(index + 1).unwrap_or_default());
        let part = self.at.fract() as f32;
        self.at += step * self.speed;
        let mix = |a: f32, b: f32| (a + (b - a) * part) * self.gain;
        Some((mix(from.0, to.0), mix(from.1, to.1)))
    }
}

fn mix(voices: &mut Vec<Voice>, step: f64) -> (f32, f32) {
    let (mut left, mut right) = (0.0, 0.0);
    voices.retain_mut(|voice| {
        let Some((l, r)) = voice.next(step) else { return false };
        (left, right) = (left + l, right + r);
        true
    });
    (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
}

fn open(voices: Arc<Mutex<Vec<Voice>>>) -> Option<cpal::Stream> {
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?.config();
    let (step, channels) = (RATE / f64::from(config.sample_rate), usize::from(config.channels));
    let fill = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
        let mut voices = voices.lock().unwrap();
        for frame in out.chunks_mut(channels) {
            frame.fill(0.0);
            let (left, right) = mix(&mut voices, step);
            match frame {
                [mono] => *mono = (left + right) * 0.5,
                [a, b, ..] => (*a, *b) = (left, right),
                [] => {}
            }
        }
    };
    let stream = device.build_output_stream(config, fill, |_| {}, None).ok()?;
    stream.play().ok()?;
    Some(stream)
}

fn speak(orders: mpsc::Receiver<Voice>) {
    let voices = Arc::new(Mutex::new(Vec::new()));
    let mut stream: Option<cpal::Stream> = None;
    let mut failed: Option<Instant> = None;
    loop {
        let voice = match orders.recv_timeout(HOLD) {
            Ok(voice) => voice,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stream = None;
                // Nothing to do until the next one, however long that takes.
                let Ok(voice) = orders.recv() else { return };
                voice
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if stream.is_none() && failed.is_none_or(|at| at.elapsed() > HOLD) {
            voices.lock().unwrap().clear();
            stream = open(voices.clone());
            failed = stream.is_none().then(Instant::now);
        }
        if stream.is_some() {
            let mut voices = voices.lock().unwrap();
            if voices.len() >= VOICES {
                voices.remove(0);
            }
            voices.push(voice);
        }
    }
}

static CHOSEN: Mutex<Option<Sounds>> = Mutex::new(None);

fn chosen() -> Sounds {
    CHOSEN.lock().unwrap().unwrap_or(Sounds { on: false, ..Sounds::default() })
}

pub fn set(sounds: Sounds) {
    *CHOSEN.lock().unwrap() = Some(sounds);
}

/// `jitter` lets the pitch differ a little each time, so repeating stays pleasant.
fn play(clip: &'static [u8], gain: f32, jitter: f64) {
    static ORDERS: OnceLock<mpsc::Sender<Voice>> = OnceLock::new();
    let gain = gain * (chosen().volume / 100.0).clamp(0.0, 1.0) * 0.85;
    if gain <= 0.0 {
        return;
    }
    let orders = ORDERS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || speak(rx));
        tx
    });
    // The machines this is tried on have no speakers.
    #[cfg(debug_assertions)]
    eprintln!("sound {} {gain:.2}", clip.len());
    let speed = 1.0 + (f64::from(dice()) / f64::from(u32::MAX) * 2.0 - 1.0) * jitter;
    let _ = orders.send(Voice { clip, at: 0.0, speed, gain });
}

fn dice() -> u32 {
    uuid::Uuid::new_v4().as_fields().0
}

fn key() -> &'static [u8] {
    static LAST: Mutex<usize> = Mutex::new(0);
    let mut last = LAST.lock().unwrap();
    // Never the same twice in a row.
    *last = (*last + 1 + dice() as usize % 3) % KEYS.len();
    KEYS[*last]
}

/// The kinds of `Tap` in the UI.
fn click(kind: i32) -> (&'static [u8], f32, f64) {
    match kind {
        1 => (clip!("button-sidebar-select"), 0.85, 0.02),
        2 => (clip!("tabselect-select"), 0.9, 0.0),
        3 => (clip!("dropdown-open"), 0.85, 0.0),
        4 => (clip!("check-on"), 0.9, 0.0),
        5 => (clip!("check-off"), 0.9, 0.0),
        6 => (clip!("submit-select"), 0.95, 0.0),
        7 => (clip!("screen-back"), 0.85, 0.0),
        _ => (clip!("default-select"), 0.9, 0.02),
    }
}

/// Whether news make a sound of their own.
pub fn chimes() -> bool {
    let sounds = chosen();
    sounds.on && sounds.chime && sounds.volume > 0.0
}

pub fn chime() {
    if chimes() {
        play(clip!("notification-done"), 0.9, 0.0);
    }
}

#[cfg(not(target_os = "android"))]
fn key_sound(key: &Key, shift: bool, repeat: bool) -> Option<(&'static [u8], f32, f64)> {
    let press = |gain| (self::key(), gain, 0.04);
    Some(match key {
        Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
            (clip!("key-delete"), if repeat { 0.55 } else { 0.82 }, 0.035)
        }
        Key::Named(NamedKey::Enter) if !shift => (clip!("key-confirm"), 0.88, 0.0),
        Key::Named(NamedKey::Enter) => press(0.72),
        Key::Named(NamedKey::CapsLock) => (clip!("key-caps"), 0.72, 0.0),
        Key::Named(NamedKey::Space) | Key::Character(_) => press(if repeat { 0.48 } else { 0.72 }),
        _ => return None,
    })
}

/// A key went down; it is heard where it writes something.
#[cfg(not(target_os = "android"))]
pub fn typed(window: &AppWindow, event: &KeyEvent, shift: bool) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let sounds = chosen();
    if !sounds.on || !sounds.typing {
        return;
    }
    let focused = WindowInner::from_pub(window.window()).focus_item.borrow().upgrade();
    if !focused.is_some_and(|item| item.downcast::<TextInput>().is_some()) {
        return;
    }
    let gap = Duration::from_millis(if event.repeat { 45 } else { 14 });
    let mut last = LAST.lock().unwrap();
    if last.is_some_and(|at| at.elapsed() < gap) {
        return;
    }
    if let Some((clip, gain, jitter)) = key_sound(&event.logical_key, shift, event.repeat) {
        *last = Some(Instant::now());
        play(clip, gain, jitter);
    }
}

fn show(window: &AppWindow, sounds: Sounds) {
    window.set_sound_on(sounds.on);
    window.set_sound_volume(sounds.volume);
    window.set_sound_clicks(sounds.clicks);
    window.set_sound_typing(sounds.typing);
    window.set_sound_hover(sounds.hover);
    window.set_sound_chime(sounds.chime);
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let sounds = state.borrow().settings.sounds;
    set(sounds);
    show(window, sounds);
    let sfx = window.global::<Sfx>();
    sfx.on_press(|kind| {
        let sounds = chosen();
        if sounds.on && sounds.clicks {
            let (clip, gain, jitter) = click(kind);
            play(clip, gain, jitter);
        }
    });
    let last = std::cell::Cell::new(Instant::now());
    sfx.on_hover(move || {
        let sounds = chosen();
        if sounds.on && sounds.hover && last.get().elapsed() > Duration::from_millis(55) {
            last.set(Instant::now());
            play(clip!("default-hover"), 0.38, 0.025);
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_sounds_changed(move |save| {
        let window = weak.unwrap();
        let sounds = Sounds {
            on: window.get_sound_on(),
            volume: (window.get_sound_volume() / 5.0).round() * 5.0,
            clicks: window.get_sound_clicks(),
            typing: window.get_sound_typing(),
            hover: window.get_sound_hover(),
            chime: window.get_sound_chime(),
        };
        set(sounds);
        if save {
            let mut state = shared.borrow_mut();
            state.settings.sounds = sounds;
            let _ = state.settings.save();
        }
    });
    // Heard whatever is switched off, to judge the volume.
    window.on_sound_test(|what| match what {
        0 => play(clip!("default-select"), 0.9, 0.0),
        1 => {
            for (index, clip) in [KEYS[0], KEYS[1], KEYS[2], clip!("key-confirm")].into_iter().enumerate() {
                slint::Timer::single_shot(Duration::from_millis(95 * index as u64), move || {
                    play(clip, 0.88, 0.0)
                });
            }
        }
        _ => play(clip!("notification-done"), 0.9, 0.0),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(clip: &'static [u8]) -> Voice {
        Voice { clip, at: 0.0, speed: 1.0, gain: 1.0 }
    }

    #[test]
    fn every_sound_is_heard_and_ends() {
        let clips = (0..8).map(|kind| click(kind).0).chain(KEYS).chain([clip!("default-hover")]);
        for clip in clips {
            // At the rate most devices run at.
            let (mut voices, mut loudest, mut pairs) = (vec![voice(clip)], 0.0_f32, 0);
            while !voices.is_empty() {
                loudest = loudest.max(mix(&mut voices, RATE / 48_000.0).0.abs());
                pairs += 1;
            }
            assert_eq!(clip.len() % 4, 0);
            assert!(loudest > 0.05 && loudest <= 1.0, "{loudest}");
            assert!((pairs as f64 / 48_000.0 - clip.len() as f64 / 4.0 / RATE).abs() < 0.001);
        }
    }

    #[test]
    fn many_at_once_stay_in_range() {
        let mut voices: Vec<Voice> = (0..VOICES).map(|_| voice(clip!("default-select"))).collect();
        while !voices.is_empty() {
            let (left, right) = mix(&mut voices, 1.0);
            assert!(left.abs() <= 1.0 && right.abs() <= 1.0);
        }
    }

    #[test]
    fn keys_sound_by_what_they_do() {
        let of = |key: Key, shift| key_sound(&key, shift, false).map(|(clip, ..)| clip.len());
        assert_eq!(of(Key::Named(NamedKey::Backspace), false), Some(clip!("key-delete").len()));
        assert_eq!(of(Key::Named(NamedKey::Enter), false), Some(clip!("key-confirm").len()));
        // Drawn once: each call picks another one.
        let pressed = of(Key::Named(NamedKey::Enter), true);
        assert!(KEYS.iter().any(|clip| Some(clip.len()) == pressed));
        assert_eq!(of(Key::Named(NamedKey::ArrowLeft), false), None);
        assert_ne!(key().as_ptr(), key().as_ptr());
    }
}
