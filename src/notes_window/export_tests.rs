use super::*;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

#[derive(Default)]
pub(super) struct WriteGate {
    entered: AtomicBool,
    released: AtomicBool,
    waker: Mutex<Option<std::task::Waker>>,
}
impl WriteGate {
    pub(super) async fn wait(&self) {
        std::future::poll_fn(|cx| {
            let mut waker = self.waker.lock().unwrap();
            self.entered.store(true, Ordering::SeqCst);
            if self.released.load(Ordering::SeqCst) {
                std::task::Poll::Ready(())
            } else {
                *waker = Some(cx.waker().clone());
                std::task::Poll::Pending
            }
        }).await;
    }
    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
        if let Some(waker) = self.waker.lock().unwrap().take() { waker.wake(); }
    }
}

struct Harness {
    app: TestAppContext,
    window: WindowHandle<gpui_component::Root>,
    view: Entity<NotesWindow>,
    root: tempfile::TempDir,
    write: Arc<WriteGate>,
}
impl Harness {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("store"));
        let mut note = Envelope::blank();
        let mut editor = model::Editor::new(&note).unwrap();
        editor.replace("synthetic document 156 中文🙂").unwrap();
        note.snapshot = editor.state;
        note.revision = editor.revision;
        store.save(&note).unwrap();
        let mut app = TestAppContext::single();
        let write = Arc::new(WriteGate::default());
        let mut view = None;
        let window = app.add_window(|window, cx| {
            view = Some(cx.new(|cx| {
                let mut notes = NotesWindow::new(None, store, Workspace::default(), Language::English, false, true, window, cx);
                notes.export_test_gate = Some(write.clone());
                notes
            }));
            let blank = cx.new(|_| Empty);
            gpui_component::Root::new(blank, window, cx)
        });
        Self { app, window, view: view.unwrap(), root, write }
    }
    fn action(&mut self, action: FormatAction) {
        self.window.update(&mut self.app, |_, window, cx| {
            self.view.update(cx, |notes, cx| notes.format_action(action, window, cx));
        }).unwrap();
        self.app.run_until_parked();
    }
    fn choose(&mut self, path: Option<PathBuf>) {
        self.app.simulate_path_prompt_response(|_| path.map(|path| vec![path]));
        self.app.run_until_parked();
    }
    fn permit(&self, kind: ExitKind) -> (Arc<ExitPermit>, ExitRequest) {
        let gate = Arc::new(ExitPermit::default());
        let request = gate.request(kind);
        self.app.update(|cx| self.view.update(cx, |notes, cx| notes.settle_external(request, gate.clone(), cx)));
        self.app.run_until_parked();
        (gate, request)
    }
    fn finish(&self) {
        self.write.release();
        self.app.run_until_parked();
    }
    fn check_output(&self) {
        self.app.read(|cx| {
            let notes = self.view.read(cx);
            let output = notes.exported.as_ref().expect("export completion was lost");
            assert_eq!(std::fs::read_to_string(output.join("note.txt")).unwrap(), "synthetic document 156 中文🙂");
        });
    }
    fn check_idle(&self) {
        self.app.read(|cx| {
            let notes = self.view.read(cx);
            assert!(notes.export_task.is_none(), "completed export task retained");
            assert!(notes.operations.is_empty(), "export leaked into unrelated operations");
        });
    }
    #[cfg(feature = "notes-fixture")]
    fn host(&mut self) -> Entity<Prototype> {
        let main = self.window.update(&mut self.app, |_, window, cx| {
            let mut options = crate::Options::from_args();
            options.fixture = true;
            options.preview = false;
            options.queue_fixture = None;
            cx.new(|cx| Prototype::new(options, window, cx))
        }).unwrap();
        self.app.update(|cx| {
            let store = self.view.read(cx).store.clone();
            self.view.update(cx, |notes, _| notes.main = Some(main.downgrade()));
            main.update(cx, |host, _| {
                host.notes_window = Some(self.window.into());
                host.notes_view = Some(self.view.clone());
                host.notes_store = Some(store);
                host.notes_enabled = true;
                host.notes_hidden_fixture = true;
                host.exit_fixture_final = Some(Default::default());
            });
        });
        main
    }
}

#[::core::prelude::v1::test]
fn notes_export_picker_defers_control_permit_until_cancel() {
    let mut h = Harness::new();
    h.action(FormatAction::ExportText);
    assert!(h.app.did_prompt_for_paths());
    let (gate, _) = h.permit(ExitKind::Control);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested, "directory picker still owns the export");
    h.choose(None);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    assert!(!h.app.did_prompt_for_paths());
    h.check_idle();
}

