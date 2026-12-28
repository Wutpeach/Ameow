use super::*;
use crate::recording_window::fixture as recording;
use ameow_next::{
    control::lifecycle::Lifecycle,
    download::queue::{DownloadCoordinator, QueueCommand},
    notes::store::Store,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, Sender},
    },
};

#[cfg(windows)]
pub(super) fn toolbar_candidates(
    snapshot: &screen_capture::DesktopSnapshot,
) -> screen_capture::CandidateSnapshot {
    use screen_capture::{CandidateSnapshot, CaptureCandidate, PixelRect};
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).unwrap() };
    let all = snapshot.bounds;
    let width = 360.min(all.width);
    let height = 250.min(all.height);
    let bounds = PixelRect {
        x: (point.x - 50).clamp(all.x, all.x + (all.width - width) as i32),
        y: (point.y - 50).clamp(all.y, all.y + (all.height - height) as i32),
        width,
        height,
    };
    CandidateSnapshot {
        candidates: vec![CaptureCandidate {
            bounds,
            label: "Owned fixture window".into(),
            window_id: Some(1),
            is_element: false,
        }],
        warnings: vec![],
    }
}

struct Blank;
impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x708090))
    }
}

struct Drive {
    main: Entity<Prototype>,
    queue: Arc<DownloadCoordinator>,
    commands: Receiver<QueueCommand>,
    replies: Sender<crate::download_ui::UiReply>,
    events: Vec<serde_json::Value>,
}
impl Drive {
    fn event(&mut self, name: &str, data: serde_json::Value) {
        foreground_phase(name);
        self.events
            .push(serde_json::json!({"sequence":self.events.len(),"event":name,"data":data}));
    }
    fn poll(&mut self, w: &mut Window, cx: &mut App) {
        self.queue.exit_fixture_assert_no_preparation();
        for command in self.commands.try_iter() {
            let stop = matches!(command, QueueCommand::Stop);
            self.queue.apply(command);
            if stop {
                self.events
                    .push(serde_json::json!({"sequence":self.events.len(),"event":"downloadStop"}));
            }
        }
        self.main.update(cx, |m, cx| {
            m.downloads
                .as_mut()
                .unwrap()
                .exit_fixture_snapshot(self.queue.snapshot());
            m.poll_downloads(w, cx);
        });
        self.queue.exit_fixture_assert_no_preparation();
    }
    fn admission(&mut self) {
        self.queue.exit_fixture_assert_no_preparation();
        assert!(!self.queue.snapshot().stopping);
        let id = self
            .queue
            .submit("https://youtu.be/jNQXAC9IVRw".into())
            .expect("real queue still admits requests");
        self.queue.cancel(id);
        self.queue.exit_fixture_assert_no_preparation();
        self.event("admissionRestored", serde_json::json!({"job":id,"downloadPreparationAttempts":0,"downloadPreparationGeneration":0,"runtimeRootIsBlockedFile":true}));
    }
}

#[cfg(windows)]
fn foreground_phase(phase: &str) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let hwnd = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    let valid = unsafe { IsWindow(Some(hwnd)) }.as_bool();
    if valid {
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    }
    assert_ne!(
        pid,
        std::process::id(),
        "fixture became foreground at {phase}"
    );
    eprintln!(
        "{}",
        serde_json::json!({
            "fixtureForegroundPhase":phase, "hwnd":hwnd.0 as usize,
            "windowPid":pid, "fixturePid":std::process::id(),
            "isWindow":valid, "visible":valid && unsafe { IsWindowVisible(hwnd) }.as_bool()
        })
    );
}
#[cfg(not(windows))]
fn foreground_phase(_: &str) {}
async fn tick(d: &mut Drive, cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(50))
        .await;
    cx.update(|w, cx| d.poll(w, cx)).unwrap();
}
fn gate(d: &Drive, cx: &App) -> Arc<ameow_next::notes::lifecycle::ExitPermit> {
    d.main
        .read(cx)
        .downloads
        .as_ref()
        .unwrap()
        .exit_permit
        .clone()
}
fn screenshot(d: &Drive, root: &std::path::Path, cx: &mut App) -> Task<()> {
    let opened = EditorOwner::exit_fixture_unhandled(root.join("capture"), root.join("output"), cx);
    let main = d.main.clone();
    cx.spawn(async move |cx| {
        let editor = opened.await;
        main.update(cx, |m, _| m.screens.as_mut().unwrap().editor = Some(editor));
    })
}

fn discard(d: &Drive, cx: &mut App) {
    d.main.update(cx, |m, cx| {
        if let Some(e) = &mut m.screens.as_mut().unwrap().editor {
            e.exit_fixture_discard(cx);
        }
    });
}
fn editable(d: &Drive, cx: &mut App) -> bool {
    d.main.update(cx, |m, cx| {
        m.exit_fixture_edit_note("退出拒绝后仍能编辑", cx)
    })
}

