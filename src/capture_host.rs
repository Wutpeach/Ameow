use crate::{
    Prototype,
    capture_editor::{EditorOwner, recording},
    global_shortcut::Controller,
    recording_window::{self, RecordingEvent, RecordingWindow},
};
use ameow_next::notes::lifecycle::{ExitKind, ExitRequest, ExitStatus};
use ameow_next::{screen_capture, screen_tools::Preferences, shortcut::ShortcutPreference};
use gpui::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[cfg(all(
    feature = "screen-tools-fixture",
    feature = "notes-fixture",
    debug_assertions
))]
pub(crate) mod exit_fixture;
#[cfg(all(
    test,
    feature = "screen-tools-fixture",
    feature = "notes-fixture",
    debug_assertions
))]
mod tests;

const CAPTURE_HIDE_SETTLE: Duration = Duration::from_millis(32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToolShortcut {
    Screenshot,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutCapture {
    None,
    ScreenTools,
    OtherSettings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Open,
    Waiting(ExitOwner),
    Ready(ExitOwner),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExitOwner {
    Local,
    Permit { id: u64, kind: ExitKind },
}

impl ExitOwner {
    fn request(request: ExitRequest) -> Self {
        Self::Permit {
            id: request.id,
            kind: request.kind,
        }
    }
    fn matches(self, request: Option<ExitRequest>) -> bool {
        match self {
            Self::Local => true,
            Self::Permit { id, kind } => request
                .is_some_and(|r| r.id == id && r.kind == kind && r.status != ExitStatus::Denied),
        }
    }
}

struct Recorder {
    window: WindowHandle<RecordingWindow>,
    view: Entity<RecordingWindow>,
    _events: Subscription,
    window_missing: bool,
}

struct RegionSelection {
    serial: u64,
    window: WindowHandle<RecordingWindow>,
}

struct CaptureVisibility {
    serial: u64,
    restore_main: bool,
    finished: bool,
}

#[derive(Clone, Copy)]
struct CaptureTrace {
    started: Instant,
    enabled: bool,
}

impl CaptureTrace {
    fn start() -> Self {
        Self {
            started: Instant::now(),
            enabled: std::env::var_os("AMEOW_CAPTURE_TRACE").is_some(),
        }
    }
    fn stage(self, serial: u64, stage: &str) {
        if self.enabled {
            eprintln!(
                "{}",
                serde_json::json!({"capture_serial": serial, "stage": stage, "elapsed_ms": self.started.elapsed().as_secs_f64() * 1000.})
            );
        }
    }
}

pub struct ScreenTools {
    root: PathBuf,
    pub preferences: Option<Preferences>,
    pub notice: Option<String>,
    screenshot: Controller,
    stop: Controller,
    listeners: Vec<Task<()>>,
    capture: Option<Task<()>>,
    capture_serial: u64,
    capture_visibility: Option<CaptureVisibility>,
    #[cfg(windows)]
    capture_finished_at: Option<Instant>,
    candidate_query: Option<Task<()>>,
    region_selection: Option<RegionSelection>,
    editor: Option<EditorOwner>,
    pins_restored: bool,
    recorder: Option<Recorder>,
    recorder_opening: Option<u64>,
    recorder_serial: u64,
    settlement: Option<Task<()>>,
    exit: Exit,
    shortcut_capture: ShortcutCapture,
    recording_active: bool,
    recording_pending: bool,
    recording_serial: u64,
    recording_waiting: bool,
    recording_restore_main: bool,
    registrations_valid: bool,
    #[cfg(all(
        feature = "screen-tools-fixture",
        feature = "notes-fixture",
        debug_assertions
    ))]
    fixture_quiet: bool,
    #[cfg(all(
        feature = "screen-tools-fixture",
        feature = "notes-fixture",
        debug_assertions
    ))]
    fixture_capture_error: bool,
}

impl ScreenTools {
    pub fn load(root: PathBuf) -> Self {
        let (preferences, notice) = match Preferences::load(&root) {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(error)),
        };
        let mut screenshot = Controller::default();
        let mut stop = Controller::default();
        screenshot.suspend();
        stop.suspend();
        Self {
            root,
            registrations_valid: preferences.is_some(),
            #[cfg(all(
                feature = "screen-tools-fixture",
                feature = "notes-fixture",
                debug_assertions
            ))]
            fixture_quiet: false,
            #[cfg(all(
                feature = "screen-tools-fixture",
                feature = "notes-fixture",
                debug_assertions
            ))]
            fixture_capture_error: false,
            preferences,
            notice,
            screenshot,
            stop,
            listeners: Vec::new(),
            capture: None,
            capture_serial: 0,
            capture_visibility: None,
            #[cfg(windows)]
            capture_finished_at: None,
            candidate_query: None,
            region_selection: None,
            editor: None,
            pins_restored: false,
            recorder: None,
            recorder_opening: None,
            recorder_serial: 0,
            settlement: None,
            exit: Exit::Open,
            shortcut_capture: ShortcutCapture::None,
            recording_active: false,
            recording_pending: false,
            recording_serial: 0,
            recording_waiting: false,
            recording_restore_main: false,
        }
    }
    pub fn conflicts_with(&self, preference: &ShortcutPreference) -> bool {
        self.preferences.as_ref().is_some_and(|p| {
            p.screenshot_shortcut.conflicts_with(preference)
                || p.stop_shortcut.conflicts_with(preference)
        })
    }
    pub fn shortcut_editing(&self) -> bool {
        self.shortcut_capture == ShortcutCapture::ScreenTools
    }
    pub fn suspend_shortcuts(&mut self) {
        self.shortcut_capture = ShortcutCapture::OtherSettings;
        self.pause_shortcuts();
    }
    fn pause_shortcuts(&mut self) {
        self.screenshot.suspend();
        self.stop.suspend();
    }
    pub fn resume_shortcuts(&mut self) {
        if self.shortcut_capture == ShortcutCapture::OtherSettings {
            self.shortcut_capture = ShortcutCapture::None;
        }
        self.restore_shortcuts();
    }
    fn restore_shortcuts(&mut self) {
        if self.exit != Exit::Open
            || self.shortcut_capture != ShortcutCapture::None
            || !self.registrations_valid
        {
            return;
        }
        if self
            .preferences
            .as_ref()
            .is_some_and(|p| p.capture_enabled())
        {
            self.screenshot.resume();
        }
        if self.recording_active {
            self.stop.resume();
        }
    }
    fn sync_shortcuts(&mut self) {
        if let Some(p) = &self.preferences {
            self.screenshot.observe(&p.screenshot_shortcut);
            self.stop.observe(&p.stop_shortcut);
        }
        self.pause_shortcuts();
        self.restore_shortcuts();
    }
    fn ensure_editor(
        &mut self,
        output: PathBuf,
        language: crate::ui_text::Language,
        night: bool,
        reduced: bool,
        restore: bool,
        main: WeakEntity<Prototype>,
        cx: &mut App,
    ) -> Result<&mut EditorOwner, String> {
        let main_for_options = main.clone();
        if self.editor.is_none() {
            let mut editor = EditorOwner::new(self.root.join("screenshots"))?;
            editor.set_recording_setup_handler(
                move |cx| {
                    main.update(cx, |m, cx| m.recording_setup(cx))
                        .map_err(|error| error.to_string())?
                },
                cx,
            );
            self.editor = Some(editor);
        }
        self.sync_editor_options(main_for_options.clone(), cx);
        if restore && (!self.pins_restored || self.editor.as_ref().is_some_and(|e| e.restore_interrupted())) {
            let restored = self
                .editor
                .as_mut()
                .unwrap()
                .restore(output, language, night, reduced, cx);
            let main = main_for_options;
            cx.spawn(async move |cx| {
                if let Err(error) = restored.await {
                    let _ = main.update(cx, |m, cx| m.screen_notice(error, cx));
                }
            })
            .detach();
            self.pins_restored = true;
        }
        Ok(self.editor.as_mut().unwrap())
    }

    fn sync_editor_options(&mut self, main: WeakEntity<Prototype>, cx: &mut App) {
        if let (Some(editor), Some(preferences)) = (&mut self.editor, &self.preferences) {
            editor.sync_recording_preferences(preferences.recording, cx);
            editor.set_selection_options(
                preferences.selection_options(),
                move |options, cx| {
                    main.update(cx, |m, cx| {
                        let mut next = m
                            .screens
                            .as_ref()
                            .and_then(|s| s.preferences.clone())
                            .ok_or("E_SCREEN_SETTINGS_READ: preferences unavailable")?;
                        next.set_selection_options(options);
                        m.save_screen_preferences(next, cx)
                    })
                    .map_err(|error| error.to_string())?
                },
                cx,
            );
        }
    }

    fn cancel_snapshot(&mut self) {
        if self.capture.is_some() {
            self.capture_serial = self.capture_serial.wrapping_add(1);
        }
    }

    fn hide_recorder(&self, cx: &mut App) -> Result<(), String> {
        if let Some(recorder) = &self.recorder {
            if recorder.window.entity(cx).is_err() && !recorder.view.read(cx).busy() {
                return Ok(());
            }
            recorder
                .window
                .update(cx, |view, window, cx| {
                    view.set_region_selection_visible(false, window, cx)
                })
                .map_err(|error| error.to_string())??;
        }
        Ok(())
    }

    fn cleanup_notice(&self, error: String) -> String {
        if self
            .preferences
            .as_ref()
            .is_none_or(Preferences::capture_enabled)
        {
            return error;
        }
        match &self.notice {
            Some(previous) if previous.lines().any(|line| line == error) => previous.clone(),
            Some(previous) => format!("{previous}\n{error}"),
            None => error,
        }
    }

    fn restore_region_window(&mut self, cx: &mut App) -> Result<(), String> {
        let Some(selection) = &self.region_selection else {
            return Ok(());
        };
        let restored = selection.window.update(cx, |view, window, cx| {
            #[cfg(all(
                test,
                feature = "screen-tools-fixture",
                feature = "notes-fixture",
                debug_assertions
            ))]
            if let Some(result) = cx.try_global::<tests::Restore>() {
                return result.0.clone();
            }
            view.set_region_selection_visible(true, window, cx)
        });
        let restored = match restored {
            Ok(restored) => restored,
            Err(error) => {
                self.region_selection = None;
                if let Some(recorder) = &mut self.recorder {
                    recorder.window_missing = true;
                }
                return Err(format!("E_SCREEN_REGION_RESTORE: {error}"));
            }
        };
        restored?;
        self.region_selection = None;
        Ok(())
    }
}

