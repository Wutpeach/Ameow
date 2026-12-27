use super::{layout::draw, *};

// Samples the same hidden native window while approaching and leaving its last line.
pub(super) async fn capture(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let rapid = std::env::args().any(|arg| arg == "--notes-footer-rapid-reverse");
    let original = cx
        .update(|w, cx| {
            draw(w, cx);
            let v = view.read(cx);
            assert!(v.scroll.max_offset().y > px(160.));
            assert!(!v.format_bar);
            v.current.editor.state.clone()
        })
        .unwrap();
    let start = std::time::Instant::now();
    let mut samples = Vec::new();
    let mut rasters = Vec::new();
    let mut toggle_bounds = None;
    for frame in 0..100 {
        cx.update(|w, cx| {
            let delivered = pump_frame(w, cx);
            let changed = frame == 36 || frame == 66 || (rapid && (37..=40).contains(&frame));
            if changed {
                view.update(cx, |v, cx| v.footer_action(usize::MAX, w, cx));
            }
            let v = view.read(cx);
            let max = v.scroll.max_offset().y;
            let distance = if frame < 30 {
                120. - 4. * frame as f32
            } else if frame < 80 {
                0.
            } else {
                4. * (frame - 79) as f32
            };
            v.scroll.set_offset(point(px(0.), -max + px(distance)));
            draw(w, cx);
            let v = view.read(cx);
            assert_eq!(v.current.editor.state, original);
            if frame == 0 || frame == 35 || frame == 65 || frame == 99 {
                assert_eq!(v.format_bar, frame == 65);
            }
            let actual = v.scroll.offset().y.as_f32();
            let limit = v.scroll.max_offset().y.as_f32();
            let progress = v.motion.sampled("format-bar").unwrap();
            let count = v.motion.sampled("format-count").expect("rendered count opacity");
            let tools = v.motion.sampled("format-tools").expect("rendered tool opacity");
            assert!(count == 0. || tools == 0., "count and tools must never overlap");
            let toggle = v.chrome_bounds.borrow()["notes-format-toggle"];
            assert_eq!(*toggle_bounds.get_or_insert(toggle), toggle);
            if v.reduced {
                assert_eq!((count, tools), if v.format_bar { (0., 1.) } else { (1., 0.) });
            }
            samples.push(serde_json::json!({
                "frame": frame, "elapsedUs": start.elapsed().as_micros(),
                "offset": actual, "maxOffset": limit, "formatBar": v.format_bar,
                "targetChanged":changed,"progress":progress,"countAlpha":count,"toolsAlpha":tools,
                "frameCallbacksDelivered":delivered,"motionMoving":v.motion.moving()
            }));
            rasters.push((
                format!("footer-{frame:03}.png"),
                w.render_to_image().unwrap(),
            ));
        })
        .unwrap();
        if frame != 99 {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
        }
    }
    for (name, image) in rasters {
        image.save(output.join(name)).unwrap();
    }
    let reduced = cx.update(|_, cx| view.read(cx).reduced).unwrap();
    if !reduced {
        assert!(samples.iter().any(|s| s["countAlpha"].as_f64().is_some_and(|a| a > 0. && a < 1.)));
        assert!(samples.iter().any(|s| s["toolsAlpha"].as_f64().is_some_and(|a| a > 0. && a < 1.)));
        if rapid {
            assert!(samples.iter().filter(|s| s["targetChanged"] == true
                && s["progress"].as_f64().is_some_and(|p| p > 0. && p < 1.)).count() >= 2,
                "rapid reversal must occur during visible progress");
        }
    }
    std::fs::write(
        output.join("footer-timing.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"input":"fixture state changes, not system input",
            "nominalDelayMs":20, "rapidReversal":rapid,"reduced":reduced,"samples":samples}),
        )
        .unwrap(),
    )
    .unwrap();
}

