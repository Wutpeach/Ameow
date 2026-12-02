use super::{Result, model::*};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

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
#[derive(Clone, Debug)]
pub struct Receipt {
    pub note_id: String,
    pub session_id: String,
    pub revision: u64,
}
pub struct Session {
    pub envelope: Envelope,
    pub editor: Editor,
    pub id: String,
    pub saved_revision: Option<u64>,
    pub error: Option<String>,
}
impl Session {
    pub fn new(envelope: Envelope, saved: bool) -> Result<Self> {
        Ok(Self {
            editor: Editor::new(&envelope)?,
            id: new_id(),
            saved_revision: saved.then_some(envelope.revision),
            envelope,
            error: None,
        })
    }
    pub fn dirty(&self) -> bool {
        self.saved_revision != Some(self.editor.revision)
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
                self.saved_revision = Some(self.saved_revision.unwrap_or(0).max(r.revision));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub fn set_deleted(&mut self, deleted: bool) -> Result<()> {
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
            || metadata.len() > 24 * 1024 * 1024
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
        let path = self.note_dir(&e.note_id)?.join("note.json");
        if path.exists() {
            let old = self.read(&e.note_id)?;
            if old.revision > e.revision {
                return Err("Stale note snapshot".into());
            }
        }
        for asset in e.snapshot.doc.assets() {
            let path = self.asset_path(&e.note_id, &asset)?;
            let bytes = fs::read(path).map_err(|_| "图片副本尚不可用 / Image copy unavailable")?;
            if format!("{:x}", Sha256::digest(&bytes)) != asset.split('.').next().unwrap_or("") {
                return Err("Image copy is damaged".into());
            }
        }
        atomic_write(
            &path,
            &serde_json::to_vec_pretty(e).map_err(|e| e.to_string())?,
        )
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
        let format = image::guess_format(bytes).map_err(|_| "不支持此图片 / Unsupported image")?;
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
        };
        s.editor.replace("b").unwrap();
        s.acknowledge(&receipt, Ok(()));
        assert!(s.dirty());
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
