use super::{layout::draw, *};
use std::time::Instant;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
};

async fn wheel(cx: &mut AsyncWindowContext, delta: i16) {
    let hwnd = cx.update(|w, _| native::handle(w).0 as usize).unwrap();
    cx.background_executor()
        .spawn(async move {
            let hwnd = HWND(hwnd as *mut _);
            unsafe {
                let scale = GetDpiForWindow(hwnd) as f32 / 96.;
                let mut p = POINT {
                    x: (120. * scale) as i32,
                    y: (85. * scale) as i32,
                };
                assert!(ClientToScreen(hwnd, &mut p).as_bool());
                let at = LPARAM(((p.x & 0xffff) | ((p.y & 0xffff) << 16)) as isize);
                let ticks = WPARAM((delta as u16 as usize) << 16);
                assert_ne!(
                    SendMessageTimeoutW(
                        hwnd,
                        WM_MOUSEWHEEL,
                        ticks,
                        at,
                        SMTO_ABORTIFHUNG,
                        2000,
                        None
                    )
                    .0,
                    0
                );
            }
        })
        .await;
}

fn present(w: &mut Window, cx: &mut App) {
    w.simulate_next_frame(cx);
    draw(w, cx);
}

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    root: &std::path::Path,
    case: &str,
) {
    if case == "edges" {
        edges(view, cx, root);
        return;
    }
    let raster = case == "raster";
    let background = unsafe { GetForegroundWindow() }.0 as usize;
    let image_byte = cx
        .update(|w, cx| {
            present(w, cx);
            assert!(view.read(cx).scroll.max_offset().y > px(300.));
            view.read(cx)
                .current
                .editor
                .state
                .doc
                .plain()
                .find("Fold the paper")
                .unwrap()
        })
        .unwrap();
    let mut series = Vec::new();
    let mut images = Vec::new();
    let original_note = cx
        .update(|_, cx| view.read(cx).current.envelope.note_id.clone())
        .unwrap();
    let cases: &[&str] = if raster {
        &["single", "back"]
    } else {
        &[
            "single",
            "burst",
            "reverse",
            "pixels",
            "fractional",
            "top",
            "bottom",
            "panel",
            "switch",
            "resize",
            "click",
            "typing",
            "collapse",
        ]
    };
    for &name in cases {
        let mut samples = Vec::new();
        let mut inputs = Vec::new();
        let (start, max) = cx
            .update(|w, cx| {
                let s = view.read(cx).scroll.clone();
                let max = s.max_offset().y;
                let y = match name {
                    "back" => px(-66.),
                    "bottom" => -max + px(7.),
                    "burst" | "reverse" | "pixels" | "fractional" | "panel" | "switch"
                    | "resize" | "click" | "typing" | "collapse" => px(-120.),
                    _ => px(0.),
                };
                s.set_offset(point(px(0.), y));
                present(w, cx);
                if raster {
                    images.push((name, 0, w.render_to_image().unwrap()));
                }
                (y.as_f32(), max.as_f32())
            })
            .unwrap();
        let fired = Instant::now();
        let mut action = 0;
        let first = if matches!(name, "top" | "back") {
            120
        } else if name == "fractional" {
            -15
        } else {
            -120
        };
        wheel(cx, first).await;
        inputs.push((0, format!("WM_MOUSEWHEEL {first}")));
        for index in 1..=28 {
            let time = fired.elapsed().as_millis();
            if time >= 32 && action == 0 {
                action = 1;
                match name {
                    "burst" => {
                        inputs.push((time, "WM_MOUSEWHEEL -120".into()));
                        wheel(cx, -120).await;
                    }
                    "reverse" => {
                        inputs.push((time, "WM_MOUSEWHEEL +120".into()));
                        wheel(cx, 120).await;
                    }
                    "pixels" => {
                        inputs.push((time, "GPUI Pixels +11".into()));
                        cx.update(|w, cx| {
                            w.dispatch_event(
                                ScrollEvent {
                                    position: point(px(120.), px(85.)),
                                    delta: ScrollDelta::Pixels(point(px(0.), px(11.))),
                                    ..Default::default()
                                }
                                .to_platform_input(),
                                cx,
                            );
                        })
                        .unwrap();
                    }
                    "panel" => {
                        inputs.push((time, "Browse".into()));
                        cx.update(|w, cx| view.update(cx, |v, cx| v.panel(Panel::Browse, w, cx)))
                            .unwrap();
                    }
                    "switch" => {
                        inputs.push((time, "Switch note".into()));
                        cx.update(|w, cx| {
                            view.update(cx, |v, cx| {
                                v.request_switch(SwitchRequest::New, w, cx);
                            })
                        })
                        .unwrap();
                    }
                    "resize" => {
                        inputs.push((time, "Resize".into()));
                        cx.update(|w, cx| native::resize_quiet(w, size(px(360.), px(410.)), cx))
                            .unwrap();
                    }
                    "click" => {
                        inputs.push((time, "Click text".into()));
                        cx.update(|w, cx| super::layout::click(w, cx, point(px(121.), px(90.))))
                            .unwrap();
                    }
                    "typing" => {
                        inputs.push((time, "Insert text".into()));
                        cx.update(|w, cx| {
                            view.update(cx, |v, cx| {
                                v.replace_text_in_range(None, "Example ", w, cx)
                            })
                        })
                        .unwrap();
                    }
                    "collapse" => {
                        inputs.push((time, "Collapse formatting".into()));
                        cx.update(|w, cx| {
                            view.update(cx, |v, cx| {
                                v.format_bar = true;
                                v.footer_action(v.footer_count() - 1, w, cx);
                                assert!(!v.format_bar);
                            })
                        })
                        .unwrap();
                    }
                    _ => {}
                }
            }
            if time >= 65 && action == 1 && name == "burst" {
                action = 2;
                inputs.push((time, "WM_MOUSEWHEEL -120".into()));
                wheel(cx, -120).await;
            }
            cx.update(|w, cx| {
                present(w, cx);
                let v = view.read(cx);
                let scroll = v.scroll.offset().y.as_f32();
                let probe = v.current_layout(w).and_then(|l| {
                    let (id, p, _) = l.document_caret(image_byte)?;
                    let scale = l.scroll_lines.iter().find(|line| line.contains(id, p.y)).map_or(1., |line| line.scale);
                    Some((p.y.as_f32(), scale))
                });
                samples.push(serde_json::json!({"ms":fired.elapsed().as_micros() as f64 / 1000.,"y":scroll,"probe":probe,"wheelPending":v.wheel_motion.is_some()}));
                if raster { images.push((name, index, w.render_to_image().unwrap())); }
            }).unwrap();
            cx.background_executor()
                .timer(Duration::from_millis(9))
                .await;
        }
        let switch = if name == "switch" {
            Some(
                cx.update(|w, cx| {
                    let v = view.read(cx);
                    assert_ne!(v.current.envelope.note_id, original_note);
                    assert_eq!(v.current.editor.state.doc.byte_len(), 0);
                    assert_eq!(v.scroll.offset().y, px(0.));
                    let saved = v.others[&original_note].envelope.scroll;
                    view.update(cx, |v, cx| v.switch(original_note.clone(), w, cx));
                    present(w, cx);
                    let restored = view.read(cx).scroll.offset().y.as_f32();
                    assert!((saved - restored).abs() <= 0.01);
                    serde_json::json!({"newNoteScroll":0,"saved":saved,"restored":restored})
                })
                .unwrap(),
            )
        } else {
            None
        };
        series.push(serde_json::json!({"case":name,"start":start,"max":max,"inputs":inputs,"frames":samples,"switch":switch}));
        if name == "panel" {
            cx.update(|w, cx| view.update(cx, |v, cx| v.panel(Panel::Editor, w, cx)))
                .unwrap();
        }
    }
    assert_eq!(unsafe { GetForegroundWindow() }.0 as usize, background);
    std::fs::write(
        root.join("wheel.json"),
        serde_json::to_vec_pretty(&series).unwrap(),
    )
    .unwrap();
    cx.background_executor()
        .spawn({
            let root = root.to_path_buf();
            async move {
                for (name, ix, image) in images {
                    image
                        .save(root.join(format!("{name}-{ix:02}.png")))
                        .unwrap();
                }
            }
        })
        .await;
}

