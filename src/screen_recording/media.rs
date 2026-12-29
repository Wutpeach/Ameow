use super::{
    sink::{AudioFormat, NativeSink, VideoFrame},
    *,
};
use crate::download::{
    process_supervisor::{self, Control, ProcessOutcome, ProcessSpec},
    runtime::{RuntimeLease, RuntimeManager, TrustedRuntimeRequirements},
};
use std::{
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};
#[cfg(test)]
#[path = "tests_edited_media.rs"]
mod edited_media_tests;

#[derive(Clone)]
pub struct MediaRuntime {
    pub(super) lease: Arc<RuntimeLease>,
    pub(super) requirements: TrustedRuntimeRequirements,
    recovery_catalog: PathBuf,
}
impl MediaRuntime {
    pub(super) fn cached(cache_root: PathBuf) -> Result<Option<Self>, String> {
        let requirements = TrustedRuntimeRequirements::compiled(
            &[
                ("ffmpeg.exe", &["-version"]),
                ("ffprobe.exe", &["-version"]),
            ],
            &[],
        );
        let lease = RuntimeManager::new(cache_root.clone())
            .prepare_cached_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})
            .map_err(|e| e.to_string())?;
        Ok(lease.map(|lease| Self {
            lease,
            requirements,
            recovery_catalog: cache_root.join("screen-recording-recovery"),
        }))
    }
    pub fn prepare(cache_root: PathBuf) -> Result<Self, String> {
        Self::prepare_with_control(cache_root, &Control::default())
    }
    pub fn prepare_with_control(cache_root: PathBuf, control: &Control) -> Result<Self, String> {
        let requirements = TrustedRuntimeRequirements::compiled(
            &[
                ("ffmpeg.exe", &["-version"]),
                ("ffprobe.exe", &["-version"]),
            ],
            &[],
        );
        let lease = RuntimeManager::new(cache_root.clone()).prepare(
            &requirements,
            control,
            Arc::new(|_| {}),
            |_| {},
        )?;
        if control.is_cancelled() {
            return Err("Recording media preparation cancelled".into());
        }
        Ok(Self {
            lease,
            requirements,
            recovery_catalog: cache_root.join("screen-recording-recovery"),
        })
    }
    pub(super) fn register_session(
        &self,
        directory: &Path,
        destination: &Path,
    ) -> Result<(), String> {
        fs::create_dir_all(&self.recovery_catalog).map_err(|e| e.to_string())?;
        let name = directory
            .file_name()
            .ok_or("Recovery source name unavailable")?;
        write_json(
            &self.recovery_catalog.join(name).with_extension("json"),
            &serde_json::json!({"directory":directory,"destination":destination}),
        )
    }
    pub(super) fn run(
        &self,
        tool: &str,
        args: Vec<String>,
        cwd: &Path,
        control: &Control,
        limit: usize,
        timeout: Option<Duration>,
    ) -> Result<ProcessOutcome, String> {
        let output = process_supervisor::run(
            ProcessSpec {
                executable: self
                    .lease
                    .file(tool)
                    .map_err(|error| format!("Media runtime unavailable: {error}"))?,
                args,
                cwd: cwd.into(),
                env: self.requirements.environment(cwd)?,
                stdout_limit: limit,
                stderr_limit: 64 * 1024,
                timeout,
            },
            control,
            Arc::new(|_| {}),
        )?;
        if !output.facts.resources_releasable() {
            return Err("Media process did not settle".into());
        }
        if control.is_cancelled() {
            return Err("Media operation cancelled".into());
        }
        if output.exit_code != 0 {
            return Err(format!(
                "Media encoder failed ({}): {}",
                output.exit_code,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(output)
    }
    pub(super) fn audio_decoder(
        &self,
        source: &RecordedSource,
        range: TimeRange,
        speed: f64,
    ) -> Result<StreamingProcess, String> {
        let mut command = Command::new(self.lease.file("ffmpeg.exe")?);
        command
            .args(["-v", "error", "-nostdin", "-ss"])
            .arg(decimal_time(range.start))
            .arg("-t")
            .arg(decimal_time(range.end - range.start))
            .arg("-i")
            .arg(&source.path)
            .arg("-af")
            .arg(audio_speed_filter(speed))
            .args([
                "-vn",
                "-ac",
                "2",
                "-ar",
                "48000",
                "-c:a",
                "pcm_f32le",
                "-threads",
                "2",
                "-f",
                "f32le",
                "pipe:1",
            ])
            .current_dir(&source.recovery_directory)
            .env_clear()
            .envs(self.requirements.environment(&source.recovery_directory)?)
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
        StreamingProcess::new(
            command
                .spawn()
                .map_err(|e| format!("Start audio preview decoder: {e}"))?,
        )
    }
}
fn audio_speed_filter(mut speed: f64) -> String {
    if speed == 1.0 {
        return "anull".into();
    }
    let mut filters = Vec::new();
    while speed > 2.0 {
        filters.push("atempo=2".to_owned());
        speed /= 2.0;
    }
    while speed < 0.5 {
        filters.push("atempo=0.5".to_owned());
        speed /= 0.5;
    }
    filters.push(format!("atempo={speed:.8}"));
    filters.join(",")
}
pub(super) fn crop_filter(crop: CaptureRect) -> String {
    format!(
        "crop={}:{}:{}:{}:exact=1",
        crop.width, crop.height, crop.x, crop.y
    )
}

pub(super) fn encode_capture(runtime: &MediaRuntime, sink: &Arc<NativeSink>) -> Result<(), String> {
    let result = encode_capture_inner(runtime, sink);
    if let Err(error) = &result {
        sink.fail(error.clone());
    }
    result
}
fn encode_capture_inner(runtime: &MediaRuntime, sink: &Arc<NativeSink>) -> Result<(), String> {
    let first = loop {
        if let Some(frame) = lock(&sink.latest).clone() {
            break frame;
        }
        if sink.is_stopping() {
            return Ok(());
        }
        if sink.elapsed() > Duration::from_secs(15) {
            return Err("No screen frames arrived within 15 seconds".into());
        }
        thread::sleep(Duration::from_millis(10));
    };
    let (width, height) = (first.width, first.height);
    let video = sink.directory.join("video.mkv");
    let mut command = Command::new(runtime.lease.file("ffmpeg.exe")?);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-n",
            "-threads",
            "2",
            "-f",
            "rawvideo",
            "-pixel_format",
            "bgra",
            "-video_size",
        ])
        .arg(format!("{width}x{height}"))
        .args([
            "-framerate",
            &sink.fps.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            sink.controls.quality.crf(),
            "-pix_fmt",
            "yuv420p",
            "-threads",
            "2",
            "-cluster_time_limit",
            "1000",
            "-flush_packets",
            "1",
            "-f",
            "matroska",
        ])
        .arg(&video)
        .current_dir(&sink.directory)
        .env_clear()
        .envs(runtime.requirements.environment(&sink.directory)?)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(
            fs::File::create(sink.directory.join("encoder.log")).map_err(|e| e.to_string())?,
        ));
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
        .map_err(|e| format!("Start recording encoder: {e}"))?;
    let process = StreamingProcess::new(child)?;
    write_json(
        &sink.directory.join("encoder-process.json"),
        &serde_json::json!({"pid":lock(&process.child).id()}),
    )?;
    let stdin = lock(&process.child)
        .stdin
        .take()
        .ok_or("Recording encoder input unavailable")?;
    let monitor = CaptureWatchdog::start(&process, sink.clone(), Duration::from_secs(15));
    let trace = std::env::var_os("AMEOW_RECORDING_TRACE").is_some();
    let mut pipe_write = Duration::ZERO;
    let mut frames = 0u64;
    let mut input = stdin;
    let result = (|| {
        let mut canvas = Vec::new();
        let mut painted = Vec::new();
        let mut schedule = FrameSchedule {
            current: first.clone(),
            pending: None,
        };
        loop {
            if monitor.drain.load(Ordering::Acquire) {
                return Err(sink.snapshot().error.unwrap_or_else(|| {
                    "Recording stopped before all frames could be written; recovery files retained"
                        .into()
                }));
            }
            let elapsed = if sink.is_stopping() {
                sink.snapshot().elapsed
            } else {
                sink.elapsed()
            };
            let expected = (elapsed.as_secs_f64() * f64::from(sink.fps)).ceil() as u64;
            if frames >= expected.max(1) {
                if sink.is_stopping() {
                    break;
                }
                thread::sleep(Duration::from_millis(3));
                continue;
            }
            let frame_time = Duration::from_secs_f64(frames as f64 / f64::from(sink.fps));
            let frame = schedule.at(frame_time, lock(&sink.latest).clone());
            let write_started = trace.then(Instant::now);
            let pixels = sink.paint_frame(frame_time, &frame, &mut painted)?;
            if frame.width == width && frame.height == height {
                input
                    .write_all(pixels)
                    .map_err(|e| format!("Write recording video: {e}"))?;
            } else {
                fit_frame(
                    pixels,
                    frame.width,
                    frame.height,
                    width,
                    height,
                    &mut canvas,
                );
                input.write_all(&canvas).map_err(|e| e.to_string())?;
            }
            if let Some(write_started) = write_started {
                pipe_write += write_started.elapsed();
            }
            frames += 1;
            monitor.frames.store(frames, Ordering::Release);
        }
        Ok(())
    })();
    if let Err(error) = &result {
        sink.fail(error.clone());
    }
    // EOF lets FFmpeg seal the readable prefix even when frame production failed.
    drop(input);
    let wait_started = Instant::now();
    let finalized = (|| {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{
                Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
                System::Threading::WaitForSingleObject,
            };

            let handle = lock(&process.child).as_raw_handle();
            let status = unsafe { WaitForSingleObject(handle, 15_000) };
            if status == WAIT_TIMEOUT {
                return Err("Recording encoder finalization timed out".into());
            }
            if status != WAIT_OBJECT_0 {
                return Err(format!(
                    "Wait for recording encoder: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        loop {
            if let Some(status) = lock(&process.child).try_wait().map_err(|e| e.to_string())? {
                if !status.success() {
                    return Err(format!(
                        "Recording encoder exited {status}; see encoder.log in recovery directory"
                    ));
                }
                break;
            }
            if wait_started.elapsed() > Duration::from_secs(15) {
                return Err("Recording encoder finalization timed out".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    })();
    if trace {
        eprintln!(
            "recording_trace phase=encoder_summary frames={frames} pipe_write_ms={} drain_ms={}",
            pipe_write.as_millis(),
            wait_started.elapsed().as_millis()
        );
    }
    drop(monitor);
    let settled = process.verify_settled();
    result.and(finalized).and(settled)
}

struct CaptureWatchdog {
    done: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    drain: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
}
impl CaptureWatchdog {
    fn start(process: &StreamingProcess, sink: Arc<NativeSink>, timeout: Duration) -> Self {
        let termination = process.terminator();
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let frames = Arc::new(AtomicU64::new(0));
        let written = frames.clone();
        let drain = Arc::new(AtomicBool::new(false));
        let close_input = drain.clone();
        let owner = thread::spawn(move || {
            let started = Instant::now();
            let mut backlog = CaptureBacklog::default();
            let mut stopping = None;
            while !finished.load(Ordering::Acquire) {
                if !sink.is_stopping()
                    && backlog.is_sustained(
                        started.elapsed(),
                        sink.elapsed(),
                        written.load(Ordering::Acquire),
                        sink.fps,
                    )
                {
                    sink.fail("Recording encoder cannot keep up at the selected frame rate; recording stopped and recovery files retained".into());
                    close_input.store(true, Ordering::Release);
                }
                if sink.is_stopping() && stopping.is_none() {
                    stopping = Some(Instant::now());
                }
                if stopping.is_some_and(|at: Instant| at.elapsed() >= timeout) {
                    termination.terminate();
                    sink.fail("Recording encoder stop timed out; process tree terminated and recovery files retained".into());
                    break;
                }
                if !close_input.load(Ordering::Acquire)
                    && stopping.is_some_and(|at: Instant| at.elapsed() >= timeout * 2 / 3)
                    && written.load(Ordering::Acquire)
                        < (sink.snapshot().elapsed.as_secs_f64() * f64::from(sink.fps)).ceil()
                            as u64
                {
                    sink.fail("Recording encoder drain timed out before the stop deadline; recording stopped and recovery files retained".into());
                    close_input.store(true, Ordering::Release);
                }
                thread::park_timeout(Duration::from_millis(25));
            }
        });
        Self {
            done,
            frames,
            drain,
            owner: Some(owner),
        }
    }
}

#[derive(Default)]
struct CaptureBacklog {
    since: Option<Duration>,
}
impl CaptureBacklog {
    fn is_sustained(&mut self, now: Duration, elapsed: Duration, frames: u64, fps: u32) -> bool {
        let written = Duration::from_secs_f64(frames as f64 / f64::from(fps));
        if elapsed.saturating_sub(written) < Duration::from_secs(2) {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.saturating_sub(since) >= Duration::from_secs(2)
    }
}
impl Drop for CaptureWatchdog {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(owner) = self.owner.take() {
            owner.thread().unpark();
            let _ = owner.join();
        }
    }
}
fn fit_frame(
    pixels: &[u8],
    source_width: u32,
    source_height: u32,
    width: u32,
    height: u32,
    canvas: &mut Vec<u8>,
) {
    canvas.resize(width as usize * height as usize * 4, 0);
    canvas.fill(0);
    let scale = (f64::from(width) / f64::from(source_width))
        .min(f64::from(height) / f64::from(source_height));
    let w = (f64::from(source_width) * scale).floor().max(1.) as u32;
    let h = (f64::from(source_height) * scale).floor().max(1.) as u32;
    let (left, top) = ((width - w) / 2, (height - h) / 2);
    for y in 0..h {
        for x in 0..w {
            let from = ((u64::from(y) * u64::from(source_height) / u64::from(h))
                * u64::from(source_width)
                + u64::from(x) * u64::from(source_width) / u64::from(w))
                as usize
                * 4;
            let to = ((y + top) as usize * width as usize + (x + left) as usize) * 4;
            canvas[to..to + 4].copy_from_slice(&pixels[from..from + 4]);
        }
    }
}

struct FrameSchedule {
    current: Arc<VideoFrame>,
    pending: Option<Arc<VideoFrame>>,
}
impl FrameSchedule {
    fn at(&mut self, time: Duration, latest: Option<Arc<VideoFrame>>) -> Arc<VideoFrame> {
        if self.pending.as_ref().is_some_and(|frame| frame.at <= time) {
            self.current = self.pending.take().unwrap();
        }
        if self.pending.is_none() {
            if let Some(latest) = latest {
                if latest.at <= time {
                    self.current = latest;
                } else {
                    self.pending = Some(latest);
                }
            }
        }
        self.current.clone()
    }
}

#[cfg(test)]
#[test]
fn slow_video_writer_preserves_a_pending_frame_until_its_slot() {
    let frame = |ms: u64, value: u8| {
        Arc::new(VideoFrame {
            at: Duration::from_millis(ms),
            width: 2,
            height: 2,
            bgra: vec![value; 16],
        })
    };
    let mut schedule = FrameSchedule {
        current: frame(0, 0),
        pending: None,
    };
    assert_eq!(schedule.at(Duration::ZERO, Some(frame(100, 1))).bgra[0], 0);
    assert_eq!(
        schedule
            .at(Duration::from_millis(33), Some(frame(133, 2)))
            .bgra[0],
        0
    );
    assert_eq!(
        schedule
            .at(Duration::from_millis(66), Some(frame(166, 3)))
            .bgra[0],
        0
    );
    assert_eq!(
        schedule
            .at(Duration::from_millis(100), Some(frame(200, 4)))
            .bgra[0],
        1
    );
    assert_eq!(
        schedule
            .at(Duration::from_millis(133), Some(frame(233, 5)))
            .bgra[0],
        1
    );
    assert_eq!(
        schedule
            .at(Duration::from_millis(200), Some(frame(300, 6)))
            .bgra[0],
        4
    );
}

pub(super) struct StreamingProcess {
    pub(super) child: Arc<Mutex<Child>>,
    #[cfg(windows)]
    job: Arc<ProcessJob>,
}
#[cfg(windows)]
struct ProcessJob(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
unsafe impl Send for ProcessJob {}
#[cfg(windows)]
unsafe impl Sync for ProcessJob {}
#[cfg(windows)]
impl Drop for ProcessJob {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[derive(Clone)]
pub(super) struct ProcessTermination {
    child: Arc<Mutex<Child>>,
    #[cfg(windows)]
    job: Arc<ProcessJob>,
}
impl ProcessTermination {
    pub(super) fn terminate(&self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job.0, 1);
        }
        #[cfg(target_os = "macos")]
        unsafe {
            libc::killpg(lock(&self.child).id() as i32, libc::SIGKILL);
        }
        let _ = lock(&self.child).kill();
    }
}
impl StreamingProcess {
    pub(super) fn verify_settled(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::JobObjects::*;
            let started = Instant::now();
            loop {
                let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION =
                    unsafe { std::mem::zeroed() };
                if unsafe {
                    QueryInformationJobObject(
                        self.job.0,
                        JobObjectBasicAccountingInformation,
                        &mut info as *mut _ as _,
                        std::mem::size_of_val(&info) as u32,
                        std::ptr::null_mut(),
                    )
                } == 0
                {
                    return Err(format!(
                        "Query recording media process settlement: {}",
                        std::io::Error::last_os_error()
                    ));
                }
                if info.ActiveProcesses == 0 {
                    return Ok(());
                }
                self.terminator().terminate();
                if started.elapsed() > Duration::from_secs(5) {
                    return Err(
                        "Recording media process tree did not settle after termination".into(),
                    );
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        #[cfg(not(windows))]
        {
            if lock(&self.child)
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_some()
            {
                Ok(())
            } else {
                Err("Recording media process has not exited".into())
            }
        }
    }
    pub(super) fn terminator(&self) -> ProcessTermination {
        ProcessTermination {
            child: self.child.clone(),
            #[cfg(windows)]
            job: self.job.clone(),
        }
    }
    pub(super) fn new(mut child: Child) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::{Foundation::CloseHandle, System::JobObjects::*};
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Create recording process job failed".into());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of_val(&info) as u32,
                ) == 0
                    || AssignProcessToJobObject(job, child.as_raw_handle()) == 0
                {
                    let error = std::io::Error::last_os_error();
                    let _ = child.kill();
                    let _ = child.wait();
                    CloseHandle(job);
                    return Err(format!("Own recording encoder job: {error}"));
                }
                Ok(Self {
                    child: Arc::new(Mutex::new(child)),
                    job: Arc::new(ProcessJob(job)),
                })
            }
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                child: Arc::new(Mutex::new(child)),
            })
        }
    }
}
impl Drop for StreamingProcess {
    fn drop(&mut self) {
        if lock(&self.child).try_wait().ok().flatten().is_none() {
            self.terminator().terminate();
        }
        let _ = lock(&self.child).wait();
    }
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}
#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    duration: Option<String>,
}
#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}
pub(super) fn probe(
    runtime: &MediaRuntime,
    path: &Path,
) -> Result<(u32, u32, Duration, bool), String> {
    let (width, height, duration, audio) = inspect_video(runtime, path)?;
    let duration = match duration {
        Some(duration) => duration,
        None => Duration::try_from_secs_f64(interrupted_duration(runtime, path)?)
            .map_err(|_| "Invalid recording duration")?,
    };
    Ok((width, height, duration, audio))
}

