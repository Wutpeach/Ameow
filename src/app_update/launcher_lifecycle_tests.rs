use super::*;
use crate::app_update::{self as update, Phase, SignedManifest, State, installer};
use crate::download::runtime;
use std::{fs, os::windows::fs::OpenOptionsExt, path::PathBuf};

fn bytes(dir: &Path) -> u64 {
    if !dir.is_dir() {
        return 0;
    }
    fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            if p.is_dir() {
                bytes(&p)
            } else {
                p.metadata().unwrap().len()
            }
        })
        .sum()
}
fn package(version: &str, seq: u64) -> (Vec<u8>, Vec<u8>) {
    let data: Vec<_> = (0u32..262144)
        .flat_map(|i| i.wrapping_mul(2654435761).to_le_bytes())
        .collect();
    let (_, zip, env) = update::tests::fixture(version, seq, &[("Ameow.exe", &data)]);
    (zip, env)
}
fn extract(path: &Path, version: &str, seq: u64) {
    let (zip, _) = package(version, seq);
    zip::ZipArchive::new(std::io::Cursor::new(zip))
        .unwrap()
        .extract(path)
        .unwrap();
    let signed: SignedManifest = read_json(&path.join("entry.json")).unwrap();
    let hash = update::hash(signed.payload.as_bytes());
    atomic_json(
        &path.join("state.json"),
        &State {
            pending: Some(Release {
                version: version.into(),
                sequence: seq,
                manifest_hash: hash.clone(),
            }),
            highest_sequence: seq,
            highest_manifest: hash,
            ..Default::default()
        },
    )
    .unwrap();
}
fn maintenance(root: &Path, action: &str, purge: bool) -> Result<(), String> {
    let mut args = vec![
        "--installer-maintenance".into(),
        action.into(),
        root.display().to_string(),
        root.parent()
            .unwrap()
            .join("report.txt")
            .display()
            .to_string(),
    ];
    if purge {
        args.push("--delete-user-data".into());
    }
    installer::dispatch(&args).unwrap()
}
fn cache(data: &Path, suffix: &str, combined: bool) -> PathBuf {
    let mut m = runtime::manifest().unwrap();
    m.components
        .retain(|c| c.name == "aria2" || (combined && c.name == "deno"));
    for c in &mut m.components {
        c.sha256 = runtime::hash(&b"archive"[..]).unwrap();
        c.bytes = 7;
        for f in &mut c.files {
            f.sha256 = runtime::hash(&b"tool"[..]).unwrap();
        }
    }
    let marker = serde_json::to_vec(&m).unwrap();
    let id = runtime::hash(marker.as_slice()).unwrap();
    let path = data.join(format!("runtime-{id}{suffix}"));
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("complete.json"), marker).unwrap();
    for c in &m.components {
        fs::write(path.join(format!("{}.artifact", c.name)), b"archive").unwrap();
        for f in &c.files {
            fs::write(path.join(&f.name), b"tool").unwrap();
        }
    }
    runtime::record_test_cache(&path, &m, &id);
    path
}
fn collect(install: &Install, running: &str) {
    let start = Instant::now();
    let before = bytes(&install.root);
    installer::reclaim::collect(install, running, |s| eprintln!("{s}")).unwrap();
    let mut slots: Vec<_> = fs::read_dir(install.root.join("versions"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    slots.sort();
    eprintln!(
        "{running} collect {} -> {} logical bytes {:?} slots={slots:?}",
        before,
        bytes(&install.root),
        start.elapsed()
    );
}
#[test]
fn single_zip_rollbacks_reclaim_and_both_uninstall_modes() {
    for purge in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        let started = Instant::now();
        extract(&root, "0.5.4", 1);
        let install = Install::fixture(root.clone()).unwrap();
        install.register_installed_version("0.5.4").unwrap();
        let (r, t) = select(&install).unwrap();
        commit_ready(&install, &r, t).unwrap();
        eprintln!("new install {:?} {} bytes", started.elapsed(), bytes(&root));
        let data = root.join("validation-instance");
        let keep = cache(&data, "", true);
        let mut subset: runtime::Manifest = read_json(&keep.join("complete.json")).unwrap();
        subset.components.retain(|c| c.name == "aria2");
        let subset_id = runtime::hash(serde_json::to_vec(&subset).unwrap().as_slice()).unwrap();
        runtime::record_test_cache(&keep, &subset, &subset_id);
        let duplicate = cache(&data, "-recovered-A1", false);
        let busy = runtime::open_identity_file(&duplicate.join("aria2c.exe")).unwrap();
        collect(&install, "0.5.4");
        assert!(duplicate.join("complete.json").exists());
        drop(busy);
        let unknown = cache(&data, "-recovered-B1", false);
        fs::write(unknown.join("movie.mp4"), b"personal").unwrap();
        let partial = data.join("runtime-stage-fixture");
        fs::create_dir(&partial).unwrap();
        fs::write(partial.join("partial"), b"do not touch").unwrap();
        fs::write(data.join("ui-settings.json"), b"{}").unwrap();
        let bootstrap = fs::read(root.join("Ameow.exe")).unwrap();
        for (seq, v) in [(2, "0.5.5"), (3, "0.5.6"), (4, "0.5.7"), (5, "0.5.8")] {
            let (zip, env) = package(v, seq);
            fs::write(source.join("package.zip"), &zip).unwrap();
            let start = Instant::now();
            install
                .prepare_observed(
                    &env,
                    &false.into(),
                    |phase, _, _, _| {
                        if phase == Phase::Verifying {
                            let archives: Vec<_> = fs::read_dir(root.join("staging"))
                                .unwrap()
                                .map(|e| e.unwrap().path().join("package.zip"))
                                .filter(|p| p.exists())
                                .collect();
                            assert_eq!(archives.len(), 1);
                            let path = &archives[0];
                            assert_eq!(path.metadata().unwrap().len(), zip.len() as u64);
                            assert!(fs::rename(path, path.with_extension("moved")).is_err());
                            assert!(OpenOptions::new().write(true).open(path).is_err());
                            eprintln!("{v} ZIP 1 x {} bytes, locked", zip.len());
                        }
                    },
                    Some(&source),
                    &std::sync::Mutex::new(()),
                )
                .unwrap();
            assert_eq!(fs::read_dir(root.join("staging")).unwrap().count(), 0);
            let (r, trial) = select(&install).unwrap();
            assert!(trial);
            if seq == 4 {
                rollback(&install, Some("fixture failed Ready")).unwrap();
            } else {
                commit_ready(&install, &r, trial).unwrap();
            }
            let (accepted, t) = select(&install).unwrap();
            assert!(!t);
            install.verify_release(&accepted).unwrap();
            eprintln!(
                "{v} accepted={} elapsed {:?}",
                accepted.version,
                start.elapsed()
            );
            if seq == 3 {
                let old = root.join("versions/0.5.4");
                let guard = OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(old.join("ameow-cli.exe"))
                    .unwrap();
                collect(&install, &accepted.version);
                assert!(old.join("Ameow.exe").exists());
                drop(guard);
            }
            collect(&install, &accepted.version);
            assert_eq!(fs::read_dir(root.join("versions")).unwrap().count(), 2);
            install
                .verify_release(&install.state().unwrap().previous.unwrap())
                .unwrap();
            assert_eq!(fs::read(root.join("Ameow.exe")).unwrap(), bootstrap);
            assert!(!duplicate.exists() && keep.exists() && unknown.join("aria2c.exe").exists());
        }
        let current = install.state().unwrap().current.unwrap();
        assert!(recover_current(&install, &current).unwrap());
        let (accepted, t) = select(&install).unwrap();
        assert!(!t);
        assert_eq!(accepted.version, "0.5.6");
        install.verify_release(&accepted).unwrap();
        collect(&install, &accepted.version);
        let start = Instant::now();
        maintenance(&root, "cleanup", purge).unwrap();
        eprintln!(
            "purge={purge} {:?} retained bytes={}",
            start.elapsed(),
            bytes(&root)
        );
        assert_eq!(keep.exists(), !purge);
        assert_eq!(data.join("ui-settings.json").exists(), !purge);
        assert!(!root.join("Ameow.exe").exists() && !root.join("versions").exists());
        assert!(partial.join("partial").exists() && unknown.join("movie.mp4").exists());
    }
}

#[test]
fn repair_signed_uninstall_remnants_then_clean() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app");
    let _registry = installer::TestRegistry(root.clone());
    extract(&root, "0.5.4", 1);
    let old = Install::fixture(root.clone()).unwrap();
    let (r, t) = select(&old).unwrap();
    commit_ready(&old, &r, t).unwrap();
    let old_state = fs::read(root.join("state.json")).unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(root.join("Ameow.exe"))
        .unwrap();
    assert!(maintenance(&root, "cleanup", true).is_err());
    assert!(!root.join("entry.json").exists() && !root.join("state.json").exists());
    let payload = temp.path().join("payload");
    extract(&payload, "0.5.5", 2);
    fs::copy(
        payload.join("entry.json"),
        temp.path().join("ameow-setup-entry.json"),
    )
    .unwrap();
    fs::copy(
        payload.join("Ameow.exe"),
        temp.path().join("ameow-setup-maintenance.exe"),
    )
    .unwrap();
    assert!(maintenance(&root, "inspect", false).is_err());
    drop(lock);
    fs::write(root.join("ameow-cli.exe"), b"unowned").unwrap();
    assert!(
        maintenance(&root, "migrate-legacy", false)
            .unwrap_err()
            .contains("REPAIR_CHANGED")
    );
    assert_eq!(fs::read(root.join("ameow-cli.exe")).unwrap(), b"unowned");
    fs::remove_file(root.join("ameow-cli.exe")).unwrap();
    fs::remove_file(root.join("Ameow.exe")).unwrap();
    maintenance(&root, "inspect", false).unwrap();
    maintenance(&root, "migrate-legacy", false).unwrap();
    fs::copy(payload.join("entry.json"), root.join("entry.json")).unwrap();
    maintenance(&root, "rollback-migration", false).unwrap();
    maintenance(&root, "migrate-legacy", false).unwrap();
    fs::write(root.join("state.json"), &old_state).unwrap();
    maintenance(&root, "migrate-legacy", false).unwrap();
    extract(&root, "0.5.5", 2);
    // Inno uses onlyifdoesntexist for state.json.
    fs::write(root.join("state.json"), &old_state).unwrap();
    let install = Install::fixture(root.clone()).unwrap();
    install.register_installed_version("0.5.5").unwrap();
    maintenance(&root, "commit-migration", false).unwrap();
    assert!(!root.join(".ameow-uninstall.json").exists());
    assert!(install.state().unwrap().current.is_none());
    let (r, t) = select(&install).unwrap();
    commit_ready(&install, &r, t).unwrap();
    install.verify_release(&r).unwrap();
    maintenance(&root, "cleanup", true).unwrap();
    assert!(!root.join("Ameow.exe").exists());
}

