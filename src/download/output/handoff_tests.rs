use super::*;

fn fixture() -> (tempfile::TempDir, tempfile::TempDir, VerifiedMedia) {
    let workspace = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let source = workspace.path().join("source.mp4");
    fs::write(&source, b"verified output").unwrap();
    #[cfg(target_os = "macos")]
    {
        fs::set_permissions(workspace.path(), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let media = verify_workspace_data(&source, workspace.path()).unwrap();
    (workspace, destination, media)
}

#[test]
fn same_volume_handoff_preserves_file_identity_digest_and_collision() {
    let (_workspace, destination, mut media) = fixture();
    let occupied = destination.path().join("clip.mp4");
    fs::write(&occupied, b"previous").unwrap();
    let source = media.path.clone();
    #[cfg(windows)]
    let original = file_id(media.identity_guard.as_ref().unwrap()).unwrap();
    #[cfg(target_os = "macos")]
    let original = fs::metadata(&source).unwrap();
    let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 1).unwrap();
    assert!(stage.handoff.is_some());
    assert!(stage.owned_path().is_none());
    stage.fill(&media).unwrap();
    assert!(source.exists());
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 1);
    #[cfg(windows)]
    {
        assert!(fs::write(&source, b"tampered output").is_err());
        assert!(fs::remove_file(&source).is_err());
    }
    media.path = stage.publish(destination.path(), "clip").unwrap();
    media.identity_guard = None;
    stage.cleanup().unwrap();
    assert_eq!(media.path, destination.path().join("clip (1).mp4"));
    assert!(!source.exists());
    assert_eq!(fs::read(occupied).unwrap(), b"previous");
    let delivered = fs::File::open(&media.path).unwrap();
    #[cfg(windows)]
    assert!(original == file_id(&delivered).unwrap());
    #[cfg(target_os = "macos")]
    assert!(same_file(&original, &delivered.metadata().unwrap()));
    assert_eq!(hash(delivered).unwrap(), media.sha256);
    assert_eq!(media.sha256, hash(&b"verified output"[..]).unwrap());
}

#[test]
fn cancellation_and_failed_publication_leave_the_source_to_its_workspace() {
    for try_publish in [false, true] {
        let (workspace, destination, mut media) = fixture();
        let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 2).unwrap();
        stage.fill(&media).unwrap();
        if try_publish {
            assert!(stage.publish(workspace.path(), "wrong").is_err());
        }
        stage.cleanup().unwrap();
        stage.cleanup().unwrap();
        assert!(stage.publish(destination.path(), "late").is_err());
        assert_eq!(fs::read(&media.path).unwrap(), b"verified output");
        assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
    }
}

#[test]
fn changed_receipt_cannot_authorize_a_move() {
    let (_workspace, destination, mut media) = fixture();
    let original = media.path.clone();
    media.path = original.with_file_name("substitution.mp4");
    fs::write(&media.path, b"verified output").unwrap();
    assert!(DestinationStage::create_owned(&mut media, destination.path(), 3).is_err());
    media.path = original;
    media.sha256 = hash(&b"tampered output"[..]).unwrap();
    assert!(DestinationStage::create_owned(&mut media, destination.path(), 3).is_err());
    assert!(media.path.exists());
}

#[test]
fn shared_lease_copies_and_untrusted_receipts_require_a_matching_digest() {
    let (_workspace, destination, mut media) = fixture();
    let other = media.clone();
    let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 4).unwrap();
    assert!(stage.handoff.is_none());
    stage.fill(&media).unwrap();
    let path = stage.publish(destination.path(), "copy").unwrap();
    assert_eq!(fs::read(&other.path).unwrap(), fs::read(&path).unwrap());
    let mut restored: VerifiedMedia =
        serde_json::from_slice(&serde_json::to_vec(&other).unwrap()).unwrap();
    assert!(restored.identity_guard.is_none());
    let mut stage = DestinationStage::create_owned(&mut restored, destination.path(), 5).unwrap();
    stage.fill(&restored).unwrap();
    restored.sha256 = hash(&b"tampered output"[..]).unwrap();
    assert!(stage.fill(&restored).is_err());
    assert!(stage.publish(destination.path(), "bad").is_err());
    stage.cleanup().unwrap();
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn same_size_edit_or_same_content_replacement_after_fill_blocks_handoff() {
    for replace in [false, true] {
        let (workspace, destination, mut media) = fixture();
        let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 6).unwrap();
        stage.fill(&media).unwrap();
        if replace {
            fs::rename(&media.path, workspace.path().join("original")).unwrap();
            fs::write(&media.path, b"verified output").unwrap();
        } else {
            fs::write(&media.path, b"tampered output").unwrap();
        }
        assert!(stage.publish(destination.path(), "clip").is_err());
        stage.cleanup().unwrap();
        assert!(media.path.exists());
        assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
    }
}

#[cfg(windows)]
#[test]
fn additional_reader_or_probe_link_forces_a_separate_synced_copy() {
    for with_link in [false, true] {
        let (workspace, destination, mut media) = fixture();
        let alias = workspace.path().join("probe");
        let _reader = if with_link {
            drop(media.identity_guard.take());
            fs::hard_link(&media.path, &alias).unwrap();
            media = verify_workspace_data(&media.path, workspace.path()).unwrap();
            None
        } else {
            Some(
                OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ)
                    .open(&media.path)
                    .unwrap(),
            )
        };
        let original = file_id(media.identity_guard.as_ref().unwrap()).unwrap();
        let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 7).unwrap();
        assert!(stage.handoff.is_none());
        stage.fill(&media).unwrap();
        let delivered = stage.publish(destination.path(), "copy").unwrap();
        let copy = fs::File::open(&delivered).unwrap();
        assert!(original != file_id(&copy).unwrap());
        assert_eq!(hash(copy).unwrap(), media.sha256);
        assert!(media.path.exists());
        assert_eq!(alias.exists(), with_link);
    }
}

#[cfg(windows)]
#[test]
#[ignore = "requires a separate test volume in AMEOW_CROSS_VOLUME"]
fn across_volumes_copies_verified_bytes_without_moving_the_source() {
    let (_workspace, _, mut media) = fixture();
    let destination = tempfile::tempdir_in(std::env::var_os("AMEOW_CROSS_VOLUME").unwrap()).unwrap();
    let dir = directory_guard(destination.path()).unwrap();
    assert_ne!(file_id(&dir).unwrap().0, file_id(media.identity_guard.as_ref().unwrap()).unwrap().0);
    let mut stage = DestinationStage::create_owned(&mut media, destination.path(), 8).unwrap();
    assert!(stage.handoff.is_none());
    stage.fill(&media).unwrap();
    let delivered = stage.publish(destination.path(), "copied").unwrap();
    assert_eq!(hash(fs::File::open(delivered).unwrap()).unwrap(), media.sha256);
    assert!(media.path.exists());
}
