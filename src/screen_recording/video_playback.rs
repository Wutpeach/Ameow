use super::*;
use std::{
    collections::VecDeque,
    io::{self, Read},
    process::{Command, Stdio},
    sync::{
        Condvar, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
};

// The window requests frames about every 30 ms. Source-clock timestamps and
// a fixed cadence make skipped frames deterministic without per-frame probes.
const FPS: u32 = 30;
const CACHE_FRAMES: usize = 4;

struct PlaybackState {
    frames: VecDeque<PreviewFrame>,
    requested: Duration,
    error: Option<String>,
}
struct Shared {
    state: Mutex<PlaybackState>,
    wake: Condvar,
    stop: AtomicBool,
}

/// A bounded, asynchronous decoder. Dropping it requests cancellation without joining.
pub struct VideoPlayback {
    shared: Arc<Shared>,
    range: TimeRange,
}

impl PreparedPreview {
    /// Start decoding in the background. All times, including `frame`, are source times.
    pub fn play(
        self: &Arc<Self>,
        runtime: &MediaRuntime,
        range: TimeRange,
        max_width: u32,
    ) -> Result<VideoPlayback, String> {
        validate_range(&self.source, range)?;
        self.edits.validate(&self.source)?;
        let dimensions = media::preview_dimensions(&self.source, self.edits, max_width)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(PlaybackState {
                frames: VecDeque::new(),
                requested: range.start,
                error: None,
            }),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let worker_shared = shared.clone();
        let prepared = self.clone();
        let runtime = runtime.clone();
        thread::Builder::new()
            .name("recording-video-preview".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    decode(prepared, runtime, range, dimensions, &worker_shared)
                }))
                .unwrap_or_else(|_| Err("Video preview decoder panicked".into()));
                if let Err(error) = result {
                    if !worker_shared.stop.load(Ordering::Acquire) {
                        lock(&worker_shared.state).error = Some(error);
                    }
                }
            })
            .map_err(|e| format!("Start video preview worker: {e}"))?;
        Ok(VideoPlayback { shared, range })
    }
}

impl VideoPlayback {
    /// Take the newest decoded frame at or before `at`. None means retain the last displayed frame.
    /// Discard this object and call `play` again after seeking backwards.
    pub fn frame(&self, at: Duration) -> Result<Option<PreviewFrame>, String> {
        if at < self.range.start || at > self.range.end {
            return Err("Preview time is outside the selected interval".into());
        }
        if self.shared.stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        let mut state = match self.shared.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
        };
        state.requested = at;
        let mut newest = None;
        while state.frames.front().is_some_and(|frame| frame.at <= at) {
            newest = state.frames.pop_front();
        }
        let error = if newest.is_none() {
            state.error.clone()
        } else {
            None
        };
        drop(state);
        self.shared.wake.notify_all();
        if let Some(error) = error {
            return Err(error);
        }
        Ok(newest)
    }
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake.notify_all();
    }
}
impl Drop for VideoPlayback {
    fn drop(&mut self) {
        self.stop();
    }
}

