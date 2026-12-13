use super::{layout::draw, *};

const PROBE: &str = "Fold the paper along the pencil line.";

pub(super) fn seed(store: &Store) {
    let mut note = Envelope::blank();
    let mut editor = model::Editor::new(&note).unwrap();
    let text = format!(
        "A note from the workshop\n{PROBE}\nPut the small tools back by the window. Start with the shortest task so there is still time to check the rest.\n\n周末计划：先把桌子收好，再给窗边的植物浇水。\nCafé, a sketch, and a little time to think.\n\n{}",
        "Leave a clear next step. Use one line for each thing you want to keep.\n\n".repeat(7)
    );
    editor.replace(&text).unwrap();
    editor.select(0, 0).unwrap();
    note.snapshot = editor.state;
    note.revision = editor.revision;
    store.save(&note).unwrap();
}

pub(super) async fn capture(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let mut samples = Vec::new();
    let clock = std::time::Instant::now();
    for (frame, dy) in std::iter::once(0.)
        .chain(std::iter::repeat_n(-2., 39))
        .chain(std::iter::repeat_n(0., 7))
        .chain(std::iter::repeat_n(2., 39))
        .enumerate()
    {
        cx.update(|w, cx| {
            draw(w, cx);
            if dy != 0. {
                w.dispatch_event(ScrollEvent {
                    position: point(px(120.), px(92.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                }.to_platform_input(), cx);
                draw(w, cx);
            }
            let v = view.read(cx);
            let layout = v.current_layout(w).unwrap();
            let offset = layout.scroll.y.as_f32();
            assert!((offset + (frame.min(39) as i32 - (frame as i32 - 46).max(0)) as f32 * 2.).abs() < 0.1);
            let (probe, _) = layout.caret(v.current.editor.state.doc.plain().find(PROBE).unwrap()).unwrap();
            let byte = v.current.editor.state.doc.plain().find(PROBE).unwrap();
            let (id, original, _) = layout.document_caret(byte).unwrap();
            let scale = layout.scroll_lines.iter().find(|line| line.contains(id, original.y)).map_or(1., |line| line.scale);
            samples.push(serde_json::json!({"frame":frame,"elapsedMs":clock.elapsed().as_millis(),"scroll":offset,"probeY":probe.y.as_f32(),"probeScale":scale,"rows":layout.scroll_lines.len()}));
            w.render_to_image().unwrap().save(output.join(format!("scroll-{frame:03}.png"))).unwrap();
        }).unwrap();
        if frame != 85 {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
        }
    }
    std::fs::write(
        output.join("scroll-timing.json"),
        serde_json::to_vec_pretty(&samples).unwrap(),
    )
    .unwrap();
}

pub(super) fn editing(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        let v = view.read(cx);
        let original = v.current.editor.state.doc.clone();
        let plain = original.plain();
        let short = w.viewport_size().height <= px(160.);
        let top = plain.find(PROBE).unwrap();
        let wrap = plain.find("the shortest task").unwrap();
        let scroller = v.scroll.clone();
        let reduced = v.reduced;
        let focused = v.focus.is_focused(w);
        assert!(focused);
        scroller.set_offset(point(px(0.), px(-38.)));
        draw(w, cx);
        let v = view.read(cx);
        let layout = v.current_layout(w).unwrap();
        let (id, p, _) = layout.document_caret(top).unwrap();
        let line = layout.scroll_lines.iter().find(|line| line.contains(id, p.y));
        assert_eq!(line.is_none(), reduced);
        if short { assert!(layout.scroll_lines.len() <= 2); }
        let target = top + 16;
        let end = top + PROBE.len() - 2;
        let (at, h) = layout.caret(target).unwrap();
        let at = at + point(px(0.), h / 2.);
        assert_eq!(layout.hit(at), Some(target));
        w.dispatch_event(MouseDownEvent {
            button: MouseButton::Left, position: at, click_count: 1, ..Default::default()
        }.to_platform_input(), cx);
        assert_eq!(view.read(cx).current.editor.state.selection.head, target);
        assert!(view.read(cx).selecting);
        // Selection invalidates the live generation. A real render precedes the next input.
        draw(w, cx);
        draw(w, cx);
        let (at, h) = view.read(cx).current_layout(w).unwrap().caret(end).unwrap();
        let at = at + point(px(0.), h / 2.);
        w.dispatch_event(MouseMoveEvent {
            position: at, pressed_button: Some(MouseButton::Left), ..Default::default()
        }.to_platform_input(), cx);
        w.dispatch_event(MouseUpEvent {
            button: MouseButton::Left, position: at, click_count: 1, ..Default::default()
        }.to_platform_input(), cx);
        let selection = &view.read(cx).current.editor.state.selection;
        assert_eq!((selection.anchor, selection.head), (target, end));
        draw(w, cx);
        w.render_to_image().unwrap().save(output.join("selected.png")).unwrap();

        // Move the real caret to the wrapped paragraph. IME and slash retain its ordinary geometry.
        let insert = wrap + 4;
        view.update(cx, |v, cx| v.select(insert, insert, w, cx));
        draw(w, cx);
        scroller.set_offset(point(px(0.), px(-65.)));
        draw(w, cx);
        let layout = view.read(cx).current_layout(w).unwrap();
        let (_, p, _) = layout.document_caret(wrap + 4).unwrap();
        assert_eq!(layout.caret(wrap + 4).unwrap().0, p);
        view.update(cx, |v, cx| {
            let position = model::to_utf16(&plain, wrap + 4);
            let expected = v.bounds_for_range(position..position, Bounds::default(), w, cx).unwrap();
            assert_eq!(expected.origin, p);
            v.replace_and_mark_text_in_range(None, "拼", None, w, cx);
            assert!(v.current.editor.composing());
            v.replace_text_in_range(None, "", w, cx);
            assert!(!v.current.editor.composing());
            assert_eq!(v.current.editor.state.doc, original);
            v.replace_text_in_range(None, "/", w, cx);
        });
        draw(w, cx);
        let v = view.read(cx);
        let context = v.slash.as_ref().unwrap();
        let byte = v.current.editor.bookmarked(context.bookmark).unwrap().range().start;
        let (_, p, _) = v.current_layout(w).unwrap().document_caret(byte).unwrap();
        assert_eq!(context.anchor.unwrap().0, p);
        std::fs::write(output.join("scroll-editing.json"), serde_json::to_vec_pretty(
            &serde_json::json!({"reduced":reduced,"focused":focused,"clickByte":target,"drag":[target,end],"composingAndCancel":true,"wrappedCaret":true,"slashAnchor":v.slash.is_some()})
        ).unwrap()).unwrap();
    }).unwrap();
}
