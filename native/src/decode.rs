//! Audio and video decoding with what the system already has: Media Foundation on
//! Windows. Elsewhere, where the app is only developed and tested, `ffmpeg`.

use std::{path::Path, time::Duration};

use slint::{Rgb8Pixel, SharedPixelBuffer};

pub struct VideoFrame {
    pub at: Duration,
    pub picture: SharedPixelBuffer<Rgb8Pixel>,
}

/// Interleaved stereo samples at the rate asked for.
pub struct Sound {
    pub at: Duration,
    pub samples: Vec<f32>,
}

/// Largest size with the picture's shape inside `limit`, in even numbers.
fn fit((width, height): (u32, u32), limit: (u32, u32)) -> (u32, u32) {
    let scale = (f64::from(limit.0) / f64::from(width.max(1)))
        .min(f64::from(limit.1) / f64::from(height.max(1)))
        .min(1.0);
    let even = |side: u32| (((f64::from(side) * scale) as u32) & !1).max(2);
    (even(width), even(height))
}

pub use system::Media;

#[cfg(windows)]
mod system {
    use windows::{
        Win32::{
            Media::MediaFoundation::*,
            System::{
                Com::{COINIT_MULTITHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
                Variant::VT_I8,
            },
        },
        core::{GUID, HSTRING},
    };

    use super::*;

    const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    /// Media Foundation counts in units of 100 ns.
    const TICKS: u64 = 10_000_000;

    struct Picture {
        width: u32,
        height: u32,
        bottom_up: bool,
        /// Quarter turns clockwise, as phones store them.
        turns: u32,
    }

    /// Lives on the thread that opened it.
    pub struct Media {
        reader: IMFSourceReader,
        pub duration: Duration,
        video: Option<Picture>,
        audio: bool,
    }

    fn time(ticks: i64) -> Duration {
        Duration::from_nanos(ticks.max(0) as u64 * 100)
    }

    fn plain(error: windows::core::Error) -> String {
        match error.code() {
            MF_E_UNSUPPORTED_BYTESTREAM_TYPE | MF_E_TOPO_CODEC_NOT_FOUND | MF_E_INVALIDMEDIATYPE => {
                "Windows has no decoder for this file.".into()
            }
            _ => format!("Windows could not play this file: {}", error.message()),
        }
    }

    impl Media {
        pub fn open(path: &Path, limit: (u32, u32), rate: u32) -> Result<Self, String> {
            unsafe { Self::open_unsafe(path, limit, rate) }.map_err(plain).and_then(|media| {
                let empty = media.video.is_none() && !media.audio;
                if empty { Err("Windows has no decoder for this file.".into()) } else { Ok(media) }
            })
        }

        unsafe fn open_unsafe(path: &Path, limit: (u32, u32), rate: u32) -> windows::core::Result<Self> {
            unsafe {
                // Already initialised is fine too.
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
                let mut attributes = None;
                MFCreateAttributes(&mut attributes, 1)?;
                let attributes = attributes.unwrap();
                attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attributes)?;
                reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
                let video = Self::pick_video(&reader, limit).ok();
                let audio = Self::pick_audio(&reader, rate).is_ok();
                let length =
                    reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION);
                let length = length.map(|v| v.Anonymous.Anonymous.Anonymous.uhVal as i64).unwrap_or(0);
                Ok(Self { reader, duration: time(length), video, audio })
            }
        }

