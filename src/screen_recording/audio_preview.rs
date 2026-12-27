use super::*;
use std::{
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(windows)]
#[path = "audio_output_windows.rs"]
mod output;
#[cfg(target_os = "macos")]
#[path = "audio_output_macos.rs"]
mod output;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioPreviewPhase {
    Starting,
    Playing,
    Stopping,
    Settled,
    Failed,
}
#[derive(Clone, Debug)]
pub struct AudioPreviewSnapshot {
    pub phase: AudioPreviewPhase,
    pub position: Duration,
    pub settled: bool,
    pub error: Option<String>,
}
pub struct AudioPreview {
    state: Arc<Mutex<AudioPreviewSnapshot>>,
    stop: Arc<AtomicBool>,
    owner: Mutex<Option<JoinHandle<()>>>,
}
impl AudioPreview {
    pub fn start(
        source: RecordedSource,
        runtime: MediaRuntime,
        start: Duration,
        end: Duration,
    ) -> Result<Self, String> {
        Self::start_at_speed(source, runtime, start, end, 1.0)
    }
    /// Positions in snapshots and start/end are always in source time.
    pub fn start_at_speed(
        source: RecordedSource,
        runtime: MediaRuntime,
        start: Duration,
        end: Duration,
        speed: f64,
    ) -> Result<Self, String> {
        let range = TimeRange { start, end };
        validate_range(&source, range)?;
        VideoEdits {
            speed,
            ..VideoEdits::default()
        }
        .validate(&source)?;
        if !source.has_system_audio {
            return Err("This recording has no system-audio stream".into());
        }
        let state = Arc::new(Mutex::new(AudioPreviewSnapshot {
            phase: AudioPreviewPhase::Starting,
            position: start,
            settled: false,
            error: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let shared_stop = stop.clone();
        let shared_state = state.clone();
        let owner = thread::Builder::new()
            .name("recording-audio-preview".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    play(&source, &runtime, range, speed, &shared_stop, &shared_state)
                }))
                .unwrap_or_else(|_| Err("Audio preview owner panicked".into()));
                let mut state = lock(&shared_state);
                state.settled = true;
                if shared_stop.load(Ordering::Acquire) || result.is_ok() {
                    state.phase = AudioPreviewPhase::Settled;
                } else {
                    state.phase = AudioPreviewPhase::Failed;
                    state.error = result.err();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            state,
            stop,
            owner: Mutex::new(Some(owner)),
        })
    }
    pub fn snapshot(&self) -> AudioPreviewSnapshot {
        lock(&self.state).clone()
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        let mut state = lock(&self.state);
        if !state.settled {
            state.phase = AudioPreviewPhase::Stopping;
        }
    }
    pub fn wait(&self) -> AudioPreviewSnapshot {
        let mut owner = lock(&self.owner);
        if let Some(owner) = owner.take() {
            let _ = owner.join();
        }
        self.snapshot()
    }
}
impl Drop for AudioPreview {
    fn drop(&mut self) {
        self.stop();
        self.wait();
    }
}

struct DecoderStopOwner {
    done: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
}
impl DecoderStopOwner {
    fn new(process: &media::StreamingProcess, stop: Arc<AtomicBool>) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let termination = process.terminator();
        let owner = thread::spawn(move || {
            while !finished.load(Ordering::Acquire) {
                if stop.load(Ordering::Acquire) {
                    termination.terminate();
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            done,
            owner: Some(owner),
        }
    }
}
impl Drop for DecoderStopOwner {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}
fn play(
    source: &RecordedSource,
    runtime: &MediaRuntime,
    range: TimeRange,
    speed: f64,
    stop: &Arc<AtomicBool>,
    state: &Mutex<AudioPreviewSnapshot>,
) -> Result<(), String> {
    let mut output = output::AudioOutput::open()?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let process = runtime.audio_decoder(source, range, speed)?;
    let mut pipe = lock(&process.child)
        .stdout
        .take()
        .ok_or("Audio preview decoder output missing")?;
    let monitor = DecoderStopOwner::new(&process, stop.clone());
    let mut bytes = [0u8; 8192];
    let mut pending = Vec::with_capacity(8200);
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let length = pipe
            .read(&mut bytes)
            .map_err(|e| format!("Read audio preview samples: {e}"))?;
        if length == 0 {
            break;
        }
        pending.extend_from_slice(&bytes[..length]);
        let aligned = pending.len() / 8 * 8;
        if aligned > 0 {
            let samples: Vec<f32> = pending[..aligned]
                .chunks_exact(4)
                .map(|sample| f32::from_le_bytes(sample.try_into().unwrap()))
                .collect();
            output.write(&samples, stop)?;
            let position = range.start
                + Duration::from_secs_f64(output.played_frames() as f64 / 48000. * speed);
            let mut state = lock(state);
            if !stop.load(Ordering::Acquire) {
                state.phase = AudioPreviewPhase::Playing;
            }
            state.position = position.min(range.end);
            pending.drain(..aligned);
        }
    }
    drop(pipe);
    if !stop.load(Ordering::Acquire) {
        if !pending.is_empty() {
            return Err("Audio preview decoder ended with a partial PCM frame".into());
        }
        output.drain(stop)?;
    }
    drop(monitor);
    if stop.load(Ordering::Acquire) {
        process.terminator().terminate();
        lock(&process.child)
            .wait()
            .map_err(|error| format!("Settle audio preview decoder: {error}"))?;
    }
    if !stop.load(Ordering::Acquire) {
        let started = Instant::now();
        loop {
            if let Some(status) = lock(&process.child).try_wait().map_err(|e| e.to_string())? {
                if !status.success() {
                    return Err(format!("Audio preview decoder failed: {status}"));
                }
                break;
            }
            if started.elapsed() > Duration::from_secs(5) {
                return Err("Audio preview decoder did not finish".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        lock(state).position = range.end;
    }
    output.close()?;
    process.verify_settled()?;
    drop(process);
    drop(output);
    Ok(())
}
