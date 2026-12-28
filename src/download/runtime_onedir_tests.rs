use super::*;
use crate::download::preparation::{ErrorCategory as E, PreparationStage as S};
use zip::{write::SimpleFileOptions, ZipWriter};

fn fixture(root: &Path) -> (Manifest, TrustedRuntimeRequirements, PathBuf) {
    let path = root.join("fixture.zip");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    for (name, contents) in [
        ("yt-dlp.exe", "synthetic launcher"), ("_internal/python314.dll", "python"),
        ("_internal/modules/module.pyd", "module"), ("_internal/THIRD_PARTY_LICENSES.txt", "notices"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(contents.as_bytes()).unwrap();
    }
    drop(zip.finish().unwrap());
    let component = Component {
        name: "yt-dlp".into(), version: "2099.01.02".into(),
        url: "https://github.com/yt-dlp/yt-dlp/releases/download/2099.01.02/yt-dlp_win.zip".into(),
        bytes: fs::metadata(&path).unwrap().len(), sha256: hash(File::open(&path).unwrap()).unwrap(),
        license: String::new(), source: String::new(),
        files: onedir::members(&path, "2099.01.02", &Control::default()).unwrap(),
    };
    (Manifest { schema: 1, platform: "windows-x86_64".into(), components: vec![component] },
        TrustedRuntimeRequirements::compiled(&[(onedir::ENTRY, &["--version"])], &[]), path)
}

fn prepared(root: &Path, catalog: &Manifest, archive: &Path) -> PathBuf {
    let marker = serde_json::to_vec(catalog).unwrap();
    let directory = root.join(format!("runtime-{}", hash(&marker[..]).unwrap()));
    fs::create_dir(&directory).unwrap();
    onedir::extract(archive, &directory, &catalog.components[0], &Control::default()).unwrap();
    fs::write(directory.join("complete.json"), marker).unwrap();
    directory
}

fn manager(root: &Path, catalog: Manifest) -> RuntimeManager {
    RuntimeManager::candidates(root.into(), catalog, Vec::new(), false)
}

fn cached(manager: &RuntimeManager, requirements: &TrustedRuntimeRequirements) -> Option<Arc<RuntimeLease>> {
    manager.prepare_cached_observed(requirements, &Control::default(), Arc::new(|_| panic!("cache must not probe")), |_| {}).unwrap()
}

#[test]
fn archive_inventory_rejects_aliases_links_malformed_and_wrong_members() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, _, path) = fixture(root.path());
    let component = &catalog.components[0];
    assert_eq!(component.files.len(), 4);
    assert_ne!(component.sha256, component.files[0].sha256);
    assert!(component.files[1..].iter().all(|f| f.probe.is_empty() && f.version_contains.is_empty()));
    for name in ["_internal/../bad", "_internal//bad", "_internal/aux.txt", "_internal/f.", "_internal/link:stream",
        "_internal/Bad.dll", "C:/bad", "/absolute", "evil.dll", "_internal/dir\\escape", "_internal/CON", "_internal/Z~1"] {
        let bad = root.path().join("bad.zip");
        let mut zip = ZipWriter::new(File::create(&bad).unwrap());
        for member in [onedir::ENTRY, "_internal/python314.dll", "_internal/THIRD_PARTY_LICENSES.txt", "_internal/bad.dll", name] {
            zip.start_file(member, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        drop(zip.finish().unwrap());
        assert!(onedir::members(&bad, "2099.01.02", &Control::default()).is_err(), "{name}");
    }
    for attrs in [0x400u32, 0o120777u32 << 16] {
        let mut bytes = fs::read(&path).unwrap();
        let index = bytes.windows(4).position(|v| v == b"PK\x01\x02").unwrap();
        bytes[index + 5] = 3;
        bytes[index + 38..index + 42].copy_from_slice(&attrs.to_le_bytes());
        let bad = root.path().join("link.zip");
        fs::write(&bad, bytes).unwrap();
        assert!(onedir::members(&bad, "2099.01.02", &Control::default()).is_err());
    }
    let mut incomplete = component.clone();
    incomplete.files.pop();
    let stage = tempfile::tempdir_in(root.path()).unwrap();
    assert!(onedir::extract(&path, stage.path(), &incomplete, &Control::default()).is_err());
    assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
}

#[test]
fn wrong_member_digest_fails_before_probe_and_incomplete_tree_never_reopens() {
    let root = tempfile::tempdir().unwrap();
    let (mut catalog, requirements, archive) = fixture(root.path());
    catalog.components[0].files[1].sha256 = "A".repeat(64);
    let candidate = RuntimeManager::candidate(root.path().into(), catalog.clone(), archive,
        "yt-dlp", onedir::ENTRY, false);
    let failure = candidate.prepare_observed(&requirements, &Control::default(),
        Arc::new(|_| panic!("unverified files must not execute")), |event| {
            assert_ne!(event.stage, S::Probe);
        }).err().unwrap();
    assert_eq!(failure.category, E::Hash);
    let staged = fs::read_dir(root.path()).unwrap().flatten().map(|entry| entry.path())
        .find(|path| path.join(onedir::ENTRY).is_file()).unwrap();
    assert!(!staged.join("complete.json").exists());
    assert!(cached(&manager(root.path(), catalog), &requirements).is_none());
}

#[test]
fn lease_holds_every_member_and_parent_without_per_call_hash_sweep() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, requirements, path) = fixture(root.path());
    let dir = prepared(root.path(), &catalog, &path);
    let manager = manager(root.path(), catalog.clone());
    let lease = cached(&manager, &requirements).unwrap();
    assert_eq!(lease.files.len(), 1);
    assert!(lease.file("_internal/python314.dll").is_err());
    let hashes = FILE_HASHES.with(|n| n.get());
    for _ in 0..8 {
        assert!(Arc::ptr_eq(&lease, &cached(&manager, &requirements).unwrap()));
        assert_eq!(lease.file(onedir::ENTRY).unwrap(), dir.join(onedir::ENTRY));
    }
    assert_eq!(FILE_HASHES.with(|n| n.get()), hashes);
    for file in &catalog.components[0].files { assert!(fs::write(dir.join(&file.name), b"changed").is_err()); }
    assert!(fs::rename(dir.join("_internal/modules"), dir.join("moved")).is_err());
    assert!(fs::rename(&dir, root.path().join("moved")).is_err());
    fs::write(dir.join("_internal/untrusted.dll"), b"unknown").unwrap();
    assert!(lease.validate_identity().is_err());
    assert!(cached(&manager, &requirements).is_none());
    assert_eq!(fs::read(dir.join("_internal/untrusted.dll")).unwrap(), b"unknown");
}

