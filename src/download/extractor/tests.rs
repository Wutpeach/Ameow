use super::*;
use ExtractorAction::*;
use std::cell::{Cell, RefCell};

// The local source is compiled only into libtest. It pins complete fixture
// documents independently of the bytes subsequently returned by the source.
pub(super) struct Fixture {
    trusted: Vec<Proof>,
    current: RefCell<Proof>,
    files: Vec<Vec<u8>>,
    hits: Cell<usize>,
    cancel: Cell<bool>,
}
const TEST_ANCHOR: Anchor = Anchor {
    key: [
        215, 90, 152, 1, 130, 177, 10, 183, 213, 75, 254, 211, 201, 100, 7, 58, 14, 225, 114, 243,
        218, 166, 35, 37, 175, 2, 26, 104, 247, 7, 81, 26,
    ],
    minimum_sequence: 1,
    minimum_version: [0, 1, 0],
};
impl Fixture {
    fn new(files: Vec<Vec<u8>>) -> Self {
        let trusted: Vec<_> = files
            .iter()
            .enumerate()
            .map(|(i, data)| {
                let digest = super::super::hash(&data[..]).unwrap().to_ascii_lowercase();
                let asset = serde_json::json!({"size":data.len(),"sha256":digest});
                let manifest = serde_json::json!({
                    "schema":1, "component":"ameow-extractor", "sequence":i+1,
                    "version":format!("0.1.{i}"), "protocol":1, "min_ameow":"0.6.0",
                    "windows":asset, "macos":asset
                })
                .to_string();
                Proof {
                    manifest,
                    signature: vec![i as u8; 64],
                }
            })
            .collect();
        Self {
            current: RefCell::new(trusted[0].clone()),
            trusted,
            files,
            hits: Cell::new(0),
            cancel: Cell::new(false),
        }
    }
    fn select(&self, i: usize) {
        self.current.replace(self.trusted[i].clone());
    }
    pub(super) fn verify(&self, p: &Proof) -> Result<Release, String> {
        if !self.trusted.contains(p) {
            return Err(INVALID.into());
        }
        TEST_ANCHOR.decode(p)
    }
}
impl Source for Fixture {
    fn get(&self, url: &str, limit: usize, control: &Control) -> Result<Vec<u8>, String> {
        self.hits.set(self.hits.get() + 1);
        let p = self.current.borrow();
        let bytes = if url.ends_with("/latest/download/extractor-v1.json") {
            p.manifest.as_bytes().to_vec()
        } else if url.ends_with("/latest/download/extractor-v1.json.sig") {
            p.signature.clone()
        } else {
            let r = self.verify(&p)?;
            assert!(url.contains(&format!("/download/v{}/ameow-extractor-", r.version)));
            if self.cancel.get() {
                control.cancel();
            }
            self.files[r.sequence as usize - 1].clone()
        };
        assert!(bytes.len() <= limit);
        Ok(bytes)
    }
}

fn wait_for_subscriber(preparation: &Preparation) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !preparation
        .0
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|v| !v.is_empty())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "download did not join startup"
        );
        std::thread::yield_now();
    }
}

#[test]
fn first_download_joins_startup_and_shares_failure_then_retries() {
    let tmp = tempfile::tempdir().unwrap();
    let preparation = &Preparation::default();
    let control = Control::default();
    let fixture = Fixture::new(vec![vec![1]]);
    let store = Store {
        offline: None,
        dir: tmp.path().join("extractor-v1"),
        trust: Trust::Signed(release::PRODUCTION.unwrap(), &fixture),
    };
    std::thread::scope(|scope| {
        let result = preparation.run(&control, || {
            scope.spawn(|| {
                let download = preparation.run(&Control::default(), || panic!("duplicate install"));
                assert_eq!(download.err().as_deref(), Some("E_EXTRACTOR_SIGNATURE"));
            });
            wait_for_subscriber(preparation);
            assert!(matches!(store.cached(), Err(e) if e == MISSING));
            assert!(!store.manage(Status, &control, false).unwrap().ready);
            assert!(!store.dir.exists());
            store.manage(Update, &control, true)?;
            store.cached()
        });
        assert_eq!(result.err().as_deref(), Some("E_EXTRACTOR_SIGNATURE"));
    });
    assert_eq!(fixture.hits.get(), 2);
    assert!(!store.dir.join(STATE).exists());

    std::thread::scope(|scope| {
        let tool = preparation
            .run(&control, || {
                scope.spawn(|| {
                    let download = preparation
                        .run(&Control::default(), || panic!("duplicate install"))
                        .unwrap();
                    download.file().unwrap();
                });
                wait_for_subscriber(preparation);
                let path = store.dir.join("test-only");
                fs::write(&path, [1]).unwrap();
                lease(&path, &super::super::hash(&[1u8][..])?)
            })
            .unwrap();
        tool.file().unwrap();
    });
}

