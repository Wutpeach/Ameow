use super::*;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct SessionLease {
    _file: File,
}
impl SessionLease {
    pub fn acquire(directory: &std::path::Path) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options
            .open(directory.join("session.lock"))
            .map_err(|e| format!("Recording is active or locked: {e}"))?;
        #[cfg(target_os = "macos")]
        {
            use std::os::fd::AsRawFd;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err("Recording is active or locked".into());
            }
        }
        Ok(Self { _file: file })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum AudioSampleFormat {
    F32,
    I16,
    I32,
    U8,
}
impl AudioSampleFormat {
    pub fn ffmpeg(self) -> &'static str {
        match self {
            Self::F32 => "f32le",
            Self::I16 => "s16le",
            Self::I32 => "s32le",
            Self::U8 => "u8",
        }
    }
    pub fn bytes(self) -> usize {
        match self {
            Self::F32 | Self::I32 => 4,
            Self::I16 => 2,
            Self::U8 => 1,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: AudioSampleFormat,
}
pub(super) struct VideoFrame {
    pub at: Duration,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}
struct AudioState {
    file: File,
    format: AudioFormat,
    bytes: u64,
}
pub(super) struct NativeSink {
    _lease: SessionLease,
    pub directory: PathBuf,
    pub fps: u32,
    started: Instant,
    stop: AtomicBool,
    pub latest: Mutex<Option<Arc<VideoFrame>>>,
    state: Mutex<RecordingSnapshot>,
    audio: Mutex<Option<AudioState>>,
}
impl NativeSink {
    pub fn new(options: &RecordingOptions, directory: PathBuf) -> Result<Self, String> {
        let lease = SessionLease::acquire(&directory)?;
        write_json(
            &directory.join("session.json"),
            &serde_json::json!({
                "schema":1, "target":options.target, "fps":options.fps, "system_audio":options.system_audio,
                "destination":options.destination, "source_retained_until_explicit_discard":true
            }),
        )?;
        Ok(Self {
            _lease: lease,
            directory: directory.clone(),
            fps: options.fps,
            started: Instant::now(),
            stop: AtomicBool::new(false),
            latest: Mutex::new(None),
            audio: Mutex::new(None),
            state: Mutex::new(RecordingSnapshot {
                phase: RecordingPhase::Starting,
                elapsed: Duration::ZERO,
                system_audio: if options.system_audio {
                    SystemAudioStatus::Starting
                } else {
                    SystemAudioStatus::Disabled
                },
                source: None,
                recovery_directory: directory,
                error: None,
            }),
        })
    }
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        let mut state = lock(&self.state);
        if matches!(
            state.phase,
            RecordingPhase::Starting | RecordingPhase::Recording
        ) {
            state.elapsed = self.elapsed();
            state.phase = RecordingPhase::Stopping;
        }
    }
    pub fn snapshot(&self) -> RecordingSnapshot {
        let mut snapshot = lock(&self.state).clone();
        if matches!(
            snapshot.phase,
            RecordingPhase::Starting | RecordingPhase::Recording
        ) {
            snapshot.elapsed = self.elapsed();
        }
        snapshot
    }
    pub fn submit_video(&self, width: u32, height: u32, bgra: Vec<u8>) -> Result<(), String> {
        let length = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Native frame size overflow")?;
        if width < 2 || height < 2 || width > 16384 || height > 16384 || length != bgra.len() {
            return Err("Invalid native BGRA frame".into());
        }
        *lock(&self.latest) = Some(Arc::new(VideoFrame {
            at: self.elapsed(),
            width,
            height,
            bgra,
        }));
        let mut state = lock(&self.state);
        if state.phase == RecordingPhase::Starting {
            state.phase = RecordingPhase::Recording;
        }
        Ok(())
    }
    pub fn configure_audio(&self, format: AudioFormat) -> Result<(), String> {
        if !(8000..=384000).contains(&format.sample_rate) || !(1..=32).contains(&format.channels) {
            return Err("Unsupported system-audio format".into());
        }
        let mut audio = lock(&self.audio);
        if let Some(existing) = &*audio {
            return if existing.format == format {
                Ok(())
            } else {
                Err("System-audio format changed during recording".into())
            };
        }
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(self.directory.join("system-audio.pcm"))
            .map_err(|e| e.to_string())?;
        write_json(&self.directory.join("audio.json"), &format)?;
        *audio = Some(AudioState {
            file,
            format,
            bytes: 0,
        });
        lock(&self.state).system_audio = SystemAudioStatus::Capturing;
        Ok(())
    }
    pub fn submit_audio(&self, bytes: &[u8]) -> Result<(), String> {
        let mut audio = lock(&self.audio);
        let audio = audio.as_mut().ok_or("Audio format not configured")?;
        let alignment = usize::from(audio.format.channels) * audio.format.sample_format.bytes();
        if bytes.len() % alignment != 0 {
            return Err("Misaligned system-audio samples".into());
        }
        if bytes.is_empty() {
            return Ok(());
        }
        if audio.bytes == 0 {
            let initial_frames = ((self.elapsed().as_secs_f64()
                * f64::from(audio.format.sample_rate)) as u64)
                .saturating_sub((bytes.len() / alignment) as u64);
            let mut remaining = initial_frames.saturating_mul(alignment as u64);
            let silence = vec![
                if audio.format.sample_format == AudioSampleFormat::U8 {
                    128
                } else {
                    0
                };
                8192
            ];
            while remaining > 0 {
                let count = remaining.min(silence.len() as u64) as usize;
                audio
                    .file
                    .write_all(&silence[..count])
                    .map_err(|e| e.to_string())?;
                remaining -= count as u64;
                audio.bytes += count as u64;
            }
        }
        audio
            .file
            .write_all(bytes)
            .map_err(|e| format!("Write system audio: {e}"))?;
        audio.bytes += bytes.len() as u64;
        Ok(())
    }
    pub fn audio_unavailable(&self, reason: String) {
        lock(&self.state).system_audio = SystemAudioStatus::Unavailable(reason);
    }
    pub fn audio_format(&self) -> Option<AudioFormat> {
        lock(&self.audio)
            .as_ref()
            .filter(|a| a.bytes > 0)
            .map(|a| a.format)
    }
    pub fn flush_audio(&self) -> Result<(), String> {
        if let Some(audio) = lock(&self.audio).as_mut() {
            audio
                .file
                .flush()
                .and_then(|_| audio.file.sync_all())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn fail(&self, error: String) {
        {
            let mut state = lock(&self.state);
            if state.error.is_none() {
                state.error = Some(error);
            }
        }
        self.request_stop();
    }
    pub fn finish(&self, source: Option<RecordedSource>) {
        lock(&self.audio).take();
        let metadata_error = source
            .as_ref()
            .and_then(|source| write_json(&self.directory.join("source.json"), source).err());
        let mut state = lock(&self.state);
        if let Some(error) = metadata_error {
            state
                .error
                .get_or_insert(format!("Recovery metadata: {error}"));
        }
        state.elapsed = source.as_ref().map_or(state.elapsed, |s| s.duration);
        if let Some(source) = &source {
            if source.has_system_audio
                && !matches!(state.system_audio, SystemAudioStatus::Unavailable(_))
            {
                state.system_audio = SystemAudioStatus::Captured;
            } else if matches!(
                state.system_audio,
                SystemAudioStatus::Starting | SystemAudioStatus::Capturing
            ) {
                state.system_audio =
                    SystemAudioStatus::Unavailable("No system-audio packets were received".into());
            }
        }
        state.source = source;
        state.phase = if state.error.is_some() || state.source.is_none() {
            RecordingPhase::Failed
        } else {
            RecordingPhase::Ready
        };
        *lock(&self.latest) = None;
    }
}
