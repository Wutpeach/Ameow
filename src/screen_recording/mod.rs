mod audio_preview;
mod clock;
mod media;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
mod preferences;
mod sink;
#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "macos"))]
mod tests_macos;
#[cfg(all(test, windows))]
mod tests_windows;
mod tracks;

pub use audio_preview::{AudioPreview, AudioPreviewPhase, AudioPreviewSnapshot};
pub use media::{ExportJob, ExportSnapshot, MediaRuntime};
pub use preferences::{ExportTracks, RecordingControls, RecordingPreferences, RecordingQuality};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
pub use tracks::PreparedPreview;

/// Desktop pixel bounds, using screen_capture's display atlas on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RecordingTarget {
    Region(CaptureRect),
    Display(u64),
    Window(u64),
}
#[derive(Clone, Debug)]
pub struct RecordingOptions {
    pub target: RecordingTarget,
    pub destination: PathBuf,
    pub system_audio: bool,
    pub fps: u32,
}
#[derive(Clone, Debug)]
pub struct CaptureTarget {
    pub id: u64,
    pub label: String,
    pub bounds: CaptureRect,
}
#[derive(Clone, Debug)]
pub struct RecordingTargets {
    pub displays: Vec<CaptureTarget>,
    pub windows: Vec<CaptureTarget>,
}
#[cfg(target_os = "macos")]
pub fn pointer_permission() -> bool {
    platform::pointer_permission()
}
#[cfg(target_os = "macos")]
pub fn request_pointer_permission() -> bool {
    platform::request_pointer_permission()
}
pub fn available_targets() -> Result<RecordingTargets, String> {
    platform::available_targets()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordingPhase {
    Starting,
    Recording,
    Paused,
    Stopping,
    Ready,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemAudioStatus {
    Disabled,
    Starting,
    Capturing,
    Captured,
    Unavailable(String),
}
#[derive(Clone, Debug)]
pub struct RecordingSnapshot {
    pub phase: RecordingPhase,
    pub elapsed: Duration,
    pub system_audio: SystemAudioStatus,
    pub source: Option<RecordedSource>,
    pub recovery_directory: PathBuf,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecordedSource {
    pub path: PathBuf,
    pub recovery_directory: PathBuf,
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
    pub has_system_audio: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: Duration,
    pub end: Duration,
}
#[derive(Clone, Debug)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub at: Duration,
}
#[derive(Clone, Debug)]
pub enum ExportFormat {
    Mp4,
    Gif { max_width: u32, fps: u32 },
}
#[derive(Clone, Debug)]
pub struct ExportOptions {
    pub range: TimeRange,
    pub destination: PathBuf,
    pub format: ExportFormat,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportPhase {
    Encoding,
    Complete,
    Cancelled,
    Failed,
}

pub struct RecordingSession {
    sink: Arc<sink::NativeSink>,
    owner: Mutex<Option<JoinHandle<()>>>,
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
impl RecordingSession {
    pub fn start(options: RecordingOptions, runtime: MediaRuntime) -> Result<Self, String> {
        Self::start_with_controls(options, RecordingControls::default(), runtime)
    }
    pub fn start_with_controls(
        mut options: RecordingOptions,
        controls: RecordingControls,
        runtime: MediaRuntime,
    ) -> Result<Self, String> {
        if !(1..=60).contains(&options.fps) {
            return Err("Recording frame rate must be between 1 and 60".into());
        }
        if let RecordingTarget::Region(rect) = options.target {
            if rect.width < 2
                || rect.height < 2
                || rect.width > 16384
                || rect.height > 16384
                || i64::from(rect.x) + i64::from(rect.width) > i64::from(i32::MAX)
                || i64::from(rect.y) + i64::from(rect.height) > i64::from(i32::MAX)
            {
                return Err("Invalid recording region".into());
            }
        }
        fs::create_dir_all(&options.destination)
            .map_err(|e| format!("Recording destination: {e}"))?;
        options.destination = fs::canonicalize(&options.destination).map_err(|e| e.to_string())?;
        let directory = tempfile::Builder::new()
            .prefix(".ameow-recording-")
            .tempdir_in(&options.destination)
            .map_err(|e| format!("Create recording recovery directory: {e}"))?
            .keep();
        let sink = Arc::new(sink::NativeSink::with_controls(
            &options, directory, controls,
        )?);
        runtime.register_session(&sink.directory, &options.destination)?;
        let shared = sink.clone();
        let owner = thread::Builder::new()
            .name("screen-recording-owner".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    record(&options, &runtime, &shared)
                }));
                if result.is_err() {
                    shared.fail("Native recording owner panicked; recovery files retained".into());
                    shared.finish(None);
                }
            })
            .map_err(|e| format!("Start recording owner: {e}"))?;
        Ok(Self {
            sink,
            owner: Mutex::new(Some(owner)),
        })
    }
    pub fn snapshot(&self) -> RecordingSnapshot {
        self.sink.snapshot()
    }
    pub fn pause(&self) {
        self.sink.pause();
    }
    pub fn resume(&self) {
        self.sink.resume();
    }
    pub fn stop(&self) {
        self.sink.request_stop();
    }
    pub fn wait(&self) -> RecordingSnapshot {
        self.stop();
        let mut owner = lock(&self.owner);
        if let Some(handle) = owner.take() {
            let _ = handle.join();
        }
        self.snapshot()
    }
}
impl Drop for RecordingSession {
    fn drop(&mut self) {
        self.wait();
    }
}
fn record(options: &RecordingOptions, runtime: &MediaRuntime, sink: &Arc<sink::NativeSink>) {
    let encode_sink = sink.clone();
    let encode_runtime = runtime.clone();
    let encoder = thread::Builder::new()
        .name("screen-recording-encoder".into())
        .spawn(move || media::encode_capture(&encode_runtime, &encode_sink));
    let encoder = match encoder {
        Ok(owner) => owner,
        Err(e) => {
            sink.fail(e.to_string());
            sink.finish(None);
            return;
        }
    };
    let capture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        platform::capture(options, sink.clone())
    }))
    .unwrap_or_else(|_| Err("Native capture panicked; captured material retained".into()));
    if let Err(error) = capture {
        sink.fail(error);
    }
    let settle_started = std::env::var_os("AMEOW_RECORDING_TRACE")
        .is_some()
        .then(Instant::now);
    sink.request_stop();
    let result = encoder
        .join()
        .unwrap_or_else(|_| Err("Recording encoder panicked".into()));
    if let Err(error) = result {
        sink.fail(error);
    }
    if let Err(error) = sink.flush_pointer() {
        sink.fail(error);
    }
    if let Err(error) = sink.flush_audio() {
        sink.fail(error);
    }
    let source = match media::settle_capture(runtime, sink) {
        Ok(source) => source,
        Err(error) => {
            sink.fail(error);
            None
        }
    };
    let source_ready = source.is_some();
    sink.finish(source);
    if let Some(started) = settle_started {
        eprintln!(
            "recording_trace phase=settlement_after_capture phase_ms={} source_ready={}",
            started.elapsed().as_millis(),
            source_ready,
        );
    }
}
impl RecordedSource {
    pub fn full_range(&self) -> TimeRange {
        TimeRange {
            start: Duration::ZERO,
            end: self.duration,
        }
    }
    pub fn preview_frame(
        &self,
        runtime: &MediaRuntime,
        at: Duration,
        max_width: u32,
    ) -> Result<PreviewFrame, String> {
        media::preview_frame(self, runtime, at, max_width)
    }
    pub fn save_selection(&self, range: TimeRange) -> Result<(), String> {
        validate_range(self, range)?;
        write_json(&self.recovery_directory.join("selection.json"), &range)
    }
    pub fn saved_selection(&self) -> TimeRange {
        fs::read(self.recovery_directory.join("selection.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .filter(|range| validate_range(self, *range).is_ok())
            .unwrap_or_else(|| self.full_range())
    }
}
pub(super) fn validate_range(source: &RecordedSource, range: TimeRange) -> Result<(), String> {
    if range.start >= range.end || range.end > source.duration {
        return Err("Select an interval within the recording".into());
    }
    Ok(())
}
pub(super) fn decimal_time(value: Duration) -> String {
    format!("{:.6}", value.as_secs_f64())
}
pub(super) fn write_json(path: &std::path::Path, value: &impl Serialize) -> Result<(), String> {
    use std::io::Write;
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Metadata directory missing")?)
            .map_err(|e| e.to_string())?;
    temp.write_all(&serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct RecoverableRecording {
    pub recovery_directory: PathBuf,
    pub destination: PathBuf,
    pub source: Option<RecordedSource>,
    pub selection: Option<TimeRange>,
}
/// Scan the frozen destination. Unfinalized sessions are returned too, with a retry entry.
pub fn recoverable_sources(
    destination: &std::path::Path,
) -> Result<Vec<RecoverableRecording>, String> {
    if !destination.exists() {
        return Ok(Vec::new());
    }
    let destination = fs::canonicalize(destination).map_err(|e| e.to_string())?;
    let mut sources = Vec::new();
    for entry in fs::read_dir(&destination).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".ameow-recording-")
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let directory = entry.path();
        if !directory.join("session.json").is_file() {
            continue;
        }
        let Ok(_lease) = sink::SessionLease::acquire(&directory) else {
            continue;
        };
        let source = fs::read(directory.join("source.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<RecordedSource>(&bytes).ok())
            .filter(|s| s.path.is_file() && s.recovery_directory == directory);
        let selection = source.as_ref().map(RecordedSource::saved_selection);
        let frozen_destination = fs::read(directory.join("session.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| {
                value
                    .get("destination")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| destination.clone());
        sources.push(RecoverableRecording {
            recovery_directory: directory,
            destination: frozen_destination,
            source,
            selection,
        });
    }
    Ok(sources)
}
impl RecoverableRecording {
    /// Retry interrupted muxing from retained encoded video and PCM. Run in the background.
    pub fn retry_finalize(&self, runtime: &MediaRuntime) -> Result<RecordedSource, String> {
        let _lease = sink::SessionLease::acquire(&self.recovery_directory)?;
        media::recover_capture(runtime, &self.recovery_directory)
    }
}

/// Scan the tool-owned index even if the user's current output directory has changed.
pub fn recoverable_sources_from_catalog(
    cache_root: &std::path::Path,
) -> Result<Vec<RecoverableRecording>, String> {
    let catalog = cache_root.join("screen-recording-recovery");
    if !catalog.exists() {
        return Ok(Vec::new());
    }
    let mut destinations = std::collections::BTreeSet::new();
    for entry in fs::read_dir(catalog).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let Some(value) = fs::read(entry.path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            continue;
        };
        if let Some(destination) = value.get("destination").and_then(|s| s.as_str()) {
            destinations.insert(PathBuf::from(destination));
        }
    }
    let mut recordings = Vec::new();
    for destination in destinations {
        if destination.is_dir() {
            recordings.extend(recoverable_sources(&destination)?);
        }
    }
    Ok(recordings)
}