/// Listing drafts must not count every frame of an unfinished recording.
pub(super) fn inspect_video(
    runtime: &MediaRuntime,
    path: &Path,
) -> Result<(u32, u32, Option<Duration>, bool), String> {
    let cwd = path.parent().ok_or("Recording source parent unavailable")?;
    let output = runtime.run(
        "ffprobe.exe",
        vec![
            "-v".into(),
            "error".into(),
            "-show_streams".into(),
            "-show_format".into(),
            "-of".into(),
            "json".into(),
            path.display().to_string(),
        ],
        cwd,
        &Control::default(),
        1024 * 1024,
        Some(Duration::from_secs(30)),
    )?;
    let facts: Probe = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Inspect recording source: {e}"))?;
    let video = facts
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .ok_or("Recording has no video stream")?;
    let (width, height) = (
        video.width.ok_or("Recording width unavailable")?,
        video.height.ok_or("Recording height unavailable")?,
    );
    let duration = facts
        .format
        .and_then(|f| f.duration)
        .or_else(|| video.duration.clone())
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.);
    let duration = duration.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    Ok((
        width,
        height,
        duration,
        facts
            .streams
            .iter()
            .any(|s| s.codec_type.as_deref() == Some("audio")),
    ))
}
fn interrupted_duration(runtime: &MediaRuntime, path: &Path) -> Result<f64, String> {
    let output = runtime.run(
        "ffprobe.exe",
        vec![
            "-v".into(),
            "error".into(),
            "-select_streams".into(),
            "v:0".into(),
            "-count_frames".into(),
            "-show_entries".into(),
            "stream=nb_read_frames,avg_frame_rate,r_frame_rate".into(),
            "-of".into(),
            "json".into(),
            path.display().to_string(),
        ],
        path.parent().ok_or("Recording source parent unavailable")?,
        &Control::default(),
        64 * 1024,
        Some(Duration::from_secs(120)),
    )?;
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let video = value
        .get("streams")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .ok_or("Recording has no video stream")?;
    let frames: u64 = video
        .get("nb_read_frames")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse().ok())
        .filter(|v| *v > 0)
        .ok_or("Recording has no readable video frames")?;
    let rate = ["avg_frame_rate", "r_frame_rate"]
        .into_iter()
        .find_map(|key| {
            let (n, d) = video.get(key)?.as_str()?.split_once('/')?;
            let n: f64 = n.parse().ok()?;
            let d: f64 = d.parse().ok()?;
            let fps = n / d;
            (fps.is_finite() && fps > 0.0 && fps <= 240.0).then_some(fps)
        })
        .ok_or("Recording frame rate unavailable")?;
    Ok(frames as f64 / rate)
}
pub(super) fn settle_capture(
    runtime: &MediaRuntime,
    sink: &NativeSink,
) -> Result<Option<RecordedSource>, String> {
    if !sink.directory.join("video.mkv").is_file() {
        return Ok(None);
    }
    match finalize(runtime, &sink.directory, sink.audio_format()) {
        Ok(source) => Ok(Some(source)),
        Err(error) => {
            sink.fail(format!("Recording settlement: {error}"));
            let path = sink.directory.join("video.mkv");
            let (width, height, duration, has_system_audio) = probe(runtime, &path)?;
            Ok(Some(RecordedSource {
                path,
                recovery_directory: sink.directory.clone(),
                width,
                height,
                duration,
                has_system_audio,
            }))
        }
    }
}
fn finalize(
    runtime: &MediaRuntime,
    directory: &Path,
    audio: Option<AudioFormat>,
) -> Result<RecordedSource, String> {
    let original_video = directory.join("video.mkv");
    let (video, facts) = match probe(runtime, &original_video) {
        Ok(facts) => (original_video, facts),
        Err(_) => {
            let repaired = tempfile::Builder::new()
                .prefix("recovered-video-")
                .suffix(".mkv")
                .tempfile_in(directory)
                .map_err(|e| e.to_string())?;
            let path = repaired.path().to_path_buf();
            drop(repaired);
            runtime.run(
                "ffmpeg.exe",
                vec![
                    "-v".into(),
                    "error".into(),
                    "-nostdin".into(),
                    "-n".into(),
                    "-i".into(),
                    original_video.display().to_string(),
                    "-map".into(),
                    "0:v:0".into(),
                    "-c".into(),
                    "copy".into(),
                    path.display().to_string(),
                ],
                directory,
                &Control::default(),
                1024,
                Some(Duration::from_secs(120)),
            )?;
            let facts = probe(runtime, &path)?;
            (path, facts)
        }
    };
    let (width, height, duration, _) = facts;
    let path = if let Some(audio) = audio {
        let stage = tempfile::Builder::new()
            .prefix("mux-")
            .suffix(".mkv")
            .tempfile_in(directory)
            .map_err(|e| e.to_string())?;
        let stage_path = stage.path().to_path_buf();
        drop(stage);
        let args = vec![
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-n".into(),
            "-i".into(),
            video.display().to_string(),
            "-f".into(),
            audio.sample_format.ffmpeg().into(),
            "-ar".into(),
            audio.sample_rate.to_string(),
            "-ac".into(),
            audio.channels.to_string(),
            "-i".into(),
            directory.join("system-audio.pcm").display().to_string(),
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:v".into(),
            "copy".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
            "-af".into(),
            "apad".into(),
            "-t".into(),
            decimal_time(duration),
            "-threads".into(),
            "2".into(),
            stage_path.display().to_string(),
        ];
        runtime.run(
            "ffmpeg.exe",
            args,
            directory,
            &Control::default(),
            1024,
            Some(Duration::from_secs(120)),
        )?;
        let (_, _, _, has_audio) = probe(runtime, &stage_path)?;
        if !has_audio {
            return Err("System-audio mux produced no audio track".into());
        }
        stage_path
    } else {
        video
    };
    Ok(RecordedSource {
        path,
        recovery_directory: directory.into(),
        duration,
        width,
        height,
        has_system_audio: audio.is_some(),
    })
}
pub(super) fn recover_capture(
    runtime: &MediaRuntime,
    directory: &Path,
) -> Result<RecordedSource, String> {
    if !directory.join("session.json").is_file() {
        return Err("Not an Ameow recording recovery directory".into());
    }
    let audio = fs::read(directory.join("audio.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AudioFormat>(&bytes).ok())
        .filter(|_| fs::metadata(directory.join("system-audio.pcm")).is_ok_and(|m| m.len() > 0));
    let source = finalize(runtime, directory, audio)?;
    write_json(&directory.join("source.json"), &source)?;
    Ok(source)
}

pub(super) fn preview_frame(
    source: &RecordedSource,
    runtime: &MediaRuntime,
    at: Duration,
    max_width: u32,
) -> Result<PreviewFrame, String> {
    preview_frame_with_tracks(source, runtime, at, max_width, source.captured_tracks())
}
pub(super) fn preview_frame_with_tracks(
    source: &RecordedSource,
    runtime: &MediaRuntime,
    at: Duration,
    max_width: u32,
    tracks: ExportTracks,
) -> Result<PreviewFrame, String> {
    source
        .prepare_preview(tracks)?
        .frame(runtime, at, max_width)
}
pub(super) fn preview_frame_prepared(
    source: &RecordedSource,
    runtime: &MediaRuntime,
    at: Duration,
    max_width: u32,
    overlay: Option<&tempfile::NamedTempFile>,
    edits: VideoEdits,
) -> Result<PreviewFrame, String> {
    if at > source.duration {
        return Err("Invalid preview time or width".into());
    }
    let (width, height, size) = preview_dimensions(source, edits, max_width)?;
    // Keep keyframe preroll: after input seeking, PTS zero is the requested instant.
    // Stop at the first future frame. Collapse the remaining timestamps into one
    // fps bucket so its last frame wins without buffering a GOP or assuming CFR.
    let mut filters = vec![
        "trim=end_pts=1,settb=AVTB,setpts=N,fps=1:round=down:eof_action=pass,settb=AVTB".into(),
    ];
    if let Some(file) = overlay {
        filters.push(format!("setpts=PTS+{}/TB", decimal_time(at)));
        filters.push(super::tracks::filter(file));
    }
    if let Some(crop) = edits.crop {
        filters.push("format=rgba".into());
        filters.push(crop_filter(crop));
    }
    filters.push(format!("scale={width}:{height}"));
    let filter = filters.join(",");
    let output = runtime.run(
        "ffmpeg.exe",
        vec![
            "-v".into(),
            "error".into(),
            "-nostdin".into(),
            "-noaccurate_seek".into(),
            "-ss".into(),
            decimal_time(at),
            "-i".into(),
            source.path.display().to_string(),
            "-frames:v".into(),
            "1".into(),
            "-vf".into(),
            filter,
            "-pix_fmt".into(),
            "rgba".into(),
            "-threads".into(),
            "2".into(),
            "-f".into(),
            "rawvideo".into(),
            "pipe:1".into(),
        ],
        &source.recovery_directory,
        &Control::default(),
        size,
        Some(Duration::from_secs(30)),
    )?;
    if output.stdout.len() != size {
        return Err("Preview decoder did not return a complete frame".into());
    }
    Ok(PreviewFrame {
        width,
        height,
        rgba: output.stdout,
        at,
    })
}
pub(super) fn preview_dimensions(
    source: &RecordedSource,
    edits: VideoEdits,
    max_width: u32,
) -> Result<(u32, u32, usize), String> {
    if !(32..=1920).contains(&max_width) || source.width == 0 || source.height == 0 {
        return Err("Invalid preview width or source dimensions".into());
    }
    let (source_width, source_height) = edits
        .crop
        .map_or((source.width, source.height), |r| (r.width, r.height));
    let width = source_width.min(max_width).max(1);
    let height =
        ((u64::from(source_height) * u64::from(width)) / u64::from(source_width)).max(1) as u32;
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|n| *n <= 16 * 1024 * 1024)
        .ok_or("Preview frame exceeds bounded size")?;
    Ok((width, height, size))
}

#[derive(Clone, Debug)]
pub struct ExportSnapshot {
    pub phase: ExportPhase,
    pub elapsed: Duration,
    pub output: Option<PathBuf>,
    pub error: Option<String>,
}
pub struct ExportJob {
    state: Arc<Mutex<ExportSnapshot>>,
    control: Control,
    owner: Mutex<Option<JoinHandle<()>>>,
    started: Instant,
    authority: Arc<ExportAuthority>,
}
#[repr(u8)]
enum PublishState {
    Open,
    Cancelled,
    Publishing,
    Failed,
}
struct ExportAuthority(AtomicU8);
impl ExportAuthority {
    fn new() -> Self {
        Self(AtomicU8::new(PublishState::Open as u8))
    }
    fn cancel(&self, control: &Control) {
        if self
            .0
            .compare_exchange(
                PublishState::Open as u8,
                PublishState::Cancelled as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            control.cancel();
        }
    }
    fn failure_phase(&self) -> ExportPhase {
        let previous = self
            .0
            .compare_exchange(
                PublishState::Open as u8,
                PublishState::Failed as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .unwrap_or_else(|state| state);
        if previous == PublishState::Cancelled as u8 {
            ExportPhase::Cancelled
        } else {
            self.0.store(PublishState::Failed as u8, Ordering::Release);
            ExportPhase::Failed
        }
    }
}
#[derive(Clone, Copy)]
enum PublishBoundary {
    BeforeClaim,
    AfterClaim,
}
fn publish_stage(
    stage: tempfile::NamedTempFile,
    destination: &Path,
    authority: &ExportAuthority,
    mut hook: impl FnMut(PublishBoundary),
) -> Result<PathBuf, String> {
    stage.as_file().sync_all().map_err(|e| e.to_string())?;
    hook(PublishBoundary::BeforeClaim);
    authority
        .0
        .compare_exchange(
            PublishState::Open as u8,
            PublishState::Publishing as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .map_err(|_| "Export cancelled before publication".to_string())?;
    hook(PublishBoundary::AfterClaim);
    stage
        .persist_noclobber(destination)
        .map_err(|e| format!("Publish export without replacement: {e}"))?;
    Ok(destination.to_path_buf())
}
impl ExportJob {
    pub fn start(
        source: RecordedSource,
        options: ExportOptions,
        runtime: MediaRuntime,
    ) -> Result<Self, String> {
        let tracks = source.captured_tracks();
        Self::start_with_tracks(source, options, tracks, runtime)
    }
    pub fn start_with_tracks(
        source: RecordedSource,
        options: ExportOptions,
        tracks: ExportTracks,
        runtime: MediaRuntime,
    ) -> Result<Self, String> {
        Self::start_inner(
            source,
            options,
            tracks,
            VideoEdits::default(),
            runtime,
            true,
        )
    }
    /// The editor owns persistence of its range and edits, including retries.
    pub fn start_edited(
        source: RecordedSource,
        options: ExportOptions,
        tracks: ExportTracks,
        edits: VideoEdits,
        runtime: MediaRuntime,
    ) -> Result<Self, String> {
        Self::start_inner(source, options, tracks, edits, runtime, false)
    }
    fn start_inner(
        source: RecordedSource,
        mut options: ExportOptions,
        tracks: ExportTracks,
        edits: VideoEdits,
        runtime: MediaRuntime,
        save_range: bool,
    ) -> Result<Self, String> {
        super::tracks::validate(&source, tracks)?;
        edits.validate(&source)?;
        validate_range(&source, options.range)?;
        if let ExportFormat::Gif { max_width, fps } = options.format {
            if !(64..=1920).contains(&max_width) || !(1..=30).contains(&fps) {
                return Err("GIF width must be 64..1920 and frame rate 1..30".into());
            }
        }
        let parent = options
            .destination
            .parent()
            .ok_or("Export destination needs a directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        options.destination = fs::canonicalize(parent).map_err(|e| e.to_string())?.join(
            options
                .destination
                .file_name()
                .ok_or("Export file name missing")?,
        );
        if options.destination.exists() {
            return Err("The export file already exists; choose another name".into());
        }
        if save_range {
            source.save_selection(options.range)?;
        }
        let control = Control::default();
        let authority = Arc::new(ExportAuthority::new());
        let shared_authority = authority.clone();
        let shared_control = control.clone();
        let state = Arc::new(Mutex::new(ExportSnapshot {
            phase: ExportPhase::Encoding,
            elapsed: Duration::ZERO,
            output: None,
            error: None,
        }));
        let shared = state.clone();
        let started = Instant::now();
        let owner = thread::Builder::new()
            .name("screen-recording-export".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    export_with_tracks(
                        &source,
                        &options,
                        tracks,
                        edits,
                        &runtime,
                        &shared_control,
                        &shared_authority,
                    )
                }));
                let result = result.unwrap_or_else(|_| {
                    Err("Export owner panicked; recording source retained".into())
                });
                let mut state = lock(&shared);
                state.elapsed = started.elapsed();
                match result {
                    Ok(output) => {
                        state.phase = ExportPhase::Complete;
                        state.output = Some(output);
                    }
                    Err(error) => {
                        state.phase = shared_authority.failure_phase();
                        if state.phase == ExportPhase::Failed {
                            state.error = Some(error);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            state,
            control,
            owner: Mutex::new(Some(owner)),
            started,
            authority,
        })
    }
    pub fn snapshot(&self) -> ExportSnapshot {
        let mut snapshot = lock(&self.state).clone();
        if snapshot.phase == ExportPhase::Encoding {
            snapshot.elapsed = self.started.elapsed();
        }
        snapshot
    }
    pub fn cancel(&self) {
        self.authority.cancel(&self.control);
    }
    pub fn wait(&self) -> ExportSnapshot {
        let mut owner = lock(&self.owner);
        if let Some(handle) = owner.take() {
            let _ = handle.join();
        }
        self.snapshot()
    }
}
impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
        self.wait();
    }
}
fn export_with_tracks(
    source: &RecordedSource,
    options: &ExportOptions,
    tracks: ExportTracks,
    edits: VideoEdits,
    runtime: &MediaRuntime,
    control: &Control,
    authority: &ExportAuthority,
) -> Result<PathBuf, String> {
    let quality = fs::read(source.recovery_directory.join("session.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|value| value.get("quality").cloned())
        .and_then(|value| serde_json::from_value::<RecordingQuality>(value).ok())
        .unwrap_or_default();
    let overlay = super::tracks::overlay(source, tracks, options.range)?;
    let overlay_filter = overlay.as_ref().map(super::tracks::filter);
    let mut video_filters = Vec::new();
    if let Some(filter) = overlay_filter {
        video_filters.push(filter);
    }
    if let Some(crop) = edits.crop {
        video_filters.push("format=rgba".into());
        video_filters.push(crop_filter(crop));
    }
    video_filters.push(format!("setpts=(PTS-STARTPTS)/{:.8}", edits.speed));
    let video_filter = video_filters.join(",");
    let parent = options
        .destination
        .parent()
        .ok_or("Export directory missing")?;
    let suffix = match options.format {
        ExportFormat::Mp4 => ".mp4",
        ExportFormat::Gif { .. } => ".gif",
    };
    let stage = tempfile::Builder::new()
        .prefix(".ameow-export-")
        .suffix(suffix)
        .tempfile_in(parent)
        .map_err(|e| e.to_string())?;
    let mut args: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-ss",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend([
        decimal_time(options.range.start),
        "-t".into(),
        decimal_time(options.range.end - options.range.start),
        "-i".into(),
        source.path.display().to_string(),
    ]);
    // Two passes avoid holding every selected video frame behind palettegen's EOF.
    let palette = if let ExportFormat::Gif { max_width, fps } = options.format {
        let palette = tempfile::Builder::new()
            .prefix(".ameow-palette-")
            .suffix(".png")
            .tempfile_in(parent)
            .map_err(|e| e.to_string())?;
        let filter = format!(
            "{video_filter},fps={fps},scale=w='min(iw,{max_width})':h=-1:flags=lanczos,palettegen=max_colors=192:stats_mode=diff"
        );
        let palette_args = vec![
            "-v".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-ss".into(),
            decimal_time(options.range.start),
            "-t".into(),
            decimal_time(options.range.end - options.range.start),
            "-i".into(),
            source.path.display().to_string(),
            "-vf".into(),
            filter,
            "-frames:v".into(),
            "1".into(),
            "-threads".into(),
            "2".into(),
            "-filter_threads".into(),
            "1".into(),
            "-update".into(),
            "1".into(),
            palette.path().display().to_string(),
        ];
        runtime.run(
            "ffmpeg.exe",
            palette_args,
            &source.recovery_directory,
            control,
            1024,
            None,
        )?;
        args.extend(["-i".into(), palette.path().display().to_string()]);
        Some(palette)
    } else {
        None
    };
    args.extend([
        "-t".into(),
        format!(
            "{:.6}",
            (options.range.end - options.range.start).as_secs_f64() / edits.speed
        ),
    ]);
    match options.format {
        ExportFormat::Mp4 => {
            args.extend([
                "-vf".into(),
                format!("{video_filter},fps=source_fps:start_time=0,pad=ceil(iw/2)*2:ceil(ih/2)*2"),
            ]);
            args.extend(["-map".into(), "0:v:0".into()]);
            if tracks.system_audio {
                args.extend(["-map".into(), "0:a:0".into()]);
                args.extend(["-af".into(), audio_speed_filter(edits.speed)]);
            } else {
                args.push("-an".into());
            }
            args.extend(
                [
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-crf",
                    quality.crf(),
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "192k",
                    "-movflags",
                    "+faststart",
                ]
                .into_iter()
                .map(str::to_owned),
            );
        }
        ExportFormat::Gif { max_width, fps } => {
            args.extend(["-filter_complex".into(), format!("[0:v]{video_filter},fps={fps},scale=w='min(iw,{max_width})':h=-1:flags=lanczos[v];[v][1:v]paletteuse=dither=sierra2_4a"), "-an".into(), "-loop".into(), "0".into()]);
        }
    }
    args.extend([
        "-threads".into(),
        "2".into(),
        "-filter_complex_threads".into(),
        "1".into(),
        "-f".into(),
        if matches!(options.format, ExportFormat::Mp4) {
            "mp4"
        } else {
            "gif"
        }
        .into(),
        stage.path().display().to_string(),
    ]);
    runtime.run(
        "ffmpeg.exe",
        args,
        &source.recovery_directory,
        control,
        1024,
        None,
    )?;
    drop(palette);
    let (_, _, _, audio) = probe(runtime, stage.path())?;
    if matches!(options.format, ExportFormat::Mp4) && tracks.system_audio && !audio {
        return Err("MP4 export lost its system-audio stream".into());
    }
    let output = publish_stage(stage, &options.destination, authority, |_| {})?;
    if let Err(error) = super::recovery::mark_published(&source.recovery_directory) {
        eprintln!("Recording was saved but recovery state could not be updated: {error}");
    }
    Ok(output)
}