#[test]
fn missing_extra_and_wrong_directory_fail_even_with_receipt() {
    for case in ["missing", "extra", "wrong-dir", "root-loader", "hardlink"] {
        let root = tempfile::tempdir().unwrap();
        let (catalog, requirements, path) = fixture(root.path());
        let dir = prepared(root.path(), &catalog, &path);
        let manager = manager(root.path(), catalog.clone());
        let lease = cached(&manager, &requirements).unwrap();
        let receipt = dir.join(format!("installed-{}.json", lease.digest));
        let bytes = fs::read(&receipt).unwrap();
        let names = catalog.components[0].files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>();
        assert!(matches_receipt(&bytes, &lease.digest, &names));
        let mut record: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let stamps = record["files"].as_array_mut().unwrap();
        assert_eq!(stamps.iter().filter(|s| s["directory"] == true).count(), 2);
        stamps.retain(|s| s["directory"] != true);
        assert!(!matches_receipt(&serde_json::to_vec(&record).unwrap(), &lease.digest, &names));
        drop(lease);
        let module = dir.join("_internal/modules/module.pyd");
        match case {
            "missing" => fs::remove_file(&module).unwrap(),
            "extra" => fs::write(dir.join("_internal/modules/other.pyd"), b"unknown").unwrap(),
            "root-loader" => fs::write(dir.join("version.dll"), b"unknown").unwrap(),
            "hardlink" => fs::hard_link(&module, root.path().join("alias")).unwrap(),
            _ => fs::rename(dir.join("_internal/modules"), dir.join("_internal/other")).unwrap(),
        }
        assert!(cached(&manager, &requirements).is_none(), "{case}");
        assert!(receipt.is_file());
    }
}

