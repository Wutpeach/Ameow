use super::*;
use crate::capture_annotation::{Document, ImageData, MAX_IMAGE_BYTES};
use ring::digest::{SHA256, digest};
use std::io::Read;
use std::sync::Weak;

pub(crate) trait PinPayload: Serialize {
    fn edits(&self) -> impl Serialize {
        self
    }
    fn image(&self) -> Result<Option<&Arc<ImageData>>, String> {
        Ok(None)
    }
    fn read(store: &PinStore, path: &Path) -> Result<PersistedPin<Self>, String>
    where
        Self: DeserializeOwned,
    {
        store.read_record(path)
    }
}

#[cfg(test)]
impl PinPayload for serde_json::Value {}

impl PinPayload for Document {
    fn edits(&self) -> impl Serialize {
        self.pin_edits()
    }
    fn image(&self) -> Result<Option<&Arc<ImageData>>, String> {
        self.validate()?;
        Ok(Some(&self.source))
    }
    fn read(store: &PinStore, path: &Path) -> Result<PersistedPin<Self>, String> {
        let PersistedPin {
            schema,
            id,
            placement,
            source,
            mut document,
        } = store.read_record::<Document<Option<Arc<ImageData>>>>(path)?;
        let image = match (&source, document.source.take()) {
            (None, Some(image)) => image,
            (Some(reference), None) => {
                let image = reference.load(&store.root, &id, check_record_file(path)?)?;
                Arc::new(image)
            }
            _ => return Err("Invalid PIN image reference".into()),
        };
        let document = document.with_source(image);
        document.validate()?;
        store.remember(&id, source.clone(), &document.source);
        Ok(PersistedPin {
            schema,
            id,
            placement,
            source,
            document,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Source {
    generation: String,
    width: u32,
    height: u32,
    sha256: [u8; 32],
}

fn checksum(bytes: &[u8]) -> [u8; 32] {
    digest(&SHA256, bytes).as_ref().try_into().unwrap()
}

impl Source {
    // Only a per-pin random generation is stored, never a path from disk.
    pub(super) fn path(&self, root: &Path, id: &str) -> Result<PathBuf, String> {
        if self.generation.len() != 16
            || !self.generation.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err("Invalid PIN image generation".into());
        }
        Ok(root.join(format!("{id}.{}.rgba", self.generation)))
    }

    pub(super) fn stage(
        root: &Path,
        id: &str,
        image: &ImageData,
    ) -> Result<(Self, tempfile::NamedTempFile), String> {
        let prefix = format!("{id}.");
        let mut file = tempfile::Builder::new()
            .prefix(&prefix)
            .rand_bytes(16)
            .suffix(".rgba")
            .tempfile_in(root)
            .map_err(|e| format!("Prepare PIN pixels: {e}"))?;
        let generation = file
            .path()
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix(&prefix))
            .ok_or("Invalid PIN image filename")?
            .to_owned();
        file.write_all(&image.rgba)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|e| format!("Write PIN pixels: {e}"))?;
        sync_directory(root)?;
        let source = Self {
            generation,
            width: image.width,
            height: image.height,
            sha256: checksum(&image.rgba),
        };
        Ok((source, file))
    }

    fn load(&self, root: &Path, id: &str, record_len: u64) -> Result<ImageData, String> {
        let path = self.path(root, id)?;
        let len = check_record_file(&path)?;
        if len == 0
            || len > MAX_IMAGE_BYTES as u64
            || len + record_len > MAX_RECORD_BYTES
            || (self.width as u64 * self.height as u64).checked_mul(4) != Some(len)
        {
            return Err("Invalid PIN image size".into());
        }
        let mut rgba = vec![0; len as usize];
        File::open(path)
            .and_then(|mut file| file.read_exact(&mut rgba))
            .map_err(|e| format!("Read PIN pixels: {e}"))?;
        if checksum(&rgba) != self.sha256 {
            return Err("Damaged PIN pixels".into());
        }
        Ok(ImageData {
            width: self.width,
            height: self.height,
            rgba,
        })
    }

    fn open_pixels(&self, root: &Path, id: &str) -> Option<File> {
        let path = self.path(root, id).ok()?;
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        File::open(path).ok()
    }
}

// A path can be replaced, and an editor can preserve mtime when changing bytes.
// Identity protects retirement. Timestamps can reject reuse but cannot prove integrity.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    identity: (u64, u64),
    change: (i64, i64),
    len: u64,
}

#[cfg(unix)]
fn stamp(file: &File) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().ok()?;
    Some(Stamp {
        identity: (m.dev(), m.ino()),
        change: (m.ctime(), m.ctime_nsec()),
        len: m.len(),
    })
}