#[test]
fn pending_trial_interrupted_cleanup_and_modified_files_are_retained() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app");
    extract(&root, "0.5.4", 1);
    let install = Install::fixture(root.clone()).unwrap();
    let (old, t) = select(&install).unwrap();
    commit_ready(&install, &old, t).unwrap();
    for (n, v) in [(2, "0.5.5"), (3, "0.5.6")] {
        update::tests::prepare(&install, v, n);
        let (r, t) = select(&install).unwrap();
        commit_ready(&install, &r, t).unwrap();
    }
    let dir = root.join("versions/0.5.4");
    let base = bytes(&dir);
    let mut state = install.state().unwrap();
    state.pending = Some(old);
    install.save(&state).unwrap();
    collect(&install, "0.5.6");
    assert_eq!(bytes(&dir), base);
    state.trial = state.pending.take();
    install.save(&state).unwrap();
    collect(&install, "0.5.6");
    assert_eq!(bytes(&dir), base);
    state.trial = None;
    install.save(&state).unwrap();
    let journal = root.join(".ameow-uninstall.json");
    fs::write(&journal, b"unknown").unwrap();
    assert!(installer::reclaim::collect(&install, "0.5.6", |_| {}).is_err());
    assert_eq!(bytes(&dir), base);
    fs::remove_file(journal).unwrap();
    let file = dir.join("browser-extension/popup.js");
    let original = fs::read(&file).unwrap();
    fs::write(&file, b"changed").unwrap();
    collect(&install, "0.5.6");
    assert!(dir.join("Ameow.exe").exists());
    fs::write(&file, &original).unwrap();
    let perms = fs::metadata(&file).unwrap().permissions();
    let mut ro = perms.clone();
    ro.set_readonly(true);
    fs::set_permissions(&file, ro).unwrap();
    collect(&install, "0.5.6");
    assert_eq!(bytes(&dir), base);
    fs::set_permissions(&file, perms).unwrap();
    fs::write(dir.join("personal"), b"unowned").unwrap();
    collect(&install, "0.5.6");
    assert!(dir.join("Ameow.exe").exists());
    fs::remove_file(dir.join("personal")).unwrap();
    collect(&install, "0.5.6");
    assert!(!dir.exists());
}

