use super::{
    layout::{click, draw, key},
    *,
};

pub(super) async fn query_shadow(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path) {
    draw_parent(cx).await;
    for _ in 0..24 {
        cx.update(|w,cx| {
            super::pump_frame(w,cx);
            draw(w,cx);
            if let Some(handle)=view.read(cx).fixture_popup() {
                handle.update(cx,|_,popup,cx| draw(popup,cx)).unwrap();
            }
        }).unwrap();
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    cx.update(|w, cx| {
        let handle = view.read(cx).fixture_popup().expect("query shadow probe requires Browse/Deleted/Actions scene");
        let parent = capture(w, cx, output, "query-parent");
        let popup = handle.update(cx, |_, popup, cx| {
            let mut frame = capture(popup, cx, output, "query-popup");
            #[cfg(windows)] {
                let x = super::super::chrome::QUERY_SHADOW_X as i32;
                let y = super::super::chrome::QUERY_SHADOW_TOP as i32;
                frame["hitSamples"] = serde_json::json!({
                    "gutter":query_hit(popup,2,26),
                    "corner":query_hit(popup,x,y),
                    "inside":query_hit(popup,x+30,y+20),
                    "cardInsets":[super::super::chrome::QUERY_SHADOW_X,super::super::chrome::QUERY_SHADOW_TOP,super::super::chrome::QUERY_SHADOW_BOTTOM]});
            }
            frame
        }).unwrap();
        std::fs::write(output.join("query-probe.json"),serde_json::to_vec_pretty(&serde_json::json!({
            "parent":parent,"popup":popup,"query":view.read(cx).query,
            "fieldFocused":handle.update(cx,|_,w,cx| view.read(cx).field.read(cx).focus_handle(cx).is_focused(w)).unwrap()
        })).unwrap()).unwrap();
    }).unwrap();
}

fn assert_centered(parent: &Window, popup: &Window, cx: &App) {
    let (at, _, _) = native::popup_space(parent, cx).unwrap();
    let (popup_at, _, _) = native::popup_space(popup, cx).unwrap();
    let middle = at.x + parent.viewport_size().width / 2.;
    let popup_middle = popup_at.x + popup.viewport_size().width / 2.;
    assert!((middle - popup_middle).abs() <= px(1.));
}

pub(super) async fn style_anchors(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let before = cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.select(6, 0, w, cx);
            v.pointer_changed(true, false, cx);
        });
        draw(w, cx);
        let toggle = view.read(cx).chrome_bounds.borrow()["notes-format-toggle"].center();
        click(w, cx, toggle);
        assert!(view.read(cx).format_bar);
        draw(w, cx);
        view.read(cx).current.editor.state.clone()
    }).unwrap();
    cx.background_executor().timer(Duration::from_millis(175)).await;
    let mut frames = Vec::new();
    for (panel, control) in [(Panel::Headings, "format-heading"), (Panel::Lists, "format-lists")] {
        let (button, strip) = cx.update(|w, cx| {
            draw(w, cx);
            let bounds = view.read(cx).chrome_bounds.borrow();
            let pair = (bounds[control], bounds["format-strip"]);
            drop(bounds);
            click(w, cx, pair.0.center());
            assert!(view.read(cx).panel == panel);
            pair
        }).unwrap();
        draw_parent(cx).await;
        cx.update(|w, cx| {
            let (parent_at, _, _) = native::popup_space(w, cx).unwrap();
            let expected_left = (button.left() - px(1.))
                .clamp(px(16.), w.viewport_size().width - px(197.));
            let handle = view.read(cx).fixture_popup().unwrap();
            let frame = handle.update(cx, |_, popup, cx| {
                let (at, _, _) = native::popup_space(popup, cx).unwrap();
                assert!((at.x - parent_at.x - expected_left).abs() <= px(1.));
                let gap = parent_at.y + strip.top() - (at.y + popup.viewport_size().height);
                assert!((gap - px(6.)).abs() <= px(1.));
                capture(popup, cx, output, control)
            }).unwrap();
            frames.push(frame);
            let cursor = view.read(cx).menu_cursor;
            key(w, cx, "down", false);
            let v = view.read(cx);
            assert_eq!(v.menu_cursor, (cursor + 1) % v.small_menu_count());
            key(w, cx, "escape", false);
            draw(w, cx);
            let v = view.read(cx);
            assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
            assert_eq!(v.current.editor.state, before);
        }).unwrap();
    }
    std::fs::write(output.join("style-anchors.json"), serde_json::to_vec_pretty(&frames).unwrap()).unwrap();
}

#[cfg(windows)]
fn show_offscreen(popup: &Window) -> usize {
    use windows::Win32::{
        Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
        UI::WindowsAndMessaging::*,
    };
    unsafe {
        let hwnd = native::handle(popup);
        let foreground = GetForegroundWindow();
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN) - 2600;
        let mut frame = windows::Win32::Foundation::RECT::default();
        GetWindowRect(hwnd, &mut frame).unwrap();
        SetWindowPos(hwnd, None, left, frame.top, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER).unwrap();
        assert!(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_invalid());
        native::show_quiet(popup);
        assert!(IsWindowVisible(hwnd).as_bool());
        assert_eq!(GetForegroundWindow(), foreground);
        foreground.0 as usize
    }
}

async fn draw_parent(cx: &mut AsyncWindowContext) {
    cx.update(|w, cx| draw(w, cx)).unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(45))
        .await;
}

