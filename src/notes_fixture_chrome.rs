use super::{
    layout::{click, draw, key},
    *,
};

#[cfg(windows)]
const WM_MOUSELEAVE: u32 = 0x02A3;
#[cfg(windows)]
const CHROME_PROBE: usize = 0x414D4E43;

#[cfg(windows)]
unsafe extern "system" fn hidden_mouse_probe(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
    id: usize,
    _: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{
        Foundation::LRESULT,
        UI::{Shell::*, WindowsAndMessaging::*},
    };
    // The real pointer is outside this hidden window. Suppress TrackMouseEvent's
    // automatic leave and deliver an explicit leave to the same GPUI handler.
    if matches!(message, WM_MOUSELEAVE | WM_NCMOUSELEAVE) && wp.0 != CHROME_PROBE {
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(hidden_mouse_probe), id) };
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

#[cfg(windows)]
async fn native_mouse(cx: &mut AsyncWindowContext, message: u32, at: Point<Pixels>) -> isize {
    use windows::Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };
    let hwnd = cx.update(|w, _| native::handle(w).0 as usize).unwrap();
    cx.background_executor()
        .spawn(async move {
            let hwnd = HWND(hwnd as *mut _);
            unsafe {
                let scale = GetDpiForWindow(hwnd) as f32 / 96.;
                let mut pt = POINT {
                    x: (at.x.as_f32() * scale).round() as i32,
                    y: (at.y.as_f32() * scale).round() as i32,
                };
                if matches!(message, WM_NCHITTEST | WM_NCMOUSEMOVE) {
                    assert!(ClientToScreen(hwnd, &mut pt).as_bool());
                }
                let param = LPARAM(((pt.x & 0xffff) | ((pt.y & 0xffff) << 16)) as isize);
                let mut result = 0;
                assert_ne!(
                    SendMessageTimeoutW(
                        hwnd,
                        message,
                        WPARAM(if message == WM_MOUSELEAVE {
                            CHROME_PROBE
                        } else {
                            0
                        }),
                        param,
                        SMTO_ABORTIFHUNG,
                        2000,
                        Some(&mut result)
                    )
                    .0,
                    0
                );
                result as isize
            }
        })
        .await
}

async fn pointer(cx: &mut AsyncWindowContext, inside: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;
        let position = cx.update(|w, _| w.mouse_position()).unwrap();
        // Windows suppresses identical WM_MOUSEMOVE coordinates.
        let x = if position.x == px(30.) { 31. } else { 30. };
        native_mouse(
            cx,
            if inside { WM_MOUSEMOVE } else { WM_MOUSELEAVE },
            point(px(x), px(100.)),
        )
        .await;
    }
    #[cfg(not(windows))]
    cx.update(|w, app| {
        let position = point(px(30.), px(100.));
        let event = if inside {
            MouseMoveEvent {
                position,
                ..Default::default()
            }
            .to_platform_input()
        } else {
            MouseExitEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }
            .to_platform_input()
        };
        w.dispatch_event(event, app);
    })
    .unwrap();
}

#[cfg(windows)]
fn install_mouse_probe(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    use windows::Win32::UI::Shell::SetWindowSubclass;
    cx.update(|w, cx| {
        assert!(!w.is_window_active() && view.read(cx).hidden_fixture);
        assert!(unsafe {
            SetWindowSubclass(native::handle(w), Some(hidden_mouse_probe), CHROME_PROBE, 0)
        }.as_bool());
    }).unwrap();
}