fn decode(
    prepared: Arc<PreparedPreview>,
    runtime: MediaRuntime,
    range: TimeRange,
    (width, height, size): (u32, u32, usize),
    shared: &Arc<Shared>,
) -> Result<(), String> {
    if shared.stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut filters = Vec::new();
    if let Some(overlay) = &prepared.overlay {
        filters.push(format!("setpts=PTS+{}/TB", decimal_time(range.start)));
        filters.push(tracks::filter(overlay));
    }
    if let Some(crop) = prepared.edits.crop {
        filters.push("format=rgba".into());
        filters.push(media::crop_filter(crop));
    }
    filters.push("setpts=PTS-STARTPTS".into());
    filters.push(format!("fps={FPS}:start_time=0"));
    filters.push(format!("scale={width}:{height}"));
    let mut command = Command::new(runtime.lease.file("ffmpeg.exe")?);
    command
        .args(["-v", "error", "-nostdin", "-ss"])
        .arg(decimal_time(range.start))
        .arg("-t")
        .arg(decimal_time(range.end - range.start))
        .arg("-i")
        .arg(&prepared.source.path)
        .args(["-an", "-vf"])
        .arg(filters.join(","))
        .args([
            "-pix_fmt", "rgba", "-threads", "2", "-f", "rawvideo", "pipe:1",
        ])
        .current_dir(&prepared.source.recovery_directory)
        .env_clear()
        .envs(
            runtime
                .requirements
                .environment(&prepared.source.recovery_directory)?,
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("Start video preview decoder: {e}"))?;
    let process = media::StreamingProcess::new(child)?;
    let mut pipe = lock(&process.child)
        .stdout
        .take()
        .ok_or("Video preview decoder output missing")?;
    let finished = Arc::new(AtomicBool::new(false));
    let watchdog_finished = finished.clone();
    let watchdog_shared = shared.clone();
    let termination = process.terminator();
    let watchdog = thread::Builder::new()
        .name("video-preview-stop".into())
        .spawn(move || {
            while !watchdog_finished.load(Ordering::Acquire) {
                if watchdog_shared.stop.load(Ordering::Acquire) {
                    termination.terminate();
                    break;
                }
                thread::park_timeout(Duration::from_millis(10));
            }
        })
        .map_err(|e| format!("Start video preview stop monitor: {e}"))?;
    let result = (|| {
        let mut index = 0u64;
        loop {
            if shared.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let mut state = lock(&shared.state);
            while state.frames.len() >= CACHE_FRAMES && !shared.stop.load(Ordering::Acquire) {
                state = shared
                    .wake
                    .wait_timeout(state, Duration::from_millis(20))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            drop(state);
            if shared.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let mut pixels = vec![0; size];
            let mut filled = 0;
            while filled < size {
                match pipe.read(&mut pixels[filled..]) {
                    Ok(0) if filled == 0 => return Ok(()),
                    Ok(0) => return Err("Video preview decoder ended with a partial frame".into()),
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(format!("Read video preview frame: {e}")),
                }
            }
            let at = range.start + Duration::from_secs_f64(index as f64 / f64::from(FPS));
            index += 1;
            if at >= range.end {
                continue;
            }
            let frame = PreviewFrame {
                width,
                height,
                rgba: pixels,
                at,
            };
            let mut state = lock(&shared.state);
            if frame.at <= state.requested
                && state
                    .frames
                    .back()
                    .is_some_and(|prior| prior.at <= state.requested)
            {
                state.frames.pop_back();
            }
            state.frames.push_back(frame);
        }
    })();
    drop(pipe);
    if result.is_err() || shared.stop.load(Ordering::Acquire) {
        process.terminator().terminate();
    }
    let status = loop {
        let status = { lock(&process.child).try_wait() };
        match status {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(error) => break Err(format!("Settle video preview decoder: {error}")),
        }
    };
    finished.store(true, Ordering::Release);
    watchdog.thread().unpark();
    let _ = watchdog.join();
    let status = status?;
    process.verify_settled()?;
    result?;
    if !shared.stop.load(Ordering::Acquire) && !status.success() {
        return Err(format!("Video preview decoder failed: {status}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::process_supervisor::Control;

    #[test]
    fn frame_returns_latest_due_without_waiting_and_respects_stop() {
        let time = Duration::from_millis;
        let frames = [0, 33, 66]
            .into_iter()
            .map(|ms| PreviewFrame {
                width: 1,
                height: 1,
                rgba: vec![ms as u8; 4],
                at: time(ms),
            })
            .collect();
        let playback = VideoPlayback {
            shared: Arc::new(Shared {
                state: Mutex::new(PlaybackState {
                    frames,
                    requested: Duration::ZERO,
                    error: None,
                }),
                wake: Condvar::new(),
                stop: AtomicBool::new(false),
            }),
            range: TimeRange {
                start: Duration::ZERO,
                end: time(100),
            },
        };
        let held = lock(&playback.shared.state);
        assert!(playback.frame(time(40)).unwrap().is_none());
        drop(held);
        assert_eq!(playback.frame(time(40)).unwrap().unwrap().at, time(33));
        assert!(playback.frame(time(40)).unwrap().is_none());
        assert_eq!(playback.frame(time(80)).unwrap().unwrap().at, time(66));
        assert!(playback.frame(time(101)).is_err());
        playback.stop();
        assert!(playback.frame(time(80)).unwrap().is_none());
    }

    #[test]
    #[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
    fn continuous_preview_uses_source_time_and_stops_in_background() {
        let root = super::super::tests::evidence_root("continuous-video-preview");
        let runtime = super::super::tests::real_runtime();
        let path = root.join("source.mkv");
        runtime.run("ffmpeg.exe", vec![
            "-v".into(), "error".into(), "-f".into(), "lavfi".into(), "-i".into(),
            "color=black:s=64x32:r=30:d=3,drawbox=x=32:y=0:w=32:h=32:color=red:t=fill,drawbox=x=32:y=0:w=32:h=32:color=blue:t=fill:enable='gte(t,1)'".into(),
            "-c:v".into(), "libx264".into(), "-pix_fmt".into(), "yuv420p".into(), path.display().to_string()
        ], &root, &Control::default(), 1024, Some(Duration::from_secs(30))).unwrap();
        fs::write(
            root.join("tracks.json"),
            br#"{"clean_base":true,"cursor":false,"clicks":true}"#,
        )
        .unwrap();
        fs::write(root.join("pointer.jsonl"), "{\"at\":{\"secs\":0,\"nanos\":500000000},\"x\":48,\"y\":16,\"visible\":true,\"buttons\":1,\"pressed\":1}\n").unwrap();
        let source = RecordedSource {
            path,
            recovery_directory: root.clone(),
            duration: Duration::from_secs(3),
            width: 64,
            height: 32,
            has_system_audio: false,
        };
        let tracks = ExportTracks {
            system_audio: false,
            cursor: false,
            clicks: true,
        };
        let prepared = Arc::new(
            source
                .prepare_preview_edited(
                    tracks,
                    VideoEdits {
                        crop: Some(CaptureRect {
                            x: 32,
                            y: 0,
                            width: 32,
                            height: 32,
                        }),
                        speed: 2.0,
                    },
                )
                .unwrap(),
        );
        let range = TimeRange {
            start: Duration::from_millis(400),
            end: Duration::from_millis(2800),
        };
        let playback = prepared.play(&runtime, range, 64).unwrap();
        let receive = |at: Duration| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(frame) = playback.frame(at).unwrap() {
                    if frame.at + Duration::from_millis(35) >= at {
                        break frame;
                    }
                }
                assert!(
                    Instant::now() < deadline,
                    "continuous preview timed out at {at:?}"
                );
                thread::sleep(Duration::from_millis(10));
            }
        };
        let first = receive(Duration::from_millis(600));
        assert_eq!((first.width, first.height), (32, 32));
        assert!(
            first.rgba[0] > 150 && first.rgba[2] < 80,
            "the first crop should show red"
        );
        assert!(
            first.rgba.chunks_exact(4).any(|p| p[2] > p[0] && p[2] > 80),
            "click overlay should use original time and coordinates"
        );
        let second = receive(Duration::from_millis(1400));
        assert!(
            second.rgba[2] > 150 && second.rgba[0] < 80,
            "source-time advance should reach blue"
        );
        assert!(second.at <= Duration::from_millis(1400));
        assert!(lock(&playback.shared.state).frames.len() <= CACHE_FRAMES);
        let remaining = Arc::downgrade(&playback.shared);
        playback.stop();
        drop(playback);
        let deadline = Instant::now() + Duration::from_secs(10);
        while remaining.upgrade().is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            remaining.upgrade().is_none(),
            "the background decoder must settle after stop"
        );
        println!("Evidence: {}", root.display());
    }
}