#[cfg(test)]
#[test]
fn export_cancel_and_publish_claim_arbitrate_real_files() {
    let root = tempfile::tempdir().unwrap();
    let staged = || {
        let mut file = tempfile::NamedTempFile::new_in(root.path()).unwrap();
        file.write_all(b"encoded fixture").unwrap();
        file
    };
    let control = Control::default();
    let authority = ExportAuthority::new();
    let cancelled = root.path().join("cancelled.mp4");
    let result = publish_stage(staged(), &cancelled, &authority, |boundary| {
        if matches!(boundary, PublishBoundary::BeforeClaim) {
            authority.cancel(&control)
        }
    });
    assert!(result.is_err());
    assert_eq!(authority.failure_phase(), ExportPhase::Cancelled);
    assert!(control.is_cancelled());
    assert!(!cancelled.exists());
    let control = Control::default();
    let authority = ExportAuthority::new();
    let delivered = root.path().join("delivered.mp4");
    publish_stage(staged(), &delivered, &authority, |boundary| {
        if matches!(boundary, PublishBoundary::AfterClaim) {
            authority.cancel(&control)
        }
    })
    .unwrap();
    assert_eq!(fs::read(delivered).unwrap(), b"encoded fixture");
    assert!(!control.is_cancelled());
    let control = Control::default();
    let authority = ExportAuthority::new();
    let occupied = root.path().join("occupied.mp4");
    fs::write(&occupied, b"existing user file").unwrap();
    let result = publish_stage(staged(), &occupied, &authority, |boundary| {
        if matches!(boundary, PublishBoundary::AfterClaim) {
            authority.cancel(&control)
        }
    });
    assert!(result.is_err());
    assert_eq!(authority.failure_phase(), ExportPhase::Failed);
    assert!(!control.is_cancelled());
    assert_eq!(fs::read(occupied).unwrap(), b"existing user file");
    let control = Control::default();
    let authority = ExportAuthority::new();
    assert_eq!(authority.failure_phase(), ExportPhase::Failed);
    authority.cancel(&control);
    assert!(!control.is_cancelled());
}