#[cfg(windows)]
fn quiet_native_visibility(d: &mut Drive) {
    use windows::{
        Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
        core::w,
    };
    struct OwnedWindow(HWND);
    impl Drop for OwnedWindow {
        fn drop(&mut self) {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
    let foreground = unsafe { GetForegroundWindow() };
    let window = OwnedWindow(unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Ameow isolated visibility fixture"),
            WS_POPUP,
            -20000,
            -20000,
            64,
            64,
            None,
            None,
            None,
            None,
        )
        .expect("create owned offscreen window")
    });
    assert!(!unsafe { IsWindowVisible(window.0) }.as_bool());
    crate::tray::Tray::restore_quiet(window.0);
    assert!(unsafe { IsWindowVisible(window.0) }.as_bool());
    assert_eq!(foreground, unsafe { GetForegroundWindow() });
    // SW_HIDE can activate a different window; the owned fixture needs quiet cleanup.
    unsafe {
        SetWindowPos(
            window.0,
            None,
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        )
        .expect("hide owned fixture without activation");
    }
    assert!(!unsafe { IsWindowVisible(window.0) }.as_bool());
    assert_eq!(foreground, unsafe { GetForegroundWindow() });
    d.event(
        "ownedNativeQuietVisibility",
        serde_json::json!({
            "initialVisible":false, "afterRestoreVisible":true,
        "afterQuietCleanupVisible":false, "foregroundUnchangedAtChecks":true,
            "ownedOffscreenStatic":true
        }),
    );
}

