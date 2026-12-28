use super::*;
use crate::notes_window::chrome::FOOTER_HEIGHT;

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
fn click(w: &mut Window, cx: &mut App, position: Point<Pixels>) {
    w.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    w.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}
fn type_text(v: &mut NotesWindow, text: &str, w: &mut Window, cx: &mut Context<NotesWindow>) {
    for ch in text.chars() {
        v.replace_text_in_range(None, &ch.to_string(), w, cx);
    }
}
fn reset(v: &mut NotesWindow, text: &str, w: &mut Window, cx: &mut Context<NotesWindow>) {
    v.panel(Panel::Editor, w, cx);
    v.current
        .editor
        .select(0, v.current.editor.state.doc.byte_len())
        .unwrap();
    v.current.editor.replace(text).unwrap();
    v.current.editor.block_kind(BlockKind::Paragraph).unwrap();
    v.current.editor.state.typing_marks = model::Marks::default();
    v.last_composition_cancel = None;
    window_focus(v, w, cx);
    v.changed("fixture_reset", Ok(()), w, cx);
}
async fn draw(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(35))
        .await;
    cx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
}
async fn draw_requested(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(35))
        .await;
    cx.update(|w, cx| {
        let _ = w.draw(cx);
    })
    .unwrap();
}
fn slash_anchor_current(v: &NotesWindow, w: &Window) -> bool {
    let Some(context) = v.slash.as_ref() else {
        return false;
    };
    let Some(selection) = v.current.editor.bookmarked(context.bookmark) else {
        return false;
    };
    let Some(anchor) = v
        .current_layout(w)
        .and_then(|layout| layout.caret(selection.range().start))
    else {
        return false;
    };
    context.anchor == Some(anchor)
        && v.chrome_bounds
            .borrow()
            .get("slash-render-anchor")
            .is_some_and(|render| render.origin == anchor.0 && render.size.height == anchor.1)
}
fn assert_slash_geometry(v: &NotesWindow, w: &mut Window, stage: &str) {
    use std::io::Write;
    let bounds = v.chrome_bounds.borrow();
    let viewport = v.menu_scroll.bounds();
    let menu = Bounds::from_corners(
        viewport.origin - point(px(1.), px(1.)),
        viewport.bottom_right() + point(px(1.), px(1.)),
    );
    let index = v.slash.as_ref().unwrap().selected;
    let mut selected = v
        .menu_scroll
        .bounds_for_item(index)
        .expect("native scroll child bounds");
    selected.origin += v.menu_scroll.offset();
    let caret = v
        .current_layout(w)
        .and_then(|l| l.caret(v.current.editor.state.selection.head));
    let rect = |b: Bounds<Pixels>| {
        [
            f32::from(b.left()),
            f32::from(b.top()),
            f32::from(b.size.width),
            f32::from(b.size.height),
        ]
    };
    let diagnostic = serde_json::json!({
        "stage":stage,"menu":rect(menu),"scrollViewport":rect(viewport),"selected":rect(selected),
        "frameProbe":bounds.get("slash-menu").copied().map(rect),
        "contentProbe":bounds.get("slash-content-probe").copied().map(rect),
        "selectedProbe":bounds.get("slash-selected").copied().map(rect),
        "root":bounds.get("root").copied().map(rect),
        "overlay":bounds.get("slash-overlay").copied().map(rect),
        "requestedMenu":bounds.get("slash-requested").copied().map(rect),
        "renderAnchor":bounds.get("slash-render-anchor").copied().map(rect),
        "viewport":[f32::from(w.viewport_size().width),f32::from(w.viewport_size().height)],
        "generation":v.current.editor.generation,
        "layout":v.layout.as_ref().map(|l|serde_json::json!({"generation":l.generation,"viewport":[f32::from(l.viewport.width),f32::from(l.viewport.height)],"scroll":[f32::from(l.scroll.x),f32::from(l.scroll.y)]})),
        "caret":caret.map(|(point,line)|[f32::from(point.x),f32::from(point.y),f32::from(line)]),
        "anchor":v.slash.as_ref().and_then(|s|s.anchor).map(|(point,line)|[f32::from(point.x),f32::from(point.y),f32::from(line)]),
        "filter":v.slash.as_ref().map(|s|s.filter.as_str()),
        "selection":v.current.editor.state.selection,
        "scroll":[f32::from(v.scroll.offset().x),f32::from(v.scroll.offset().y)],
        "menuScroll":[f32::from(v.menu_scroll.offset().x),f32::from(v.menu_scroll.offset().y)],
        "moving":v.motion.moving(),"reduced":v.reduced,"renderAnchorMatchesGeometry":slash_anchor_current(v,w),
    });
    drop(bounds);
    let path = v.store.root.join("slash-geometry.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "{diagnostic}").unwrap();
    let failure = menu.left() < px(0.)
        || menu.right() > w.viewport_size().width
        || menu.top() < px(44.)
        || menu.bottom() > w.viewport_size().height - px(FOOTER_HEIGHT + 4.)
        || menu.size.height > px(188.)
        || !slash_anchor_current(v, w)
        || caret.is_none_or(|(point, line)| {
            !(menu.bottom() <= point.y - px(4.) || menu.top() >= point.y + line + px(4.))
        })
        || selected.top() < viewport.top()
        || selected.bottom() > viewport.bottom()
        || selected.left() < viewport.left()
        || selected.right() > viewport.right();
    if failure {
        eprintln!("slash geometry failure {diagnostic}");
        w.render_to_image()
            .unwrap()
            .save(v.store.root.join(format!("slash-geometry-{stage}.png")))
            .unwrap();
    }
    let (caret, line) = caret.expect("current native caret geometry; see slash-geometry.jsonl");
    assert!(menu.left() >= px(0.) && menu.right() <= w.viewport_size().width);
    assert!(menu.top() >= px(44.) && menu.bottom() <= w.viewport_size().height - px(FOOTER_HEIGHT + 4.));
    assert!(menu.size.height <= px(188.));
    assert!(
        slash_anchor_current(v, w),
        "slash render anchor does not match current native geometry"
    );
    assert!(
        menu.bottom() <= caret.y - px(4.) || menu.top() >= caret.y + line + px(4.),
        "slash menu overlaps the current caret line"
    );
    assert!(
        selected.top() >= viewport.top()
            && selected.bottom() <= viewport.bottom()
            && selected.left() >= viewport.left()
            && selected.right() <= viewport.right(),
        "selected slash command is clipped"
    );
}
pub(super) async fn scene(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, scene: &str) {
    if scene == "slash-count-reopen" {
        cx.update(|w, cx| view.update(cx, |v, cx| {
            assert_eq!(v.current.editor.state.doc.plain(), "é 中🙂 /bo");
            assert_eq!(v.character_count(), 8);
            assert!(v.slash.is_none());
            window_focus(v, w, cx);
        })).unwrap();
        return;
    }
    if !matches!(
        scene,
        "slash" | "slash-filtered" | "slash-bottom" | "image-actions" | "empty-actions"
    ) {
        return;
    }
    cx.update(|w, cx| {
        view.update(cx, |v, cx| match scene {
            "slash" | "slash-filtered" | "slash-bottom" => {
                let text = v.language.text(
                    "随手记下一个想法\n让下一步更清楚。\n",
                    "Keep an idea close\nMake the next step clear.\n",
                );
                if scene == "slash-bottom" {
                    let text = (1..=18)
                        .map(|i| {
                            format!(
                                "{} {i}\n",
                                v.language.text("随手记下一个想法", "Keep an idea close")
                            )
                        })
                        .collect::<String>();
                    reset(v, &text, w, cx);
                } else {
                    reset(v, text, w, cx);
                }
                type_text(
                    v,
                    if scene == "slash-filtered" {
                        "/heading"
                    } else {
                        "/"
                    },
                    w,
                    cx,
                );
                assert!(v.slash.is_some() && v.focus.is_focused(w));
            }
            "image-actions" => {
                let position = v
                    .current
                    .editor
                    .state
                    .doc
                    .leaves()
                    .iter()
                    .find_map(|(block, base)| {
                        let mut offset = *base;
                        for inline in &block.content {
                            if matches!(inline, Inline::Image { .. }) {
                                return Some(offset);
                            }
                            offset += inline.len();
                        }
                        None
                    })
                    .expect(
                        "image-actions requires the seeded real image in an isolated fixture root",
                    );
                v.select(position, position + model::OBJECT.len_utf8(), w, cx);
                assert!(v.selected_image().is_some());
                v.panel(Panel::Format, w, cx);
                let query = v.language.text("所选图片", "selected image");
                v.field.update(cx, |f, cx| f.set_value(query, w, cx));
            }
            "empty-actions" => {
                reset(v, "", w, cx);
                v.panel(Panel::Format, w, cx);
                let query = v.language.text("导出", "export");
                v.field.update(cx, |f, cx| f.set_value(query, w, cx));
                assert!(
                    !v.format_enabled(FormatAction::ExportText)
                        && !v.format_enabled(FormatAction::ExportMarkdown)
                );
            }
            _ => unreachable!(),
        })
    })
    .unwrap();
    let mut settled = 0;
    for _ in 0..30 {
        draw_requested(cx).await;
        let ready = cx
            .update(|w, cx| {
                let v = view.read(cx);
                !v.motion.moving()
                    && (!v.native_menus() || v.popup_kind().is_none() || v.fixture_popup().is_some())
                    && (!scene.starts_with("slash") || slash_anchor_current(v, w))
            })
            .unwrap();
        settled = if ready { settled + 1 } else { 0 };
        if settled >= 2 {
            if matches!(scene, "image-actions" | "empty-actions") {
                cx.update(|_, cx| {
                    let v = view.read(cx);
                    let bounds = v.chrome_bounds.borrow();
                    let results = bounds["query-results"];
                    let first = bounds["query-first-action"];
                    let last = bounds["query-last-action"];
                    assert!(first.top() >= results.top() && last.bottom() <= results.bottom());
                })
                .unwrap();
            }
            if scene.starts_with("slash") {
                cx.update(|w, cx| {
                    let v = view.read(cx);
                    assert_slash_geometry(v, w, scene);
                })
                .unwrap();
            }
            return;
        }
    }
    if scene.starts_with("slash") {
        cx.update(|w, cx| assert_slash_geometry(view.read(cx), w, scene))
            .unwrap();
    }
    panic!("Notes scene did not settle: {scene}");
}
fn capture_slash_copy(
    view: &Entity<NotesWindow>,
    w: &mut Window,
    cx: &mut App,
    output: &std::path::Path,
    name: &str,
) {
    w.render_to_image().unwrap().save(output.join(format!("{name}.png"))).unwrap();
    let popup = view.read(cx).fixture_popup().expect("native slash window");
    assert!(view.read(cx).focus.is_focused(w));
    let (parent, _, _) = native::popup_space(w, cx).unwrap();
    let (anchor, line) = view.read(cx).slash.as_ref().unwrap().anchor.unwrap();
    popup.update(cx, |_, w, cx| {
        super::layout::draw(w, cx);
        let (at, _, _) = native::popup_space(w, cx).unwrap();
        assert!(at.y >= parent.y + anchor.y + line || at.y + w.viewport_size().height <= parent.y + anchor.y);
        w.render_to_image().unwrap().save(output.join(format!("{name}-menu.png"))).unwrap();
    }).unwrap();
}

pub(super) async fn slash_copy(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    for (name, text, heading, bold) in [
        ("blank", Some(""), false, false),
        ("sample", None, false, true),
        ("bold", Some(""), false, true),
        ("heading", Some("Title "), true, false),
        ("heading-wrap", Some("Heading near the right edge before a command "), true, false),
    ] {
        let literal_count = cx.update(|w, cx| view.update(cx, |v, cx| {
            if let Some(text) = text {
                reset(v, text, w, cx);
                if bold { v.current.editor.toggle(Mark::Bold).unwrap(); }
            } else {
                v.panel(Panel::Editor, w, cx);
                let end = v.current.editor.state.doc.blocks[0].len();
                v.select(end, end, w, cx);
                type_text(v, " ", w, cx);
            }
            if heading {
                v.current.editor.block_kind(BlockKind::Heading { level: 2 }).unwrap();
            }
            assert_eq!(v.current.editor.state.typing_marks.bold, bold);
            let literal_count = v.character_count();
            type_text(v, "/", w, cx);
            assert!(v.slash.is_some());
            assert_eq!(v.character_count(), literal_count);
            literal_count
        })).unwrap();
        for _ in 0..4 { draw(cx).await; }
        cx.update(|w, cx| capture_slash_copy(view, w, cx, output, &format!("{name}-slash"))).unwrap();
        cx.update(|w, cx| view.update(cx, |v, cx| {
            type_text(v, "bo", w, cx);
            assert_eq!(v.slash.as_ref().unwrap().filter, "bo");
            let head = v.current.editor.state.selection.head;
            assert_eq!(v.current.editor.state.doc.plain()[head - 3..head], *"/bo");
            assert_eq!(v.current.editor.state.typing_marks.bold, bold);
            assert_eq!(v.character_count(), literal_count);
        })).unwrap();
        for _ in 0..3 { draw(cx).await; }
        cx.update(|w, cx| {
            capture_slash_copy(view, w, cx, output, &format!("{name}-filter"));
            let v = view.read(cx);
            let end = v.current.editor.state.selection.head;
            let layout = v.current_layout(w).unwrap();
            for index in end - 3..=end {
                let (at, height) = layout.caret(index).unwrap();
                assert_eq!(layout.hit(at + point(px(0.), height / 2.)), Some(index));
            }
            let before = v.current.editor.state.clone();
            let history = v.current.editor.history_len();
            key(w, cx, "escape", false);
            let v = view.read(cx);
            assert!(v.slash.is_none());
            assert_eq!(v.current.editor.state, before);
            assert_eq!(v.current.editor.history_len(), history);
            view.update(cx, |v, _| assert_eq!(v.character_count(), literal_count + 3));
        }).unwrap();
        for _ in 0..3 { draw(cx).await; }
        cx.update(|w, _| w.render_to_image().unwrap().save(output.join(format!("{name}-literal.png"))).unwrap()).unwrap();
        if name == "blank" {
            cx.update(|w, cx| view.update(cx, |v, cx| {
                reset(v, "随手记下一个想法\n中文、emoji 🙂 与 é 都在同一篇笔记里。", w, cx);
                let end = v.current.editor.state.doc.blocks[0].len();
                v.select(0, end, w, cx);
                v.current.editor.toggle(Mark::Bold).unwrap();
                v.select(end, end, w, cx);
            })).unwrap();
        }
    }
    cx.update(|w, cx| view.update(cx, |v, cx| {
        reset(v, "", w, cx);
        type_text(v, "/heading", w, cx);
        v.slash.as_mut().unwrap().selected = 1;
        v.confirm_slash(w, cx);
        assert_eq!(v.current.editor.state.doc.blocks[0].kind, BlockKind::Heading { level: 2 });
        assert_eq!(v.current.editor.state.doc.plain(), "");
        assert_eq!(v.character_count(), 0);
    })).unwrap();
    for _ in 0..4 { draw(cx).await; }
    cx.update(|w, _| w.render_to_image().unwrap().save(output.join("empty-heading.png")).unwrap()).unwrap();
    cx.update(|w, cx| view.update(cx, |v, cx| {
        type_text(v, "/", w, cx);
        v.replace_and_mark_text_in_range(None, "行内", None, w, cx);
        assert_eq!(v.character_count(), 0);
        v.replace_text_in_range(None, "", w, cx);
        assert_eq!(v.character_count(), 0);
        v.cancel_slash();
        assert_eq!(v.character_count(), 1);
    })).unwrap();
    draw(cx).await;
    cx.update(|w, _| w.render_to_image().unwrap().save(output.join("one-character.png")).unwrap()).unwrap();
    cx.update(|w, cx| view.update(cx, |v, cx| {
        reset(v, "e", w, cx);
        v.current.editor.toggle(Mark::Bold).unwrap();
        v.replace_text_in_range(None, "\u{301}", w, cx);
        assert_eq!(v.character_count(), 1);
        v.replace_text_in_range(None, " 中🙂\n", w, cx);
        let asset = v.store.import_bytes(&v.current.envelope.note_id,
            include_bytes!("../tests/fixtures/notes/image.png")).unwrap();
        v.current.editor.insert_image(asset, "Fixture image label".into()).unwrap();
        assert_eq!(v.character_count(), 4);
        v.select(0, "é".len(), w, cx);
        v.replace_and_mark_text_in_range(None, "拼音组合", None, w, cx);
        assert!(v.current.editor.composing());
        assert_eq!(v.character_count(), 4);
        v.replace_text_in_range(None, "", w, cx);
        assert_eq!(v.character_count(), 4);
        v.replace_and_mark_text_in_range(None, "中文", None, w, cx);
        v.unmark_text(w, cx);
        assert_eq!(v.character_count(), 5);
        v.current.editor.undo().unwrap();
        assert_eq!(v.character_count(), 4);
        reset(v, "", w, cx);
        assert_eq!(v.character_count(), 0);
        type_text(v, "é 中🙂 /bo", w, cx);
        assert_eq!(v.character_count(), 5);
        v.cancel_slash();
        assert_eq!(v.character_count(), 8);
        v.save_now(cx);
    })).unwrap();
    super::layout::saved(view, cx).await;
    cx.update(|w, cx| {
        let focus = view.read(cx).footer_focus.clone();
        w.focus(&focus, cx);
        key(w, cx, "enter", false);
        assert!(view.read(cx).format_bar);
    }).unwrap();
    for _ in 0..6 { draw(cx).await; }
    cx.update(|w, cx| {
        w.render_to_image().unwrap().save(output.join("format-expanded.png")).unwrap();
        view.update(cx, |v, cx| v.footer_action(v.footer_count() - 1, w, cx));
    }).unwrap();
    for _ in 0..4 { draw(cx).await; }
    let original = cx.update(|w, cx| view.update(cx, |v, cx| {
        let original = v.current.envelope.note_id.clone();
        v.new_note(w, cx);
        assert_eq!(v.character_count(), 0);
        original
    })).unwrap();
    super::layout::saved(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        v.switch(original, w, cx);
        assert_eq!(v.character_count(), 8);
        v.save_now(cx);
    })).unwrap();
    super::layout::saved(view, cx).await;
    std::fs::write(output.join("slash-and-count-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "cases": ["new note, inherited bold, explicit bold and heading; slash and filter retain model marks",
            "native popup outside caret line; Escape retains snapshot and undo history",
            "heading command replaces trigger and placeholder does not count",
            "across marks: decomposed accent, Chinese, emoji and spaces count; line break and image do not",
            "IME staging and cancellation stay at committed count, including during a slash trigger; commit and undo update",
            "clear, literal slash, new note, switch back and save update count; expanding formatting takes the count's place"],
        "physicalInput": false
    })).unwrap()).unwrap();
}

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let mut checks = Vec::new();
    let history = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                reset(v, "", w, cx);
                type_text(v, "/image", w, cx);
                let target = v.image_target();
                v.start_import(
                    target,
                    Import::Bytes(include_bytes!("../tests/fixtures/notes/image.png").to_vec()),
                    w,
                    cx,
                );
                type_text(v, "next", w, cx);
                assert!(v.imports > 0 && !v.current.editor.is_locked());
                assert_eq!(v.current.editor.state.doc.plain(), "/imagenext");
                v.current.editor.history_len().0
            })
        })
        .unwrap();
    for _ in 0..60 {
        draw(cx).await;
        if cx.update(|_, cx| view.read(cx).imports == 0).unwrap() {
            break;
        }
    }
    cx.update(|_, cx| {
        view.update(cx, |v, _| {
            assert_eq!(v.imports, 0);
            assert_eq!(
                v.current.editor.state.doc.plain(),
                format!("{}next", model::OBJECT)
            );
            assert_eq!(
                v.current.editor.state.selection.head,
                model::OBJECT.len_utf8() + 4
            );
            assert_eq!(v.current.editor.history_len().0, history + 1);
            let asset = v
                .current
                .editor
                .state
                .doc
                .assets()
                .into_iter()
                .next()
                .unwrap();
            assert!(
                v.store
                    .asset_path(&v.current.envelope.note_id, &asset)
                    .unwrap()
                    .is_file()
            );
            v.current.editor.undo().unwrap();
            assert_eq!(v.current.editor.state.doc.plain(), "/imagenext");
            v.current.editor.redo().unwrap();
            assert_eq!(
                v.current.editor.state.doc.plain(),
                format!("{}next", model::OBJECT)
            );
        })
    })
    .unwrap();
    checks.push("real-async-slash-image-import-keeps-later-typing-and-single-undo");
    draw(cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "first line\nsecond line", w, cx);
            v.select(20, 2, w, cx);
            let before = v.current.editor.state.clone();
            v.panel(Panel::Format, w, cx);
            assert!(v.field.read(cx).focus_handle(cx).is_focused(w));
            v.format_action(FormatAction::Bold, w, cx);
            assert_eq!(v.current.editor.state.selection, before.selection);
            assert!(v.focus.is_focused(w));
            v.current.editor.undo().unwrap();
            assert_eq!(v.current.editor.state, before);
            v.panel(Panel::Browse, w, cx);
        })
    })
    .unwrap();
    draw(cx).await;
    cx.update(|w, cx| {
        let before = view.read(cx).current.editor.state.clone();
        let note = view.read(cx).current.envelope.note_id.clone();
        key(w, cx, "escape", false);
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.envelope.note_id, note);
        assert_eq!(v.current.editor.state, before);
    })
    .unwrap();
    checks.push("reverse-cross-block-format-undo-and-search-cancel");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "", w, cx);
            type_text(v, "## ", w, cx);
            assert!(matches!(
                v.current.editor.state.doc.blocks[0].kind,
                BlockKind::Heading { level: 2 }
            ));
            assert_eq!(v.current.editor.state.doc.plain(), "");
            v.current.editor.delete(true).unwrap();
            assert_eq!(v.current.editor.state.doc.plain(), "## ");
            v.current.editor.undo().unwrap();
            type_text(v, "继续", w, cx);
            assert_eq!(v.current.editor.state.doc.plain(), "继续");
            reset(v, "before ", w, cx);
            type_text(v, "/heading", w, cx);
            assert!(v.slash.is_some());
            assert_eq!(v.slash.as_ref().unwrap().filter, "heading");
        })
    })
    .unwrap();
    draw(cx).await;
    draw(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_slash_geometry(v, w, "interaction-heading");
        w.render_to_image()
            .unwrap()
            .save(output.join("slash-heading.png"))
            .unwrap();
        key(w, cx, "down", false);
        key(w, cx, "enter", false);
        view.update(cx, |v, _| {
            assert!(v.slash.is_none() && v.focus.is_focused(w));
            assert_eq!(v.current.editor.state.doc.plain(), "before ");
            assert!(matches!(
                v.current.editor.state.doc.blocks[0].kind,
                BlockKind::Heading { level: 2 }
            ));
            v.current.editor.undo().unwrap();
            assert_eq!(v.current.editor.state.doc.plain(), "before /heading");
        });
    })
    .unwrap();
    checks.push("markdown-backspace-and-slash-filter-keyboard-single-undo");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "", w, cx);
            type_text(v, "/bold", w, cx);
        })
    })
    .unwrap();
    draw(cx).await;
    cx.update(|w, cx| {
        let history = view.read(cx).current.editor.history_len();
        key(w, cx, "escape", false);
        let v = view.read(cx);
        assert!(v.slash.is_none() && v.visible);
        assert_eq!(v.current.editor.state.doc.plain(), "/bold");
        assert_eq!(v.current.editor.history_len(), history);
    })
    .unwrap();
    checks.push("slash-cancel-preserves-literal-and-window");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "", w, cx);
            type_text(v, "/italic", w, cx);
        })
    })
    .unwrap();
    draw(cx).await;
    draw(cx).await;
    cx.update(|w, cx| {
        let bounds = view.read(cx).chrome_bounds.borrow()["slash-menu"];
        click(w, cx, bounds.origin + point(px(30.), px(18.)));
        let v = view.read(cx);
        assert!(v.slash.is_none() && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state.doc.plain(), "");
        assert!(v.current.editor.state.typing_marks.italic);
    })
    .unwrap();
    checks.push("slash-mouse-runs-same-native-command");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            for text in [
                "https://example.com/a/b",
                "C:/work/file",
                "word/path",
                "/tmp/file",
            ] {
                reset(v, "", w, cx);
                type_text(v, text, w, cx);
                assert!(v.slash.is_none());
                assert_eq!(v.current.editor.state.doc.plain(), text);
            }
            reset(v, "", w, cx);
            type_text(v, "/", w, cx);
            v.replace_and_mark_text_in_range(None, "标题", None, w, cx);
        })
    })
    .unwrap();
    draw(cx).await;
    cx.update(|w, cx| {
        key(w, cx, "enter", false);
        key(w, cx, "escape", false);
        view.update(cx, |v, cx| {
            assert!(v.current.editor.composing() && v.slash.is_some() && v.visible);
            v.replace_text_in_range(None, "", w, cx);
        });
        key(w, cx, "escape", false);
        assert!(view.read(cx).slash.is_some());
        key(w, cx, "escape", false);
        let v = view.read(cx);
        assert!(v.slash.is_none() && v.visible && v.error_text().is_none());
        assert_eq!(v.current.editor.state.doc.plain(), "/");
    })
    .unwrap();
    checks.push("literal-path-url-and-composition-candidate-priority");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "text", w, cx);
            assert!(!v.format_enabled(FormatAction::PreviewImage));
            assert!(!v.format_enabled(FormatAction::RemoveImage));
            let asset = v
                .store
                .import_bytes(
                    &v.current.envelope.note_id,
                    include_bytes!("../tests/fixtures/notes/image.png"),
                )
                .unwrap();
            v.current
                .editor
                .insert_image(asset.clone(), String::new())
                .unwrap();
            let end = v.current.editor.state.doc.byte_len();
            v.select(end - 3, end, w, cx);
            assert!(
                v.format_enabled(FormatAction::PreviewImage)
                    && v.format_enabled(FormatAction::RemoveImage)
            );
            assert!(!v.format_enabled(FormatAction::Bold));
            let before = v.current.editor.state.clone();
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::RemoveImage, w, cx);
            assert_eq!(v.current.editor.state.doc.plain(), "text");
            v.current.editor.undo().unwrap();
            assert_eq!(v.current.editor.state, before);
            let note = v.current.envelope.note_id.clone();
            let history = v.current.editor.history_len();
            v.hide(w, cx);
            assert!(!v.visible);
            v.visible = true;
            window_focus(v, w, cx);
            assert_eq!(v.current.envelope.note_id, note);
            assert_eq!(v.current.editor.state, before);
            assert_eq!(v.current.editor.history_len(), history);
            v.panel(Panel::Format, w, cx);
            v.panel(Panel::Headings, w, cx);
            v.panel(Panel::Link, w, cx);
            v.panel(Panel::Editor, w, cx);
            assert!(v.focus.is_focused(w));
            assert_eq!(v.current.editor.state, before);
        })
    })
    .unwrap();
    draw(cx).await;
    checks.push("image-target-availability-remove-undo-hide-session-and-layer-reversal");
    let original_size = cx
        .update(|w, cx| {
            let original = w.viewport_size();
            native::resize_quiet(w, size(px(320.), px(280.)), cx);
            original
        })
        .unwrap();
    scene(view, cx, "slash").await;
    let (scroll, toggle) = cx
        .update(|_, cx| {
            let v = view.read(cx);
            (
                v.scroll.offset(),
                v.chrome_bounds.borrow()["notes-format-toggle"],
            )
        })
        .unwrap();
    cx.update(|w, cx| {
        for _ in 0..8 {
            key(w, cx, "down", false);
        }
    })
    .unwrap();
    draw(cx).await;
    draw(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_slash_geometry(v, w, "interaction-small-keyboard");
        assert_eq!(v.slash.as_ref().unwrap().selected, 8);
        assert!(v.menu_scroll.offset().y < px(0.));
        assert_eq!(v.scroll.offset(), scroll);
        assert_eq!(v.chrome_bounds.borrow()["notes-format-toggle"], toggle);
        w.render_to_image()
            .unwrap()
            .save(output.join("slash-small-keyboard.png"))
            .unwrap();
    })
    .unwrap();
    scene(view, cx, "slash-bottom").await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let (caret, line) = v
                .current_layout(w)
                .unwrap()
                .caret(v.current.editor.state.selection.head)
                .unwrap();
            let clear_bottom = super::super::chrome::editor_clear_bottom(w.viewport_size());
            assert!(caret.y + line >= clear_bottom - line - px(4.));
            assert!(caret.y + line <= clear_bottom + px(2.));
            type_text(v, "heading", w, cx);
        })
    })
    .unwrap();
    draw(cx).await;
    draw(cx).await;
    cx.update(|w, cx| {
        key(w, cx, "down", false);
        key(w, cx, "down", false);
    })
    .unwrap();
    draw(cx).await;
    draw(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_slash_geometry(v, w, "interaction-bottom-filtered");
        assert_eq!(v.slash.as_ref().unwrap().filter, "heading");
        assert_eq!(v.slash.as_ref().unwrap().selected, 2);
        assert!(v.slash_actions()[2] == FormatAction::Heading3);
        w.render_to_image()
            .unwrap()
            .save(output.join("slash-bottom-filtered.png"))
            .unwrap();
        key(w, cx, "enter", false);
        let v = view.read(cx);
        assert!(v.slash.is_none());
        assert_eq!(v.current.editor.state.doc.blocks.last().unwrap().kind, BlockKind::Heading { level: 3 });
        assert!(!v.current.editor.state.doc.plain().contains("/heading"));
        native::resize_quiet(w, original_size, cx);
    })
    .unwrap();
    checks.push("minimum-window-slash-avoids-caret-line-and-keeps-keyboard-selection-visible-before-and-after-filtering-near-bottom");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            reset(v, "", w, cx);
            assert!(!v.format_enabled(FormatAction::ExportMarkdown));
            type_text(v, "/link", w, cx);
            v.confirm_slash(w, cx);
            assert!(v.panel == Panel::Link);
            v.panel(Panel::Editor, w, cx);
            assert_eq!(v.current.editor.state.doc.plain(), "/link");
            reset(v, "", w, cx);
            type_text(v, "**finished** and [link](https://example.com)", w, cx);
            assert_eq!(v.current.editor.state.doc.plain(), "finished and link");
        })
    })
    .unwrap();
    checks.push("empty-note-disabled-export-and-link-cancel-retains-trigger");
    draw(cx).await;
    cx.update(|w,cx|{
        w.render_to_image().unwrap().save(output.join("interaction-final.png")).unwrap();
        let v=view.read(cx);
        std::fs::write(output.join("interaction-checks.json"),serde_json::to_vec_pretty(&serde_json::json!({"checks":checks,"scope":"owned offscreen GPUI events and native input callbacks; no physical OS input","night":v.night,"reduced":v.reduced,"width":f32::from(w.viewport_size().width),"height":f32::from(w.viewport_size().height)})).unwrap()).unwrap();
    }).unwrap();
}
