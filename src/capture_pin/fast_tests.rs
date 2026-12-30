use super::{PinPlacement, PinStore};
use crate::capture_annotation::{Annotation, Document, ImageData, Point, Style, Tool};
use serde::Serialize;
use serde_json::{Value, json};

fn placement() -> PinPlacement {
    PinPlacement {
        image_only: true,
        bounds: [10., 20., 240., 160.],
        zoom: 1.5,
        display: None,
    }
}

#[test]
fn reserved_pin_recovers_pixels_annotations_history_and_placement() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().to_owned()).unwrap();
    let id = store.reserve_id().unwrap();
    assert!(store.restore::<Document>().pins.is_empty());
    let pixels = vec![42; 8 * 8 * 4];
    let mut document = Document::new(ImageData {
        width: 8,
        height: 8,
        rgba: pixels.clone(),
    })
    .unwrap();
    document.add(Annotation::new(
        Tool::Number,
        Point::new(2., 2.),
        Style::default(),
    ));
    store.create_reserved(&id, &document, placement()).unwrap();
    let mut pin = PinStore::open(root.path().to_owned())
        .unwrap()
        .restore::<Document>()
        .pins
        .pop()
        .unwrap();
    assert_eq!(pin.id, id);
    assert_eq!(pin.placement, placement());
    assert_eq!(pin.document.source.rgba, pixels);
    assert_eq!(pin.document.objects.len(), 1);
    assert!(pin.document.undo());
    assert!(pin.document.objects.is_empty());
    assert!(pin.document.redo());
    assert_eq!(pin.document.objects.len(), 1);
    pin.document.validate().unwrap();
}

#[test]
fn failed_first_write_can_retry_and_closed_pin_stays_closed() {
    struct Fails;
    impl super::PinPayload for Fails {}
    impl Serialize for Fails {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("write failed"))
        }
    }
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().to_owned()).unwrap();
    let id = store.reserve_id().unwrap();
    assert!(store.create_reserved(&id, &Fails, placement()).is_err());
    assert!(store.restore::<Value>().pins.is_empty());
    store
        .create_reserved(&id, &json!({"text": "retry"}), placement())
        .unwrap();
    assert_eq!(store.restore::<Value>().pins[0].document["text"], "retry");
    store
        .create_reserved(&id, &json!({"text": "latest"}), placement())
        .unwrap();
    let recovered = store.restore::<Value>();
    assert_eq!(recovered.pins.len(), 1);
    assert_eq!(recovered.pins[0].document["text"], "latest");
    store.close(&id).unwrap();
    assert!(
        PinStore::open(root.path().to_owned())
            .unwrap()
            .restore::<Value>()
            .pins
            .is_empty()
    );
}

#[test]
fn older_record_without_display_still_restores() {
    let root = tempfile::tempdir().unwrap();
    let old = json!({"schema": 1, "id": "old-pin", "placement": {"bounds": [1.0, 2.0, 240.0, 160.0], "zoom": 1.0}, "document": {"text": "old"}});
    std::fs::write(
        root.path().join("old-pin.json"),
        serde_json::to_vec(&old).unwrap(),
    )
    .unwrap();
    let restored = PinStore::open(root.path().to_owned())
        .unwrap()
        .restore::<Value>();
    assert!(restored.errors.is_empty());
    assert_eq!(restored.pins[0].placement.display, None);
    assert_eq!(restored.pins[0].document["text"], "old");
}

fn sample() -> Document {
    Document::new(ImageData {
        width: 8,
        height: 8,
        rgba: (0..64u8).flat_map(|n| [n, 55, 77, n * 4]).collect(),
    })
    .unwrap()
}

fn pixels(store: &PinStore) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(&store.root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "rgba"))
        .collect()
}

#[test]
fn restored_inline_pin_does_not_reopen_descriptor_to_find_pixels() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().into()).unwrap();
    let path = store.path("legacy").unwrap();
    let doc = sample();
    let inline = serde_json::to_value(&doc).unwrap();
    assert_eq!(
        serde_json::from_value::<Document>(inline.clone())
            .unwrap()
            .source,
        doc.source
    );
    let record = json!({"schema":1,"id":"legacy","placement":placement(),"document":inline});
    std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    store.clone().load::<Document>(&path).unwrap();
    // Make any fallback read fail, without relying on platform file locks.
    let parked = store.root.join("parked");
    std::fs::rename(&path, &parked).unwrap();
    assert!(store.previous_source("legacy").unwrap().is_none());
    std::fs::rename(parked, &path).unwrap();
    store.close("legacy").unwrap();
    assert!(!path.exists());
}