async fn wait_removed(handle: AnyWindowHandle, cx: &mut AsyncWindowContext) {
    for _ in 0..20 {
        if cx.update(|_, cx| handle.update(cx, |_, _, _| ()).is_err()).unwrap() {
            return;
        }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    panic!("retired query window still exists");
}

fn capture(
    w: &mut Window,
    cx: &mut App,
    output: &std::path::Path,
    name: &str,
) -> serde_json::Value {
    draw(w, cx);
    w.render_to_image()
        .unwrap()
        .save(output.join(format!("{name}.png")))
        .unwrap();
    let mut frame = native::snapshot(w);
    if let Some((origin, _, _)) = native::popup_space(w, cx) {
        frame["logicalOrigin"] = serde_json::json!([origin.x.as_f32(), origin.y.as_f32()]);
    }
    frame
}

fn y(frame: &serde_json::Value) -> f64 {
    frame["logicalOrigin"][1].as_f64().unwrap()
}

async fn settle_note_save(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    draw_parent(cx).await;
    for _ in 0..40 {
        if cx.update(|_, cx| {
            let v = view.read(cx);
            v.save_task.is_none() && v.pending_switch.is_none()
        }).unwrap() { return; }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    panic!("Browse row save did not settle");
}

async fn filter_browse(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, handle: AnyWindowHandle, query: &str) {
    cx.update(|_, cx| handle.update(cx, |_, w, cx| {
        let field = view.read(cx).field.clone();
        field.update(cx, |f, cx| f.set_value(query, w, cx));
    }).unwrap()).unwrap();
    draw_parent(cx).await;
}

struct DeletePromptProbe(FocusHandle);
impl EventEmitter<PromptResponse> for DeletePromptProbe {}
impl Focusable for DeletePromptProbe {
    fn focus_handle(&self, _: &App) -> FocusHandle { self.0.clone() }
}
impl Render for DeletePromptProbe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.0).on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                cx.emit(PromptResponse(0));
                cx.stop_propagation();
            }
        }))
    }
}

async fn settle_delete_prompt(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..30 {
        if cx.update(|_, cx| {
            let v = view.read(cx);
            !v.permanent_prompt && v.imports == 0
        }).unwrap() { return; }
        cx.background_executor().timer(Duration::from_millis(20)).await;
    }
    panic!("Permanent delete did not settle");
}

async fn deleted_rows(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path) {
    let probe = std::rc::Rc::new(std::cell::RefCell::new(None));
    let recorded = probe.clone();
    let long_title = "Workshop planning with a deliberately long title that must truncate before the right-hand control";
    let twin_title = "Same title";
    let (long, alpha, beta, asset, original) = cx.update(|w, cx| {
        cx.set_prompt_builder(move |_, _, detail, answers, handle, popup, cx| {
            assert!(answers[0].is_cancel() && !answers[1].is_cancel());
            let target = detail.unwrap().to_owned();
            let prompt = cx.new(|cx| DeletePromptProbe(cx.focus_handle()));
            recorded.replace(Some((target, prompt.clone())));
            handle.with_view(prompt, popup, cx)
        });
        view.update(cx, |v, cx| {
            let mut add_note = |title: &str, body: &str, image: bool| {
                let mut note = Envelope::blank();
                let mut editor = model::Editor::new(&note).unwrap();
                editor.replace(&format!("{title}\nneedle {body}")).unwrap();
                let asset = if image {
                    let asset = v.store.import_bytes(&note.note_id, include_bytes!("../tests/fixtures/notes/image.png")).unwrap();
                    editor.insert_image(asset.clone(), "Fixture picture".into()).unwrap();
                    Some(asset)
                } else { None };
                note.snapshot = editor.state;
                note.revision = editor.revision;
                note.deleted_at = Some(model::now());
                v.store.save(&note).unwrap();
                let id = note.note_id.clone();
                v.others.insert(id.clone(), Session::new(note, true).unwrap());
                (id, asset)
            };
            let (long, _) = add_note(long_title, "workshop-long-key", false);
            let (alpha, asset) = add_note(twin_title, "alpha-only", true);
            let (beta, _) = add_note(twin_title, "beta-only", false);
            for index in 0..6 {
                add_note(&format!("Recycled {index}"), "other note", false);
            }
            v.panel(Panel::Deleted, w, cx);
            (long, alpha, beta, asset.unwrap(), v.current.envelope.note_id.clone())
        })
    }).unwrap();
    draw_parent(cx).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    filter_browse(view, cx, handle, "needle").await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| draw(popup, cx)).unwrap()).unwrap();
    cx.background_executor().timer(Duration::from_millis(165)).await;
    let (many, offset) = cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        draw(popup, cx);
        key(popup, cx, "up", false);
        draw(popup, cx);
        draw(popup, cx);
        assert_selected_visible(view.read(cx));
        let offset = view.read(cx).menu_scroll.offset();
        assert!(offset.y < px(0.));
        let many = capture(popup, cx, output, "deleted-many");
        let bounds = view.read(cx).chrome_bounds.borrow();
        let tail = bounds["query-permanent-delete"];
        assert!(bounds["query-browse-open"].right() < tail.left());
        assert_eq!(tail.size, size(px(23.), px(23.)));
        drop(bounds);
        click(popup, cx, tail.center());
        assert!(popup.has_active_prompt());
        draw(popup, cx);
        key(popup, cx, "escape", false);
        (many, offset)
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        assert!(!v.permanent_prompt && !popup.has_active_prompt());
        assert_eq!(v.query, "needle");
        assert_eq!(v.menu_scroll.offset(), offset);
        assert!(v.note_row_focus[1].is_focused(popup));
        assert_eq!(v.current.envelope.note_id, original);
        assert_eq!(v.note_rows(true).len(), 9);
    }).unwrap()).unwrap();

    let mut filtered = Vec::new();
    for (query, name, count) in [("no-such-deleted-note", "deleted-empty", 0), ("workshop-long-key", "deleted-one", 1)] {
        filter_browse(view, cx, handle, query).await;
        filtered.push(cx.update(|parent, cx| handle.update(cx, |_, popup, cx| {
            assert_eq!(view.read(cx).note_rows(true).len(), count);
            assert_centered(parent, popup, cx);
            capture(popup, cx, output, name)
        }).unwrap()).unwrap());
    }
    #[cfg(windows)]
    {
        let client_height = |frame: &serde_json::Value| frame["clientRect"][3].as_i64().unwrap();
        assert!(client_height(&filtered[0]) < client_height(&filtered[1]) && client_height(&filtered[1]) < client_height(&many));
    }
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let field = view.read(cx).field.read(cx).focus_handle(cx);
        popup.focus(&field, cx);
        key(popup, cx, "enter", false);
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        assert_eq!(v.current.envelope.note_id, long);
        assert!(v.store.read(&long).unwrap().deleted_at.is_none());
        v.panel(Panel::Deleted, w, cx);
    })).unwrap();
    draw_parent(cx).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    filter_browse(view, cx, handle, twin_title).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        draw(popup, cx);
        assert_eq!(view.read(cx).note_rows(true).len(), 2);
        let sort = view.read(cx).chrome_bounds.borrow()["query-sort"].center();
        click(popup, cx, sort);
    }).unwrap()).unwrap();
    filter_browse(view, cx, handle, "alpha-only").await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        assert_eq!(view.read(cx).note_rows(true)[0].id, alpha);
        draw(popup, cx);
        key(popup, cx, "tab", false);
        key(popup, cx, "tab", false);
        assert!(view.read(cx).note_row_focus[1].is_focused(popup));
        capture(popup, cx, output, "deleted-tail-focus");
        let at = view.read(cx).chrome_bounds.borrow()["query-permanent-delete"].center();
        popup.dispatch_event(MouseMoveEvent { position: at, ..Default::default() }.to_platform_input(), cx);
        capture(popup, cx, output, "deleted-tail-hover-focus");
    }).unwrap()).unwrap();
    cx.background_executor().timer(Duration::from_millis(550)).await;
    let (path, moved) = cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        capture(popup, cx, output, "deleted-tail-tooltip");
        key(popup, cx, "enter", false);
        popup.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
        assert!(popup.has_active_prompt());
        let (detail, prompt) = probe.borrow().as_ref().unwrap().clone();
        assert!(detail.contains(twin_title) && (detail.contains("images") || detail.contains("图片")));
        assert!(detail.contains("cannot be undone") || detail.contains("无法撤销"));
        let v = view.read(cx);
        assert!(v.store.asset_path(&alpha, &asset).unwrap().exists());
        assert_eq!(v.current.envelope.note_id, long);
        let path = v.store.note_dir(&alpha).unwrap();
        let moved = path.with_extension("fixture-hold");
        std::fs::rename(&path, &moved).unwrap();
        prompt.update(cx, |_, cx| cx.emit(PromptResponse(1)));
        (path, moved)
    }).unwrap()).unwrap();
    settle_delete_prompt(view, cx).await;
    std::fs::rename(&moved, &path).unwrap();
    draw_parent(cx).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        assert!(v.error_text().is_some());
        assert_eq!(v.note_rows(true)[0].id, alpha);
        assert!(v.store.asset_path(&alpha, &asset).unwrap().exists());
        assert!(v.field.read(cx).focus_handle(cx).is_focused(popup));
        draw(popup, cx);
        key(popup, cx, "tab", false);
        key(popup, cx, "tab", false);
        draw(popup, cx);
        assert!(view.read(cx).note_row_focus[1].is_focused(popup));
        key(popup, cx, "enter", false);
        popup.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
        assert!(popup.has_active_prompt());
        let prompt = probe.borrow().as_ref().unwrap().1.clone();
        prompt.update(cx, |_, cx| cx.emit(PromptResponse(1)));
    }).unwrap()).unwrap();
    settle_delete_prompt(view, cx).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        assert!(!v.store.note_dir(&alpha).unwrap().exists());
        assert_eq!(v.store.read(&beta).unwrap().snapshot.doc.title(), twin_title);
        assert!(v.store.read(&beta).unwrap().deleted_at.is_some());
        assert!(v.error_text().is_none());
        assert!(v.field.read(cx).focus_handle(cx).is_focused(popup));
        assert_eq!(v.query, "alpha-only");
        assert_eq!(v.current.envelope.note_id, long);
        cx.reset_prompt_builder();
    }).unwrap()).unwrap();
    std::fs::write(output.join("deleted-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "empty":filtered[0], "one":filtered[1], "many":many,
        "restored":long, "deletedWithAsset":alpha, "sameTitleRetained":beta,
        "checks":["selected row has a separate 25px pointer target", "cancel preserves query, scroll and tail focus", "Enter on the query restores the selected note", "Tab and Enter open the target confirmation", "filesystem failure restores the result and allows retry", "only the confirmed same-title note and its images are removed", "confirmation returns focus to the query if its row disappears"],
        "prompt":"fixture GPUI prompt renderer intercepts product title, buttons and callback without opening a foreground OS dialog"
    })).unwrap()).unwrap();
}

