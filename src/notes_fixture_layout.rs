//! Owned hidden-window dispatch, with simulated platform input and composition callbacks.
use super::*;

fn key(w: &mut Window, cx: &mut App, key: &str, primary: bool) {
    w.dispatch_event(
        KeyDownEvent {
            keystroke: Keystroke {
                key: key.into(),
                modifiers: Modifiers {
                    control: primary && !cfg!(target_os = "macos"),
                    platform: primary && cfg!(target_os = "macos"),
                    ..Default::default()
                },
                ..Default::default()
            },
            is_held: false,
            prefer_character_input: false,
        }
        .to_platform_input(),
        cx,
    );
}
fn click(w: &mut Window, cx: &mut App, p: Point<Pixels>) {
    w.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position: p,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position: p,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}
fn draw(w: &mut Window, cx: &mut App) {
    w.refresh();
    let _ = w.draw(cx);
}
pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let mut checks = Vec::new();
    let initial = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                let end = v.current.editor.state.doc.byte_len();
                v.select(end, 0, w, cx);
                let before = v.current.editor.state.clone();
                v.panel(Panel::Format, w, cx);
                assert!(v.panel == Panel::Format && v.menu_focus.is_focused(w));
                assert_eq!(v.current.editor.state, before);
                before
            })
        })
        .unwrap();
    cx.update(|w, cx| {
        draw(w, cx);
        assert!(
            view.read(cx)
                .layout
                .as_ref()
                .is_some_and(|l| !l.geometry.is_empty())
        );
        w.render_to_image()
            .unwrap()
            .save(output.join("menu-selection.png"))
            .unwrap();
        key(w, cx, "escape", false);
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state, initial);
    })
    .unwrap();
    checks.push("open/menu geometry/Esc retain reverse selection and editor focus");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.panel(Panel::Format, w, cx));
        draw(w, cx);
        click(w, cx, point(px(24.), px(74.)));
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state, initial);
    })
    .unwrap();
    checks.push("outside click dismisses without replacing selection");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.panel(Panel::Format, w, cx));
        draw(w, cx);
        click(w, cx, point(px(374.), px(22.)));
        assert!(view.read(cx).panel == Panel::Editor);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("trigger toggles closed without reopening on mouse-up");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.panel(Panel::Format, w, cx));
        draw(w, cx);
        click(w, cx, point(px(188.), px(58.)));
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state.selection, initial.selection);
        assert_ne!(v.current.editor.state.doc, initial.doc);
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("mouse menu command formats the preserved range and restores editor focus");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.panel(Panel::Format, w, cx));
        draw(w, cx);
        key(w, cx, "down", false);
        assert_eq!(view.read(cx).menu_cursor, 1);
        key(w, cx, "enter", false);
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state.selection, initial.selection);
        assert_ne!(v.current.editor.state.doc, initial.doc);
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("arrow/Enter format uses saved range; one undo restores document and direction");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::Link, w, cx);
            assert!(v.panel == Panel::Link);
            assert_eq!(v.current.editor.state, initial);
            v.panel(Panel::Editor, w, cx);
            v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
            let composing = v.current.editor.state.clone();
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::Bold, w, cx);
            assert!(v.panel == Panel::Editor && v.current.editor.composing());
            assert_eq!(v.current.editor.state, composing);
            assert!(v.current.snapshot().is_err());
            v.replace_and_mark_text_in_range(None, "", None, w, cx);
            assert_eq!(v.current.editor.state, initial);
            v.current.editor.set_locked(true);
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::Bold, w, cx);
            assert_eq!(v.current.editor.state, initial);
            assert!(v.panel == Panel::Editor);
            v.current.editor.set_locked(false);
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::Bold, w, cx);
            v.save_now(cx);
        })
    })
    .unwrap();
    checks.push("link entry retains range; marked composition and edit lock reject menu mutation");
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.save_task.is_none() && !v.current.dirty()
            })
            .unwrap()
        {
            break;
        }
    }
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(!v.current.dirty());
        let restored = v.store.read(&v.current.envelope.note_id).unwrap();
        assert_eq!(restored.snapshot, v.current.editor.state);
        draw(w, cx);
    })
    .unwrap();
    checks.push("menu formatting saves and reloads the same document and reverse selection");
    cx.update(|w, _| {
        w.resize(size(px(320.), px(280.)));
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(160))
        .await;
    cx.update(|w, cx| {
        assert_eq!(w.viewport_size(), size(px(320.), px(280.)));
        view.update(cx, |v, cx| v.panel(Panel::Format, w, cx));
        draw(w, cx);
        key(w, cx, "end", false);
        draw(w, cx);
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(160))
        .await;
    cx.update(|w, cx| {
        draw(w, cx);
        assert_eq!(view.read(cx).menu_cursor, FormatAction::ALL.len() - 1);
        assert!(view.read(cx).menu_scroll.offset().y < px(0.));
        w.render_to_image()
            .unwrap()
            .save(output.join("menu-small.png"))
            .unwrap();
        key(w, cx, "escape", false);
        w.resize(size(px(400.), px(440.)));
        draw(w, cx);
    })
    .unwrap();
    checks.push("minimum window scrolls keyboard selection into view without shrinking menu rows");
    std::fs::write(output.join("layout-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "checks": checks, "input": "hidden GPUI dispatch and simulated native composition; no OS input",
        "humanUX": "NOT VERIFIED"
    })).unwrap()).unwrap();
}
