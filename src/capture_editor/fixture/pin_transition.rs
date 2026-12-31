//! Exercise R and wheel zoom across real hidden HWND resizes.
use super::*;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{Shell::*, WindowsAndMessaging::*},
};

struct Trace {
    hwnd: HWND,
    start: Instant,
    events: Vec<(&'static str, u64, [i32; 6])>,
    snapshot: bool,
    resized: Option<image::RgbaImage>,
}
thread_local! {static TRACE:RefCell<Option<Trace>>=const{RefCell::new(None)};}

pub(crate) fn tracing(hwnd: HWND) -> bool {
    TRACE.with_borrow(|t| t.as_ref().is_some_and(|t| t.hwnd == hwnd))
}
fn record(name: &'static str, rect: [i32; 6]) {
    TRACE.with_borrow_mut(|t| {
        if let Some(t) = t {
            t.events
                .push((name, t.start.elapsed().as_micros() as u64, rect));
        }
    });
}
pub(crate) fn mark(name: &'static str) {
    record(name, [0; 6]);
}
pub(crate) fn scene(view: Size<Pixels>, image: Bounds<Pixels>) {
    record(
        "scene",
        [
            view.width,
            view.height,
            image.left(),
            image.top(),
            image.size.width,
            image.size.height,
        ]
        .map(|n| n.as_f32().round() as i32),
    );
}
pub(crate) fn placed(w: &Window) {
    mark("placed");
    if TRACE.with_borrow(|t| t.as_ref().is_some_and(|t| t.snapshot)) {
        // Replay the retained scene in the resized target, without drawing a
        // new scene. This diagnostic is NOT a sample of the desktop.
        let image = w.render_to_image().unwrap();
        TRACE.with_borrow_mut(|t| t.as_mut().unwrap().resized = Some(image));
    }
}
unsafe extern "system" fn observe(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_PAINT => mark("paint"),
        WM_SIZE => mark("size"),
        WM_WINDOWPOSCHANGED => mark("pos"),
        WM_ERASEBKGND => mark("erase"),
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(observe), id) };
        }
        _ => {}
    }
    let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    match msg {
        WM_PAINT => mark("paint-end"),
        WM_SIZE => mark("size-end"),
        WM_WINDOWPOSCHANGED => mark("pos-end"),
        _ => {}
    }
    result
}
pub(super) fn pulse(hwnd: HWND) {
    unsafe {
        assert!(!IsWindowVisible(hwnd).as_bool() && GetForegroundWindow() != hwnd);
        SendMessageW(hwnd, WM_PAINT, None, None);
    }
}

