use super::*;
use notes::preferences::{LineSpacing, ReadingFont, Retention, SortOrder};
use std::{cell::RefCell, rc::Rc};
async fn draw(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(35))
        .await;
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
}
async fn settled(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..200 {
        draw(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.save_task.is_none()
                    && v.imports == 0
                    && !v.all_sessions().any(Session::dirty)
                    && !v.current.editor.is_locked()
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("Notes did not settle in isolated preference exercise");
}
async fn completed<T>(
    value: &Rc<RefCell<Option<notes::Result<T>>>>,
    cx: &mut AsyncWindowContext,
) -> notes::Result<T> {
    for _ in 0..200 {
        if let Some(result) = value.borrow_mut().take() {
            return result;
        }
        draw(cx).await;
    }
    panic!("No Notes data completion receipt");
}
pub(super) async fn run(
    view: &Entity<NotesWindow>,
    cx: &mut AsyncWindowContext,
    output: &std::path::Path,
) {
    let main = cx
        .update(|_, cx| view.read(cx).main.as_ref().unwrap().upgrade().unwrap())
        .unwrap();
    let store = cx.update(|_, cx| view.read(cx).store.clone()).unwrap();
    view.update(cx, |v, cx| v.save_now(cx));
    settled(view, cx).await;
    let baseline_caret = cx
        .update(|_, cx| {
            let v = view.read(cx);
            let l = v.layout.as_ref().unwrap();
            f32::from(l.geometry[&l.leaves[0].0].caret_height())
        })
        .unwrap();
    let old_id = cx
        .update(|_, cx| view.read(cx).current.envelope.note_id.clone())
        .unwrap();
    let old_file = store.note_dir(&old_id).unwrap().join("note.json");
    let old_bytes = std::fs::read(&old_file).unwrap();
    let mut prefs = store.preferences().unwrap();
    assert!(prefs.hide_during_capture && !prefs.auto_height);
    assert_eq!(prefs.retention, Retention::Manual);
    prefs.font_size = 19;
    prefs.reading_font = ReadingFont::Serif;
    prefs.line_spacing = LineSpacing::Relaxed;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    draw(cx).await;
    cx.update(|w, cx| {
        let v = view.read(cx);
        assert_eq!(v.reading.font_size, 19);
        assert!(v.reading.line_height() > 30.);
        let l = v.layout.as_ref().unwrap();
        assert!(f32::from(l.geometry[&l.leaves[0].0].caret_height()) > baseline_caret);
        w.render_to_image()
            .unwrap()
            .save(output.join("reading-serif-19-relaxed.png"))
            .unwrap();
    })
    .unwrap();
    assert_eq!(std::fs::read(&old_file).unwrap(), old_bytes);
    let foreground = cx
        .update(|w, cx| {
            native::show_quiet(w);
            view.update(cx, |v, _| v.visible = true);
            native::snapshot(w)["foreground"].clone()
        })
        .unwrap();
    main.update(cx, |m, cx| {
        m.set_notes_capture_hidden(true, cx);
        m.set_notes_capture_hidden(true, cx);
        m.summon_notes(false, cx);
    });
    cx.update(|w, cx| {
        assert!(!view.read(cx).visible);
        #[cfg(windows)]
        assert_eq!(native::snapshot(w)["visible"], false);
    })
    .unwrap();
    main.update(cx, |m, cx| m.set_notes_capture_hidden(false, cx));
    cx.update(|w, cx| {
        assert!(view.read(cx).visible);
        #[cfg(windows)]
        {
            assert_eq!(native::snapshot(w)["visible"], true);
            assert_eq!(native::snapshot(w)["foreground"], foreground);
        }
        native::hide(w);
        view.update(cx, |v, _| v.visible = false);
    })
    .unwrap();
    main.update(cx, |m, cx| {
        m.set_notes_capture_hidden(true, cx);
        m.set_notes_capture_hidden(false, cx);
    });
    assert!(!cx.update(|_, cx| view.read(cx).visible).unwrap());
    prefs.hide_during_capture = false;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    cx.update(|w, cx| {
        native::show_quiet(w);
        view.update(cx, |v, _| v.visible = true);
    })
    .unwrap();
    main.update(cx, |m, cx| m.set_notes_capture_hidden(true, cx));
    cx.update(|w, cx| {
        assert!(view.read(cx).visible);
        #[cfg(windows)]
        assert_eq!(native::snapshot(w)["visible"], true);
    })
    .unwrap();
    main.update(cx, |m, cx| m.set_notes_capture_hidden(false, cx));
    cx.update(|w, _| native::hide(w)).unwrap();
    prefs.hide_during_capture = true;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.visible = true;
            v.panel(Panel::Editor, w, cx);
            v.current
                .editor
                .select(0, v.current.editor.state.doc.byte_len())
                .unwrap();
            v.current.editor.replace("短便签").unwrap();
            v.changed("fixture", Ok(()), w, cx);
        });
        native::resize_quiet(w, size(px(400.), px(440.)), cx);
    })
    .unwrap();
    for _ in 0..4 {
        draw(cx).await;
    }
    assert_eq!(
        cx.update(|w, _| f32::from(w.viewport_size().height))
            .unwrap(),
        440.
    );
    prefs.auto_height = true;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    for _ in 0..5 {
        draw(cx).await;
    }
    let short_height = cx
        .update(|w, _| f32::from(w.viewport_size().height))
        .unwrap();
    assert!(short_height < 440.);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.current
                .editor
                .replace(
                    &"
一行阅读文字"
                        .repeat(12),
                )
                .unwrap();
            v.changed("fixture", Ok(()), w, cx);
        })
    })
    .unwrap();
    for _ in 0..5 {
        draw(cx).await;
    }
    let long_height = cx
        .update(|w, _| f32::from(w.viewport_size().height))
        .unwrap();
    assert!(long_height > short_height);
    prefs.auto_height = false;
    prefs.font_size = 15;
    prefs.reading_font = ReadingFont::System;
    prefs.line_spacing = LineSpacing::Standard;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.current
                .editor
                .select(0, v.current.editor.state.doc.byte_len())
                .unwrap();
            v.current.editor.replace("").unwrap();
            v.current.editor.toggle(Mark::Bold).unwrap();
            v.paste_plain_text("**字面粘贴**").unwrap();
            assert_eq!(v.current.editor.state.doc.plain(), "**字面粘贴**");
            assert!(
                v.current
                    .editor
                    .state
                    .doc
                    .blocks
                    .iter()
                    .flat_map(|b| &b.content)
                    .all(|i| matches!(i,Inline::Text{marks,..} if !marks.bold))
            );
            v.current.editor.undo().unwrap();
            assert_eq!(v.current.editor.state.doc.plain(), "");
            v.current.editor.redo().unwrap();
            v.changed("fixture", Ok(()), w, cx);
            v.save_now(cx);
        })
    })
    .unwrap();
    settled(view, cx).await;
    let mut pictured = Envelope::blank();
    let image = store
        .import_bytes(
            &pictured.note_id,
            include_bytes!("../tests/fixtures/notes/image.png"),
        )
        .unwrap();
    let mut editor = model::Editor::new(&pictured).unwrap();
    editor.replace("含图片的备份原篇").unwrap();
    editor
        .insert_image(image.clone(), "真实附件副本".into())
        .unwrap();
    pictured.snapshot = editor.state;
    store.save(&pictured).unwrap();
    view.update(cx, |v, _| {
        v.others.insert(
            pictured.note_id.clone(),
            Session::new(pictured.clone(), true).unwrap(),
        );
    });
    let backup_result = Rc::new(RefCell::new(None));
    let done = backup_result.clone();
    main.update(cx, |m, cx| {
        m.backup_notes_to(output.to_path_buf(), cx, move |r, _| {
            *done.borrow_mut() = Some(r)
        })
        .unwrap()
    });
    let backup = completed(&backup_result, cx).await.unwrap();
    let preserved = std::fs::read(&old_file).unwrap();
    let restore_result = Rc::new(RefCell::new(None));
    let done = restore_result.clone();
    main.update(cx, |m, cx| {
        m.restore_notes_from(backup.clone(), cx, move |r, _| *done.borrow_mut() = Some(r))
            .unwrap()
    });
    let copies = completed(&restore_result, cx).await.unwrap();
    assert_eq!(copies.len(), 2);
    assert_ne!(copies[0], old_id);
    assert_eq!(std::fs::read(&old_file).unwrap(), preserved);
    let pictured_copy = copies
        .iter()
        .map(|id| store.read(id).unwrap())
        .find(|note| !note.snapshot.doc.assets().is_empty())
        .unwrap();
    assert_eq!(
        std::fs::read(store.asset_path(&pictured_copy.note_id, &image).unwrap()).unwrap(),
        include_bytes!("../tests/fixtures/notes/image.png")
    );
    let mut deleted = Envelope::blank();
    deleted.deleted_at = Some(model::now().saturating_sub(8 * 86_400_000));
    store.save(&deleted).unwrap();
    view.update(cx, |v, _| {
        v.others.insert(
            deleted.note_id.clone(),
            Session::new(deleted.clone(), true).unwrap(),
        );
    });
    assert!(store.read(&deleted.note_id).is_ok());
    prefs.retention = Retention::Days7;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    settled(view, cx).await;
    assert!(!store.note_dir(&deleted.note_id).unwrap().exists());
    prefs.retention = Retention::Manual;
    store.save_preferences(&prefs).unwrap();
    main.update(cx, |m, cx| m.refresh_notes_preferences(&store.preferences().unwrap(), cx).unwrap());
    let mut alphabetical = Vec::new();
    for (title, created, modified) in [("Alpha", 2, 10), ("Zebra", 1, 20)] {
        let mut note = Envelope::blank();
        let mut editor = model::Editor::new(&note).unwrap();
        editor.replace(title).unwrap();
        note.snapshot = editor.state;
        note.created_at = created;
        note.modified_at = modified;
        store.save(&note).unwrap();
        alphabetical.push(note.note_id.clone());
        view.update(cx, |v, _| {
            v.others
                .insert(note.note_id.clone(), Session::new(note, true).unwrap());
        });
    }
    let title_sort = store.update_preferences(|prefs| prefs.sort_order = SortOrder::Title).unwrap();
    store.update_preferences(|prefs| prefs.font_size = 17).unwrap();
    view.update(cx, |v, cx| {
        v.reading = title_sort;
        v.panel = Panel::Browse;
        let ordered: Vec<_> = v
            .note_rows(false)
            .into_iter()
            .filter(|r| alphabetical.contains(&r.id))
            .map(|r| r.id)
            .collect();
        assert_eq!(ordered, alphabetical);
        v.cycle_sort(cx);
        let persisted = store.preferences().unwrap();
        assert_eq!(persisted.sort_order, SortOrder::Modified);
        assert_eq!(persisted.font_size, 17);
        assert_eq!(v.reading.font_size, 17);
        let ordered: Vec<_> = v
            .note_rows(false)
            .into_iter()
            .filter(|r| alphabetical.contains(&r.id))
            .map(|r| r.id)
            .collect();
        assert_eq!(
            ordered,
            vec![alphabetical[1].clone(), alphabetical[0].clone()]
        );
        v.cycle_sort(cx);
        let ordered: Vec<_> = v
            .note_rows(false)
            .into_iter()
            .filter(|r| alphabetical.contains(&r.id))
            .map(|r| r.id)
            .collect();
        assert_eq!(ordered, alphabetical);
        v.panel = Panel::Editor;
    });
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&old_file)
            .unwrap();
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.current.editor.replace("尚未保存").unwrap();
                v.changed("fixture", Ok(()), w, cx);
            })
        })
        .unwrap();
        let failed = Rc::new(RefCell::new(None));
        let done = failed.clone();
        main.update(cx, |m, cx| {
            m.backup_notes_to(output.to_path_buf(), cx, move |r, _| {
                *done.borrow_mut() = Some(r)
            })
            .unwrap()
        });
        assert!(completed(&failed, cx).await.is_err());
        drop(lock);
        view.update(cx, |v, cx| {
            v.message = None;
            v.save_now(cx);
        });
        settled(view, cx).await;
    }
    std::fs::write(output.join("preferences-receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"reading":true,"fixedHeight":440,"autoHeightShort":short_height,"autoHeightLong":long_height,"temporaryCaptureHideRestore":true,"restoredIds":copies,"backup":backup,"retention":true,"plainTextUndo":true,"sortPersisted":true,"systemClipboardTouched":false,"physicalInput":"NOT VERIFIED","platform":std::env::consts::OS})).unwrap()).unwrap();
    let _ = foreground;
}
