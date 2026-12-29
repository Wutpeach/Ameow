//! Isolated receipt contracts. These tests never launch a browser or reload it.
use ameow_next::browser_sessions::{extension, native::EXTENSION_ID};
use std::{fs, path::Path};

fn identity(hash: char) -> extension::Identity {
    extension::Identity {
        version: "0.6.0".into(),
        extension_id: EXTENSION_ID.into(),
        source_sha256: hash.to_string().repeat(64),
        capabilities: vec!["session_sync_v1".into(), "self_reload_v1".into()],
    }
}

fn install(directory: &Path, identity: &extension::Identity) {
    fs::create_dir_all(directory).unwrap();
    fs::write(
        directory.join("build.json"),
        serde_json::to_vec(identity).unwrap(),
    )
    .unwrap();
    fs::write(directory.join("manifest.json"), format!(
        r#"{{"version":"{}","manifest_version":3,"background":{{"service_worker":"background.js"}}}}"#, identity.version
    )).unwrap();
    fs::write(
        directory.join("background.js"),
        b"// isolated synthetic worker",
    )
    .unwrap();
}

fn report(root: &Path, directory: &Path, source: char, loaded: extension::Identity) {
    extension::report_loaded(root, directory, &source.to_string().repeat(32), loaded).unwrap();
}

#[test]
fn same_version_disk_replacement_waits_for_a_browser_receipt() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    let old = identity('a');
    install(&files, &old);
    report(root.path(), &files, '1', old.clone());
    install(&files, &identity('b'));
    let disk_only = extension::snapshot(root.path(), &files).unwrap();
    assert_eq!(disk_only.loaded, Some(old.clone()));
    assert_eq!(disk_only.available, Some(identity('b')));
    assert!(!disk_only.pending && !disk_only.needs_reload && !disk_only.unread);
    report(root.path(), &files, '1', old);
    let confirmed = extension::snapshot(root.path(), &files).unwrap();
    assert!(confirmed.pending && confirmed.needs_reload && confirmed.unread);
}

#[test]
fn viewing_and_repeated_old_receipts_do_not_settle_pending() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    report(root.path(), &files, '1', identity('a'));
    extension::mark_seen(root.path(), &files).unwrap();
    for _ in 0..3 {
        report(root.path(), &files, '1', identity('a'));
        let state = extension::snapshot(root.path(), &files).unwrap();
        assert!(state.pending && state.needs_reload && !state.unread);
    }
    report(root.path(), &files, '1', identity('b'));
    let settled = extension::snapshot(root.path(), &files).unwrap();
    assert_eq!(settled.loaded, settled.available);
    assert!(!settled.pending && !settled.needs_reload && !settled.unread);
}

#[test]
fn same_viewed_version_different_build_stays_pending_without_new_unread() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    report(root.path(), &files, '1', identity('a'));
    extension::mark_seen(root.path(), &files).unwrap();
    report(root.path(), &files, '1', identity('b'));
    install(&files, &identity('c'));
    report(root.path(), &files, '1', identity('b'));
    let same_version = extension::snapshot(root.path(), &files).unwrap();
    assert!(same_version.pending && !same_version.unread);
    let mut next = identity('d');
    next.version = "0.6.1".into();
    install(&files, &next);
    report(root.path(), &files, '1', identity('c'));
    assert!(extension::snapshot(root.path(), &files).unwrap().unread);
}

#[test]
fn latest_matching_source_does_not_hide_another_sources_mismatch() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    report(root.path(), &files, '1', identity('a'));
    report(root.path(), &files, '2', identity('b'));
    let mixed = extension::snapshot(root.path(), &files).unwrap();
    assert_eq!(mixed.loaded, mixed.available);
    assert!(mixed.pending && mixed.needs_reload);
    report(root.path(), &files, '2', identity('b'));
    assert!(extension::snapshot(root.path(), &files).unwrap().pending);
    report(root.path(), &files, '1', identity('b'));
    assert!(!extension::snapshot(root.path(), &files).unwrap().pending);
}

#[test]
fn available_but_never_loaded_does_not_create_a_reload_alert() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    extension::mark_seen(root.path(), &files).unwrap();
    let state = extension::snapshot(root.path(), &files).unwrap();
    assert!(state.available.is_some() && state.loaded.is_none());
    assert!(!state.pending && !state.needs_reload && !state.unread);
    // Viewing may create the storage lock and an empty state, never a loaded receipt.
    install(&files, &identity('c'));
    let replaced = extension::snapshot(root.path(), &files).unwrap();
    assert!(replaced.loaded.is_none());
    assert!(!replaced.pending && !replaced.needs_reload && !replaced.unread);
}

#[test]
fn capability_mismatch_requires_a_new_capable_receipt() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    let mut incomplete = identity('b');
    incomplete
        .capabilities
        .retain(|value| value != "self_reload_v1");
    report(root.path(), &files, '1', incomplete);
    assert!(extension::snapshot(root.path(), &files).unwrap().pending);
    let mut complete = identity('b');
    complete.source_sha256 = complete.source_sha256.to_ascii_uppercase();
    complete.capabilities.push("additional_v1".into());
    report(root.path(), &files, '1', complete);
    assert!(!extension::snapshot(root.path(), &files).unwrap().pending);
}

#[test]
fn invalid_receipt_preserves_the_previous_valid_observation() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("mirror");
    install(&files, &identity('b'));
    report(root.path(), &files, '1', identity('a'));
    let before = fs::read(root.path().join("extension-update/state.json")).unwrap();
    let mut wrong = identity('b');
    wrong.extension_id = "wrong-extension".into();
    assert!(extension::report_loaded(root.path(), &files, &"1".repeat(32), wrong).is_err());
    assert_eq!(
        before,
        fs::read(root.path().join("extension-update/state.json")).unwrap()
    );
    let state = extension::snapshot(root.path(), &files).unwrap();
    assert!(state.pending);
    assert_eq!(state.loaded, Some(identity('a')));
}

#[test]
fn receipts_without_an_available_mirror_remain_historical_evidence() {
    let root = tempfile::tempdir().unwrap();
    let files = root.path().join("missing-mirror");
    report(root.path(), &files, '1', identity('a'));
    let state = extension::snapshot(root.path(), &files).unwrap();
    assert!(state.available.is_none());
    assert_eq!(state.loaded, Some(identity('a')));
    assert!(!state.pending && !state.needs_reload);
    install(&files, &identity('b'));
    assert!(!extension::snapshot(root.path(), &files).unwrap().pending);
    report(root.path(), &files, '1', identity('a'));
    assert!(extension::snapshot(root.path(), &files).unwrap().pending);
}
