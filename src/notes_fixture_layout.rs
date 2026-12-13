//! Owned hidden-window dispatch, with simulated platform input and composition callbacks.
use super::*;

pub(super) fn key(w: &mut Window, cx: &mut App, key: &str, primary: bool) {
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
pub(super) fn click(w: &mut Window, cx: &mut App, p: Point<Pixels>) {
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
pub(super) fn draw(w: &mut Window, cx: &mut App) {
    w.refresh();
    let _ = w.draw(cx);
}
async fn tick(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(60))
        .await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
}
pub(super) async fn saved(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..60 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.save_task.is_none()
                    && v.imports == 0
                    && v.pending_switch.is_none()
                    && !v.all_sessions().any(Session::dirty)
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("Notes did not save");
}

fn capture_body_overflow(view: &Entity<NotesWindow>, w: &mut Window, cx: &mut App, output: &std::path::Path) {
    draw(w, cx);
    let scroll = view.read(cx).scroll.clone();
    let saved = scroll.offset();
    let available = scroll.max_offset().y + saved.y;
    assert_eq!(view.read(cx).chrome_bounds.borrow().contains_key("body-more-below"), available > px(1.));
    w.render_to_image().unwrap().save(output.join("body-initial-scroll.png")).unwrap();
    if available > px(1.) {
        scroll.set_offset(point(saved.x, -scroll.max_offset().y));
        draw(w, cx);
        assert!(!view.read(cx).chrome_bounds.borrow().contains_key("body-more-below"));
        w.render_to_image().unwrap().save(output.join("body-bottom.png")).unwrap();
        scroll.set_offset(saved);
        draw(w, cx);
    }
}

async fn await_feedback(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, source: FeedbackSource) {
    for _ in 0..30 {
        tick(cx).await;
        if cx.update(|_, cx| {
            view.read(cx).error_feedback().is_some_and(|(shown, _)| shown == source)
        }).unwrap() { return; }
    }
    panic!("Expected Notes feedback did not appear");
}

async fn check_transfer_feedback(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path) {
    let invalid_image = output.join("unsupported image.png");
    std::fs::write(&invalid_image, b"not an image").unwrap();
    cx.update(|w, cx| view.update(cx, |v, cx| {
        v.panel(Panel::Editor, w, cx);
        v.import(Import::File(invalid_image), w, cx);
    })).unwrap();
    await_feedback(view, cx, FeedbackSource::Import).await;
    cx.update(|w, cx| {
        draw(w, cx);
        let v = view.read(cx);
        assert_eq!(v.error_text().as_deref(), Some(notes::store::UNSUPPORTED_IMAGE));
        let at = v.chrome_bounds.borrow()["notes-feedback-action"].center();
        w.render_to_image().unwrap().save(output.join("image-import-failure.png")).unwrap();
        click(w, cx, at);
        assert!(view.read(cx).image_feedback.message.is_none());
    }).unwrap();
    cx.update(|w, cx| view.update(cx, |v, cx| {
        v.import(Import::Bytes(vec![0]), w, cx);
    })).unwrap();
    await_feedback(view, cx, FeedbackSource::Import).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let image = include_bytes!("../tests/fixtures/notes/image.png");
        v.import(Import::Bytes(image.to_vec()), w, cx);
    })).unwrap();
    saved(view, cx).await;
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert!(v.imports == 0 && v.image_feedback.message.is_none());
        assert!(!v.current.editor.state.doc.assets().is_empty());
    }).unwrap();

    let blocked = output.join("export-blocked-by-file");
    std::fs::write(&blocked, b"fixture").unwrap();
    cx.update(|_, cx| view.update(cx, |v, cx| {
        let attempt = v.next_transfer_attempt();
        v.start_export(attempt, v.current.snapshot().unwrap(), notes::export::Format::Text, std::future::ready(Ok(Some(blocked))), cx);
    })).unwrap();
    await_feedback(view, cx, FeedbackSource::Export).await;
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).error_text().as_deref(), Some(notes::export::EXPORT_FOLDER_REQUIRED));
        draw(w, cx);
        w.render_to_image().unwrap().save(output.join("export-failure.png")).unwrap();
        view.update(cx, |v, cx| {
            let attempt = v.next_transfer_attempt();
            v.start_export(attempt, v.current.snapshot().unwrap(), notes::export::Format::Text, std::future::ready(Ok(Some(output.to_path_buf()))), cx);
        });
    }).unwrap();
    for _ in 0..30 {
        tick(cx).await;
        if cx.update(|_, cx| view.read(cx).exported.is_some()).unwrap() { break; }
    }
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert!(v.export_feedback.message.is_none() && v.exported.as_ref().is_some_and(|path| path.exists()));
    }).unwrap();
}