#[test]
fn legacy_document_splits_only_on_save_and_keeps_editable_history() {
    use crate::capture_annotation::{Filter, Rect};
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().into()).unwrap();
    let mut doc = sample();
    let mut blur = Annotation::new(
        Tool::Mosaic,
        Point::new(0., 0.),
        Style {
            filter: Filter::Blur,
            ..Style::default()
        },
    );
    blur.points.push(Point::new(7., 7.));
    doc.add(blur);
    doc.set_selection(Rect {
        x: 1.,
        y: 1.,
        width: 4.,
        height: 4.,
    });
    assert!(doc.undo());
    let path = store.path("old").unwrap();
    let bytes =
        serde_json::to_vec(&json!({"schema":1,"id":"old","placement":placement(),"document":doc}))
            .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let mut restored = store.load::<Document>(&path).unwrap().document;
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(pixels(&store).is_empty());
    store.save("old", &restored, placement()).unwrap();
    let first = pixels(&store);
    assert_eq!(first.len(), 1);
    assert_eq!(std::fs::read(&first[0]).unwrap(), doc.source.rgba);
    let record: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(record["document"].get("source").is_none());
    assert!(restored.redo());
    let mut moved = placement();
    moved.bounds[0] = 33.;
    store.save("old", &restored, moved).unwrap();
    assert_eq!(pixels(&store), first);
    let pin = store.load::<Document>(&path).unwrap();
    assert_eq!(pin.placement, moved);
    assert_eq!(pin.document.render().unwrap(), restored.render().unwrap());
    assert_eq!(pin.document.source, doc.source);
    let cropped = pin.document.cropped_for_pin().unwrap();
    store.save("old", &cropped, moved).unwrap();
    assert!(!first[0].exists());
    assert_eq!(pixels(&store).len(), 1);
    assert_eq!(
        store.load::<Document>(&path).unwrap().document.source,
        cropped.source
    );
}

#[test]
fn damaged_pixels_are_isolated_and_open_pin_can_repair_them() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().into()).unwrap();
    let doc = sample();
    let id = store.create(&doc, placement()).unwrap();
    let path = pixels(&store).pop().unwrap();
    let other = store.create(&doc, placement()).unwrap();
    assert_eq!(pixels(&store).len(), 2);
    std::fs::write(&path, vec![0; doc.source.rgba.len()]).unwrap();
    let restored = store.restore::<Document>();
    assert_eq!(restored.errors.len(), 1);
    assert_eq!(restored.pins[0].id, other);
    store.save(&id, &doc, placement()).unwrap();
    assert!(!path.exists());
    let repaired = pixels(&store)
        .into_iter()
        .find(|p| p.file_stem().unwrap().to_str().unwrap().starts_with(&id))
        .unwrap();
    std::fs::remove_file(repaired).unwrap();
    store.save(&id, &doc, placement()).unwrap();
    assert_eq!(store.restore::<Document>().pins.len(), 2);
    store.close(&id).unwrap();
    assert!(store.save(&id, &doc, placement()).is_err());
    assert_eq!(pixels(&store).len(), 1);
    assert_eq!(store.restore::<Document>().pins[0].id, other);
}

#[test]
fn failed_descriptor_drops_staged_pixels_and_keeps_previous_pair() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().into()).unwrap();
    let doc = sample();
    let id = store.create(&doc, placement()).unwrap();
    let first = pixels(&store);
    let (source, file) = super::Source::stage(&store.root, &id, &doc.source).unwrap();
    let record = super::PersistedPin {
        schema: super::SPLIT,
        id: id.clone(),
        placement: placement(),
        source: Some(source),
        document: doc.pin_edits(),
    };
    assert!(store.write(&id, &record, true, 1, Some(file)).is_err());
    assert_eq!(pixels(&store), first);
    assert_eq!(
        store.restore::<Document>().pins[0].document.source,
        doc.source
    );
}

