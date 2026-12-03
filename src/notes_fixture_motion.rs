//! Finite native frames. Captures actual elapsed time rather than claiming display FPS.
use super::*;

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let frames = output.join("frames");
    std::fs::create_dir_all(&frames).unwrap();
    let before = cx
        .update(|_, cx| view.read(cx).current.editor.state.clone())
        .unwrap();
    let start = std::time::Instant::now();
    let mut receipt = Vec::new();
    for frame in 0..48 {
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
        let event = match frame {
            2 => "Aa open",
            3 => "Aa close",
            4 => "Aa reverse open",
            13 => "Actions open",
            15 => "Actions close",
            16 => "Actions reverse open",
            25 => "Search replaces actions",
            35 => "Search closes",
            44 => "Hide",
            _ => "frame",
        };
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                match frame {
                    2 | 4 => v.format_bar = true,
                    3 => v.format_bar = false,
                    13 | 16 => v.panel(Panel::Format, w, cx),
                    15 | 35 => v.panel(Panel::Editor, w, cx),
                    25 => v.panel(Panel::Browse, w, cx),
                    44 => v.hide(w, cx),
                    _ => {}
                }
                cx.notify();
            });
            w.refresh();
            let _ = w.draw(cx);
            w.render_to_image()
                .unwrap()
                .save(frames.join(format!("{frame:03}.png")))
                .unwrap();
            let v = view.read(cx);
            assert_eq!(v.current.editor.state, before);
            receipt.push(serde_json::json!({
                "frame":frame,"elapsedMs":start.elapsed().as_millis(),"event":event,
                "formatBar":v.format_bar,"barAlpha":v.motion.sampled("format-bar"),
                "queryAlpha":v.motion.sampled("query-panel"),
                "moving":v.motion.moving(),"visible":v.visible,"reduced":v.reduced,
            }));
            if matches!(frame, 12 | 24 | 34 | 43 | 47) {
                assert!(!v.motion.moving());
            }
            if frame == 0 {
                std::fs::write(
                    output.join("before-motion.json"),
                    serde_json::to_vec_pretty(&v.workspace).unwrap(),
                )
                .unwrap();
            }
            if frame >= 44 {
                assert!(!v.visible && !v.focus.is_focused(w));
            }
        })
        .unwrap();
    }
    std::fs::write(
        output.join("motion-frames.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
}