pub(super) async fn reopen_pinned(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path) {
    draw_parent(cx).await;
    cx.background_executor().timer(Duration::from_millis(165)).await;
    cx.update(|parent, cx| {
        let v = view.read(cx);
        let id = v.note_rows(false)[0].id.clone();
        let note = v.store.read(&id).unwrap();
        assert!(note.pinned && note.deleted_at.is_none());
        let popup = v.fixture_popup().expect("Browse after process restart");
        let frame = popup.update(cx, |_, w, cx| {
            assert_centered(parent, w, cx);
            capture(w, cx, output, "reopened-pinned")
        }).unwrap();
        std::fs::write(output.join("reopened-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "pinnedId":id,"pinned":note.pinned,"modifiedAt":note.modified_at,"popup":frame
        })).unwrap()).unwrap();
    }).unwrap();
}

fn assert_selected_visible(v: &NotesWindow) {
    let visible = v.menu_scroll.bounds();
    let painted = v.chrome_bounds.borrow()["query-selected-result"];
    assert!(painted.top() >= visible.top() - px(1.));
    assert!(painted.bottom() <= visible.bottom() + px(1.));
}

#[cfg(windows)]
fn query_hit(w: &Window, x: i32, y: i32) -> isize {
    use windows::Win32::{Foundation::{LPARAM, POINT}, Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{SendMessageW, WM_NCHITTEST}};
    let hwnd = native::handle(w);
    let mut position = POINT { x, y };
    assert!(unsafe { ClientToScreen(hwnd, &mut position) }.as_bool());
    let packed = (position.x & 0xffff) | ((position.y & 0xffff) << 16);
    unsafe { SendMessageW(hwnd, WM_NCHITTEST, None, Some(LPARAM(packed as isize))).0 }
}