// The fixture uses the host's semantic visibility and owns no desktop pixel source.
async fn selection(d: &mut Drive, root: &std::path::Path, cx: &mut AsyncWindowContext) {
    let toolbar_proof = std::env::args().any(|arg| arg == "--capture-toolbar-proof");
    let expect_host_in_frame = cfg!(windows);
    foreground_phase("selectionBegin");
    #[cfg(windows)]
    quiet_native_visibility(d);
    foreground_phase("nativePrimitiveDestroyed");
    for initially_hidden in [true, false] {
        foreground_phase("captureFailureBeforeStart");
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                m.downloads.as_mut().unwrap().hidden = initially_hidden;
                let s = m.screens.as_mut().unwrap();
                assert!(s.editor.is_none());
                s.notice = None;
                s.fixture_capture_error = true;
                m.start_screenshot(cx);
                assert!(m.screens.as_ref().unwrap().capture.is_some());
                if expect_host_in_frame {
                    assert_eq!(m.downloads.as_ref().unwrap().hidden, initially_hidden);
                }
            })
        })
        .unwrap();
        for _ in 0..40 {
            tick(d, cx).await;
            if cx
                .update(|_, cx| d.main.read(cx).screens.as_ref().unwrap().capture.is_none())
                .unwrap()
            {
                break;
            }
        }
        foreground_phase("captureFailureSettled");
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                assert_eq!(m.downloads.as_ref().unwrap().hidden, initially_hidden);
                let s = m.screens.as_mut().unwrap();
                assert!(s.capture.is_none());
                assert!(s.capture_visibility.is_none());
                assert!(s.editor.is_none());
                assert!(
                    s.notice
                        .as_deref()
                        .is_some_and(|notice| notice.contains("E_SCREEN_CAPTURE_FIXTURE"))
                );
                s.fixture_capture_error = false;
                assert!(!m.notes_capture_active(cx), "failed snapshot retained Notes capture mask");
            })
        })
        .unwrap();
        d.event("controlledCaptureFailure", serde_json::json!({"initialHidden":initially_hidden,"restored":true,"editorCreated":false}));
    }
    foreground_phase("beforeHiddenEditorSetup");
    let mut editor = cx
        .update(|_, cx| {
            EditorOwner::exit_fixture_unhandled(
                root.join("selection-editor"),
                root.join("output"),
                cx,
            )
        })
        .unwrap()
        .await;
    cx.update(|_, cx| {
        editor.exit_fixture_discard(cx);
        d.main
            .update(cx, |m, _| m.screens.as_mut().unwrap().editor = Some(editor));
    })
    .unwrap();
    foreground_phase("afterHiddenEditorSetupAndClose");
    for (initially_hidden, show_notes) in
        [(true, false), (false, false), (true, false), (true, true)]
    {
        foreground_phase("beforeCaptureStart");
        if show_notes {
            cx.update(|_, cx| d.main.update(cx, |m, cx| m.summon_notes(false, cx)))
                .unwrap();
            crate::notes_window::fixture::opened(&d.main, cx).await;
        }
        let serial = cx
            .update(|_, cx| {
                d.main.update(cx, |m, cx| {
                    if show_notes {
                        m.set_notes_capture_hidden(true, cx);
                        m.set_notes_capture_hidden(false, cx);
                    }
                    m.downloads.as_mut().unwrap().hidden = initially_hidden;
                    if !initially_hidden && toolbar_proof {
                        m.model.keyboard(true, m.now());
                        m.presented_geometry = crate::model::Geometry::at(1.);
                        m.corner.set_available(true, m.now(), true);
                        m.corner.toggle(m.now(), true);
                        m.corner_action(ameow_next::desktop_preferences::Tool::Screenshot, cx);
                    } else {
                        m.capture_screen(false, "shortcut", cx);
                    }
                    let s = m.screens.as_ref().unwrap();
                    assert!(s.capture.is_some());
                    let state = s.capture_visibility.as_ref().unwrap();
                    if expect_host_in_frame {
                        assert!(!state.restore_main);
                        assert_eq!(m.downloads.as_ref().unwrap().hidden, initially_hidden);
                    }
                    state.serial
                })
            })
            .unwrap();
        for _ in 0..40 {
            tick(d, cx).await;
            if cx
                .update(|_, cx| d.main.read(cx).screens.as_ref().unwrap().capture.is_none())
                .unwrap()
            {
                break;
            }
        }
        foreground_phase("afterCaptureSettledBeforeEditorClose");
        if toolbar_proof && !initially_hidden {
            cx.background_executor()
                .timer(Duration::from_millis(650))
                .await;
        } else if std::env::args().any(|arg| arg == "--capture-reentry-proof") {
            tick(d, cx).await;
        }
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                let s = m.screens.as_mut().unwrap();
                assert!(s.capture.is_none(), "snapshot did not finish");
                assert!(!m.notes_capture_active(cx), "completed snapshot retained Notes capture mask");
                let s = m.screens.as_mut().unwrap();
                let visibility = s.capture_visibility.as_ref().unwrap();
                assert_eq!(visibility.serial, serial);
                assert_eq!(visibility.restore_main, !initially_hidden);
                assert!(m.downloads.as_ref().unwrap().hidden);
                let editor = s.editor.as_mut().unwrap();
                #[cfg(windows)]
                if !initially_hidden && toolbar_proof {
                    assert_eq!(
                        editor.exit_fixture_has_host_marker(cx),
                        expect_host_in_frame
                    );
                }
                #[cfg(windows)]
                if !initially_hidden
                    && std::env::args().any(|arg| arg == "--capture-toolbar-raster")
                {
                    editor.exit_fixture_snap_raster(&root.join("toolbar-candidate.png"), cx);
                }
                editor.exit_fixture_discard(cx);
            });
        })
        .unwrap();
        if initially_hidden || !toolbar_proof {
            tick(d, cx).await;
        }
        foreground_phase("afterEditorClose");
        cx.update(|_, cx| {
            let m = d.main.read(cx);
            assert_eq!(m.downloads.as_ref().unwrap().hidden, initially_hidden);
            assert!(m.screens.as_ref().unwrap().capture_visibility.is_none());
            assert!(!m.notes_capture_blocks_summon(cx), "finished screenshot still blocks Notes summon");
        })
        .unwrap();
        d.event(
            "editorClosed",
            serde_json::json!({"initialHidden":initially_hidden,"showOwnedNotes":show_notes,"serial":serial}),
        );
    }
    foreground_phase("beforeCancelSnapshot");
    let old = cx
        .update(|_, cx| {
            d.main.update(cx, |m, cx| {
                m.downloads.as_mut().unwrap().hidden = false;
                m.start_screenshot(cx);
                let s = m.screens.as_mut().unwrap();
                let serial = s.capture_serial;
                s.cancel_snapshot();
                serial
            })
        })
        .unwrap();
    for _ in 0..40 {
        tick(d, cx).await;
        if cx
            .update(|_, cx| d.main.read(cx).screens.as_ref().unwrap().capture.is_none())
            .unwrap()
        {
            break;
        }
    }
    foreground_phase("cancelSnapshotSettled");
    cx.update(|_, cx| {
        d.main.update(cx, |m, cx| {
            assert!(m.screens.as_ref().unwrap().capture.is_none());
            assert!(!m.downloads.as_ref().unwrap().hidden);
            m.start_screenshot(cx);
            let current = m.screens.as_ref().unwrap().capture_serial;
            assert_ne!(old, current);
            m.finish_screen_capture(old, cx);
            assert_eq!(m.downloads.as_ref().unwrap().hidden, !expect_host_in_frame);
            assert_eq!(
                m.screens
                    .as_ref()
                    .unwrap()
                    .capture_visibility
                    .as_ref()
                    .unwrap()
                    .serial,
                current
            );
        })
    })
    .unwrap();
    for _ in 0..40 {
        tick(d, cx).await;
        if cx
            .update(|_, cx| d.main.read(cx).screens.as_ref().unwrap().capture.is_none())
            .unwrap()
        {
            break;
        }
    }
    foreground_phase("replacementCaptureSettled");
    cx.update(|_, cx| {
        d.main.update(cx, |m, cx| {
            let s = m.screens.as_mut().unwrap();
            assert!(s.capture.is_none());
            s.exit = Exit::Waiting(ExitOwner::Local);
            s.editor.as_mut().unwrap().exit_fixture_discard(cx);
        })
    })
    .unwrap();
    tick(d, cx).await;
    foreground_phase("exitWaitingEditorClosed");
    cx.update(|_, cx| {
        d.main.update(cx, |m, cx| {
            assert!(m.downloads.as_ref().unwrap().hidden);
            assert!(
                m.screens
                    .as_ref()
                    .unwrap()
                    .capture_visibility
                    .as_ref()
                    .unwrap()
                    .finished
            );
            m.cancel_screen_tools_exit(cx);
            assert!(!m.downloads.as_ref().unwrap().hidden);
            assert!(m.screens.as_ref().unwrap().capture_visibility.is_none());
        })
    })
    .unwrap();
    d.event(
        "cancelStaleAndExitWaiting",
        serde_json::json!({"oldSerial":old,"restoredAfterExitCancelled":true}),
    );
}
fn attach(
    d: &Drive,
    root: PathBuf,
    output: PathBuf,
    cx: &mut App,
) -> Task<Entity<RecordingWindow>> {
    let opened = recording::exit_open(root, output, cx);
    let main = d.main.clone();
    cx.spawn(async move |cx| {
        let (window, view) = opened.await;
        main.update(cx, |m, cx| {
            m.attach_screen_recorder(window, view.clone(), cx)
        });
        view
    })
}