#[test]
fn cancelling_waiter_leaves_owner_running_and_cancelled_owner_allows_takeover() {
    let preparation = Preparation::default();
    let owner = Control::default();
    let waiter = Control::default();
    std::thread::scope(|scope| {
        let result = preparation.run(&owner, || {
            let joined = scope.spawn(|| preparation.run(&waiter, || panic!("duplicate install")));
            wait_for_subscriber(&preparation);
            waiter.cancel();
            assert_eq!(joined.join().unwrap().err().as_deref(), Some("E_CANCELLED"));
            assert!(!owner.is_cancelled());
            Err(INVALID.into())
        });
        assert_eq!(result.err().as_deref(), Some(INVALID));
    });
    std::thread::scope(|scope| {
        let result = preparation.run(&owner, || {
            scope.spawn(|| {
                let takeover = preparation.run(&Control::default(), || Err(INVALID.into()));
                assert_eq!(takeover.err().as_deref(), Some(INVALID));
            });
            wait_for_subscriber(&preparation);
            owner.cancel();
            check(&owner)?;
            unreachable!()
        });
        assert_eq!(result.err().as_deref(), Some("E_CANCELLED"));
    });
}
#[test]
fn production_status_is_read_only_and_rejects_fixture_trust() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("absent");
    let control = Control::default();
    let status = manage_extractor(&root, Status, &control).unwrap();
    assert!(status.configured && !status.local);
    assert!(!root.exists());
    let f = Fixture::new(vec![vec![1]]);
    let s = Store {
        offline: None,
        dir: root,
        trust: Trust::Signed(release::PRODUCTION.unwrap(), &f),
    };
    assert_eq!(
        s.manage(Update, &control, true).unwrap_err(),
        "E_EXTRACTOR_SIGNATURE"
    );
    assert_eq!(f.hits.get(), 2);
    assert!(!s.dir.join(STATE).exists());
}

#[test]
#[ignore = "verified native release under AMEOW_SIGNED_EXTRACTOR_ROOT/extractor"]
fn signed_release_offline_and_managed_install() {
    let root = PathBuf::from(std::env::var_os("AMEOW_SIGNED_EXTRACTOR_ROOT").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let control = Control::default();
    let mut store = Store::configured(temp.path()).unwrap();
    let (proof, release, tool) = store.bundled(&root).unwrap();
    probe(&tool, Some(&release.version), &control).unwrap();
    drop(tool);
    assert!(!store.dir.exists());
    let copy = temp.path().join("offline/extractor");
    fs::create_dir_all(&copy).unwrap();
    for name in [release::MANIFEST, release::SIGNATURE, release::NAME] {
        fs::copy(root.join("extractor").join(name), copy.join(name)).unwrap();
    }
    let offline = copy.parent().unwrap();
    let binary = copy.join(release::NAME);
    store.bundled(offline).unwrap();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(store.bundled(offline).is_err());
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        store.bundled(offline).unwrap();
    }
    let mut bytes = fs::read(&binary).unwrap();
    bytes[0] ^= 1;
    fs::write(binary, bytes).unwrap();
    assert!(store.bundled(offline).is_err());

    // Replace only transport. Both installation paths use the compiled public key.
    let source = SignedFiles(root.join("extractor"));
    store.offline = None;
    store.trust = Trust::Signed(release::PRODUCTION.unwrap(), &source);
    let preparation = Preparation::default();
    std::thread::scope(|scope| {
        let tool = preparation
            .run(&control, || {
                scope.spawn(|| {
                    let download = preparation
                        .run(&Control::default(), || panic!("duplicate install"))
                        .unwrap();
                    assert_eq!(download.sha256(), release.digest);
                });
                wait_for_subscriber(&preparation);
                store.manage(Update, &control, true)?;
                store.cached()
            })
            .unwrap();
        assert_eq!(tool.sha256(), release.digest);
    });
    let installed = store.manage(Status, &control, false).unwrap();
    assert!(installed.ready && !installed.local);
    assert_eq!(installed.version.as_deref(), Some(release.version.as_str()));
    let reopened = Store::configured(temp.path()).unwrap();
    assert_eq!(reopened.cached().unwrap().sha256(), release.digest);
    let mut damaged = proof;
    damaged.signature[0] ^= 1;
    assert!(matches!(reopened.verify(&damaged), Err(e) if e == "E_EXTRACTOR_SIGNATURE"));
    assert!(store.manage(Uninstall, &control, false).unwrap().disabled);
    assert!(store.manage(Update, &control, true).unwrap().disabled);
    assert!(store.manage(Update, &control, false).unwrap().ready);
}