#[::core::prelude::v1::test]
fn notes_export_write_defers_control_permit_until_output_acknowledged() {
    let mut h = Harness::new();
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    assert!(h.write.entered.load(Ordering::SeqCst));
    let (gate, _) = h.permit(ExitKind::Control);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested, "background write still owns the export");
    h.finish();
    h.check_output();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    h.check_idle();
}

#[::core::prelude::v1::test]
fn notes_export_repeated_actions_are_rejected_then_retry_and_reclaim() {
    let mut h = Harness::new();
    for write in [false, true] {
        h.action(FormatAction::ExportText);
        if write { h.choose(Some(h.root.path().to_path_buf())); }
        h.action(FormatAction::ExportMarkdown);
        h.app.read(|cx| {
            let notes = h.view.read(cx);
            assert!(!notes.format_enabled(FormatAction::ExportText));
            assert!(!notes.format_enabled(FormatAction::ExportMarkdown));
            assert!(notes.message.is_none());
        });
        assert_eq!(h.app.did_prompt_for_paths(), !write);
        if write { h.finish(); h.check_output(); } else { h.choose(None); }
        h.check_idle();
    }
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    h.check_output();
    h.check_idle();
    assert_eq!(std::fs::read_dir(h.root.path()).unwrap().filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("Ameow-Note-")).count(), 2);
}

#[::core::prelude::v1::test]
fn notes_export_cancel_exit_keeps_write_and_late_result_cannot_grant_old_request() {
    let mut h = Harness::new();
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    let (gate, first) = h.permit(ExitKind::Control);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
    gate.cancel(first.id);
    h.app.update(|cx| h.view.update(cx, |notes, cx| notes.cancel_external(first.id, cx)));
    h.app.read(|cx| assert!(!h.view.read(cx).current.editor.is_locked()));
    let second = gate.request(ExitKind::Update { interactive: false });
    h.app.update(|cx| h.view.update(cx, |notes, cx| notes.settle_external(second, gate.clone(), cx)));
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
    h.finish();
    h.check_output();
    assert_eq!(gate.current().unwrap().id, second.id);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    h.check_idle();
}

#[::core::prelude::v1::test]
fn notes_export_failure_denies_control_and_update_then_fresh_export_can_retry() {
    for kind in [ExitKind::Control, ExitKind::Update { interactive: true }, ExitKind::Update { interactive: false }] {
        let mut h = Harness::new();
        h.action(FormatAction::ExportText);
        h.choose(Some(h.root.path().join("missing-parent")));
        let (gate, first) = h.permit(kind);
        assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
        h.finish();
        assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
        h.app.read(|cx| {
            let notes = h.view.read(cx);
            assert!(notes.export_feedback.message.as_deref().unwrap().contains("Choose an export directory"));
            assert!(!notes.current.editor.is_locked());
            assert!(notes.exported.is_none());
        });
        h.check_idle();
        gate.cancel(first.id);
        h.action(FormatAction::ExportText);
        h.choose(Some(h.root.path().to_path_buf()));
        h.check_output();
        h.app.read(|cx| assert!(h.view.read(cx).export_feedback.message.is_none()));
        let (retry, _) = h.permit(kind);
        assert_eq!(retry.current().unwrap().status, ExitStatus::Granted);
        h.check_idle();
    }
}