#[cfg(windows)]
async fn cancelled_snapshots(d: &mut Drive, cx: &mut AsyncWindowContext) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow},
    };
    for cause in ["disable", "cancelled-exit"] {
        let recorder = cx
            .update(|_, cx| {
                attach(
                    d,
                    d.main
                        .read(cx)
                        .screens
                        .as_ref()
                        .unwrap()
                        .root
                        .join(format!("{cause}-recorder")),
                    d.main
                        .read(cx)
                        .screens
                        .as_ref()
                        .unwrap()
                        .root
                        .join("output"),
                    cx,
                )
            })
            .unwrap()
            .await;
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                let s = m.screens.as_mut().unwrap();
                let mut preferences = s.preferences.clone().unwrap();
                preferences.screenshot_shortcut.chord = None;
                preferences.stop_shortcut.chord = None;
                preferences.set_capture_enabled(true);
                preferences.persist(&s.root).unwrap();
                s.preferences = Some(preferences);
                let handle = m.notes_window.unwrap();
                let view = m.notes_view.clone().unwrap();
                handle
                    .update(cx, |_, window, cx| {
                        let RawWindowHandle::Win32(native) =
                            HasWindowHandle::window_handle(window).unwrap().as_raw()
                        else {
                            panic!("Windows fixture");
                        };
                        unsafe {
                            let _ =
                                ShowWindow(HWND(native.hwnd.get() as *mut _), SW_SHOWNOACTIVATE);
                        }
                        view.update(cx, |v, _| v.visible = true);
                    })
                    .unwrap();
                m.start_screenshot(cx);
                assert!(m.screens.as_ref().unwrap().capture.is_some());
                assert!(!m.notes_view.as_ref().unwrap().read(cx).visible);
                recording::exit_notify_capture_released(&recorder, cx);
                if cause == "disable" {
                    let mut next = m.screens.as_ref().unwrap().preferences.clone().unwrap();
                    next.set_capture_enabled(false);
                    m.save_screen_preferences(next, cx).unwrap();
                } else {
                    assert!(!m.screen_tools_before_stop(cx));
                    m.cancel_screen_tools_exit(cx);
                }
            })
        })
        .unwrap();
        cx.update(|_, cx| {
            let main = d.main.read(cx);
            if main.screens.as_ref().unwrap().capture.is_some() {
                assert!(
                    !main.notes_view.as_ref().unwrap().read(cx).visible,
                    "recording release must retain the remaining snapshot mask"
                );
            }
        })
        .unwrap();
        for _ in 0..20 {
            tick(d, cx).await;
            if cx
                .update(|_, cx| d.main.read(cx).screens.as_ref().unwrap().capture.is_none())
                .unwrap()
            {
                break;
            }
        }
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                assert!(m.screens.as_ref().unwrap().capture.is_none());
                let handle = m.notes_window.unwrap();
                let view = m.notes_view.clone().unwrap();
                assert!(
                    view.read(cx).visible,
                    "cancelled screenshot must quietly restore Notes: {cause}"
                );
                handle
                    .update(cx, |_, window, cx| {
                        let RawWindowHandle::Win32(native) =
                            HasWindowHandle::window_handle(window).unwrap().as_raw()
                        else {
                            panic!("Windows fixture");
                        };
                        let hwnd = HWND(native.hwnd.get() as *mut _);
                        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
                        unsafe {
                            let _ = ShowWindow(hwnd, SW_HIDE);
                        }
                        view.update(cx, |v, _| v.visible = false);
                    })
                    .unwrap();
                m.summon_notes(false, cx);
                assert!(
                    view.read(cx).visible,
                    "cancelled capture must stop blocking summon: {cause}"
                );
                view.update(cx, |v, _| v.visible = false);
                let mut next = m.screens.as_ref().unwrap().preferences.clone().unwrap();
                next.set_capture_enabled(true);
                m.save_screen_preferences(next, cx).unwrap();
                Prototype::close_screen_recorder(m.screens.as_mut().unwrap(), cx).unwrap();
            })
        })
        .unwrap();
        d.event("cancelledSnapshotRestoredNotes", serde_json::json!({"cause":cause,"cancelledOwnerSettled":true,"nativeVisibleRestored":true,"summonUnblocked":true,"noPixelsAcquired":true,"physicalInput":false}));
    }
}

