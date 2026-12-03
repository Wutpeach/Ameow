//! Deterministic calls through the production view. These are simulated input callbacks.
use super::*;

pub(super) fn begin(v: &mut NotesWindow, w: &mut Window, cx: &mut Context<NotesWindow>) -> String {
    v.panel = Panel::Editor;
    let first = v.current.envelope.note_id.clone();
    let len = v.current.editor.state.doc.byte_len();
    v.current.editor.select(len, 0).unwrap();
    let before = v.current.editor.state.clone();
    v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
    assert!(v.current.snapshot().is_err());
    v.replace_and_mark_text_in_range(None, "", None, w, cx);
    assert_eq!(v.current.editor.state, before);
    v.replace_text_in_range(None, "中文替换", w, cx);
    v.current.editor.undo().unwrap();
    assert_eq!(v.current.editor.state, before);
    v.current.editor.redo().unwrap();
    assert_eq!(v.current.editor.state.doc.plain(), "中文替换");
    v.current.editor.undo().unwrap();
    let len = v.current.editor.state.doc.byte_len();
    v.current.editor.select(len, len).unwrap();
    v.import(
        Import::Bytes(include_bytes!("../tests/fixtures/notes/image.png").to_vec()),
        w,
        cx,
    );
    v.new_note(w, cx);
    v.save_now(cx);
    first
}

async fn saved(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if cx
            .update(|w, cx| {
                w.refresh();
                let _ = w.draw(cx);
                let v = view.read(cx);
                v.imports == 0 && v.save_task.is_none() && v.pending_switch.is_none() && !v.all_sessions().any(Session::dirty)
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("Notes view did not finish serial save/import work");
}

#[cfg(windows)]
async fn external_exit(
    view: &Entity<NotesWindow>,
    main: &Entity<Prototype>,
    cx: &mut AsyncWindowContext,
) {
    use std::os::windows::fs::OpenOptionsExt;
    let (path, gate) = cx
        .update(|_, cx| {
            let v = view.read(cx);
            (
                v.store
                    .note_dir(&v.current.envelope.note_id)
                    .unwrap()
                    .join("note.json"),
                main.read(cx)
                    .downloads
                    .as_ref()
                    .unwrap()
                    .exit_permit
                    .clone(),
            )
        })
        .unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let first = gate.request(ExitKind::Update { interactive: true });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, " · 更新许可失败保留", w, cx)
        });
        main.update(cx, |m, cx| m.poll_notes_exit(cx));
    })
    .unwrap();
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if gate
            .current()
            .is_some_and(|r| r.status == ExitStatus::Denied)
        {
            break;
        }
    }
    assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
    cx.update(|_, cx| {
        assert!(view.read(cx).current.dirty());
        assert!(!view.read(cx).current.editor.is_locked());
        main.update(cx, |m, cx| m.poll_notes_exit(cx));
    })
    .unwrap();
    drop(lock);
    gate.cancel(first.id);
    let retry = gate.request(ExitKind::Update { interactive: true });
    assert_ne!(retry.id, first.id);
    cx.update(|_, cx| {
        view.update(cx, |v, _| v.message = None);
        main.update(cx, |m, cx| m.poll_notes_exit(cx));
    })
    .unwrap();
    saved(view, cx).await;
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let before = v.current.editor.state.clone();
            v.replace_text_in_range(None, "late update edit", w, cx);
            v.new_note(w, cx);
            assert!(v.current.set_deleted(true).is_err());
            assert!(v.current.envelope.deleted_at.is_none());
            assert_eq!(v.current.editor.state, before);
            assert!(v.current.editor.is_locked());
            assert_eq!(
                v.store.read(&v.current.envelope.note_id).unwrap().snapshot,
                v.current.snapshot().unwrap().snapshot
            );
        })
    })
    .unwrap();
    gate.cancel(retry.id);
    cx.update(|_, cx| {
        main.update(cx, |m, cx| m.poll_notes_exit(cx));
        assert!(!view.read(cx).current.editor.is_locked());
        let root = &view.read(cx).store.root;
        std::fs::write(
            root.join("external-exit-receipt.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "actualViewAndPermit":true,"actualSharingFailureDenied":true,"dirtyPreserved":true,
                "retryFreshId":true,"latestSavedBeforeGrant":true,"lateEditAndNewNoteFrozen":true,
                "cancelThawedEditor":true,"helperOrInstallerRun":false
            }))
            .unwrap(),
        )
        .unwrap();
    })
    .unwrap();
}

