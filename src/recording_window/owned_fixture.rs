use super::fixture::{raster, saved, tick};
use super::*;
use crate::capture_annotation::Tool;

// Only the window created by the fixture is eligible. Never fall back to desktop capture.
pub(super) async fn record(
    view: &Entity<RecordingWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    cache: PathBuf,
    owner: u32,
) -> PathBuf {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{GetWindowTextW, GetWindowThreadProcessId},
    };
    let title = format!("Ameow isolated recording {owner}");
    let targets = recording::available_targets().unwrap();
    let target = targets
        .windows
        .iter()
        .find(|t| {
            let hwnd = HWND(t.id as usize as *mut _);
            let mut pid = 0;
            let mut text = [0u16; 128];
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            let len = unsafe { GetWindowTextW(hwnd, &mut text) };
            pid == owner && String::from_utf16_lossy(&text[..len as usize]) == title
        })
        .expect("missing isolated recording fixture");
    let mut samples = Vec::new();
    let mut recovery = None;
    for quick in [false, true] {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.root = cache.clone();
                v.output = output.join(if quick { "fast" } else { "regular" });
                v.fixture_quiet = true;
                let prefs = RecordingPreferences {
                    system_audio: false,
                    cursor: false,
                    clicks: false,
                    countdown: 0,
                    ..Default::default()
                };
                v.begin_take(
                    RecordingTarget::Window(target.id),
                    target.bounds,
                    prefs,
                    quick,
                    w,
                    cx,
                )
                .unwrap();
                assert!(
                    v.begin_take(
                        RecordingTarget::Window(target.id),
                        target.bounds,
                        prefs,
                        quick,
                        w,
                        cx
                    )
                    .is_err()
                );
                assert!(!w.is_visible());
            })
        })
        .unwrap();
        for _ in 0..300 {
            tick(cx).await;
            if cx
                .update(|_, cx| {
                    let v = view.read(cx);
                    assert!(v.notice.is_none(), "{:?}", v.notice);
                    v.snapshot
                        .as_ref()
                        .is_some_and(|s| s.phase == RecordingPhase::Recording)
                })
                .unwrap()
            {
                break;
            }
        }
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert!(v.page == Page::Recording, "{:?}", v.notice);
                v.live_tick(w, cx);
                assert!(
                    v.session
                        .as_ref()
                        .unwrap()
                        .with_latest_frame(|_, _, _| true)
                        .unwrap_or(false)
                );
            })
        })
        .unwrap();
        if !quick {
            for _ in 0..6 {
                tick(cx).await;
            }
            cx.update(|w, cx| {
                view.update(cx, |v, cx| {
                    let time = v.session.as_ref().unwrap().snapshot().elapsed;
                    v.anchor = Some(target.bounds);
                    v.live.drawing = true;
                    v.live.tool = Tool::RegionOutline;
                    v.live.style.width = 10.;
                    v.live_tick(w, cx);
                    assert!(v.notice.is_none(), "{:?}", v.notice);
                    w.resize(v.live_size());
                    cx.notify();
                    samples.push(time.as_secs_f64());
                });
                live::overlay::verify(view, cx, output, true);
            })
            .unwrap();
            for _ in 0..8 {
                tick(cx).await;
            }
            let paused = cx
                .update(|w, cx| {
                    raster(w, cx, output, "live-owned");
                    view.update(cx, |v, cx| {
                        v.toggle_recording_pause(cx);
                        v.session.as_ref().unwrap().snapshot().elapsed
                    })
                })
                .unwrap();
            for _ in 0..6 {
                tick(cx).await;
            }
            cx.update(|w, cx| {
                raster(w, cx, output, "paused-owned");
                live::overlay::fixture_text(view, cx);
                view.update(cx, |v, cx| {
                    assert_eq!(paused, v.session.as_ref().unwrap().snapshot().elapsed);
                    v.toggle_recording_pause(cx);
                    v.live.drawing = false;
                    v.live_tick(w, cx);
                });
                live::overlay::verify(view, cx, output, false);
                assert!(
                    view.read(cx)
                        .live
                        .visible(Duration::MAX, 640, 360)
                        .iter()
                        .any(|a| a.tool == Tool::Text && a.text == "annotation")
                );
            })
            .unwrap();
            for _ in 0..6 {
                tick(cx).await;
            }
            cx.update(|_, cx| {
                view.update(cx, |v, cx| {
                    samples.push(v.session.as_ref().unwrap().snapshot().elapsed.as_secs_f64());
                    v.ink_undo(false, cx);
                    v.ink_undo(false, cx);
                    v.live.drawing = false;
                })
            })
            .unwrap();
        }
        for _ in 0..11 {
            tick(cx).await;
        }
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.notice = Some(
                    v.language
                        .text("录制目标已不可见", "Recording target is no longer visible")
                        .into(),
                );
                v.live.drawing = false;
                w.resize(v.live_size());
                cx.notify();
            });
            raster(w, cx, output, "owned-warning-before-stop");
            let stop = view.read(cx).live.stop_bounds.get().unwrap().center();
            super::fixture::pointer(w, cx, stop, stop);
            assert!(
                view.read(cx).page == Page::Settling,
                "warning prevented stopping the owned recording"
            );
            view.update(cx, |v, cx| {
                v.notice = None;
                v.prepare_exit(cx);
                v.cancel_exit(cx);
            })
        })
        .unwrap();
        for _ in 0..500 {
            tick(cx).await;
            if cx.update(|_, cx| !view.read(cx).busy()).unwrap() {
                break;
            }
        }
        saved(view, cx).await;
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert!(v.notice.is_none(), "{:?}", v.notice);
                assert!(!v.source.as_ref().unwrap().has_system_audio);
                if quick {
                    assert!(
                        v.page == Page::QuickSave && v.export_notice.is_some() && v.frame.is_none(),
                        "{:?}",
                        v.export_notice
                    );
                    assert!(
                        v.output
                            .read_dir()
                            .unwrap()
                            .flatten()
                            .any(|f| f.path().extension().is_some_and(|e| e == "mp4"))
                    );
                } else {
                    assert!(v.page == Page::Preview);
                    recovery = Some(v.source.as_ref().unwrap().recovery_directory.clone());
                }
                v.live_tick(w, cx);
                v.placement = None;
                v.anchor = None;
                v.fixture_quiet = false;
            })
        })
        .unwrap();
    }
    std::fs::write(output.join("owned-session.json"),serde_json::to_vec_pretty(&serde_json::json!({"owner":owner,"markStart":samples[0],"undo":samples[1],"pauseClockFrozen":true,"quickSaved":true,"recovery":recovery})).unwrap()).unwrap();
    recovery.unwrap()
}
