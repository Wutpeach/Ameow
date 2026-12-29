use crate::{
    tokens::{self, Palette},
    ui_text::Language,
};
use ameow_next::download::process_supervisor::Control as Preparation;
use ameow_next::screen_recording::{self as recording, *};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
pub(crate) mod fixture;
#[cfg(all(windows, feature = "screen-tools-fixture", debug_assertions))]
mod owned_fixture;

mod file_copy;
mod live;
mod placement;
mod playback;

fn stop_requested(exiting: bool, preparation: Option<&Preparation>) -> bool {
    exiting || preparation.is_some_and(Preparation::is_cancelled)
}

#[derive(Clone, Copy)]
struct StillRequest {
    generation: u64,
    position: Duration,
}

impl StillRequest {
    fn decode_at(self, end: Duration) -> Duration {
        // Playback can stop exactly on the exclusive out point of a trimmed clip.
        self.position.min(end.saturating_sub(Duration::from_millis(1)))
    }

    fn current(self, generation: u64, position: Duration, playing: bool) -> bool {
        !playing && self.generation == generation && self.position == position
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Preparation, StillRequest, stop_requested};

    #[test]
    fn still_at_trim_end_stays_inside_the_export_range() {
        let end = Duration::from_secs(2);
        let request = StillRequest {
            generation: 1,
            position: end,
        };
        assert_eq!(request.decode_at(end), Duration::from_millis(1999));
        assert_eq!(request.decode_at(end * 2), end);
    }

    #[test]
    fn late_still_cannot_replace_reversed_seek_playback_or_reopened_source() {
        let end = Duration::from_millis(7999);
        let old = StillRequest {
            generation: 1,
            position: end,
        };
        assert!(old.current(1, end, false));
        assert!(!old.current(1, Duration::from_millis(150), false));
        assert!(!old.current(1, end, true));
        assert!(!old.current(2, end, false));
    }

    #[test]
    fn late_recording_start_honors_stop_even_after_exit_is_withdrawn() {
        let preparation = Preparation::default();
        let background = preparation.clone();
        assert!(!background.is_cancelled());
        assert!(stop_requested(true, Some(&preparation)));
        preparation.cancel();
        assert!(stop_requested(false, Some(&background)));
        let next = Preparation::default();
        assert!(!stop_requested(false, Some(&next)));
    }
}

pub(crate) use ameow_next::screen_recording::find_recordings as recovery_entries;

