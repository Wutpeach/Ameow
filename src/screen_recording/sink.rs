use super::*;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
};

pub(super) struct SessionLease {
    _file: File,
}
impl SessionLease {
    pub fn acquire(directory: &std::path::Path) -> Result<Self, String> {
        Self::acquire_named(directory, "session.lock")
    }
    pub(super) fn acquire_named(directory: &std::path::Path, name: &str) -> Result<Self, String> {
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options
            .open(directory.join(name))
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
// The endpoints are the current picture and the live preview. Budget the
// intermediate history separately, keeping at least one pending sample to
// avoid starving a late writer even when one picture exceeds the budget.
#[derive(Default)]
pub(super) struct FrameSchedule {
    frames: Vec<Arc<VideoFrame>>,
    spare: Vec<u8>,
}
impl FrameSchedule {
    fn retire(&mut self, index: usize) {
        // A preview or encoder may still own this picture. Never wait for it.
        if let Ok(frame) = Arc::try_unwrap(self.frames.remove(index))
            && frame.bgra.capacity() <= 32 * 1024 * 1024
        {
            self.spare = frame.bgra;
            self.spare.clear();
        }
    }
    fn push(&mut self, frame: VideoFrame) {
        self.frames.push(Arc::new(frame));
        self.trim(128 * 1024 * 1024);
    }
    fn trim(&mut self, history_bytes: usize) {
        while self.frames.len() > 3
            && (self.frames.len() > 6
                || self.frames[1..self.frames.len() - 1]
                    .iter()
                    .map(|f| f.bgra.capacity())
                    .sum::<usize>()
                    > history_bytes)
        {
            // Evict the sample that creates the smallest gap. Dropping the oldest
            // every time would starve a writer several slots behind capture.
            let index = (1..self.frames.len() - 1)
                .min_by_key(|&i| self.frames[i + 1].at.saturating_sub(self.frames[i - 1].at))
                .unwrap();
            self.retire(index);
        }
    }
    pub(super) fn latest(&self) -> Option<Arc<VideoFrame>> {
        self.frames.last().cloned()
    }
    pub(super) fn first_size(&self) -> Option<(u32, u32)> {
        self.frames.first().map(|f| (f.width, f.height))
    }
    pub(super) fn through(&mut self, cutoff: Duration) -> Arc<VideoFrame> {
        let due = self.frames.partition_point(|frame| frame.at <= cutoff);
        for _ in 1..due {
            self.retire(0);
        }
        self.frames[0].clone()
    }
}

#[test]
fn recording_schedule_recycles_only_unshared_pictures() {
    let mut queue = FrameSchedule::default();
    for i in 0..3 {
        queue.push(VideoFrame {
            at: Duration::from_millis(i),
            width: 2,
            height: 2,
            bgra: vec![i as u8; 16],
        });
    }
    let preview = queue.through(Duration::ZERO);
    queue.through(Duration::from_millis(1));
    assert_eq!(queue.spare.capacity(), 0);
    queue.through(Duration::from_millis(2));
    assert_eq!(queue.spare.capacity(), 16);
    assert!(queue.spare.is_empty());
    assert_eq!(preview.bgra, [0; 16]);
}

#[test]
fn recording_schedule_limits_large_frames_and_keeps_the_tail() {
    let mut queue = FrameSchedule::default();
    let mut seen = Vec::new();
    for i in 0..120 {
        queue.push(VideoFrame {
            at: Duration::from_millis(i * 20),
            width: 2,
            height: 2,
            bgra: vec![i as u8; 16],
        });
        // Scale the budget to two intermediate frames, as for a 5K source.
        queue.trim(32);
        assert!(queue.frames.len() <= 4);
        if i >= 20 {
            let slot = Duration::from_millis((i - 20) * 20);
            let selected = queue.through(slot);
            assert!(selected.at <= slot);
            assert!(slot - selected.at < Duration::from_millis(300));
            seen.push(selected.at);
        }
    }
    seen.dedup();
    assert!(seen.len() >= 9);
    assert_eq!(queue.through(Duration::from_secs(3)).bgra[0], 119);
}

#[test]
fn recording_schedule_keeps_motion_under_continuous_backpressure() {
    let mut queue = FrameSchedule::default();
    let mut last = 0;
    let mut changes = 0;
    for i in 0..120 {
        queue.push(VideoFrame {
            at: Duration::from_millis(i * 16),
            width: 2,
            height: 2,
            bgra: vec![i as u8; 16],
        });
        assert!(queue.frames.len() <= 6);
        assert_eq!(queue.latest().unwrap().bgra[0], i as u8);
        if i >= 20 {
            let slot = (i - 20) as u8;
            let selected = queue
                .through(Duration::from_millis(u64::from(slot) * 16))
                .bgra[0];
            assert!(selected >= last && selected <= slot);
            assert!(slot - selected <= 6);
            changes += usize::from(selected != last);
            last = selected;
        }
    }
    assert!(changes >= 20);
    assert_eq!(queue.through(Duration::from_secs(2)).bgra[0], 119);
}
struct AudioState {
    format: AudioFormat,
    sender: Option<SyncSender<AudioPacket>>,
    owner: Option<JoinHandle<Result<(), String>>>,
    cursor: Arc<AtomicU64>,
    dropped: AtomicU64,
}
struct AudioPacket {
    at: Duration,
    bytes: Vec<u8>,
}
impl AudioState {
    fn close(&mut self) -> Result<(), String> {
        self.sender.take();
        if let Some(owner) = self.owner.take() {
            owner
                .join()
                .map_err(|_| "System-audio writer panicked".to_string())??;
        }
        Ok(())
    }
}
impl Drop for AudioState {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn write_audio_packet(
    writer: &mut impl Write,
    format: AudioFormat,
    cursor: &mut u64,
    at: Duration,
    bytes: &[u8],
) -> Result<(), String> {
    let alignment = usize::from(format.channels) * format.sample_format.bytes();
    let start = at
        .as_nanos()
        .checked_mul(u128::from(format.sample_rate))
        .and_then(|value| value.checked_add(500_000_000))
        .and_then(|value| u64::try_from(value / 1_000_000_000).ok())
        .ok_or("Audio sample timestamp overflow")?;
    if start > *cursor {
        let mut remaining = (start - *cursor)
            .checked_mul(alignment as u64)
            .ok_or("Audio gap length overflow")?;
        let silence = [if format.sample_format == AudioSampleFormat::U8 {
            128
        } else {
            0
        }; 8192];
        while remaining > 0 {
            let count = remaining.min(silence.len() as u64) as usize;
            writer
                .write_all(&silence[..count])
                .map_err(|e| format!("Write audio silence: {e}"))?;
            remaining -= count as u64;
        }
        *cursor = start;
    }
    let frames = (bytes.len() / alignment) as u64;
    let overlap = cursor.saturating_sub(start).min(frames);
    writer
        .write_all(&bytes[overlap as usize * alignment..])
        .map_err(|e| format!("Write system audio: {e}"))?;
    *cursor = cursor
        .checked_add(frames - overlap)
        .ok_or("Audio sample cursor overflow")?;
    Ok(())
}

#[cfg(test)]
#[test]
fn audio_timeline_pads_middle_gaps_and_trims_overlaps_independent_of_arrival() {
    let format = AudioFormat {
        sample_rate: 8000,
        channels: 1,
        sample_format: AudioSampleFormat::I16,
    };
    let mut result = Vec::new();
    let mut cursor = 0;
    let packet = |value: i16, frames: usize| value.to_le_bytes().repeat(frames);
    write_audio_packet(
        &mut result,
        format,
        &mut cursor,
        Duration::ZERO,
        &packet(1, 80),
    )
    .unwrap();
    write_audio_packet(
        &mut result,
        format,
        &mut cursor,
        Duration::from_millis(10),
        &packet(2, 80),
    )
    .unwrap();
    write_audio_packet(
        &mut result,
        format,
        &mut cursor,
        Duration::from_millis(40),
        &packet(3, 80),
    )
    .unwrap();
    write_audio_packet(
        &mut result,
        format,
        &mut cursor,
        Duration::from_millis(45),
        &packet(4, 80),
    )
    .unwrap();
    write_audio_packet(
        &mut result,
        format,
        &mut cursor,
        Duration::from_millis(10),
        &packet(9, 80),
    )
    .unwrap();
    let samples: Vec<i16> = result
        .chunks_exact(2)
        .map(|sample| i16::from_le_bytes(sample.try_into().unwrap()))
        .collect();
    assert_eq!(samples.len(), 440);
    assert_eq!(cursor, 440);
    assert!(samples[..80].iter().all(|&v| v == 1));
    assert!(samples[80..160].iter().all(|&v| v == 2));
    assert!(samples[160..320].iter().all(|&v| v == 0));
    assert!(samples[320..400].iter().all(|&v| v == 3));
    assert!(samples[400..].iter().all(|&v| v == 4));
    let mut unsigned = Vec::new();
    let mut cursor = 0;
    write_audio_packet(
        &mut unsigned,
        AudioFormat {
            sample_format: AudioSampleFormat::U8,
            ..format
        },
        &mut cursor,
        Duration::from_millis(10),
        &[200; 80],
    )
    .unwrap();
    assert_eq!(&unsigned[..80], &[128; 80]);
    assert_eq!(&unsigned[80..], &[200; 80]);
}

#[cfg(test)]
#[test]
fn audio_queue_moves_whole_packets_and_rejects_partial_samples() {
    let root = tempfile::tempdir().unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: root.path().into(),
        system_audio: true,
        fps: 30,
    };
    let sink = NativeSink::new(&options, root.path().into()).unwrap();
    let (sender, receiver) = mpsc::sync_channel(4);
    *lock(&sink.audio) = Some(AudioState {
        format: AudioFormat {
            sample_rate: 8000,
            channels: 1,
            sample_format: AudioSampleFormat::I16,
        },
        sender: Some(sender),
        owner: None,
        cursor: Arc::default(),
        dropped: AtomicU64::new(0),
    });
    #[cfg(windows)]
    let submit =
        |bytes| sink.submit_audio_from_host(None, sink.started + Duration::from_secs(1), bytes);
    #[cfg(target_os = "macos")]
    let submit = |bytes| sink.submit_audio(Duration::ZERO, bytes);
    let bytes = vec![1, 2, 3, 4];
    let original = bytes.as_ptr();
    submit(bytes).unwrap();
    let packet = receiver.try_recv().unwrap();
    assert_eq!(packet.bytes.as_ptr(), original);
    assert!(submit(vec![1]).is_err());
    assert_eq!(receiver.try_iter().count(), 0);
    #[cfg(windows)]
    {
        // Four frames ending at 1 s, with the middle two inside a pause.
        lock(&sink.clock).pause(Duration::from_micros(999_625));
        lock(&sink.clock).resume(Duration::from_micros(999_875));
        submit(vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        let parts: Vec<_> = receiver
            .try_iter()
            .map(|p| (p.at.as_micros(), p.bytes))
            .collect();
        assert_eq!(parts, [(999_500, vec![1, 2]), (999_625, vec![7, 8])]);
    }
}

#[cfg(test)]
#[test]
fn bounded_audio_writer_uses_packet_time_and_flush_joins_it() {
    let root = tempfile::tempdir().unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: root.path().into(),
        system_audio: true,
        fps: 30,
    };
    let sink = NativeSink::new(&options, root.path().into()).unwrap();
    let format = AudioFormat {
        sample_rate: 8000,
        channels: 1,
        sample_format: AudioSampleFormat::I16,
    };
    sink.configure_audio(format).unwrap();
    thread::sleep(Duration::from_millis(20));
    sink.submit_audio(Duration::from_millis(100), 7i16.to_le_bytes().repeat(80))
        .unwrap();
    sink.flush_audio().unwrap();
    let bytes = fs::read(root.path().join("system-audio.pcm")).unwrap();
    assert_eq!(bytes.len(), 1760);
    assert!(bytes[..1600].iter().all(|&v| v == 0));
    assert_eq!(&bytes[1600..], &7i16.to_le_bytes().repeat(80));
    assert_eq!(sink.audio_format(), Some(format));
}
pub(super) struct NativeSink {
    _lease: SessionLease,
    pub directory: PathBuf,
    pub fps: u32,
    started: Instant,
    clock: Arc<Mutex<super::clock::CaptureClock>>,
    pub controls: RecordingControls,
    pointer: Mutex<super::tracks::PointerWriter>,
    stop: Arc<AtomicBool>,
    pub video: Mutex<FrameSchedule>,
    painter: Mutex<Option<FramePainter>>,
    has_painter: AtomicBool,
    state: Arc<Mutex<RecordingSnapshot>>,
    audio: Mutex<Option<AudioState>>,
}
/// BGRA pixels borrowed from the capture until the painter actually writes.
/// Reuse one encoder-owned allocation across slots, never a previous slot's pixels.
pub struct FramePixels<'a> {
    source: &'a [u8],
    scratch: &'a mut Vec<u8>,
}

impl std::ops::Deref for FramePixels<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        if self.scratch.is_empty() {
            self.source
        } else {
            self.scratch
        }
    }
}