pub(super) async fn run(view: &Entity<CaptureEditor>, out: &Path, cx: &mut AsyncWindowContext) {
    let (width, height) = (1920u32, 1080u32);
    let rgba = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                if x % 80 < 3 || y % 80 < 3 {
                    [27, 43, 69, 255]
                } else if (x / 80 + y / 80) % 2 == 0 {
                    [
                        38 + (x * 160 / width) as u8,
                        86 + (y * 146 / height) as u8,
                        221,
                        255,
                    ]
                } else {
                    [
                        247,
                        138 + (x * 80 / width) as u8,
                        50 + (y * 110 / height) as u8,
                        255,
                    ]
                }
            })
        })
        .collect();
    let hwnd = cx
        .update(|w, cx| {
            assert!(!w.is_visible());
            let hwnd = native::hwnd(w).unwrap();
            view.update(cx, |v, cx| {
                v.doc = Document::new(ImageData {
                    width,
                    height,
                    rgba,
                })
                .unwrap();
                v.doc.selection = Rect {
                    x: 0.,
                    y: 0.,
                    width: width as f32,
                    height: height as f32,
                };
                v.view_rect = v.doc.selection;
                v.selected_area = true;
                v.action(Action::Pin, w, cx);
            });
            hwnd
        })
        .unwrap();
    for _ in 0..60 {
        frame(cx).await;
        if cx.update(|_, cx| view.read(cx).pin_task.is_none()).unwrap() {
            break;
        }
    }
    assert!(unsafe { SetWindowSubclass(hwnd, Some(observe), 1, 0) }.as_bool());
    pulse(hwnd);
    let (full, dpi) = cx
        .update(|w, _| (w.render_to_image().unwrap(), w.scale_factor()))
        .unwrap();
    assert_eq!(full.dimensions(), (width, height));
    full.save(out.join("full.png")).unwrap();
    if std::env::args().any(|a| a == "--wheel") {
        let mut rows = Vec::new();
        for (index, (delta, count)) in [
            (-1., 1),
            (-1., 1),
            (-1., 1),
            (1., 1),
            (-1., 3),
            (1., 3),
            (-1., 1),
            (1., 1),
        ]
        .into_iter()
        .enumerate()
        {
            let snapshot = index < 6;
            let (prior, at) = cx
                .update(|w, cx| {
                    let b = native::pin_bounds(w);
                    let at = point(b.size.width * 0.73, b.size.height * 0.29);
                    TRACE.set(Some(Trace {
                        hwnd,
                        start: Instant::now(),
                        events: Vec::new(),
                        snapshot,
                        resized: None,
                    }));
                    for _ in 0..count {
                        w.dispatch_event(
                            ScrollEvent {
                                position: at,
                                delta: ScrollDelta::Lines(point(0., delta)),
                                ..Default::default()
                            }
                            .to_platform_input(),
                            cx,
                        );
                    }
                    assert!(view.read(cx).viewer.pending.is_some());
                    mark("wheel-return");
                    (b, at)
                })
                .unwrap();
            cx.background_executor()
                .timer(Duration::from_millis(if index < 2 { 120 } else { 8 }))
                .await;
            pulse(hwnd);
            let trace = TRACE.take().unwrap();
            let (after, end) = cx
                .update(|w, cx| {
                    assert!(view.read(cx).viewer.pending.is_none());
                    (native::pin_bounds(w), w.render_to_image().unwrap())
                })
                .unwrap();
            let err = after.origin
                + point(
                    at.x * (after.size.width / prior.size.width),
                    at.y * (after.size.height / prior.size.height),
                )
                - (prior.origin + at);
            let matches = trace.resized.as_ref().map(|image| image == &end);
            if let Some(image) = trace.resized {
                image
                    .save(out.join(format!("{index}-retained.png")))
                    .unwrap();
                end.save(out.join(format!("{index}-end.png"))).unwrap();
            }
            let rect = |b: Bounds<Pixels>| {
                [b.left(), b.top(), b.size.width, b.size.height].map(|v| v.as_f32())
            };
            let anchor = [err.x.as_f32() * dpi, err.y.as_f32() * dpi];
            rows.push(serde_json::json!({
                "index": index, "steps": count, "delta": delta,
                "prior": rect(prior), "after": rect(after), "anchor_px": anchor,
                "retainedMatchesTarget": matches, "events_us": trace.events
            }));
            std::fs::write(
                out.join("wheel.json"),
                serde_json::to_vec_pretty(&rows).unwrap(),
            )
            .unwrap();
            assert_eq!(matches, snapshot.then_some(true));
            let event = |name| trace.events.iter().position(|e| e.0 == name).unwrap();
            assert!(event("size") < event("scene") && event("scene") < event("placed"));
            assert!(anchor.into_iter().all(|v| v.abs() <= 0.51), "{anchor:?}");
        }
        return;
    }
    let side = (60. * dpi).round() as u32;
    let mut results = vec![];
    let timed = std::env::args().any(|a| a == "--timing");
    for index in (if timed { 4 } else { 0 })..20 {
        let shrink = index % 2 == 0;
        let stress = (2..4).contains(&index);
        let snapshot = index < 4;
        let (x, y) = if index < 4 {
            (1450, 290)
        } else {
            (112 + (index / 2 * 281) % 1510, 95 + (index / 2 * 147) % 800)
        };
        let small = image::imageops::crop_imm(&full, x, y, side, side).to_image();
        let (prior, target) = if shrink {
            (&full, &small)
        } else {
            (&small, &full)
        };
        cx.update(|w, cx| {
            assert!(!w.is_visible());
            if shrink {
                w.dispatch_event(
                    MouseMoveEvent {
                        position: mouse([(x + side / 2) as f32 / dpi, (y + side / 2) as f32 / dpi]),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            let start = Instant::now();
            TRACE.set(Some(Trace {
                hwnd,
                start,
                events: Vec::with_capacity(32),
                snapshot,
                resized: None,
            }));
            w.dispatch_event(
                KeyDownEvent {
                    keystroke: Keystroke::parse("r").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                }
                .to_platform_input(),
                cx,
            );
            mark("key-return");
            if stress {
                w.refresh();
            }
        })
        .unwrap();
        let early = if snapshot {
            pulse(hwnd);
            Some(cx.update(|w, _| w.render_to_image().unwrap()).unwrap())
        } else {
            None
        };
        // A hidden HWND has no guaranteed compositor ticks. Give it a
        // controlled opportunity to paint, separate from the key dispatch.
        cx.background_executor()
            .timer(Duration::from_millis(12))
            .await;
        pulse(hwnd);
        let trace = TRACE.take().unwrap();
        let end = cx
            .update(|w, cx| {
                assert_eq!(view.read(cx).pin_thumbnail(), shrink);
                assert!(view.read(cx).viewer.pending.is_none());
                w.render_to_image().unwrap()
            })
            .unwrap();
        let final_ok = &end == target;
        let early_ok = early.as_ref().map(|img| img == prior);
        let resized_ok = trace.resized.as_ref().map(|img| img == target);
        if let (Some(early), Some(resized)) = (early, trace.resized) {
            for (stage, img) in [("early", early), ("resized", resized), ("end", end)] {
                img.save(out.join(format!("{index}-{stage}.png"))).unwrap();
            }
        }
        results.push(serde_json::json!({
            "index":index,"shrink":shrink,"stress":stress,"snapshot":snapshot,"roi":[x,y,side],
            "earlyMatchesPrior":early_ok,"retainedMatchesTarget":resized_ok,"finalMatchesTarget":final_ok,
            "events_us":trace.events
        }));
    }
    std::fs::write(
        out.join("trace.json"),
        serde_json::to_vec_pretty(&results).unwrap(),
    )
    .unwrap();
    assert!(results.iter().all(|r| r["finalMatchesTarget"] == true));
    if !timed {
        assert!(
            results[..4]
                .iter()
                .all(|r| r["earlyMatchesPrior"] == true && r["retainedMatchesTarget"] == true),
            "inconsistent PIN transition"
        );
    }
}