async fn local(d: &mut Drive, root: &std::path::Path, cx: &mut AsyncWindowContext) {
    #[cfg(windows)]
    cancelled_snapshots(d, cx).await;
    cx.update(|_, cx| screenshot(d, root, cx)).unwrap().await;
    cx.update(|_, cx| {
        assert!(editable(d, cx));
        d.main
            .read(cx)
            .close_requested
            .store(true, std::sync::atomic::Ordering::Release);
    })
    .unwrap();
    for _ in 0..12 {
        tick(d, cx).await;
    }
    assert!(
        !d.queue.snapshot().stopping,
        "ordinary close stopped the queue before capture refusal"
    );
    cx.update(|_, cx| {
        assert!(editable(d, cx));
        let m = d.main.read(cx);
        assert!(m.notes_quit == crate::notes_window::QuitState::Open);
        assert!(!m.downloads.as_ref().unwrap().exit_when_stopped);
        assert!(m.screens.as_ref().unwrap().exit == Exit::Open);
    })
    .unwrap();
    d.admission();
    d.event(
        "ordinaryCloseRejectedBeforeStop",
        serde_json::json!({"notesEditable":true,"queueStopping":false}),
    );
    cx.update(|_, cx| discard(d, cx)).unwrap();
    cx.update(|w, cx| {
        d.main.update(cx, |m, cx| {
            m.exit_fixture_lock_note(cx);
            m.downloads.as_mut().unwrap().request_menu_exit();
        });
        d.poll(w, cx);
        assert!(
            editable(d, cx),
            "Notes immediate refusal left its editor locked"
        );
        let main = d.main.read(cx);
        assert!(
            main.screens.as_ref().unwrap().exit == Exit::Open,
            "Notes immediate refusal stranded screen tools Ready(Local)"
        );
        assert!(main.notes_quit == crate::notes_window::QuitState::Open);
        assert!(!main.downloads.as_ref().unwrap().exit_when_stopped);
        assert!(main.notes_notice.is_some());
    })
    .unwrap();
    d.admission();
    d.event("notesImmediateRefusalRestoredTools",serde_json::json!({"actualEditorLockedBeforeRequest":true,"notesEditableAfter":true,"toolsOpen":true}));
    cx.update(|_, cx| {
        d.main
            .update(cx, |m, _| m.downloads.as_mut().unwrap().request_menu_exit())
    })
    .unwrap();
    for _ in 0..120 {
        tick(d, cx).await;
        if cx
            .update(|_, cx| d.main.read(cx).exit_fixture_final.as_ref().unwrap().get())
            .unwrap()
        {
            break;
        }
    }
    assert!(
        cx.update(|_, cx| d.main.read(cx).exit_fixture_final.as_ref().unwrap().get())
            .unwrap()
    );
    assert!(d.queue.snapshot().stopped);
    d.event(
        "ordinaryExitRetryReachedFinalGuard",
        serde_json::json!({"sameProductionMenuEntry":true}),
    );
}

#[cfg(windows)]
async fn owned_target(cx: &mut AsyncApp) -> (WindowHandle<Blank>, u64) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let window = cx
        .open_window(
            WindowOptions {
                show: false,
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(30.), px(30.)),
                    size(px(256.), px(176.)),
                ))),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Blank),
        )
        .await
        .unwrap();
    let id = window
        .update(cx, |_, w, _| {
            let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(w).unwrap().as_raw()
            else {
                panic!("owned HWND")
            };
            let hwnd = HWND(raw.hwnd.get() as *mut _);
            unsafe {
                SetWindowLongPtrW(
                    hwnd,
                    GWL_EXSTYLE,
                    GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE.0 as isize,
                );
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            w.refresh();
            hwnd.0 as usize as u64
        })
        .unwrap();
    AnyWindowHandle::from(window)
        .update(cx, |_, w, cx| {
            let _ = w.draw(cx);
        })
        .unwrap();
    (window, id)
}