#[::core::prelude::v1::test]
fn notes_export_image_picker_and_latest_save_keep_their_existing_waits() {
    let mut h = Harness::new();
    h.action(FormatAction::Image);
    let (gate, _) = h.permit(ExitKind::Control);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
    h.choose(None);
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    h.app.read(|cx| assert_eq!(h.view.read(cx).imports, 0));

    let mut h = Harness::new();
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    h.app.update(|cx| h.view.update(cx, |notes, _| {
        notes.current.editor.replace(" changed after snapshot").unwrap();
    }));
    let (gate, _) = h.permit(ExitKind::Control);
    h.finish();
    h.check_output();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    h.app.read(|cx| {
        let notes = h.view.read(cx);
        let saved = notes.store.read(&notes.current.envelope.note_id).unwrap();
        assert!(notes::export::text(&saved.snapshot.doc).ends_with(" changed after snapshot"));
        assert!(!notes.current.dirty());
    });
    h.check_idle();
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_markdown_keeps_image_copies_until_backup_can_begin() {
    let mut h = Harness::new();
    let main = h.host();
    let mut asset = None;
    h.app.update(|cx| h.view.update(cx, |notes, _| {
        let name = notes.store.import_bytes(&notes.current.envelope.note_id, include_bytes!("../../tests/fixtures/notes/image.png")).unwrap();
        let mut fragment = model::Document::default();
        Arc::make_mut(&mut fragment.blocks[0]).content.push(Inline::Image { asset: name.clone(), alt: "synthetic attachment".into() });
        notes.current.editor.insert_fragment(&fragment).unwrap();
        notes.store.save(&notes.current.snapshot().unwrap()).unwrap();
        asset = Some(name);
    }));
    h.action(FormatAction::ExportMarkdown);
    h.choose(Some(h.root.path().to_path_buf()));
    let receipt = std::rc::Rc::new(std::cell::RefCell::new(None));
    let output = receipt.clone();
    let parent = h.root.path().to_path_buf();
    h.app.update(|cx| main.update(cx, |host, cx| {
        host.backup_notes_to(parent, cx, move |result, _| *output.borrow_mut() = Some(result)).unwrap();
    }));
    h.app.run_until_parked();
    assert!(receipt.borrow().is_none());
    h.finish();
    assert!(receipt.borrow().as_ref().unwrap().is_ok());
    h.app.read(|cx| {
        let notes = h.view.read(cx);
        let output = notes.exported.as_ref().unwrap();
        let asset = asset.as_ref().unwrap();
        assert_eq!(std::fs::read(output.join("assets").join(asset)).unwrap(), include_bytes!("../../tests/fixtures/notes/image.png"));
        assert!(std::fs::read_to_string(output.join("note.md")).unwrap().contains(&format!("assets/{asset}")));
    });
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_hidden_window_reuses_owner_until_write_completes() {
    let mut h = Harness::new();
    let main = h.host();
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    h.window.update(&mut h.app, |_, window, cx| h.view.update(cx, |notes, cx| notes.hide(window, cx))).unwrap();
    h.app.update(|cx| main.update(cx, |host, cx| host.summon_notes(false, cx)));
    h.app.read(|cx| {
        assert_eq!(main.read(cx).notes_view.as_ref().unwrap().entity_id(), h.view.entity_id());
        assert!(h.view.read(cx).visible);
        assert!(h.view.read(cx).exported.is_none());
    });
    h.finish();
    h.check_output();
    h.check_idle();
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_disable_waits_for_picker_and_write_then_removes_window() {
    for writing in [false, true] {
        let mut h = Harness::new();
        let main = h.host();
        h.action(FormatAction::ExportText);
        if writing { h.choose(Some(h.root.path().to_path_buf())); }
        h.app.update(|cx| main.update(cx, |host, cx| host.set_notes_enabled(false, cx)));
        h.app.run_until_parked();
        h.app.read(|cx| assert!(main.read(cx).notes_enabled && main.read(cx).notes_view.is_some()));
        if writing { h.finish(); h.check_output(); } else { h.choose(None); }
        h.app.read(|cx| {
            let host = main.read(cx);
            assert!(!host.notes_enabled && host.notes_view.is_none() && host.notes_window.is_none());
            assert!(!h.view.read(cx).store.workspace().unwrap().enabled);
        });
        h.check_idle();
    }
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_failure_cancels_disable_and_local_quit_without_losing_error() {
    for disable in [true, false] {
        let mut h = Harness::new();
        let main = h.host();
        h.action(FormatAction::ExportText);
        h.choose(Some(h.root.path().join("missing-parent")));
        h.app.update(|cx| main.update(cx, |host, cx| {
            if disable { host.set_notes_enabled(false, cx); }
            else { assert!(!host.settle_notes_before_stop(cx)); }
        }));
        h.app.run_until_parked();
        h.finish();
        h.app.read(|cx| {
            let host = main.read(cx);
            let notes = h.view.read(cx);
            assert!(host.notes_enabled && host.notes_view.is_some());
            assert!(host.notes_quit == QuitState::Open);
            assert!(!host.exit_fixture_final.as_ref().unwrap().get());
            assert!(notes.workspace.enabled && notes.export_feedback.message.as_deref().unwrap().contains("Choose an export directory"));
            assert!(!notes.current.editor.is_locked());
        });
        h.check_idle();
    }
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_disable_failure_keeps_persisted_enabled_and_retry_can_disable() {
    let mut h = Harness::new();
    let main = h.host();
    h.app.update(|cx| h.view.update(cx, |notes, _| notes.store.save_workspace(&notes.workspace).unwrap()));
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().join("missing-parent")));
    h.app.update(|cx| h.view.update(cx, |notes, _| notes.current.editor.replace(" latest saved during export").unwrap()));
    h.app.update(|cx| main.update(cx, |host, cx| host.set_notes_enabled(false, cx)));
    h.app.run_until_parked();
    h.app.read(|cx| {
        let notes = h.view.read(cx);
        assert!(notes.save_task.is_none() && !notes.current.dirty(), "initial save must acknowledge before export fails");
        assert!(notes::export::text(&notes.store.read(&notes.current.envelope.note_id).unwrap().snapshot.doc).ends_with(" latest saved during export"));
    });
    h.finish();
    h.app.read(|cx| {
        let notes = h.view.read(cx);
        assert!(notes.store.workspace().unwrap().enabled, "failed export must not persist a disabled workspace");
        assert!(main.read(cx).notes_enabled && main.read(cx).notes_window.is_some());
        assert!(!notes.current.editor.is_locked());
        assert!(notes.export_feedback.message.as_deref().unwrap().contains("Choose an export directory"));
    });
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    h.app.read(|cx| {
        let notes = h.view.read(cx);
        let output = notes.exported.as_ref().unwrap();
        assert_eq!(std::fs::read_to_string(output.join("note.txt")).unwrap(), "synthetic document 156 中文🙂 latest saved during export");
    });
    h.app.update(|cx| main.update(cx, |host, cx| host.set_notes_enabled(false, cx)));
    h.app.run_until_parked();
    h.app.read(|cx| {
        assert!(!h.view.read(cx).store.workspace().unwrap().enabled);
        assert!(main.read(cx).notes_window.is_none());
    });
    h.check_idle();
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_local_quit_waits_and_cancel_does_not_resurrect_after_write() {
    for (writing, cancel) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut h = Harness::new();
        let main = h.host();
        h.action(FormatAction::ExportText);
        if writing { h.choose(Some(h.root.path().to_path_buf())); }
        h.app.update(|cx| main.update(cx, |host, cx| assert!(!host.settle_notes_before_stop(cx))));
        h.app.run_until_parked();
        h.app.read(|cx| {
            assert!(main.read(cx).notes_quit == QuitState::Saving);
            assert!(!main.read(cx).exit_fixture_final.as_ref().unwrap().get());
        });
        if cancel { h.app.update(|cx| main.update(cx, |host, cx| host.cancel_notes_quit(cx))); }
        if writing { h.finish(); h.check_output(); } else { h.choose(None); }
        h.app.read(|cx| {
            let host = main.read(cx);
            assert_eq!(host.exit_fixture_final.as_ref().unwrap().get(), !cancel);
            assert!(host.notes_quit == if cancel { QuitState::Open } else { QuitState::Committed });
        });
        h.check_idle();
    }
}

#[::core::prelude::v1::test]
fn notes_export_source_cannot_be_purged_until_export_finishes() {
    let mut h = Harness::new();
    let id = h.app.read(|cx| h.view.read(cx).current.envelope.note_id.clone());
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    h.action(FormatAction::Delete);
    h.window.update(&mut h.app, |_, window, cx| h.view.update(cx, |notes, cx| {
        notes.visible = true;
        notes.panel(Panel::Deleted, window, cx);
        assert!(notes.note_rows(true).iter().any(|row| row.id == id));
        notes.permanently_delete(id.clone(), window, cx);
    })).unwrap();
    h.app.run_until_parked();
    assert!(!h.app.has_pending_prompt());
    h.finish();
    h.check_output();
    h.window.update(&mut h.app, |_, window, cx| h.view.update(cx, |notes, cx| notes.permanently_delete(id.clone(), window, cx))).unwrap();
    h.app.run_until_parked();
    assert!(h.app.has_pending_prompt());
    h.write = Arc::new(WriteGate::default());
    h.app.update(|cx| h.view.update(cx, |notes, cx| {
        notes.export_test_gate = Some(h.write.clone());
        let snapshot = notes.others[&id].snapshot().unwrap();
        let attempt = notes.next_transfer_attempt();
        let destination = std::future::ready(Ok(Some(h.root.path().to_path_buf())));
        notes.start_export(attempt, snapshot, notes::export::Format::Text, destination, cx);
    }));
    h.app.run_until_parked();
    assert!(h.write.entered.load(Ordering::SeqCst));
    h.app.simulate_prompt_answer("Delete permanently");
    h.app.run_until_parked();
    h.app.read(|cx| assert!(h.view.read(cx).store.read(&id).is_ok()));
    h.finish();
    h.check_output();
    h.window.update(&mut h.app, |_, window, cx| h.view.update(cx, |notes, cx| {
        notes.permanently_delete(id.clone(), window, cx);
    })).unwrap();
    h.app.run_until_parked();
    assert!(h.app.has_pending_prompt());
    h.app.simulate_prompt_answer("Delete permanently");
    h.app.run_until_parked();
    h.app.read(|cx| assert!(h.view.read(cx).store.read(&id).is_err()));
    h.check_output();
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_final_control_and_committed_local_exit_recheck_owned_write() {
    let mut h = Harness::new();
    let main = h.host();
    h.action(FormatAction::ExportText);
    h.choose(Some(h.root.path().to_path_buf()));
    let ui = crate::download_ui::DownloadUi::controlled_preview();
    let gate = ui.exit_permit.clone();
    let request = gate.request(ExitKind::Control);
    assert!(gate.grant(request.id));
    let granted = gate.current().unwrap();
    h.app.update(|cx| {
        h.view.update(cx, |notes, _| {
            notes.external_exit = Some((request.id, gate.clone()));
            notes.lock_editing(true);
        });
        main.update(cx, |host, cx| {
            host.downloads = Some(ui);
            host.notes_permit_pending = Some(request.id);
            host.quit_after_control(ameow_next::control::lifecycle::ExitReady { notes_request: Some(granted) }, cx);
            assert!(host.notes_quit == QuitState::Open);
            host.notes_quit = QuitState::Committed;
            assert!(!host.settle_notes_before_stop(cx));
            host.notes_quit = QuitState::Open;
        });
    });
    assert_eq!(gate.current(), Some(granted));
    h.finish();
    h.check_output();
    h.app.update(|cx| main.update(cx, |host, cx| {
        host.quit_after_control(ameow_next::control::lifecycle::ExitReady { notes_request: Some(granted) }, cx);
        assert!(host.notes_quit == QuitState::Committed);
        assert!(host.exit_fixture_final.as_ref().unwrap().get());
    }));
    assert!(gate.current().is_none());
    h.check_idle();
}

#[cfg(feature = "notes-fixture")]
#[::core::prelude::v1::test]
fn notes_export_rejected_quit_keeps_the_pending_disable_locked() {
    let mut harness = Harness::new();
    let main = harness.host();
    harness.action(FormatAction::ExportText);
    harness.choose(Some(harness.root.path().to_path_buf()));
    harness.app.update(|cx| main.update(cx, |host, cx| host.set_notes_enabled(false, cx)));
    harness.app.run_until_parked();
    harness.app.read(|cx| assert!(harness.view.read(cx).current.editor.is_locked()));
    harness.app.update(|cx| main.update(cx, |host, cx| assert!(!host.settle_notes_before_stop(cx))));
    harness.app.run_until_parked();
    harness.app.read(|cx| {
        let notes = harness.view.read(cx);
        assert!(matches!(notes.settle, Some(Settle::Disable)));
        assert!(notes.current.editor.is_locked(), "rejected quit must not unlock disable");
        assert!(main.read(cx).notes_quit == QuitState::Open);
    });
    harness.finish();
    harness.check_output();
    harness.app.read(|cx| {
        assert!(!harness.view.read(cx).store.workspace().unwrap().enabled);
        assert!(main.read(cx).notes_window.is_none());
    });
}

#[::core::prelude::v1::test]
fn notes_export_cancel_after_duplicate_keeps_unrelated_error() {
    let mut harness = Harness::new();
    harness.action(FormatAction::ExportText);
    harness.app.update(|cx| harness.view.update(cx, |notes, _| {
        notes.message = Some("unrelated save failure".into());
    }));
    harness.action(FormatAction::ExportMarkdown);
    harness.choose(None);
    harness.check_idle();
    harness.app.read(|cx| {
        let notes = harness.view.read(cx);
        assert_eq!(notes.message.as_deref(), Some("unrelated save failure"));
        assert!(notes.format_enabled(FormatAction::ExportText));
    });
}