#[test]
fn invalid_image_reference_cannot_escape_pin_or_claim_nearby_files() {
    let root = tempfile::tempdir().unwrap();
    let store = PinStore::open(root.path().into()).unwrap();
    let id = store.create(&sample(), placement()).unwrap();
    let unrelated = store.root.join(format!("{id}.UnrelatedPicture.rgba"));
    std::fs::write(&unrelated, b"keep").unwrap();
    let path = store.path(&id).unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    record["source"]["generation"] = json!("../outside");
    std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    let reopened = PinStore::open(root.path().into()).unwrap();
    assert!(reopened.load::<Document>(&path).is_err());
    assert!(reopened.close(&id).is_err());
    std::fs::write(&path, original).unwrap();
    reopened.close(&id).unwrap();
    assert_eq!(pixels(&reopened), vec![unrelated]);
}

#[test]
fn replacement_at_a_retired_path_is_not_owned_by_the_pin() {
    let dir = tempfile::tempdir().unwrap();
    let store = PinStore::open(dir.path().into()).unwrap();
    let doc = sample();
    for edit in [false, true] {
        let id = store.create(&doc, placement()).unwrap();
        let path = pixels(&store)
            .into_iter()
            .find(|p| p.file_name().unwrap().to_str().unwrap().starts_with(&id))
            .unwrap();
        std::fs::rename(&path, path.with_extension("parked")).unwrap();
        std::fs::write(&path, b"unrelated").unwrap();
        if edit {
            store.save(&id, &doc, placement()).unwrap();
            assert_eq!(
                store
                    .load::<Document>(&store.path(&id).unwrap())
                    .unwrap()
                    .document
                    .source,
                doc.source
            );
        }
        store.close(&id).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"unrelated");
    }
}

#[test]
fn matching_file_stamp_cannot_hide_damage_in_the_last_pixel() {
    let dir = tempfile::tempdir().unwrap();
    let store = PinStore::open(dir.path().into()).unwrap();
    let doc = Document::new(ImageData {
        width: 513,
        height: 257,
        rgba: vec![42; 513 * 257 * 4],
    })
    .unwrap();
    let id = store.create(&doc, placement()).unwrap();
    let path = pixels(&store).pop().unwrap();
    let source = store.previous_source(&id).unwrap().unwrap().source;
    let mut damaged = doc.source.rgba.clone();
    *damaged.last_mut().unwrap() ^= 1;
    std::fs::write(&path, damaged).unwrap();
    // Force a cache hit on all metadata, independent of filesystem clock resolution.
    store.remember(&id, Some(source), &doc.source);
    store.save(&id, &doc, placement()).unwrap();
    let reopened = PinStore::open(dir.path().into()).unwrap();
    let pin = reopened
        .load::<Document>(&store.path(&id).unwrap())
        .unwrap();
    assert_eq!(pin.document.source, doc.source);
    assert_eq!(pixels(&store).len(), 1);
}

#[test]
fn external_change_with_original_mtime_is_repaired_before_saving() {
    let dir = tempfile::tempdir().unwrap();
    let store = PinStore::open(dir.path().into()).unwrap();
    let doc = sample();
    let id = store.create(&doc, placement()).unwrap();
    let path = pixels(&store).pop().unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    std::fs::write(&path, vec![0; doc.source.rgba.len()]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    store.save(&id, &doc, placement()).unwrap();
    let reopened = PinStore::open(dir.path().into()).unwrap();
    assert_eq!(
        reopened
            .load::<Document>(&store.path(&id).unwrap())
            .unwrap()
            .document
            .source,
        doc.source
    );
    assert_eq!(pixels(&store).len(), 1);
}

#[cfg(windows)]
#[test]
fn delete_lock_keeps_the_last_pair_available_for_close_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let store = PinStore::open(dir.path().into()).unwrap();
    let id = store.create(&sample(), placement()).unwrap();
    let path = pixels(&store).pop().unwrap();
    let hold = std::fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(store.close(&id).is_err());
    assert_eq!(store.restore::<Document>().pins.len(), 1);
    drop(hold);
    store.close(&id).unwrap();
    assert!(pixels(&store).is_empty());
    assert!(store.restore::<Document>().pins.is_empty());
}