#[cfg(windows)]
pub(super) async fn capture_header_motion(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    use std::time::Instant;
    use windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE;

    install_mouse_probe(view, cx);
    let stable = cx.update(|w, cx| {
        draw(w, cx);
        let v = view.read(cx);
        let y = px(-54.).max(-v.scroll.max_offset().y);
        v.scroll.set_offset(point(px(0.), y));
        draw(w, cx);
        let v = view.read(cx);
        (y, v.current.editor.state.clone(), v.chrome_bounds.borrow()["notes-menu"].center())
    }).unwrap();
    pointer(cx, false).await;
    let timer = cx.background_executor().clone();
    timer.timer(Duration::from_millis(200)).await;
    let sequence = [
        (0, "idle"), (180, "enter"), (425, "hover"), (695, "leave"),
        (915, "enter again"), (969, "reverse out"), (1021, "reverse in"), (1210, "leave again"),
    ];
    let mut stage = 0;
    let clock = Instant::now();
    let mut frames = Vec::new();
    let mut input_times = Vec::new();
    loop {
        let ms = clock.elapsed().as_millis();
        if let Some((at, label)) = sequence.get(stage) {
            if ms >= *at {
                match stage {
                    2 => { native_mouse(cx, WM_MOUSEMOVE, stable.2).await; }
                    0 => {}
                    _ => pointer(cx, matches!(stage, 1 | 4 | 6)).await,
                }
                input_times.push((clock.elapsed().as_micros() as f64 / 1000., *label));
                stage += 1;
            }
        }
        cx.update(|w, cx| {
            w.simulate_next_frame(cx);
            draw(w, cx);
            let ms = clock.elapsed().as_micros() as f64 / 1000.;
            let v = view.read(cx);
            let bounds = v.chrome_bounds.borrow();
            let title = bounds["title-label"];
            let action = bounds["notes-menu"];
            assert_eq!(title.center().x, w.viewport_size().width / 2.);
            assert_eq!(action.center(), stable.2);
            assert_eq!(v.scroll.offset().y, stable.0);
            assert_eq!(v.current.editor.state, stable.1);
            assert!(!w.is_window_active());
            frames.push((w.render_to_image().unwrap(), serde_json::json!({
                "ms":ms, "phase":sequence[stage-1].1,
                "titleWidth":title.size.width.as_f32(), "titleRight":title.right().as_f32(),
                "actionLeft":action.left().as_f32(), "hover":v.motion.sampled("hover:notes-menu"),
                "actions":v.motion.sampled("header-actions"), "close":v.motion.sampled("window-close")
            })));
        }).unwrap();
        if ms >= 1480 { break; }
        timer.timer(Duration::from_millis(6)).await;
    }
    cx.update(|w, cx| {
        assert!(!view.read(cx).motion.moving());
        assert_eq!(w.simulate_next_frame(cx), 0);
    }).unwrap();
    std::fs::write(output.join("header-motion.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "inputs":input_times, "scroll":stable.0.as_f32(), "idleCallbacks":0,
        "frames":frames.iter().map(|(_,trace)| trace).collect::<Vec<_>>()
    })).unwrap()).unwrap();
    let output = output.to_path_buf();
    timer.spawn(async move {
        for (index, (image, _)) in frames.into_iter().enumerate() {
            image.save(output.join(format!("header-{index:03}.png"))).unwrap();
        }
    }).await;
}

fn sample(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    frame: &str,
) -> f32 {
    cx.update(|w, cx| {
        draw(w, cx);
        let v = view.read(cx);
        let alpha = v.motion.sampled("header-actions").unwrap();
        w.render_to_image()
            .unwrap()
            .save(output.join(format!("{frame}.png")))
            .unwrap();
        alpha
    })
    .unwrap()
}