fn recording_date(stamp: SystemTime) -> Option<String> {
    let seconds = i64::try_from(stamp.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    #[cfg(windows)]
    let local = {
        use windows_sys::Win32::{
            Foundation::FILETIME, Storage::FileSystem::FileTimeToLocalFileTime,
        };
        const OFFSET: i64 = 11_644_473_600;
        let ticks = seconds.checked_add(OFFSET)?.checked_mul(10_000_000)?;
        let utc = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut value = FILETIME::default();
        if unsafe { FileTimeToLocalFileTime(&utc, &mut value) } == 0 {
            return None;
        }
        ((i64::from(value.dwHighDateTime) << 32) | i64::from(value.dwLowDateTime)) / 10_000_000
            - OFFSET
    };
    #[cfg(target_os = "macos")]
    let local = {
        let mut time = std::mem::MaybeUninit::uninit();
        if unsafe { libc::localtime_r(&seconds, time.as_mut_ptr()) }.is_null() {
            return None;
        }
        seconds.checked_add(unsafe { time.assume_init() }.tm_gmtoff)?
    };
    Some(
        chrono::DateTime::from_timestamp(local, 0)?
            .format("%Y-%m-%d  %H:%M:%S")
            .to_string(),
    )
}

pub(crate) fn recording_details(
    entry: &RecoverableRecording,
    language: Language,
) -> (String, String) {
    let title = entry
        .recorded_at
        .and_then(recording_date)
        .unwrap_or_else(|| language.text("未保存的录屏", "Unsaved recording").into());
    let info = if let Some(source) = &entry.source {
        let secs = source.duration.as_secs();
        let duration = if secs >= 3600 {
            format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
        } else if secs == 0 {
            format!("{:.1} s", source.duration.as_secs_f64())
        } else {
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        format!("{duration}  ·  {} × {}", source.width, source.height)
    } else {
        language
            .text("尚未合成，点此重试", "Not finalized · Retry")
            .to_owned()
    };
    (title, info)
}

pub(crate) struct Recovered {
    runtime: MediaRuntime,
    source: RecordedSource,
    destination: PathBuf,
}

pub(crate) fn prepare_recovery(
    root: PathBuf,
    entry: RecoverableRecording,
    control: &Preparation,
) -> Result<Recovered, String> {
    let runtime = MediaRuntime::prepare_with_control(root, control)?;
    if control.is_cancelled() {
        return Err("Recording recovery cancelled".into());
    }
    let source = match entry.source.clone() {
        Some(source) => source,
        None => entry.retry_finalize(&runtime)?,
    };
    if control.is_cancelled() {
        return Err("Recording recovery cancelled".into());
    }
    if !source.path.is_file() {
        return Err("Recording source no longer available".into());
    }
    if entry.prompt_pending
        && let Err(err) = entry.acknowledge_interruption()
    {
        eprintln!("Recording reminder state: {err}");
    }
    Ok(Recovered {
        runtime,
        source,
        destination: entry.destination,
    })
}

pub enum RecordingEvent {
    Active(bool),
    SelectRegion,
    Output(PathBuf),
    CaptureStateChanged,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Configure,
    Preparing,
    Recording,
    Settling,
    Preview,
    QuickSave,
}
#[derive(Clone, Copy)]
enum DragPoint {
    Start,
    End,
    Playhead,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportStart {
    Idle,
    Starting,
    Cancelled,
}
#[derive(Clone)]
struct SelectionUpdate {
    source: RecordedSource,
    range: TimeRange,
    gif: bool,
    width: u32,
    fps: u32,
    tracks: ExportTracks,
    edits: VideoEdits,
}

struct ExportIntent {
    destination: PathBuf,
    copy: bool,
    gif: bool,
}

pub struct RecordingWindow {
    window_handle: AnyWindowHandle,
    root: PathBuf,
    output: PathBuf,
    language: Language,
    night: bool,
    stop_label: String,
    page: Page,
    focus: FocusHandle,
    trim_focus: [FocusHandle; 2],
    crop_focus: [FocusHandle; 9],
    anchor: Option<CaptureRect>,
    placement: Option<(Page, Size<Pixels>)>,
    #[cfg(windows)]
    placement_generation: u64,
    quick: bool,
    export_intent: Option<ExportIntent>,
    skip_countdown: Rc<Cell<bool>>,
    live: live::LiveState,
    playback: playback::PlaybackState,
    edits: VideoEdits,
    editing_crop: bool,
    recoveries: Vec<RecoverableRecording>,
    target: Option<RecordingTarget>,
    audio: bool,
    preferences: RecordingPreferences,
    countdown_remaining: u32,
    tracks: ExportTracks,
    prepared_preview: Option<Arc<PreparedPreview>>,
    session: Option<Arc<RecordingSession>>,
    preparation: Option<Preparation>,
    runtime: Option<MediaRuntime>,
    snapshot: Option<RecordingSnapshot>,
    source: Option<RecordedSource>,
    range: Option<TimeRange>,
    selection_next: Option<SelectionUpdate>,
    selection_save: Option<Task<()>>,
    selection_failed: bool,
    position: Duration,
    playing: bool,
    video_playback: Option<VideoPlayback>,
    audio_preview: Option<Arc<AudioPreview>>,
    audio_wait: Option<Task<()>>,
    play_pending: bool,
    last_tick: Instant,
    frame: Option<Arc<RenderImage>>,
    frame_busy: bool,
    frame_generation: u64,
    frame_requested: Option<Duration>,
    timeline: Rc<Cell<Option<Bounds<Pixels>>>>,
    dragging: Option<DragPoint>,
    gif: bool,
    gif_width: u32,
    gif_fps: u32,
    export: Option<Arc<ExportJob>>,
    export_start: ExportStart,
    export_notice: Option<String>,
    saved_file: Option<PathBuf>,
    notice: Option<String>,
    picker_pending: bool,
    preserve_picker_export: bool,
    picker_export_error: Option<String>,
    exiting: bool,
    _poll: Task<()>,
    _work: Option<Task<()>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    fixture_quiet: bool,
}
impl EventEmitter<RecordingEvent> for RecordingWindow {}

pub fn open(
    root: PathBuf,
    output: PathBuf,
    language: Language,
    night: bool,
    stop_label: String,
    cx: &mut App,
) -> Task<Result<(WindowHandle<RecordingWindow>, Entity<RecordingWindow>), String>> {
    let bounds = Bounds::centered(None, size(px(540.), px(560.)), cx);
    cx.spawn(async move |cx| {
        let handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    show: false,
                    focus: false,
                    kind: WindowKind::PopUp,
                    window_background: WindowBackgroundAppearance::Transparent,
                    app_owns_titlebar_drag: true,
                    is_resizable: false,
                    is_minimizable: false,
                    window_min_size: Some(size(px(1.), px(1.))),
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(|cx| {
                        RecordingWindow::new(
                            root, output, language, night, stop_label, false, window, cx,
                        )
                    })
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        let view = handle.entity(cx).map_err(|e| e.to_string())?;
        handle
            .update(cx, |v, window, _| {
                if let Err(error) = exclude_control_from_capture(window) {
                    v.notice = Some(error.clone());
                    window.remove_window();
                    return Err(error);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())??;
        Ok((handle, view))
    })
}
impl RecordingWindow {
    fn new(
        root: PathBuf,
        output: PathBuf,
        language: Language,
        night: bool,
        stop_label: String,
        load_recoveries: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .update(cx, |v, cx| {
                    if v.page == Page::Preview && v.dismiss_playback_menu(cx) {
                        return false;
                    }
                    v.pause_playback(cx);
                    if v.active() || v.page == Page::Preparing {
                        v.stop(cx);
                        false
                    } else if v.exporting() {
                        v.cancel_export(cx);
                        false
                    } else if v.selection_save.is_some()
                        || v.selection_next.is_some()
                        || v.picker_pending
                    {
                        false
                    } else {
                        true
                    }
                })
                .unwrap_or(true)
        });
        let handle = window.window_handle();
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(
                        if this
                            .read_with(cx, |v, _| v.playing || v.live.drawing)
                            .unwrap_or(false)
                        {
                            30
                        } else {
                            80
                        },
                    ))
                    .await;
                match cx.update_window(handle, |_, window, cx| {
                    this.update(cx, |v, cx| v.poll(Some(window), cx))
                }) {
                    Ok(Ok(true)) => {}
                    Ok(_) => break,
                    Err(_) => {
                        if !this.update(cx, |v, cx| v.poll(None, cx)).unwrap_or(false) {
                            break;
                        }
                    }
                }
            }
        });
        let saved = ameow_next::screen_tools::Preferences::load(&root);
        let preferences = saved.as_ref().map(|p| p.recording).unwrap_or_default();
        let output = saved
            .as_ref()
            .ok()
            .and_then(|p| p.recording_output.clone())
            .unwrap_or(output);
        let mut this = Self {
            window_handle: handle,
            root,
            output,
            language,
            night,
            stop_label,
            page: Page::Configure,
            focus,
            trim_focus: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            crop_focus: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            anchor: None,
            placement: None,
            #[cfg(windows)]
            placement_generation: 0,
            quick: false,
            export_intent: None,
            skip_countdown: Rc::new(Cell::new(false)),
            live: live::LiveState::new(window, cx),
            playback: playback::PlaybackState::default(),
            edits: VideoEdits::default(),
            editing_crop: false,
            recoveries: Vec::new(),
            target: None,
            audio: preferences.system_audio,
            preferences,
            countdown_remaining: 0,
            tracks: ExportTracks::default(),
            prepared_preview: None,
            session: None,
            preparation: None,
            runtime: None,
            snapshot: None,
            source: None,
            range: None,
            selection_next: None,
            selection_save: None,
            selection_failed: false,
            position: Duration::ZERO,
            playing: false,
            video_playback: None,
            audio_preview: None,
            audio_wait: None,
            play_pending: false,
            last_tick: Instant::now(),
            frame: None,
            frame_busy: false,
            frame_generation: 0,
            frame_requested: None,
            timeline: Rc::new(Cell::new(None)),
            dragging: None,
            gif: false,
            gif_width: 960,
            gif_fps: 12,
            export: None,
            export_start: ExportStart::Idle,
            export_notice: None,
            saved_file: None,
            notice: saved.err(),
            picker_pending: false,
            preserve_picker_export: false,
            picker_export_error: None,
            exiting: false,
            _poll: poll,
            _work: None,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_quiet: false,
        };
        if load_recoveries {
            this.load_recoveries(cx);
        }
        this
    }
    pub fn capturing(&self) -> bool {
        self.active() || self.page == Page::Preparing
    }
    pub fn active(&self) -> bool {
        matches!(self.page, Page::Recording | Page::Settling)
    }
    pub fn busy(&self) -> bool {
        self.active()
            || self.page == Page::Preparing
            || self.exporting()
            || self.selection_next.is_some()
            || self.selection_save.is_some()
            || self.audio_preview.is_some()
            || self.audio_wait.is_some()
            || self.picker_pending
    }
    fn exporting(&self) -> bool {
        self.export.is_some() || self.export_start != ExportStart::Idle
    }
    pub fn cancel_exit(&mut self, cx: &mut Context<Self>) {
        self.exiting = false;
        self.preserve_picker_export = false;
        self.picker_export_error = None;
        cx.notify();
    }
    pub fn set_stop_label(&mut self, label: String, cx: &mut Context<Self>) {
        self.stop_label = label;
        cx.notify();
    }
    pub fn set_region_selection_visible(
        &mut self,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        selection_visibility(window, visible)?;
        if visible {
            window.activate_window();
            window.refresh();
        }
        cx.notify();
        Ok(())
    }
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.live.cancel_width_drag();
        self.pause_playback(cx);
        if self.page == Page::Recording
            && let Some(session) = self.session.clone()
        {
            live::overlay::finish_text(self, cx);
            session.stop();
            self.page = Page::Settling;
            let handle = self.window_handle;
            cx.spawn(async move |this, cx| {
                let session = cx
                    .background_executor()
                    .spawn(async move {
                        session.wait();
                        session
                    })
                    .await;
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |view, cx| {
                        if view.page == Page::Settling
                            && view
                                .session
                                .as_ref()
                                .is_some_and(|current| Arc::ptr_eq(current, &session))
                        {
                            view.poll(Some(window), cx);
                        }
                    });
                });
            })
            .detach();
        } else if self.page == Page::Preparing
            && let Some(control) = &self.preparation
        {
            control.cancel();
        }
        cx.notify();
    }
    pub fn prepare_exit(&mut self, cx: &mut Context<Self>) -> bool {
        self.prepared_preview = None;
        self.frame_generation += 1;
        self.exiting = true;
        if self.picker_pending {
            self.preserve_picker_export = true;
            return false;
        }
        self.pause_playback(cx);
        self.stop(cx);
        if !self.preserve_picker_export {
            self.cancel_export(cx);
        }
        !self.busy() && !self.frame_busy
    }
    pub fn exit_error(&self) -> Option<String> {
        self.picker_export_error.clone().or_else(|| {
            self.selection_failed.then(|| {
                self.notice.clone().unwrap_or_else(|| {
                    "E_RECORDING_SELECTION_SAVE: retry saving selection before exit".into()
                })
            })
        })
    }
    pub fn configure_region(
        &mut self,
        region: Option<ameow_next::screen_capture::PixelRect>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.capturing()
            || self.exporting()
            || self.picker_pending
            || self.selection_next.is_some()
            || self.selection_save.is_some()
            || self.exiting
        {
            return Err(self
                .language
                .text(
                    "请先完成当前录制或导出",
                    "Finish the current recording or export first",
                )
                .into());
        }
        self.pause_playback(cx);
        self.prepared_preview = None;
        self.page = Page::Configure;
        self.export_intent = None;
        self.placement = None;
        self.frame_generation += 1;
        self.frame_requested = None;
        if let Some(region) = region {
            self.target = Some(RecordingTarget::Region(CaptureRect {
                x: region.x,
                y: region.y,
                width: region.width,
                height: region.height,
            }));
        }
        self.notice = None;
        cx.notify();
        Ok(())
    }
    pub fn set_region(&mut self, region: CaptureRect, cx: &mut Context<Self>) {
        if self.page == Page::Configure {
            self.target = Some(RecordingTarget::Region(region));
            self.notice = None;
            cx.notify();
        }
    }
    fn load_recoveries(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let output = self.output.clone();
        self._work = Some(cx.spawn(async move |this, cx| {
            let recoveries = cx
                .background_executor()
                .spawn(async move { recovery_entries(&root, &output) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.page != Page::Configure {
                    return;
                }
                match recoveries {
                    Ok(items) => v.recoveries = items,
                    Err(error) => v.notice = Some(error),
                }
                cx.notify();
            });
        }));
    }
    fn recover(&mut self, entry: RecoverableRecording, cx: &mut Context<Self>) {
        if self.page != Page::Configure || self.picker_pending || self.exiting {
            return;
        }
        let root = self.root.clone();
        let control = Preparation::default();
        self.preparation = Some(control.clone());
        self.page = Page::Preparing;
        self.notice = None;
        self._work = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { prepare_recovery(root, entry, &control) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.preparation = None;
                match result {
                    Ok(Recovered {
                        runtime,
                        source,
                        destination,
                    }) => {
                        v.runtime = Some(runtime);
                        v.output = destination;
                        v.show_source(source, None, cx);
                    }
                    Err(error) => {
                        v.page = Page::Configure;
                        v.notice = Some(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn start(&mut self, placement: Option<Task<Result<(), String>>>, cx: &mut Context<Self>) {
        if self.page != Page::Configure || self.picker_pending || self.exiting {
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        let options = RecordingOptions {
            target,
            destination: self.output.clone(),
            system_audio: self.audio,
            fps: self.preferences.fps,
        };
        let controls = self.preferences.controls();
        let countdown = self.preferences.countdown;
        self.skip_countdown.set(false);
        let skip = self.skip_countdown.clone();
        cx.emit(RecordingEvent::CaptureStateChanged);
        let root = self.root.clone();
        let control = Preparation::default();
        self.preparation = Some(control.clone());
        self.page = Page::Preparing;
        self.notice = None;
        let handle = self.window_handle;
        self._work = Some(cx.spawn(async move |this, cx| {
            let placed = if let Some(placement) = placement {
                match placement.await {
                    Ok(()) => cx
                        .update_window(handle, |_, window, cx| {
                            this.update(cx, |v, _| {
                                if stop_requested(v.exiting, Some(&control)) {
                                    return Err("Recording preparation cancelled".to_owned());
                                }
                                #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                                if v.fixture_quiet {
                                    return Ok(());
                                }
                                selection_visibility(window, true)
                            })
                            .map_err(|error| error.to_string())?
                        })
                        .map_err(|error| error.to_string())
                        .and_then(|result| result),
                    Err(error) => Err(error),
                }
            } else {
                Ok(())
            };
            let prepared = match placed {
                Err(error) => Err(error),
                Ok(()) => {
                    cx.background_executor()
                        .spawn({
                            let control = control.clone();
                            async move { MediaRuntime::prepare_with_control(root, &control) }
                        })
                        .await
                }
            };
            let result = match prepared {
                Err(error) => Err(error),
                Ok(runtime) => {
                    for remaining in (1..=countdown).rev() {
                        if control.is_cancelled() || skip.get() {
                            break;
                        }
                        let _ = this.update(cx, |v, cx| {
                            v.countdown_remaining = remaining;
                            cx.notify();
                        });
                        for _ in 0..20 {
                            if control.is_cancelled() || skip.get() {
                                break;
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                        }
                    }
                    let _ = this.update(cx, |v, cx| {
                        v.countdown_remaining = 0;
                        cx.notify();
                    });
                    if !cx
                        .update_window(handle, |_, _, cx| {
                            this.read_with(cx, |v, _| !stop_requested(v.exiting, Some(&control)))
                                .unwrap_or(false)
                        })
                        .unwrap_or(false)
                    {
                        control.cancel();
                    }
                    cx.background_executor()
                        .spawn(async move {
                            if control.is_cancelled() {
                                return Err("Recording preparation cancelled".into());
                            }
                            let session = RecordingSession::start_with_controls(
                                options,
                                controls,
                                runtime.clone(),
                            )?;
                            if control.is_cancelled() {
                                session.wait();
                                return Err("Recording preparation cancelled".into());
                            }
                            Ok::<_, String>((runtime, Arc::new(session)))
                        })
                        .await
                }
            };
            let mut result = Some(result);
            let updated = cx.update_window(handle, |_, _, cx| {
                this.update(cx, |v, cx| {
                    let preparation = v.preparation.take();
                    match result.take().unwrap() {
                        Ok((runtime, session)) => {
                            v.runtime = Some(runtime);
                            v.session = Some(session);
                            v.page = Page::Recording;
                            cx.emit(RecordingEvent::Active(true));
                            if stop_requested(v.exiting, preparation.as_ref()) {
                                v.stop(cx);
                            }
                        }
                        Err(error) => {
                            v.notice = Some(error);
                            v.page = Page::Configure;
                            cx.emit(RecordingEvent::CaptureStateChanged);
                        }
                    }
                    cx.notify();
                })
            });
            if !matches!(updated, Ok(Ok(()))) {
                if let Some(Ok((_, session))) = result {
                    cx.background_executor()
                        .spawn(async move {
                            session.wait();
                        })
                        .await;
                }
                let _ = this.update(cx, |v, cx| {
                    v.preparation = None;
                    v.page = Page::Configure;
                    cx.emit(RecordingEvent::CaptureStateChanged);
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }
    fn poll(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let window_lost = window.is_none();
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if self.fixture_quiet {
            window = None;
        }
        let now = Instant::now();
        let delta = now.duration_since(self.last_tick);
        self.last_tick = now;
        if self.active() {
            if let Some(session) = &self.session {
                let snapshot = session.snapshot();
                match snapshot.phase {
                    RecordingPhase::Ready => {
                        cx.emit(RecordingEvent::Active(false));
                        if let Some(source) = snapshot.source.clone() {
                            self.show_source(source, window.as_deref_mut(), cx);
                            if snapshot.recovery_warning.is_some() {
                                self.notice = Some(self.language.text(
                                    "原片可用，找回状态暂未更新。请先保存。",
                                    "Recording ready. Recovery status could not be updated. Save a copy now.",
                                ).into());
                            }
                            if self.quick && !self.exiting {
                                self.page = Page::QuickSave;
                                self.save_default(false, cx);
                            }
                        } else {
                            self.page = Page::Configure;
                            self.notice = Some(
                                self.language
                                    .text(
                                        "录制未生成可预览素材",
                                        "No playable recording was produced",
                                    )
                                    .into(),
                            );
                        }
                    }
                    RecordingPhase::Failed => {
                        cx.emit(RecordingEvent::Active(false));
                        self.notice = snapshot.error.clone();
                        if let Some(source) = snapshot.source.clone() {
                            self.show_source(source, window.as_deref_mut(), cx);
                        } else {
                            self.page = Page::Configure;
                            self.load_recoveries(cx);
                        }
                    }
                    _ => {}
                }
                self.snapshot = Some(snapshot);
            }
            cx.notify();
        }
        if let Some(job) = &self.export {
            let snapshot = job.snapshot();
            match snapshot.phase {
                ExportPhase::Encoding => {}
                ExportPhase::Complete => {
                    if let Some(path) = snapshot.output {
                        #[cfg(windows)]
                        let path = path
                            .to_str()
                            .map(crate::settings_window::display_path)
                            .map(PathBuf::from)
                            .unwrap_or(path);
                        let mut verb = self.language.text("已保存", "Saved");
                        if self
                            .export_intent
                            .as_ref()
                            .is_some_and(|intent| intent.copy)
                            && !self.exiting
                        {
                            match window
                                .as_deref()
                                .ok_or_else(|| "Recording window closed".to_string())
                                .and_then(|w| file_copy::copy(&path, w))
                            {
                                Ok(()) => verb = self.language.text("已复制文件", "File copied"),
                                Err(error) => {
                                    self.notice = Some(format!(
                                        "{} · {error}",
                                        self.language.text(
                                            "复制失败，文件已保存",
                                            "Copy failed. File saved"
                                        )
                                    ))
                                }
                            }
                        }
                        self.export_notice = Some(format!("{verb}  {}", path.display()));
                        self.saved_file = Some(path);
                    }
                    self.export_intent = None;
                    self.export = None;
                }
                ExportPhase::Cancelled => {
                    self.export_intent = None;
                    self.export_notice = Some(
                        self.language
                            .text(
                                "已取消导出，素材与选段已保留",
                                "Export cancelled. Recording and selection retained",
                            )
                            .into(),
                    );
                    self.export = None;
                }
                ExportPhase::Failed => {
                    if self.preserve_picker_export {
                        self.picker_export_error = snapshot.error.clone();
                    }
                    self.notice = snapshot.error;
                    self.export = None;
                }
            }
            cx.notify();
        }
        if let Some(audio) = &self.audio_preview {
            let status = audio.snapshot();
            self.position = status.position;
            if status.settled {
                if let Some(error) = status.error {
                    self.notice = Some(error);
                }
                self.pause_playback(cx);
            }
            cx.notify();
        }
        if self.playing
            && self.audio_preview.is_none()
            && !self.play_pending
            && let Some(range) = self.range
        {
            self.position = (self.position + delta.mul_f64(self.edits.speed)).min(range.end);
            if self.position >= range.end {
                self.pause_playback(cx);
            }
            cx.notify();
        }
        if let Some(w) = window.as_deref_mut() {
            if self.page == Page::Recording
                && let Some(target) = &self.target
                && !matches!(target, RecordingTarget::Region(_))
            {
                if let Ok(bounds) = recording::target_bounds(target) {
                    self.anchor = Some(bounds);
                } else if self.live.drawing {
                    self.anchor = None;
                    self.live.drawing = false;
                    self.notice = Some(
                        self.language
                            .text("录制目标已不可见", "Recording target is no longer visible")
                            .into(),
                    );
                }
            }
            self.live_tick(w, cx);
            if self.placement.is_some()
                && !self.exiting
                && let Err(e) = self.position_window(w, cx)
            {
                self.notice = Some(e);
            }
        }
        if self.page == Page::Preview
            && !self.exiting
            && let Some(w) = window.as_deref_mut()
        {
            self.request_frame(w, cx);
        }
        if window_lost {
            live::overlay::close(&mut self.live.overlay, cx);
            if self.capturing() {
                self.stop(cx);
            }
            self.pause_playback(cx);
            if !self.busy() && !self.frame_busy {
                self.session = None;
                self.runtime = None;
                self.frame = None;
                self.prepared_preview = None;
                return false;
            }
        }
        true
    }
    fn show_source(
        &mut self,
        source: RecordedSource,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.export_intent = None;
        let range = source.saved_selection();
        #[derive(serde::Deserialize)]
        struct Options {
            gif: bool,
            gif_width: u32,
            gif_fps: u32,
            #[serde(default)]
            tracks: Option<ExportTracks>,
            #[serde(default)]
            edits: VideoEdits,
        }
        let mut saved_tracks = None;
        self.edits = VideoEdits::default();
        self.editing_crop = false;
        self.playback = playback::PlaybackState::default();
        self.gif = false;
        self.export_notice = None;
        if let Ok(file) =
            std::fs::File::open(source.recovery_directory.join("preview-options.json"))
        {
            use std::io::Read;
            let mut bytes = Vec::new();
            if file.take(4097).read_to_end(&mut bytes).is_ok()
                && bytes.len() <= 4096
                && let Ok(options) = serde_json::from_slice::<Options>(&bytes)
                && [640, 960, 1280].contains(&options.gif_width)
                && [8, 12, 20].contains(&options.gif_fps)
            {
                self.gif = options.gif;
                self.gif_width = options.gif_width;
                self.gif_fps = options.gif_fps;
                if options.edits.validate(&source).is_ok() {
                    self.edits = options.edits;
                }
                saved_tracks = options.tracks;
            }
        }
        self.prepared_preview = None;
        let available = source.captured_tracks();
        self.tracks = saved_tracks
            .map(|t| ExportTracks {
                system_audio: t.system_audio && available.system_audio,
                cursor: t.cursor && available.cursor,
                clicks: t.clicks && available.clicks,
            })
            .unwrap_or(available);
        self.range = Some(range);
        self.position = range.start;
        self.source = Some(source);
        self.page = Page::Preview;
        self.frame_generation += 1;
        self.frame_requested = None;
        self.pause_playback(cx);
        if let Some(w) = window {
            if let Some(previous) = self.frame.take() {
                let _ = w.drop_image(previous);
            }
            if !self.exiting && !self.quick && self.placement.is_some() {
                if let Err(error) = self.position_window(w, cx) {
                    self.notice = Some(error);
                }
                w.activate_window();
            }
        }
        cx.notify();
    }
    fn start_playback(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(range), Some(runtime)) =
            (self.source.clone(), self.range, self.runtime.clone())
        else {
            return;
        };
        if self.position < range.start || self.position >= range.end {
            self.position = range.start;
        }
        if self.audio_wait.is_some() || self.prepared_preview.is_none() {
            if self.prepared_preview.is_none() {
                self.frame_requested = None;
            }

            self.play_pending = true;
            return;
        }
        self.play_pending = false;
        if self.tracks.system_audio && !self.gif {
            match AudioPreview::start_at_speed(
                source,
                runtime,
                self.position,
                range.end,
                self.edits.speed,
            ) {
                Ok(audio) => self.audio_preview = Some(Arc::new(audio)),
                Err(error) => {
                    self.notice = Some(error);
                    self.playing = false;
                    return;
                }
            }
        }
        if self.frame_busy {
            self.frame_generation += 1;
            self.frame_requested = None;
        }
        self.playing = true;
        self.last_tick = Instant::now();
        cx.notify();
    }
    fn pause_playback(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
        self.video_playback = None;
        self.play_pending = false;
        if let Some(audio) = self.audio_preview.take() {
            audio.stop();
            self.audio_wait = Some(cx.spawn(async move |this, cx| {
                let status = cx
                    .background_executor()
                    .spawn(async move { audio.wait() })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.audio_wait = None;
                    if let Some(error) = status.error {
                        v.notice = Some(error);
                    }
                    if v.play_pending {
                        v.start_playback(cx);
                    }
                    cx.notify();
                });
            }));
        }
    }
    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if self.playing || self.play_pending {
            self.pause_playback(cx);
        } else {
            self.start_playback(cx);
        }
    }
    fn video_frame(
        &mut self,
        prepared: &Arc<PreparedPreview>,
    ) -> Result<Option<PreviewFrame>, String> {
        if self.video_playback.is_none() {
            let (Some(runtime), Some(range)) = (self.runtime.as_ref(), self.range) else {
                return Ok(None);
            };
            if self.position >= range.end {
                return Ok(None);
            }
            self.video_playback = Some(prepared.play(
                runtime,
                TimeRange {
                    start: self.position,
                    end: range.end,
                },
                1280,
            )?);
        }
        self.video_playback.as_ref().unwrap().frame(self.position)
    }
    fn request_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playing
            && let Some(prepared) = self.prepared_preview.clone()
        {
            match self.video_frame(&prepared) {
                Ok(Some(mut frame)) => {
                    crate::capture_editor::swap_red_blue(&mut frame.rgba);
                    if let Some(buffer) =
                        image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
                    {
                        let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
                        if let Some(previous) = self.frame.replace(image) {
                            let _ = window.drop_image(previous);
                        }
                        self.frame_requested = Some(frame.at);
                        cx.notify();
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    self.pause_playback(cx);
                    self.notice = Some(error);
                    cx.notify();
                }
            }
            return;
        }
        if self.frame_busy || self.frame_requested == Some(self.position) {
            return;
        }
        let (Some(source), Some(runtime)) = (self.source.clone(), self.runtime.clone()) else {
            return;
        };
        let request = StillRequest {
            generation: self.frame_generation,
            position: self.position,
        };
        let position = request.decode_at(self.range.map_or(source.duration, |range| range.end));
        self.frame_requested = Some(self.position);
        self.frame_busy = true;
        let tracks = self.tracks;
        let mut edits = self.edits;
        if self.editing_crop {
            edits.crop = None;
        }
        let prepared = self.prepared_preview.clone();
        cx.spawn_in(window, async move |this, cx| {
            let frame = cx
                .background_executor()
                .spawn(async move {
                    let prepared = match prepared {
                        Some(prepared) => prepared,
                        None => Arc::new(source.prepare_preview_edited(tracks, edits)?),
                    };
                    let mut frame = prepared.frame(&runtime, position, 1280)?;
                    crate::capture_editor::swap_red_blue(&mut frame.rgba);
                    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
                        .ok_or("Invalid recording preview image")?;
                    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
                    Ok::<_, String>((image, prepared))
                })
                .await;
            let updated = this.update_in(cx, |v, window, cx| {
                v.frame_busy = false;
                if !request.current(v.frame_generation, v.position, v.playing) {
                    return;
                }
                match frame {
                    Ok((image, prepared)) => {
                        v.prepared_preview = Some(prepared);
                        if v.play_pending && !v.exiting && v.audio_wait.is_none() {
                            v.start_playback(cx);
                        }
                        if let Some(previous) = v.frame.replace(image) {
                            let _ = window.drop_image(previous);
                        }
                    }
                    Err(error) => {
                        v.pause_playback(cx);
                        v.notice = Some(error);
                    }
                }
                cx.notify();
            });
            if updated.is_err() {
                let _ = this.update(cx, |v, _| v.frame_busy = false);
            }
        })
        .detach();
    }
    fn save_selection(&mut self, cx: &mut Context<Self>) {
        let (Some(source), Some(range)) = (self.source.clone(), self.range) else {
            return;
        };
        self.selection_next = Some(SelectionUpdate {
            source,
            range,
            gif: self.gif,
            width: self.gif_width,
            fps: self.gif_fps,
            tracks: self.tracks,
            edits: self.edits,
        });
        self.selection_failed = false;
        self.persist_next_selection(cx);
    }
    fn persist_next_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection_save.is_some() || self.selection_failed {
            return;
        }
        let Some(update) = self.selection_next.take() else {
            return;
        };
        self.selection_save = Some(cx.spawn(async move |this, cx| {
            let retry = update.clone();
            let result = cx.background_executor().spawn(async move {
                update.source.save_selection(update.range)?;
                let value = serde_json::json!({"gif":update.gif, "gif_width":update.width, "gif_fps":update.fps, "tracks":update.tracks,"edits":update.edits});
                let result = (|| -> std::io::Result<()> {
                    use std::io::Write;
                    let mut file = tempfile::NamedTempFile::new_in(&update.source.recovery_directory)?;
                    file.write_all(serde_json::to_string(&value)?.as_bytes())?;
                    file.as_file().sync_all()?;
                    file.persist(update.source.recovery_directory.join("preview-options.json")).map_err(|e| e.error)?;
                    Ok(())
                })();
                result.map_err(|e| format!("E_RECORDING_SELECTION_SAVE: {e}"))
            }).await;
            let _ = this.update(cx, |v, cx| {
                v.selection_save = None;
                if let Err(error) = result {
                    v.notice = Some(error);
                    v.selection_failed = true;
                    if v.selection_next.is_none() { v.selection_next = Some(retry); }
                }
                v.persist_next_selection(cx);
                cx.notify();
            });
        }));
    }
    fn seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.exporting() || self.picker_pending || self.exiting {
            return;
        }
        self.pause_playback(cx);
        let (Some(bounds), Some(source)) = (self.timeline.get(), self.source.as_ref()) else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.);
        let ratio = (f32::from(x - bounds.origin.x) / width).clamp(0., 1.);
        let at = Duration::from_secs_f64(source.duration.as_secs_f64() * ratio as f64);
        self.set_seek_position(at, cx);
    }
    fn set_seek_position(&mut self, at: Duration, cx: &mut Context<Self>) {
        let (Some(source), Some(mut range)) = (&self.source, self.range) else {
            return;
        };
        let minimum = Duration::from_millis(1).min(source.duration);
        match self.dragging {
            Some(DragPoint::Start) => {
                range.start = at.min(range.end.saturating_sub(minimum));
                self.position = range.start;
            }
            Some(DragPoint::End) => {
                range.end = at.max((range.start + minimum).min(source.duration));
                self.position = range.end.saturating_sub(Duration::from_millis(1));
            }
            _ => self.position = at.min(source.duration.saturating_sub(Duration::from_millis(1))),
        }
        self.range = Some(range);
        // A seek supersedes the in-flight still, even on a round trip to the same time.
        self.frame_generation += 1;
        self.frame_requested = None;
        cx.notify();
    }
    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        if self.picker_pending || self.active() || self.exiting {
            return;
        }
        self.picker_pending = true;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                self.language
                    .text("选择保存文件夹", "Choose output folder")
                    .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |v, cx| {
                v.picker_pending = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            v.save_output(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        v.notice = Some(
                            v.language
                                .text("无法读取文件夹，请重试", "Could not read folder. Try again")
                                .into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn suggested_name(&self) -> String {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        format!(
            "Ameow-recording-{stamp}.{}",
            if self.gif { "gif" } else { "mp4" }
        )
    }
    fn save_as(&mut self, cx: &mut Context<Self>) {
        if !self.begin_save_picker(cx) {
            return;
        }
        let picker = cx.prompt_for_new_path(&self.output, Some(&self.suggested_name()));
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(path)) => Ok(path),
                _ => Err("save-as picker failed".into()),
            };
            let _ = this.update(cx, |v, cx| v.finish_save_picker(result, cx));
        })
        .detach();
    }
    fn begin_save_picker(&mut self, cx: &mut Context<Self>) -> bool {
        if self.picker_pending || self.exporting() || self.exiting {
            return false;
        }
        self.picker_pending = true;
        self.pause_playback(cx);
        true
    }
    fn finish_save_picker(
        &mut self,
        result: Result<Option<PathBuf>, String>,
        cx: &mut Context<Self>,
    ) {
        if !self.picker_pending {
            return;
        }
        self.picker_pending = false;
        match result {
            Ok(Some(path)) => self.export_to(path, cx),
            Ok(None) => {}
            _ => {
                self.notice = Some(
                    self.language
                        .text(
                            "无法打开另存窗口，请重试",
                            "Could not open Save As. Try again",
                        )
                        .into(),
                );
                if self.preserve_picker_export {
                    self.picker_export_error = self.notice.clone();
                }
            }
        }
        cx.notify();
    }
    fn export_to(&mut self, destination: PathBuf, cx: &mut Context<Self>) {
        self.begin_export(destination, false, cx);
    }
    fn can_retry_export(&self) -> bool {
        self.export_intent
            .as_ref()
            .is_some_and(|i| i.gif == self.gif)
            && !self.exporting()
            && !self.exiting
            && !self.picker_pending
            && !self.editing_crop
    }
    fn retry_export(&mut self, cx: &mut Context<Self>) {
        if self.can_retry_export()
            && let Some(intent) = self.export_intent.take()
        {
            self.begin_export(intent.destination, intent.copy, cx);
        }
    }
    fn begin_export(&mut self, destination: PathBuf, copy: bool, cx: &mut Context<Self>) {
        if self.exporting() || self.picker_pending || (self.exiting && !self.preserve_picker_export)
        {
            return;
        }
        let (Some(source), Some(range), Some(runtime)) =
            (self.source.clone(), self.range, self.runtime.clone())
        else {
            return;
        };
        self.pause_playback(cx);
        self.notice = None;
        self.export_notice = None;
        self.save_selection(cx);
        let format = if self.gif {
            ExportFormat::Gif {
                max_width: self.gif_width,
                fps: self.gif_fps,
            }
        } else {
            ExportFormat::Mp4
        };
        let mut tracks = self.tracks;
        if self.gif {
            tracks.system_audio = false;
        }
        self.saved_file = None;
        self.export_intent = Some(ExportIntent {
            destination: destination.clone(),
            copy,
            gif: self.gif,
        });
        self.export_start = ExportStart::Starting;
        let edits = self.edits;
        let language = self.language;
        self._work = Some(cx.spawn(async move |this, cx| {
            let mut result = Some(
                cx.background_executor()
                    .spawn(async move {
                        if destination.parent().is_some_and(|p|p.is_file()){
                            return Err(language.text("保存位置被文件占用，请更换文件夹或移开该文件后重试。","A file occupies the destination folder. Choose another folder or move that file and retry.").to_owned());
                        }
                        if destination.exists(){
                            return Err(language.text("同名文件已存在，请另存为其他名称。","File already exists. Use Save As to choose another name.").to_owned());
                        }
                        ExportJob::start_edited(
                            source,
                            ExportOptions {
                                range,
                                destination,
                                format,
                            },
                            tracks,
                            edits,
                            runtime,
                        )
                        .map(Arc::new)
                    })
                    .await,
            );
            let updated = this.update(cx, |v, cx| {
                let cancelled = v.export_start == ExportStart::Cancelled
                    || (v.exiting && !v.preserve_picker_export);
                v.export_start = ExportStart::Idle;
                match result.take().unwrap() {
                    Ok(job) => {
                        if cancelled {
                            job.cancel();
                        }
                        v.export = Some(job);
                    }
                    Err(error) => {
                        if v.preserve_picker_export {
                            v.picker_export_error = Some(error.clone());
                        }
                        v.notice = Some(error);
                    }
                }
                cx.notify();
            });
            if updated.is_err()
                && let Some(Ok(job)) = result
            {
                cx.background_executor()
                    .spawn(async move {
                        job.cancel();
                        job.wait();
                    })
                    .await;
            }
        }));
        cx.notify();
    }
    fn cancel_export(&mut self, cx: &mut Context<Self>) {
        if self.export_start == ExportStart::Starting {
            self.export_start = ExportStart::Cancelled;
        }
        if let Some(job) = &self.export {
            job.cancel();
        }
        cx.notify();
    }
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let label = label.into();
        gpui_base::Button::new(id)
            .accessibility_label(label.to_string())
            .disabled(!enabled)
            .opacity(if enabled { 1. } else { 0.45 })
            .h(px(32.))
            .px(px(10.))
            .rounded(px(tokens::CONTROL_RADIUS))
            .border_1()
            .border_color(m.control_edge())
            .bg(m.control_fill())
            .text_color(p.primary_text())
            .text_size(px(13.))
            .child(label)
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(m.control_hover()))
                    .on_click(cx.listener(move |v, _, w, cx| action(v, w, cx)))
            })
            .into_any_element()
    }
    fn save_output(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let result = ameow_next::screen_tools::Preferences::load(&self.root).and_then(|mut all| {
            all.recording_output = Some(path.clone());
            all.persist(&self.root)
        });
        match result {
            Ok(()) => {
                self.output = path.clone();
                self.recoveries.clear();
                self.load_recoveries(cx);
                cx.emit(RecordingEvent::Output(path));
                self.notice = None;
            }
            Err(e) => self.notice = Some(e),
        }
        cx.notify();
    }
    fn toggle_recording_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            if session.snapshot().phase == RecordingPhase::Paused {
                session.resume();
            } else {
                session.pause();
            }
            self.snapshot = Some(session.snapshot());
            cx.notify();
        }
    }
    pub fn begin_take(
        &mut self,
        target: RecordingTarget,
        bounds: CaptureRect,
        preferences: RecordingPreferences,
        quick: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        preferences.validate()?;
        self.configure_region(None, cx)?;
        self.anchor = Some(bounds);
        self.target = Some(target);
        self.quick = quick;
        self.audio = preferences.system_audio;
        self.preferences = preferences;
        self.snapshot = None;
        self.live = Default::default();
        self.session = None;
        self.source = None;
        self.range = None;
        self.export_intent = None;
        self.export_notice = None;
        if let Some(old) = self.frame.take() {
            let _ = window.drop_image(old);
        }
        if let Ok(saved) = ameow_next::screen_tools::Preferences::load(&self.root)
            && let Some(path) = saved.recording_output
        {
            self.output = path;
        }
        let placement = self.place_for(Page::Preparing, window, cx)?;
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let show = !self.fixture_quiet;
        #[cfg(not(all(feature = "screen-tools-fixture", debug_assertions)))]
        let show = true;
        if show && placement.is_none() {
            selection_visibility(window, true)?;
        }
        self.start(placement, cx);
        Ok(())
    }
    pub fn show_recovered(
        &mut self,
        recovered: Recovered,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.configure_region(None, cx)?;
        self.anchor = None;
        self.target = None;
        self.quick = false;
        self.runtime = Some(recovered.runtime);
        self.output = recovered.destination;
        self.show_source(recovered.source, Some(window), cx);
        self.position_window(window, cx)?;
        self.set_region_selection_visible(true, window, cx)
    }
    fn invalidate_preview(&mut self, cx: &mut Context<Self>) {
        self.pause_playback(cx);
        self.frame_generation += 1;
        self.frame_requested = None;
        self.prepared_preview = None;
        cx.notify();
    }
    fn save_default(&mut self, copy: bool, cx: &mut Context<Self>) {
        if self.exporting() || self.picker_pending || self.exiting {
            return;
        }
        self.begin_export(self.output.join(self.suggested_name()), copy, cx);
    }
    fn retake(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Preview {
            if self.busy() || self.exiting || self.selection_failed {
                self.notice = Some(
                    self.language
                        .text("请先完成当前保存或重试", "Finish or retry saving first")
                        .into(),
                );
                cx.notify();
                return;
            }
            if let Some(source) = &self.source
                && let Err(error) = recording::mark_discarded(&source.recovery_directory)
            {
                self.notice = Some(format!(
                    "{} · {error}",
                    self.language.text(
                        "无法放弃录屏，请重试",
                        "Could not discard recording. Try again"
                    )
                ));
                cx.notify();
                return;
            }
        }
        if let Err(error) = self.configure_region(None, cx) {
            self.notice = Some(error);
            cx.notify();
            return;
        }
        self.session = None;
        self.source = None;
        cx.emit(RecordingEvent::SelectRegion);
    }
    fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pause_playback(cx);
        if self.selection_failed {
            self.save_selection(cx);
            return;
        }
        if self.busy() || self.exiting {
            return;
        }
        self.invalidate_preview(cx);
        if let Some(image) = self.frame.take() {
            let _ = window.drop_image(image);
        }
        self.session = None;
        self.placement = None;
        self.source = None;
        self.runtime = None;
        self.page = Page::Configure;
        window.remove_window();
    }
    fn preparation(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let countdown = self.countdown_remaining;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(if countdown > 0 {
                format!("{}  {countdown}", l.text("准备录制", "Starting in"))
            } else {
                l.text("准备中…", "Preparing…").to_owned()
            })
            .when(countdown > 0, |s| {
                s.child(self.button(
                    "record-now",
                    l.text("立即开始", "Start now"),
                    true,
                    cx,
                    |v, _, _| v.skip_countdown.set(true),
                ))
            })
            .child(self.button(
                "record-cancel",
                l.text("取消", "Cancel"),
                !self.exiting,
                cx,
                |v, _, cx| v.stop(cx),
            ))
            .into_any_element()
    }
    fn options(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let enabled = !self.exiting && !self.picker_pending;
        let mut items = div()
            .id("record-recoveries")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.));
        if !self.recoveries.is_empty() {
            items = items.child(
                div()
                    .text_size(px(12.))
                    .text_color(Palette::new(self.night).neutral)
                    .child(l.text("找回录屏", "Recover recordings")),
            );
        }
        for (index, entry) in self.recoveries.iter().enumerate() {
            let item = entry.clone();
            let (title, info) = recording_details(entry, l);
            let label = format!("{title}  ·  {info}");
            items = items.child(div().flex_none().child(self.button(
                ("record-recover", index),
                label,
                enabled,
                cx,
                move |v, _, cx| v.recover(item.clone(), cx),
            )));
        }
        let panel = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .window_control_area(WindowControlArea::Drag)
                            .font_weight(FontWeight::MEDIUM)
                            .child(l.text("录屏选项", "Recording options")),
                    )
                    .child(self.button(
                        "record-close",
                        l.text("关闭", "Close"),
                        enabled,
                        cx,
                        |v, w, cx| v.close_preview(w, cx),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.output.display().to_string()),
                    )
                    .child(self.button(
                        "record-folder",
                        l.text("更改保存目录…", "Change folder…"),
                        enabled,
                        cx,
                        |v, _, cx| v.choose_directory(cx),
                    )),
            );
        #[cfg(target_os = "macos")]
        let panel = panel.when(!recording::pointer_permission(), |s| {
            s.child(self.button(
                "record-mouse-access",
                l.text("允许捕获点击…", "Allow mouse event capture…"),
                enabled,
                cx,
                |v, _, cx| {
                    if !recording::request_pointer_permission() {
                        v.notice = Some(
                            v.language
                                .text(
                                    "请在系统设置的输入监控中允许 Ameow，然后重试",
                                    "Allow Ameow in System Settings > Input Monitoring, then retry",
                                )
                                .into(),
                        );
                    }
                    cx.notify();
                },
            ))
        });
        panel
            .child(items)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .justify_end()
                    .child(self.button(
                        "record-refresh",
                        l.text("刷新", "Refresh"),
                        enabled,
                        cx,
                        |v, _, cx| v.load_recoveries(cx),
                    ))
                    .child(self.button(
                        "record-select",
                        l.text("选择录制范围", "Select capture area"),
                        enabled,
                        cx,
                        |v, _, cx| v.retake(cx),
                    )),
            )
            .into_any_element()
    }
    fn quick_save(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let encoding = self.exporting();
        let enabled = !self.exiting && !self.picker_pending;
        let retry = !encoding && self.saved_file.is_none();
        div()
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .truncate()
                    .window_control_area(WindowControlArea::Drag)
                    .child(self.export_notice.clone().unwrap_or_else(|| {
                        if encoding {
                            l.text("正在保存 MP4…", "Saving MP4…")
                        } else {
                            l.text("未能保存，录制已保留", "Save failed. Recording retained")
                        }
                        .to_string()
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .when(encoding, |s| {
                        s.child(self.button(
                            "quick-cancel",
                            l.text("取消导出", "Cancel export"),
                            enabled,
                            cx,
                            |v, _, cx| v.cancel_export(cx),
                        ))
                    })
                    .when(retry, |s| {
                        s.child(self.button(
                            "quick-retry",
                            l.text("重试", "Retry"),
                            enabled,
                            cx,
                            |v, _, cx| {
                                if v.can_retry_export() {
                                    v.retry_export(cx)
                                } else {
                                    v.save_default(false, cx)
                                }
                            },
                        ))
                        .child(self.button(
                            "quick-save-as",
                            l.text("另存为…", "Save as…"),
                            enabled,
                            cx,
                            |v, _, cx| v.save_as(cx),
                        ))
                    })
                    .when(!encoding, |s| {
                        s.child(self.button(
                            "quick-review",
                            l.text("回放", "Review"),
                            enabled,
                            cx,
                            |v, _, cx| {
                                v.quick = false;
                                v.page = Page::Preview;
                                cx.notify();
                            },
                        ))
                        .child(self.button(
                            "quick-close",
                            l.text("关闭", "Close"),
                            enabled,
                            cx,
                            |v, w, cx| v.close_preview(w, cx),
                        ))
                    }),
            )
            .into_any_element()
    }
}
impl Render for RecordingWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.restore_live_focus(window, cx);
        let p = Palette::new(self.night);
        let panel = matches!(
            self.page,
            Page::Configure | Page::Preparing | Page::QuickSave
        );
        div()
            .size_full()
            .relative()
            .font(tokens::desktop_ui_font())
            .text_size(px(13.))
            .text_color(p.primary_text())
            .when(panel, |s| {
                s.rounded(px(12.))
                    .bg(tokens::NeutralMaterial::new(self.night).settings_film())
            })
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, event: &KeyDownEvent, window, cx| {
                if event.prefer_character_input {
                    return;
                }
                if v.page == Page::Preview && v.preview_key(event, window, cx) {
                    return;
                }
                if v.active() && v.live_key(event, window, cx) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" if v.page == Page::Preparing => v.stop(cx),
                    "escape" if !v.active() => v.close_preview(window, cx),
                    "space"
                        if v.page == Page::Preview
                            && !v.editing_crop
                            && !v.exporting()
                            && !v.picker_pending
                            && !v.exiting =>
                    {
                        v.toggle_playback(cx)
                    }
                    "tab" => {
                        if event.keystroke.modifiers.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                    }
                    _ => {}
                }
            }))
            .child(match self.page {
                Page::Configure => self.options(cx),
                Page::Preparing => self.preparation(cx),
                Page::Recording | Page::Settling => self.controls(cx),
                Page::Preview => self.preview(cx),
                Page::QuickSave => self.quick_save(cx),
            })
            .when(self.page == Page::Preview && self.can_retry_export(), |s| {
                s.child(
                    div()
                        .absolute()
                        .right(px(8.))
                        .top(px(4.))
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .bg(p.surface)
                        .child(self.button(
                            "retry-export",
                            self.language.text("重试导出", "Retry export"),
                            true,
                            cx,
                            |v, _, cx| v.retry_export(cx),
                        )),
                )
            })
            .when_some(
                self.notice
                    .clone()
                    .filter(|_| !matches!(self.page, Page::Recording | Page::Settling)),
                |s, text| {
                    s.child(
                        div()
                            .absolute()
                            .left(px(6.))
                            .right(px(
                                if self.page == Page::Preview && self.can_retry_export() {
                                    124.
                                } else {
                                    6.
                                },
                            ))
                            .when(self.active(), |el| el.bottom(px(3.)))
                            .when(!self.active(), |el| el.top(px(4.)))
                            .rounded(px(6.))
                            .p(px(6.))
                            .text_size(px(12.))
                            .text_color(p.red)
                            .bg(p.surface)
                            .truncate()
                            .child(text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|v, _, _, cx| {
                                    v.notice = None;
                                    cx.notify();
                                }),
                            ),
                    )
                },
            )
    }
}
#[cfg(windows)]
fn native_handle(window: &Window) -> Result<windows::Win32::Foundation::HWND, String> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window)
        .map_err(|e| e.to_string())?
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => {
            Ok(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _))
        }
        _ => Err("E_RECORDING_WINDOW: native HWND unavailable".into()),
    }
}
fn exclude_control_from_capture(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
        };
        let hwnd = native_handle(window)?;
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                GWL_STYLE, SetWindowLongPtrW, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_POPUP,
            };
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                (WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize,
            );
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
        }
        .map_err(|e| format!("E_RECORDING_CONTROL_EXCLUSION: {e}"))?;
    }
    let _ = window;
    Ok(())
}
fn selection_visibility(window: &Window, visible: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
        unsafe {
            let _ = ShowWindow(
                native_handle(window)?,
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
            windows::Win32::Graphics::Dwm::DwmFlush().map_err(|e| e.to_string())?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let native = crate::native::handle(window);
        let window = native
            .window()
            .ok_or("E_RECORDING_WINDOW: native window unavailable")?;
        if visible {
            window.orderFront(None);
        } else {
            window.orderOut(None);
        }
    }
    Ok(())
}