impl std::ops::DerefMut for FramePixels<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        if self.scratch.is_empty() {
            self.scratch.extend_from_slice(self.source);
        }
        self.scratch
    }
}

pub type FramePainter =
    Box<dyn FnMut(Duration, u32, u32, &mut FramePixels<'_>) -> Result<(), String> + Send>;
impl NativeSink {
    pub(super) fn frame_buffer(&self, length: usize) -> Vec<u8> {
        let spare = std::mem::take(&mut lock(&self.video).spare);
        if spare.capacity() == length {
            spare
        } else {
            Vec::with_capacity(length)
        }
    }

    pub fn set_frame_painter(&self, painter: Option<FramePainter>) {
        let mut slot = lock(&self.painter);
        *slot = painter;
        self.has_painter.store(slot.is_some(), Ordering::Release);
    }
    pub fn paint_frame<'a>(
        &self,
        at: Duration,
        frame: &'a VideoFrame,
        scratch: &'a mut Vec<u8>,
    ) -> Result<&'a [u8], String> {
        scratch.clear();
        if self.has_painter.load(Ordering::Acquire)
            && let Some(painter) = lock(&self.painter).as_mut()
        {
            painter(
                // A sample rounded back to its nearest slot (or the final
                // sample before stop) must include marks already on it. For a
                // repeated picture, advance the annotations with media time.
                at.max(frame.at),
                frame.width,
                frame.height,
                &mut FramePixels {
                    source: &frame.bgra,
                    scratch,
                },
            )?;
        }
        Ok(if scratch.is_empty() {
            &frame.bgra
        } else {
            scratch
        })
    }
    #[cfg(test)]
    pub fn new(options: &RecordingOptions, directory: PathBuf) -> Result<Self, String> {
        Self::with_controls(options, directory, RecordingControls::default())
    }
    pub fn with_controls(
        options: &RecordingOptions,
        directory: PathBuf,
        controls: RecordingControls,
    ) -> Result<Self, String> {
        let lease = SessionLease::acquire(&directory)?;
        let pointer = super::tracks::PointerWriter::new(&directory, controls)?;
        write_json(
            &directory.join("session.json"),
            &serde_json::json!({
                "schema":1, "target":options.target, "fps":options.fps, "system_audio":options.system_audio, "quality":controls.quality,
                "destination":options.destination, "source_retained_until_explicit_discard":true
            }),
        )?;
        super::recovery::begin(&directory)?;
        Ok(Self {
            _lease: lease,
            directory: directory.clone(),
            fps: options.fps,
            started: Instant::now(),
            clock: Arc::new(Mutex::new(super::clock::CaptureClock::default())),
            controls,
            pointer: Mutex::new(pointer),
            stop: Arc::new(AtomicBool::new(false)),
            video: Mutex::new(FrameSchedule::default()),
            painter: Mutex::new(None),
            has_painter: AtomicBool::new(false),
            audio: Mutex::new(None),
            state: Arc::new(Mutex::new(RecordingSnapshot {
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
                recovery_warning: None,
            })),
        })
    }
    pub fn elapsed(&self) -> Duration {
        lock(&self.clock).elapsed(self.started.elapsed())
    }
    pub fn paused(&self) -> bool {
        lock(&self.clock).paused()
    }
    pub fn pause(&self) {
        let mut state = lock(&self.state);
        if state.phase == RecordingPhase::Recording {
            lock(&self.clock).pause(self.started.elapsed());
            state.phase = RecordingPhase::Paused;
        }
    }
    pub fn resume(&self) {
        let mut state = lock(&self.state);
        if state.phase == RecordingPhase::Paused {
            lock(&self.clock).resume(self.started.elapsed());
            state.phase = RecordingPhase::Recording;
        }
    }
    pub fn submit_pointer(&self, x: i32, y: i32, visible: bool, buttons: u8) -> Result<(), String> {
        lock(&self.pointer).submit(
            super::tracks::PointerSample {
                at: self.elapsed(),
                x,
                y,
                visible,
                buttons,
                pressed: 0,
            },
            !self.paused() && !self.is_stopping(),
        )
    }
    #[cfg(target_os = "macos")]
    pub fn submit_cursor(&self, x: i32, y: i32, visible: bool) -> Result<(), String> {
        let mut pointer = lock(&self.pointer);
        let buttons = pointer.buttons();
        pointer.submit(
            super::tracks::PointerSample {
                at: self.elapsed(),
                x,
                y,
                visible,
                buttons,
                pressed: 0,
            },
            !self.paused() && !self.is_stopping(),
        )
    }
    pub fn flush_pointer(&self) -> Result<(), String> {
        lock(&self.pointer).finish()
    }
    #[cfg(target_os = "macos")]
    pub fn timestamp_from_host(&self, sample_host: Duration, now_host: Duration) -> Duration {
        let elapsed = self.elapsed();
        if sample_host <= now_host {
            elapsed.saturating_sub(now_host - sample_host)
        } else {
            elapsed.saturating_add(sample_host - now_host)
        }
    }
    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        let mut state = lock(&self.state);
        if matches!(
            state.phase,
            RecordingPhase::Starting | RecordingPhase::Recording | RecordingPhase::Paused
        ) {
            state.elapsed = self.elapsed();
            state.phase = RecordingPhase::Stopping;
        }
    }
    pub fn snapshot(&self) -> RecordingSnapshot {
        let mut snapshot = lock(&self.state).clone();
        if matches!(
            snapshot.phase,
            RecordingPhase::Starting | RecordingPhase::Recording | RecordingPhase::Paused
        ) {
            snapshot.elapsed = self.elapsed();
        }
        snapshot
    }
    pub fn submit_video(&self, width: u32, height: u32, bgra: Vec<u8>) -> Result<(), String> {
        if self.paused() || self.is_stopping() {
            return Ok(());
        }
        let length = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Native frame size overflow")?;
        if width < 2 || height < 2 || width > 16384 || height > 16384 || length != bgra.len() {
            return Err("Invalid native BGRA frame".into());
        }
        lock(&self.video).push(VideoFrame {
            at: self.elapsed(),
            width,
            height,
            bgra,
        });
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
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(self.directory.join("system-audio.pcm"))
            .map_err(|e| e.to_string())?;
        write_json(&self.directory.join("audio.json"), &format)?;
        let (sender, receiver) = mpsc::sync_channel::<AudioPacket>(4);
        let cursor = Arc::new(AtomicU64::new(0));
        let position = cursor.clone();
        let stop = self.stop.clone();
        let shared = self.state.clone();
        let started = self.started;
        let clock = self.clock.clone();
        let owner = thread::Builder::new()
            .name("recording-pcm-writer".into())
            .spawn(move || {
                let result = (|| {
                    let mut frames = 0;
                    for packet in receiver {
                        write_audio_packet(
                            &mut file,
                            format,
                            &mut frames,
                            packet.at,
                            &packet.bytes,
                        )?;
                        position.store(frames, Ordering::Release);
                    }
                    file.flush()
                        .and_then(|_| file.sync_all())
                        .map_err(|e| format!("Flush system audio: {e}"))
                })();
                if let Err(error) = &result {
                    stop.store(true, Ordering::Release);
                    let mut state = lock(&shared);
                    state.error.get_or_insert(error.clone());
                    if matches!(
                        state.phase,
                        RecordingPhase::Starting
                            | RecordingPhase::Recording
                            | RecordingPhase::Paused
                    ) {
                        state.phase = RecordingPhase::Stopping;
                        state.elapsed = lock(&clock).elapsed(started.elapsed());
                    }
                }
                result
            })
            .map_err(|e| e.to_string())?;
        *audio = Some(AudioState {
            format,
            sender: Some(sender),
            owner: Some(owner),
            cursor,
            dropped: AtomicU64::new(0),
        });
        lock(&self.state).system_audio = SystemAudioStatus::Capturing;
        Ok(())
    }
    #[cfg(windows)]
    pub fn submit_audio_from_host(
        &self,
        host_time: Option<(Duration, Duration)>,
        received_at: Instant,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        if self.is_stopping() {
            return Ok(());
        }
        let format = lock(&self.audio)
            .as_ref()
            .ok_or("Audio format not configured")?
            .format;
        let alignment = usize::from(format.channels) * format.sample_format.bytes();
        if bytes.len() % alignment != 0 || bytes.len() > 16 * 1024 * 1024 {
            return Err("Misaligned system-audio samples".into());
        }
        let frames = bytes.len() / alignment;
        let segments = lock(&self.clock).audio_segments(
            host_time,
            received_at.saturating_duration_since(self.started),
            frames,
            format.sample_rate,
        );
        if let [(at, range)] = segments.as_slice()
            && *range == (0..frames)
        {
            return self.enqueue_audio(*at, bytes);
        }
        for (at, range) in segments {
            let part = bytes[range.start * alignment..range.end * alignment].to_vec();
            self.enqueue_audio(at, part)?;
        }
        Ok(())
    }
    #[cfg(any(target_os = "macos", test))]
    pub fn submit_audio(&self, first_sample_at: Duration, bytes: Vec<u8>) -> Result<(), String> {
        if self.paused() || self.is_stopping() {
            return Ok(());
        }
        self.enqueue_audio(first_sample_at, bytes)
    }
    fn enqueue_audio(&self, first_sample_at: Duration, bytes: Vec<u8>) -> Result<(), String> {
        let audio = lock(&self.audio);
        let audio = audio.as_ref().ok_or("Audio format not configured")?;
        let alignment = usize::from(audio.format.channels) * audio.format.sample_format.bytes();
        if bytes.len() % alignment != 0 || bytes.len() > 16 * 1024 * 1024 {
            return Err("Misaligned system-audio samples".into());
        }
        if bytes.is_empty() {
            return Ok(());
        }
        match audio
            .sender
            .as_ref()
            .ok_or("System-audio writer already settled")?
            .try_send(AudioPacket {
                at: first_sample_at,
                bytes,
            }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                audio.dropped.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => Err("System-audio writer stopped".into()),
        }
    }
    pub fn audio_unavailable(&self, reason: String) {
        lock(&self.state).system_audio = SystemAudioStatus::Unavailable(reason);
    }
    pub fn audio_format(&self) -> Option<AudioFormat> {
        lock(&self.audio)
            .as_ref()
            .filter(|a| a.cursor.load(Ordering::Acquire) > 0)
            .map(|a| a.format)
    }
    pub fn flush_audio(&self) -> Result<(), String> {
        if let Some(audio) = lock(&self.audio).as_mut() {
            audio.close()?;
            let dropped = audio.dropped.load(Ordering::Relaxed);
            if dropped > 0 {
                write_json(
                    &self.directory.join("audio-dropped.json"),
                    &serde_json::json!({"packets":dropped,"policy":"bounded queue, missing samples padded at next timestamp"}),
                )?;
                self.audio_unavailable(format!(
                    "{dropped} system-audio packets were dropped while storage was busy"
                ));
            }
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
        let failed = state.phase == RecordingPhase::Failed;
        if let Err(error) = super::recovery::finish(&self.directory, failed) {
            state.recovery_warning = Some(error);
        }
        *lock(&self.video) = FrameSchedule::default();
    }
}