#[test]
fn cache_reclaim_defers_shared_install_preparation_changed_and_unique_content() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app");
    extract(&root, "0.5.4", 1);
    let install = Install::fixture(root.clone()).unwrap();
    let (r, t) = select(&install).unwrap();
    commit_ready(&install, &r, t).unwrap();
    let data = root.join("validation-instance");
    let keep = cache(&data, "", true);
    let old = cache(&data, "-recovered-Q1", false);
    let host = data.join("browser-bridge/org.ameow.browser_sessions.json");
    fs::create_dir_all(host.parent().unwrap()).unwrap();
    fs::write(
        &host,
        serde_json::json!({"path":temp.path().join("another/ameow-browser-host.exe")}).to_string(),
    )
    .unwrap();
    assert!(installer::reclaim::collect(&install, "0.5.4", |_| {}).is_err());
    assert!(old.exists());
    fs::remove_file(host).unwrap();
    let guard = exclusive(&data.join("prepare.lock")).unwrap();
    collect(&install, "0.5.4");
    assert!(old.exists());
    drop(guard);
    let unknown = cache(&data, "-recovered-Changed", false);
    fs::write(unknown.join("aria2.artifact"), b"changed").unwrap();
    collect(&install, "0.5.4");
    assert!(!old.exists() && keep.exists() && unknown.join("aria2c.exe").exists());
    let retained = bytes(&data);
    collect(&install, "0.5.4");
    assert_eq!(bytes(&data), retained);
}
