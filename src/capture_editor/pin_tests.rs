use super::{CaptureEditor, Document, ImageData, Language, PinStore, PixelRect, Rect};
use gpui::{AppContext, Empty, TestAppContext};
use std::time::Duration;

#[test]
fn cancelling_restore_before_the_first_read_leaves_queued_pins_on_disk() {
    let root = tempfile::tempdir().unwrap();
    let mut owner = super::EditorOwner::new(root.path().into()).unwrap();
    owner.fixture_hidden = true;
    let doc = Document::new(ImageData {
        width: 8,
        height: 8,
        rgba: vec![42; 8 * 8 * 4],
    })
    .unwrap();
    for _ in 0..3 {
        owner
            .store
            .create(
                &doc,
                super::PinPlacement {
                    image_only: true,
                    bounds: [0., 0., 80., 80.],
                    zoom: 1.,
                    display: None,
                },
            )
            .unwrap();
    }
    let mut app = TestAppContext::single();
    app.update(|cx| {
        owner
            .restore(root.path().into(), Language::English, false, true, cx)
            .detach();
        assert_eq!(owner.pending.len(), 3);
        assert!(!owner.settle(cx).unwrap());
        assert!(!owner.settle(cx).unwrap());
        assert!(owner.restore_interrupted());
        assert_eq!(owner.interrupted.len(), 3);
        // Withdraw exit before the cancelled tasks have finished draining.
        owner.restore(root.path().into(), Language::English, false, true, cx).detach();
        assert!(!owner.restore_interrupted());
        assert_eq!(owner.pending.iter().filter(|p| !p.cancelled.get()).count(), 3);
        assert!(!owner.settle(cx).unwrap());
    });
    app.run_until_parked();
    app.update(|cx| assert!(owner.settle(cx).unwrap()));
    assert!(owner.windows.borrow().is_empty());
    assert_eq!(owner.store.restore::<Document>().pins.len(), 3);
}

#[test]
fn pending_first_save_waits_for_exit_and_close_does_not_restore() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().join("pins")).unwrap();
    let mut app = TestAppContext::single();
    let (editor, visual) = pin_editor(&mut app, root.path(), &store);
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            v.pin = Some(v.store.reserve_id().unwrap());
            v.schedule_pin(w, cx);
            assert!(!v.save_pin(w, cx).unwrap());
            assert!(!v.close(w, cx));
        })
    });
    visual.run_until_parked();
    visual.executor().advance_clock(Duration::from_millis(200));
    visual.run_until_parked();
    assert!(store.restore::<Document>().pins.is_empty());
    visual.cx.read(|cx| assert!(editor.read(cx).closed));
}

#[test]
fn failed_first_save_keeps_pin_and_retry_persists_it() {
    let root = tempfile::tempdir().unwrap();
    let pin_dir = root.path().join("pins");
    let store = PinStore::open(pin_dir.clone()).unwrap();
    let mut app = TestAppContext::single();
    let (editor, visual) = pin_editor(&mut app, root.path(), &store);
    std::fs::remove_dir(&pin_dir).unwrap();
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            v.pin = Some(v.store.reserve_id().unwrap());
            v.schedule_pin(w, cx);
        })
    });
    visual.run_until_parked();
    visual.executor().advance_clock(Duration::from_millis(200));
    visual.run_until_parked();
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            assert!(v.pin_save_failed);
            assert!(v.message.is_some());
            assert!(v.save_pin(w, cx).is_err());
        })
    });
    std::fs::create_dir(&pin_dir).unwrap();
    visual.update(|w, cx| editor.update(cx, |v, cx| v.action(super::Action::PinRetry, w, cx)));
    visual.run_until_parked();
    visual.executor().advance_clock(Duration::from_millis(200));
    visual.run_until_parked();
    visual.update(|w, cx| editor.update(cx, |v, cx| assert!(v.save_pin(w, cx).unwrap())));
    let restored = store.restore::<Document>();
    assert!(restored.errors.is_empty());
    assert_eq!(restored.pins.len(), 1);
    assert_eq!(restored.pins[0].document.source.rgba, vec![42; 8 * 8 * 4]);
}

fn pin_editor<'a>(
    app: &'a mut TestAppContext,
    root: &std::path::Path,
    store: &PinStore,
) -> (gpui::Entity<CaptureEditor>, &'a mut gpui::VisualTestContext) {
    let mut editor = None;
    let (_, visual) = app.add_window_view(|w, cx| {
        let doc = Document::new(ImageData {
            width: 8,
            height: 8,
            rgba: vec![42; 8 * 8 * 4],
        })
        .unwrap();
        editor = Some(cx.new(|cx| {
            CaptureEditor::new(
                doc,
                PixelRect {
                    x: 0,
                    y: 0,
                    width: 8,
                    height: 8,
                },
                root.to_owned(),
                store.clone(),
                Language::English,
                false,
                true,
                None,
                None,
                Rect {
                    x: 0.,
                    y: 0.,
                    width: 8.,
                    height: 8.,
                },
                Default::default(),
                Default::default(),
                w,
                cx,
            )
        }));
        Empty
    });
    let editor = editor.unwrap();
    (editor, visual)
}

#[test]
fn exit_waits_for_the_latest_pin_and_does_not_rewrite_it() {
    let root = tempfile::tempdir().unwrap();
    let mut owner = super::EditorOwner::new(root.path().into()).unwrap();
    owner.fixture_hidden = true;
    let mut app = TestAppContext::single();
    let (editor, visual) = pin_editor(&mut app, root.path(), &owner.store);
    owner.windows.borrow_mut().push(editor.downgrade());
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            v.pin = Some(v.store.reserve_id().unwrap());
            v.schedule_pin(w, cx);
            v.zoom = 1.5;
            v.doc.add(super::Annotation::new(
                super::Tool::Number,
                super::ImagePoint::new(2., 2.),
                v.style.clone(),
            ));
            v.changed(w, cx);
        })
    });
    visual.cx.update(|cx| assert!(!owner.settle(cx).unwrap()));
    visual.run_until_parked();
    visual.executor().advance_clock(Duration::from_millis(200));
    visual.run_until_parked();
    visual.update(|w, cx| {
        editor.update(cx, |v, cx| {
            v.schedule_pin(w, cx);
            assert!(v.pin_task.is_none());
        })
    });
    visual.cx.update(|cx| assert!(owner.settle(cx).unwrap()));
    let restored = owner.store.restore::<Document>();
    assert!(restored.errors.is_empty());
    assert_eq!(restored.pins.len(), 1);
    assert_eq!(restored.pins[0].placement.zoom, 1.5);
    let mut doc = restored.pins.into_iter().next().unwrap().document;
    assert_eq!(doc.objects.len(), 1);
    assert!(doc.undo() && doc.objects.is_empty());
    assert_eq!(doc.source.rgba, vec![42; 8 * 8 * 4]);
}
