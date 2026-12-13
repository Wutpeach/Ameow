use super::{
    layout::{draw, key, saved},
    *,
};

const TEXT: &str = "Aa 字迹 é";

fn move_pointer(w: &mut Window, cx: &mut App, at: Point<Pixels>) {
    w.dispatch_event(
        MouseMoveEvent {
            position: at,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
}

async fn wait(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(145))
        .await;
}

pub(super) async fn toolbar_surface(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    use super::layout::click;

    let away = point(px(36.), px(50.));
    let settle_frame = |cx: &mut AsyncWindowContext, name: &str| {
        cx.update(|w, cx| {
            draw(w, cx);
            w.render_to_image()
                .unwrap()
                .save(output.join(format!("{name}.png")))
                .unwrap();
        })
        .unwrap();
    };
    let move_to = |cx: &mut AsyncWindowContext, at| {
        cx.update(|w, cx| {
            move_pointer(w, cx, at);
            draw(w, cx);
        })
        .unwrap();
    };
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.blocks[0].len();
            v.select(end, 0, w, cx);
            v.pointer_changed(true, false, cx);
        });
        move_pointer(w, cx, away);
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    settle_frame(cx, "collapsed-count-t");
    let (toggle, editor, scroll, caret) = cx
        .update(|w, cx| {
            let v = view.read(cx);
            assert!(!v.format_bar && v.fixture_bold_active());
            assert_eq!(v.motion.sampled("format-toggle"), Some(1.));
            let caret = v.current_layout(w).unwrap().caret(0).unwrap();
            (
                v.chrome_bounds.borrow()["notes-format-toggle"],
                v.current.editor.state.clone(),
                v.scroll.offset(),
                caret,
            )
        })
        .unwrap();
    move_to(cx, toggle.center());
    wait(cx).await;
    settle_frame(cx, "collapsed-t-hover");
    let visual_rim = toggle.center() - point(px(0.), px(15.));
    cx.update(|w, cx| {
        click(w, cx, toggle.center());
        assert!(view.read(cx).format_bar);
        move_pointer(w, cx, away);
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    wait(cx).await;
    settle_frame(cx, "expanded-selected-x");
    let (strip, bold) = cx
        .update(|w, cx| {
            let v = view.read(cx);
            let bounds = v.chrome_bounds.borrow();
            let strip = bounds["format-strip"];
            assert_eq!(strip.center().x, w.viewport_size().width / 2.);
            assert_eq!(strip.center().y, toggle.center().y);
            assert_eq!(v.current_layout(w).unwrap().caret(0).unwrap(), caret);
            assert!(strip.right() < toggle.left() && toggle.right() < w.viewport_size().width);
            (strip, bounds["format-bold"])
        })
        .unwrap();
    move_to(cx, bold.center());
    wait(cx).await;
    settle_frame(cx, "expanded-bold-hover");
    cx.update(|w, cx| {
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: bold.center(),
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    settle_frame(cx, "expanded-bold-pressed");
    cx.update(|w, cx| {
        move_pointer(w, cx, away);
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: away,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        draw(w, cx);
        assert_eq!(view.read(cx).current.editor.state, editor);
    })
    .unwrap();
    wait(cx).await;
    settle_frame(cx, "expanded-bold-released-outside");
    cx.update(|w, cx| {
        let focus = view.read(cx).footer_focus.clone();
        w.focus(&focus, cx);
        key(w, cx, "right", false);
        key(w, cx, "right", false);
        let v = view.read(cx);
        assert!(v.footer_focus.is_focused(w));
        assert_eq!(v.footer_cursor, 1);
    })
    .unwrap();
    settle_frame(cx, "expanded-bold-focus");
    cx.update(|w, cx| {
        key(w, cx, "escape", false);
        move_pointer(w, cx, toggle.center());
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    settle_frame(cx, "expanded-x-hover");
    cx.update(|w, cx| {
        move_pointer(w, cx, away);
        view.update(cx, |v, cx| v.pointer_changed(false, false, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    settle_frame(cx, "expanded-pointer-away");
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(0.));
        click(w, cx, toggle.center());
        assert!(view.read(cx).format_bar);
        move_pointer(w, cx, away);
        view.update(cx, |v, cx| v.pointer_changed(true, false, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    move_to(cx, toggle.center());
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).motion.sampled("format-toggle"), Some(1.));
        click(w, cx, visual_rim);
        assert!(view.read(cx).format_bar);
        click(w, cx, toggle.center());
        assert!(!view.read(cx).format_bar);
        draw(w, cx);
        click(w, cx, visual_rim);
        assert!(!view.read(cx).format_bar);
        let editor_focus = view.read(cx).focus.clone();
        w.focus(&editor_focus, cx);
        move_pointer(w, cx, away);
        view.update(cx, |v, cx| v.pointer_changed(false, false, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    settle_frame(cx, "collapsed-pointer-away");
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.motion.sampled("format-toggle"), Some(0.));
        assert_eq!(v.motion.sampled("format-bar"), Some(0.));
        assert_eq!(v.current.editor.state, editor);
        assert_eq!(v.scroll.offset(), scroll);
        assert_eq!(v.current_layout(w).unwrap().caret(0).unwrap(), caret);
        let rect = |b: Bounds<Pixels>| [b.left().as_f32(), b.top().as_f32(), b.size.width.as_f32(), b.size.height.as_f32()];
        let receipt = serde_json::json!({"strip": rect(strip), "toggleInsideBorder": rect(toggle),
            "boldInsideBorder": rect(bold), "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
            "reducedMotion": v.reduced, "toggleClickExpanded": true, "toggleClickCollapsed": true,
            "hiddenToggleInert": true, "visualRimInert": true, "outsideReleasePreservesSelection": true,
            "caretAndScrollPreserved": true, "keyboardFocusOnBold": true});
        std::fs::write(output.join("toolbar-surface.json"), serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    }).unwrap();
}

pub(super) async fn material_scroll(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.byte_len();
            v.select(end, end, w, cx);
            let paragraphs = (1..=12).map(|i| format!(
                "\n{i}. Keep the next step short enough to act on. 先记下一个可执行的小步骤。"
            )).collect::<String>();
            v.replace_text_in_range(None, &paragraphs, w, cx);
            v.select(0, 0, w, cx);
        });
        draw(w, cx);
        let scroll = view.read(cx).scroll.clone();
        scroll.set_offset(point(px(0.), px(0.)));
        draw(w, cx);
        w.render_to_image()
            .unwrap()
            .save(output.join("long-top.png"))
            .unwrap();

        let bottom = scroll.max_offset().y;
        assert!(bottom > px(0.));
        scroll.set_offset(point(px(0.), -bottom));
        draw(w, cx);
        assert_eq!(scroll.offset().y, -bottom);
        w.render_to_image()
            .unwrap()
            .save(output.join("long-bottom.png"))
            .unwrap();
    })
    .unwrap();
}

pub(super) async fn round_controls(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    use super::layout::click;

    let save_frame = |cx: &mut AsyncWindowContext, name: &str| {
        cx.update(|w, cx| {
            draw(w, cx);
            w.render_to_image()
                .unwrap()
                .save(output.join(format!("{name}.png")))
                .unwrap();
        })
        .unwrap();
    };
    let away = point(px(35.), px(58.));
    let move_to = |cx: &mut AsyncWindowContext, at| {
        cx.update(|w, cx| {
            move_pointer(w, cx, at);
            draw(w, cx);
        })
        .unwrap();
    };
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.pointer_changed(true, false, cx));
        move_pointer(w, cx, away);
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    save_frame(cx, "header-rest");
    let (actions, browse, new, close) = cx
        .update(|_, cx| {
            let bounds = view.read(cx).chrome_bounds.borrow();
            (
                bounds["notes-menu"],
                bounds["notes-browse"],
                bounds["notes-new"],
                bounds["notes-close"],
            )
        })
        .unwrap();
    // The prepaint child measures inside the button's 1px border.
    let target = |b: Bounds<Pixels>| {
        Bounds::from_corners(
            b.origin - point(px(1.), px(1.)),
            b.bottom_right() + point(px(1.), px(1.)),
        )
    };
    assert_eq!(
        (target(browse).size.width, target(browse).size.height),
        (px(28.), px(28.))
    );
    assert_eq!(target(browse).left() - target(actions).right(), px(2.));
    assert_eq!(target(new).left() - target(browse).right(), px(2.));
    move_to(cx, browse.center());
    wait(cx).await;
    save_frame(cx, "browse-hover");
    move_to(cx, new.center());
    wait(cx).await;
    save_frame(cx, "new-hover");
    move_to(cx, close.center());
    wait(cx).await;
    save_frame(cx, "close-hover");
    cx.update(|w, cx| {
        move_pointer(w, cx, browse.center());
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: browse.center(),
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        draw(w, cx);
    })
    .unwrap();
    save_frame(cx, "browse-pressed");
    cx.update(|w, cx| {
        move_pointer(w, cx, away);
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: away,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert!(view.read(cx).panel == Panel::Editor);
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    save_frame(cx, "browse-cancelled");
    cx.update(|w, cx| {
        // The disc's transparent corner still belongs to the existing 28px target.
        click(w, cx, target(browse).origin + point(px(2.), px(2.)));
        assert!(view.read(cx).panel == Panel::Browse);
        move_pointer(w, cx, away);
        view.update(cx, |v, cx| v.pointer_changed(false, false, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    save_frame(cx, "browse-open-pointer-away");
    let escape_popup = |cx: &mut AsyncWindowContext| {
        cx.update(|_, cx| {
            view.read(cx)
                .fixture_popup()
                .unwrap()
                .update(cx, |_, w, cx| {
                    key(w, cx, "escape", false);
                })
                .unwrap()
        })
        .unwrap();
    };
    escape_popup(cx);
    cx.update(|w, cx| draw(w, cx)).unwrap();
    wait(cx).await;
    save_frame(cx, "browse-closed-pointer-away");
    cx.update(|w, cx| {
        assert_eq!(view.read(cx).motion.sampled("header-actions"), Some(0.));
        assert!(view.read(cx).panel == Panel::Editor);
        assert!(view.read(cx).focus.is_focused(w));
        key(w, cx, "tab", false);
        assert!(view.read(cx).header_focus[0].is_focused(w));
        draw(w, cx);
    })
    .unwrap();
    save_frame(cx, "actions-focus");
    cx.update(|w, cx| {
        click(w, cx, actions.center());
        assert!(view.read(cx).panel == Panel::Format);
        move_pointer(w, cx, away);
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    save_frame(cx, "actions-open-pointer-away");
    escape_popup(cx);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.pointer_changed(true, false, cx);
            let end = v.current.editor.state.doc.blocks[0].len();
            v.select(end, end, w, cx);
            assert!(v.fixture_bold_active());
            v.format_bar = true;
        });
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    wait(cx).await;
    save_frame(cx, "footer-bold-selected");
    let bold = cx
        .update(|_, cx| view.read(cx).chrome_bounds.borrow()["format-bold"])
        .unwrap();
    move_to(cx, bold.center());
    wait(cx).await;
    save_frame(cx, "footer-bold-hover");
    cx.update(|w, cx| {
        let focus = view.read(cx).footer_focus.clone();
        w.focus(&focus, cx);
        move_pointer(w, cx, away);
        key(w, cx, "right", false);
        let v = view.read(cx);
        assert!(v.footer_focus.is_focused(w));
        assert_eq!(v.footer_cursor, 1);
    })
    .unwrap();
    wait(cx).await;
    save_frame(cx, "footer-bold-focus");
    cx.update(|w, cx| {
        let bounds = view.read(cx).chrome_bounds.borrow();
        assert_eq!(browse, bounds["notes-browse"]);
        assert_eq!(bold, bounds["format-bold"]);
        let rect = |b: Bounds<Pixels>| [b.left().as_f32(), b.top().as_f32(), b.size.width.as_f32(), b.size.height.as_f32()];
        let receipt = serde_json::json!({
            "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
            "actions": rect(target(actions)), "browse": rect(target(browse)), "new": rect(target(new)), "close": rect(target(close)),
            "bold": rect(target(bold)), "formatStrip": rect(bounds["format-strip"]),
            "browseCornerOpens": true, "cancelKeepsEditor": true, "tabFocusesActions": true,
            "escapeRestoresEditor": true, "actionsOpens": true,
        });
        std::fs::write(output.join("round-controls.json"), serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    }).unwrap();
}

fn render_target(
    view: &Entity<NotesWindow>,
    w: &mut Window,
    cx: &mut App,
    target: &'static str,
    output: &std::path::Path,
    state: &str,
) {
    draw(w, cx);
    let rect = view.read(cx).chrome_bounds.borrow()[target];
    let image = w.render_to_image().unwrap();
    let scale = image.width() as f32 / w.viewport_size().width.as_f32();
    let left = (rect.left().as_f32() * scale).round().max(0.) as u32;
    let top = (rect.top().as_f32() * scale).round().max(0.) as u32;
    let right = ((rect.right().as_f32() * scale).round() as u32).min(image.width());
    let bottom = ((rect.bottom().as_f32() * scale).round() as u32).min(image.height());
    image::imageops::crop_imm(&image, left, top, right - left, bottom - top)
        .to_image()
        .save(output.join(format!("{target}-{state}.png")))
        .unwrap();
}

async fn targets(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    window: Option<AnyWindowHandle>,
    ids: &[&'static str],
) {
    std::fs::create_dir_all(output).unwrap();
    for &id in ids {
        let away = point(px(-12.), px(-12.));
        let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut Window, &mut App)| {
            cx.update(|w, cx| {
                if let Some(handle) = window {
                    handle.update(cx, |_, w, cx| f(w, cx)).unwrap();
                } else {
                    f(w, cx);
                }
            })
            .unwrap();
        };
        update(cx, &mut |w, cx| {
            move_pointer(w, cx, away);
            draw(w, cx);
        });
        wait(cx).await;
        let mut at = away;
        update(cx, &mut |w, cx| {
            render_target(view, w, cx, id, output, "rest");
            at = view.read(cx).chrome_bounds.borrow()[id].center();
            move_pointer(w, cx, at);
            draw(w, cx);
        });
        wait(cx).await;
        update(cx, &mut |w, cx| {
            render_target(view, w, cx, id, output, "hover");
            move_pointer(w, cx, away);
            draw(w, cx);
        });
        wait(cx).await;
        update(cx, &mut |w, cx| {
            render_target(view, w, cx, id, output, "hover-leave");
            move_pointer(w, cx, at);
            draw(w, cx);
        });
        wait(cx).await;
        update(cx, &mut |w, cx| {
            w.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            render_target(view, w, cx, id, output, "press");
            move_pointer(w, cx, away);
            w.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: away,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            draw(w, cx);
        });
        wait(cx).await;
        update(cx, &mut |w, cx| {
            render_target(view, w, cx, id, output, "leave")
        });
    }
}

async fn panel(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    panel: Panel,
) -> AnyWindowHandle {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.panel(panel, w, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    cx.update(|_, cx| {
        view.read(cx)
            .fixture_popup()
            .expect("native Notes feedback popup")
    })
    .unwrap()
}

#[cfg(windows)]
async fn cancel_popup_press(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    handle: AnyWindowHandle,
    output: &std::path::Path,
) {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{PostMessageW, WM_CAPTURECHANGED, WM_LBUTTONUP},
    };
    cx.update(|_, cx| {
        handle
            .update(cx, |_, popup, cx| {
                let id = "query-mode";
                render_target(view, popup, cx, id, output, "before-cancel");
                let at = view.read(cx).chrome_bounds.borrow()[id].center();
                move_pointer(popup, cx, at);
                draw(popup, cx);
                popup.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position: at,
                        click_count: 1,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                render_target(view, popup, cx, id, output, "cancel-pressed");
                let hwnd = native::handle(popup);
                // The only native messages go to this hidden fixture HWND. It never acquires capture.
                unsafe { PostMessageW(Some(hwnd), WM_CAPTURECHANGED, WPARAM(0), LPARAM(0)) }
                    .unwrap();
                let xy = (at.x.as_f32() as i32 & 0xffff) | ((at.y.as_f32() as i32 & 0xffff) << 16);
                unsafe { PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), LPARAM(xy as isize)) }
                    .unwrap();
            })
            .unwrap()
    })
    .unwrap();
    wait(cx).await;
    cx.update(|_, cx| {
        handle
            .update(cx, |_, popup, cx| {
                assert!(view.read(cx).panel == Panel::Browse);
                assert!(popup.mouse_position().x < px(0.));
                render_target(view, popup, cx, "query-mode", output, "cancelled");
            })
            .unwrap()
    })
    .unwrap();
}

fn specimen(
    view: &Entity<NotesWindow>,
    w: &mut Window,
    cx: &mut App,
    output: &std::path::Path,
    key: &str,
    cases: &mut serde_json::Map<String, serde_json::Value>,
) {
    draw(w, cx);
    let v = view.read(cx);
    let editor = &v.current.editor;
    let blocks = editor.state.doc.blocks.iter().map(|block| serde_json::json!({
        "kind": block.kind,
        "runs": block.content.iter().filter_map(|inline| match inline {
            Inline::Text { text, marks } => Some(serde_json::json!({"text": text, "bold": marks.bold})),
            Inline::Image { .. } => None,
        }).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    cases.insert(
        key.into(),
        serde_json::json!({"blocks": blocks, "typingBold": editor.state.typing_marks.bold,
        "toolbarBold": v.fixture_bold_active(), "selection": editor.state.selection}),
    );
    w.render_to_image()
        .unwrap()
        .save(output.join(format!("type-{key}.png")))
        .unwrap();
}

async fn typography(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let mut cases = serde_json::Map::new();
    let sample = cx
        .update(|w, cx| {
            let sample = view.update(cx, |v, cx| {
                v.panel(Panel::Editor, w, cx);
                v.format_bar = true;
                let end = v.current.editor.state.doc.blocks[0].len();
                v.select(end, end, w, cx);
                v.replace_text_in_range(None, &format!(" {TEXT}"), w, cx);
                v.save_now(cx);
                v.current.envelope.note_id.clone()
            });
            specimen(view, w, cx, output, "sample-tail", &mut cases);
            sample
        })
        .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| v.new_note(w, cx)))
        .unwrap();
    saved(view, cx).await;
    let fresh = cx
        .update(|_, cx| view.read(cx).current.envelope.note_id.clone())
        .unwrap();
    assert_ne!(sample, fresh);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.replace_text_in_range(None, TEXT, w, cx));
        specimen(view, w, cx, output, "new-plain", &mut cases);
        key(w, cx, "a", true);
        key(w, cx, "b", true);
        key(w, cx, "end", false);
        specimen(view, w, cx, output, "explicit-bold", &mut cases);
        key(w, cx, "a", true);
        view.update(cx, |v, cx| v.replace_text_in_range(None, TEXT, w, cx));
        specimen(view, w, cx, output, "replace-selection", &mut cases);
        key(w, cx, "enter", false);
        specimen(view, w, cx, output, "after-enter", &mut cases);
        view.update(cx, |v, cx| v.replace_text_in_range(None, TEXT, w, cx));
        specimen(view, w, cx, output, "continued-bold", &mut cases);
        key(w, cx, "a", true);
        key(w, cx, "backspace", false);
        specimen(view, w, cx, output, "cleared", &mut cases);
        assert!(!view.read(cx).fixture_bold_active());
        key(w, cx, "z", true);
        assert!(view.read(cx).fixture_bold_active());
        key(w, cx, "a", true);
        key(w, cx, "backspace", false);
        view.update(cx, |v, cx| v.replace_text_in_range(None, TEXT, w, cx));
        specimen(view, w, cx, output, "after-clear", &mut cases);
        if view.read(cx).current.editor.state.typing_marks.bold {
            key(w, cx, "b", true);
        }
        key(w, cx, "a", true);
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.byte_len();
            if v.fixture_bold_active() {
                v.format_action(FormatAction::Bold, w, cx);
            }
            v.select(end, end, w, cx);
            v.format_action(FormatAction::Heading2, w, cx);
        });
        specimen(view, w, cx, output, "heading", &mut cases);
        view.update(cx, |v, cx| v.format_action(FormatAction::Paragraph, w, cx));
        specimen(view, w, cx, output, "back-to-paragraph", &mut cases);
        view.update(cx, |v, cx| {
            v.format_action(FormatAction::Bold, w, cx);
            assert!(v.fixture_bold_active());
            v.format_action(FormatAction::Bold, w, cx);
            assert!(!v.fixture_bold_active());
            v.replace_text_in_range(None, &format!(" {TEXT}"), w, cx);
            v.save_now(cx);
        });
        specimen(view, w, cx, output, "bold-off", &mut cases);
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.switch(sample, w, cx);
            v.switch(fresh, w, cx);
        });
        specimen(view, w, cx, output, "switched-back", &mut cases);
    })
    .unwrap();
    saved(view, cx).await;
    for name in [
        "new-plain",
        "cleared",
        "after-clear",
        "heading",
        "back-to-paragraph",
        "bold-off",
        "switched-back",
    ] {
        let case = &cases[name];
        assert_eq!(case["typingBold"], false, "{name}");
        assert_eq!(case["toolbarBold"], false, "{name}");
        for block in case["blocks"].as_array().unwrap() {
            for run in block["runs"].as_array().unwrap() {
                assert_eq!(run["bold"], false, "{name}");
            }
        }
    }
    for name in [
        "sample-tail",
        "explicit-bold",
        "replace-selection",
        "after-enter",
        "continued-bold",
    ] {
        assert_eq!(cases[name]["typingBold"], true, "{name}");
        assert_eq!(cases[name]["toolbarBold"], true, "{name}");
    }
    std::fs::write(
        output.join("typing.json"),
        serde_json::to_vec_pretty(&cases).unwrap(),
    )
    .unwrap();
}

pub(super) fn reopen(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.current.editor.state.doc.plain(), format!("{TEXT} {TEXT}"));
        assert!(!v.fixture_bold_active());
        let mut cases = serde_json::Map::new();
        specimen(view, w, cx, output, "reopened", &mut cases);
        for run in cases["reopened"]["blocks"][0]["runs"].as_array().unwrap() {
            assert_eq!(run["bold"], false);
        }
        std::fs::write(
            output.join("typing-reopened.json"),
            serde_json::to_vec_pretty(&cases).unwrap(),
        )
        .unwrap();
    })
    .unwrap();
}

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    cx.update(|w, cx| {
        view.update(cx, |v, cx| v.pointer_changed(true, false, cx));
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    targets(
        view,
        cx,
        &output.join("chrome"),
        None,
        &[
            "notes-menu",
            "notes-browse",
            "notes-new",
            "notes-close",
            "notes-format-toggle",
        ],
    )
    .await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.blocks[0].len();
            v.select(end, end, w, cx);
            v.format_bar = true;
            v.footer_cursor = 1;
            window_focus(v, w, cx);
        });
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    targets(
        view,
        cx,
        &output.join("format"),
        None,
        &["format-bold", "format-italic", "notes-format-toggle"],
    )
    .await;
    cx.update(|w, cx| {
        let focus = view.read(cx).footer_focus.clone();
        w.focus(&focus, cx);
        render_target(view, w, cx, "format-bold", &output.join("format"), "focus");
    })
    .unwrap();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            window_focus(v, w, cx);
            v.replace_and_mark_text_in_range(None, "组合", None, w, cx);
            assert!(v.current.editor.composing());
            assert!(!v.format_enabled(FormatAction::Bold));
        })
    })
    .unwrap();
    targets(view, cx, &output.join("disabled"), None, &["format-bold"]).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "", w, cx);
            assert!(!v.current.editor.composing());
        })
    })
    .unwrap();
    for (kind, name) in [
        (Panel::Headings, "headings"),
        (Panel::Lists, "lists"),
        (Panel::Format, "actions"),
    ] {
        let handle = panel(view, cx, kind).await;
        targets(
            view,
            cx,
            &output.join(name),
            Some(handle),
            &[if kind == Panel::Format {
                "query-first-action"
            } else {
                "style-first"
            }],
        )
        .await;
    }
    let browse = panel(view, cx, Panel::Browse).await;
    targets(
        view,
        cx,
        &output.join("browse"),
        Some(browse),
        &[
            "query-browse-open",
            "query-sort",
            "query-pin",
            "query-trash",
            "query-mode",
        ],
    )
    .await;
    #[cfg(windows)]
    cancel_popup_press(view, cx, browse, &output.join("browse")).await;
    cx.update(|_, cx| {
        view.update(cx, |v, _| {
            let mut note = Envelope::blank();
            note.deleted_at = Some(model::now());
            v.others
                .insert(note.note_id.clone(), Session::new(note, true).unwrap());
        })
    })
    .unwrap();
    let deleted = panel(view, cx, Panel::Deleted).await;
    targets(
        view,
        cx,
        &output.join("deleted"),
        Some(deleted),
        &[
            "query-browse-open",
            "query-sort",
            "query-permanent-delete",
            "query-mode",
        ],
    )
    .await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.panel(Panel::Editor, w, cx);
            let end = v.current.editor.state.doc.byte_len();
            v.select(end, end, w, cx);
            v.replace_text_in_range(None, "\n", w, cx);
            v.replace_text_in_range(None, "/", w, cx);
        });
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    cx.update(|w, cx| draw(w, cx)).unwrap();
    let slash = cx
        .update(|_, cx| view.read(cx).fixture_popup().unwrap())
        .unwrap();
    targets(
        view,
        cx,
        &output.join("slash"),
        Some(slash),
        &["slash-selected"],
    )
    .await;
    let original = cx
        .update(|w, cx| {
            let original = view.update(cx, |v, cx| {
                v.cancel_slash();
                let original = v.current.envelope.note_id.clone();
                v.new_note(w, cx);
                original
            });
            draw(w, cx);
            original
        })
        .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "Task", w, cx);
            v.format_action(FormatAction::Task, w, cx);
        });
        draw(w, cx);
    })
    .unwrap();
    wait(cx).await;
    targets(view, cx, &output.join("body"), None, &["task-check"]).await;
    cx.update(|w, cx| view.update(cx, |v, cx| v.import(Import::Bytes(vec![0]), w, cx)))
        .unwrap();
    wait(cx).await;
    targets(
        view,
        cx,
        &output.join("body"),
        None,
        &["notes-feedback-action"],
    )
    .await;
    cx.update(|_, cx| view.update(cx, |v, _| v.dismiss_feedback(FeedbackSource::Import)))
        .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| v.switch(original, w, cx)))
        .unwrap();
    saved(view, cx).await;
    typography(view, cx, output).await;
}
