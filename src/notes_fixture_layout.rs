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
async fn tick(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(60))
        .await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
}
async fn saved(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..60 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.save_task.is_none()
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
pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    tick(cx).await;
    let mut checks = Vec::new();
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
        draw(w,cx);click(w,cx,point(px(374.),px(422.)));position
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
        click(w, cx, point(px(60.), px(422.)));
        let v = view.read(cx);
        assert_eq!(v.current.editor.state.selection, initial.selection);
        assert_ne!(v.current.editor.state.doc, initial.doc);
        assert!(v.focus.is_focused(w));
        key(w, cx, "z", true);
        assert_eq!(view.read(cx).current.editor.state, initial);
    })
    .unwrap();
    checks.push("T starts collapsed; expanding preserves caret geometry; mouse bold preserves reverse range and one undo");
    let toggle = cx
        .update(|_, cx| view.read(cx).chrome_bounds.borrow()["notes-format-toggle"])
        .unwrap();
    cx.update(|w, cx| {
        click(w, cx, point(px(374.), px(422.)));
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
        click(w, cx, point(px(374.), px(422.)));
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
    checks.push("T stays at the bottom right for expand/collapse; selection and document remain unchanged; no X in tool strip");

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
        click(w, cx, point(px(24.), px(20.)));
        assert!(view.read(cx).panel == Panel::Format);
        key(w, cx, "escape", false);
        draw(w, cx);
        click(w, cx, point(px(56.), px(20.)));
        assert!(view.read(cx).panel == Panel::Browse);
        key(w, cx, "escape", false);
        draw(w, cx);
    })
    .unwrap();
    checks.push("left actions/search buttons map correctly; title dispatch propagates without editing; native drag proof is external WM_NCHITTEST");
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
        drop(lock);
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.message = None;
                v.save_now(cx);
            })
        })
        .unwrap();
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
        click(w, cx, point(px(375.), px(20.)));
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