#[test]
fn legacy_same_version_is_separate_and_survives_failed_or_cancelled_migration() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, requirements, archive) = fixture(root.path());
    let mut old = catalog.clone();
    let component = &mut old.components[0];
    let exe = b"legacy verified executable";
    let expected = hash(&exe[..]).unwrap();
    component.sha256 = expected.clone();
    component.bytes = exe.len() as u64;
    component.url = component.url.replace(onedir::ASSET, onedir::ENTRY);
    component.files.truncate(1);
    component.files[0].sha256 = expected.clone();
    component.files[0].archive_path = None;
    let marker = serde_json::to_vec(&old).unwrap();
    let dir = root.path().join(format!("runtime-{}", hash(&marker[..]).unwrap()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(onedir::ENTRY), exe).unwrap();
    fs::write(dir.join("complete.json"), &marker).unwrap();
    let fallback = || onedir::legacy_cached(root.path(), &catalog, "2099.01.02", &expected, &requirements,
        &Control::default(), Arc::new(|_| panic!("legacy cache must not probe"))).unwrap();
    let live = fallback();
    assert!(cached(&manager(root.path(), catalog.clone()), &requirements).is_none());
    for other in ["2098.01.01", "2100.01.01"] {
        assert!(onedir::legacy_cached(root.path(), &catalog, other, &expected, &requirements,
            &Control::default(), Arc::new(|_| {})).is_none());
    }
    let failed = RuntimeManager::candidate(root.path().into(), catalog.clone(), root.path().join("offline.zip"), "yt-dlp", onedir::ENTRY, false);
    assert!(failed.prepare_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {}).is_err());
    let interrupted = RuntimeManager::candidate(root.path().into(), catalog.clone(), archive.clone(), "yt-dlp", onedir::ENTRY, false);
    let control = Control::default();
    let failure = interrupted.prepare_observed(&requirements, &control, Arc::new(|_| panic!("cancel before probe")),
        |event| if event.stage == S::Extract { control.cancel(); }).err().unwrap();
    assert_eq!(failure.category, E::Cancelled);
    assert_eq!(fs::read(live.file(onedir::ENTRY).unwrap()).unwrap(), exe);
    assert_eq!(fallback().directory, dir);
    assert_eq!(fs::read(dir.join("complete.json")).unwrap(), marker);
    let newer = prepared(root.path(), &catalog, &archive);
    let migrated = cached(&manager(root.path(), catalog), &requirements).unwrap();
    assert_eq!(migrated.directory, newer);
    assert_ne!(live.digest, migrated.digest);
    assert_eq!(live.versions, migrated.versions);
    assert_eq!(fs::read(live.file(onedir::ENTRY).unwrap()).unwrap(), exe);
}

