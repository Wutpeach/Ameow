use super::*;
use super::requirement_tests::fixture_catalog;
use crate::download::preparation::{ErrorCategory as E, PreparationStage as S};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn installed_superset_serves_independent_requirements_and_restart_uses_lightweight_receipt() {
    let root = tempfile::tempdir().unwrap();
    let (mut catalog, first, executable) = fixture_catalog(root.path());
    let mut second_file = catalog.components[0].files[0].clone();
    second_file.name = "ffmpeg.exe".into();
    catalog.components[0].files.push(second_file);
    let bytes = serde_json::to_vec(&catalog).unwrap();
    let target = root.path().join(format!("runtime-{}-recovered-superset", hash(bytes.as_slice()).unwrap()));
    fs::create_dir(&target).unwrap();
    for name in ["ffprobe.exe", "ffmpeg.exe"] { fs::copy(&executable, target.join(name)).unwrap(); }
    fs::write(target.join("complete.json"), bytes).unwrap();
    let second = TrustedRuntimeRequirements::compiled(&[("ffmpeg.exe", &["-version"])], &[]);
    let manager = RuntimeManager::new(root.path().into());
    *manager.test_catalog.lock().unwrap() = Some(catalog.clone());
    *manager.test_acquirer.lock().unwrap() = Some(Arc::new(|_, _| panic!("healthy local superset must not acquire")));
    let lease = manager.prepare_cached_observed(&first, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().unwrap();
    let other = manager.prepare_cached_observed(&second, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().unwrap();
    assert_eq!(lease.directory, target);
    assert_eq!(other.directory, target);
    assert!(lease.file("ffmpeg.exe").is_err());
    assert!(other.file("ffprobe.exe").is_err());
    let combined = RuntimeLease::with_optional(lease.clone(), vec![other.clone()]);
    assert!(combined.file("ffprobe.exe").is_ok());
    assert!(combined.file("ffmpeg.exe").is_ok());
    drop(combined); drop(other); drop(lease); drop(manager);
    let manager = RuntimeManager::new(root.path().into());
    *manager.test_catalog.lock().unwrap() = Some(catalog);
    FILE_HASHES.with(|count| count.set(0));
    let lease = manager.prepare_cached_observed(&first, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().unwrap();
    assert_eq!(lease.directory, target);
    assert_eq!(FILE_HASHES.with(|count| count.get()), 0, "healthy restart should use the installation receipt");
    drop(lease);
    let path = target.join("ffprobe.exe");
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_times(fs::FileTimes::new().set_modified(std::time::SystemTime::now() + Duration::from_secs(5))).unwrap();
    drop(file);
    FILE_HASHES.with(|count| count.set(0));
    let lease = manager.prepare_cached_observed(&first, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().unwrap();
    assert!(FILE_HASHES.with(|count| count.get()) > 0, "metadata change must revalidate content");
    drop(lease);
    fs::write(&path, b"bad executable").unwrap();
    assert!(manager.prepare_cached_observed(&first, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().is_none());
    assert_eq!(fs::read_dir(root.path()).unwrap().filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().starts_with("runtime-")).count(), 1);
}

#[test]
fn missing_cache_check_never_calls_acquisition_or_creates_a_runtime_candidate() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, requirements, _) = fixture_catalog(root.path());
    let manager = RuntimeManager::new(root.path().into());
    *manager.test_catalog.lock().unwrap() = Some(catalog);
    *manager.test_acquirer.lock().unwrap() = Some(Arc::new(|_, _| panic!("cache-only must stay offline")));
    assert!(manager.prepare_cached_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {}).unwrap().is_none());
    assert!(fs::read_dir(root.path()).unwrap().filter_map(Result::ok).all(|entry| !entry.file_name().to_string_lossy().starts_with("runtime-")));
}

#[test]
fn network_retry_budget_deduplicates_and_caps_three_attempts_with_fifteen_sixty_second_backoff() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, _, _) = fixture_catalog(root.path());
    let component = &catalog.components[0];
    let manager = RuntimeManager::new(root.path().into());
    let calls = Arc::new(AtomicUsize::new(0)); let captured = calls.clone();
    *manager.test_acquirer.lock().unwrap() = Some(Arc::new(move |_, _| { captured.fetch_add(1, Ordering::SeqCst); Err(E::Connect.into()) }));
    for (attempt, delay) in [(1, 15), (2, 60), (3, 0)] {
        let before = std::time::Instant::now();
        assert!(manager.acquire_component(component, &root.path().join("asset"), &Control::default(), |_, _| {}).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), attempt);
        let mut retries = manager.retries.lock().unwrap();
        let retry = retries.get_mut(&component.sha256).unwrap();
        if delay == 0 { assert!(retry.next.is_none()); }
        else {
            assert!(retry.next.unwrap() >= before + Duration::from_secs(delay));
            assert!(retry.next.unwrap() <= std::time::Instant::now() + Duration::from_secs(delay));
        }
        drop(retries);
        assert!(manager.acquire_component(component, &root.path().join("other-group"), &Control::default(), |_, _| {}).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), attempt, "same-run callers cannot reset a budget");
        if delay != 0 { manager.retries.lock().unwrap().get_mut(&component.sha256).unwrap().next = Some(std::time::Instant::now()); }
    }
    manager.reset_retries();
    assert!(manager.acquire_component(component, &root.path().join("asset"), &Control::default(), |_, _| {}).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 4, "explicit retry starts a fresh round");
    assert!(!root.path().join("retry-ledger.json").exists());
}

#[test]
fn local_errors_never_gain_a_network_retry_and_bad_downloads_get_only_one_fresh_attempt() {
    let root = tempfile::tempdir().unwrap();
    let (catalog, _, _) = fixture_catalog(root.path());
    let component = &catalog.components[0];
    let manager = RuntimeManager::new(root.path().into());
    for category in [E::Permission, E::Storage, E::Probe, E::Extract] {
        manager.reset_retries();
        manager.retries.lock().unwrap().entry(component.sha256.clone()).or_default().attempts = 1;
        manager.acquisition_result(component, Some(super::super::preparation::PreparationFailure::new(super::super::preparation::RuntimeComponent::Ffmpeg, S::Extract, category)));
        assert!(manager.retries.lock().unwrap()[&component.sha256].next.is_none());
    }
    manager.reset_retries();
    for attempt in 1..=2 {
        manager.retries.lock().unwrap().entry(component.sha256.clone()).or_default().attempts = attempt;
        manager.acquisition_result(component, Some(super::super::preparation::PreparationFailure::new(super::super::preparation::RuntimeComponent::Ffmpeg, S::Verify, E::Hash)));
        assert_eq!(manager.retries.lock().unwrap()[&component.sha256].next.is_some(), attempt == 1);
    }
}