struct SignedFiles(PathBuf);
impl Source for SignedFiles {
    fn get(&self, url: &str, limit: usize, _: &Control) -> Result<Vec<u8>, String> {
        let name = url.rsplit('/').next().unwrap();
        assert!([release::MANIFEST, release::SIGNATURE, release::NAME].contains(&name));
        let bytes = fs::read(self.0.join(name)).unwrap();
        assert!(bytes.len() <= limit);
        Ok(bytes)
    }
}
#[test]
fn compatibility_and_identity_are_checked_after_authentication() {
    let f = Fixture::new(vec![vec![1]]);
    let p = &f.trusted[0];
    assert!(TEST_ANCHOR.decode(p).is_ok());
    for (key, value) in [
        ("min_ameow", serde_json::json!("999.0.0")),
        ("version", serde_json::json!("0.01.0")),
        ("version", serde_json::json!("../v1")),
        ("schema", 2.into()),
        ("protocol", 11.into()),
        ("sequence", 0.into()),
        ("url", "other".into()),
        ("macos", serde_json::json!({})),
        ("component", "other".into()),
    ] {
        let mut body: serde_json::Value = serde_json::from_str(&p.manifest).unwrap();
        body[key] = value;
        assert!(
            TEST_ANCHOR
                .decode(&Proof {
                    manifest: body.to_string(),
                    signature: p.signature.clone()
                })
                .is_err(),
            "{key}"
        );
    }
}
#[test]
fn broken_download_and_cancellation_never_publish() {
    let tmp = tempfile::tempdir().unwrap();
    let mut f = Fixture::new(vec![vec![1]]);
    f.files[0][0] = 2;
    let s = Store {
        offline: None,
        dir: tmp.path().join("store"),
        trust: Trust::Fixture(&f),
    };
    let ctl = Control::default();
    assert_eq!(s.manage(Update, &ctl, true).unwrap_err(), INVALID);
    f.cancel.set(true);
    assert_eq!(s.manage(Update, &ctl, true).unwrap_err(), "E_CANCELLED");
    assert!(!s.dir.join(STATE).exists());
    assert!(s.cached().is_err());
    let _lock = s.lock().unwrap();
    assert_eq!(
        s.manage(Update, &Control::default(), false).unwrap_err(),
        "E_EXTRACTOR_BUSY"
    );
}
#[test]
#[ignore = "isolated native version probes in AMEOW_EXTRACTOR_FIXTURE_ROOT"]
fn controlled_bootstrap_upgrade_restart_rollback_and_uninstall() {
    let root = PathBuf::from(std::env::var_os("AMEOW_EXTRACTOR_FIXTURE_ROOT").unwrap());
    let one = fs::read(root.join("one")).unwrap();
    let two = fs::read(root.join("two")).unwrap();
    let f = Fixture::new(vec![one.clone(), two, one]);
    let tmp = tempfile::tempdir().unwrap();
    let store = || Store {
        offline: None,
        dir: tmp.path().join("managed"),
        trust: Trust::Fixture(&f),
    };
    let run = |action, automatic| store().manage(action, &Control::default(), automatic);
    assert!(!store().dir.exists());
    assert!(store().cached().is_err());
    assert_eq!(f.hits.get(), 0);
    assert_eq!(run(Update, true).unwrap().version.as_deref(), Some("0.1.0"));
    let first = store().cached().unwrap();
    let at = f.hits.get();
    assert_eq!(at, 3);
    run(Update, true).unwrap();
    assert_eq!(f.hits.get(), at);
    f.select(1);
    let status = run(Update, false).unwrap();
    assert_eq!(status.previous.as_deref(), Some("0.1.0"));
    let second = store().cached().unwrap();
    assert_ne!(first.sha256(), second.sha256());
    first.file().unwrap();
    let snapshot = || fs::read(store().dir.join(STATE)).unwrap();
    let before = snapshot();
    f.select(2);
    assert_eq!(run(Update, false).unwrap_err(), "E_EXTRACTOR_PROBE");
    assert_eq!(before, snapshot());
    f.current.borrow_mut().signature[0] ^= 1;
    assert!(run(Update, false).is_err());
    assert_eq!(before, snapshot());
    assert_eq!(
        run(Rollback, false).unwrap().version.as_deref(),
        Some("0.1.0")
    );
    assert_eq!(store().cached().unwrap().sha256(), first.sha256());
    second.file().unwrap();
    f.select(0);
    assert_eq!(run(Update, false).unwrap_err(), "E_EXTRACTOR_DOWNGRADE");
    f.select(1);
    run(Update, false).unwrap();
    assert_eq!(store().cached().unwrap().sha256(), second.sha256());
    run(Uninstall, false).unwrap();
    assert!(store().cached().is_err());
    first.file().unwrap();
    second.file().unwrap();
    let at = f.hits.get();
    assert!(run(Update, true).unwrap().disabled);
    assert_eq!(f.hits.get(), at);
    drop(first);
    drop(second);
    run(Uninstall, false).unwrap();
    assert_eq!(fs::read_dir(&store().dir).unwrap().count(), 2);
    f.select(0);
    assert_eq!(run(Update, false).unwrap_err(), "E_EXTRACTOR_DOWNGRADE");
}