fn edges(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, root: &std::path::Path) {
    cx.update(|w, cx| {
        present(w, cx);
        let scroll = view.read(cx).scroll.clone();
        let max = scroll.max_offset().y;
        assert!(max > px(300.));
        let mut frames = Vec::new();
        for (name, y) in [
            ("top", px(0.)),
            ("offset32", px(-32.)),
            ("offset54", px(-54.)),
            ("before-end", -max + px(24.)),
            ("end", -max),
            ("return54", px(-54.)),
            ("return-top", px(0.)),
        ] {
            scroll.set_offset(point(px(0.), y));
            let start = Instant::now();
            present(w, cx);
            let cold_ms = start.elapsed().as_secs_f64() * 1000.;
            let counts = view.read(cx).scroll_blur.counts();
            let start = Instant::now();
            present(w, cx);
            let repeated_ms = start.elapsed().as_secs_f64() * 1000.;
            assert_eq!(view.read(cx).scroll_blur.counts(), counts);
            let queued = w.simulate_next_frame(cx);
            assert_eq!(view.read(cx).scroll.offset().y, y);
            assert!(!view.read(cx).motion.moving());
            assert!(view.read(cx).wheel_motion.is_none());
            let raster = w.render_to_image().unwrap();
            frames.push((
                name,
                raster,
                serde_json::json!({"frame":name,"offset":y.as_f32(),"cache":counts,
                "firstDrawMs":cold_ms,"repeatedDrawMs":repeated_ms,"nextFrameCallbacks":queued}),
            ));
        }
        assert_eq!(frames[2].1, frames[5].1);
        assert_eq!(frames[0].1, frames[6].1);
        let timing = frames.iter().map(|(_, _, data)| data).collect::<Vec<_>>();
        std::fs::write(
            root.join("edges.json"),
            serde_json::to_vec_pretty(&timing).unwrap(),
        )
        .unwrap();
        for (name, raster, _) in frames {
            raster.save(root.join(format!("{name}.png"))).unwrap();
        }
    })
    .unwrap();
}