#[test]
#[ignore = "requires AMEOW_ONEDIR_TEST_ZIP pointing at the official Windows ZIP matching the embedded manifest"]
fn official_zip_prepares_once_and_reopens_offline_with_complete_lease() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let archive = PathBuf::from(std::env::var_os("AMEOW_ONEDIR_TEST_ZIP").expect("official archive path"));
    let requirements = TrustedRuntimeRequirements::compiled(&[(onedir::ENTRY, &["--version"])], &[]);
    let (catalog, _) = requirements.selected_manifest().unwrap();
    let component = &catalog.components[0];
    assert!(onedir::bundled(component));
    let _archive = checked_artifact(&archive, component).unwrap();
    assert_eq!(onedir::members(&archive, &component.version, &Control::default()).unwrap(), component.files);
    let root = tempfile::tempdir().unwrap();
    let manager = RuntimeManager::new(root.path().into());
    *manager.test_acquirer.lock().unwrap() = Some(Arc::new(move |target, _| {
        fs::copy(&archive, target).unwrap(); Ok(())
    }));
    let probes = Arc::new(AtomicUsize::new(0));
    let observed = probes.clone();
    let lease = manager.prepare_observed(&requirements, &Control::default(), Arc::new(move |event| {
        if let ProcessObservation::Settled(facts) = event {
            assert!(facts.resources_releasable()); observed.fetch_add(1, Ordering::SeqCst);
        }
    }), |_| {}).unwrap();
    assert_eq!(probes.load(Ordering::SeqCst), 1);
    assert_eq!(lease.files.len(), 1);
    assert_eq!(lease.versions, vec![("yt-dlp".to_owned(), component.version.clone())]);
    let hashes = FILE_HASHES.with(|n| n.get());
    for _ in 0..16 {
        assert!(Arc::ptr_eq(&lease, &cached(&manager, &requirements).unwrap()));
        assert_eq!(lease.file(onedir::ENTRY).unwrap(), lease.directory.join(onedir::ENTRY));
    }
    assert_eq!(FILE_HASHES.with(|n| n.get()), hashes);
    let reopened = cached(&RuntimeManager::new(root.path().into()), &requirements).unwrap();
    assert_eq!(lease.directory, reopened.directory);
    let names = component.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>();
    assert!(matches_receipt(&fs::read(lease.directory.join(format!("installed-{}.json", lease.digest))).unwrap(), &lease.digest, &names));
    println!("{}", serde_json::json!({"archive": component.sha256, "launcher": component.files[0].sha256,
        "members": component.files.len(), "version": component.version, "settled_probes": probes.load(Ordering::SeqCst),
        "offline_reopen": true, "same_lease_hashes_added": 0}));
}

#[test]
#[ignore = "requires AMEOW_ONEDIR_TEST_ZIP and AMEOW_ONEDIR_LEGACY_EXE for the same embedded recommendation"]
fn official_same_version_failure_falls_back_then_migrates_without_replacing_live_exe() {
    let archive = PathBuf::from(std::env::var_os("AMEOW_ONEDIR_TEST_ZIP").expect("official ZIP"));
    let legacy = PathBuf::from(std::env::var_os("AMEOW_ONEDIR_LEGACY_EXE").expect("official standalone"));
    let root = tempfile::tempdir().unwrap();
    let requirements = TrustedRuntimeRequirements::compiled(&[(onedir::ENTRY, &["--version"])], &[]);
    let (mut catalog, _) = requirements.selected_manifest().unwrap();
    let yt = &mut catalog.components[0];
    let expected = onedir::previous_pin(&yt.version).expect("known pre-migration executable");
    let _guard = check_file(&legacy, expected).unwrap();
    yt.url = yt.url.replace(onedir::ASSET, onedir::ENTRY);
    yt.bytes = fs::metadata(&legacy).unwrap().len();
    yt.sha256 = expected.into();
    yt.files.truncate(1);
    yt.files[0].sha256 = expected.into();
    yt.files[0].archive_path = None;
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let old = root.path().join(format!("runtime-{}", hash(&bytes[..]).unwrap()));
    fs::create_dir(&old).unwrap();
    fs::copy(&legacy, old.join(onedir::ENTRY)).unwrap();
    fs::write(old.join("complete.json"), &bytes).unwrap();
    let offline = RuntimeManager::new(root.path().into());
    *offline.test_acquirer.lock().unwrap() = Some(Arc::new(|_, _| Err(E::Connect.into())));
    let live = offline.prepare_observed(&requirements, &Control::default(), Arc::new(|_| panic!("no re-probe")), |_| {}).unwrap();
    assert_eq!(live.directory, old);
    let fresh = RuntimeManager::new(root.path().into());
    *fresh.test_acquirer.lock().unwrap() = Some(Arc::new(move |target, _| { fs::copy(&archive, target).unwrap(); Ok(()) }));
    let migrated = fresh.prepare_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap();
    assert_ne!(migrated.directory, old);
    assert_eq!(migrated.versions, live.versions);
    assert_ne!(migrated.digest, live.digest);
    assert_eq!(fs::read(old.join("complete.json")).unwrap(), bytes);
    assert!(check_file(&live.file(onedir::ENTRY).unwrap(), expected).is_ok());
    assert!(migrated.directory.join("_internal/THIRD_PARTY_LICENSES.txt").is_file());
}