impl Prototype {
    fn finish_screen_capture(&mut self, serial: u64, cx: &mut Context<Self>) {
        let Some(s) = &mut self.screens else {
            return;
        };
        if !s
            .capture_visibility
            .as_ref()
            .is_some_and(|state| state.serial == serial)
        {
            return;
        }
        s.capture_visibility.as_mut().unwrap().finished = true;
        #[cfg(windows)]
        {
            s.capture_finished_at = Some(Instant::now());
        }
        if s.capture_serial == serial {
            s.capture_serial = s.capture_serial.wrapping_add(1);
        }
        s.candidate_query = None;
        if s.exit != Exit::Open {
            return;
        }
        let state = s.capture_visibility.take().unwrap();
        if s.recording_pending {
            s.recording_restore_main |= state.restore_main;
            cx.notify();
            return;
        }
        if state.restore_main {
            if let Some(native) = &self.native {
                crate::tray::Tray::restore_quiet(native.hwnd);
            }
            if let Some(ui) = &mut self.downloads {
                ui.hidden = false;
            }
        }
        cx.notify();
    }

    pub(super) fn start_screen_tools(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.shortcut_allowed || self.screens.is_some() {
            return Ok(());
        }
        let args = std::env::args().collect::<Vec<_>>();
        let root = ameow_next::screen_tools::data_root(&args)?;
        let mut tools = ScreenTools::load(root);
        if let Some(p) = &tools.preferences {
            if let Err(error) = self
                .screen_other_shortcuts()
                .and_then(|other| p.validate(&other))
            {
                tools.notice = Some(error);
                tools.registrations_valid = false;
            }
        }
        tools.sync_shortcuts();
        for (kind, signal) in [
            (ToolShortcut::Screenshot, tools.screenshot.signal.clone()),
            (ToolShortcut::Stop, tools.stop.signal.clone()),
        ] {
            tools.listeners.push(cx.spawn(async move |this, cx| {
                loop {
                    let id = signal.next().await;
                    if this
                        .update(cx, |m, cx| {
                            let accepted = m.screens.as_ref().is_some_and(|s| match kind {
                                ToolShortcut::Screenshot => s.screenshot.accepts(id),
                                ToolShortcut::Stop => s.stop.accepts(id),
                            });
                            if accepted {
                                match kind {
                                    ToolShortcut::Screenshot => {
                                        m.capture_screen(false, "shortcut", cx)
                                    }
                                    ToolShortcut::Stop => m.stop_screen_recording(cx),
                                }
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        self.screens = Some(tools);
        if self
            .screens
            .as_ref()
            .is_some_and(|s| s.preferences.as_ref().is_some_and(|p| p.capture_enabled()))
        {
            let result = self.screen_output().and_then(|output| {
                self.screens
                    .as_mut()
                    .unwrap()
                    .ensure_editor(
                        output,
                        self.language,
                        self.night,
                        self.model.reduced,
                        true,
                        cx.weak_entity(),
                        cx,
                    )
                    .map(|_| ())
            });
            if let Err(error) = result {
                self.screen_notice(error, cx);
            }
        }
        Ok(())
    }

    fn screen_other_shortcuts(&self) -> Result<Vec<ShortcutPreference>, String> {
        if let Some(settings) = self.downloads.as_ref().and_then(|d| d.settings()) {
            return Ok(vec![settings.shortcut, settings.notes_shortcut]);
        }
        let store = self
            .notes_store
            .as_ref()
            .ok_or("E_SCREEN_SHORTCUTS_READ: settings unavailable")?;
        let (summon, notes) = crate::notes_window::saved_shortcuts(store)?;
        Ok(vec![summon, notes])
    }

    fn screen_output(&self) -> Result<PathBuf, String> {
        if let Some(settings) = self.downloads.as_ref().and_then(|d| d.settings()) {
            return Ok(settings.output_dir);
        }
        let root = &self
            .screens
            .as_ref()
            .ok_or("E_SCREEN_HOST: unavailable")?
            .root;
        ameow_next::screen_tools::saved_output_directory(
            root,
            &std::env::args().collect::<Vec<_>>(),
        )?
        .map_or_else(crate::tray::downloads_directory, Ok)
    }

    fn screen_notice(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.screens {
            s.notice = Some(error);
        }
        #[cfg(all(
            feature = "screen-tools-fixture",
            feature = "notes-fixture",
            debug_assertions
        ))]
        if self.screens.as_ref().is_some_and(|s| s.fixture_quiet) {
            cx.notify();
            return;
        }
        self.open_screen_preferences(cx);
        cx.notify();
    }

    pub(super) fn open_screen_preferences(&mut self, cx: &mut Context<Self>) {
        self.open_capture_settings(cx);
    }

    fn refresh_notes_capture_visibility(&mut self, cx: &mut Context<Self>) {
        let active = self.screens.as_ref().is_some_and(|s| {
            s.capture.is_some()
                || s.recorder
                    .as_ref()
                    .is_some_and(|r| r.view.read(cx).capturing())
        });
        self.set_notes_capture_hidden(active, cx);
    }

    fn finish_screen_snapshot(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.screens {
            s.capture = None;
        }
        self.refresh_notes_capture_visibility(cx);
    }

    pub(super) fn start_screenshot(&mut self, cx: &mut Context<Self>) {
        self.capture_screen(false, "full-corner", cx);
    }

    fn hide_capture_host(&mut self, cx: &mut Context<Self>) -> bool {
        let restore = self.native.as_ref().map_or_else(
            || self.downloads.as_ref().is_some_and(|ui| !ui.hidden),
            |native| crate::tray::Tray::visible(native.hwnd),
        );
        self.hide_downloads(cx);
        #[cfg(all(
            feature = "screen-tools-fixture",
            feature = "notes-fixture",
            debug_assertions
        ))]
        if self.screens.as_ref().is_some_and(|s| s.fixture_quiet)
            && self.native.is_none()
            && let Some(ui) = &mut self.downloads
        {
            ui.hidden = true;
        }
        restore
    }

    fn capture_screen(&mut self, region_only: bool, source: &'static str, cx: &mut Context<Self>) {
        let trace = CaptureTrace::start();
        if trace.enabled {
            eprintln!("capture_trace phase=trigger source={source}");
        }
        let Some(s) = &self.screens else {
            return;
        };
        if s.exit != Exit::Open
            || s.capture.is_some()
            || s.region_selection.is_some()
            || s.recording_pending
        {
            return;
        }
        if s.recorder
            .as_ref()
            .is_some_and(|r| r.view.read(cx).capturing())
        {
            if let Some(recorder) = &s.recorder {
                let _ = recorder
                    .window
                    .update(cx, |_, window, _| window.activate_window());
            }
            self.screen_notice(
                self.language
                    .text("请先停止当前录制", "Stop the current recording first")
                    .into(),
                cx,
            );
            return;
        }
        if !s.preferences.as_ref().is_some_and(|p| p.capture_enabled()) {
            self.open_screen_preferences(cx);
            return;
        }
        if source == "recording" {
            if let Some(r) = &s.recorder
                && r.view.read(cx).busy()
            {
                let _ = r.window.update(cx, |_, window, _| window.activate_window());
                self.screen_notice(
                    self.language
                        .text("请先完成录屏回放或导出", "Finish playback or export first")
                        .into(),
                    cx,
                );
                return;
            }
            if let Err(error) = s.hide_recorder(cx) {
                self.screen_notice(error, cx);
                return;
            }
        }
        if !region_only {
            let reactivated = self
                .screens
                .as_mut()
                .and_then(|s| s.editor.as_mut())
                .map(|editor| editor.reactivate_screenshot(cx))
                .unwrap_or(Ok(false));
            match reactivated {
                Ok(true) => {
                    if source == "recording" {
                        let result = self.recording_setup(cx).and_then(|session| {
                            self.screens
                                .as_mut()
                                .and_then(|s| s.editor.as_mut())
                                .ok_or_else(|| {
                                    "E_SCREEN_RECORDING: selection unavailable".to_owned()
                                })?
                                .enter_recording(session, cx)
                        });
                        if let Err(error) = result {
                            self.screen_notice(error, cx);
                        }
                    }
                    if let Some(s) = &self.screens {
                        if let Err(error) = s.hide_recorder(cx) {
                            self.screen_notice(error, cx);
                        }
                    }
                    return;
                }
                Err(error) => {
                    self.screen_notice(error, cx);
                    return;
                }
                Ok(false) => {}
            }
        }
        let output = match self.screen_output() {
            Ok(output) => output,
            Err(error) => {
                self.screen_notice(error, cx);
                return;
            }
        };
        let defer_host_hide = cfg!(windows) && !region_only;
        let s = self.screens.as_mut().unwrap();
        #[cfg(windows)]
        // GPUI queues the native hide of retired overlay windows.
        let overlay_may_be_closing = s.capture_visibility.is_some()
            || s.capture_finished_at
                .is_some_and(|closed| closed.elapsed() < CAPTURE_HIDE_SETTLE);
        s.capture_serial = s.capture_serial.wrapping_add(1);
        s.candidate_query = None;
        let serial = s.capture_serial;
        if region_only {
            let Some(recorder) = &s.recorder else {
                return;
            };
            let window = recorder.window;
            s.region_selection = Some(RegionSelection { serial, window });
            let hidden = window
                .update(cx, |view, window, cx| {
                    view.set_region_selection_visible(false, window, cx)
                })
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            if let Err(error) = hidden {
                let restored = s.restore_region_window(cx);
                self.screen_notice(
                    format!(
                        "E_SCREEN_REGION_HIDE: {error}{}",
                        restored.err().map(|e| format!("; {e}")).unwrap_or_default()
                    ),
                    cx,
                );
                return;
            }
        }
        let restore_main = if defer_host_hide {
            trace.stage(serial, "host_preserved");
            false
        } else {
            let restore_main = self.hide_capture_host(cx);
            trace.stage(serial, "host_hidden");
            restore_main
        };
        self.screens.as_mut().unwrap().capture_visibility = Some(CaptureVisibility {
            serial,
            restore_main,
            finished: false,
        });
        let notes_hide_requested = self.set_notes_capture_hidden(true, cx);
        #[cfg(windows)]
        let settle = region_only || restore_main || notes_hide_requested || overlay_may_be_closing;
        #[cfg(not(windows))]
        let settle = {
            let _ = notes_hide_requested;
            true
        };
        #[cfg(all(
            feature = "screen-tools-fixture",
            feature = "notes-fixture",
            debug_assertions
        ))]
        let fixture_quiet = self.screens.as_ref().is_some_and(|s| s.fixture_quiet);
        #[cfg(all(
            feature = "screen-tools-fixture",
            feature = "notes-fixture",
            debug_assertions
        ))]
        let fixture_host_visible = self.downloads.as_ref().is_some_and(|ui| !ui.hidden);
        #[cfg(all(
            feature = "screen-tools-fixture",
            feature = "notes-fixture",
            debug_assertions
        ))]
        let fixture_capture_error = self
            .screens
            .as_ref()
            .is_some_and(|s| s.fixture_capture_error);
        self.screens.as_mut().unwrap().capture = Some(cx.spawn(async move |this, cx| {
            if settle {
                cx.background_executor().timer(CAPTURE_HIDE_SETTLE).await;
            }
            trace.stage(serial, "hide_settled");
            let current = this
                .update(cx, |m, _| {
                    m.screens
                        .as_ref()
                        .is_some_and(|s| s.capture_serial == serial)
                })
                .unwrap_or(false);
            let snapshot = if current {
                cx.background_executor()
                    .spawn(async move {
                        #[cfg(all(
                            feature = "screen-tools-fixture",
                            feature = "notes-fixture",
                            debug_assertions
                        ))]
                        if fixture_quiet {
                            if fixture_capture_error {
                                return Err(
                                    "E_SCREEN_CAPTURE_FIXTURE: controlled capture failure".into()
                                );
                            }
                            if std::env::args().any(|arg| arg == "--capture-reentry-proof") {
                                #[cfg(windows)]
                                if std::env::args().any(|arg| arg == "--capture-toolbar-proof") {
                                    unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.map_err(
                                        |error| format!("E_SCREEN_CAPTURE_COMPOSITOR: {error}"),
                                    )?;
                                    trace.stage(serial, "compositor_settled");
                                }
                                let displays = screen_capture::displays()?;
                                let x = displays.iter().map(|d| d.physical.x).min().unwrap();
                                let y = displays.iter().map(|d| d.physical.y).min().unwrap();
                                let right = displays
                                    .iter()
                                    .map(|d| d.physical.x + d.physical.width as i32)
                                    .max()
                                    .unwrap();
                                let bottom = displays
                                    .iter()
                                    .map(|d| d.physical.y + d.physical.height as i32)
                                    .max()
                                    .unwrap();
                                let (width, height) = ((right - x) as u32, (bottom - y) as u32);
                                let mut rgba = [29, 79, 131, 255].repeat((width * height) as usize);
                                if fixture_host_visible {
                                    rgba[..4].copy_from_slice(&[231, 84, 70, 255]);
                                }
                                trace.stage(serial, "pixels_ready");
                                return Ok((
                                    screen_capture::DesktopSnapshot {
                                        bounds: screen_capture::PixelRect {
                                            x,
                                            y,
                                            width,
                                            height,
                                        },
                                        image: screen_capture::PixelImage::new(
                                            width, height, rgba,
                                        )?,
                                    },
                                    None,
                                ));
                            }
                            return Ok((
                                screen_capture::DesktopSnapshot {
                                    bounds: screen_capture::PixelRect {
                                        x: 0,
                                        y: 0,
                                        width: 64,
                                        height: 64,
                                    },
                                    image: screen_capture::PixelImage::new(
                                        64,
                                        64,
                                        vec![255; 64 * 64 * 4],
                                    )?,
                                },
                                None,
                            ));
                        }
                        #[cfg(target_os = "windows")]
                        unsafe {
                            windows::Win32::Graphics::Dwm::DwmFlush()
                                .map_err(|error| format!("E_SCREEN_CAPTURE_COMPOSITOR: {error}"))?;
                        }
                        trace.stage(serial, "compositor_settled");
                        let candidates = screen_capture::prepare_candidates();
                        trace.stage(serial, "window_candidates_ready");
                        let snapshot = screen_capture::capture_desktop()?;
                        trace.stage(serial, "pixels_ready");
                        Ok((snapshot, Some(candidates)))
                    })
                    .await
            } else {
                Err("E_SCREEN_CAPTURE_CANCELLED".into())
            };
            let prepared = this
                .update(cx, |m, cx| {
                    let main = cx.weak_entity();
                    let Some(s) = &mut m.screens else {
                        return None;
                    };
                    let current = s.capture_serial == serial;
                    if !current {
                        m.finish_screen_snapshot(cx);
                        m.finish_screen_capture(serial, cx);
                        return None;
                    }
                    let recording_session = if source == "recording" {
                        Some(m.recording_setup(cx))
                    } else {
                        None
                    };
                    let s = m.screens.as_mut().unwrap();
                    if s.exit != Exit::Open {
                        if s.region_selection
                            .as_ref()
                            .is_some_and(|selection| selection.serial == serial)
                        {
                            if let Err(error) = s.restore_region_window(cx) {
                                s.notice = Some(error);
                                cx.notify();
                            }
                        }
                        m.finish_screen_snapshot(cx);
                        return None;
                    }
                    let mut pending = None;
                    let mut opened_recording_session = None;
                    let result = snapshot.and_then(|(snapshot, candidates)| {
                        opened_recording_session = recording_session.transpose()?;
                        let candidates = match candidates {
                            Some(Ok(preparation)) => {
                                let initial = preparation.initial.clone();
                                pending = Some(preparation);
                                initial
                            }
                            Some(Err(error)) => screen_capture::CandidateSnapshot {
                                candidates: vec![],
                                warnings: vec![error],
                            },
                            None => {
                                #[cfg(all(
                                    windows,
                                    feature = "screen-tools-fixture",
                                    feature = "notes-fixture",
                                    debug_assertions
                                ))]
                                if fixture_quiet
                                    && std::env::args().any(|arg| arg == "--capture-toolbar-proof")
                                {
                                    exit_fixture::toolbar_candidates(&snapshot)
                                } else {
                                    screen_capture::CandidateSnapshot::default()
                                }
                                #[cfg(not(all(
                                    windows,
                                    feature = "screen-tools-fixture",
                                    feature = "notes-fixture",
                                    debug_assertions
                                )))]
                                screen_capture::CandidateSnapshot::default()
                            }
                        };
                        let editor = s.ensure_editor(
                            output.clone(),
                            m.language,
                            m.night,
                            m.model.reduced,
                            !region_only,
                            main.clone(),
                            cx,
                        )?;
                        let close_main = main.clone();
                        editor.set_entry_trace(trace.started);
                        editor.set_close_handler(
                            move |cx| {
                                let main = close_main.clone();
                                cx.defer(move |cx| {
                                    let _ = main
                                        .update(cx, |m, cx| m.finish_screen_capture(serial, cx));
                                });
                            },
                            cx,
                        );
                        if region_only {
                            Ok(editor.select_region_prepared(
                                snapshot,
                                candidates,
                                m.language,
                                m.night,
                                Box::new(move |region, cx| {
                                    cx.defer(move |cx| {
                                        let _ = main.update(cx, |m, cx| {
                                            m.finish_screen_region(serial, region, cx)
                                        });
                                    });
                                }),
                                cx,
                            ))
                        } else {
                            Ok(editor.open_prepared(
                                snapshot,
                                candidates,
                                output,
                                m.language,
                                m.night,
                                m.model.reduced,
                                cx,
                            ))
                        }
                    });
                    Some((result, pending, opened_recording_session))
                })
                .ok()
                .flatten();
            let Some((opening, pending, recording_session)) = prepared else {
                return;
            };
            let result = match opening {
                Ok(opening) => opening.await,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |m, cx| {
                if m.screens.is_none() { return; }
                m.finish_screen_snapshot(cx);
                let s = m.screens.as_mut().unwrap();
                if s.capture_serial != serial || s.exit != Exit::Open {
                    m.finish_screen_capture(serial, cx);
                    return;
                }
                let result = result.and_then(|()| {
                    if let Some(session) = recording_session {
                        s.editor
                            .as_mut()
                            .ok_or("E_SCREEN_CAPTURE_CANCELLED")?
                            .enter_recording(session, cx)?;
                    }
                    Ok(())
                });
                trace.stage(serial, "overlay_opened");
                if result.is_ok()
                    && let Some(mut preparation) = pending
                {
                    s.candidate_query = Some(cx.spawn(async move |this, cx| {
                        loop {
                            let (next, candidates) = cx
                                .background_executor()
                                .spawn(async move {
                                    let candidates = preparation.next_update();
                                    (preparation, candidates)
                                })
                                .await;
                            preparation = next;
                            let done = candidates.is_none();
                            let current = this
                                .update(cx, |m, cx| {
                                    let Some(s) = &mut m.screens else {
                                        return false;
                                    };
                                    if s.capture_serial != serial || s.exit != Exit::Open {
                                        return false;
                                    }
                                    if let Some(candidates) = candidates {
                                        trace.stage(serial, "element_candidates_updated");
                                        if let Some(editor) = &mut s.editor {
                                            editor.update_candidates(candidates, cx);
                                        }
                                    }
                                    true
                                })
                                .unwrap_or(false);
                            if done || !current {
                                break;
                            }
                        }
                        trace.stage(serial, "element_candidates_settled");
                    }));
                }
                if result.is_ok() && !region_only {
                    if let Err(error) = s.hide_recorder(cx) {
                        s.notice = Some(error);
                    }
                }
                if let Err(error) = result {
                    let restored = if region_only {
                        s.restore_region_window(cx)
                    } else {
                        Ok(())
                    };
                    m.finish_screen_capture(serial, cx);
                    m.screen_notice(
                        format!(
                            "{error}{}",
                            restored.err().map(|e| format!("; {e}")).unwrap_or_default()
                        ),
                        cx,
                    );
                } else if defer_host_hide {
                    let restore_main = m.hide_capture_host(cx);
                    m.screens
                        .as_mut()
                        .unwrap()
                        .capture_visibility
                        .as_mut()
                        .unwrap()
                        .restore_main = restore_main;
                    trace.stage(serial, "host_hidden");
                }
                cx.notify();
            });
        }));
    }

    fn finish_screen_region(
        &mut self,
        serial: u64,
        region: Option<screen_capture::PixelRect>,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = &mut self.screens else {
            return;
        };
        let Some(selection) = &s.region_selection else {
            return;
        };
        if selection.serial != serial {
            return;
        }
        if s.preferences.as_ref().is_some_and(|p| !p.capture_enabled()) {
            self.finish_screen_capture(serial, cx);
            return;
        }
        let mut failure = None;
        if s.exit == Exit::Open {
            if let Some(region) = region {
                if let Err(error) = selection.window.update(cx, |view, _, cx| {
                    view.set_region(
                        ameow_next::screen_recording::CaptureRect {
                            x: region.x,
                            y: region.y,
                            width: region.width,
                            height: region.height,
                        },
                        cx,
                    );
                }) {
                    failure = Some(format!("E_SCREEN_REGION_TARGET: {error}"));
                }
            }
        }
        if let Err(error) = s.restore_region_window(cx) {
            failure = Some(format!(
                "{}{error}",
                failure.map(|e| format!("{e}; ")).unwrap_or_default()
            ));
        }
        if let Some(error) = failure {
            self.screen_notice(error, cx);
        }
        self.finish_screen_capture(serial, cx);
        cx.notify();
    }

    pub(super) fn open_screen_recording(&mut self, cx: &mut Context<Self>) {
        if !self
            .screens
            .as_ref()
            .and_then(|s| s.preferences.as_ref())
            .is_some_and(Preferences::capture_enabled)
        {
            self.open_screen_preferences(cx);
            return;
        }
        self.capture_screen(false, "recording", cx);
    }

    fn recording_setup(&mut self, cx: &mut Context<Self>) -> Result<recording::Session, String> {
        let s = self.screens.as_ref().ok_or("E_SCREEN_HOST: unavailable")?;
        if s.exit != Exit::Open
            || s.recording_pending
            || s.recorder.as_ref().is_some_and(|r| r.view.read(cx).busy())
        {
            return Err("E_SCREEN_RECORDING_BUSY: finish the current recording first".into());
        }
        let preferences = s
            .preferences
            .as_ref()
            .ok_or("E_SCREEN_SETTINGS_READ: preferences unavailable")?
            .recording;
        let targets = ameow_next::screen_recording::preflight_targets()?;
        let setup = recording::Setup::new(preferences, targets);
        let save_main = cx.weak_entity();
        let begin_main = cx.weak_entity();
        let recovery_main = cx.weak_entity();
        let output = s
            .preferences
            .as_ref()
            .and_then(|p| p.recording_output.clone())
            .map_or_else(|| self.screen_output(), Ok)?;
        Ok(recording::Session::new(
            setup,
            s.root.clone(),
            output,
            move |change, cx| {
                save_main
                    .update(cx, |m, cx| {
                        let mut next = m
                            .screens
                            .as_ref()
                            .and_then(|s| s.preferences.clone())
                            .ok_or("E_SCREEN_SETTINGS_READ: preferences unavailable")?;
                        match change {
                            recording::Change::Preferences(preferences) => {
                                next.recording = preferences
                            }
                            recording::Change::Directory(path) => {
                                next.recording_output = Some(path)
                            }
                        }
                        m.save_screen_preferences(next, cx)
                    })
                    .map_err(|error| error.to_string())?
            },
            move |target, bounds, preferences, quick, cx| {
                begin_main
                    .update(cx, |m, cx| {
                        m.schedule_recording_take(target, bounds, preferences, quick, cx)
                    })
                    .map_err(|error| error.to_string())?
            },
            move |recovered, control, cx| {
                let opening = recovery_main.update(cx, |m, cx| m.ensure_recording_window(cx));
                cx.spawn(async move |cx| {
                    let window = opening.map_err(|error| error.to_string())?.await?;
                    if control.is_cancelled() {
                        return Err("E_SCREEN_RECORDING_CANCELLED".into());
                    }
                    window
                        .update(cx, |view, window, cx| {
                            view.show_recovered(recovered, window, cx)
                        })
                        .map_err(|error| error.to_string())?
                })
            },
        ))
    }

    fn ensure_recording_window(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Task<Result<WindowHandle<RecordingWindow>, String>> {
        let prepared = (|| {
            let s = self.screens.as_mut().ok_or("E_SCREEN_HOST: unavailable")?;
            if s.exit != Exit::Open
                || !s.registrations_valid
                || !s
                    .preferences
                    .as_ref()
                    .is_some_and(Preferences::capture_enabled)
            {
                return Err("E_SCREEN_RECORDING: capture is unavailable".into());
            }
            if s.recorder_opening.is_some() {
                return Err("E_SCREEN_RECORDING_BUSY: recording window is opening".into());
            }
            if let Some(recorder) = &s.recorder {
                if recorder.view.read(cx).busy() {
                    return Err(
                        "E_SCREEN_RECORDING_BUSY: finish the current recording first".into(),
                    );
                }
                if recorder.window.update(cx, |_, _, _| ()).is_ok() {
                    return Ok(Task::ready(Ok(recorder.window)));
                }
                if !recorder.view.update(cx, |v, cx| v.prepare_exit(cx)) {
                    s.recorder.as_mut().unwrap().window_missing = true;
                    self.start_screen_settlement(cx);
                    return Err(
                        "E_SCREEN_RECORDING_WINDOW: waiting for recording settlement".into(),
                    );
                }
            }
            s.recorder = None;
            let output = self.screen_output()?;
            let s = self.screens.as_ref().unwrap();
            let stop_label = s
                .preferences
                .as_ref()
                .and_then(|p| p.stop_shortcut.chord.as_ref())
                .map(|c| c.label())
                .unwrap_or_default();
            let opened = recording_window::open(
                s.root.clone(),
                output,
                self.language,
                self.night,
                stop_label,
                cx,
            );
            let s = self.screens.as_mut().unwrap();
            s.recorder_serial = s.recorder_serial.wrapping_add(1);
            let serial = s.recorder_serial;
            s.recorder_opening = Some(serial);
            Ok(cx.spawn(async move |this, cx| {
                let result = opened.await;
                let created = result.as_ref().ok().map(|(window, _)| *window);
                let attached = this.update(cx, |m, cx| {
                    let Some(s) = &mut m.screens else {
                        if let Ok((window, _)) = result {
                            let _ = window.update(cx, |_, w, _| w.remove_window());
                        }
                        return Err("E_SCREEN_RECORDING_CANCELLED".into());
                    };
                    let current = s.recorder_opening == Some(serial);
                    if current {
                        s.recorder_opening = None;
                    }
                    let (window, view) = result?;
                    if !current
                        || s.recorder_serial != serial
                        || s.exit != Exit::Open
                        || !s
                            .preferences
                            .as_ref()
                            .is_some_and(Preferences::capture_enabled)
                    {
                        let _ = window.update(cx, |_, w, _| w.remove_window());
                        return Err("E_SCREEN_RECORDING_CANCELLED".into());
                    }
                    m.attach_screen_recorder(window, view, cx);
                    Ok(window)
                });
                match attached {
                    Ok(result) => result,
                    Err(error) => {
                        if let Some(window) = created {
                            let _ = window.update(cx, |_, w, _| w.remove_window());
                        }
                        Err(error.to_string())
                    }
                }
            }))
        })();
        prepared.unwrap_or_else(|error| Task::ready(Err(error)))
    }

    fn schedule_recording_take(
        &mut self,
        target: ameow_next::screen_recording::RecordingTarget,
        bounds: ameow_next::screen_recording::CaptureRect,
        preferences: ameow_next::screen_recording::RecordingPreferences,
        quick: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        preferences.validate()?;
        let s = self.screens.as_mut().ok_or("E_SCREEN_HOST: unavailable")?;
        if s.exit != Exit::Open
            || s.recording_pending
            || s.recorder.as_ref().is_some_and(|r| r.view.read(cx).busy())
        {
            return Err("E_SCREEN_RECORDING_BUSY: finish the current recording first".into());
        }
        s.recording_pending = true;
        s.recording_serial = s.recording_serial.wrapping_add(1);
        let serial = s.recording_serial;
        if let Some(visibility) = &mut s.capture_visibility {
            s.recording_restore_main |= std::mem::take(&mut visibility.restore_main);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CAPTURE_HIDE_SETTLE).await;
            #[cfg(windows)]
            let settled = cx
                .background_executor()
                .spawn(async move {
                    unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }
                        .map_err(|error| format!("E_SCREEN_CAPTURE_COMPOSITOR: {error}"))
                })
                .await;
            #[cfg(not(windows))]
            let settled: Result<(), String> = Ok(());
            let target = match settled {
                Ok(()) => {
                    cx.background_executor()
                        .spawn(async move { recording::resolve_current_target(target, bounds) })
                        .await
                }
                Err(error) => Err(error),
            };
            let prepared = this
                .update(cx, |m, cx| {
                    let current = m.screens.as_ref().is_some_and(|s| {
                        s.exit == Exit::Open && s.recording_pending && s.recording_serial == serial
                    });
                    if !current {
                        return None;
                    }
                    Some(
                        target.map(|(target, bounds)| {
                            (m.ensure_recording_window(cx), target, bounds)
                        }),
                    )
                })
                .ok()
                .flatten();
            let Some(prepared) = prepared else {
                return;
            };
            let opened = match prepared {
                Ok((opening, target, bounds)) => {
                    opening.await.map(|window| (window, target, bounds))
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |m, cx| {
                let open = m.screens.as_ref().is_some_and(|s| {
                    s.exit == Exit::Open && s.recording_pending && s.recording_serial == serial
                });
                if !open {
                    return;
                }
                let result = opened.and_then(|(window, target, bounds)| {
                    window
                        .update(cx, |view, window, cx| {
                            view.begin_take(target, bounds, preferences, quick, window, cx)
                        })
                        .map_err(|error| error.to_string())?
                });
                if let Some(s) = &mut m.screens {
                    s.recording_pending = false;
                    s.recording_waiting = result.is_ok() && open;
                }
                if let Err(error) = result {
                    m.restore_recording_host(cx);
                    m.screen_notice(error, cx);
                }
            });
        })
        .detach();
        Ok(())
    }

    fn restore_recording_host(&mut self, cx: &mut Context<Self>) {
        let restore = self
            .screens
            .as_mut()
            .is_some_and(|s| s.exit == Exit::Open && std::mem::take(&mut s.recording_restore_main));
        if restore {
            if let Some(native) = &self.native {
                crate::tray::Tray::restore_quiet(native.hwnd);
            }
            if let Some(ui) = &mut self.downloads {
                ui.hidden = false;
            }
        }
        cx.notify();
    }

    pub(super) fn attach_screen_recorder(
        &mut self,
        window: WindowHandle<RecordingWindow>,
        view: Entity<RecordingWindow>,
        cx: &mut Context<Self>,
    ) {
        let events = cx.subscribe(&view, |m, _, event, cx| {
            match event {
                RecordingEvent::Active(active) => {
                    if let Some(s) = &mut m.screens {
                        s.recording_active = *active;
                        s.recording_waiting = false;
                        if *active
                            && s.shortcut_capture == ShortcutCapture::None
                            && s.exit == Exit::Open
                        {
                            s.stop.resume();
                        } else {
                            s.stop.suspend();
                        }
                    }
                    m.refresh_notes_capture_visibility(cx);
                    if !active {
                        m.restore_recording_host(cx);
                    }
                }
                RecordingEvent::SelectRegion => m.capture_screen(false, "recording", cx),
                RecordingEvent::CaptureStateChanged => {
                    let failed = m.screens.as_ref().is_some_and(|s| {
                        s.recording_waiting
                            && s.recorder
                                .as_ref()
                                .is_some_and(|r| !r.view.read(cx).capturing())
                    });
                    if failed {
                        if let Some(s) = &mut m.screens {
                            s.recording_waiting = false;
                        }
                        m.restore_recording_host(cx);
                    }
                    m.refresh_notes_capture_visibility(cx);
                }
                RecordingEvent::Output(path) => {
                    if let Some(p) = m.screens.as_mut().and_then(|s| s.preferences.as_mut()) {
                        p.recording_output = Some(path.clone());
                    }
                }
            }
            if matches!(event, RecordingEvent::Active(true)) {
                if let Some(error) = m.screens.as_ref().and_then(|s| s.stop.error.clone()) {
                    m.screen_notice(error, cx);
                }
            }
            cx.notify();
        });
        self.screens.as_mut().unwrap().recorder = Some(Recorder {
            window,
            view,
            _events: events,
            window_missing: false,
        });
    }

    pub(super) fn stop_screen_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.screens.as_ref().and_then(|s| s.recorder.as_ref()) {
            r.view.update(cx, |v, cx| v.stop(cx));
        }
    }

    pub(super) fn screen_begin_shortcut(&mut self, cx: &mut Context<Self>) -> bool {
        if self.shortcut.is_pending()
            || self.notes_shortcut.is_pending()
            || self.shortcut.is_suspended()
            || self.notes_quit != crate::notes_window::QuitState::Open
        {
            return false;
        }
        let Some(s) = &mut self.screens else {
            return false;
        };
        if s.exit != Exit::Open
            || s.preferences.is_none()
            || s.shortcut_capture != ShortcutCapture::None
        {
            return false;
        }
        s.shortcut_capture = ShortcutCapture::ScreenTools;
        s.pause_shortcuts();
        self.shortcut.suspend();
        self.notes_shortcut.suspend();
        cx.notify();
        true
    }

    pub(super) fn screen_end_shortcut(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.screens {
            if s.shortcut_capture == ShortcutCapture::ScreenTools {
                s.shortcut_capture = ShortcutCapture::None;
            }
            s.restore_shortcuts();
        }
        self.resume_shortcuts();
        cx.notify();
    }

    pub(super) fn reload_screen_preferences(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let root = self
            .screens
            .as_ref()
            .ok_or("E_SCREEN_HOST: unavailable")?
            .root
            .clone();
        let next = Preferences::load(&root)?;
        next.validate(&self.screen_other_shortcuts()?)?;
        self.apply_screen_preferences(next, true, cx);
        Ok(())
    }

    pub(super) fn save_screen_preferences(
        &mut self,
        mut next: Preferences,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let enabled = next.capture_enabled();
        next.set_capture_enabled(enabled);
        next.validate(&self.screen_other_shortcuts()?)?;
        let s = self.screens.as_mut().ok_or("E_SCREEN_HOST: unavailable")?;
        if s.exit != Exit::Open || s.preferences.is_none() {
            return Err("E_SCREEN_SETTINGS_READ: reload valid preferences before saving".into());
        }
        if s.shortcut_capture == ShortcutCapture::OtherSettings {
            return Err("busy".into());
        }
        let disk = Preferences::load(&s.root)?;
        let previous = s.preferences.as_ref().unwrap();
        if &disk != previous {
            return Err("E_SCREEN_SETTINGS_CHANGED: reload settings before saving".into());
        }
        let prepare_screenshot = previous.screenshot_shortcut != next.screenshot_shortcut
            || previous.capture_enabled() != next.capture_enabled();
        let prepare_stop = previous.stop_shortcut != next.stop_shortcut;
        let old_suspended = (s.screenshot.is_suspended(), s.stop.is_suspended());
        let active = s.recording_active;
        let enabled = next.capture_enabled() && s.shortcut_capture == ShortcutCapture::None;
        let stop_enabled = active && s.shortcut_capture == ShortcutCapture::None;
        let prepare = (if prepare_screenshot {
            s.screenshot
                .prepare_for(next.screenshot_shortcut.clone(), enabled)
        } else {
            Ok(())
        })
        .and_then(|()| {
            if prepare_stop {
                s.stop.prepare_for(next.stop_shortcut.clone(), stop_enabled)
            } else {
                Ok(())
            }
        });
        if let Err(error) = prepare {
            s.screenshot.complete(false);
            s.stop.complete(false);
            if old_suspended.0 {
                s.screenshot.suspend();
            } else {
                s.screenshot.resume();
            }
            if old_suspended.1 {
                s.stop.suspend();
            } else {
                s.stop.resume();
            }
            return Err(error);
        }
        let saved = next.persist(&s.root);
        s.screenshot.complete(saved.is_ok());
        s.stop.complete(saved.is_ok());
        if let Err(error) = saved {
            if old_suspended.0 {
                s.screenshot.suspend();
            } else {
                s.screenshot.resume();
            }
            if old_suspended.1 {
                s.stop.suspend();
            } else {
                s.stop.resume();
            }
            return Err(error);
        }
        self.apply_screen_preferences(next, false, cx);
        Ok(())
    }

    fn apply_screen_preferences(
        &mut self,
        next: Preferences,
        reload: bool,
        cx: &mut Context<Self>,
    ) {
        let s = self.screens.as_mut().unwrap();
        let enabled = next.capture_enabled();
        let previous = s.preferences.replace(next.clone());
        s.registrations_valid = true;
        if reload {
            s.sync_shortcuts();
        } else {
            s.screenshot.observe(&next.screenshot_shortcut);
            s.stop.observe(&next.stop_shortcut);
            s.restore_shortcuts();
        }
        if !enabled {
            s.recording_pending = false;
            s.recording_serial = s.recording_serial.wrapping_add(1);
            s.recorder_serial = s.recorder_serial.wrapping_add(1);
            s.cancel_snapshot();
        }
        if reload || !enabled || previous.is_some_and(|p| !p.capture_enabled()) {
            s.notice = s.restore_region_window(cx).err();
        } else if s.region_selection.is_none() {
            s.notice = None;
        }
        s.sync_editor_options(cx.weak_entity(), cx);
        let mut pin_settlement_pending = false;
        if !enabled && let Some(editor) = &mut s.editor {
            match editor.settle(cx) {
                Err(error) => s.notice = Some(s.cleanup_notice(error)),
                Ok(false) => pin_settlement_pending = true,
                Ok(true) => {
                    s.editor = None;
                    s.pins_restored = false;
                }
            }
        }
        if let Some(recorder) = &s.recorder {
            let label = next
                .stop_shortcut
                .chord
                .as_ref()
                .map(|c| c.label())
                .unwrap_or_default();
            let settle = !enabled || recorder.window_missing;
            recorder.view.update(cx, |v, cx| {
                v.set_stop_label(label, cx);
                if settle {
                    v.prepare_exit(cx);
                } else if s.exit == Exit::Open {
                    v.cancel_exit(cx);
                }
            });
            if settle {
                self.start_screen_settlement(cx);
            }
        }
        if pin_settlement_pending {
            self.start_screen_settlement(cx);
        }
        cx.notify();
    }

    pub(super) fn screen_shortcut_error(&self) -> Option<&str> {
        let s = self.screens.as_ref()?;
        s.notice
            .as_deref()
            .or(s.screenshot.error.as_deref())
            .or(s.stop.error.as_deref())
    }

    pub(super) fn sync_screen_exit_request(
        &mut self,
        request: Option<ExitRequest>,
        cx: &mut Context<Self>,
    ) {
        let stale = self.screens.as_ref().is_some_and(|s| match s.exit {
            Exit::Waiting(owner) | Exit::Ready(owner) => !owner.matches(request),
            Exit::Open => false,
        });
        if stale {
            self.cancel_screen_tools_exit(cx);
        }
    }

    pub(super) fn cancel_screen_tools_exit(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.screens else {
            return;
        };
        s.exit = Exit::Open;
        let region_error = s.restore_region_window(cx).err();
        if let Some(r) = &s.recorder {
            r.view.update(cx, |v, cx| v.cancel_exit(cx));
        }
        s.restore_shortcuts();
        let restore_pins = s.preferences.as_ref().is_some_and(|p| p.capture_enabled())
            && (!s.pins_restored || s.editor.as_ref().is_some_and(|e| e.restore_interrupted()));
        let stop_disabled =
            s.preferences.as_ref().is_some_and(|p| !p.capture_enabled()) && s.recorder.is_some();
        if restore_pins {
            let result = self.screen_output().and_then(|output| {
                self.screens
                    .as_mut()
                    .unwrap()
                    .ensure_editor(
                        output,
                        self.language,
                        self.night,
                        self.model.reduced,
                        true,
                        cx.weak_entity(),
                        cx,
                    )
                    .map(|_| ())
            });
            if let Err(error) = result {
                self.screen_notice(error, cx);
            }
        }
        if stop_disabled {
            self.start_screen_settlement(cx);
        }
        if let Some(error) = region_error {
            self.screen_notice(error, cx);
        }
        if let Some(serial) = self
            .screens
            .as_ref()
            .and_then(|s| s.capture_visibility.as_ref())
            .filter(|state| state.finished)
            .map(|state| state.serial)
        {
            self.finish_screen_capture(serial, cx);
        }
        cx.notify();
    }

    pub(super) fn screen_tools_ready_for_permit(
        &mut self,
        request: ExitRequest,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(gate) = self.downloads.as_ref().map(|d| d.exit_permit.clone()) else {
            return false;
        };
        if gate.current() != Some(request) || request.status != ExitStatus::Requested {
            return false;
        }
        self.sync_screen_exit_request(Some(request), cx);
        if request.kind == (ExitKind::Update { interactive: false })
            && self.screens.as_ref().is_some_and(|s| {
                s.capture.is_some()
                    || s.recorder_opening.is_some()
                    || s.region_selection.is_some()
                    || s.recorder.as_ref().is_some_and(|r| r.view.read(cx).busy())
                    || s.editor.as_ref().is_some_and(|e| e.has_open_work(cx))
            })
        {
            gate.reject(request.id);
            return false;
        }
        match self.prepare_screen_tools_exit(ExitOwner::request(request), cx) {
            Ok(ready) => ready && gate.current() == Some(request),
            Err(error) => {
                gate.reject(request.id);
                self.cancel_screen_tools_exit(cx);
                self.screen_notice(error, cx);
                false
            }
        }
    }

    pub(super) fn screen_tools_before_stop(&mut self, cx: &mut Context<Self>) -> bool {
        match self.prepare_screen_tools_exit(ExitOwner::Local, cx) {
            Ok(true) => true,
            Ok(false) => {
                self.start_screen_settlement(cx);
                false
            }
            Err(error) => {
                self.cancel_notes_quit(cx);
                if let Some(ui) = &mut self.downloads {
                    ui.cancel_local_exit();
                }
                self.screen_notice(error, cx);
                false
            }
        }
    }

    fn prepare_screen_tools_exit(
        &mut self,
        owner: ExitOwner,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let Some(s) = &mut self.screens else {
            return Ok(true);
        };
        if s.exit == Exit::Ready(owner) {
            return Ok(true);
        }
        s.exit = Exit::Waiting(owner);
        s.recording_pending = false;
        s.recorder_serial = s.recorder_serial.wrapping_add(1);
        s.recording_serial = s.recording_serial.wrapping_add(1);
        if let Some(editor) = &mut s.editor {
            editor.cancel_pending();
        }
        s.cancel_snapshot();
        s.restore_region_window(cx)?;
        s.pause_shortcuts();
        if let Some(r) = &s.recorder {
            let ready = r.view.update(cx, |v, cx| v.prepare_exit(cx));
            if let Some(error) = r.view.read(cx).exit_error() {
                return Err(error);
            }
            if !ready {
                return Ok(false);
            }
        }
        if s.capture.is_some() || s.recorder_opening.is_some() {
            return Ok(false);
        }
        if let Some(editor) = &mut s.editor {
            if !editor.settle(cx)? {
                return Ok(false);
            }
        }
        s.editor = None;
        s.pins_restored = false;
        s.exit = Exit::Ready(owner);
        Ok(true)
    }

    pub(super) fn screen_tools_before_exit(&mut self, cx: &mut Context<Self>) -> bool {
        match self.prepare_screen_tools_exit(ExitOwner::Local, cx) {
            Ok(false) => {
                self.start_screen_settlement(cx);
                false
            }
            Err(error) => {
                self.cancel_screen_tools_exit(cx);
                self.screen_notice(error, cx);
                false
            }
            Ok(true) => {
                if let Some(s) = &mut self.screens {
                    if let Err(error) = Self::close_screen_recorder(s, cx) {
                        self.cancel_screen_tools_exit(cx);
                        self.screen_notice(error, cx);
                        return false;
                    }
                    s.screenshot.stop();
                    s.stop.stop();
                    s.listeners.clear();
                    s.screenshot.signal.clear_waiter();
                    s.stop.signal.clear_waiter();
                }
                true
            }
        }
    }

    fn close_screen_recorder(s: &mut ScreenTools, cx: &mut App) -> Result<(), String> {
        s.restore_region_window(cx)?;
        if let Some(r) = s.recorder.take() {
            let _ = r.window.update(cx, |_, w, _| w.remove_window());
        }
        s.recording_active = false;
        Ok(())
    }

    fn start_screen_settlement(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.screens else {
            return;
        };
        if s.settlement.is_some() {
            return;
        }
        s.settlement = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let done = this.update(cx, |m, cx| {
                    let Some(s) = &mut m.screens else {
                        return true;
                    };
                    if s.capture.is_some() {
                        return false;
                    }
                    if matches!(
                        s.exit,
                        Exit::Waiting(ExitOwner::Permit { .. })
                            | Exit::Ready(ExitOwner::Permit { .. })
                    ) {
                        s.settlement = None;
                        return true;
                    }
                    let disabled = s.preferences.as_ref().is_some_and(|p| !p.capture_enabled());
                    let missing = s.recorder.as_ref().is_some_and(|r| r.window_missing);
                    let quitting = s.exit == Exit::Waiting(ExitOwner::Local);
                    if !disabled && !missing && !quitting {
                        s.settlement = None;
                        return true;
                    }
                    let ready = s
                        .recorder
                        .as_ref()
                        .is_none_or(|r| r.view.update(cx, |v, cx| v.prepare_exit(cx)));
                    if let Some(error) = s
                        .recorder
                        .as_ref()
                        .and_then(|r| r.view.read(cx).exit_error())
                    {
                        let error = s.cleanup_notice(error);
                        s.settlement = None;
                        if quitting {
                            m.cancel_notes_quit(cx);
                            if let Some(ui) = &mut m.downloads {
                                ui.cancel_local_exit();
                            }
                        } else if let Some(recorder) = &s.recorder {
                            recorder.view.update(cx, |v, cx| v.cancel_exit(cx));
                        }
                        m.screen_notice(error, cx);
                        return true;
                    }
                    if !ready {
                        return false;
                    }
                    if (disabled || quitting)
                        && let Some(editor) = &mut s.editor
                    {
                        match editor.settle(cx) {
                            Ok(false) => return false,
                            Ok(true) => {
                                s.editor = None;
                                s.pins_restored = false;
                            }
                            Err(error) => {
                                let error = s.cleanup_notice(error);
                                s.settlement = None;
                                if quitting {
                                    m.cancel_notes_quit(cx);
                                    if let Some(ui) = &mut m.downloads {
                                        ui.cancel_local_exit();
                                    }
                                }
                                m.screen_notice(error, cx);
                                return true;
                            }
                        }
                    }
                    if let Err(error) = Self::close_screen_recorder(s, cx) {
                        let error = s.cleanup_notice(error);
                        if disabled && s.recorder.as_ref().is_some_and(|r| r.window_missing) {
                            s.notice = Some(error);
                            cx.notify();
                            return false;
                        }
                        s.settlement = None;
                        m.screen_notice(error, cx);
                        return true;
                    }
                    s.stop.suspend();
                    s.settlement = None;
                    if quitting {
                        m.stop_and_exit(cx);
                    }
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        }));
    }
}
