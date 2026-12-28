use super::*;
use crate::download::preparation::{ErrorCategory, PreparationStage};

const TOOL: &str = "aria2c.exe";

fn requirements() -> TrustedRuntimeRequirements {
    TrustedRuntimeRequirements::compiled(&[(TOOL, &["--version"])], &[])
}

fn manager(root: &Path, component: Component, archive: Option<&Path>) -> RuntimeManager {
    let catalog = Manifest { schema: 1, platform: "windows-x86_64".into(), components: vec![component] };
    let inputs = archive.into_iter().map(|p| ("aria2".into(), p.to_owned(), String::new())).collect();
    RuntimeManager::candidates(root.to_owned(), catalog, inputs, false)
}

#[test]
fn reject_wrong_executable_length_before_probe() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("package.zip");
    let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
    zip.start_file(TOOL, zip::write::SimpleFileOptions::default()).unwrap();
    zip.write_all(b"fixture").unwrap();
    drop(zip.finish().unwrap());
    let mut component = manifest().unwrap().components.into_iter().find(|c| c.name == "aria2").unwrap();
    component.bytes = fs::metadata(&archive).unwrap().len();
    component.sha256 = hash(File::open(&archive).unwrap()).unwrap();
    let file = &mut component.files[0];
    file.archive_path = Some(TOOL.into());
    file.bytes = Some(8);
    file.sha256 = hash(&b"fixture"[..]).unwrap();
    let failure = manager(&temp.path().join("runtime"), component, Some(&archive))
        .prepare_observed(&requirements(), &Control::default(), Arc::new(|_| panic!("unexpected probe")), |_| {})
        .err().unwrap();
    assert_eq!((failure.stage, failure.category), (PreparationStage::Extract, ErrorCategory::Size));
}

// Both local archives are checked against committed identities before any executable can run.
#[test]
#[ignore = "requires the two pinned distribution archives in AMEOW_ARIA2_PACKAGES"]
fn same_release_upgrade_offline_rollback_and_repair() {
    let inputs = PathBuf::from(std::env::var_os("AMEOW_ARIA2_PACKAGES").unwrap());
    let old: Component = serde_json::from_str(include_str!("../../assets/test/aria2-windows-build1.json")).unwrap();
    let new = manifest().unwrap().components.into_iter().find(|c| c.name == "aria2").unwrap();
    assert_eq!(old.version, new.version);
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let req = requirements();
    let observer = || -> Arc<dyn Fn(ProcessObservation) + Send + Sync> { Arc::new(|_| {}) };
    let offline = |c: &Component| manager(root, c.clone(), None)
        .prepare_cached_observed(&req, &Control::default(), observer(), |_| {}).unwrap();
    let install = |c: &Component| {
        let package = inputs.join(c.url.rsplit('/').next().unwrap());
        let manager = if c.url == "bundle://aria2c.zip" {
            RuntimeManager::new(root.to_owned())
        } else { manager(root, c.clone(), Some(&package)) };
        let lease = manager
            .prepare(&req, &Control::default(), observer(), |_| {}).unwrap();
        let exe = &lease.files[TOOL];
        assert_eq!(hash(File::open(exe).unwrap()).unwrap(), c.files[0].sha256);
        lease.directory.clone()
    };
    let before = install(&old);
    assert!(offline(&new).is_none());
    let after = install(&new);
    assert_ne!(before, after);
    assert_eq!(offline(&new).unwrap().directory, after);
    assert_eq!(offline(&old).unwrap().directory, before);
    fs::write(after.join(TOOL), b"corrupt").unwrap();
    assert!(offline(&new).is_none());
    let repaired = install(&new);
    fs::remove_file(repaired.join(TOOL)).unwrap();
    assert!(offline(&new).is_none());
    assert_eq!(offline(&old).unwrap().directory, before);
    install(&new);
}