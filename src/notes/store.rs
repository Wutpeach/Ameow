use super::{Result, model::*};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub const MAX_NOTE_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MIN_WINDOW_WIDTH: f32 = 320.;
pub const MIN_WINDOW_HEIGHT: f32 = 160.;
pub const UNSUPPORTED_IMAGE: &str = "不支持此图片 / Unsupported image";

#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Workspace {
    pub enabled: bool,
    pub recent: Option<String>,
    pub bounds: Option<[f32; 4]>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            enabled: true,
            recent: None,
            bounds: None,
        }
    }
}
/// Stored logical bounds are constrained to an available display after monitor changes.
pub fn recover_bounds(saved: Option<[f32; 4]>, displays: &[[f32; 4]]) -> [f32; 4] {
    let first = displays.first().copied().unwrap_or([0., 0., 1280., 800.]);
    let requested = saved
        .filter(|b| b.iter().all(|v| v.is_finite()))
        .unwrap_or([
            first[0] + (first[2] - 400.) / 2.,
            first[1] + (first[3] - 440.) / 2.,
            400.,
            440.,
        ]);
    let display = displays.iter().copied().find(|r| {
        requested[0] >= r[0]
            && requested[0] < r[0] + r[2]
            && requested[1] >= r[1]
            && requested[1] < r[1] + r[3]
    });
    let area = display.unwrap_or(first);
    let w = requested[2].clamp(MIN_WINDOW_WIDTH, 1600.).min((area[2] - 32.).max(1.));
    let h = requested[3].clamp(MIN_WINDOW_HEIGHT, 1400.).min((area[3] - 32.).max(1.));
    let x = if display.is_some() {
        requested[0]
    } else {
        area[0] + (area[2] - w) / 2.
    };
    let y = if display.is_some() {
        requested[1]
    } else {
        area[1] + (area[3] - h) / 2.
    };
    let left = area[0] + 16.;
    let top = area[1] + 16.;
    [x.clamp(left, (area[0] + area[2] - w - 16.).max(left)),
     y.clamp(top, (area[1] + area[3] - h - 16.).max(top)), w, h]
}
#[derive(Clone, Debug)]
pub struct Receipt {
    pub note_id: String,
    pub session_id: String,
    pub revision: u64,
    pub modified_at: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListChange {
    Pin(bool),
    Trash(u64),
}
impl ListChange {
    pub fn apply(self, note: &mut Envelope) {
        match self {
            Self::Pin(pinned) => note.pinned = pinned,
            Self::Trash(at) => note.deleted_at = Some(at),
        }
    }
}
pub struct Session {
    pub envelope: Envelope,
    pub editor: Editor,
    pub id: String,
    pub saved_revision: Option<u64>,
    pub error: Option<String>,
    pub list_change: Option<ListChange>,
}
impl Session {
    pub fn new(envelope: Envelope, saved: bool) -> Result<Self> {
        Ok(Self {
            editor: Editor::new(&envelope)?,
            id: new_id(),
            saved_revision: saved.then_some(envelope.revision),
            envelope,
            error: None,
            list_change: None,
        })
    }
    pub fn dirty(&self) -> bool {
        self.saved_revision != Some(self.editor.revision) || self.list_change.is_some()
    }
    pub fn snapshot(&self) -> Result<Envelope> {
        self.editor.ready()?;
        let mut e = self.envelope.clone();
        e.snapshot = self.editor.state.clone();
        e.revision = self.editor.revision;
        e.modified_at = self.editor.modified_at;
        e.validate()?;
        Ok(e)
    }
    pub fn acknowledge(&mut self, r: &Receipt, result: Result<()>) {
        if r.note_id != self.envelope.note_id || r.session_id != self.id {
            return;
        }
        match result {
            Ok(()) => {
                if self.saved_revision.is_none_or(|saved| saved <= r.revision) {
                    self.saved_revision = Some(r.revision);
                    self.envelope.modified_at = r.modified_at;
                }
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub fn set_deleted(&mut self, deleted: bool) -> Result<()> {
        if self.editor.is_locked() {
            return Err("Notes is finishing exit".into());
        }
        self.editor.ready()?;
        self.envelope.deleted_at = deleted.then(now);
        self.editor.revision += 1;
        Ok(())
    }
}
impl Store {
    pub fn new(app_root: impl AsRef<Path>) -> Self {
        Self {
            root: app_root.as_ref().join("notes"),
        }
    }
    pub fn note_dir(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err("Invalid note identity".into());
        }
        Ok(self.root.join(id))
    }
    pub fn asset_path(&self, id: &str, asset: &str) -> Result<PathBuf> {
        if !valid_asset(asset) {
            return Err("Invalid image identity".into());
        }
        Ok(self.note_dir(id)?.join("assets").join(asset))
    }
    pub fn workspace(&self) -> Result<Workspace> {
        let path = self.root.join("workspace.json");
        if !path.exists() {
            return Ok(Workspace::default());
        }
        let bytes = fs::read(&path)
            .map_err(|e| format!("读取 Notes 设置失败 / Read Notes settings: {e}"))?;
        if bytes.len() > 16384 {
            return Err("Invalid Notes settings".into());
        }
        let value: Workspace =
            serde_json::from_slice(&bytes).map_err(|e| format!("Notes settings: {e}"))?;
        if value.recent.as_ref().is_some_and(|id| !valid_id(id))
            || value
                .bounds
                .is_some_and(|b| b.iter().any(|v| !v.is_finite()))
        {
            return Err("Invalid Notes workspace".into());
        }
        Ok(value)
    }
    pub fn save_workspace(&self, workspace: &Workspace) -> Result<()> {
        atomic_write(
            &self.root.join("workspace.json"),
            &serde_json::to_vec_pretty(workspace).map_err(|e| e.to_string())?,
        )
    }
    pub fn read(&self, id: &str) -> Result<Envelope> {
        let path = self.note_dir(id)?.join("note.json");
        let metadata =
            fs::symlink_metadata(&path).map_err(|e| format!("读取笔记失败 / Read note: {e}"))?;
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > MAX_NOTE_FILE_BYTES as u64
        {
            return Err("Invalid note file".into());
        }
        let e: Envelope = serde_json::from_slice(&fs::read(&path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("笔记损坏，原文件已保留 / Damaged note retained: {e}"))?;
        e.validate()?;
        if e.note_id != id {
            return Err("Note identity mismatch".into());
        }
        Ok(e)
    }
    pub fn list(&self) -> (Vec<Envelope>, Vec<String>) {
        let mut notes = Vec::new();
        let mut errors = Vec::new();
        match fs::read_dir(&self.root) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(e) => {
                            let id = e.file_name().to_string_lossy().into_owned();
                            if !valid_id(&id) {
                                continue;
                            }
                            match self.read(&id) {
                                Ok(e) => notes.push(e),
                                Err(e) => errors.push(format!("{id}: {e}")),
                            }
                        }
                        Err(e) => errors.push(e.to_string()),
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => errors.push(e.to_string()),
        }
        notes.sort_by_key(|e| std::cmp::Reverse(e.modified_at));
        (notes, errors)
    }
    pub fn save(&self, e: &Envelope) -> Result<()> {
        e.validate()?;
        let bytes = serde_json::to_vec(e).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_NOTE_FILE_BYTES {
            return Err("单篇文字与格式超过保存容量，输入已保留 / Note text and formatting exceed storage capacity; input retained".into());
        }
        let path = self.note_dir(&e.note_id)?.join("note.json");
        if path.exists() {
            let old = self.read(&e.note_id)?;
            if old.revision > e.revision {
                return Err("Stale note snapshot".into());
            }
        }
        for asset in e.snapshot.doc.assets() {
            let path = self.asset_path(&e.note_id, &asset)?;
            // Copies are immutable and verified before publication; saving text only checks availability.
            let metadata =
                fs::metadata(path).map_err(|_| "图片副本尚不可用 / Image copy unavailable")?;
            if !metadata.is_file() || metadata.len() == 0 {
                return Err("图片副本尚不可用 / Image copy unavailable".into());
            }
        }
        atomic_write(&path, &bytes)
    }
    pub fn import_file(&self, note: &str, path: &Path) -> Result<String> {
        let m = fs::metadata(path).map_err(|e| format!("读取图片失败 / Read image: {e}"))?;
        if !m.is_file() || m.len() > 40 * 1024 * 1024 {
            return Err("请选择不大于 40 MB 的图片 / Choose an image up to 40 MB".into());
        }
        self.import_bytes(note, &fs::read(path).map_err(|e| e.to_string())?)
    }
    pub fn import_bytes(&self, note: &str, bytes: &[u8]) -> Result<String> {
        if bytes.len() > 40 * 1024 * 1024 {
            return Err("图片超过 40 MB / Image exceeds 40 MB".into());
        }
        let format = image::guess_format(bytes).map_err(|_| UNSUPPORTED_IMAGE)?;
        if matches!(format, image::ImageFormat::Bmp | image::ImageFormat::Tiff) {
            let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
                .into_dimensions()
                .map_err(|e| e.to_string())?;
            if u64::from(w) * u64::from(h) > 48_000_000 {
                return Err("图片尺寸过大 / Image dimensions too large".into());
            }
            let image =
                image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?;
            let mut png = std::io::Cursor::new(Vec::new());
            image
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            return self.import_bytes(note, png.get_ref());
        }
        let ext = match format {
            image::ImageFormat::Png => "png",
            image::ImageFormat::Jpeg => "jpg",
            image::ImageFormat::Gif => "gif",
            image::ImageFormat::WebP => "webp",
            _ => return Err("支持 PNG、JPEG、GIF 和 WebP / Use PNG, JPEG, GIF or WebP".into()),
        };
        let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
        let (w, h) = reader
            .into_dimensions()
            .map_err(|e| format!("图片无效 / Invalid image: {e}"))?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 48_000_000 {
            return Err("图片尺寸过大 / Image dimensions too large".into());
        }
        image::load_from_memory_with_format(bytes, format)
            .map_err(|e| format!("图片损坏 / Damaged image: {e}"))?;
        let asset = format!("{:x}.{ext}", Sha256::digest(bytes));
        let path = self.asset_path(note, &asset)?;
        if !path.exists() {
            atomic_write(&path, bytes)?;
        }
        Ok(asset)
    }
    pub fn permanently_delete(&self, note: &Envelope) -> Result<()> {
        if note.deleted_at.is_none() {
            return Err("请先移到最近删除 / Move to Recently deleted first".into());
        }
        let dir = self.note_dir(&note.note_id)?;
        let m = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
        if !m.is_dir() || m.file_type().is_symlink() {
            return Err("Invalid note directory".into());
        }
        fs::remove_dir_all(dir)
            .map_err(|e| format!("未能永久删除 / Could not permanently delete: {e}"))
    }
}
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().ok_or("Missing data directory")?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("无法创建笔记目录 / Create note directory: {e}"))?;
    let mut f = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("无法暂存笔记 / Stage note: {e}"))?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|e| format!("保存失败，输入已保留 / Save failed; input retained: {e}"))?;
    f.persist(path)
        .map_err(|e| format!("保存失败，输入已保留 / Replace failed; input retained: {e}"))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acknowledged_large_note_can_be_read_by_the_same_store() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut note = Envelope::blank();
        let text = std::iter::repeat_n("a".repeat(60), 99_999)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(text.len(), 6_099_938);
        let mut editor = Editor::new(&note).unwrap();
        editor.replace(&text).unwrap();
        note.snapshot = editor.state;
        note.revision = editor.revision;
        store.save(&note).unwrap();
        let bytes = fs::metadata(store.note_dir(&note.note_id).unwrap().join("note.json"))
            .unwrap()
            .len();
        eprintln!(
            "CAPACITY_REPRO body={} serialized={} blocks={}",
            text.len(),
            bytes,
            note.snapshot.doc.blocks.len()
        );
        assert_eq!(
            store.read(&note.note_id).unwrap().snapshot.doc.plain(),
            text
        );
    }
    #[test]
    fn encoded_capacity_rejection_preserves_readable_previous_revision_and_dirty_input() {
        use crate::notes::model::{Block, BlockKind, Inline, Marks};
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut session = Session::new(Envelope::blank(), false).unwrap();
        session
            .editor
            .replace("previous readable revision")
            .unwrap();
        let previous = session.snapshot().unwrap();
        store.save(&previous).unwrap();
        let path = store.note_dir(&previous.note_id).unwrap().join("note.json");
        let bytes = fs::read(&path).unwrap();
        let marks = Marks {
            link: Some(format!("https://example.com/{}", "a".repeat(8100))),
            ..Default::default()
        };
        session.editor.state.doc.blocks = (1..=9000)
            .map(|id| {
                std::sync::Arc::new(Block {
                    id,
                    kind: BlockKind::Paragraph,
                    content: vec![Inline::Text {
                        text: "a".into(),
                        marks: marks.clone(),
                    }],
                })
            })
            .collect();
        session.editor.state.doc.next_id = 9001;
        session.editor.revision += 1;
        let oversized = session.snapshot().unwrap();
        oversized.validate().unwrap();
        assert!(serde_json::to_vec(&oversized).unwrap().len() > MAX_NOTE_FILE_BYTES);
        assert!(
            store
                .save(&oversized)
                .unwrap_err()
                .contains("storage capacity")
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(
            store.read(&previous.note_id).unwrap().revision,
            previous.revision
        );
        assert!(session.dirty());
        assert_eq!(session.editor.state.doc.blocks.len(), 9000);
    }
    #[test]
    fn remembered_window_is_reachable_after_monitor_removal() {
        let primary = [0., 0., 1920., 1080.];
        let second = [1920., 0., 1280., 720.];
        let saved = Some([2500., 200., 400., 440.]);
        assert_eq!(
            recover_bounds(saved, &[primary, second]),
            [2500., 200., 400., 440.]
        );
        let recovered = recover_bounds(saved, &[primary]);
        assert!(recovered[0] >= 0. && recovered[0] + recovered[2] <= 1920.);
        assert!(recovered[1] >= 0. && recovered[1] + recovered[3] <= 1080.);
        assert_eq!(&recover_bounds(None, &[primary])[2..], &[400., 440.]);
    }
    #[test]
    fn image_copy_survives_source_removal_undo_recent_delete_and_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut s = Session::new(Envelope::blank(), false).unwrap();
        let source = tmp.path().join("original.png");
        fs::write(
            &source,
            include_bytes!("../../tests/fixtures/notes/image.png"),
        )
        .unwrap();
        let asset = store.import_file(&s.envelope.note_id, &source).unwrap();
        fs::remove_file(source).unwrap();
        s.editor.insert_image(asset.clone(), "图片".into()).unwrap();
        store.save(&s.snapshot().unwrap()).unwrap();
        s.editor.undo().unwrap();
        assert!(
            store
                .asset_path(&s.envelope.note_id, &asset)
                .unwrap()
                .is_file()
        );
        s.editor.redo().unwrap();
        s.set_deleted(true).unwrap();
        store.save(&s.snapshot().unwrap()).unwrap();
        assert!(
            store
                .read(&s.envelope.note_id)
                .unwrap()
                .deleted_at
                .is_some()
        );
        s.set_deleted(false).unwrap();
        store.save(&s.snapshot().unwrap()).unwrap();
        assert_eq!(
            store
                .read(&s.envelope.note_id)
                .unwrap()
                .snapshot
                .doc
                .assets()
                .len(),
            1
        );
        let other = Envelope::blank();
        store.save(&other).unwrap();
        s.set_deleted(true).unwrap();
        store.permanently_delete(&s.snapshot().unwrap()).unwrap();
        assert!(store.read(&other.note_id).is_ok());
        assert!(!store.note_dir(&s.envelope.note_id).unwrap().exists());
    }
    #[cfg(windows)]
    #[test]
    fn actual_sharing_failure_keeps_previous_file_and_latest_retry() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut s = Session::new(Envelope::blank(), false).unwrap();
        s.editor.replace("旧内容").unwrap();
        store.save(&s.snapshot().unwrap()).unwrap();
        let path = store
            .note_dir(&s.envelope.note_id)
            .unwrap()
            .join("note.json");
        let before = fs::read(&path).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        s.editor.replace("新输入").unwrap();
        assert!(store.save(&s.snapshot().unwrap()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        drop(lock);
        store.save(&s.snapshot().unwrap()).unwrap();
        assert!(
            store
                .read(&s.envelope.note_id)
                .unwrap()
                .snapshot
                .doc
                .plain()
                .ends_with("新输入")
        );
    }
    #[test]
    fn stale_ack_does_not_clear_new_edits_or_another_session() {
        let mut s = Session::new(Envelope::blank(), false).unwrap();
        s.editor.replace("a").unwrap();
        let receipt = Receipt {
            note_id: s.envelope.note_id.clone(),
            session_id: s.id.clone(),
            revision: s.editor.revision,
            modified_at: s.editor.modified_at,
        };
        s.editor.replace("b").unwrap();
        s.acknowledge(&receipt, Ok(()));
        assert!(s.dirty());
        assert_eq!(s.envelope.modified_at, receipt.modified_at);
        let other = Receipt {
            session_id: new_id(),
            revision: s.editor.revision,
            ..receipt.clone()
        };
        s.acknowledge(&other, Ok(()));
        assert!(s.dirty());
        s.acknowledge(
            &Receipt {
                revision: s.editor.revision,
                ..receipt
            },
            Ok(()),
        );
        assert!(!s.dirty());
    }
    #[test]
    fn independent_root_roundtrip_and_failed_replace_preserve_disk_and_memory() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut s = Session::new(Envelope::blank(), false).unwrap();
        s.editor.replace("中文🙂").unwrap();
        let first = s.snapshot().unwrap();
        store.save(&first).unwrap();
        assert_eq!(store.read(&first.note_id).unwrap().snapshot, first.snapshot);
        s.editor.replace("新").unwrap();
        let path = store.note_dir(&first.note_id).unwrap().join("note.json");
        let old = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(store.save(&s.snapshot().unwrap()).is_err());
        assert!(s.dirty());
        assert!(s.editor.state.doc.plain().ends_with('新'));
        fs::remove_dir(&path).unwrap();
        fs::write(&path, &old).unwrap();
        store.save(&s.snapshot().unwrap()).unwrap();
        assert_eq!(store.list().0.len(), 1);
    }
    #[test]
    fn unknown_schema_is_retained_instead_of_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let note = Envelope::blank();
        let path = store.note_dir(&note.note_id).unwrap().join("note.json");
        atomic_write(&path, b"{\"schemaVersion\":999}").unwrap();
        let before = fs::read(&path).unwrap();
        assert!(store.save(&note).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
        assert_eq!(store.list().1.len(), 1);
    }
}
