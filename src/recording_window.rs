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

fn stop_requested(exiting: bool, preparation: Option<&Preparation>) -> bool {
    exiting || preparation.is_some_and(Preparation::is_cancelled)
}

#[cfg(test)]
mod tests {
    use super::{Preparation, stop_requested};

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

pub enum RecordingEvent {
    Active(bool),
    SelectRegion,
    Screenshot,
    CaptureStateChanged,
    Preferences(RecordingPreferences),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Configure,
    Preparing,
    Recording,
    Settling,
    Preview,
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
    targets: Option<RecordingTargets>,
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
    notice: Option<String>,
    picker_pending: bool,
    preserve_picker_export: bool,
    picker_export_error: Option<String>,
    compact: bool,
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
) -> Result<(WindowHandle<RecordingWindow>, Entity<RecordingWindow>), String> {
    let handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(540.), px(560.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(language.text("Ameow · 录屏", "Ameow · Recording").into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                app_owns_titlebar_drag: true,
                is_resizable: true,
                is_minimizable: true,
                window_min_size: Some(size(px(360.), px(180.))),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    RecordingWindow::new(
                        root, output, language, night, stop_label, true, window, cx,
                    )
                })
            },
        )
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
}
impl RecordingWindow {
    fn new(
        root: PathBuf,
        output: PathBuf,
        language: Language,
        night: bool,
        stop_label: String,
        load_targets: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            owner
                .update(cx, |v, cx| {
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
                    .timer(Duration::from_millis(80))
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
        let mut this = Self {
            window_handle: handle,
            root,
            output,
            language,
            night,
            stop_label,
            page: Page::Configure,
            focus,
            targets: None,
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
            notice: saved.err(),
            picker_pending: false,
            preserve_picker_export: false,
            picker_export_error: None,
            compact: false,
            exiting: false,
            _poll: poll,
            _work: None,
            #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
            fixture_quiet: false,
        };
        if load_targets {
            this.load_targets(cx);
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
        self.pause_playback(cx);
        if self.page == Page::Recording
            && let Some(session) = self.session.clone()
        {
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
        } else if self.page == Page::Preparing {
            if let Some(control) = &self.preparation {
                control.cancel();
            }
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
        self.compact = false;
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
    fn load_targets(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let output = self.output.clone();
        self._work = Some(cx.spawn(async move |this, cx| {
            let (targets, recoveries) = cx
                .background_executor()
                .spawn(async move {
                    let targets = recording::available_targets();
                    let recoveries = (|| -> Result<Vec<RecoverableRecording>, String> {
                        let mut items = recording::recoverable_sources_from_catalog(&root)?;
                        items.extend(recording::recoverable_sources(&output)?);
                        items.sort_by(|a, b| a.recovery_directory.cmp(&b.recovery_directory));
                        items.dedup_by(|a, b| a.recovery_directory == b.recovery_directory);
                        items.sort_by_key(|r| {
                            std::cmp::Reverse(
                                std::fs::metadata(&r.recovery_directory)
                                    .and_then(|m| m.modified())
                                    .ok(),
                            )
                        });
                        Ok(items)
                    })();
                    (targets, recoveries)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match targets {
                    Ok(targets) => {
                        if let Some(selected) = &v.target {
                            let present = match selected {
                                RecordingTarget::Display(id) => {
                                    targets.displays.iter().any(|d| d.id == *id)
                                }
                                RecordingTarget::Window(id) => {
                                    targets.windows.iter().any(|w| w.id == *id)
                                }
                                RecordingTarget::Region(_) => true,
                            };
                            if !present {
                                v.target = None;
                                v.notice = Some(
                                    v.language
                                        .text(
                                            "原录制目标已关闭，请重新选择",
                                            "The selected target closed. Choose another target",
                                        )
                                        .into(),
                                );
                            }
                        } else {
                            v.target = targets
                                .displays
                                .first()
                                .map(|d| RecordingTarget::Display(d.id));
                        }
                        v.targets = Some(targets);
                    }
                    Err(error) => v.notice = Some(error),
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
                .spawn(async move {
                    let runtime = MediaRuntime::prepare_with_control(root, &control)?;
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
                    Ok::<_, String>((runtime, source, entry.destination))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.preparation = None;
                match result {
                    Ok((runtime, source, destination)) => {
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
    fn start(&mut self, cx: &mut Context<Self>) {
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
        cx.emit(RecordingEvent::CaptureStateChanged);
        let root = self.root.clone();
        let control = Preparation::default();
        self.preparation = Some(control.clone());
        self.page = Page::Preparing;
        self.notice = None;
        self._work = Some(cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_executor()
                .spawn({
                    let control = control.clone();
                    async move { MediaRuntime::prepare_with_control(root, &control) }
                })
                .await;
            let result = match prepared {
                Err(error) => Err(error),
                Ok(runtime) => {
                    for remaining in (1..=countdown).rev() {
                        if control.is_cancelled() {
                            break;
                        }
                        let _ = this.update(cx, |v, cx| {
                            v.countdown_remaining = remaining;
                            cx.notify();
                        });
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                    }
                    let _ = this.update(cx, |v, cx| {
                        v.countdown_remaining = 0;
                        cx.notify();
                    });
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
                            Ok::<_, String>((runtime, Arc::new(session)))
                        })
                        .await
                }
            };
            let _ = this.update(cx, |v, cx| {
                let preparation = v.preparation.take();
                match result {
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
            });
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
                            if let Some(w) = window.as_deref_mut() {
                                w.resize(size(px(540.), px(560.)));
                            }
                        }
                    }
                    _ => {
                        if !self.compact
                            && let Some(w) = window.as_deref_mut()
                        {
                            w.resize(size(px(440.), px(132.)));
                            self.compact = true;
                        }
                    }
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
                    self.export_notice = snapshot.output.map(|p| {
                        format!("{} {}", self.language.text("已保存", "Saved"), p.display())
                    });
                    self.export = None;
                }
                ExportPhase::Cancelled => {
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
            self.position = (self.position + delta).min(range.end);
            if self.position >= range.end {
                self.playing = false;
            }
            cx.notify();
        }
        if self.page == Page::Preview
            && self.compact
            && !self.exiting
            && let Some(w) = window.as_deref_mut()
        {
            w.resize(size(px(780.), px(580.)));
            self.compact = false;
            if !self.exiting {
                w.activate_window();
            }
        }
        if self.page == Page::Preview
            && !self.exiting
            && let Some(w) = window.as_deref_mut()
        {
            self.request_frame(w, cx);
        }
        if window_lost {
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
        let range = source.saved_selection();
        #[derive(serde::Deserialize)]
        struct Options {
            gif: bool,
            gif_width: u32,
            gif_fps: u32,
            #[serde(default)]
            tracks: Option<ExportTracks>,
        }
        let mut saved_tracks = None;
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
        self.compact = true;
        if !self.exiting
            && let Some(w) = window
        {
            w.resize(size(px(780.), px(580.)));
            w.activate_window();
            self.compact = false;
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
        if self.audio_wait.is_some() {
            self.play_pending = true;
            return;
        }
        self.play_pending = false;
        if self.tracks.system_audio && !self.gif {
            match AudioPreview::start(source, runtime, self.position, range.end) {
                Ok(audio) => self.audio_preview = Some(Arc::new(audio)),
                Err(error) => {
                    self.notice = Some(error);
                    self.playing = false;
                    return;
                }
            }
        }
        self.playing = true;
        self.last_tick = Instant::now();
        cx.notify();
    }
    fn pause_playback(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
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
    fn request_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.frame_busy || self.frame_requested == Some(self.position) {
            return;
        }
        let (Some(source), Some(runtime)) = (self.source.clone(), self.runtime.clone()) else {
            return;
        };
        let position = self
            .position
            .min(source.duration.saturating_sub(Duration::from_millis(1)));
        let generation = self.frame_generation;
        self.frame_requested = Some(self.position);
        self.frame_busy = true;
        let tracks = self.tracks;
        let prepared = self.prepared_preview.clone();
        cx.spawn_in(window, async move |this, cx| {
            let frame = cx
                .background_executor()
                .spawn(async move {
                    let prepared = match prepared {
                        Some(prepared) => prepared,
                        None => Arc::new(source.prepare_preview(tracks)?),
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
                if generation != v.frame_generation {
                    return;
                }
                match frame {
                    Ok((image, prepared)) => {
                        v.prepared_preview = Some(prepared);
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
                let value = serde_json::json!({"gif":update.gif, "gif_width":update.width, "gif_fps":update.fps, "tracks":update.tracks});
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
        let (Some(bounds), Some(source), Some(mut range)) =
            (self.timeline.get(), self.source.as_ref(), self.range)
        else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.);
        let ratio = (f32::from(x - bounds.origin.x) / width).clamp(0., 1.);
        let at = Duration::from_secs_f64(source.duration.as_secs_f64() * ratio as f64);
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
                            v.output = path;
                            v.notice = None;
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
        self.export_start = ExportStart::Starting;
        self._work = Some(cx.spawn(async move |this, cx| {
            let mut result = Some(
                cx.background_executor()
                    .spawn(async move {
                        ExportJob::start_with_tracks(
                            source,
                            ExportOptions {
                                range,
                                destination,
                                format,
                            },
                            tracks,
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
    fn save_preferences(&mut self, candidate: RecordingPreferences, cx: &mut Context<Self>) {
        let result = (|| {
            let mut all = ameow_next::screen_tools::Preferences::load(&self.root)?;
            all.recording = candidate;
            all.persist(&self.root)
        })();
        match result {
            Ok(()) => {
                self.preferences = candidate;
                self.audio = candidate.system_audio;
                self.notice = None;
                cx.emit(RecordingEvent::Preferences(candidate));
            }
            Err(error) => self.notice = Some(error),
        }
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
    fn preflight_controls(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(self.button(
                "record-cursor",
                format!(
                    "{} · {}",
                    l.text("鼠标", "Cursor"),
                    if self.preferences.cursor {
                        l.text("开", "On")
                    } else {
                        l.text("关", "Off")
                    }
                ),
                enabled,
                cx,
                |v, _, cx| {
                    let mut candidate = v.preferences;
                    candidate.cursor = !v.preferences.cursor;
                    v.save_preferences(candidate, cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-clicks",
                format!(
                    "{} · {}",
                    l.text("点击", "Clicks"),
                    if self.preferences.clicks {
                        l.text("开", "On")
                    } else {
                        l.text("关", "Off")
                    }
                ),
                enabled,
                cx,
                |v, _, cx| {
                    let mut candidate = v.preferences;
                    candidate.clicks = !v.preferences.clicks;
                    v.save_preferences(candidate, cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-countdown",
                format!(
                    "{} · {} s",
                    l.text("倒计时", "Countdown"),
                    self.preferences.countdown
                ),
                enabled,
                cx,
                |v, _, cx| {
                    let mut candidate = v.preferences;
                    candidate.countdown = match v.preferences.countdown {
                        0 => 3,
                        3 => 5,
                        _ => 0,
                    };
                    v.save_preferences(candidate, cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-fps",
                format!("{} fps", self.preferences.fps),
                enabled,
                cx,
                |v, _, cx| {
                    let mut candidate = v.preferences;
                    candidate.fps = match v.preferences.fps {
                        15 => 30,
                        30 => 60,
                        _ => 15,
                    };
                    v.save_preferences(candidate, cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-quality",
                match self.preferences.quality {
                    RecordingQuality::Compact => l.text("精简", "Compact"),
                    RecordingQuality::Standard => l.text("标准", "Standard"),
                    RecordingQuality::High => l.text("高画质", "High quality"),
                },
                enabled,
                cx,
                |v, _, cx| {
                    let mut candidate = v.preferences;
                    candidate.quality = match v.preferences.quality {
                        RecordingQuality::Compact => RecordingQuality::Standard,
                        RecordingQuality::Standard => RecordingQuality::High,
                        RecordingQuality::High => RecordingQuality::Compact,
                    };
                    v.save_preferences(candidate, cx);
                    cx.notify();
                },
            ))
            .into_any_element()
    }
    fn configuration(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let enabled = self.page == Page::Configure && !self.picker_pending && !self.exiting;
        let mut targets = div().flex().flex_col().gap(px(6.));
        if !self.recoveries.is_empty() {
            targets = targets.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(l.text("恢复录制", "Recover a recording")),
            );
            for (index, entry) in self.recoveries.iter().enumerate() {
                let item = entry.clone();
                let label = match &entry.source {
                    Some(source) => format!(
                        "{} {} · {} × {}",
                        l.text("恢复", "Recover"),
                        time_label(source.duration),
                        source.width,
                        source.height
                    ),
                    None => l
                        .text("重试结束上次录制…", "Retry finishing the last recording…")
                        .into(),
                };
                targets = targets.child(self.button(
                    ("record-recover", index),
                    label,
                    enabled,
                    cx,
                    move |v, _, cx| v.recover(item.clone(), cx),
                ));
            }
            targets = targets.child(
                div()
                    .mt(px(8.))
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(l.text("新录制", "New recording")),
            );
        }
        if let Some(list) = &self.targets {
            for item in &list.displays {
                let id = item.id;
                let selected = matches!(self.target, Some(RecordingTarget::Display(v)) if v == id);
                let label = format!(
                    "{}  {} × {}",
                    item.label, item.bounds.width, item.bounds.height
                );
                targets = targets.child(self.target_button(
                    ("record-display", id),
                    label,
                    selected,
                    enabled,
                    cx,
                    move |v| v.target = Some(RecordingTarget::Display(id)),
                ));
            }
            targets = targets.child(self.button(
                "record-region",
                match &self.target {
                    Some(RecordingTarget::Region(r)) => format!(
                        "{}  {} × {}",
                        l.text("重新框选区域", "Select region again"),
                        r.width,
                        r.height
                    ),
                    _ => l.text("框选区域…", "Select region…").into(),
                },
                enabled,
                cx,
                |_, _, cx| cx.emit(RecordingEvent::SelectRegion),
            ));
            if !list.windows.is_empty() {
                targets = targets.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(12.))
                        .text_color(p.neutral)
                        .child(l.text("指定窗口", "Application window")),
                );
            }
            for item in &list.windows {
                let id = item.id;
                let selected = matches!(self.target, Some(RecordingTarget::Window(v)) if v == id);
                targets = targets.child(self.target_button(
                    ("record-window", id),
                    item.label.clone(),
                    selected,
                    enabled,
                    cx,
                    move |v| v.target = Some(RecordingTarget::Window(id)),
                ));
            }
        } else {
            targets = targets.child(
                div()
                    .text_color(p.neutral)
                    .child(l.text("正在读取屏幕与窗口…", "Reading displays and windows…")),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .h(px(28.))
                    .window_control_area(WindowControlArea::Drag)
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.text("录制范围", "Capture target")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(self.button(
                        "capture-mode-screenshot",
                        l.text("截图", "Screenshot"),
                        enabled,
                        cx,
                        |_, _, cx| cx.emit(RecordingEvent::Screenshot),
                    ))
                    .child(self.button(
                        "capture-mode-recording",
                        l.text("录屏", "Recording"),
                        false,
                        cx,
                        |_, _, _| {},
                    )),
            )
            .child(
                div()
                    .id("record-target-list")
                    .flex_1()
                    .min_h(px(100.))
                    .overflow_y_scroll()
                    .child(targets),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(l.text("系统声音", "System audio"))
                    .child(self.button(
                        "record-audio",
                        if self.audio {
                            l.text("开启", "On")
                        } else {
                            l.text("关闭", "Off")
                        },
                        enabled,
                        cx,
                        |v, _, cx| {
                            let mut candidate = v.preferences;
                            candidate.system_audio = !v.audio;
                            v.save_preferences(candidate, cx);
                            cx.notify();
                        },
                    )),
            )
            .child(self.preflight_controls(enabled, cx))
            .when(cfg!(target_os = "macos") && self.preferences.clicks, |s| {
                #[cfg(target_os = "macos")]
                { return s.when(!recording::pointer_permission(), |s| s.child(self.button("record-mouse-access", l.text("允许捕获点击…", "Allow mouse event capture…"), enabled, cx, |v, _, cx| {
                    if !recording::request_pointer_permission() { v.notice = Some(v.language.text("请在系统设置的输入监控中允许 Ameow，然后重试", "Allow Ameow in System Settings > Input Monitoring, then retry").into()); }
                    cx.notify();
                }))); }
                #[cfg(not(target_os = "macos"))]
                { s }
            })
            .when(self.countdown_remaining > 0, |s| {
                s.child(format!(
                    "{} {}",
                    l.text("即将录制", "Starting in"),
                    self.countdown_remaining
                ))
            })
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
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child(self.output.display().to_string()),
                    )
                    .child(self.button(
                        "record-folder",
                        l.text("更改目录…", "Change folder…"),
                        enabled,
                        cx,
                        |v, _, cx| v.choose_directory(cx),
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(self.button(
                        "record-refresh",
                        l.text("刷新窗口", "Refresh windows"),
                        enabled,
                        cx,
                        |v, _, cx| v.load_targets(cx),
                    ))
                    .when(self.page == Page::Preparing, |s| {
                        s.child(self.button(
                            "record-cancel-preparation",
                            l.text("取消", "Cancel"),
                            !stop_requested(self.exiting, self.preparation.as_ref()),
                            cx,
                            |v, _, cx| v.stop(cx),
                        ))
                    })
                    .child(self.button(
                        "record-start",
                        if self.page == Page::Preparing {
                            l.text("正在准备…", "Preparing…")
                        } else {
                            l.text("开始录制", "Start recording")
                        },
                        enabled && self.target.is_some(),
                        cx,
                        |v, _, cx| v.start(cx),
                    )),
            )
            .into_any_element()
    }
    fn target_button(
        &self,
        id: (&'static str, u64),
        label: String,
        selected: bool,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        gpui_base::Button::new(id)
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .justify_start()
            .rounded(px(8.))
            .border_1()
            .border_color(if selected {
                p.blue.opacity(0.55)
            } else {
                m.control_edge()
            })
            .bg(if selected {
                m.selected_segment()
            } else {
                m.control_fill()
            })
            .text_size(px(13.))
            .text_color(p.primary_text())
            .accessibility_label(label.clone())
            .disabled(!enabled)
            .opacity(if enabled { 1. } else { 0.45 })
            .child(div().truncate().child(label))
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(m.control_hover()))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        action(v);
                        cx.notify();
                    }))
            })
            .into_any_element()
    }
    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let elapsed = self
            .snapshot
            .as_ref()
            .map(|s| s.elapsed)
            .unwrap_or_default();
        let status = if self.page == Page::Settling {
            l.text("正在结束录制…", "Finishing recording…")
        } else if self
            .snapshot
            .as_ref()
            .is_none_or(|s| s.phase == RecordingPhase::Starting)
        {
            l.text("正在启动录制…", "Starting recording…")
        } else if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.phase == RecordingPhase::Paused)
        {
            l.text("录制已暂停", "Recording paused")
        } else {
            l.text("正在录制", "Recording")
        };
        let audio = self
            .snapshot
            .as_ref()
            .map(|s| match &s.system_audio {
                SystemAudioStatus::Disabled => {
                    l.text("系统声音已关", "System audio off").to_owned()
                }
                SystemAudioStatus::Starting => {
                    l.text("系统声音准备中", "Starting system audio").into()
                }
                SystemAudioStatus::Capturing | SystemAudioStatus::Captured => {
                    l.text("系统声音", "System audio").into()
                }
                SystemAudioStatus::Unavailable(reason) => format!(
                    "{} {reason}",
                    l.text("系统声音不可用", "System audio unavailable")
                ),
            })
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().size(px(7.)).rounded_full().bg(p.red).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .h(px(28.))
                            .window_control_area(WindowControlArea::Drag)
                            .child(format!("{status}  {}", time_label(elapsed))),
                    )
                    .child(
                        self.button(
                            "record-pause",
                            if self
                                .snapshot
                                .as_ref()
                                .is_some_and(|s| s.phase == RecordingPhase::Paused)
                            {
                                l.text("继续", "Resume")
                            } else {
                                l.text("暂停录制", "Pause recording")
                            },
                            self.page == Page::Recording,
                            cx,
                            |v, _, cx| v.toggle_recording_pause(cx),
                        ),
                    )
                    .child(self.button(
                        "record-stop",
                        l.text("停止", "Stop"),
                        self.page == Page::Recording,
                        cx,
                        |v, _, cx| v.stop(cx),
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(11.))
                    .text_color(p.neutral)
                    .child(div().flex_1().min_w_0().truncate().child(audio))
                    .child(self.stop_label.clone()),
            )
            .into_any_element()
    }
    fn timeline(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let l = self.language;
        let (Some(source), Some(range)) = (&self.source, self.range) else {
            return div().into_any_element();
        };
        let total = source.duration.as_secs_f64().max(0.001);
        let start = (range.start.as_secs_f64() / total) as f32;
        let end = (range.end.as_secs_f64() / total) as f32;
        let position = (self.position.as_secs_f64() / total) as f32;
        let bounds = self.timeline.clone();
        let timeline = div()
            .id("record-timeline")
            .relative()
            .h(px(36.))
            .w_full()
            .cursor_pointer()
            .child(
                canvas(|_, _, _| (), move |b, _, _, _| bounds.set(Some(b)))
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .h(px(8.))
                    .w_full()
                    .rounded(px(3.))
                    .bg(p.neutral.opacity(0.15)),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(start))
                    .right(relative(1. - end))
                    .top(px(14.))
                    .h(px(8.))
                    .bg(p.blue.opacity(0.30)),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(position))
                    .top(px(7.))
                    .w(px(2.))
                    .h(px(22.))
                    .bg(p.primary_text()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, event: &MouseDownEvent, _, cx| {
                    v.dragging = Some(DragPoint::Playhead);
                    v.seek(event.position.x, cx);
                }),
            )
            .on_mouse_move(cx.listener(|v, event: &MouseMoveEvent, _, cx| {
                if v.dragging.is_some() && event.pressed_button == Some(MouseButton::Left) {
                    v.seek(event.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.dragging = None;
                    v.save_selection(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.dragging = None;
                    v.save_selection(cx);
                }),
            );
        let mut timeline = timeline;
        for (id, at, drag, label) in [
            (
                "record-in-handle",
                start,
                DragPoint::Start,
                l.text("入点", "In"),
            ),
            (
                "record-out-handle",
                end,
                DragPoint::End,
                l.text("出点", "Out"),
            ),
        ] {
            timeline = timeline.child(
                div()
                    .id(id)
                    .absolute()
                    .left(relative(at))
                    .top(px(4.))
                    .w(px(24.))
                    .h(px(28.))
                    .ml(px(-12.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.blue)
                    .bg(p.surface)
                    .cursor_col_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.dragging = Some(drag);
                            v.pause_playback(cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_center()
                            .text_color(p.blue)
                            .child(label),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(timeline)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(p.neutral)
                    .child(format!(
                        "{} {}",
                        l.text("入点", "In"),
                        time_label(range.start)
                    ))
                    .child(format!(
                        "{}  /  {}",
                        time_label(self.position),
                        time_label(source.duration)
                    ))
                    .child(format!(
                        "{} {}",
                        l.text("出点", "Out"),
                        time_label(range.end)
                    )),
            )
            .into_any_element()
    }
    fn preview_tracks(&self, idle: bool, cx: &mut Context<Self>) -> AnyElement {
        let available = self
            .source
            .as_ref()
            .map(RecordedSource::captured_tracks)
            .unwrap_or_default();
        let l = self.language;
        let mut row = div().flex().gap(px(6.)).flex_wrap();
        for (id, zh, en, present, selected, which) in [
            (
                "record-output-audio",
                "声音",
                "Audio",
                available.system_audio && !self.gif,
                self.tracks.system_audio && !self.gif,
                0,
            ),
            (
                "record-output-cursor",
                "鼠标",
                "Cursor",
                available.cursor,
                self.tracks.cursor,
                1,
            ),
            (
                "record-output-clicks",
                "点击",
                "Clicks",
                available.clicks,
                self.tracks.clicks,
                2,
            ),
        ] {
            let state = if !present {
                if which == 0 && self.gif {
                    l.text("GIF 无声", "GIF is silent")
                } else {
                    l.text("未独立采集", "Not captured separately")
                }
            } else if selected {
                l.text("保留", "Keep")
            } else {
                l.text("移除", "Remove")
            };
            row = row.child(self.button(
                id,
                format!("{} · {state}", l.text(zh, en)),
                idle && present,
                cx,
                move |v, _, cx| {
                    v.pause_playback(cx);
                    match which {
                        0 => v.tracks.system_audio = !v.tracks.system_audio,
                        1 => v.tracks.cursor = !v.tracks.cursor,
                        _ => v.tracks.clicks = !v.tracks.clicks,
                    }
                    v.frame_requested = None;
                    v.frame_generation += 1;
                    v.prepared_preview = None;
                    v.save_selection(cx);
                    cx.notify();
                },
            ));
        }
        row.into_any_element()
    }
    fn preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = Palette::new(self.night);
        let idle = !self.exporting() && !self.picker_pending && !self.exiting;
        let mut toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(self.button(
                "record-play",
                if self.playing {
                    l.text("暂停", "Pause")
                } else {
                    l.text("播放", "Play")
                },
                idle,
                cx,
                |v, _, cx| {
                    v.toggle_playback(cx);
                },
            ))
            .child(self.button(
                "record-set-in",
                l.text("设为入点", "Set in"),
                idle,
                cx,
                |v, _, cx| {
                    v.pause_playback(cx);
                    if let Some(r) = &mut v.range {
                        r.start = v
                            .position
                            .min(r.end.saturating_sub(Duration::from_millis(1)));
                    }
                    v.save_selection(cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-set-out",
                l.text("设为出点", "Set out"),
                idle,
                cx,
                |v, _, cx| {
                    v.pause_playback(cx);
                    if let Some(r) = &mut v.range {
                        r.end = v.position.max(r.start + Duration::from_millis(1));
                    }
                    v.save_selection(cx);
                    cx.notify();
                },
            ))
            .child(self.button(
                "record-full-range",
                l.text("保留全段", "Keep full recording"),
                idle,
                cx,
                |v, _, cx| {
                    v.pause_playback(cx);
                    v.range = v.source.as_ref().map(RecordedSource::full_range);
                    v.save_selection(cx);
                    cx.notify();
                },
            ));
        toolbar = toolbar
            .child(div().flex_1())
            .child(self.format_button(false, idle, cx))
            .child(self.format_button(true, idle, cx));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .h(px(24.))
                    .window_control_area(WindowControlArea::Drag)
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l.text("录制预览", "Recording preview")),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(120.))
                    .overflow_hidden()
                    .rounded(px(8.))
                    .bg(p.neutral.opacity(0.08))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(self.frame.clone(), |s, frame| {
                        s.child(img(frame).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(self.frame.is_none(), |s| {
                        s.child(
                            div()
                                .text_color(p.neutral)
                                .child(l.text("正在读取预览…", "Loading preview…")),
                        )
                    }),
            )
            .child(self.timeline(cx))
            .child(self.preview_tracks(idle, cx))
            .child(toolbar)
            .when(self.gif, |s| {
                s.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(p.neutral)
                        .text_size(px(12.))
                        .child(l.text("GIF 无声音", "GIF has no audio"))
                        .child(self.button(
                            "record-gif-width",
                            format!("{} px", self.gif_width),
                            idle,
                            cx,
                            |v, _, cx| {
                                v.gif_width = match v.gif_width {
                                    640 => 960,
                                    960 => 1280,
                                    _ => 640,
                                };
                                v.save_selection(cx);
                                cx.notify();
                            },
                        ))
                        .child(self.button(
                            "record-gif-fps",
                            format!("{} fps", self.gif_fps),
                            idle,
                            cx,
                            |v, _, cx| {
                                v.gif_fps = match v.gif_fps {
                                    8 => 12,
                                    12 => 20,
                                    _ => 8,
                                };
                                v.save_selection(cx);
                                cx.notify();
                            },
                        )),
                )
            })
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
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child(self.output.display().to_string()),
                    )
                    .child(self.button(
                        "record-save-as",
                        l.text("另存为…", "Save as…"),
                        idle,
                        cx,
                        |v, _, cx| v.save_as(cx),
                    ))
                    .when(!self.exporting(), |s| {
                        s.child(self.button(
                            "record-export",
                            l.text("保存选段", "Save selection"),
                            idle,
                            cx,
                            |v, _, cx| v.export_to(v.output.join(v.suggested_name()), cx),
                        ))
                    })
                    .when(self.exporting(), |s| {
                        s.child(self.button(
                            "record-cancel-export",
                            l.text("取消导出", "Cancel export"),
                            true,
                            cx,
                            |v, _, cx| v.cancel_export(cx),
                        ))
                    }),
            )
            .when_some(self.export_notice.clone(), |s, text| {
                s.child(div().text_size(px(12.)).text_color(p.neutral).child(text))
            })
            .when(self.export_start != ExportStart::Idle, |s| {
                s.child(div().text_size(px(12.)).text_color(p.neutral).child(
                    if self.export_start == ExportStart::Cancelled {
                        l.text("正在取消导出…", "Cancelling export…")
                    } else {
                        l.text("正在准备导出…", "Preparing export…")
                    },
                ))
            })
            .when(self.selection_failed, |s| {
                s.child(self.button(
                    "record-retry-selection",
                    l.text("重试保存选段", "Retry saving selection"),
                    true,
                    cx,
                    |v, _, cx| {
                        v.selection_failed = false;
                        v.notice = None;
                        v.persist_next_selection(cx);
                        cx.notify();
                    },
                ))
            })
            .when_some(
                self.export.as_ref().map(|job| job.snapshot().elapsed),
                |s, elapsed| {
                    s.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child(format!(
                                "{} {} · {}",
                                l.text("正在导出", "Exporting"),
                                if self.gif { "GIF" } else { "MP4" },
                                time_label(elapsed)
                            )),
                    )
                },
            )
            .into_any_element()
    }
    fn format_button(&self, gif: bool, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.night);
        let m = tokens::NeutralMaterial::new(self.night);
        let selected = self.gif == gif;
        let label = if gif { "GIF" } else { "MP4" };
        gpui_base::Button::new(if gif {
            "record-format-gif"
        } else {
            "record-format-mp4"
        })
        .accessibility_label(format!(
            "{} {label}",
            self.language.text("输出格式", "Output format")
        ))
        .disabled(!enabled)
        .opacity(if enabled { 1. } else { 0.45 })
        .h(px(32.))
        .px(px(10.))
        .rounded(px(tokens::CONTROL_RADIUS))
        .border_1()
        .border_color(if selected {
            p.blue.opacity(0.55)
        } else {
            m.control_edge()
        })
        .bg(if selected {
            m.selected_segment()
        } else {
            m.control_fill()
        })
        .text_color(p.primary_text())
        .text_size(px(13.))
        .child(label)
        .when(enabled, |s| {
            s.cursor_pointer()
                .hover(move |s| s.bg(m.control_hover()))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.pause_playback(cx);
                    v.gif = gif;
                    v.save_selection(cx);
                    cx.notify();
                }))
        })
        .into_any_element()
    }
}
impl Render for RecordingWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.night);
        let material = tokens::NeutralMaterial::new(self.night);
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(16.))
            .gap(px(10.))
            .font(tokens::desktop_ui_font())
            .text_size(px(13.))
            .text_color(p.primary_text())
            .bg(material.settings_film())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, event: &KeyDownEvent, window, cx| {
                if event.prefer_character_input {
                    return;
                }
                if event.keystroke.key == "escape" {
                    if v.active() {
                        v.stop(cx);
                    } else {
                        v.pause_playback(cx);
                        v.dragging = None;
                        cx.notify();
                    }
                } else if event.keystroke.key == "space"
                    && v.page == Page::Preview
                    && !v.exporting()
                    && !v.picker_pending
                    && !v.exiting
                {
                    v.toggle_playback(cx);
                } else if event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            }))
            .child(match self.page {
                Page::Configure | Page::Preparing => self.configuration(cx),
                Page::Recording | Page::Settling => self.controls(cx),
                Page::Preview => self.preview(cx),
            })
            .when_some(self.notice.clone(), |s, text| {
                s.child(
                    div()
                        .rounded(px(6.))
                        .p(px(8.))
                        .text_size(px(12.))
                        .text_color(p.red)
                        .bg(p.red.opacity(0.08))
                        .child(text),
                )
            })
    }
}
fn time_label(time: Duration) -> String {
    let millis = time.as_millis();
    format!(
        "{:02}:{:02}.{:03}",
        millis / 60000,
        millis / 1000 % 60,
        millis % 1000
    )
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
        unsafe { SetWindowDisplayAffinity(native_handle(window)?, WDA_EXCLUDEFROMCAPTURE) }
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