#[cfg(windows)]
async fn browse_save_overlap(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, handle: AnyWindowHandle) {
    use std::os::windows::fs::OpenOptionsExt as _;

    settle_note_save(view, cx).await;
    let (a, b, editor_id, saved_time, lock) = cx.update(|_, cx| {
        let v = view.read(cx);
        let rows = v.note_rows(false);
        let a = rows.iter().find(|row| row.title == "Field note 02").unwrap();
        let b = rows.iter().find(|row| row.title == "Field note 01").unwrap();
        let path = v.store.note_dir(&a.id).unwrap().join("note.json");
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap();
        (a.id.clone(), b.id.clone(), v.current.envelope.note_id.clone(), a.modified, lock)
    }).unwrap();

    cx.update(|w, cx| view.update(cx, |v, cx| {
        assert!(v.save_task.is_none());
        v.others.get_mut(&a).unwrap().editor.replace(" · saved later").unwrap();
        v.change_browse_note(&a, Some(true), w, cx);
        v.change_browse_note(&b, Some(true), w, cx);
        assert!(v.save_task.is_some() && v.others[&b].list_change.is_some());
    })).unwrap();
    settle_note_save(view, cx).await;
    drop(lock);
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let rows = v.note_rows(false);
        assert_eq!(rows.iter().find(|row| row.id == a).unwrap().modified, saved_time);
        assert!(v.others[&a].editor.modified_at > saved_time);
        assert!(!v.store.read(&a).unwrap().pinned && !v.store.read(&b).unwrap().pinned);
        assert!(v.error_text().is_some() && v.others[&b].list_change.is_none());
        v.change_browse_note(&b, Some(true), w, cx);
    })).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let updated = v.note_rows(false).into_iter().find(|row| row.id == a).unwrap().modified;
        assert_eq!(updated, v.store.read(&a).unwrap().modified_at);
        assert!(updated > saved_time && v.store.read(&b).unwrap().pinned);
        v.change_browse_note(&b, Some(false), w, cx);
    })).unwrap();
    settle_note_save(view, cx).await;

    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.menu_cursor = v.note_rows(false).iter().position(|row| row.id == b).unwrap();
            v.change_browse_note(&a, Some(true), w, cx);
            assert!(v.save_task.is_some());
        });
        handle.update(cx, |_, popup, cx| {
            draw(popup, cx);
            let trash = view.read(cx).note_row_focus[1].clone();
            popup.focus(&trash, cx);
        }).unwrap();
    }).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        let rows = v.note_rows(false);
        assert_eq!(rows[0].id, a);
        assert_eq!(rows[v.menu_cursor].id, b);
        assert!(v.note_row_focus[1].is_focused(popup));
        draw(popup, cx);
        key(popup, cx, "enter", false);
        popup.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|w, cx| view.update(cx, |v, cx| {
        assert!(v.store.read(&a).unwrap().deleted_at.is_none());
        assert!(v.store.read(&b).unwrap().deleted_at.is_some());
        assert_eq!(v.current.envelope.note_id, editor_id);
        v.others.get_mut(&b).unwrap().set_deleted(false).unwrap();
        v.change_browse_note(&a, Some(false), w, cx);
    })).unwrap();
    settle_note_save(view, cx).await;
}