#[cfg(windows)]
struct OwnedSource {
    child: std::process::Child,
    stop: PathBuf,
    window: u64,
}
#[cfg(windows)]
impl Drop for OwnedSource {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.stop, b"stop");
        let _ = self.child.wait();
    }
}
#[cfg(windows)]
fn launch_source(root: PathBuf) -> OwnedSource {
    use std::os::windows::process::CommandExt;
    std::fs::create_dir_all(&root).unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--screen-exit-source", root.to_str().unwrap()])
        .creation_flags(0x08000000)
        .stdout(std::fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(std::fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let mut source = OwnedSource {
        child,
        stop: root.join("stop"),
        window: 0,
    };
    for _ in 0..100 {
        if let Ok(bytes) = std::fs::read(root.join("source.json")) {
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["pid"].as_u64(), Some(u64::from(source.child.id())));
            source.window = value["hwnd"].as_u64().unwrap();
            return source;
        }
        assert!(
            source.child.try_wait().unwrap().is_none(),
            "owned source exited before creating its window"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("owned source did not become ready");
}
#[cfg(windows)]
fn source_process(root: PathBuf) {
    gpui_platform::application().run(move |cx| {
        cx.spawn(async move |cx| {
            let (window, id) = owned_target(cx).await;
            std::fs::write(
                root.join("source.json"),
                serde_json::to_vec(
                    &serde_json::json!({"pid":std::process::id(),"hwnd":id,"noActivate":true}),
                )
                .unwrap(),
            )
            .unwrap();
            window
                .update(cx, |_, w, cx| {
                    w.spawn(cx, async move |cx| {
                        for _ in 0..1200 {
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                            if root.join("stop").exists() {
                                break;
                            }
                        }
                        cx.update(|_, cx| cx.quit()).unwrap();
                    })
                    .detach();
                })
                .unwrap();
        })
        .detach();
    });
}

async fn control(
    d: &mut Drive,
    root: &std::path::Path,
    runtime: PathBuf,
    cx: &mut AsyncWindowContext,
) {
    #[cfg(windows)]
    let target = cx
        .background_executor()
        .spawn({
            let root = root.join("owned-source");
            async move { launch_source(root) }
        })
        .await;
    #[cfg(not(windows))]
    {
        let _ = (d, root, runtime, cx);
        panic!("bounded Windows exit fixture");
    }
    #[cfg(windows)]
    {
        let view = cx
            .update(|_, cx| attach(d, runtime, root.join("recorded"), cx))
            .unwrap()
            .await;
        cx.update(|_, cx| recording::exit_start(&view, target.window, cx))
            .unwrap();
        for _ in 0..200 {
            tick(d, cx).await;
            if cx
                .update(|_, cx| recording::exit_state(&view, cx)["native"] == "Recording")
                .unwrap()
            {
                break;
            }
        }
        let initial = cx.update(|_, cx| recording::exit_state(&view, cx)).unwrap();
        std::fs::write(
            root.join("initial-recording-state.json"),
            serde_json::to_vec_pretty(&initial).unwrap(),
        )
        .unwrap();
        assert_eq!(initial["native"], "Recording", "{initial}");
        cx.update(|_, cx| {
            d.main.update(cx, |m, cx| {
                m.hide_downloads(cx);
                m.summon_notes(false, cx);
            })
        })
        .unwrap();
        for _ in 0..12 {
            tick(d, cx).await;
        }
        cx.update(|_, cx| assert_eq!(recording::exit_state(&view, cx)["native"], "Recording"))
            .unwrap();
        d.event(
            "fullHiddenNotesOpenedStillRecording",
            serde_json::json!({"ownedTarget":target.window,"ownedSourcePid":target.child.id()}),
        );
        cx.update(|_, cx| screenshot(d, root, cx)).unwrap().await;
        let permit = cx.update(|_, cx| gate(d, cx)).unwrap();
        let mut denied = Lifecycle::notes_fixture(root, permit.clone());
        denied.request("quit", true, &d.queue).unwrap();
        denied.poll(&d.queue);
        let first = permit.current().unwrap();
        cx.update(|w, cx| d.poll(w, cx)).unwrap();
        let stopped = cx.update(|_, cx| recording::exit_state(&view, cx)).unwrap();
        assert!(matches!(
            stopped["native"].as_str(),
            Some("Stopping" | "Ready" | "Failed")
        ));
        assert!(!d.queue.snapshot().stopping);
        d.event("nativeStopRequested", stopped);
        for _ in 0..200 {
            tick(d, cx).await;
            if permit
                .current()
                .is_some_and(|r| r.status == ExitStatus::Denied)
            {
                break;
            }
        }
        assert_eq!(permit.current().unwrap().status, ExitStatus::Denied);
        let state = cx.update(|_, cx| recording::exit_state(&view, cx)).unwrap();
        assert!(
            matches!(state["native"].as_str(), Some("Ready" | "Failed"))
                && state["source"].is_string()
        );
        d.event("sourceSettledBeforeDeniedGrant", state);
        denied.poll(&d.queue);
        tick(d, cx).await;
        assert!(!permit.grant(first.id));
        assert!(cx.update(|_, cx| editable(d, cx)).unwrap());
        d.admission();
        let cancelled = permit.request(ExitKind::Control);
        permit.cancel(cancelled.id);
        tick(d, cx).await;
        assert!(!permit.grant(cancelled.id));
        cx.update(|_, cx| discard(d, cx)).unwrap();
        let mut retry = Lifecycle::notes_fixture(root, permit.clone());
        retry.request("quit", true, &d.queue).unwrap();
        retry.poll(&d.queue);
        let current = permit.current().unwrap();
        assert_ne!(current.id, first.id);
        assert_ne!(current.id, cancelled.id);
        for _ in 0..120 {
            tick(d, cx).await;
            if permit
                .current()
                .is_some_and(|r| r.status == ExitStatus::Granted)
            {
                break;
            }
        }
        assert_eq!(permit.current().unwrap().status, ExitStatus::Granted);
        assert!(!d.queue.snapshot().stopping);
        d.event(
            "grant",
            serde_json::json!({"id":current.id,"oldId":first.id,"cancelledId":cancelled.id}),
        );
        for _ in 0..120 {
            if retry.poll(&d.queue) {
                break;
            }
            tick(d, cx).await;
        }
        assert!(d.queue.snapshot().stopped);
        d.event(
            "downloadStop",
            serde_json::json!({"owner":"real CLI Lifecycle and dispatcher"}),
        );
        let ready = retry.exit_ready().unwrap();
        d.replies
            .send(crate::download_ui::UiReply::ControlExitReady(ready))
            .unwrap();
        tick(d, cx).await;
        assert!(
            cx.update(|_, cx| d.main.read(cx).exit_fixture_final.as_ref().unwrap().get())
                .unwrap()
        );
        d.event(
            "finalExitIntercepted",
            serde_json::json!({"permitConsumed":permit.current().is_none()}),
        );
        drop(target);
    }
}

async fn update(
    d: &mut Drive,
    root: &std::path::Path,
    runtime_root: PathBuf,
    recovery: PathBuf,
    cx: &mut AsyncWindowContext,
) {
    let state_root = root.join("source-state");
    std::fs::create_dir_all(&state_root).unwrap();
    let (runtime, mut source) = cx
        .background_executor()
        .spawn(async move {
            let runtime =
                ameow_next::screen_recording::MediaRuntime::prepare(runtime_root).unwrap();
            let source: ameow_next::screen_recording::RecordedSource =
                serde_json::from_slice(&std::fs::read(recovery.join("source.json")).unwrap())
                    .unwrap();
            assert!(source.path.is_file());
            (runtime, source)
        })
        .await;
    let original =
        ameow_next::download::runtime::hash(std::fs::File::open(&source.path).unwrap()).unwrap();
    source.recovery_directory = state_root;
    let source_path = source.path.clone();
    let view = cx
        .update(|_, cx| attach(d, root.join("runtime-unused"), root.join("exports"), cx))
        .unwrap()
        .await;
    cx.update(|_, cx| recording::exit_source(&view, source, runtime, cx))
        .unwrap();
    let permit = cx.update(|_, cx| gate(d, cx)).unwrap();
    cx.update(|_, cx| recording::exit_picker_begin(&view, cx))
        .unwrap();
    let automatic = permit.request(ExitKind::Update { interactive: false });
    tick(d, cx).await;
    assert_eq!(permit.current().unwrap().status, ExitStatus::Denied);
    cx.update(|_, cx| assert_eq!(recording::exit_state(&view, cx)["exiting"], false))
        .unwrap();
    permit.cancel(automatic.id);
    tick(d, cx).await;
    let explicit = permit.request(ExitKind::Update { interactive: true });
    tick(d, cx).await;
    assert_eq!(permit.current().unwrap().status, ExitStatus::Requested);
    let selected = root.join("exports/picker-selection.mp4");
    std::fs::create_dir_all(selected.parent().unwrap()).unwrap();
    cx.update(|_, cx| recording::exit_picker_complete(&view, Some(selected.clone()), cx))
        .unwrap();
    for _ in 0..240 {
        tick(d, cx).await;
        if permit
            .current()
            .is_some_and(|r| r.status != ExitStatus::Requested)
        {
            break;
        }
    }
    assert_eq!(permit.current().unwrap().status, ExitStatus::Granted);
    assert!(
        selected.is_file(),
        "explicit exit silently discarded the picker-selected save"
    );
    d.event("pickerSaveCompletedBeforeGrant",serde_json::json!({"request":explicit.id,"output":selected,"automaticRejected":automatic.id}));
    let stale = root.join("exports/stale-picker.mp4");
    cx.update(|_, cx| recording::exit_picker_complete(&view, Some(stale.clone()), cx))
        .unwrap();
    assert!(!stale.exists(), "late completed picker restarted an export");
    permit.cancel(explicit.id);
    tick(d, cx).await;
    let missing = root.join("missing-selection");
    cx.update(|_, cx| recording::exit_fail_selection(&view, missing.clone(), cx))
        .unwrap();
    for _ in 0..100 {
        tick(d, cx).await;
        if cx
            .update(|_, cx| recording::exit_state(&view, cx)["selectionFailed"] == true)
            .unwrap()
        {
            break;
        }
    }
    let failed = permit.request(ExitKind::Update { interactive: true });
    tick(d, cx).await;
    assert_eq!(permit.current().unwrap().status, ExitStatus::Denied);
    permit.cancel(failed.id);
    tick(d, cx).await;
    assert!(cx.update(|_, cx| editable(d, cx)).unwrap());
    d.admission();
    std::fs::create_dir_all(&missing).unwrap();
    cx.update(|_, cx| recording::exit_retry_selection(&view, cx))
        .unwrap();
    for _ in 0..100 {
        tick(d, cx).await;
        if cx
            .update(|_, cx| recording::exit_state(&view, cx)["busy"] == false)
            .unwrap()
        {
            break;
        }
    }
    let output = root.join("exports/cancel-starting.gif");
    cx.update(|_, cx| recording::exit_export(&view, output, cx))
        .unwrap();
    let next = permit.request(ExitKind::Update { interactive: true });
    for _ in 0..240 {
        tick(d, cx).await;
        if permit
            .current()
            .is_some_and(|r| r.status != ExitStatus::Requested)
        {
            break;
        }
    }
    assert_eq!(permit.current().unwrap().status, ExitStatus::Granted);
    let state = cx.update(|_, cx| recording::exit_state(&view, cx)).unwrap();
    assert_eq!(state["exporting"], false);
    let after =
        ameow_next::download::runtime::hash(std::fs::File::open(source_path).unwrap()).unwrap();
    assert_eq!(original, after);
    d.event("selectionFailureRecoveredExportStartSettled",serde_json::json!({"failedId":failed.id,"finalId":next.id,"state":state,"sourceHash":after}));
    permit.cancel(next.id);
    tick(d, cx).await;
}

pub(crate) fn run(args: &[String]) {
    #[cfg(windows)]
    if let Some(index) = args.iter().position(|a| a == "--screen-exit-source") {
        source_process(PathBuf::from(args.get(index + 1).unwrap()));
        return;
    }
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let output = PathBuf::from(value("--screen-exit-fixture").expect("absolute output"));
    assert!(output.is_absolute());
    assert!(
        !output.exists(),
        "use a fresh fixture output so failed evidence remains intact"
    );
    let root = ameow_next::control::isolated_root(&[
        "--instance-root".into(),
        output.to_string_lossy().into_owned(),
    ])
    .unwrap()
    .unwrap();
    std::fs::create_dir_all(root.join("output")).unwrap();
    let mut preferences = Preferences::default();
    preferences.screenshot_shortcut.chord = None;
    preferences.stop_shortcut.chord = None;
    preferences.persist(&root).unwrap();
    let case = value("--case").unwrap_or_else(|| "local".into());
    assert!(matches!(
        case.as_str(),
        "local" | "control" | "update" | "capture-selection"
    ));
    let runtime = value("--recording-runtime-root").map(PathBuf::from);
    let recovery = value("--recording-recovery").map(PathBuf::from);
    foreground_phase("beforeGpuiApplication");
    #[cfg(windows)]
    let foreground =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as usize;
    gpui_platform::application().with_assets(crate::Assets).run(move |cx| {
        foreground_phase("gpuiApplicationStarted");
        gpui_component::init(cx);crate::tokens::sync_kit_theme(false,cx);
        let queue=Arc::new(DownloadCoordinator::exit_fixture_queue(&root));
        let store=Store::new(&root);
        let drive=Rc::new(std::cell::RefCell::new(None));
        let drive_for_builder=drive.clone();
        let root_for_builder=root.clone();
        let case_for_builder=case.clone();
        let opened=cx.open_window(WindowOptions{show:false,focus:false,window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-20000.),px(-20000.)),size(px(400.),px(440.))))),..Default::default()},move |w,cx| {
            let mut options=crate::Options::from_args();options.fixture=true;options.preview=false;options.preview_session=None;options.unknown_downloading=false;
            let main=cx.new(|cx|Prototype::new(options,w,cx));
            let (mut ui,commands,replies)=crate::download_ui::DownloadUi::notes_control_transport();
            ui.exit_fixture_snapshot(queue.snapshot());
            main.update(cx,|m,cx| {
                m.downloads=Some(ui);m.notes_store=Some(store);m.notes_enabled=true;m.notes_hidden_fixture=true;
                m.exit_fixture_final=Some(Rc::new(Cell::new(false)));
                let mut tools=ScreenTools::load(root_for_builder);tools.fixture_quiet=true;tools.registrations_valid=false;
                m.screens=Some(tools);
                if case_for_builder != "capture-selection" { m.summon_notes(false,cx); }
            });
            *drive_for_builder.borrow_mut()=Some(Drive{main,queue,commands,replies,events:Vec::new()});cx.new(|_|Blank)
        });
        cx.spawn(async move |cx| {
        let window=opened.await.unwrap();
        cx.update(|cx| {
        foreground_phase("hostAndNotesCreated");
        let mut d=drive.borrow_mut().take().unwrap();
        window.update(cx,|_,w,cx| {w.spawn(cx,async move |cx| {
            if case != "capture-selection" { crate::notes_window::fixture::opened(&d.main, cx).await; }
            match case.as_str() {
                "local"=>local(&mut d,&root,cx).await,
                "control"=>control(&mut d,&root,runtime.expect("warm isolated recording runtime"),cx).await,
                "update"=>update(&mut d,&root,runtime.expect("warm isolated runtime"),recovery.expect("existing real source"),cx).await,
                "capture-selection"=>selection(&mut d,&root,cx).await,
                _=>unreachable!(),
            }
            d.queue.stop();
            foreground_phase("queueStopRequested");
            for _ in 0..100 {if d.queue.snapshot().stopped{break;}cx.background_executor().timer(Duration::from_millis(30)).await;}
            assert!(d.queue.snapshot().stopped);
            foreground_phase("beforeFinalForegroundAssertion");
            #[cfg(windows)]
            let foreground_same = foreground == unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as usize;
            #[cfg(not(windows))]
            let foreground_same = true;
            std::fs::write(root.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"case":case,"passed":true,
                "productionPrototype":true,"realCoordinatorDispatcher":true,"realExitPermit":true,"controlledProductionCallbacks":true,
                "captureSelectionHostVisibility":if case == "capture-selection" {"semantic-only; hidden state injected, no native HWND verification"} else {"not-applicable"},
                "foregroundSameAtEnd":foreground_same,
                "humanOSInput":false,"clipboard":false,"actualInstallerRestart":false,"events":d.events,
                "buildCommit":option_env!("AMEOW_DEV_BUILD_COMMIT"),"buildSourceSha256":option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256")})).unwrap()).unwrap();
            cx.update(|_,cx|cx.quit()).unwrap();
        }).detach();}).unwrap();
        });
        }).detach();
    });
}
