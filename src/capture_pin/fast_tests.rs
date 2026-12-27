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