async fn check_overlapping_import_feedback(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    let image = include_bytes!("../tests/fixtures/notes/image.png");
    let (older_target, document, asset) = cx.update(|w, cx| view.update(cx, |v, cx| {
        let older_target = v.insertion_target();
        let asset = v.store.import_bytes(&older_target.note, image).unwrap();
        let mut editor = model::Editor::new(&Envelope::blank()).unwrap();
        editor.insert_image(asset.clone(), String::new()).unwrap();
        v.imports += 1;
        v.import(Import::Bytes(vec![0]), w, cx);
        (older_target, editor.state.doc, asset)
    })).unwrap();
    await_feedback(view, cx, FeedbackSource::Import).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let newer_failure = v.image_feedback.message.clone().unwrap();
        let before = v.current.editor.state.doc.clone();
        v.complete_import(older_target, Ok(document.clone()), w, cx);
        assert_ne!(v.current.editor.state.doc, before);
        assert_eq!(v.image_feedback.message.as_deref(), Some(newer_failure.as_str()));
        v.dismiss_feedback(FeedbackSource::Import);
    })).unwrap();

    let source = Envelope::blank().note_id;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        v.paste_rich(source.clone(), document.clone(), w, cx).unwrap();
    })).unwrap();
    await_feedback(view, cx, FeedbackSource::Import).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        assert_eq!(v.store.import_bytes(&source, image).unwrap(), asset);
        v.paste_rich(source, document, w, cx).unwrap();
    })).unwrap();
    saved(view, cx).await;
    cx.update(|_, cx| {
        assert!(view.read(cx).image_feedback.message.is_none());
    }).unwrap();
}
pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    tick(cx).await;
    let mut checks = Vec::new();
    let fixture_viewport = cx.update(|w, _| w.viewport_size()).unwrap();
    cx.update(|w, cx| capture_body_overflow(view, w, cx, output)).unwrap();
    checks.push("body marks remaining content and clears the hint at the bottom or when content fits");
    let initial = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                assert!(!v.format_bar);
                let end = v.current.editor.state.doc.byte_len();
                v.select(end, 0, w, cx);
                let before = v.current.editor.state.clone();
                v.panel(Panel::Browse, w, cx);
                assert!(v.panel == Panel::Browse);
                before
            })
        })
        .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        assert!(
            view.read(cx)
                .layout
                .as_ref()
                .is_some_and(|l| !l.geometry.is_empty())
        );
        assert_eq!(view.read(cx).current.editor.state, initial);
        w.render_to_image()
            .unwrap()
            .save(output.join("search-selection.png"))
            .unwrap();
        click(w, cx, point(px(5.), px(80.)));
        assert!(view.read(cx).panel == Panel::Editor && view.read(cx).focus.is_focused(w));
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("query background retains document geometry; mask dismisses without selection or history mutation");
    tick(cx).await;
    let body_before=cx.update(|w,cx|{
        let v=view.read(cx);let position=v.current_layout(w).unwrap().caret(initial.selection.head).unwrap().0;
        let bounds=v.chrome_bounds.borrow().iter().map(|(id,b)|((*id).to_owned(),[f32::from(b.origin.x),f32::from(b.origin.y),f32::from(b.size.width),f32::from(b.size.height)])).collect::<std::collections::BTreeMap<_,_>>();
        std::fs::write(output.join("layout-debug.json"),serde_json::to_vec_pretty(&serde_json::json!({"bounds":bounds,"viewport":[f32::from(w.viewport_size().width),f32::from(w.viewport_size().height)]})).unwrap()).unwrap();
        draw(w,cx);
        let toggle=view.read(cx).chrome_bounds.borrow()["notes-format-toggle"].center();
        click(w,cx,toggle);
        assert!(!view.read(cx).format_bar);
        assert_eq!(view.read(cx).current.editor.state, initial);
        let footer = view.read(cx).footer_focus.clone();
        w.focus(&footer, cx);
        draw(w,cx);
        click(w,cx,toggle);
        position
    }).unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.format_bar);
        assert_eq!(v.current.editor.state, initial);
        assert_eq!(
            v.current_layout(w)
                .unwrap()
                .caret(initial.selection.head)
                .unwrap()
                .0,
            body_before
        );
        w.render_to_image()
            .unwrap()
            .save(output.join("expanded.png"))
            .unwrap();
        let bold = v.chrome_bounds.borrow()["format-bold"].center();
        click(w, cx, bold);
        let v = view.read(cx);
        assert_eq!(v.current.editor.state.selection, initial.selection);
        assert_ne!(v.current.editor.state.doc, initial.doc);
        assert!(v.focus.is_focused(w));
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("hidden T rejects the original click; focused T accepts the same coordinate and preserves caret geometry; mouse bold preserves reverse range and one undo");
    let toggle = cx
        .update(|_, cx| view.read(cx).chrome_bounds.borrow()["notes-format-toggle"])
        .unwrap();
    cx.update(|w, cx| {
        let focus = view.read(cx).footer_focus.clone();
        w.focus(&focus, cx);
        draw(w, cx);
        click(w, cx, toggle.center());
        assert!(!view.read(cx).format_bar);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        assert_eq!(
            view.read(cx).chrome_bounds.borrow()["notes-format-toggle"],
            toggle
        );
        let footer = view.read(cx).footer_focus.clone();
        w.focus(&footer, cx);
        draw(w,cx);
        click(w, cx, toggle.center());
        assert!(view.read(cx).format_bar);
    })
    .unwrap();
    tick(cx).await;
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).chrome_bounds.borrow()["notes-format-toggle"],
            toggle
        );
        assert!(
            !view
                .read(cx)
                .chrome_bounds
                .borrow()
                .contains_key("format-collapse")
        );
    })
    .unwrap();
    checks.push("independent T / collapse X target stays fixed, with original selection and document");

    cx.update(|w, cx| view.update(cx, |v, cx| v.footer_action(0, w, cx)))
        .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        key(w, cx, "down", false);
        key(w, cx, "enter", false);
        assert!(view.read(cx).panel == Panel::Editor);
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
        key(w, cx, "k", true);
        assert!(view.read(cx).panel == Panel::Link);
        assert_eq!(view.read(cx).current.editor.state, initial);
        draw(w, cx);
        key(w, cx, "escape", false);
        assert!(view.read(cx).panel == Panel::Editor);
    })
    .unwrap();
    checks.push(
        "heading submenu keyboard/undo and existing Ctrl/Cmd+K link semantics retain selection",
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.panel(Panel::Format, w, cx);
            v.field.update(cx, |f, cx| f.set_value("粗体", w, cx));
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).query_count(), 1);
        assert_eq!(view.read(cx).current.editor.state, initial);
        key(w, cx, "enter", false);
        assert!(view.read(cx).panel == Panel::Editor);
        assert_ne!(view.read(cx).current.editor.state.doc, initial.doc);
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("action-name filtering executes existing command on the original range; query never enters document");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
            let before = v.current.editor.state.clone();
            v.panel(Panel::Browse, w, cx);
            v.format_action(FormatAction::Bold, w, cx);
            assert!(v.panel == Panel::Editor && v.current.editor.composing());
            assert_eq!(v.current.editor.state, before);
            assert!(v.current.snapshot().is_err());
            v.replace_and_mark_text_in_range(None, "", None, w, cx);
            assert_eq!(v.current.editor.state, initial);
            v.current.editor.set_locked(true);
            v.panel(Panel::Format, w, cx);
            v.format_action(FormatAction::Bold, w, cx);
            assert_eq!(v.current.editor.state, initial);
            v.current.editor.set_locked(false);
            v.panel(Panel::Browse, w, cx);
            v.field.update(cx, |f, cx| f.set_value("绝无匹配", w, cx));
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).query_count(), 0);
        key(w, cx, "enter", false);
        assert!(view.read(cx).panel == Panel::Browse);
        key(w, cx, "escape", false);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("composition and exit lock reject commands; empty query Enter is harmless and Escape returns to editor");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.panel(Panel::Format, w, cx);
            v.field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx)
            });
            assert!(
                v.field
                    .update(cx, |f, cx| f.marked_text_range(w, cx).is_some())
            );
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        click(w, cx, point(px(5.), px(80.)));
        key(w, cx, "enter", false);
        view.update(cx, |v, cx| {
            assert!(v.panel == Panel::Format && v.field.read(cx).focus_handle(cx).is_focused(w));
            assert_eq!(v.current.editor.state, initial);
            v.field.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "", None, w, cx)
            });
            v.panel(Panel::Editor, w, cx);
            assert!(v.panel == Panel::Editor);
        });
    })
    .unwrap();
    checks.push("query composition retains input ownership through outside click and Enter; no query text enters document");
    cx.update(|w, cx| {
        let focus = view.read(cx).focus.clone();
        w.focus(&focus, cx);
    })
    .unwrap();
    let mut focus_trace = Vec::new();
    let mut reached_footer = false;
    let mut left_footer = false;
    for _ in 0..10 {
        cx.update(|w, cx| {
            key(w, cx, "tab", false);
        })
        .unwrap();
        tick(cx).await;
        cx.update(|w, cx| {
            let footer = view.read(cx).footer_focus.is_focused(w);
            focus_trace.push(serde_json::json!({"focus":format!("{:?}",w.focused(cx)),"footer":footer,"document":view.read(cx).focus.is_focused(w),"query":view.read(cx).field.read(cx).focus_handle(cx).is_focused(w)}));
            left_footer |= reached_footer && !footer;
            reached_footer |= footer;
        })
        .unwrap();
    }
    std::fs::write(
        output.join("focus-trace.json"),
        serde_json::to_vec_pretty(&focus_trace).unwrap(),
    )
    .unwrap();
    assert!(
        reached_footer && left_footer,
        "footer must be reachable without trapping Tab"
    );
    cx.update(|w, cx| {
        let focus = view.read(cx).focus.clone();
        w.focus(&focus, cx);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("Tab reaches and leaves footer; navigation does not edit the document");
    cx.update(|w, cx| view.update(cx, |v, cx| v.panel(Panel::Browse, w, cx)))
        .unwrap();
    tick(cx).await;
    for _ in 0..4 {
        cx.update(|w, cx| {
            let before=format!("{:?}",w.focused(cx));
            key(w, cx, "tab", false);
            let v=view.read(cx);
            std::fs::write(output.join("query-focus.json"),serde_json::to_vec_pretty(&serde_json::json!({"before":before,"after":format!("{:?}",w.focused(cx)),"query":format!("{:?}",v.field.read(cx).focus_handle(cx)),"menu":format!("{:?}",v.menu_focus),"inMenu":v.menu_focus.contains_focused(w,cx),"queryFocused":v.field.read(cx).focus_handle(cx).is_focused(w)})).unwrap()).unwrap();
            assert!(v.menu_focus.contains_focused(w, cx));
        })
        .unwrap();
        tick(cx).await;
    }
    cx.update(|w, cx| {
        key(w, cx, "escape", false);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("query Tab stays within the overlay and Escape restores document focus");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.menu_cursor = 15;
            v.panel(Panel::Browse, w, cx);
            assert_eq!(v.menu_cursor, 0);
            v.panel(Panel::Editor, w, cx);
        })
    })
    .unwrap();

    cx.update(|w, cx| {
        native::resize_quiet(w, size(px(320.), px(280.)), cx);
        draw(w, cx);
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| v.panel(Panel::Format, w, cx)))
        .unwrap();
    tick(cx).await;
    for _ in 0..15 {
        cx.update(|w, cx| {
            key(w, cx, "down", false);
        })
        .unwrap();
        tick(cx).await;
    }
    cx.update(|w, cx| {
        assert!(view.read(cx).menu_scroll.offset().y < px(0.));
        w.render_to_image()
            .unwrap()
            .save(output.join("query-small.png"))
            .unwrap();
        key(w, cx, "escape", false);
        native::resize_quiet(w, size(px(400.), px(440.)), cx);
    })
    .unwrap();
    tick(cx).await;
    checks.push("minimum window retains query input and scrolls selected action into view");
    cx.update(|w, cx| {
        let state = view.read(cx).current.editor.state.clone();
        let result = w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: point(px(200.), px(20.)),
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert!(result.propagate);
        assert_eq!(view.read(cx).current.editor.state, state);
        key(w, cx, "tab", false);
        draw(w, cx);
        let actions = view.read(cx).chrome_bounds.borrow()["notes-menu"].center();
        click(w, cx, actions);
        assert!(view.read(cx).panel == Panel::Format);
        key(w, cx, "escape", false);
        draw(w, cx);
        key(w, cx, "tab", false);
        draw(w, cx);
        let browse = view.read(cx).chrome_bounds.borrow()["notes-browse"].center();
        click(w, cx, browse);
        assert!(view.read(cx).panel == Panel::Browse);
        key(w, cx, "escape", false);
        draw(w, cx);
    })
    .unwrap();
    checks.push("right actions/search buttons reveal on Tab and map correctly; title dispatch propagates without editing");
    let original = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                let id = v.current.envelope.note_id.clone();
                v.save_now(cx);
                v.new_note(w, cx);
                v.save_now(cx);
                id
            })
        })
        .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert_ne!(v.current.envelope.note_id, original);
            v.replace_text_in_range(None, "目标笔记", w, cx);
            v.save_now(cx);
        })
    })
    .unwrap();
    saved(view, cx).await;
    let target = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                let target = v.current.envelope.note_id.clone();
                v.switch(original.clone(), w, cx);
                target
            })
        })
        .unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let path = cx
            .update(|_, cx| {
                view.read(cx)
                    .store
                    .note_dir(&original)
                    .unwrap()
                    .join("note.json")
            })
            .unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(path)
            .unwrap();
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.replace_text_in_range(None, "未保存的新输入", w, cx);
                v.panel(Panel::Browse, w, cx);
                v.field.update(cx, |f, cx| f.set_value("目标", w, cx));
            })
        })
        .unwrap();
        tick(cx).await;
        cx.update(|w, cx| {
            key(w, cx, "enter", false);
        })
        .unwrap();
        for _ in 0..40 {
            tick(cx).await;
            if cx
                .update(|_, cx| view.read(cx).save_task.is_none())
                .unwrap()
            {
                break;
            }
        }
        cx.update(|w, cx| {
            let v = view.read(cx);
            assert_eq!(v.current.envelope.note_id, original);
            assert!(v.current.dirty() && v.error_text().is_some());
            assert!(v.pending_switch.is_none());
            w.render_to_image()
                .unwrap()
                .save(output.join("search-save-failed.png"))
                .unwrap();
        })
        .unwrap();
        let (restored, note_count) = cx
            .update(|w, cx| {
                view.update(cx, |v, cx| {
                    let mut note = Envelope::blank();
                    let mut editor = model::Editor::new(&note).unwrap();
                    editor.replace("归档待恢复").unwrap();
                    note.snapshot = editor.state;
                    note.revision = editor.revision;
                    note.deleted_at = Some(model::now());
                    v.store.save(&note).unwrap();
                    let id = note.note_id.clone();
                    v.others
                        .insert(id.clone(), Session::new(note, true).unwrap());
                    let note_count = v.all_sessions().count();
                    v.new_note(w, cx);
                    assert_eq!(v.current.envelope.note_id, original);
                    assert_eq!(v.pending_switch, Some(SwitchRequest::New));
                    (id, note_count)
                })
            })
            .unwrap();
        for _ in 0..40 {
            tick(cx).await;
            if cx
                .update(|_, cx| view.read(cx).save_task.is_none())
                .unwrap()
            {
                break;
            }
        }
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert_eq!(v.current.envelope.note_id, original);
                assert!(
                    v.current.dirty() && v.error_text().is_some() && v.pending_switch.is_none()
                );
                assert_eq!(v.all_sessions().count(), note_count);
                v.restore(restored.clone(), w, cx);
                assert_eq!(v.current.envelope.note_id, original);
                assert_eq!(
                    v.pending_switch,
                    Some(SwitchRequest::Restore(restored.clone()))
                );
            })
        })
        .unwrap();
        for _ in 0..40 {
            tick(cx).await;
            if cx
                .update(|_, cx| view.read(cx).save_task.is_none())
                .unwrap()
            {
                break;
            }
        }
        cx.update(|_, cx| {
            let v = view.read(cx);
            assert_eq!(v.current.envelope.note_id, original);
            assert!(v.current.dirty() && v.error_text().is_some() && v.pending_switch.is_none());
            assert!(v.others[&restored].envelope.deleted_at.is_some());
        })
        .unwrap();
        cx.update(|w, cx| native::resize_quiet(w, fixture_viewport, cx)).unwrap();
        tick(cx).await;
        drop(lock);
        cx.update(|w, cx| {
            draw(w, cx);
            let v = view.read(cx);
            assert!(v.error_feedback().is_some_and(|(source, _)| source == FeedbackSource::Save));
            assert!(v.current.error.as_ref().is_some_and(|error| v.error_text().as_deref() == Some(error.as_str())));
            let at = v.chrome_bounds.borrow()["query-feedback-action"].center();
            w.render_to_image().unwrap().save(output.join("save-failure.png")).unwrap();
            click(w, cx, at);
        }).unwrap();
        saved(view, cx).await;
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                assert_eq!(v.current.envelope.note_id, original);
                v.new_note(w, cx);
                assert_ne!(v.current.envelope.note_id, original);
                assert_eq!(v.current.editor.state.doc.plain(), "");
            })
        })
        .unwrap();
        saved(view, cx).await;
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.switch(original.clone(), w, cx);
                v.restore(restored.clone(), w, cx);
                assert_eq!(v.current.envelope.note_id, restored);
                assert!(v.current.envelope.deleted_at.is_none());
            })
        })
        .unwrap();
        saved(view, cx).await;
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.switch(original.clone(), w, cx);
                v.save_now(cx);
                v.panel(Panel::Browse, w, cx);
                v.field.update(cx, |f, cx| f.set_value("目标", w, cx));
            })
        })
        .unwrap();
        saved(view, cx).await;
        tick(cx).await;
        cx.update(|w, cx| {
            assert_eq!(view.read(cx).current.envelope.note_id, original);
            key(w, cx, "enter", false);
            assert_eq!(view.read(cx).current.envelope.note_id, target);
        })
        .unwrap();
        checks.push("actual Windows sharing failure cancels search switch and retains original; retry saves then explicit selection opens target");
        checks.push("actual Windows sharing failure blocks New and Restore without creating or restoring a target; retry permits both entries");
    }

    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, " · 切篇前保存", w, cx);
            v.panel(Panel::Browse, w, cx);
            v.field
                .update(cx, |f, cx| f.set_value("未保存的新输入", w, cx));
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, " · 待确认", w, cx)
        });
        key(w, cx, "enter", false);
        assert_eq!(
            view.read(cx).pending_switch.as_ref(),
            Some(&SwitchRequest::Note(original.clone()))
        );
    })
    .unwrap();
    saved(view, cx).await;
    tick(cx).await;
    cx.update(|_, cx| {
        assert_eq!(view.read(cx).current.envelope.note_id, original);
    })
    .unwrap();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.imports = 1;
            v.panel(Panel::Browse, w, cx);
            v.field.update(cx, |f, cx| f.set_value("目标", w, cx));
        })
    })
    .unwrap();
    tick(cx).await;
    cx.update(|w, cx| {
        key(w, cx, "enter", false);
        assert_eq!(
            view.read(cx).pending_switch.as_ref(),
            Some(&SwitchRequest::Note(target.clone()))
        );
        key(w, cx, "escape", false);
        view.update(cx, |v, cx| {
            assert!(v.pending_switch.is_none());
            v.imports = 0;
            v.save_now(cx);
        });
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|_, cx| {
        assert_eq!(view.read(cx).current.envelope.note_id, original);
    })
    .unwrap();
    checks.push("successful async save opens selected target; Escape cancels a controlled pending-import switch");
    cx.update(|w, cx| {
        native::resize_quiet(w, fixture_viewport, cx);
        draw(w, cx);
    }).unwrap();
    check_transfer_feedback(view, cx, output).await;
    checks.push("unsupported image file offers Dismiss and leaves the document; failed export clears on successful re-export");
    check_overlapping_import_feedback(view, cx).await;
    checks.push("delayed image insertion preserves a newer image failure; successful cross-note image paste clears its import failure");
    let saved_state = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                v.panel(Panel::Editor, w, cx);
                v.replace_text_in_range(None, " · 关闭保存", w, cx);
                v.visible = true;
                let state = v.current.editor.state.clone();
                let preference = v.format_bar;
                (state, preference)
            })
        })
        .unwrap();
    cx.update(|w, cx| {
        native::show_quiet(w);
        draw(w, cx);
        let focus = view.read(cx).close_focus.clone();
        w.focus(&focus, cx);
        draw(w, cx);
        let close = view.read(cx).chrome_bounds.borrow()["notes-close"].center();
        click(w, cx, close);
        assert!(!view.read(cx).visible);
        assert_eq!(view.read(cx).format_bar, saved_state.1);
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(
            v.store.read(&v.current.envelope.note_id).unwrap().snapshot,
            saved_state.0
        );
        assert!(!v.motion.moving() && !v.focus.is_focused(w));
        std::fs::write(
            output.join("native-window.json"),
            serde_json::to_vec_pretty(&native::snapshot(w)).unwrap(),
        )
        .unwrap();
    })
    .unwrap();
    checks.push("custom close hides through existing save flow; stored state and in-session format-bar choice retained; motion released");
    std::fs::write(output.join("layout-checks.json"),serde_json::to_vec_pretty(&serde_json::json!({"checks":checks,"actualInput":"synthetic GPUI dispatch/native composition callbacks; actual Windows file-sharing failure","humanUX":"UNREVIEWED","restartExpectedFormatBar":false})).unwrap()).unwrap();
}
