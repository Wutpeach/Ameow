//! Local archive, production validation and a real queue. No fixture compiler.
use super::*;
use crate::download::runtime::{self, Manifest, TrustedRuntimeRequirements};
use std::path::Path;
const OFFICIAL: &str = "BE2099C214F63A3CB4954B09A0BECD6E2E34660B886D4C898D260FEBFE9D70C2";
fn param(key: &str) -> String {
    std::env::var(key).expect("missing queue fixture parameter")
}
fn offline(root: &Path, catalog: Manifest) -> RuntimeManager {
    RuntimeManager::candidates(root.into(), catalog, vec![], false)
}
fn cached(
    manager: &RuntimeManager,
    req: &TrustedRuntimeRequirements,
) -> Result<Option<Arc<RuntimeLease>>, String> {
    manager
        .prepare_cached_observed(req, &Control::default(), Arc::new(|_| {}), |_| {})
        .map_err(|e| format!("cache: {e:?}"))
}
fn digest(path: &Path) -> Result<String, String> {
    runtime::hash(fs::File::open(path).map_err(|e| e.to_string())?)
}
fn optional(
    out: &Path,
    case: &str,
    req: &TrustedRuntimeRequirements,
) -> Result<Option<Arc<RuntimeLease>>, String> {
    let root = out.join("cache");
    let zip = out.join("candidate.zip");
    let mut candidate = runtime::manifest()?;
    candidate.components.retain(|c| c.name == "aria2");
    let mut old = candidate.clone();
    old.components[0] = serde_json::from_str(include_str!(
        "../../../../assets/test/aria2-windows-build1.json"
    ))
    .unwrap();
    let aria = &candidate.components[0];
    assert_eq!(aria.version, old.components[0].version);
    assert_eq!(aria.url, "bundle://aria2c.zip");
    // External inputs only attest the runner's embedded bundle, never select it.
    assert_eq!(aria.sha256, param("SLIM_ZIP_SHA"));
    assert_eq!(digest(&zip)?, aria.sha256);
    let exe_sha = aria.files[0].sha256.as_str();
    assert_ne!(exe_sha, OFFICIAL);
    assert_eq!(exe_sha, param("SLIM_EXE_SHA"));
    assert_eq!(
        aria.files[0].archive_path.as_ref(),
        Some(&param("SLIM_MEMBER"))
    );
    assert_eq!(
        aria.files[0].bytes,
        Some(param("SLIM_BYTES").parse().unwrap())
    );
    let upgrade = matches!(case, "upgrade" | "rollback");
    if upgrade {
        let marker = serde_json::to_vec(&old).unwrap();
        let dir = root.join(format!("runtime-{}", runtime::hash(marker.as_slice())?));
        fs::create_dir(&dir).unwrap();
        fs::copy(out.join("official.exe"), dir.join("aria2c.exe")).unwrap();
        fs::write(dir.join("complete.json"), marker).unwrap();
        let previous = cached(&offline(&root, old.clone()), req)?.ok_or("old cache rejected")?;
        assert_eq!(digest(&previous.file("aria2c.exe")?)?, OFFICIAL);
    }
    assert!(
        cached(&RuntimeManager::new(root.clone()), req)?.is_none(),
        "different build must miss"
    );
    let mut stages = Vec::new();
    let manager = RuntimeManager::new(root.clone());
    let installed = manager
        .prepare_observed(req, &Control::default(), Arc::new(|_| {}), |s| {
            stages.push(s.stage)
        })
        .map_err(|e| format!("candidate preparation: {e:?}"))?;
    assert!(
        stages.contains(&PreparationStage::Extract)
            && stages.contains(&PreparationStage::Probe)
            && stages.contains(&PreparationStage::Publish)
    );
    let path = installed.file("aria2c.exe")?;
    assert_eq!(digest(&path)?, exe_sha);
    drop(installed);
    drop(manager);
    match case {
        "corrupt" => fs::write(&path, b"damaged fixture").unwrap(),
        "missing" => fs::remove_file(&path).unwrap(),
        _ => (),
    }
    let available = cached(&RuntimeManager::new(root.clone()), req)?;
    if matches!(case, "corrupt" | "missing") {
        assert!(available.is_none());
    } else {
        assert_eq!(
            available
                .as_ref()
                .ok_or("offline cache miss")?
                .file("aria2c.exe")?,
            path
        );
    }
    let selected = if upgrade {
        let restored = cached(&offline(&root, old), req)?.ok_or("rollback unavailable")?;
        assert_ne!(restored.file("aria2c.exe")?, path);
        assert_eq!(digest(&restored.file("aria2c.exe")?)?, OFFICIAL);
        if case == "rollback" {
            Some(restored)
        } else {
            available
        }
    } else {
        available
    };
    let selected_sha = selected
        .as_ref()
        .map(|l| digest(&l.file("aria2c.exe")?))
        .transpose()?;
    let receipt = json!({
        "stages": stages, "installed": path, "selected_sha": selected_sha,
        "old_reopened": upgrade, "offline": true, "embedded_bundle": true,
    });
    fs::write(out.join("runtime.json"), receipt.to_string()).unwrap();
    Ok(selected)
}