pub(super) async fn hit(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.select(6, 0, w, cx);
            v.pointer_changed(true, false, cx);
            v.footer_action(usize::MAX, w, cx);
        });
        draw(w, cx);
        let scroll = view.read(cx).scroll.clone();
        assert!(scroll.max_offset().y > px(300.));
        scroll.set_offset(point(px(0.), px(-100.)));
        draw(w, cx);
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(190))
        .await;
    let (gap, before, offset) = cx
        .update(|w, cx| {
            pump_frame(w, cx);
            draw(w, cx);
            let v = view.read(cx);
            let bounds = v.chrome_bounds.borrow();
            let strip = bounds["format-strip"];
            let toggle = bounds["notes-format-toggle"];
            let gap = point((strip.right() + toggle.left()) / 2., toggle.center().y);
            assert!(toggle.left() - strip.right() >= px(8.));
            (gap, v.current.editor.state.clone(), v.scroll.offset().y)
        })
        .unwrap();
    cx.update(|w, cx| {
        super::layout::click(w, cx, gap);
        assert_eq!(
            view.read(cx).current.editor.state,
            before,
            "expanded footer gap click must preserve selection"
        );
        w.dispatch_event(
            ScrollEvent {
                position: gap,
                delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        pump_frame(w, cx);
        draw(w, cx);
        assert!(
            view.read(cx).scroll.offset().y < offset,
            "wheel over expanded gap must reach document"
        );
        assert_eq!(view.read(cx).current.editor.state, before);
        w.render_to_image()
            .unwrap()
            .save(output.join("expanded-gap-wheel.png"))
            .unwrap();
        view.update(cx, |v, cx| v.footer_action(usize::MAX, w, cx));
        draw(w, cx);
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(160))
        .await;
    cx.update(|w, cx| {
        pump_frame(w, cx);
        draw(w, cx);
        let expected = view.read(cx).current_layout(w).unwrap().hit(gap);
        let footer_focus = view.read(cx).footer_focus.clone();
        w.focus(&footer_focus, cx);
        super::layout::click(w, cx, gap);
        let v = view.read(cx);
        assert!(!v.format_bar);
        assert_eq!(v.current.editor.state.doc, before.doc);
        assert!(
            v.focus.is_focused(w),
            "collapsed empty footer must allow editor focus"
        );
        if let Some(expected) = expected {
            assert_eq!(v.current.editor.state.selection.head, expected);
            assert_eq!(v.current.editor.state.selection.anchor, expected);
        }
        std::fs::write(
            output.join("footer-hit.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "gap":[gap.x.as_f32(),gap.y.as_f32()], "scrollBefore":offset.as_f32(),
                "scrollAfter":v.scroll.offset().y.as_f32(), "collapsedEditorFocus":true,
                "collapsedHit":expected, "selection":v.current.editor.state.selection,
                "input":"GPUI event dispatch, not physical input"
            }))
            .unwrap(),
        )
        .unwrap();
    })
    .unwrap();
}

pub(super) async fn hover(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        let focus = view.read(cx).focus.clone();
        w.focus(&focus, cx);
        view.update(cx, |v, cx| v.pointer_changed(false, false, cx));
        draw(w, cx);
    })
    .unwrap();
    let start = std::time::Instant::now();
    let mut samples = Vec::new();
    let mut rasters = Vec::new();
    for frame in 0..110 {
        cx.update(|w, cx| {
            let delivered = pump_frame(w, cx);
            let inside = match frame {
                10 | 39 | 50 | 64 => Some(true),
                35 | 43 | 60 | 69 => Some(false),
                _ => None,
            };
            if let Some(inside) = inside {
                let position = if inside {
                    point(px(60.), px(100.))
                } else {
                    point(px(-20.), px(-20.))
                };
                w.dispatch_event(
                    MouseMoveEvent {
                        position,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                view.update(cx, |v, cx| v.pointer_changed(inside, false, cx));
            }
            if frame == 53 {
                let at = view.read(cx).chrome_bounds.borrow()["notes-format-toggle"].center();
                super::layout::click(w, cx, at);
            }
            if frame == 85 {
                let focus = view.read(cx).footer_focus.clone();
                w.focus(&focus, cx);
            }
            draw(w, cx);
            let v = view.read(cx);
            samples.push(
                serde_json::json!({"frame":frame,"elapsedUs":start.elapsed().as_micros(),
                "pointerInside":inside,"formatBar":v.format_bar,
                "toggleAlpha":v.motion.sampled("format-toggle"),
                "barAlpha":v.motion.sampled("format-bar"),
                "countAlpha":v.motion.sampled("format-count"),
                "footerFocused":v.footer_focus.is_focused(w),
                "frameCallbacksDelivered":delivered,"motionMoving":v.motion.moving()}),
            );
            rasters.push((
                format!("hover-{frame:03}.png"),
                w.render_to_image().unwrap(),
            ));
        })
        .unwrap();
        if frame != 109 {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
        }
    }
    for (name, image) in rasters {
        image.save(output.join(name)).unwrap();
    }
    std::fs::write(output.join("hover-timing.json"), serde_json::to_vec_pretty(
        &serde_json::json!({"input":"GPUI dispatch and fixture pointer state, not physical pointer",
            "nominalDelayMs":20,"samples":samples})
    ).unwrap()).unwrap();
}