#[test]
fn forged_receipt_cannot_authorize_mutated_dependency_or_unlisted_paths() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, requirements, path) = fixture(root.path());
    let dir = prepared(root.path(), &catalog, &path);
    let manager = manager(root.path(), catalog.clone());
    let lease = cached(&manager, &requirements).unwrap();
    let receipt = dir.join(format!("installed-{}.json", lease.digest));
    let names = catalog.components[0].files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>();
    let mut forged: serde_json::Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    let stamps = forged["files"].as_array_mut().unwrap();
    stamps[0]["path"] = "../outside.dll".into();
    assert!(!matches_receipt(&serde_json::to_vec(&forged).unwrap(), &lease.digest, &names));
    let digest = lease.digest.clone();
    drop(lease);
    fs::write(dir.join("_internal/python314.dll"), b"forged").unwrap();
    // Even a receipt with fresh matching metadata cannot replace authenticated member hashes.
    record_test_cache(&dir, &catalog, &digest);
    assert!(cached(&manager, &requirements).is_none());
    assert_eq!(fs::read(dir.join("_internal/python314.dll")).unwrap(), b"forged");
}

#[test]
fn historical_inventory_allows_versioned_dependencies_and_only_declared_parents() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, _, _) = fixture(root.path());
    let component = &catalog.components[0];
    let expected = std::collections::BTreeSet::from(["_internal".to_owned(), "_internal/modules".to_owned()]);
    assert_eq!(onedir::validate_inventory(component).unwrap(), expected);
    let mut historical = component.clone();
    historical.version = "2026.11.23".into();
    historical.url = historical.url.replace("2099.01.02", &historical.version);
    historical.files[0].version_contains = historical.version.clone();
    let python = historical.files.iter_mut().find(|file| file.name.ends_with("python314.dll")).unwrap();
    python.name = "_internal/python313.dll".into();
    python.archive_path = Some(python.name.clone());
    assert_eq!(onedir::validate_inventory(&historical).unwrap(), expected);
    let embedded = manifest().unwrap();
    let current = embedded.components.iter().find(|c| c.name == "yt-dlp").unwrap();
    let dirs = onedir::validate_inventory(current).unwrap();
    assert!(dirs.contains("_internal"));
    assert!(dirs.iter().all(|dir| current.files.iter().any(|f| f.name.starts_with(&format!("{dir}/")))));
    assert!(!dirs.contains(""));
    for change in ["component", "url", "version", "bytes", "package-hash", "launcher-hash", "member-hash",
        "entry-version", "order", "probe", "member-alias", "traversal", "case-duplicate", "no-python", "no-notice"] {
        let mut bad = component.clone();
        match change {
            "component" => bad.name = "other".into(),
            "url" => bad.url = bad.url.replace("github.com", "github.com.example"),
            "version" => bad.version = "2099.1.2".into(),
            "bytes" => bad.bytes = 0,
            "package-hash" => bad.sha256 = "a".repeat(63),
            "launcher-hash" => bad.files[0].sha256 = bad.sha256.clone(),
            "member-hash" => bad.files[1].sha256 = "Q".repeat(64),
            "entry-version" => bad.files[0].version_contains = "2020.01.01".into(),
            "order" => bad.files.swap(1, 2),
            "probe" => bad.files[1].probe = "--version".into(),
            "member-alias" => bad.files[1].archive_path = Some("_internal/wrong.pyd".into()),
            "traversal" => {
                bad.files[1].name = "_internal/../escape.dll".into();
                bad.files[1].archive_path = Some(bad.files[1].name.clone());
            }
            "case-duplicate" => {
                let mut alias = bad.files[2].clone();
                alias.name = alias.name.replace("modules", "Modules");
                alias.archive_path = Some(alias.name.clone());
                bad.files.push(alias);
                bad.files[1..].sort_by(|a,b| a.name.cmp(&b.name));
            }
            "no-python" => bad.files.retain(|f| !f.name.ends_with(".dll")),
            _ => bad.files.retain(|f| !f.name.ends_with("THIRD_PARTY_LICENSES.txt")),
        }
        assert!(onedir::validate_inventory(&bad).is_err(), "{change}");
    }
}