#[test]
#[ignore = "scripts/test_aria2_slim_queue.py owns the pinned copies and proxy"]
fn managed_queue() -> Result<(), String> {
    let out = PathBuf::from(param("SLIM_OUT"));
    assert_eq!(
        out.canonicalize().unwrap(),
        std::env::current_dir().unwrap().canonicalize().unwrap()
    );
    assert!(
        out.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("slim-")
    );
    let case = param("SLIM_CASE");
    let count = if case == "rate" { 2 } else { 1 };
    let limit = matches!(case.as_str(), "rate" | "cancel").then_some(6_000_000);
    let port = param("SLIM_PROXY").parse::<u16>().unwrap();
    assert_ne!(port, 0);
    let urls = (0..count)
        .map(|i| format!("http://owned.example.invalid/page-{i}"))
        .collect::<Vec<_>>();
    let _routes = test_support::managed_fixture(urls.clone(), format!("http://127.0.0.1:{port}"));
    let state = out.join("state");
    fs::create_dir(&state).unwrap();
    let mut backend = DownloadCoordinator::update_test_queue(&state);
    let shared = Arc::get_mut(&mut backend.shared).unwrap();
    shared.manager = Arc::new(offline(&state, runtime::manifest()?));
    shared.services.runtime = shared.manager.clone();
    let all = shared.services.adapter.requirements();
    let req = all.subset(&["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe"]);
    let base = cached(&RuntimeManager::new(out.join("cache")), &req)?
        .ok_or("missing verified directory runtime")?;
    assert!(!base.files.contains_key("aria2c.exe"));
    let aria = optional(&out, &case, &all.subset(&["aria2c.exe"]))?;
    backend.save_download_preferences(crate::download::settings::DownloadPreferences {
        concurrent_downloads: count as u8,
        connections_per_task: 4,
        bandwidth_limit_bytes_per_second: limit,
    })?;
    let mut ids = Vec::new();
    for url in urls {
        ids.push(backend.submit(url)?);
    }
    publish_available(&backend.shared, base);
    if let Some(lease) = aria {
        publish_available(&backend.shared, lease);
    }
    let start = Instant::now();
    let shared = backend.shared.clone();
    let owner = thread::spawn(move || dispatch(shared));
    let mut samples = Vec::new();
    let mut revisions = BTreeMap::new();
    let mut cancel = None;
    let done = loop {
        let view = backend.snapshot();
        for row in &view.jobs {
            let bytes = row
                .transfer_progress
                .as_ref()
                .map_or(0, |p| p.downloaded_bytes);
            if revisions.insert(row.job_id, row.revision) != Some(row.revision) {
                samples.push(json!({"ms":start.elapsed().as_millis(),"job":row.job_id,"phase":row.phase,"bytes":bytes}));
            }
            if case == "cancel"
                && cancel.is_none()
                && row.phase == JobPhase::Downloading
                && bytes > 1_000_000
            {
                cancel = Some(backend.cancel(row.job_id));
            }
        }
        if view
            .jobs
            .iter()
            .all(|r| r.phase.terminal() && r.resources_released && !r.slot_owned)
            || start.elapsed() > Duration::from_secs(140)
        {
            break view;
        }
        thread::sleep(Duration::from_millis(10));
    };
    backend.stop();
    let stopped = wait_until(&backend, |s| s.stopped);
    owner.join().unwrap();
    let jobs = done
        .jobs
        .iter()
        .map(|r| {
            json!({
                "job": r.job_id, "phase": r.phase, "code": r.failure.as_ref().map(|f| &f.code),
                "message": r.message, "released": r.resources_released, "slot": r.slot_owned,
                "terminals": r.terminal_count, "attempt": r.attempt, "delivered": r.delivered,
            })
        })
        .collect::<Vec<_>>();
    let receipt = json!({
        "jobs": jobs, "samples": samples, "limit": limit,
        "cancel": cancel, "stopped": stopped.is_ok(),
    });
    fs::write(
        out.join("queue.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
    stopped?;
    assert_eq!(done.jobs.len(), ids.len());
    for row in &done.jobs {
        assert!(ids.contains(&row.job_id) && row.resources_released && !row.slot_owned);
        assert_eq!((row.attempt, row.terminal_count), (1, 1));
        if case == "cancel" {
            assert_eq!(cancel, Some(true));
            assert_eq!(row.phase, JobPhase::Cancelled);
            assert!(row.delivered.is_none());
        } else {
            assert_eq!(row.phase, JobPhase::Success, "{:?}", row.failure);
            assert!(row.delivered.is_some());
        }
    }
    Ok(())
}
