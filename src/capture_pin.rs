use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const SCHEMA: u32 = 1;
const MAX_RECORD_BYTES: u64 = 1024 * 1024 * 1024;
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct PinPlacement {
    #[serde(default)]
    pub image_only: bool,
    pub bounds: [f32; 4],
    pub zoom: f32,
    #[serde(default)]
    pub display: Option<[u8; 16]>,
}

impl PinPlacement {
    fn validate(self) -> Result<(), String> {
        if !self.bounds.into_iter().all(f32::is_finite)
            || self.bounds[2] <= 0.
            || self.bounds[3] <= 0.
            || !self.zoom.is_finite()
            || !(0.05..=16.).contains(&self.zoom)
        {
            return Err("Invalid PIN position or zoom".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct PersistedPin<T> {
    schema: u32,
    pub id: String,
    pub placement: PinPlacement,
    pub document: T,
}

#[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
pub(crate) struct RestorePins<T> {
    pub pins: Vec<PersistedPin<T>>,
    pub errors: Vec<(PathBuf, String)>,
}

#[derive(Clone)]
pub(crate) struct PinStore {
    root: PathBuf,
}

impl PinStore {
    pub fn open(root: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|error| format!("Create PIN directory: {error}"))?;
        let root = root
            .canonicalize()
            .map_err(|error| format!("Resolve PIN directory: {error}"))?;
        Ok(Self { root })
    }

    #[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
    pub fn create<T: Serialize>(
        &self,
        document: &T,
        placement: PinPlacement,
    ) -> Result<String, String> {
        let id = self.reserve_id()?;
        self.create_reserved(&id, document, placement)?;
        Ok(id)
    }

    pub fn reserve_id(&self) -> Result<String, String> {
        let epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("Read PIN timestamp: {error}"))?
            .as_nanos();
        let serial = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Ok(format!("{epoch:x}-{:x}-{serial:x}", std::process::id()))
    }

    pub fn create_reserved<T: Serialize>(
        &self,
        id: &str,
        document: &T,
        placement: PinPlacement,
    ) -> Result<(), String> {
        placement.validate()?;
        let path = self.path(id)?;
        if path.exists() {
            // A previous commit may have succeeded before directory sync failed.
            let _: PersistedPin<serde::de::IgnoredAny> = self.load(&path)?;
            return self.save(id, document, placement);
        }
        let record = PersistedPin {
            schema: SCHEMA,
            id: id.to_owned(),
            placement,
            document,
        };
        self.write(id, &record, false)
    }

    pub fn save<T: Serialize>(
        &self,
        id: &str,
        document: &T,
        placement: PinPlacement,
    ) -> Result<(), String> {
        placement.validate()?;
        let path = self.path(id)?;
        check_record_file(&path)?;
        let record = PersistedPin {
            schema: SCHEMA,
            id: id.to_owned(),
            placement,
            document,
        };
        self.write(id, &record, true)
    }

    pub fn record_paths(&self, errors: &mut Vec<(PathBuf, String)>) -> Vec<PathBuf> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) => {
                errors.push((self.root.clone(), error.to_string()));
                return Vec::new();
            }
        };
        let mut paths = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) if entry.path().extension().is_some_and(|ext| ext == "json") => {
                    paths.push(entry.path());
                }
                Ok(_) => {}
                Err(error) => errors.push((self.root.clone(), error.to_string())),
            }
        }
        paths.sort();
        paths
    }

    #[cfg(any(test, all(feature = "screen-tools-fixture", debug_assertions)))]
    pub fn restore<T: DeserializeOwned>(&self) -> RestorePins<T> {
        let mut result = RestorePins {
            pins: Vec::new(),
            errors: Vec::new(),
        };
        let paths = self.record_paths(&mut result.errors);
        for path in paths {
            match self.load(&path) {
                Ok(pin) => result.pins.push(pin),
                Err(error) => result.errors.push((path, error)),
            }
        }
        result
    }

    pub fn close(&self, id: &str) -> Result<(), String> {
        let path = self.path(id)?;
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_file() => {
                return Err("PIN recovery record is not a regular file".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(format!("Inspect PIN recovery record: {error}")),
        }
        fs::remove_file(path).map_err(|error| format!("Close PIN recovery record: {error}"))?;
        sync_directory(&self.root)
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if id.is_empty()
            || id.len() > 80
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("Invalid PIN identity".into());
        }
        Ok(self.root.join(format!("{id}.json")))
    }

    pub fn load<T: DeserializeOwned>(&self, path: &Path) -> Result<PersistedPin<T>, String> {
        check_record_file(path)?;
        let reader = BufReader::new(
            File::open(path).map_err(|error| format!("Open PIN recovery record: {error}"))?,
        );
        let record: PersistedPin<T> = serde_json::from_reader(reader)
            .map_err(|error| format!("Read PIN recovery record: {error}"))?;
        if record.schema != SCHEMA {
            return Err(format!("Unsupported PIN schema {}", record.schema));
        }
        if self.path(&record.id)? != path {
            return Err("PIN recovery identity does not match its filename".into());
        }
        record.placement.validate()?;
        Ok(record)
    }

    fn write<T: Serialize>(
        &self,
        id: &str,
        record: &PersistedPin<T>,
        replace: bool,
    ) -> Result<(), String> {
        let path = self.path(id)?;
        let mut pending = tempfile::Builder::new()
            .prefix(".pin-pending-")
            .tempfile_in(&self.root)
            .map_err(|error| format!("Prepare PIN recovery record: {error}"))?;
        {
            // Check complete chunks instead of every JSON digit and separator.
            // The final partial chunk must pass the same limit before publication.
            let mut writer = BufWriter::new(BoundedWriter {
                inner: pending.as_file_mut(),
                remaining: MAX_RECORD_BYTES,
            });
            serde_json::to_writer(&mut writer, record)
                .map_err(|error| format!("Write PIN recovery record: {error}"))?;
            writer
                .flush()
                .map_err(|error| format!("Flush PIN recovery record: {error}"))?;
        }
        pending
            .as_file()
            .sync_all()
            .map_err(|error| format!("Sync PIN recovery record: {error}"))?;
        if replace {
            pending.persist(path)
        } else {
            pending.persist_noclobber(path)
        }
        .map_err(|error| format!("Commit PIN recovery record: {}", error.error))?;
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        if std::env::var_os("AMEOW_CAPTURE_TRACE").is_some() {
            eprintln!("capture_trace phase=pin_commit id={id} replace={replace}");
        }
        sync_directory(&self.root)
    }
}

