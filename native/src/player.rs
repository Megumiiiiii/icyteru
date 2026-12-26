//! Plays one audio or video file on a thread of its own. Sound sets the pace;
//! without a sound device, or once the sound ends, the clock does.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use slint::{Rgb8Pixel, SharedPixelBuffer};

use crate::decode::{Media, VideoFrame};

/// Decoded ahead: little enough to stop at once, enough for a busy moment.
const SOUND_AHEAD: f64 = 0.4;
const FRAMES_AHEAD: usize = 4;

#[derive(Debug)]
pub enum Update {
    Ready { duration: Duration, video: bool },
    Failed(String),
    Frame(SharedPixelBuffer<Rgb8Pixel>),
    Position(Duration),
    Playing(bool),
}

enum Order {
    Toggle,
    Seek(Duration),
    Volume(f32),
    Stop,
}

pub struct Player {
    orders: mpsc::Sender<Order>,
    path: PathBuf,
}

impl Player {
    /// Start playing. `path` is deleted together with the player.
    pub fn start(
        path: PathBuf,
        limit: (u32, u32),
        volume: f32,
        tell: impl Fn(Update) + Send + 'static,
    ) -> Self {
        let (orders, inbox) = mpsc::channel();
        let file = path.clone();
        std::thread::spawn(move || {
            if let Err(error) = play(&file, limit, volume, &inbox, &tell) {
                tell(Update::Failed(error));
            }
            // Windows lets go of the file only here.
            let _ = std::fs::remove_file(&file);
        });
        Self { orders, path }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn toggle(&self) {
        let _ = self.orders.send(Order::Toggle);
    }

    pub fn seek(&self, to: Duration) {
        let _ = self.orders.send(Order::Seek(to));
    }

    pub fn volume(&self, volume: f32) {
        let _ = self.orders.send(Order::Volume(volume));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Stop);
    }
}

#[derive(Default)]
struct Queue {
    /// Interleaved stereo.
    samples: VecDeque<f32>,
    /// Pairs handed to the device since the last seek.
    played: u64,
    running: bool,
    volume: f32,
}

struct Output {
    queue: Arc<Mutex<Queue>>,
    rate: u32,
    _stream: cpal::Stream,
}

impl Output {
    fn open(volume: f32) -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let config = device.default_output_config().ok()?.config();
        let (rate, channels) = (config.sample_rate, usize::from(config.channels));
        let queue = Arc::new(Mutex::new(Queue { volume, ..Queue::default() }));
        let shared = queue.clone();
        let fill = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            let mut queue = shared.lock().unwrap();
            for frame in out.chunks_mut(channels) {
                frame.fill(0.0);
                if !queue.running || queue.samples.len() < 2 {
                    continue;
                }
                let (left, right) = (queue.samples.pop_front().unwrap(), queue.samples.pop_front().unwrap());
                let volume = queue.volume;
                queue.played += 1;
                match frame {
                    [mono] => *mono = (left + right) * 0.5 * volume,
                    [a, b, ..] => (*a, *b) = (left * volume, right * volume),
                    [] => {}
                }
            }
        };
        let stream = device.build_output_stream(config, fill, |_| {}, None).ok()?;
        stream.play().ok()?;
        Some(Self { queue, rate, _stream: stream })
    }
}

struct Clock {
    /// Position at the last seek or change of source.
    base: Duration,
    since: Option<Instant>,
}

struct Playback<'a> {
    media: Media,
    output: Option<Output>,
    clock: Clock,
    /// Whether the sound queue still sets the pace.
    by_sound: bool,
    sound_done: bool,
    frames: VecDeque<VideoFrame>,
    video_done: bool,
    /// Decoded frames and samples before this are skipped after a seek.
    from: Duration,
    /// Show one frame although it is paused.
    peek: bool,
    playing: bool,
    tell: &'a dyn Fn(Update),
}

