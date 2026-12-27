use super::{
    layout::{click, draw},
    *,
};
use std::os::windows::fs::OpenOptionsExt;

fn z_rank(w: &Window) -> usize {
    use windows::Win32::UI::WindowsAndMessaging::{GW_HWNDPREV, GetWindow};
    let mut hwnd = native::handle(w);
    let mut rank = 0;
    while let Ok(previous) = unsafe { GetWindow(hwnd, GW_HWNDPREV) } {
        rank += 1;
        assert!(rank < 10000, "unexpected cyclic window order");
        hwnd = previous;
    }
    rank
}

pub(super) async fn capture(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
    case: &str,
) {
    assert!(matches!(
        case,
        "noncurrent"
            | "current"
            | "noncurrent-failure"
            | "current-failure"
            | "action"
            | "action-failure"
    ));
    let action_query = case.starts_with("action");
    let current = case.starts_with("current") || action_query;
    let failure = case.ends_with("failure");
    let require_notice = std::env::args().any(|arg| arg == "--notes-delete-assert-notice");
    let args = std::env::args().collect::<Vec<_>>();
    let font_size = args
        .windows(2)
        .find(|pair| pair[0] == "--notes-probe-font")
        .and_then(|pair| pair[1].parse::<u8>().ok());
    let scrolled = args.iter().any(|arg| arg == "--notes-probe-scrolled");
    let (editor_id, targets) = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                if let Some(size) = font_size {
                    v.reading.font_size = size;
                    v.layout = None;
                }
                let editor_id = v.current.envelope.note_id.clone();
                let mut targets = Vec::new();
                if current {
                    targets.push(editor_id.clone());
                } else {
                    for i in 1..=2 {
                        let mut note = Envelope::blank();
                        let mut editor = model::Editor::new(&note).unwrap();
                        editor
                            .replace(&format!("共同词条 {i}\n这是隔离测试笔记。"))
                            .unwrap();
                        note.snapshot = editor.state;
                        note.revision = editor.revision;
                        v.store.save(&note).unwrap();
                        targets.push(note.note_id.clone());
                        v.others
                            .insert(note.note_id.clone(), Session::new(note, true).unwrap());
                    }
                }
                v.panel(
                    if action_query {
                        Panel::Format
                    } else {
                        Panel::Browse
                    },
                    w,
                    cx,
                );
                (editor_id, targets)
            })
        })
        .unwrap();
    cx.update(|w, cx| draw(w, cx)).unwrap();
    if scrolled {
        cx.update(|w, cx| {
            let scroll = view.read(cx).scroll.clone();
            assert!(scroll.max_offset().y > px(80.));
            scroll.set_offset(point(px(0.), px(-80.)));
            draw(w, cx);
        })
        .unwrap();
    }
    cx.background_executor()
        .timer(Duration::from_millis(220))
        .await;
    let popup = cx
        .update(|_, cx| view.read(cx).fixture_popup().expect("native Browse popup"))
        .unwrap();
    let query = if action_query {
        "移到最近删除"
    } else if current {
        "随手记下一个想法"
    } else {
        "共同词条"
    };
    cx.update(|_, cx| {
        popup
            .update(cx, |_, w, cx| {
                let field = view.read(cx).field.clone();
                field.update(cx, |field, cx| field.set_value(query, w, cx));
                draw(w, cx);
            })
            .unwrap()
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    let lock = if failure {
        let path = cx
            .update(|_, cx| {
                view.read(cx)
                    .store
                    .note_dir(&targets[0])
                    .unwrap()
                    .join("note.json")
            })
            .unwrap();
        Some(
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .unwrap(),
        )
    } else {
        None
    };
    let start = std::time::Instant::now();
    let mut samples = Vec::new();
    let mut rasters = Vec::new();
    let mut saw_notice = false;
    let mut first_action_at = None;
    let mut repeated = false;
    for frame in 0..220 {
        let repeat_now = !current
            && !failure
            && !repeated
            && first_action_at.is_some_and(|t| start.elapsed() >= t + Duration::from_millis(600));
        let action = frame == 10 || repeat_now;
        if frame == 10 {
            first_action_at = Some(start.elapsed());
        }
        if repeat_now {
            repeated = true;
        }
        cx.update(|w, cx| {
            let delivered = pump_frame(w, cx);
            if action {
                let id = if !repeat_now {
                    &targets[0]
                } else {
                    &targets[1]
                };
                if !action_query {
                    let index = view.read(cx).note_rows(false).iter().position(|row| &row.id == id).unwrap();
                    view.update(cx, |v, _| v.menu_cursor = index);
                }
                popup
                    .update(cx, |_, popup, cx| {
                        draw(popup, cx);
                        if action_query {
                            assert_eq!(view.read(cx).query_count(), 1);
                            super::layout::key(popup, cx, "enter", false);
                        } else {
                            let at = view.read(cx).chrome_bounds.borrow()["query-trash"].center();
                            click(popup, cx, at);
                        }
                    })
                    .unwrap();
            }
            draw(w, cx);
            let parent_space = native::popup_space(w, cx).unwrap();
            rasters.push((format!("delete-parent-{frame:03}.png"), w.render_to_image().unwrap()));
            let browse_handle = view.read(cx).fixture_popup();
            let child = view.read(cx).fixture_popup().and_then(|handle| {
                handle
                    .update(cx, |_, popup, cx| {
                        draw(popup, cx);
                        let space = native::popup_space(popup, cx).unwrap();
                        rasters.push((format!("delete-popup-{frame:03}.png"), popup.render_to_image().unwrap()));
                        let field = view.read(cx).field.clone();
                        serde_json::json!({
                            "origin": [space.0.x.as_f32(), space.0.y.as_f32()], "scale": space.2,
                            "zRank": z_rank(popup),
                            "query": field.read(cx).value().to_string(),
                            "searchFocused": field.read(cx).focus_handle(cx).is_focused(popup)
                        })
                    })
                    .ok()
            });
            let extras = cx
                .windows()
                .into_iter()
                .filter(|handle| *handle != w.window_handle() && Some(*handle) != browse_handle)
                .enumerate()
                .filter_map(|(i, handle)| {
                    handle.update(cx, |_, extra, cx| {
                draw(extra, cx);
                let space = native::popup_space(extra, cx).unwrap();
                let file = format!("delete-extra-{frame:03}-{i}.png");
                rasters.push((file.clone(), extra.render_to_image().unwrap()));
                let width = extra.viewport_size().width.as_f32();
                let height = extra.viewport_size().height.as_f32();
                let notice_shape = ((22. ..= 32.).contains(&height) && ((width - 104.).abs() < 1. || (width - 112.).abs() < 1.))
                    || ((42. ..= 52.).contains(&height) && ((width - 124.).abs() < 1. || (width - 132.).abs() < 1.));
                serde_json::json!({"file":file, "origin":[space.0.x.as_f32(),space.0.y.as_f32()],
                    "size":[width,height], "noticeShape":notice_shape,
                    "scale":space.2, "zRank":z_rank(extra)})
            }).ok()
                })
                .collect::<Vec<_>>();
            saw_notice |= extras.iter().any(|extra| extra["noticeShape"] == true);
            samples.push(serde_json::json!({
                "frame":frame, "elapsedUs":start.elapsed().as_micros(), "action":action,
                "parentOrigin":[parent_space.0.x.as_f32(),parent_space.0.y.as_f32()],
                "parentScale":parent_space.2, "popup":child, "extras":extras,
                "scrollOffset":view.read(cx).scroll.offset().y.as_f32(),
                "readingFontSize":view.read(cx).reading.font_size,
                "frameCallbacksDelivered":delivered,"motionMoving":view.read(cx).motion.moving()
            }));
        })
        .unwrap();
        if frame != 219 {
            cx.background_executor()
                .timer(Duration::from_millis(20))
                .await;
        }
    }
    drop(lock);
    let mut idle = Vec::new();
    for interval in 1..=3 {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        idle.push(cx.update(|w, cx| {
            let browse = view.read(cx).fixture_popup();
            let extras = cx.windows().into_iter().filter(|handle|
                *handle != w.window_handle() && Some(*handle) != browse).count();
            let moving = view.read(cx).motion.moving();
            let callbacks = w.simulate_next_frame(cx);
            serde_json::json!({"interval":interval,"noForcedDrawMs":400,
                "extraWindows":extras,"motionMoving":moving,
                "callbacksConsumed":callbacks,"measurement":"simulate_next_frame consumes callbacks"})
        }).unwrap());
    }
    let mut normal_turns = Vec::new();
    for turn in 1..=5 {
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
        normal_turns.push(
            cx.update(|w, cx| {
                let delivered = pump_frame(w, cx);
                draw(w, cx);
                let browse = view.read(cx).fixture_popup();
                let extras = cx
                    .windows()
                    .into_iter()
                    .filter(|handle| *handle != w.window_handle() && Some(*handle) != browse)
                    .count();
                serde_json::json!({"turn":turn,"frameCallbacksDelivered":delivered,
                "extraWindows":extras,"motionMoving":view.read(cx).motion.moving()})
            })
            .unwrap(),
        );
    }
    for (name, image) in rasters {
        image.save(output.join(name)).unwrap();
    }
    std::fs::write(
        output.join("delete-timing.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "case":case, "input":"isolated GPUI dispatch, not system input",
            "nominalDelayMs":20, "editorId":editor_id, "targetIds":targets, "samples":samples, "idle":idle,
            "normalTurns":normal_turns
        }))
        .unwrap(),
    )
    .unwrap();
    cx.update(|_, cx| {
        let v = view.read(cx);
        for id in &targets {
            assert_eq!(v.store.read(id).unwrap().deleted_at.is_some(), !failure);
        }
        if !current {
            assert_eq!(v.current.envelope.note_id, editor_id);
        }
        if require_notice {
            assert_eq!(
                saw_notice, !failure,
                "notice must follow a successful delete only"
            );
            if failure {
                assert!(
                    v.error_text().is_some(),
                    "failed delete must report an error"
                );
            }
            if !current {
                assert!(samples.last().unwrap()["popup"].is_object());
                assert_eq!(samples.last().unwrap()["popup"]["query"], query);
                assert_eq!(samples[9]["popup"]["searchFocused"], true);
                assert_eq!(samples[40]["popup"]["searchFocused"], true);
                if !failure {
                    assert_eq!(samples[100]["popup"]["searchFocused"], true);
                    assert!(samples.iter().any(|s| {
                        s["extras"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|extra| extra["noticeShape"] == true)
                            && s["popup"]["searchFocused"] == true
                            && s["popup"]["query"] == query
                    }));
                }
            }
            assert!(
                samples.last().unwrap()["extras"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
            for sample in &idle {
                assert_eq!(sample["extraWindows"], 0);
            }
            assert_eq!(idle[0]["callbacksConsumed"], 0);
            assert_eq!(idle[1]["callbacksConsumed"], 0);
            assert_eq!(idle[2]["callbacksConsumed"], 0);
            let last = normal_turns.last().unwrap();
            assert_eq!(last["extraWindows"], 0);
            assert_eq!(last["motionMoving"], false);
            assert_eq!(last["frameCallbacksDelivered"]["parent"], 0);
            assert!(
                last["frameCallbacksDelivered"]["otherWindows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|count| count == 0)
            );
        }
    })
    .unwrap();
}