// RFC 8032, section 7.1, test 1. Only the public key and signature are used.
#[test]
fn standard_signature_then_strict_document_validation() {
    let mut proof = Proof {
        manifest: String::new(),
        signature: vec![
            229, 86, 67, 0, 195, 96, 172, 114, 144, 134, 226, 204, 128, 110, 130, 138, 132, 135,
            127, 30, 184, 229, 217, 116, 216, 115, 224, 101, 34, 73, 1, 85, 95, 184, 130, 21, 144,
            163, 59, 172, 198, 30, 57, 112, 28, 249, 180, 107, 210, 91, 245, 240, 89, 91, 190, 36,
            101, 81, 65, 67, 142, 122, 16, 11,
        ],
    };
    assert!(matches!(TEST_ANCHOR.verify(&proof),Err(e) if e==INVALID));
    proof.signature[0] ^= 1;
    assert!(matches!(TEST_ANCHOR.verify(&proof),Err(e) if e=="E_EXTRACTOR_SIGNATURE"));
}

fn bundle(root: &Path, f: &Fixture, index: usize) {
    let dir = root.join("extractor");
    fs::create_dir_all(&dir).unwrap();
    let proof = &f.trusted[index];
    fs::write(dir.join(release::MANIFEST), proof.manifest.as_bytes()).unwrap();
    fs::write(dir.join(release::SIGNATURE), &proof.signature).unwrap();
    let path = dir.join(release::NAME);
    fs::write(&path, &f.files[index]).unwrap();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn offline_bundle_is_read_only_and_invalid_input_never_bootstraps() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("AmeowOffline/0.6.0");
    let dir = root.join("extractor");
    let f = Fixture::new(vec![b"not executable; reading must not probe".to_vec()]);
    let store = Store {
        dir: temp.path().join("empty"),
        offline: Some(root.clone()),
        trust: Trust::Fixture(&f),
    };
    let ctl = Control::default();
    let rejected = || {
        assert!(matches!(store.cached(),Err(e) if e!=MISSING));
        assert!(!store.manage(Update, &ctl, true).unwrap().ready);
        assert_eq!(f.hits.get(), 0);
        assert!(!store.dir.exists());
    };
    rejected();
    bundle(&root, &f, 0);
    let real = Store {
        dir: store.dir.clone(),
        offline: Some(root.clone()),
        trust: Trust::Signed(TEST_ANCHOR, &f),
    };
    assert!(matches!(real.cached(),Err(e) if e=="E_EXTRACTOR_SIGNATURE"));
    let status = store.manage(Status, &ctl, false).unwrap();
    assert!(status.ready && !status.local);
    assert_eq!(status.version.as_deref(), Some("0.1.0"));
    let tool = store.cached().unwrap();
    let path = dir.join(release::NAME);
    assert_eq!(tool.file().unwrap().0, path);
    #[cfg(windows)]
    {
        assert!(fs::rename(&dir, root.join("moved")).is_err());
        assert!(fs::write(&path, b"tampered").is_err());
    }
    #[cfg(target_os = "macos")]
    {
        fs::rename(&dir, root.join("moved")).unwrap();
        bundle(&root, &f, 0);
        assert!(tool.file().is_err());
    }
    drop(tool);
    let other = if cfg!(windows) {
        "ameow-extractor-macos-aarch64"
    } else {
        "ameow-extractor-windows-x86_64.exe"
    };
    fs::rename(&path, dir.join(other)).unwrap();
    rejected();
    fs::rename(dir.join(other), &path).unwrap();
    fs::write(dir.join("key.pub"), b"ignored").unwrap();
    rejected();
    fs::remove_file(dir.join("key.pub")).unwrap();
    fs::write(&path, vec![0; f.files[0].len()]).unwrap();
    rejected();
    bundle(&root, &f, 0);
    for len in [0, 63, 64, 65] {
        fs::write(dir.join(release::SIGNATURE), vec![1; len]).unwrap();
        rejected();
    }
    bundle(&root, &f, 0);
    fs::write(
        dir.join(release::MANIFEST),
        vec![0; release::MAX_MANIFEST + 1],
    )
    .unwrap();
    rejected();
    bundle(&root, &f, 0);
    assert!(store.manage(Uninstall, &ctl, false).unwrap().disabled);
    assert!(matches!(store.cached(),Err(e) if e==ABSENT));
    assert!(store.manage(Update, &ctl, true).unwrap().disabled);
    assert_eq!(f.hits.get(), 0);
    assert!(path.exists());
}

