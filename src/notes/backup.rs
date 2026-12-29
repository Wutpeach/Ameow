//! Portable ZIP snapshots. Restore only publishes new note identities.
use super::{
    Result,
    model::{Envelope, new_id, valid_asset, valid_id},
    store::{MAX_NOTE_FILE_BYTES, Store, atomic_write},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    files: BTreeMap<String, String>,
}
#[derive(Debug)]
pub struct RestoreReceipt {
    pub note_ids: Vec<String>,
}
#[cfg(test)]
thread_local! {
    static HASH_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
fn hash(bytes: &[u8]) -> String {
    #[cfg(test)]
    HASH_CALLS.set(HASH_CALLS.get() + 1);
    format!("{:x}", Sha256::digest(bytes))
}
fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > limit as u64 {
        return Err("Invalid Notes backup source".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}
fn member_limit(name: &str) -> Result<usize> {
    match name {
        "workspace.json" | "preferences.json" => return Ok(65_536),
        _ => {}
    }
    let parts: Vec<_> = name.split('/').collect();
    match parts.as_slice() {
        ["notes", id, "note.json"] if valid_id(id) => Ok(MAX_NOTE_FILE_BYTES),
        ["notes", id, "assets", asset] if valid_id(id) && valid_asset(asset) => {
            Ok(40 * 1024 * 1024)
        }
        _ => Err("Invalid Notes backup member".into()),
    }
}
fn asset_valid(name: &str, digest: &str) -> Result<()> {
    if name.contains("/assets/")
        && name.rsplit('/').next().and_then(|s| s.split('.').next()) != Some(digest)
    {
        return Err("图片副本损坏，操作已取消 / Damaged attachment; operation cancelled".into());
    }
    Ok(())
}
impl Store {
    /// Call after settling live sessions; on-disk snapshots alone cannot include unsaved input.
    pub fn backup_to(&self, parent: &Path) -> Result<PathBuf> {
        if !parent.is_dir() {
            return Err("请选择备份目录 / Choose a backup directory".into());
        }
        let (notes, errors) = self.list();
        if !errors.is_empty() {
            return Err(format!(
                "备份未完成，原笔记已保留 / Backup incomplete; original notes retained: {}",
                errors.join("; ")
            ));
        }
        let mut paths = Vec::new();
        for note in notes {
            let id = &note.note_id;
            let dir_meta = fs::symlink_metadata(self.note_dir(id)?).map_err(|e| e.to_string())?;
            if !dir_meta.is_dir() || dir_meta.file_type().is_symlink() {
                return Err("Invalid Notes backup directory".into());
            }
            paths.push((
                format!("notes/{id}/note.json"),
                self.note_dir(id)?.join("note.json"),
            ));
            let assets = self.note_dir(id)?.join("assets");
            if assets.exists() {
                let metadata = fs::symlink_metadata(&assets).map_err(|e| e.to_string())?;
                if !metadata.is_dir() || metadata.file_type().is_symlink() {
                    return Err("Invalid Notes asset directory".into());
                }
                for entry in fs::read_dir(assets).map_err(|e| e.to_string())? {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let asset = entry.file_name().to_string_lossy().into_owned();
                    if !valid_asset(&asset) {
                        return Err(
                            "Unknown Notes attachment; backup cancelled without changing data"
                                .into(),
                        );
                    }
                    paths.push((format!("notes/{id}/assets/{asset}"), entry.path()));
                }
            }
            for asset in note.snapshot.doc.assets() {
                if !self.asset_path(id, &asset)?.is_file() {
                    return Err(
                        "缺少图片副本，未生成备份 / Missing attachment; backup cancelled".into(),
                    );
                }
            }
        }
        for name in ["workspace.json", "preferences.json"] {
            let path = self.root.join(name);
            if path.exists() {
                paths.push((name.into(), path));
            }
        }
        let mut staging = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        let mut writer = zip::ZipWriter::new(staging.as_file_mut());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut manifest = Manifest {
            version: 1,
            files: BTreeMap::new(),
        };
        for (name, path) in paths {
            let bytes = read_file(&path, member_limit(&name)?)?;
            let digest = hash(&bytes);
            asset_valid(&name, &digest)?;
            manifest.files.insert(name.clone(), digest);
            writer
                .start_file(&name, options)
                .map_err(|e| e.to_string())?;
            writer.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        writer
            .start_file("manifest.json", options)
            .map_err(|e| e.to_string())?;
        writer
            .write_all(&serde_json::to_vec(&manifest).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        staging.as_file().sync_all().map_err(|e| e.to_string())?;
        let destination = parent.join(format!("Ameow-Notes-{}.zip", new_id()));
        staging
            .persist_noclobber(&destination)
            .map_err(|e| e.to_string())?;
        Ok(destination)
    }
    pub fn restore_backup(&self, source: &Path) -> Result<RestoreReceipt> {
        let mut archive = zip::ZipArchive::new(fs::File::open(source).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut manifest_bytes = Vec::new();
        {
            let file = archive
                .by_name("manifest.json")
                .map_err(|_| "不是 Ameow 便签备份 / Not an Ameow Notes backup")?;
            if file.size() > MAX_NOTE_FILE_BYTES as u64 {
                return Err("Invalid backup manifest".into());
            }
            file.take(MAX_NOTE_FILE_BYTES as u64 + 1)
                .read_to_end(&mut manifest_bytes)
                .map_err(|e| e.to_string())?;
        }
        let manifest: Manifest =
            serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
        if manifest.version != 1 || archive.len() != manifest.files.len() + 1 {
            return Err("Unsupported or incomplete Notes backup".into());
        }
        fs::create_dir_all(&self.root).map_err(|e| e.to_string())?;
        let staging = tempfile::Builder::new()
            .prefix(".restore-")
            .tempdir_in(&self.root)
            .map_err(|e| e.to_string())?;
        let mut seen = HashSet::new();
        for index in 0..archive.len() {
            let mut member = archive.by_index(index).map_err(|e| e.to_string())?;
            let name = member.name().map_err(|e| e.to_string())?.into_owned();
            if !seen.insert(name.clone()) {
                return Err("Duplicate Notes backup member".into());
            }
            if name == "manifest.json" {
                continue;
            }
            let limit = member_limit(&name)?;
            let expected = manifest
                .files
                .get(&name)
                .ok_or("Unexpected Notes backup member")?;
            if member.size() > limit as u64
                || member
                    .unix_mode()
                    .is_some_and(|mode| mode & 0o170000 == 0o120000)
            {
                return Err("Invalid Notes backup file".into());
            }
            let mut bytes = Vec::new();
            (&mut member)
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > limit || hash(&bytes) != *expected {
                return Err("备份校验失败，原笔记未改变 / Backup verification failed; existing notes unchanged".into());
            }
            asset_valid(&name, expected)?;
            atomic_write(&staging.path().join(&name), &bytes)?;
        }
        let mut copies = Vec::new();
        for name in manifest
            .files
            .keys()
            .filter(|name| name.ends_with("/note.json"))
        {
            let path = staging.path().join(name);
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            let note: Envelope = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            note.validate()?;
            let old = name.split('/').nth(1).ok_or("Missing note identity")?;
            if note.note_id != old {
                return Err("Backup note identity mismatch".into());
            }
            let dir = path.parent().ok_or("Missing restored note directory")?;
            for asset in note.snapshot.doc.assets() {
                if !dir.join("assets").join(asset).is_file() {
                    return Err(
                        "备份缺少图片，恢复已取消 / Missing backup attachment; restore cancelled"
                            .into(),
                    );
                }
            }
            let id = new_id();
            let mut value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            value["noteId"] = serde_json::Value::String(id.clone());
            atomic_write(
                &path,
                &serde_json::to_vec(&value).map_err(|e| e.to_string())?,
            )?;
            copies.push((id, dir.to_path_buf()));
        }
        let known: HashSet<_> = manifest
            .files
            .keys()
            .filter_map(|name| name.strip_suffix("/note.json"))
            .collect();
        for name in manifest
            .files
            .keys()
            .filter(|name| name.contains("/assets/"))
        {
            let prefix = name.split("/assets/").next().unwrap();
            if !known.contains(prefix) {
                return Err("Orphan backup attachment".into());
            }
        }
        let mut published = Vec::new();
        if copies.iter().any(|(id, _)| self.root.join(id).exists()) {
            return Err("Restore identity collision; original notes unchanged".into());
        }
        for (id, dir) in &copies {
            let destination = self.note_dir(id)?;
            if let Err(error) = fs::rename(dir, &destination) {
                let mut failures = Vec::new();
                for path in published {
                    if let Err(e) = fs::remove_dir_all(path) {
                        failures.push(e.to_string());
                    }
                }
                return Err(format!(
                    "恢复副本发布失败 / Restore copy publication failed: {error}; {}",
                    failures.join("; ")
                ));
            }
            published.push(destination);
        }
        Ok(RestoreReceipt {
            note_ids: copies.into_iter().map(|(id, _)| id).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::{model::Editor, preferences::Preferences};
    fn archive_fixture(parent: &Path, entries: Vec<(String, Vec<u8>)>, bad_hash: bool) -> PathBuf {
        let path = parent.join(format!("fixture-{}.zip", new_id()));
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let mut manifest = Manifest {
            version: 1,
            files: BTreeMap::new(),
        };
        for (name, bytes) in entries {
            manifest.files.insert(
                name.clone(),
                if bad_hash {
                    "0".repeat(64)
                } else {
                    hash(&bytes)
                },
            );
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&bytes).unwrap();
        }
        zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.finish().unwrap();
        path
    }
    #[test]
    fn rejected_archives_preserve_every_existing_note_and_publish_no_safe_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let existing = Envelope::blank();
        store.save(&existing).unwrap();
        let original_path = store.note_dir(&existing.note_id).unwrap().join("note.json");
        let original = fs::read(&original_path).unwrap();
        let mut incoming = Envelope::blank();
        let other = Store::new(tmp.path().join("source"));
        let asset = other
            .import_bytes(
                &incoming.note_id,
                include_bytes!("../../tests/fixtures/notes/image.png"),
            )
            .unwrap();
        let mut editor = Editor::new(&incoming).unwrap();
        editor.insert_image(asset.clone(), "image".into()).unwrap();
        incoming.snapshot = editor.state;
        let note_name = format!("notes/{}/note.json", incoming.note_id);
        let asset_name = format!("notes/{}/assets/{asset}", incoming.note_id);
        let bytes = serde_json::to_vec(&incoming).unwrap();
        let cases = [
            archive_fixture(
                tmp.path(),
                vec![("../outside.txt".into(), b"unsafe".to_vec())],
                false,
            ),
            archive_fixture(tmp.path(), vec![(note_name.clone(), bytes.clone())], false),
            archive_fixture(
                tmp.path(),
                vec![
                    (note_name.clone(), bytes.clone()),
                    (asset_name.clone(), b"corrupt".to_vec()),
                ],
                false,
            ),
            archive_fixture(
                tmp.path(),
                vec![
                    (note_name, bytes),
                    (
                        asset_name,
                        include_bytes!("../../tests/fixtures/notes/image.png").to_vec(),
                    ),
                ],
                true,
            ),
        ];
        for path in cases {
            assert!(store.restore_backup(&path).is_err());
            assert_eq!(fs::read(&original_path).unwrap(), original);
            assert_eq!(store.list().0.len(), 1);
        }
        assert!(!tmp.path().join("outside.txt").exists());
    }
    #[test]
    fn full_backup_survives_source_removal_and_restores_live_and_deleted_safe_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut note = Envelope::blank();
        let asset = store
            .import_bytes(
                &note.note_id,
                include_bytes!("../../tests/fixtures/notes/image.png"),
            )
            .unwrap();
        let mut editor = Editor::new(&note).unwrap();
        editor.replace("旧版图文笔记").unwrap();
        editor.insert_image(asset.clone(), "image".into()).unwrap();
        note.snapshot = editor.state;
        store.save(&note).unwrap();
        let note_path = store.note_dir(&note.note_id).unwrap().join("note.json");
        let mut raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&note_path).unwrap()).unwrap();
        raw["future"] = serde_json::json!({"safe":true});
        fs::write(&note_path, serde_json::to_vec(&raw).unwrap()).unwrap();
        let before = fs::read(&note_path).unwrap();
        let mut deleted = Envelope::blank();
        deleted.deleted_at = Some(12);
        store.save(&deleted).unwrap();
        store
            .save_preferences(&Preferences {
                font_size: 19,
                ..Default::default()
            })
            .unwrap();
        store
            .save_workspace(&super::super::store::Workspace {
                recent: Some(note.note_id.clone()),
                ..Default::default()
            })
            .unwrap();
        HASH_CALLS.set(0);
        let backup = store.backup_to(tmp.path()).unwrap();
        // Two notes, one attachment, preferences and workspace.
        assert_eq!(HASH_CALLS.get(), 5);
        let receiver_tmp = tempfile::tempdir().unwrap();
        let receiver = Store::new(receiver_tmp.path());
        let moved = receiver_tmp.path().join("moved-backup.zip");
        fs::rename(&backup, &moved).unwrap();
        let backup = moved;
        {
            let mut archive = zip::ZipArchive::new(fs::File::open(&backup).unwrap()).unwrap();
            for name in ["preferences.json", "workspace.json"] {
                let mut actual = Vec::new();
                archive
                    .by_name(name)
                    .unwrap()
                    .read_to_end(&mut actual)
                    .unwrap();
                assert_eq!(actual, fs::read(store.root.join(name)).unwrap());
            }
        }
        fs::remove_file(store.asset_path(&note.note_id, &asset).unwrap()).unwrap();
        HASH_CALLS.set(0);
        let restored = receiver.restore_backup(&backup).unwrap();
        assert_eq!(HASH_CALLS.get(), 5);
        assert_eq!(restored.note_ids.len(), 2);
        let (notes, errors) = receiver.list();
        assert!(errors.is_empty());
        assert_eq!(notes.iter().filter(|n| n.deleted_at.is_some()).count(), 1);
        let copy = notes.iter().find(|n| n.deleted_at.is_none()).unwrap();
        assert_ne!(copy.note_id, note.note_id);
        assert_eq!(copy.snapshot.doc.plain(), note.snapshot.doc.plain());
        assert_eq!(
            fs::read(receiver.asset_path(&copy.note_id, &asset).unwrap()).unwrap(),
            include_bytes!("../../tests/fixtures/notes/image.png")
        );
        let raw: serde_json::Value = serde_json::from_slice(
            &fs::read(receiver.note_dir(&copy.note_id).unwrap().join("note.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["future"]["safe"], true);
        assert_eq!(receiver.preferences().unwrap().font_size, 15);
        assert_eq!(fs::read(&note_path).unwrap(), before);
        let first_copy = receiver.note_dir(&copy.note_id).unwrap().join("note.json");
        let first_bytes = fs::read(&first_copy).unwrap();
        assert_eq!(receiver.restore_backup(&backup).unwrap().note_ids.len(), 2);
        assert_eq!(receiver.list().0.len(), 4);
        assert_eq!(fs::read(first_copy).unwrap(), first_bytes);
    }
    #[test]
    fn corrupt_attachment_or_missing_attachment_never_publishes_a_backup_or_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut note = Envelope::blank();
        let asset = store
            .import_bytes(
                &note.note_id,
                include_bytes!("../../tests/fixtures/notes/image.png"),
            )
            .unwrap();
        let mut editor = Editor::new(&note).unwrap();
        editor.insert_image(asset.clone(), "image".into()).unwrap();
        note.snapshot = editor.state;
        store.save(&note).unwrap();
        fs::write(store.asset_path(&note.note_id, &asset).unwrap(), b"damaged").unwrap();
        HASH_CALLS.set(0);
        assert!(store.backup_to(tmp.path()).is_err());
        assert_eq!(HASH_CALLS.get(), 2);
        fs::remove_file(store.asset_path(&note.note_id, &asset).unwrap()).unwrap();
        assert!(store.backup_to(tmp.path()).is_err());
        assert_eq!(store.list().0.len(), 1);
    }
}