#[test]
fn lazy_painter_only_copies_slots_with_visible_marks() {
    let root = tempfile::tempdir().unwrap();
    let sink = NativeSink::new(
        &RecordingOptions {
            target: RecordingTarget::Display(1),
            destination: root.path().into(),
            system_audio: false,
            fps: 30,
        },
        root.path().into(),
    )
    .unwrap();
    let frame = VideoFrame {
        at: Duration::ZERO,
        width: 2,
        height: 2,
        bgra: vec![7; 16],
    };
    sink.set_frame_painter(Some(Box::new(|at, _, _, pixels| {
        assert_eq!(pixels[0], 7);
        if at.as_millis() == 33 {
            pixels[0] = 9;
            pixels[1] = 8;
        }
        Ok(())
    })));
    let mut scratch = Vec::new();
    for ms in [0, 33, 66, 33, 99] {
        let result = sink
            .paint_frame(Duration::from_millis(ms), &frame, &mut scratch)
            .unwrap();
        if ms == 33 {
            assert_eq!(&result[..2], &[9, 8]);
        } else {
            assert!(std::ptr::eq(result, frame.bgra.as_slice()));
        }
        assert_eq!(frame.bgra, [7; 16]);
    }
    let tail = VideoFrame {
        at: Duration::from_millis(1010),
        ..frame
    };
    sink.set_frame_painter(Some(Box::new(|at, _, _, pixels| {
        if at >= Duration::from_millis(1006) {
            pixels[0] = 0;
        }
        Ok(())
    })));
    let marked = sink
        .paint_frame(Duration::from_millis(1000), &tail, &mut scratch)
        .unwrap();
    assert_eq!(marked[0], 0);
    assert_eq!(tail.bgra[0], 7);
}