#[cfg(test)]
#[path = "capture_pin/fast_tests.rs"]
mod fast_tests;

struct BoundedWriter<W> {
    inner: W,
    remaining: u64,
}

impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() as u64 > self.remaining {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "PIN recovery record exceeds its size limit",
            ));
        }
        let written = self.inner.write(bytes)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn check_record_file(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Inspect PIN recovery record: {error}"))?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_RECORD_BYTES {
        return Err("PIN recovery record is not a supported regular file".into());
    }
    Ok(())
}

fn sync_directory(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("Sync PIN directory: {error}"))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn placement() -> PinPlacement {
        PinPlacement {
            image_only: true,
            bounds: [-300., 25., 240., 160.],
            zoom: 0.5,
            display: None,
        }
    }

    #[test]
    fn buffered_record_checks_the_last_chunk_before_commit() {
        for limit in [5, 6] {
            let mut bytes = Vec::new();
            let mut writer = BufWriter::with_capacity(
                4,
                BoundedWriter {
                    inner: &mut bytes,
                    remaining: limit,
                },
            );
            writer.write_all(b"abc").unwrap();
            writer.write_all(b"def").unwrap();
            if limit == 5 {
                assert_eq!(
                    writer.flush().unwrap_err().kind(),
                    std::io::ErrorKind::InvalidData
                );
                drop(writer);
                assert_eq!(bytes, b"abc");
            } else {
                writer.flush().unwrap();
                drop(writer);
                assert_eq!(bytes, b"abcdef");
            }
        }
    }

    #[test]
    fn restart_recovers_editable_payload_and_only_still_open_pins() {
        let dir = tempfile::tempdir().unwrap();
        let store = PinStore::open(dir.path().to_owned()).unwrap();
        let editable = json!({"rgba":[255, 30, 10, 255], "objects":[{"text":"可修改"}]});
        let first = store.create(&editable, placement()).unwrap();
        let closed = store.create(&editable, placement()).unwrap();
        store.close(&closed).unwrap();
        store.close(&closed).unwrap();
        drop(store);
        let restored = PinStore::open(dir.path().to_owned())
            .unwrap()
            .restore::<Value>();
        assert!(restored.errors.is_empty());
        assert_eq!(restored.pins.len(), 1);
        assert_eq!(restored.pins[0].id, first);
        assert_eq!(restored.pins[0].document, editable);
        assert_eq!(restored.pins[0].placement, placement());
    }

    #[test]
    fn rejected_save_preserves_previous_recoverable_document() {
        let dir = tempfile::tempdir().unwrap();
        let store = PinStore::open(dir.path().to_owned()).unwrap();
        let id = store
            .create(&json!({"text":"original"}), placement())
            .unwrap();
        let mut invalid = placement();
        invalid.zoom = f32::NAN;
        assert!(store.save(&id, &json!({"text":"lost"}), invalid).is_err());
        let restored = store.restore::<Value>();
        assert_eq!(restored.pins[0].document["text"], "original");
        store
            .save(&id, &json!({"text":"edited"}), placement())
            .unwrap();
        assert_eq!(store.restore::<Value>().pins[0].document["text"], "edited");
    }

    #[test]
    fn failed_serialization_leaves_previous_pin_available_for_retry() {
        struct Fails;
        impl Serialize for Fails {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("injected write failure"))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let store = PinStore::open(dir.path().to_owned()).unwrap();
        let id = store
            .create(&json!({"text":"original"}), placement())
            .unwrap();
        assert!(store.save(&id, &Fails, placement()).is_err());
        let restored = store.restore::<Value>();
        assert!(restored.errors.is_empty());
        assert_eq!(restored.pins[0].document["text"], "original");
        store
            .save(&id, &json!({"text":"retry"}), placement())
            .unwrap();
        assert_eq!(store.restore::<Value>().pins[0].document["text"], "retry");
    }

    #[test]
    fn corrupt_record_does_not_hide_other_pins_or_get_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = PinStore::open(dir.path().to_owned()).unwrap();
        store
            .create(&json!({"text":"healthy"}), placement())
            .unwrap();
        let corrupt = dir.path().join("broken.json");
        fs::write(&corrupt, b"{").unwrap();
        fs::write(dir.path().join(".pin-pending-interrupted"), b"{").unwrap();
        let restored = store.restore::<Value>();
        assert_eq!(restored.pins.len(), 1);
        assert_eq!(restored.errors.len(), 1);
        assert_eq!(fs::read(corrupt).unwrap(), b"{");
        assert!(store.close("../outside").is_err());
    }
}