impl Playback<'_> {
    fn queue(&self) -> Option<std::sync::MutexGuard<'_, Queue>> {
        self.output.as_ref().map(|output| output.queue.lock().unwrap())
    }

    fn position(&self) -> Duration {
        let passed = match (&self.output, self.by_sound) {
            (Some(output), true) => {
                Duration::from_secs_f64(output.queue.lock().unwrap().played as f64 / f64::from(output.rate))
            }
            _ => self.clock.since.map(|since| since.elapsed()).unwrap_or_default(),
        };
        self.clock.base + passed
    }

    /// Continue from `at` with the clock instead of the sound, or the other way round.
    fn rebase(&mut self, at: Duration, by_sound: bool) {
        self.clock = Clock { base: at, since: self.playing.then(Instant::now) };
        self.by_sound = by_sound;
        if let Some(mut queue) = self.queue() {
            queue.played = 0;
        }
    }

    fn set_playing(&mut self, playing: bool) {
        let at = self.position();
        self.playing = playing;
        if self.by_sound {
            if let Some(mut queue) = self.queue() {
                queue.running = playing;
            }
        } else {
            self.rebase(at, false);
        }
        (self.tell)(Update::Playing(playing));
    }

    fn seek(&mut self, to: Duration) {
        let to = to.min(self.media.duration);
        if let Some(mut queue) = self.queue() {
            queue.samples.clear();
        }
        self.frames.clear();
        self.media.seek(to);
        self.from = to;
        (self.sound_done, self.video_done) = (false, !self.media.has_video());
        self.peek = !self.playing;
        let by_sound = self.output.is_some() && self.media.has_audio();
        self.rebase(to, by_sound);
        let playing = self.playing;
        if let Some(mut queue) = self.queue() {
            queue.running = playing;
        }
        (self.tell)(Update::Position(to));
    }

    fn decode(&mut self) {
        while let Some(output) = self.output.as_ref().filter(|_| !self.sound_done) {
            let full = (f64::from(output.rate) * SOUND_AHEAD) as usize * 2;
            if output.queue.lock().unwrap().samples.len() >= full {
                break;
            }
            let rate = f64::from(output.rate);
            let Some(sound) = self.media.audio() else {
                self.sound_done = true;
                break;
            };
            // Skip what lies before the point sought.
            let early = self.from.saturating_sub(sound.at).as_secs_f64();
            let skip = ((early * rate) as usize * 2).min(sound.samples.len());
            self.queue().unwrap().samples.extend(&sound.samples[skip..]);
        }
        while !self.video_done && self.frames.len() < FRAMES_AHEAD {
            match self.media.video() {
                Some(frame) if frame.at + Duration::from_millis(20) < self.from => {}
                Some(frame) => self.frames.push_back(frame),
                None => self.video_done = true,
            }
        }
    }

    /// Returns false once everything was played.
    fn step(&mut self) -> bool {
        self.decode();
        if self.by_sound && self.sound_done && self.queue().is_none_or(|q| q.samples.is_empty()) {
            // The picture may outlast the sound.
            self.rebase(self.position(), false);
        }
        let now = self.position();
        let mut due = None;
        while self.frames.front().is_some_and(|frame| frame.at <= now || self.peek) {
            due = self.frames.pop_front();
            self.peek = false;
        }
        if let Some(frame) = due {
            (self.tell)(Update::Frame(frame.picture));
        }
        let more = !self.by_sound && self.frames.is_empty() && self.video_done;
        !(self.playing && more && now + Duration::from_millis(30) >= self.media.duration)
    }
}

fn play(
    path: &std::path::Path,
    limit: (u32, u32),
    volume: f32,
    inbox: &mpsc::Receiver<Order>,
    tell: &dyn Fn(Update),
) -> Result<(), String> {
    let output = Output::open(volume);
    let media = Media::open(path, limit, output.as_ref().map_or(48_000, |o| o.rate))?;
    tell(Update::Ready { duration: media.duration, video: media.has_video() });
    let mut playback = Playback {
        media,
        output,
        clock: Clock { base: Duration::ZERO, since: None },
        by_sound: false,
        sound_done: false,
        frames: VecDeque::new(),
        video_done: false,
        from: Duration::ZERO,
        peek: true,
        playing: true,
        tell,
    };
    playback.seek(Duration::ZERO);
    tell(Update::Playing(true));
    let mut told = Instant::now();
    loop {
        // While paused there is nothing to do but wait.
        let idle = !playback.playing && !playback.peek;
        let wait = Duration::from_millis(if idle { 500 } else { 8 });
        match inbox.recv_timeout(wait) {
            Ok(Order::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Order::Toggle) => {
                let ended = playback.position() + Duration::from_millis(60) >= playback.media.duration;
                if !playback.playing && ended {
                    playback.playing = true;
                    playback.seek(Duration::ZERO);
                    tell(Update::Playing(true));
                } else {
                    playback.set_playing(!playback.playing);
                }
            }
            Ok(Order::Seek(to)) => playback.seek(to),
            Ok(Order::Volume(volume)) => {
                if let Some(mut queue) = playback.queue() {
                    queue.volume = volume;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if !playback.playing && !playback.peek {
            continue;
        }
        if !playback.step() {
            playback.set_playing(false);
            let end = playback.media.duration;
            playback.rebase(end, false);
            tell(Update::Position(end));
        } else if told.elapsed() >= Duration::from_millis(200) {
            told = Instant::now();
            tell(Update::Position(playback.position().min(playback.media.duration)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_plays_pauses_seeks_and_cleans_up() {
        let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/media/clip.mp4");
        let path = std::env::temp_dir().join(format!("icyteru-test-{}.mp4", uuid::Uuid::new_v4()));
        std::fs::copy(sample, &path).unwrap();
        let (tell, updates) = mpsc::channel();
        let player = Player::start(path.clone(), (160, 160), 0.0, move |update| drop(tell.send(update)));
        let next = |what: &str, wanted: &dyn Fn(&Update) -> bool| {
            let started = Instant::now();
            loop {
                let left = Duration::from_secs(15).saturating_sub(started.elapsed());
                let update = updates.recv_timeout(left).unwrap_or_else(|_| panic!("never saw: {what}"));
                if wanted(&update) {
                    return started.elapsed();
                }
            }
        };
        next("ready", &|u| matches!(u, Update::Ready { video: true, .. }));
        next("a frame", &|u| matches!(u, Update::Frame(_)));
        next("progress", &|u| matches!(u, Update::Position(at) if at.as_millis() > 300));
        player.toggle();
        next("pause", &|u| matches!(u, Update::Playing(false)));
        while updates.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(700));
        assert!(updates.try_recv().is_err(), "a paused player must be silent");

        player.seek(Duration::from_millis(1400));
        next("a frame while paused", &|u| matches!(u, Update::Frame(_)));
        player.toggle();
        let took = next("the end", &|u| matches!(u, Update::Playing(false)));
        assert!((300..3000).contains(&took.as_millis()), "{took:?}");
        // Again from the start.
        player.toggle();
        next("a new start", &|u| matches!(u, Update::Position(at) if at.is_zero()));
        next("playing again", &|u| matches!(u, Update::Position(at) if at.as_millis() > 200));

        drop(player);
        for _ in 0..100 {
            if !path.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the file was left behind");
    }
}