#[cfg(windows)]
fn stamp(file: &File) -> Option<Stamp> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };
    let mut id = BY_HANDLE_FILE_INFORMATION::default();
    let mut basic = FILE_BASIC_INFO::default();
    // Both queries use this open handle and write only their corresponding structures.
    unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), &mut id) == 0
            || GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&mut basic as *mut FILE_BASIC_INFO).cast(),
                std::mem::size_of_val(&basic) as u32,
            ) == 0
        {
            return None;
        }
    }
    Some(Stamp {
        identity: (
            id.dwVolumeSerialNumber as u64,
            (id.nFileIndexHigh as u64) << 32 | id.nFileIndexLow as u64,
        ),
        change: (basic.ChangeTime, basic.LastWriteTime),
        len: (id.nFileSizeHigh as u64) << 32 | id.nFileSizeLow as u64,
    })
}

// The editor serializes saves and waits for the last one before closing.
// Keep only a weak identity, so a closed editor cannot retain a screenshot.
#[derive(Clone)]
pub(super) struct CachedSource {
    pub(super) source: Source,
    image: Weak<ImageData>,
    stamp: Option<Stamp>,
}

impl CachedSource {
    // Acquire delete access before removing or replacing the descriptor. A
    // sharing violation must leave the last committed pair available to retry.
    pub(super) fn prepare_remove(&self, root: &Path, id: &str) -> Result<Option<Retired>, String> {
        let path = self.source.path(root, id)?;
        match fs::symlink_metadata(&path) {
            Ok(m) if !m.is_file() => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Inspect PIN pixels: {e}")),
            _ => {}
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::DELETE};
            options.access_mode(GENERIC_READ | DELETE);
        }
        let file = options
            .open(&path)
            .map_err(|e| format!("Retire PIN pixels: {e}"))?;
        let owned = match (self.stamp, stamp(&file)) {
            (Some(saved), Some(now)) => saved.identity == now.identity,
            _ => self.source.load(root, id, 0).is_ok(),
        };
        Ok(owned.then_some(Retired { path, file }))
    }

    pub(super) fn matches(&self, root: &Path, id: &str, image: &Arc<ImageData>) -> bool {
        let Some(saved) = self.stamp else {
            return false;
        };
        let Some(mut file) = self.source.open_pixels(root, id) else {
            return false;
        };
        if saved.len != image.rgba.len() as u64 || stamp(&file) != Some(saved) {
            return false;
        }
        if !self.image.ptr_eq(&Arc::downgrade(image))
            && (self.source.width != image.width
                || self.source.height != image.height
                || checksum(&image.rgba) != self.source.sha256)
        {
            return false;
        }
        // Even change time can collide. Compare on the same handle without
        // copying or hashing a second full image on every annotation edit.
        const CHUNK: usize = 256 * 1024;
        let mut buffer = vec![0; CHUNK.min(image.rgba.len())];
        image.rgba.chunks(CHUNK).all(|expected| {
            let bytes = &mut buffer[..expected.len()];
            file.read_exact(bytes).is_ok() && bytes == expected
        })
    }
}

impl PinStore {
    pub(super) fn remember(&self, id: &str, source: Option<Source>, image: &Arc<ImageData>) {
        let cached = source.map(|source| {
            let stamp = source.open_pixels(&self.root, id).and_then(|f| stamp(&f));
            CachedSource {
                source,
                image: Arc::downgrade(image),
                stamp,
            }
        });
        self.sources.lock().unwrap().insert(id.to_owned(), cached);
    }
    pub(super) fn previous_source(&self, id: &str) -> Result<Option<CachedSource>, String> {
        if let Some(source) = self.sources.lock().unwrap().get(id).cloned() {
            return Ok(source);
        }
        let record = self.read_record::<serde::de::IgnoredAny>(&self.path(id)?)?;
        Ok(record.source.map(|source| CachedSource {
            source,
            image: Weak::new(),
            stamp: None,
        }))
    }
}

pub(super) struct Retired {
    path: PathBuf,
    file: File,
}
impl Retired {
    pub(super) fn remove(self) -> Result<(), String> {
        if stamp(&self.file).is_some_and(|saved| {
            File::open(&self.path)
                .ok()
                .and_then(|f| stamp(&f))
                .is_none_or(|now| saved.identity != now.identity)
        }) {
            return Ok(());
        }
        fs::remove_file(self.path).map_err(|error| format!("Remove PIN pixels: {error}"))
    }
}