        unsafe fn pick_video(reader: &IMFSourceReader, limit: (u32, u32)) -> windows::core::Result<Picture> {
            unsafe {
                let native = reader.GetNativeMediaType(VIDEO, 0)?;
                let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let turns = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) / 90 % 4;
                let limit = if turns % 2 == 1 { (limit.1, limit.0) } else { limit };
                let (width, height) = fit(((size >> 32) as u32, size as u32), limit);
                let wanted = MFCreateMediaType()?;
                wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                wanted.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(width) << 32 | u64::from(height))?;
                reader.SetCurrentMediaType(VIDEO, None, &wanted)?;
                let real = reader.GetCurrentMediaType(VIDEO)?;
                let size = real.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let stride = real.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0) as i32;
                reader.SetStreamSelection(VIDEO, true)?;
                Ok(Picture { width: (size >> 32) as u32, height: size as u32, bottom_up: stride < 0, turns })
            }
        }

        unsafe fn pick_audio(reader: &IMFSourceReader, rate: u32) -> windows::core::Result<()> {
            unsafe {
                let wanted = MFCreateMediaType()?;
                wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                wanted.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
                wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
                wanted.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
                wanted.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 8)?;
                reader.SetCurrentMediaType(AUDIO, None, &wanted)?;
                reader.SetStreamSelection(AUDIO, true)
            }
        }

        pub fn has_video(&self) -> bool {
            self.video.is_some()
        }

        pub fn has_audio(&self) -> bool {
            self.audio
        }

        /// Hands the next decoded buffer to `take`; `None` at the end of the stream.
        fn read<T>(&self, stream: u32, take: impl Fn(Duration, &[u8]) -> Option<T>) -> Option<T> {
            loop {
                let (mut flags, mut at, mut sample) = (0u32, 0i64, None);
                unsafe {
                    self.reader
                        .ReadSample(stream, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))
                        .ok()?;
                    let ended = MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0;
                    if flags & ended as u32 != 0 {
                        return None;
                    }
                    // A gap in the stream carries no sample.
                    let Some(sample) = sample else { continue };
                    let buffer = sample.ConvertToContiguousBuffer().ok()?;
                    let (mut data, mut length) = (std::ptr::null_mut(), 0u32);
                    buffer.Lock(&mut data, None, Some(&mut length)).ok()?;
                    let taken = take(time(at), std::slice::from_raw_parts(data, length as usize));
                    let _ = buffer.Unlock();
                    return taken;
                }
            }
        }

        pub fn video(&mut self) -> Option<VideoFrame> {
            let Picture { width, height, bottom_up, turns } = *self.video.as_ref()?;
            let (w, h) = (width as usize, height as usize);
            self.read(VIDEO, |at, data| {
                let stride = data.len() / h;
                if stride < w * 4 {
                    return None;
                }
                let (out_w, out_h) = if turns % 2 == 1 { (h, w) } else { (w, h) };
                let mut picture = SharedPixelBuffer::<Rgb8Pixel>::new(out_w as u32, out_h as u32);
                let out = picture.make_mut_slice();
                for y in 0..h {
                    let line = if bottom_up { h - 1 - y } else { y } * stride;
                    for (x, pixel) in data[line..line + w * 4].chunks_exact(4).enumerate() {
                        let (to_x, to_y) = match turns {
                            0 => (x, y),
                            1 => (h - 1 - y, x),
                            2 => (w - 1 - x, h - 1 - y),
                            _ => (y, w - 1 - x),
                        };
                        out[to_y * out_w + to_x] = Rgb8Pixel { r: pixel[2], g: pixel[1], b: pixel[0] };
                    }
                }
                Some(VideoFrame { at, picture })
            })
        }

        pub fn audio(&mut self) -> Option<Sound> {
            if !self.audio {
                return None;
            }
            self.read(AUDIO, |at, data| {
                let samples = data.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                Some(Sound { at, samples: samples.collect() })
            })
        }

        /// Goes to the key frame before `to`; earlier frames must be skipped.
        pub fn seek(&mut self, to: Duration) {
            let mut position = PROPVARIANT::default();
            unsafe {
                let value = &mut *position.Anonymous.Anonymous;
                value.vt = VT_I8;
                value.Anonymous.hVal = (to.as_secs_f64() * TICKS as f64) as i64;
                let _ = self.reader.SetCurrentPosition(&GUID::zeroed(), &position);
            }
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::{
        io::Read,
        process::{Child, Command, Stdio},
    };

    use super::*;

    const RATE: u32 = 25;

    struct Pipe {
        child: Child,
        /// Frames or sample pairs read since `start`.
        read: u64,
    }

    impl Drop for Pipe {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    pub struct Media {
        path: std::path::PathBuf,
        pub duration: Duration,
        video: Option<(u32, u32)>,
        audio: bool,
        rate: u32,
        start: Duration,
        frames: Option<Pipe>,
        sound: Option<Pipe>,
    }

    impl Media {
        pub fn open(path: &Path, limit: (u32, u32), rate: u32) -> Result<Self, String> {
            let entries = "stream=codec_type,width,height:stream_side_data=rotation:format=duration";
            let probe = Command::new("ffprobe")
                .args(["-v", "error", "-of", "json", "-show_entries", entries])
                .arg(path)
                .output()
                .map_err(|e| format!("ffprobe: {e}"))?;
            let info: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap_or_default();
            let streams = info["streams"].as_array().cloned().unwrap_or_default();
            let video = streams.iter().find(|s| s["codec_type"] == "video").map(|s| {
                let side = |key: &str| s[key].as_u64().unwrap_or(2) as u32;
                let turned = s["side_data_list"][0]["rotation"].as_i64().unwrap_or(0) % 180 != 0;
                let size = (side("width"), side("height"));
                fit(if turned { (size.1, size.0) } else { size }, limit)
            });
            let audio = streams.iter().any(|s| s["codec_type"] == "audio");
            if video.is_none() && !audio {
                return Err("There is no decoder for this file.".into());
            }
            let seconds: f64 =
                info["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
            let mut media = Self {
                path: path.into(),
                duration: Duration::from_secs_f64(seconds),
                video,
                audio,
                rate,
                start: Duration::ZERO,
                frames: None,
                sound: None,
            };
            media.seek(Duration::ZERO);
            Ok(media)
        }

        fn pipe(&self, args: &[&str]) -> Option<Pipe> {
            let child = Command::new("ffmpeg")
                .args(["-v", "error", "-ss", &self.start.as_secs_f64().to_string(), "-i"])
                .arg(&self.path)
                .args(args)
                .arg("-")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn();
            Some(Pipe { child: child.ok()?, read: 0 })
        }

        pub fn has_video(&self) -> bool {
            self.video.is_some()
        }

        pub fn has_audio(&self) -> bool {
            self.audio
        }

        pub fn video(&mut self) -> Option<VideoFrame> {
            let (width, height) = self.video?;
            let pipe = self.frames.as_mut()?;
            let mut raw = vec![0; (width * height * 3) as usize];
            pipe.child.stdout.as_mut()?.read_exact(&mut raw).ok()?;
            let at = self.start + Duration::from_secs_f64(pipe.read as f64 / f64::from(RATE));
            pipe.read += 1;
            Some(VideoFrame { at, picture: SharedPixelBuffer::clone_from_slice(&raw, width, height) })
        }

        pub fn audio(&mut self) -> Option<Sound> {
            let pipe = self.sound.as_mut()?;
            let mut raw = Vec::new();
            pipe.child.stdout.as_mut()?.take(8 * 2048).read_to_end(&mut raw).ok()?;
            if raw.is_empty() {
                return None;
            }
            let at = self.start + Duration::from_secs_f64(pipe.read as f64 / f64::from(self.rate));
            pipe.read += raw.len() as u64 / 8;
            let samples = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            Some(Sound { at, samples })
        }

        pub fn seek(&mut self, to: Duration) {
            self.start = to;
            self.frames = self.video.and_then(|(w, h)| {
                let filter = format!("fps={RATE},scale={w}:{h}");
                self.pipe(&["-an", "-vf", &filter, "-f", "rawvideo", "-pix_fmt", "rgb24"])
            });
            let rate = self.rate.to_string();
            let sound = ["-vn", "-ac", "2", "-ar", &rate, "-f", "f32le"];
            self.sound = if self.audio { self.pipe(&sound) } else { None };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/media").join(name)
    }

    fn red(pixel: Rgb8Pixel) -> bool {
        pixel.r > 180 && pixel.b < 80
    }

    fn blue(pixel: Rgb8Pixel) -> bool {
        pixel.b > 180 && pixel.r < 80
    }

    #[test]
    fn pictures_keep_their_shape() {
        assert_eq!(fit((1920, 1080), (960, 600)), (960, 540));
        assert_eq!(fit((1080, 1920), (960, 600)), (336, 600));
        assert_eq!(fit((101, 51), (960, 600)), (100, 50));
    }

    #[test]
    fn a_video_is_decoded_and_sought() {
        let mut media = Media::open(&sample("clip.mp4"), (160, 160), 48_000).unwrap();
        assert!(media.has_video() && media.has_audio());
        assert!((1.9..2.2).contains(&media.duration.as_secs_f64()), "{:?}", media.duration);
        let frame = media.video().unwrap();
        assert_eq!((frame.picture.width(), frame.picture.height()), (160, 90));
        let pixels = frame.picture.as_slice();
        assert!(red(pixels[160 * 45 + 20]) && blue(pixels[160 * 45 + 140]));

        let mut heard = 0;
        let mut loudest = 0f32;
        while let Some(sound) = media.audio() {
            heard += sound.samples.len() / 2;
            loudest = sound.samples.iter().fold(loudest, |a, b| a.max(b.abs()));
        }
        assert!((92_000..102_000).contains(&heard), "{heard} samples");
        assert!((0.05..1.0).contains(&loudest), "{loudest}");

        media.seek(Duration::from_millis(1500));
        let late = std::iter::from_fn(|| media.video()).last().unwrap();
        assert!(late.at > Duration::from_millis(1800), "{:?}", late.at);
    }

    #[test]
    fn a_phone_video_stands_upright() {
        let mut media = Media::open(&sample("turned.mp4"), (160, 160), 48_000).unwrap();
        let picture = media.video().unwrap().picture;
        assert_eq!((picture.width(), picture.height()), (90, 160));
        let pixels = picture.as_slice();
        let (top, bottom) = (pixels[90 * 20 + 45], pixels[90 * 140 + 45]);
        assert!(blue(top) && red(bottom), "{top:?} {bottom:?}");
    }

    #[test]
    fn sound_alone_and_nonsense() {
        let mut media = Media::open(&sample("tone.mp3"), (160, 160), 44_100).unwrap();
        assert!(!media.has_video() && media.audio().is_some());
        let nonsense = std::env::temp_dir().join(format!("icyteru-{}.mp4", uuid::Uuid::new_v4()));
        std::fs::write(&nonsense, "bukan video").unwrap();
        assert!(Media::open(&nonsense, (160, 160), 44_100).is_err());
        let _ = std::fs::remove_file(nonsense);
    }
}