async fn toggle_motion(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    reduced: bool,
) {
    use std::time::Instant;
    cx.update(|w, cx| {
        let focus = view.read(cx).focus.clone();
        w.focus(&focus, cx);
    }).unwrap();
    pointer(cx, false).await;
    cx.background_executor().timer(Duration::from_millis(160)).await;
    let (before, hit) = cx.update(|w, cx| {
        pump_frame(w, cx);
        draw(w, cx);
        let v = view.read(cx);
        (v.current.editor.state.clone(), v.chrome_bounds.borrow()["notes-format-toggle"])
    }).unwrap();
    let clock = Instant::now();
    let mut trace = Vec::new();
    let mut inputs = Vec::new();
    let mut sample = |cx: &mut AsyncWindowContext, phase: &str| {
        cx.update(|w, cx| {
            let delivered = pump_frame(w, cx);
            draw(w, cx);
            let v = view.read(cx);
            assert_eq!(v.current.editor.state, before);
            assert_eq!(v.chrome_bounds.borrow()["notes-format-toggle"], hit);
            let value = v.motion.sampled("format-toggle").unwrap();
            trace.push(serde_json::json!({"phase":phase,"elapsedUs":clock.elapsed().as_micros(),
                "toggleAlpha":value,"callbacksDelivered":delivered}));
            value
        }).unwrap()
    };
    let rest = sample(cx, "rest");
    inputs.push(serde_json::json!({"action":"enter","elapsedUs":clock.elapsed().as_micros()}));
    pointer(cx, true).await;
    let initial = sample(cx, "enter-start");
    let mut rise = None;
    if !reduced {
        for _ in 0..80 {
            cx.background_executor().timer(Duration::from_millis(5)).await;
            let value = sample(cx, "enter");
            if value > 0.05 && value < 0.8 { rise = Some(value); break; }
        }
    }
    inputs.push(serde_json::json!({"action":"reverse-out","elapsedUs":clock.elapsed().as_micros()}));
    pointer(cx, false).await;
    let out_start = sample(cx, "reverse-out");
    let mut fall = None;
    if !reduced {
        for _ in 0..80 {
            cx.background_executor().timer(Duration::from_millis(5)).await;
            let value = sample(cx, "exit");
            if value > 0.02 && value + 0.02 < out_start { fall = Some(value); break; }
        }
    }
    inputs.push(serde_json::json!({"action":"reverse-in","elapsedUs":clock.elapsed().as_micros()}));
    pointer(cx, true).await;
    let in_start = sample(cx, "reverse-in");
    cx.background_executor().timer(Duration::from_millis(170)).await;
    let terminal = sample(cx, "settled");
    drop(sample);
    std::fs::write(output.join("toggle-motion.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "input":"native messages to owned hidden window; no physical pointer",
        "reduced":reduced,"inputs":inputs,"samples":trace
    })).unwrap()).unwrap();
    assert_eq!(rest, 0.);
    if reduced {
        assert_eq!((initial, out_start, in_start, terminal), (1., 0., 1., 1.));
    } else {
        assert!(initial < 1., "reveal must begin before the terminal value");
        let rise = rise.expect("reveal must include an intermediate value");
        assert!(out_start > 0. && out_start < 1. && (out_start - rise).abs() < 0.35, "reversal must continue from visible progress");
        let fall = fall.expect("exit must include a decreasing intermediate value");
        assert!(in_start > 0. && in_start < 1. && (in_start - fall).abs() < 0.35, "re-entry must continue from visible progress");
        assert_eq!(terminal, 1.);
    }
}