async fn browse_polish(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, output: &std::path::Path) {
    let before = cx.update(|w, cx| {
        let (_, work, scale) = native::popup_space(w, cx).unwrap();
        native::place_popup(w, popup::Placement {
            bounds: Bounds::new(work.origin + point(px(160.), px(160.)), w.viewport_size()),
            scale,
            travel: px(0.),
        }, cx);
        view.update(cx, |v, cx| {
            let mut notes = vec![
                "Design audit\nDesign audit".to_owned(),
                "Workshop planning with a deliberately long title that must truncate before the modification time\nLog entry\nThe epoxy clamp is ready for collection.".into(),
            ];
            notes.extend((1..=12).map(|i| format!("Field note {i:02}\nMeasurements for the test fixture")));
            for (index, text) in notes.into_iter().enumerate() {
                let mut envelope = Envelope::blank();
                envelope.modified_at = model::now().saturating_sub((index as u64 + 1) * 142 * 60_000);
                let mut editor = model::Editor::new(&envelope).unwrap();
                editor.replace(&text).unwrap();
                envelope.snapshot = editor.state;
                v.store.save(&envelope).unwrap();
                v.others.insert(envelope.note_id.clone(), Session::new(envelope, true).unwrap());
            }
            v.select(6, 0, w, cx);
            v.current.editor.state.clone()
        })
    }).unwrap();
    cx.update(|w, cx| key(w, cx, "f", true)).unwrap();
    draw_parent(cx).await;
    cx.background_executor().timer(Duration::from_millis(160)).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    cx.update(|_, cx| handle.update(cx, |_, w, cx| {
        capture(w, cx, output, "browse-many");
        key(w, cx, "up", false);
        assert_eq!(view.read(cx).menu_cursor + 1, view.read(cx).query_count());
        draw(w, cx);
        draw(w, cx);
        assert_selected_visible(view.read(cx));
        capture(w, cx, output, "browse-last-selected");
        let field = view.read(cx).field.clone();
        let sort = view.read(cx).chrome_bounds.borrow()["query-sort"].center();
        field.update(cx, |f, cx| f.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx));
        click(w, cx, sort);
        assert_eq!(view.read(cx).reading.sort_order, notes::preferences::SortOrder::Modified);
        assert!(field.read(cx).focus_handle(cx).is_focused(w));
        field.update(cx, |f, cx| f.replace_and_mark_text_in_range(None, "", None, w, cx));
        draw(w, cx);
        key(w, cx, "tab", false);
        assert!(!field.read(cx).focus_handle(cx).is_focused(w));
        key(w, cx, "enter", false);
        w.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
        assert_eq!(view.read(cx).reading.sort_order, notes::preferences::SortOrder::Created);
        draw(w, cx);
        let sort = view.read(cx).chrome_bounds.borrow()["query-sort"].center();
        click(w, cx, sort);
        assert_eq!(view.read(cx).store.preferences().unwrap().sort_order, notes::preferences::SortOrder::Title);
        assert!(field.read(cx).focus_handle(cx).is_focused(w));
    }).unwrap()).unwrap();
    #[cfg(windows)]
    browse_save_overlap(view, cx, handle).await;
    let mut frames = Vec::new();
    for (query, name, count) in [
        ("Design audit", "browse-title-only", 1),
        ("epoxy", "browse-body-hit", 1),
        ("xyz-not-present", "browse-empty", 0),
    ] {
        filter_browse(view, cx, handle, query).await;
        frames.push(cx.update(|parent, cx| handle.update(cx, |_, popup, cx| {
            assert_eq!(view.read(cx).query_count(), count);
            assert_centered(parent, popup, cx);
            assert!(view.read(cx).field.read(cx).focus_handle(cx).is_focused(popup));
            capture(popup, cx, output, name)
        }).unwrap()).unwrap());
    }
    filter_browse(view, cx, handle, "epoxy").await;
    let (pinned_id, editor_id, modified_before) = cx.update(|_, cx| {
        let v = view.read(cx);
        let pin = v.note_rows(false).remove(0).id;
        (pin.clone(), v.current.envelope.note_id.clone(), v.store.read(&pin).unwrap().modified_at)
    }).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = cx.update(|_, cx| {
            let path = view.read(cx).store.note_dir(&pinned_id).unwrap().join("note.json");
            std::fs::OpenOptions::new().read(true).share_mode(0).open(path).unwrap()
        }).unwrap();
        cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
            draw(popup, cx);
            let at = view.read(cx).chrome_bounds.borrow()["query-pin"].center();
            click(popup, cx, at);
        }).unwrap()).unwrap();
        settle_note_save(view, cx).await;
        drop(lock);
        cx.update(|_, cx| {
            let v = view.read(cx);
            assert!(!v.store.read(&pinned_id).unwrap().pinned);
            assert!(v.error_text().is_some() && v.current.envelope.note_id == editor_id);
        }).unwrap();
    }
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        draw(popup, cx);
        key(popup, cx, "tab", false);
        key(popup, cx, "tab", false);
        draw(popup, cx);
        assert!(view.read(cx).note_row_focus[0].is_focused(popup));
        key(popup, cx, "enter", false);
        popup.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert!(v.store.read(&pinned_id).unwrap().pinned);
        handle.update(cx, |_, popup, cx| {
            draw(popup, cx);
            assert!(view.read(cx).note_row_focus[0].is_focused(popup));
            key(popup, cx, "enter", false);
            popup.dispatch_event(KeyUpEvent { keystroke: Keystroke { key: "enter".into(), ..Default::default() } }.to_platform_input(), cx);
        }).unwrap();
    }).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        assert!(!view.read(cx).store.read(&pinned_id).unwrap().pinned);
        draw(popup, cx);
        let at = view.read(cx).chrome_bounds.borrow()["query-pin"].center();
        click(popup, cx, at);
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    filter_browse(view, cx, handle, "").await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        let saved = v.store.read(&pinned_id).unwrap();
        assert!(saved.pinned && saved.modified_at == modified_before);
        assert_eq!(v.note_rows(false)[0].id, pinned_id);
        assert_eq!(v.current.envelope.note_id, editor_id);
        assert_eq!(v.current.editor.state, before);
        capture(popup, cx, output, "browse-pinned");
        key(popup, cx, "down", false);
        capture(popup, cx, output, "browse-pinned-unselected");
        assert_eq!(view.read(cx).menu_cursor, 1);
        let row = view.read(cx).chrome_bounds.borrow()["query-selected-result"];
        popup.dispatch_event(MouseMoveEvent {
            position: row.center() - point(px(0.), px(46.)),
            ..Default::default()
        }.to_platform_input(), cx);
        draw(popup, cx);
        assert_eq!(view.read(cx).menu_cursor, 0);
        capture(popup, cx, output, "browse-pinned-hover");
        key(popup, cx, "escape", false);
    }).unwrap()).unwrap();
    wait_removed(handle, cx).await;
    cx.update(|w, cx| key(w, cx, "f", true)).unwrap();
    draw_parent(cx).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        assert_eq!(view.read(cx).note_rows(false)[0].id, pinned_id);
        draw(popup, cx);
        let at = view.read(cx).chrome_bounds.borrow()["query-trash"].center();
        click(popup, cx, at);
    }).unwrap()).unwrap();
    settle_note_save(view, cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.current.editor.state, before);
        assert_eq!(v.current.envelope.note_id, editor_id);
        assert!(v.store.read(&pinned_id).unwrap().deleted_at.is_some());
        view.update(cx, |v, cx| v.panel(Panel::Deleted, w, cx));
    }).unwrap();
    draw_parent(cx).await;
    let deleted = cx.update(|_, cx| {
        assert_eq!(view.read(cx).note_rows(true)[0].id, pinned_id);
        view.read(cx).fixture_popup().unwrap()
    }).unwrap();
    cx.update(|_, cx| deleted.update(cx, |_, popup, cx| draw(popup, cx)).unwrap()).unwrap();
    cx.background_executor().timer(Duration::from_millis(165)).await;
    cx.update(|_, cx| deleted.update(cx, |_, popup, cx| {
        capture(popup, cx, output, "browse-recently-deleted");
        key(popup, cx, "enter", false);
    }).unwrap()).unwrap();
    draw_parent(cx).await;
    settle_note_save(view, cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.current.envelope.note_id, pinned_id);
        assert!(v.store.read(&pinned_id).unwrap().deleted_at.is_none());
        key(w, cx, "f", true);
    }).unwrap();
    draw_parent(cx).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    filter_browse(view, cx, handle, "随手记一行").await;
    cx.update(|_, cx| handle.update(cx, |_, popup, cx| {
        let v = view.read(cx);
        assert_eq!(v.note_rows(false)[0].id, editor_id);
        draw(popup, cx);
        let at = view.read(cx).chrome_bounds.borrow()["query-browse-open"].center();
        click(popup, cx, at);
    }).unwrap()).unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.focus.is_focused(w) && v.panel == Panel::Editor);
        assert_eq!(v.current.envelope.note_id, editor_id);
        assert_eq!(v.current.editor.state, before);
        key(w, cx, "f", true);
    }).unwrap();
    draw_parent(cx).await;
    let handle = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    cx.update(|_, cx| handle.update(cx, |_, w, cx| key(w, cx, "escape", false)).unwrap()).unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.focus.is_focused(w) && v.panel == Panel::Editor);
        assert_eq!(v.current.editor.state, before);
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.byte_len();
            v.select(end, end, w, cx);
            v.replace_text_in_range(None, " · saved before current-note trash", w, cx);
        });
        key(w, cx, "f", true);
    }).unwrap();
    draw_parent(cx).await;
    let current_query = cx.update(|_, cx| view.read(cx).fixture_popup().unwrap()).unwrap();
    filter_browse(view, cx, current_query, "saved before current-note trash").await;
    cx.update(|_, cx| current_query.update(cx, |_, popup, cx| {
        assert_eq!(view.read(cx).note_rows(false)[0].id, editor_id);
        draw(popup, cx);
        let at = view.read(cx).chrome_bounds.borrow()["query-trash"].center();
        click(popup, cx, at);
    }).unwrap()).unwrap();
    draw_parent(cx).await;
    settle_note_save(view, cx).await;
    cx.update(|_, cx| {
        let v = view.read(cx);
        let note = v.store.read(&editor_id).unwrap();
        assert!(note.deleted_at.is_some());
        assert!(note.snapshot.doc.plain().ends_with("saved before current-note trash"));
        assert_ne!(v.current.envelope.note_id, editor_id);
    }).unwrap();
    std::fs::write(output.join("query-polish-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "titleOnly":frames[0], "bodyHit":frames[1], "empty":frames[2],
        "pinnedId":pinned_id, "originalEditorId":editor_id, "saveOverlapWindows":cfg!(windows),
        "checks":["last Browse option scrolls fully into view", "body text still matches the title and date row", "real save failure retains pin on Windows, retry commits", "keyboard Unpin persists", "pin leaves editor and modification time intact and ranks first after reopening", "pointer selects the pinned row without opening it", "row-end Trash writes only the target and restore preserves its identity", "row body opens separate target and Escape restores reversed selection", "current-note Trash settles new content before switching"]
    })).unwrap()).unwrap();
}

pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let (before, parent) = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                v.summon_focus(w, cx, false);
                v.select(6, 0, w, cx);
            });
            let parent = capture(w, cx, output, "short-note");
            (view.read(cx).current.editor.state.clone(), parent)
        })
        .unwrap();
    cx.update(|w, cx| key(w, cx, "f", true)).unwrap();
    cx.update(|w, cx| draw(w, cx)).unwrap();
    let (browse, browse_rect) = cx
        .update(|parent, cx| {
            let handle = view.read(cx).fixture_popup().expect("native Browse window");
            let rect = handle
                .update(cx, |_, w, cx| {
                    assert_centered(parent, w, cx);
                    let field = view.read(cx).field.clone();
                    assert!(field.read(cx).focus_handle(cx).is_focused(w));
                    #[cfg(windows)]
                    if !view.read(cx).reduced { show_offscreen(w); }
                    let rect = capture(w, cx, output, "browse-opening");
                    #[cfg(windows)]
                    native::hide(w);
                    field.update(cx, |f, cx| f.replace_text_in_range(None, "emoji", w, cx));
                    rect
                })
                .unwrap();
            (handle, rect)
        })
        .unwrap();
    cx.update(|_, cx| {
        let owner = view.read(cx).main.as_ref().unwrap().clone();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |m, cx| m.summon_notes(true, cx));
        });
    })
    .unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "wrong owner", w, cx)
        });
        assert_eq!(view.read(cx).current.editor.state, before);
        assert_eq!(view.read(cx).fixture_popup(), Some(browse));
        assert!(!view.read(cx).focus.is_focused(w));
        browse
            .update(cx, |_, w, cx| {
                let field = view.read(cx).field.clone();
                assert!(field.read(cx).focus_handle(cx).is_focused(w));
                assert_eq!(field.read(cx).value().as_str(), "emoji");
            })
            .unwrap();
    })
    .unwrap();
    draw_parent(cx).await;
    cx.background_executor().timer(Duration::from_millis(155)).await;
    cx.update(|_, cx| browse.update(cx, |_, popup, cx| draw(popup, cx)).unwrap()).unwrap();
    let browse_settled = cx.update(|_, cx| {
        browse.update(cx, |_, w, cx| {
            let frame = capture(w, cx, output, "browse-popup");
            key(w, cx, "escape", false);
            frame
        }).unwrap()
    }).unwrap();
    cx.update(|w, cx| draw(w, cx)).unwrap();
    wait_removed(browse, cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state, before);
        assert!(v.fixture_popup().is_none());
        let action = v.header_focus[0].clone();
        w.focus(&action, cx);
        draw(w, cx);
        key(w, cx, "enter", false);
        w.dispatch_event(KeyUpEvent {
            keystroke: Keystroke { key: "enter".into(), ..Default::default() },
        }.to_platform_input(), cx);
        assert!(view.read(cx).panel == Panel::Format);
    }).unwrap();
    draw_parent(cx).await;
    let (actions, actions_rect) = cx.update(|parent, cx| {
        capture(parent, cx, output, "actions-parent");
        let actions = view.read(cx).fixture_popup().expect("native action window");
        let rect = actions.update(cx, |_, w, cx| {
            assert_centered(parent, w, cx);
            assert!(view.read(cx).field.read(cx).focus_handle(cx).is_focused(w));
            #[cfg(windows)]
            if !view.read(cx).reduced {
                let foreground = show_offscreen(w);
                let sample = capture(w, cx, output, "actions-opening");
                assert_eq!(sample["foreground"], foreground);
                return sample;
            }
            capture(w, cx, output, "actions-opening")
        }).unwrap();
        (actions, rect)
    }).unwrap();
    cx.background_executor().timer(Duration::from_millis(38)).await;
    let actions_mid = cx.update(|_, cx| actions.update(cx, |_, popup, cx| {
        capture(popup, cx, output, "actions-mid")
    }).unwrap()).unwrap();
    cx.background_executor().timer(Duration::from_millis(125)).await;
    cx.update(|_, cx| actions.update(cx, |_, popup, cx| draw(popup, cx)).unwrap()).unwrap();
    let actions_settled = cx.update(|w, cx| {
        view.update(cx, |v, cx| v.replace_text_in_range(None, "wrong action owner", w, cx));
        assert_eq!(view.read(cx).current.editor.state, before);
        actions.update(cx, |_, w, cx| {
            let frame = capture(w, cx, output, "actions-popup");
            #[cfg(windows)]
            {
                assert_eq!(query_hit(w, 2, 26), -1);
                assert_eq!(query_hit(w, 50, 26), 1);
            }
            #[cfg(windows)]
            native::hide(w);
            key(w, cx, "up", false);
            assert_eq!(view.read(cx).menu_cursor + 1, view.read(cx).query_count());
            draw(w, cx);
            draw(w, cx);
            assert_selected_visible(view.read(cx));
            capture(w, cx, output, "actions-last-selected");
            let field = view.read(cx).field.clone();
            field.update(cx, |f, cx| f.replace_text_in_range(None, "粗体", w, cx));
            assert_eq!(field.read(cx).value().as_str(), "粗体");
            key(w, cx, "down", false);
            frame
        }).unwrap()
    }).unwrap();
    draw_parent(cx).await;
    let actions_filtered = cx.update(|_, cx| {
        actions.update(cx, |_, w, cx| {
            let frame = capture(w, cx, output, "actions-filtered");
            #[cfg(windows)]
            if !view.read(cx).reduced { show_offscreen(w); }
            key(w, cx, "escape", false);
            frame
        }).unwrap()
    }).unwrap();
    draw_parent(cx).await;
    cx.update(|_, cx| {
        let _ = actions.update(cx, |_, popup, cx| draw(popup, cx));
    }).unwrap();
    let actions_closing = cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.panel == Panel::Editor && v.focus.is_focused(w));
        assert_eq!(v.current.editor.state, before);
        assert!(v.fixture_popup().is_none());
        if !v.reduced {
            Some(actions.update(cx, |_, popup, cx| {
                assert!(!view.read(cx).field.read(cx).focus_handle(cx).is_focused(popup));
                #[cfg(windows)]
                {
                    let snapshot = native::snapshot(popup);
                    assert_eq!(snapshot["visible"], true);
                    assert_eq!(snapshot["hitLeft"], -1);
                    assert_eq!(query_hit(popup, 50, 26), -1);
                }
                capture(popup, cx, output, "actions-closing")
            }).unwrap())
        } else {
            assert!(actions.update(cx, |_, _, _| ()).is_err());
            None
        }
    }).unwrap();
    if let Some(closing) = &actions_closing {
        assert!((5. ..=8.).contains(&(y(&actions_settled) - y(&actions_rect))));
        assert!(y(&actions_mid) >= y(&actions_rect) && y(&actions_mid) <= y(&actions_settled));
        assert!(y(closing) < y(&actions_filtered));
        let distance = y(&browse_settled) - y(&browse_rect);
        assert!((5. ..=8.).contains(&distance), "Browse travel: {distance}");
    } else {
        assert_eq!(y(&actions_settled), y(&actions_rect));
        assert_eq!(y(&browse_settled), y(&browse_rect));
    }
    wait_removed(actions, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.select(0, v.current.editor.state.doc.byte_len(), w, cx);
            v.replace_text_in_range(None, "随手记一行\n", w, cx);
            v.replace_text_in_range(None, "/", w, cx);
        });
    })
    .unwrap();
    draw_parent(cx).await;
    draw_parent(cx).await;
    let (slash, slash_rect) = cx
        .update(|w, cx| {
            let v = view.read(cx);
            assert!(v.focus.is_focused(w));
            let handle = v.fixture_popup().expect("native slash window");
            capture(w, cx, output, "slash-parent");
            let rect = handle
                .update(cx, |_, w, cx| capture(w, cx, output, "slash-popup"))
                .unwrap();
            (handle, rect)
        })
        .unwrap();
    cx.update(|w, cx| {
        key(w, cx, "up", false);
        slash.update(cx, |_, popup, cx| {
            draw(popup, cx);
            draw(popup, cx);
            let v = view.read(cx);
            let menu = v.menu_scroll.bounds();
            let row = v.chrome_bounds.borrow()["slash-selected"];
            assert!(v.menu_scroll.max_offset().y > px(0.));
            assert!(row.top() >= menu.top() - px(1.) && row.bottom() <= menu.bottom() + px(1.));
            capture(popup, cx, output, "slash-last-selected");
        }).unwrap();
        view.update(cx, |v, cx| v.replace_text_in_range(None, "no-match-which-is-not-a-format", w, cx));
    }).unwrap();
    draw_parent(cx).await;
    let slash_empty = cx.update(|w, cx| {
        let v = view.read(cx);
        assert!(v.slash_actions().is_empty());
        let frame = slash.update(cx, |_, popup, cx| capture(popup, cx, output, "slash-empty")).unwrap();
        view.update(cx, |v, cx| {
            let end = v.current.editor.state.doc.plain().encode_utf16().count();
            v.replace_text_in_range(Some(end - "no-match-which-is-not-a-format".len()..end), "bold", w, cx);
        });
        frame
    }).unwrap();
    draw_parent(cx).await;
    let slash_one = cx.update(|_, cx| {
        assert_eq!(view.read(cx).slash_actions().len(), 1);
        slash.update(cx, |_, popup, cx| capture(popup, cx, output, "slash-single")).unwrap()
    }).unwrap();
    #[cfg(windows)]
    {
        let height = |frame: &serde_json::Value| frame["clientRect"][3].as_i64().unwrap();
        assert!(height(&slash_empty) < height(&slash_one) && height(&slash_one) < height(&slash_rect));
    }
    let parent_origin = cx.update(|w, cx| {
        let (at, work, scale) = native::popup_space(w, cx).unwrap();
        native::place_popup(w, popup::Placement {
            bounds: Bounds::new(point(at.x, work.bottom() - px(105.)), w.viewport_size()),
            scale, travel: px(0.),
        }, cx);
        at
    }).unwrap();
    draw_parent(cx).await;
    let slash_above = cx.update(|w, cx| {
        let (above_parent_origin, work, scale) = native::popup_space(w, cx).unwrap();
        let (anchor, _) = view.read(cx).slash.as_ref().unwrap().anchor.unwrap();
        let frame = slash.update(cx, |_, popup, cx| {
            let (at, _, _) = native::popup_space(popup, cx).unwrap();
            assert!(at.y + popup.viewport_size().height <= above_parent_origin.y + anchor.y);
            assert!(at.y >= work.top());
            capture(popup, cx, output, "slash-above");
            native::snapshot(popup)
        }).unwrap();
        // Reposition through the same native path before continuing the editor exercise.
        native::place_popup(w, popup::Placement { bounds: Bounds::new(parent_origin, w.viewport_size()), scale, travel: px(0.) }, cx);
        frame
    }).unwrap();
    cx.update(|w, cx| {
        assert!(view.read(cx).current.editor.state.doc.plain().ends_with("/bold"));
        key(w, cx, "enter", false);
        assert!(
            !view
                .read(cx)
                .current
                .editor
                .state
                .doc
                .plain()
                .contains("/bold")
        );
    })
    .unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        assert!(slash.update(cx, |_, _, _| ()).is_err());
        key(w, cx, "f", true);
    })
    .unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| assert!(v.capture_visibility(true, w, cx)));
        assert!(!view.read(cx).visible);
        assert!(view.read(cx).fixture_popup().is_some());
        view.update(cx, |v, cx| {
            v.capture_visibility(false, w, cx);
        });
        assert!(view.read(cx).visible);
    })
    .unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        click(w, cx, point(px(24.), px(64.)));
        assert!(view.read(cx).panel == Panel::Editor && view.read(cx).focus.is_focused(w));
        assert!(view.read(cx).fixture_popup().is_none());
    })
    .unwrap();
    cx.update(|w, cx| {
        let (_, work, scale) = native::popup_space(w, cx).unwrap();
        let size = size(w.viewport_size().width, px(MIN_WINDOW_HEIGHT));
        let origin = point(work.right() - size.width + px(30.), work.bottom() - size.height - px(8.));
        native::place_popup(
            w,
            popup::Placement {
                bounds: Bounds::new(origin, size),
                scale,
                travel: px(0.),
            },
            cx,
        );
        key(w, cx, "f", true);
    })
    .unwrap();
    cx.update(|w, cx| draw(w, cx)).unwrap();
    let edge_first = cx.update(|_, cx| {
        view.read(cx).fixture_popup().unwrap().update(cx, |_, popup, cx| {
            capture(popup, cx, output, "above-opening")
        }).unwrap()
    }).unwrap();
    cx.background_executor().timer(Duration::from_millis(170)).await;
    cx.update(|_, cx| {
        view.read(cx).fixture_popup().unwrap().update(cx, |_, popup, cx| draw(popup, cx)).unwrap()
    }).unwrap();
    let (edge_handle, edge) = cx
        .update(|w, cx| {
            let (parent_origin, work, _) = native::popup_space(w, cx).unwrap();
            let handle = view
                .read(cx)
                .fixture_popup()
                .expect("Browse at bottom of work area");
            let frame = handle
                .update(cx, |_, popup, cx| {
                    let (at, _, _) = native::popup_space(popup, cx).unwrap();
                    let bounds = Bounds::new(at, popup.viewport_size());
                    assert!(bounds.top() < parent_origin.y);
                    assert!(bounds.right() <= work.right() - px(7.) && bounds.bottom() <= work.bottom());
                    let frame = capture(popup, cx, output, "above-settled");
                    #[cfg(windows)]
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                        PostMessageW(
                            Some(native::handle(popup)),
                            WM_CLOSE,
                            Default::default(),
                            Default::default(),
                        )
                        .unwrap();
                    }
                    #[cfg(not(windows))]
                    key(popup, cx, "escape", false);
                    frame
                })
                .unwrap();
            (handle, frame)
        })
        .unwrap();
    cx.update(|_, cx| {
        let shift = y(&edge_first) - y(&edge);
        if view.read(cx).reduced { assert_eq!(shift, 0.); }
        else { assert!((5. ..=8.).contains(&shift), "mirrored travel: {shift}"); }
    }).unwrap();
    draw_parent(cx).await;
    cx.update(|w, cx| {
        assert!(view.read(cx).panel == Panel::Editor && view.read(cx).focus.is_focused(w));
        assert!(view.read(cx).fixture_popup().is_none());
        key(w, cx, "f", true);
        draw(w, cx);
    })
    .unwrap();
    cx.update(|w, cx| {
        let reopened = view.read(cx).fixture_popup().expect("reopened Browse");
        assert_ne!(reopened, edge_handle);
        assert!(edge_handle.update(cx, |_, _, _| ()).is_err());
        reopened.update(cx, |_, popup, cx| {
            assert!(view.read(cx).field.read(cx).focus_handle(cx).is_focused(popup));
            key(popup, cx, "escape", false);
        }).unwrap();
        let owner = view.downgrade();
        w.defer(cx, move |w, cx| {
            owner.update(cx, |v, cx| assert!(v.capture_visibility(true, w, cx))).unwrap();
        });
    }).unwrap();
    cx.update(|w, cx| {
        assert!(!view.read(cx).visible);
        assert!(cx.windows().len() == 1);
        view.update(cx, |v, cx| { v.capture_visibility(false, w, cx); });
    }).unwrap();
    std::fs::write(output.join("popup-checks.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "parent":parent,"browse":browse_settled,"actions":actions_settled,"slash":slash_rect,"slashEmpty":slash_empty,"slashSingle":slash_one,"slashAbove":slash_above,"workAreaEdge":edge,
        "motion":{"browseOpening":browse_rect,"actionsOpening":actions_rect,"actionsMid":actions_mid,"actionsFiltered":actions_filtered,"actionsClosing":actions_closing,"aboveOpening":edge_first},
        "checks":["centered Browse and Actions in distinct native windows", "re-summon query retains field focus and original selection", "stale body input rejected in Browse and Actions", "Escape restores editor while outgoing Actions is inert", "slash filter lives at parent caret and Enter executes", "privacy hide and quiet restore", "first parent click dismisses", "mirrored motion under and above anchor", "rapid reopen replaces the retiring window and capture removes the exit immediately"],
        "input":"isolated GPUI dispatch and input callbacks",
        "windowsShadowHitChecks":cfg!(windows).then_some(["live shadow gutter HTTRANSPARENT", "live search header HTCLIENT", "retired search header HTTRANSPARENT with normal motion"])
    })).unwrap()).unwrap();
    browse_polish(view, cx, output).await;
    deleted_rows(view, cx, output).await;
}
