use super::*;
use crate::download::runtime;
use std::os::windows::fs::OpenOptionsExt;

fn cache(root: &Path) -> (PathBuf, runtime::Manifest) {
    let mut manifest = runtime::manifest().unwrap();
    manifest.components.retain(|c| c.name == "yt-dlp");
    let component = &mut manifest.components[0];
    component.version = "2026.11.23".into();
    component.url = "https://github.com/yt-dlp/yt-dlp/releases/download/2026.11.23/yt-dlp_win.zip".into();
    component.sha256 = super::super::hash(b"archive").to_ascii_uppercase();
    component.bytes = 7;
    component.files[0].version_contains = component.version.clone();
    component.files[1].name = "_internal/historical/old_module.pyd".into();
    component.files[1].archive_path = Some(component.files[1].name.clone());
    component.files[1..].sort_by(|a, b| a.name.cmp(&b.name));
    for file in &mut component.files {
        file.sha256 = super::super::hash(b"tool").to_ascii_uppercase();
    }
    runtime::onedir::validate_inventory(component).unwrap();
    let marker = serde_json::to_vec(&manifest).unwrap();
    let id = runtime::hash(marker.as_slice()).unwrap();
    let directory = root.join(format!("runtime-{id}"));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("complete.json"), &marker).unwrap();
    for file in &manifest.components[0].files {
        let path = directory.join(&file.name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"tool").unwrap();
    }
    runtime::record_test_cache(&directory, &manifest, &id);
    (directory, manifest)
}

#[test]
fn uninstall_prunes_declared_historical_parents_but_preserves_unknown_files() {
    for unknown in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (directory, _) = cache(root.path());
        if unknown { fs::write(directory.join("_internal/personal.txt"), b"keep").unwrap(); }
        let mut report = Report::default();
        purge_runtime(&directory, &mut report).unwrap();
        assert!(report.remaining.is_empty(), "{:?}", report.remaining);
        assert_eq!(directory.exists(), unknown);
        if unknown {
            assert_eq!(fs::read(directory.join("_internal/personal.txt")).unwrap(), b"keep");
            assert!(!directory.join("_internal/historical").exists());
        }
    }
}

#[test]
fn uninstall_held_dependency_preserves_retry_marker_and_then_cleans() {
    let root = tempfile::tempdir().unwrap();
    let (directory, _) = cache(root.path());
    let file = OpenOptions::new().read(true).share_mode(1)
        .open(directory.join("_internal/python314.dll")).unwrap();
    let mut first = Report::default();
    purge_runtime(&directory, &mut first).unwrap();
    assert!(!first.remaining.is_empty());
    assert!(directory.join("complete.json").is_file());
    drop(file);
    let mut retry = Report::default();
    purge_runtime(&directory, &mut retry).unwrap();
    assert!(retry.remaining.is_empty(), "{:?}", retry.remaining);
    assert!(!directory.exists());
}

#[test]
fn reclaim_checks_full_historical_tree_and_will_not_remove_live_or_unknown_members() {
    let root = tempfile::tempdir().unwrap();
    let (directory, _) = cache(root.path());
    reclaim::test_directory_retirement(&directory);
    assert!(!directory.exists());
}