#[test]
#[ignore = "requires isolated 0.1.0 and 0.1.1 executables, fixture trust only"]
fn pinterest_component_upgrade_offline_and_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let ctl = Control::default();
    let get = |key| fs::read(std::env::var_os(key).unwrap()).unwrap();
    let f = Fixture::new(vec![get("AMEOW_TEST_OLD_EXTRACTOR"), get("AMEOW_TEST_EXTRACTOR")]);
    let root = dir.path().join("AmeowOffline/0.6.1");
    bundle(&root, &f, 1);
    let mut store = Store { dir: dir.path().join("store"), offline: Some(root), trust: Trust::Fixture(&f) };
    let bundled = store.cached().unwrap();
    assert!(bundled.pinterest);
    bundled.verify_bundle_version(&ctl).unwrap();
    assert!(probe(&bundled,Some("0.1.1"),&ctl).unwrap());
    assert!(probe(&bundled,Some("0.1.0"),&ctl).is_err());
    assert_eq!(f.hits.get(),0);
    let offline = store.offline.take();
    assert_eq!(store.manage(Update,&ctl,false).unwrap().version.as_deref(),Some("0.1.0"));
    assert!(!store.cached().unwrap().pinterest);
    f.select(1);
    store.offline=offline;
    // Read-only discovery never overrides an active user selection with a bundled binary.
    assert!(!store.cached().unwrap().pinterest);
    assert_eq!(store.manage(Update,&ctl,true).unwrap().version.as_deref(),Some("0.1.0"));
    assert_eq!(store.manage(Update,&ctl,false).unwrap().version.as_deref(),Some("0.1.1"));
    assert!(store.cached().unwrap().pinterest);
    store.manage(Rollback,&ctl,false).unwrap();
    let old=store.cached().unwrap();
    assert!(!old.pinterest);
    assert!(!probe(&old,Some("0.1.0"),&ctl).unwrap());
    drop(old);
    store.manage(Uninstall,&ctl,false).unwrap();
    assert!(matches!(store.cached(),Err(e) if e==ABSENT));
}

#[test]
fn offline_selection_and_rollback_outrank_bundle_and_update_cannot_downgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("AmeowOffline/0.6.0");
    let f = Fixture::new(vec![vec![1], vec![2], vec![3]]);
    bundle(&root, &f, 2);
    let store = Store {
        dir: temp.path().join("store"),
        offline: Some(root),
        trust: Trust::Fixture(&f),
    };
    let ctl = Control::default();
    assert_eq!(
        store.manage(Update, &ctl, false).unwrap_err(),
        "E_EXTRACTOR_DOWNGRADE"
    );
    assert_eq!(f.hits.get(), 2);
    let mut s = Selection {
        highest: Some(f.trusted[1].clone()),
        previous: Some(f.trusted[0].clone()),
        ..Default::default()
    };
    for i in [0, 1] {
        let r = store.verify(&f.trusted[i]).unwrap();
        fs::write(r.path(&store.dir), &f.files[i]).unwrap();
    }
    for i in [1, 0] {
        s.rolled_back = i == 0;
        store.save(&s, &ctl).unwrap();
        let r = store.verify(&f.trusted[i]).unwrap();
        assert_eq!(store.cached().unwrap().sha256(), r.digest);
        assert_eq!(
            store.manage(Status, &ctl, false).unwrap().version,
            Some(r.version)
        );
    }
    fs::remove_file(store.verify(&f.trusted[0]).unwrap().path(&store.dir)).unwrap();
    assert!(store.cached().is_err());
    assert_eq!(f.hits.get(), 2);
}