#[cfg(windows)]
pub(super) async fn host_exit(
    view: &Entity<NotesWindow>,
    main: &Entity<Prototype>,
    commands: &std::sync::mpsc::Receiver<ameow_next::download::queue::QueueCommand>,
    cx: &mut AsyncWindowContext,
) {
    use std::os::windows::fs::OpenOptionsExt;
    external_exit(view, main, cx).await;
    cx.update(|_, cx| {
        main.update(cx, |m, cx| {
            m.start_notes_listener(cx);
            assert!(m._notes_shortcut_task.is_some());
            m.stop_notes_listener();
            assert!(m._notes_shortcut_task.is_none());
            m.start_notes_listener(cx);
            assert!(m._notes_shortcut_task.is_some());
        })
    })
    .unwrap();
    cx.update(|w, cx| {
        let receipt = crate::settings_window::notes_fixture_clear_shortcuts(w, cx);
        let root = &view.read(cx).store.root;
        std::fs::write(
            root.join("shortcut-clear-receipt.json"),
            serde_json::to_vec_pretty(&receipt).unwrap(),
        )
        .unwrap();
    })
    .unwrap();
    let (path, before) = cx
        .update(|_, cx| {
            let v = view.read(cx);
            let path = v
                .store
                .note_dir(&v.current.envelope.note_id)
                .unwrap()
                .join("note.json");
            let before = std::fs::read(&path).unwrap();
            (path, before)
        })
        .unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, " · 退出失败保留", w, cx)
        });
        main.update(cx, |m, cx| m.stop_and_exit(cx));
    })
    .unwrap();
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if cx
            .update(|_, cx| view.read(cx).save_task.is_none())
            .unwrap()
        {
            break;
        }
    }
    assert!(
        commands.try_recv().is_err(),
        "Notes failure must precede every irreversible Stop"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert!(v.current.dirty());
        assert!(!v.current.editor.is_locked());
        assert!(main.read(cx).notes_quit == QuitState::Open);
    })
    .unwrap();
    drop(lock);
    cx.update(|w, cx| {
        main.update(cx, |m, cx| m.stop_and_exit(cx));
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "不得接收的迟到输入", w, cx)
        });
    })
    .unwrap();
    let mut stopped = false;
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if let Ok(command) = commands.try_recv() {
            assert!(matches!(
                command,
                ameow_next::download::queue::QueueCommand::Stop
            ));
            stopped = true;
            break;
        }
    }
    assert!(stopped);
    assert!(commands.try_recv().is_err());
    cx.update(|w,cx|{let v=view.read(cx);assert!(!v.current.dirty());assert!(v.current.editor.is_locked());let disk=v.store.read(&v.current.envelope.note_id).unwrap();assert_eq!(disk.snapshot,v.current.snapshot().unwrap().snapshot);assert!(disk.snapshot.doc.plain().ends_with("退出失败保留"));assert!(!disk.snapshot.doc.plain().contains("不得接收"));
        std::fs::write(v.store.root.join("host-exit-receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"notesFailureStopMessages":0,"retryStopMessages":1,"dirtyRetained":true,"lateEditFrozen":true,"savedRevision":disk.revision,"transport":"isolated command capture; no download or GUI input"})).unwrap()).unwrap();
        main.update(cx,|m,cx|{m.downloads.as_mut().unwrap().notes_fixture_stopped();m.poll_downloads(w,cx);});
    }).unwrap();
}
pub(super) async fn complete(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext, first: &str) {
    saved(view, cx).await;
    cx.update(|w,cx|view.update(cx,|v,cx|{
        assert_ne!(v.current.envelope.note_id,first);
        v.replace_text_in_range(None,"另一篇 中文",w,cx);
        v.save_now(cx);
    })).unwrap();
    saved(view,cx).await;
    // Hold a normal composition longer than the autosave debounce. Only committed
    // revisions may reach disk, and an explicit exit notice must clear on commit.
    let committed = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                let committed = v.current.saved_revision;
                v.replace_text_in_range(None, "A", w, cx);
                v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx);
                committed
            })
        })
        .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(750))
        .await;
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            assert!(v.current.editor.composing());
            assert!(v.message.is_none());
            assert!(v.current.error.is_none());
            assert_eq!(v.current.saved_revision, committed);
            assert_eq!(
                v.store.read(&v.current.envelope.note_id).unwrap().revision,
                committed.unwrap()
            );
            v.settle(Settle::Disable, cx);
            assert!(v.composition_notice);
            assert!(v.workspace.enabled);
            assert!(v.settle.is_none());
        })
    })
    .unwrap();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "你", w, cx);
            assert!(!v.current.editor.composing());
            assert!(v.message.is_none());
        })
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.current.editor.state.doc.plain(), "另一篇 中文A你");
            v.message = Some("preserve independent error".into());
            v.replace_and_mark_text_in_range(None, "h", Some(1..1), w, cx);
            v.replace_and_mark_text_in_range(None, "", None, w, cx);
            assert!(v.message.as_deref() == Some("preserve independent error"));
            v.message = None;
            v.current.editor.undo().unwrap();
            v.current.editor.undo().unwrap();
            v.save_now(cx);
            std::fs::write(
                v.store.root.join("composition-receipt.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "simulatedCallbacks":true,"heldMilliseconds":750,
                    "normalCompositionNoError":true,"temporaryTextNotAcknowledged":true,
                    "explicitExitBlocked":true,"commitClearedCompositionNotice":true,
                    "independentErrorRetained":true,"platformIme":"NOT VERIFIED"
                }))
                .unwrap(),
            )
            .unwrap();
        })
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|_, cx| {
        let v = view.read(cx);
        assert_eq!(v.current.editor.state.doc.plain(), "另一篇 中文");
        assert!(v.current.editor.state.doc.assets().is_empty());
        let old = v.others.get(first).unwrap();
        let count = old
            .editor
            .state
            .doc
            .blocks
            .iter()
            .flat_map(|b| &b.content)
            .filter(|i| matches!(i, Inline::Image { .. }))
            .count();
        assert_eq!(count, 2);
        for s in v.all_sessions() {
            assert_eq!(
                v.store.read(&s.envelope.note_id).unwrap().snapshot,
                s.snapshot().unwrap().snapshot
            );
        }
    })
    .unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let (path, before) = cx
            .update(|_, cx| {
                let v = view.read(cx);
                let path = v
                    .store
                    .note_dir(&v.current.envelope.note_id)
                    .unwrap()
                    .join("note.json");
                let before = std::fs::read(&path).unwrap();
                (path, before)
            })
            .unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.replace_text_in_range(None, " · 写失败后保留", w, cx);
                v.settle(Settle::Disable, cx);
            })
        })
        .unwrap();
        for _ in 0..60 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if cx
                .update(|_, cx| view.read(cx).save_task.is_none())
                .unwrap()
            {
                break;
            }
        }
        cx.update(|_, cx| {
            let v = view.read(cx);
            assert!(v.current.dirty());
            assert!(v.current.error.is_some());
            assert!(v.workspace.enabled);
            assert!(v.settle.is_none());
            assert!(v.current.editor.state.doc.plain().ends_with("写失败后保留"));
        })
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        drop(lock);
        cx.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.message = None;
                v.save_now(cx);
            })
        })
        .unwrap();
        saved(view, cx).await;
    }
    let second = cx
        .update(|w, cx| {
            view.update(cx, |v, cx| {
                let second = v.current.envelope.note_id.clone();
                v.switch(first.into(), w, cx);
                let before = v.current.editor.state.clone();
                v.delete_current(w, cx);
                assert!(v.others[first].envelope.deleted_at.is_some());
                assert_eq!(v.others[first].editor.state, before);
                v.save_now(cx);
                second
            })
        })
        .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert!(v.store.read(first).unwrap().deleted_at.is_some());
            v.restore(first.into(), w, cx);
            assert!(v.current.envelope.deleted_at.is_none());
            let before = v.current.editor.state.clone();
            v.current.editor.undo().unwrap();
            v.current.editor.redo().unwrap();
            assert_eq!(v.current.editor.state, before);
            v.switch(second.clone(), w, cx);
            assert!(v.current.editor.state.doc.plain().ends_with("写失败后保留") || !cfg!(windows));
            v.save_now(cx);
            std::fs::write(
                v.store.root.join("multiple-notes-receipt.json"),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "deleteAndRestoreUsedProductionHandlers":true,"imagesRetained":true,
                    "restoredHistoryStillUsable":true,"switchKeptOtherText":true,
                    "method":"scripted view sequence and real store"
                }))
                .unwrap(),
            )
            .unwrap();
        })
    })
    .unwrap();
    saved(view, cx).await;
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let long = (1..=60)
                .map(|i| format!("\n第 {i} 行 · 中文与 emoji 🙂"))
                .collect::<String>();
            v.replace_text_in_range(None, &long, w, cx);
            v.save_now(cx);
        })
    })
    .unwrap();
    saved(view, cx).await;
    for _ in 0..5 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        cx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        })
        .unwrap();
    }
    cx.update(|w, cx| {
        let v = view.read(cx);
        let (p, h) = v
            .current_layout(w)
            .unwrap()
            .caret(v.current.editor.state.selection.head)
            .unwrap();
        assert!(v.scroll.offset().y < px(0.));
        assert!(p.y + h <= w.viewport_size().height);
        assert!(p.y >= px(42.));
        for s in v.all_sessions() {
            assert!(!s.dirty());
            assert_eq!(
                v.store.read(&s.envelope.note_id).unwrap().snapshot,
                s.snapshot().unwrap().snapshot
            );
        }
    })
    .unwrap();
}