#[cfg(all(test, windows))]
#[test]
fn blocked_encoder_pipe_and_abnormal_drop_settle_owned_processes() {
    use std::os::windows::process::CommandExt;
    let directory = tempfile::tempdir().unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: directory.path().into(),
        system_audio: false,
        fps: 30,
    };
    let sink = Arc::new(NativeSink::new(&options, directory.path().into()).unwrap());
    let child = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process = StreamingProcess::new(child).unwrap();
    let mut input = lock(&process.child).stdin.take().unwrap();
    let watcher = CaptureWatchdog::start(&process, sink.clone(), Duration::from_millis(300));
    let stop_sink = sink.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        stop_sink.request_stop();
    });
    let started = Instant::now();
    assert!(input.write_all(&vec![0; 4 * 1024 * 1024]).is_err());
    drop(input);
    stopper.join().unwrap();
    drop(watcher);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(lock(&process.child).wait().unwrap().code().is_some());
    assert!(
        sink.snapshot()
            .error
            .as_deref()
            .is_some_and(|s| s.contains("timed out"))
    );
    drop(process);
    let child = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"])
        .creation_flags(0x08000000)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process = StreamingProcess::new(child).unwrap();
    let child = process.child.clone();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _owned = process;
        panic!("injected encoder owner unwind")
    }));
    assert!(caught.is_err());
    assert!(lock(&child).try_wait().unwrap().is_some());
    let helper = directory.path().join("descendant.ps1");
    fs::write(&helper,r#"param([string]$Root)
while(-not (Test-Path -LiteralPath (Join-Path $Root 'start-gate'))){Start-Sleep -Milliseconds 10}
$child=Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-NoProfile','-Command','Start-Sleep -Seconds 60') -PassThru
[IO.File]::WriteAllText((Join-Path $Root 'descendant.pid'),[string]$child.Id)
Start-Sleep -Seconds 60
"#).unwrap();
    let child = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&helper)
        .arg(directory.path())
        .creation_flags(0x08000000)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process = StreamingProcess::new(child).unwrap();
    fs::write(directory.path().join("start-gate"), b"assigned-to-job").unwrap();
    let started = Instant::now();
    let pid = loop {
        if let Some(pid) = fs::read_to_string(directory.path().join("descendant.pid"))
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "Owned descendant fixture did not start"
        );
        thread::sleep(Duration::from_millis(20));
    };
    struct ProcessHandle(windows_sys::Win32::Foundation::HANDLE);
    impl Drop for ProcessHandle {
        fn drop(&mut self) {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
    let descendant = ProcessHandle(unsafe {
        windows_sys::Win32::System::Threading::OpenProcess(0x00100000, 0, pid)
    });
    assert!(!descendant.0.is_null());
    let root = process.child.clone();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _owner = process;
        panic!("injected owner failure with descendant")
    }));
    assert!(caught.is_err());
    assert!(lock(&root).try_wait().unwrap().is_some());
    assert_eq!(
        unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(descendant.0, 5000) },
        windows_sys::Win32::Foundation::WAIT_OBJECT_0
    );
}