async fn tray_resize_sweep(
    view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path,
) {
    let (original, expanded, before) = cx.update(|w, cx| {
        let original = w.viewport_size();
        let expanded = view.read(cx).format_bar;
        let before = view.read(cx).current.editor.state.clone();
        view.update(cx, |v, cx| { v.format_bar = true; cx.notify(); });
        (original, expanded, before)
    }).unwrap();
    cx.background_executor().timer(Duration::from_millis(180)).await;
    let mut records = Vec::new();
    for width in 320..=380 {
        for height in [160, 223, 224, 225, 440] {
            cx.update(|w, cx| {
                native::resize_quiet(w, size(px(width as f32), px(height as f32)), cx);
                pump_frame(w, cx);
                draw(w, cx);
                let v = view.read(cx);
                assert_eq!(v.current.editor.state, before, "resize changes document/selection");
                assert_eq!(w.viewport_size(), size(px(width as f32), px(height as f32)));
                let bounds = v.chrome_bounds.borrow();
                let strip = bounds["format-strip"];
                let toggle = bounds["notes-format-toggle"];
                assert_eq!(strip.size.height, px(36.));
                assert_eq!(strip.top(), px(height as f32 - 45.));
                // Pixel-snapped odd widths can put an even-width tray half
                // a device pixel either side of the mathematical centre.
                assert!((strip.center().x.as_f32() - width as f32 / 2.).abs() <= 0.501);
                assert!(toggle.left() - px(4.) - strip.right() >= px(7.99));
                let mut tools = Vec::new();
                for id in ["format-heading", "format-bold", "format-italic", "format-link", "format-image", "format-lists", "format-task"] {
                    let rect = bounds[id];
                    // Button::on_prepaint reports its content box inside the
                    // existing 1px border; the fixed outer target remains 28px.
                    assert_eq!(rect.size + size(px(2.), px(2.)), size(px(28.), px(28.)));
                    assert_eq!(rect.center().y, toggle.center().y);
                    tools.push(serde_json::json!([id,rect.left().as_f32()-1.,rect.top().as_f32()-1.,28,28]));
                }
                records.push(serde_json::json!({"width":width,"height":height,
                    "tray":[strip.left().as_f32(),strip.top().as_f32(),strip.size.width.as_f32(),36.],
                    "toggle":[toggle.left().as_f32(),toggle.top().as_f32(),28,28],"tools":tools}));
                if [320, 359, 360, 361, 380].contains(&width) && [160,223,224,225].contains(&height) {
                    w.render_to_image().unwrap().save(output.join(format!("tray-{width}-{height}.png"))).unwrap();
                }
            }).unwrap();
        }
    }
    std::fs::write(output.join("tray-resize-sweep.json"),serde_json::to_vec_pretty(&records).unwrap()).unwrap();
    cx.update(|w,cx| {
        native::resize_quiet(w,original,cx);
        view.update(cx,|v,cx| {v.format_bar=expanded;cx.notify();});
        pump_frame(w,cx);draw(w,cx);
    }).unwrap();
    cx.background_executor().timer(Duration::from_millis(180)).await;
}

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    tray_resize_sweep(view, cx, output).await;
    let (reduced, action, title, close, toggle, before, viewport) = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                v.panel(Panel::Editor, w, cx);
                let end = v.current.editor.state.doc.byte_len();
                v.select(end, 0, w, cx);
            });
            draw(w, cx);
            let v = view.read(cx);
            let bounds = v.chrome_bounds.borrow();
            assert_eq!(
                bounds["title-label"].center().x,
                w.viewport_size().width / 2.
            );
            (
                v.reduced,
                bounds["notes-menu"].center(),
                bounds["title-label"].center(),
                bounds["notes-close"].center(),
                bounds["notes-format-toggle"],
                v.current.editor.state.clone(),
                w.viewport_size(),
            )
        })
        .unwrap();
    let delay = cx.background_executor().clone();
    #[cfg(windows)]
    install_mouse_probe(view, cx);
    toggle_motion(view, cx, output, reduced).await;
    pointer(cx, false).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    delay.timer(Duration::from_millis(160)).await;
    assert_eq!(sample(view, cx, output, "01-rest"), 0.);
    let resting_width = cx.update(|_, cx| view.read(cx).chrome_bounds.borrow()["title-label"].size.width).unwrap();
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(0.));
        click(w, cx, toggle.center());
        assert!(!view.read(cx).format_bar);
        click(w, cx, action);
        assert!(view.read(cx).panel == Panel::Editor && view.read(cx).focus.is_focused(w));
        assert_eq!(view.read(cx).current.editor.state, before);
    })
    .unwrap();
    #[cfg(windows)]
    let hit = {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let result = native_mouse(cx, WM_NCHITTEST, action).await;
        assert_eq!(
            result, HTCAPTION as isize,
            "hidden actions should pass to drag"
        );
        result
    };

    pointer(cx, true).await;
    sample(view, cx, output, "02-enter");
    cx.update(|_, cx| {
        let alpha = view.read(cx).motion.sampled("format-toggle").unwrap();
        assert!((0. ..= 1.).contains(&alpha));
    }).unwrap();
    delay.timer(Duration::from_millis(35)).await;
    let entering = sample(view, cx, output, "03-entering");
    pointer(cx, false).await;
    let reversing = sample(view, cx, output, "04-reverse-exit");
    delay.timer(Duration::from_millis(25)).await;
    let leaving = sample(view, cx, output, "05-leaving");
    pointer(cx, true).await;
    sample(view, cx, output, "06-reverse-enter");
    delay.timer(Duration::from_millis(150)).await;
    assert_eq!(sample(view, cx, output, "07-inside"), 1.);
    cx.update(|_, cx| assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(1.))).unwrap();
    cx.update(|w, cx| {
        let v = view.read(cx);
        let bounds = v.chrome_bounds.borrow();
        let title = bounds["title-label"];
        assert!(title.size.width <= resting_width && title.right() <= bounds["notes-menu"].left());
        assert!(resting_width <= w.viewport_size().width * 0.52 + px(1.));
        assert_eq!(title.center().x, w.viewport_size().width / 2.);
    }).unwrap();
    if reduced {
        assert_eq!((entering, leaving), (1., 0.));
    } else {
        assert!(leaving <= reversing);
    }
    #[cfg(windows)]
    let hits = {
        use windows::Win32::UI::WindowsAndMessaging::*;
        native_mouse(cx, WM_NCMOUSEMOVE, title).await;
        cx.update(|w, cx| {
            draw(w, cx);
            assert_eq!(view.read(cx).motion.sampled("header-actions"), Some(1.));
            assert!(!w.is_window_active());
        })
        .unwrap();
        let mut results = vec![hit];
        for (at, expected) in [(action, HTCLIENT), (title, HTCAPTION), (close, HTCLIENT)] {
            let result = native_mouse(cx, WM_NCHITTEST, at).await;
            assert_eq!(result, expected as isize);
            results.push(result);
        }
        native_mouse(cx, WM_NCMOUSEMOVE, point(px(-1.), px(80.))).await;
        cx.update(|w, cx| {
            draw(w, cx);
            assert!(view.read(cx).chrome_bounds.borrow()["title-drag"].contains(&action));
        })
        .unwrap();
        results
    };
    pointer(cx, false).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    delay.timer(Duration::from_millis(115)).await;
    assert_eq!(sample(view, cx, output, "08-outside"), 0.);
    cx.update(|_, cx| assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(0.))).unwrap();

    cx.update(|w, cx| {
        assert!(!view.read(cx).motion.moving());
        key(w, cx, "tab", false);
        assert!(view.read(cx).header_focus[0].is_focused(w));
    })
    .unwrap();
    assert_eq!(sample(view, cx, output, "09-keyboard"), 1.);
    cx.update(|w, cx| {
        key(w, cx, "tab", false);
        assert!(view.read(cx).header_focus[1].is_focused(w));
        draw(w, cx);
        key(w, cx, "enter", false);
        w.dispatch_event(
            KeyUpEvent {
                keystroke: Keystroke {
                    key: "enter".into(),
                    ..Default::default()
                },
            }
            .to_platform_input(),
            cx,
        );
        assert!(view.read(cx).panel == Panel::Browse);
        draw(w, cx);
    })
    .unwrap();
    delay.timer(Duration::from_millis(190)).await;
    assert_eq!(sample(view, cx, output, "10-search"), 1.);
    cx.update(|_, cx| assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(0.))).unwrap();
    let (caret, scroll) = cx
        .update(|w, cx| {
            key(w, cx, "escape", false);
            let v = view.read(cx);
            assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
            assert_eq!(v.current.editor.state, before);
            let layout = v.current_layout(w).unwrap();
            let caret = layout.caret(before.selection.head).unwrap();
            let scroll = layout.scroll;
            draw(w, cx);
            for _ in 0..6 {
                if view.read(cx).footer_focus.is_focused(w) { break; }
                key(w, cx, "tab", false);
            }
            assert!(view.read(cx).footer_focus.is_focused(w));
            draw(w, cx);
            assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(1.));
            w.render_to_image().unwrap().save(output.join("10-keyboard-toggle.png")).unwrap();
            key(w, cx, "enter", false);
            assert!(view.read(cx).format_bar);
            key(w, cx, "escape", false);
            draw(w, cx);
            (caret, scroll)
        })
        .unwrap();
    delay.timer(Duration::from_millis(190)).await;
    sample(view, cx, output, "11-format-outside");
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.motion.sampled("format-toggle"), Some(0.));
        assert_eq!(v.motion.sampled("window-close"), Some(0.));
        click(w, cx, toggle.center());
        assert!(view.read(cx).format_bar);
    })
    .unwrap();
    pointer(cx, true).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    delay.timer(Duration::from_millis(145)).await;
    sample(view, cx, output, "11-format");
    let gap = cx
        .update(|w, cx| {
            let v = view.read(cx);
            assert_eq!(v.current.editor.state, before);
            let (gap, heading, gap_center) = {
                let bounds = v.chrome_bounds.borrow();
                let strip = bounds["format-strip"];
                assert_eq!(bounds["notes-format-toggle"], toggle);
                assert!(strip.left() > px(0.));
                assert!((strip.center().x - w.viewport_size().width / 2.).abs() <= px(1.));
                assert!(strip.contains(&bounds["format-heading"].center()));
                assert!(strip.contains(&bounds["format-task"].center()));
                let gap = toggle.left() - strip.right();
                assert!(
                    gap >= px(8.),
                    "pixel-snapped capsule gap: {gap:?}"
                );
                (
                    gap,
                    bounds["format-heading"].center(),
                    point(strip.right() + gap / 2., toggle.center().y),
                )
            };
            let layout = v.current_layout(w).unwrap();
            assert_eq!(layout.caret(before.selection.head).unwrap(), caret);
            assert_eq!(layout.scroll, scroll);
            click(w, cx, gap_center);
            assert!(view.read(cx).format_bar && view.read(cx).panel == Panel::Editor);
            assert_eq!(view.read(cx).current.editor.state, before, "clicking the gap must preserve the editor selection");
            click(w, cx, heading);
            assert!(view.read(cx).panel == Panel::Headings);
            assert_eq!(view.read(cx).current.editor.state, before, "opening headings must preserve the editor selection");
            draw(w, cx);
            key(w, cx, "escape", false);
            assert!(view.read(cx).panel == Panel::Editor && view.read(cx).focus.is_focused(w));
            assert_eq!(view.read(cx).current.editor.state, before, "closing headings must preserve the editor selection");
            draw(w, cx);
            click(w, cx, toggle.center());
            assert!(!view.read(cx).format_bar && view.read(cx).focus.is_focused(w));
            assert_eq!(view.read(cx).current.editor.state, before);
            draw(w, cx);
            gap
        })
        .unwrap();
    delay.timer(Duration::from_millis(120)).await;
    sample(view, cx, output, "12-format-collapsed");
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.motion.sampled("format-bar"), Some(0.));
        let layout = v.current_layout(w).unwrap();
        assert_eq!(layout.caret(before.selection.head).unwrap(), caret);
        assert_eq!(layout.scroll, scroll);
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: close,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    #[cfg(windows)]
    native_mouse(
        cx,
        windows::Win32::UI::WindowsAndMessaging::WM_CANCELMODE,
        close,
    )
    .await;
    #[cfg(not(windows))]
    pointer(cx, false).await;
    cx.update(|w, cx| {
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: close,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert!(
            view.read(cx).visible,
            "cancelled mouse press must not activate X"
        );
    })
    .unwrap();
    pointer(cx, true).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    delay.timer(Duration::from_millis(145)).await;
    cx.update(|w, cx| {
        draw(w, cx);
        click(w, cx, close);
        assert!(!view.read(cx).visible);
    })
    .unwrap();
    let mut receipt = serde_json::json!({
        "reduced": reduced, "enteringAlpha": entering, "leavingAlpha": leaving,
        "viewport": [viewport.width.as_f32(), viewport.height.as_f32()],
        "formatTrayGap": gap.as_f32(),
        "checks": ["hidden mouse pass-through", "enter/leave without activation", "motion reversal and idle", "Tab reveals and Enter opens search", "search preserves reverse selection", "T and collapse X share one fixed target; gap click does not activate a control", "heading target opens menu, Escape restores editor", "format expand/collapse preserves editor geometry", "cancelled press has no click; regular close hides"]
    });
    #[cfg(windows)]
    {
        receipt["wmNchitTest"] = serde_json::json!(hits);
        receipt["nativeNonclient"] = "caption motion leaves actions visible; resize-edge motion outside the client returns the action area to drag".into();
        receipt["pointerMethod"] =
            "owned hidden HWND WM_MOUSEMOVE/LEAVE (automatic leave from the parked system pointer suppressed by fixture), local GPUI keys/button dispatch".into();
    }
    #[cfg(not(windows))]
    {
        receipt["pointerMethod"] = "local GPUI dispatch; physical AppKit routing unverified".into();
    }
    std::fs::write(
        output.join("chrome-checks.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
}
