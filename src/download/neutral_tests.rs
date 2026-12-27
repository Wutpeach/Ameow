//! A synthetic Data adapter proves generic lifecycle, not public-site capability.
use super::{
    adapter::{DownloadServices, DownloaderAdapter, ExecutionContext},
    contract::{
        AdapterEvent, AdapterResult, ExecutionRequest, IdentityAttestation, MediaKind,
        ProducedArtifact, VerificationRequirements,
    },
    diagnostics::{Failure, FailureCode},
    queue::{DownloadCoordinator, JobPhase, QueueSnapshot},
    request::{Identity, Object, Quality, Site},
    runtime::{RuntimeManager, TrustedRuntimeRequirements},
    settings::Settings,
    verification::VerifierRegistry,
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) struct DataAdapter {
    pub(crate) requirements: TrustedRuntimeRequirements,
    pub(crate) mode: Arc<AtomicU8>,
}
struct SessionObserver {
    inner: DataAdapter,
    observations: Arc<std::sync::Mutex<Vec<Option<String>>>>,
}
impl DownloaderAdapter for SessionObserver {
    fn kind(&self) -> MediaKind { MediaKind::Data }
    fn requirements(&self) -> &TrustedRuntimeRequirements { &self.inner.requirements }
    fn evidence_files(&self) -> &[(&str,u64)] { &[] }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
        let hash = context.authentication.map(|a| super::runtime::hash(fs::File::open(&a.path).unwrap()).unwrap());
        self.observations.lock().unwrap().push(hash);
        self.inner.execute(request, context)
    }
}
#[test]
fn explicit_retry_takes_a_new_session_and_revocation_settles_the_active_owner() -> Result<(), String> {
    use crate::browser_sessions::{Cookie, Operation, Store};
    let root = tempfile::tempdir().unwrap(); let runtime_root = root.path().join("runtime");
    let output = root.path().join("output"); fs::create_dir(&output).unwrap();
    let store = Store::new(&runtime_root); let source = "a".repeat(32); let grant = "b".repeat(32);
    let cookie = |value:&str| Cookie {domain:".youtube.com".into(),path:"/".into(),name:"synthetic".into(),value:value.into(),secure:true,http_only:true,host_only:false,expires:None};
    store.apply(Operation::Authorize {site:"youtube.com".into(),source_id:source.clone(),source_name:"Isolated browser".into(),grant_id:grant.clone(),replaces:None,cookies:vec![cookie("SYNTHETIC_V1")],skipped_partitioned:0})?;
    let mode = Arc::new(AtomicU8::new(1)); let observations = Arc::new(std::sync::Mutex::new(Vec::new()));
    let services = DownloadServices {runtime:Arc::new(RuntimeManager::new(runtime_root)),adapter:Arc::new(SessionObserver {inner:DataAdapter{requirements:TrustedRuntimeRequirements::empty(),mode:mode.clone()},observations:observations.clone()}),verifiers:Arc::new(VerifierRegistry::data())};
    let queue = DownloadCoordinator::new(services,root.path().join("settings.json"),Settings { download: Default::default(), encoding: Default::default(),notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut:Default::default(),quality:Quality::Highest,output_dir:output,theme:Default::default(),language:Default::default(),tray_icon:Default::default(),cat_appearance:None})?;
    let url = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
    let first = queue.submit(url.into())?; wait(&queue, |v| v.jobs.iter().any(|j| j.job_id == first && j.phase == JobPhase::Failure && j.resources_released))?;
    assert!(!queue.diagnostic(first)?.contains("SYNTHETIC"));
    store.apply(Operation::Sync {site:"youtube.com".into(),source_id:source,grant_id:grant.clone(),sequence:1,cookies:vec![cookie("SYNTHETIC_V2")],skipped_partitioned:0})?;
    mode.store(0, Ordering::Release); let retry = queue.retry(first)?;
    wait(&queue, |v| v.jobs.iter().any(|j| j.job_id == retry && j.phase == JobPhase::Success && j.resources_released))?;
    { let observed = observations.lock().unwrap(); assert!(observed[0].is_some()); assert!(observed[1].is_some()); assert_ne!(observed[0], observed[1]); }
    mode.store(3, Ordering::Release); let active = queue.submit(url.into())?;
    wait(&queue, |v| v.jobs.iter().any(|j| j.job_id == active && j.phase == JobPhase::Downloading))?;
    store.remove("youtube.com", &grant)?;
    wait(&queue, |v| v.jobs.iter().any(|j| j.job_id == active && j.phase == JobPhase::Cancelled && j.resources_released && !j.slot_owned))?;
    stop(&queue)
}
impl DownloaderAdapter for DataAdapter {
    fn kind(&self) -> MediaKind {
        MediaKind::Data
    }
    fn requirements(&self) -> &TrustedRuntimeRequirements {
        &self.requirements
    }
    fn evidence_files(&self) -> &[(&str, u64)] {
        &[]
    }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
        let identity = match &request.accepted.object {
            Object::Youtube(id) => Identity { id: id.clone(), site: Site::Youtube, part: None, title: "Synthetic data fixture".into() },
            Object::Generic { url } => super::adapters::yt_dlp::identity::attest(
                &request.accepted,
                &serde_json::json!({"id":"fixture","extractor_key":"Fixture","title":"Synthetic data fixture","webpage_url":url}),
            ).map_err(|_| Failure::new(FailureCode::Identity, "admission"))?,
            _ => return Err(Failure::new(FailureCode::Identity, "admission")),
        };
        context.emit(AdapterEvent::Resolving);
        context.admit(&IdentityAttestation {
            aliases: vec![identity.canonical_key()],
            identity: identity.clone(),
        })?;
        context.emit(AdapterEvent::Transferring);
        match self.mode.load(Ordering::Acquire) {
            1 => return Err(Failure::new(FailureCode::Unknown, "transfer")),
            2 => return Ok(ProducedArtifact { relative_path: PathBuf::from("../sentinel.bin"), identity, kind: MediaKind::Data, verification: VerificationRequirements::Data }),
            3 => {
                while !context.cancelled() {
                    thread::sleep(Duration::from_millis(10));
                }
                return Err(Failure::new(FailureCode::Cancelled, "cleanup"));
            }
            4 => {
                let foreign = Identity {
                    id: "dQw4w9WgXcQ".into(),
                    ..identity.clone()
                };
                return Ok(ProducedArtifact {
                    relative_path: PathBuf::from("artifact.bin"),
                    identity: foreign,
                    kind: MediaKind::Data,
                    verification: VerificationRequirements::Data,
                });
            }
            _ => {}
        }
        fs::write(
            context.workspace().join("artifact.bin"),
            b"neutral adapter artifact",
        )
        .map_err(|_| Failure::new(FailureCode::Storage, "transfer"))?;
        Ok(ProducedArtifact {
            relative_path: PathBuf::from("artifact.bin"),
            identity,
            kind: MediaKind::Data,
            verification: VerificationRequirements::Data,
        })
    }
}
fn setup(mode: u8) -> Result<(tempfile::TempDir, DownloadCoordinator, Arc<AtomicU8>), String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let output = root.path().join("output");
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    let mode = Arc::new(AtomicU8::new(mode));
    let services = DownloadServices {
        runtime: Arc::new(RuntimeManager::new(root.path().join("runtime"))),
        adapter: Arc::new(DataAdapter {
            requirements: TrustedRuntimeRequirements::empty(),
            mode: mode.clone(),
        }),
        verifiers: Arc::new(VerifierRegistry::data()),
    };
    let queue = DownloadCoordinator::new(
        services,
        root.path().join("settings.json"),
        Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Balanced,
            output_dir: output, theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        },
    )?;
    Ok((root, queue, mode))
}
fn wait(
    queue: &DownloadCoordinator,
    check: impl Fn(&QueueSnapshot) -> bool,
) -> Result<QueueSnapshot, String> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let view = queue.snapshot();
        if check(&view) {
            return Ok(view);
        }
        if Instant::now() > until {
            return Err(format!("Synthetic lifecycle did not settle: {view:?}"));
        }
        thread::sleep(Duration::from_millis(10));
    }
}
fn stop(queue: &DownloadCoordinator) -> Result<(), String> {
    queue.stop();
    let view = wait(queue, |v| v.stopped)?;
    assert_eq!(view.active_slots, 0);
    assert!(!view.preparation_owner_lost);
    Ok(())
}
#[test]
fn neutral_data_adapter_delivers_through_real_lifecycle_without_video_tools() -> Result<(), String>
{
    let (_root, queue, _) = setup(0)?;
    let job = queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    let view = wait(&queue, |v| v.jobs[0].phase.terminal())?;
    let item = &view.jobs[0];
    assert_eq!(item.job_id, job);
    assert_eq!(item.phase, JobPhase::Success);
    assert_eq!(item.terminal_count, 1);
    assert!(item.resources_released);
    assert_eq!(item.attempt, 1);
    let media = item
        .delivered
        .as_ref()
        .ok_or("Missing delivered data receipt")?;
    assert_eq!(media.path.file_name().unwrap(), "Synthetic data fixture.bin");
    assert_eq!(
        fs::read(&media.path).map_err(|e| e.to_string())?,
        b"neutral adapter artifact"
    );
    assert_eq!(
        media.sha256,
        super::runtime::hash(&b"neutral adapter artifact"[..])?
    );
    assert_eq!(view.active_slots, 0);
    stop(&queue)
}
#[test]
fn neutral_final_failure_stays_terminal_and_manual_retry_is_new_frozen_job() -> Result<(), String> {
    let (_root, queue, mode) = setup(1)?;
    let old = queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    let view = wait(&queue, |v| v.jobs[0].phase == JobPhase::Failure)?;
    let frozen = view.jobs[0].accepted.clone();
    assert_eq!(view.jobs[0].attempt, 1);
    assert_eq!(view.jobs[0].terminal_count, 1);
    assert_eq!(view.active_slots, 0);
    thread::sleep(Duration::from_millis(80));
    assert_eq!(queue.snapshot().jobs[0].attempt, 1);
    queue.save_settings(Settings { download: Default::default(), encoding: Default::default(),
        quality: Quality::Saver,
        output_dir: frozen.intent.output_dir.clone(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
    })?;
    mode.store(0, Ordering::Release);
    let new = queue.retry(old)?; assert_ne!(new, old);
    let view = wait(&queue, |v| v.jobs.len() == 2 && v.jobs[1].phase == JobPhase::Success)?;
    assert_eq!(view.jobs[0].phase, JobPhase::Failure); assert_eq!(view.jobs[0].terminal_count, 1);
    assert_eq!(view.jobs[1].accepted.intent.quality, frozen.intent.quality); assert_eq!(view.jobs[1].accepted.intent.output_dir, frozen.intent.output_dir); assert_eq!(view.jobs[1].terminal_count, 1);
    stop(&queue)
}
#[test]
fn neutral_foreign_artifact_path_is_rejected_and_existing_data_is_preserved() -> Result<(), String>
{
    let (root, queue, _) = setup(2)?;
    let sentinel = root.path().join("runtime/jobs/sentinel.bin");
    fs::create_dir_all(sentinel.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&sentinel, b"existing data").map_err(|e| e.to_string())?;
    queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    let view = wait(&queue, |v| v.jobs[0].phase.terminal())?;
    assert_eq!(view.jobs[0].phase, JobPhase::Failure);
    assert!(view.jobs[0].delivered.is_none());
    assert_eq!(view.jobs[0].terminal_count, 1);
    assert_eq!(
        fs::read(sentinel).map_err(|e| e.to_string())?,
        b"existing data"
    );
    stop(&queue)
}
#[test]
fn neutral_cancel_waits_for_execution_owner_then_releases_slot_once() -> Result<(), String> {
    let (_root, queue, _) = setup(3)?;
    let job = queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    let live = wait(&queue, |v| v.jobs[0].phase == JobPhase::Downloading)?;
    assert_eq!(live.active_slots, 1);
    assert!(!live.jobs[0].resources_released);
    assert!(queue.cancel(job));
    let view = wait(&queue, |v| v.jobs[0].phase == JobPhase::Cancelled)?;
    assert_eq!(view.jobs[0].terminal_count, 1);
    assert!(view.jobs[0].resources_released);
    assert_eq!(view.active_slots, 0);
    assert!(!queue.cancel(job));
    stop(&queue)
}
#[test]
fn neutral_result_cannot_change_admitted_identity_or_publish_success() -> Result<(), String> {
    let (_root, queue, _) = setup(4)?;
    queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
    let view = wait(&queue, |v| v.jobs[0].phase.terminal())?;
    assert_eq!(view.jobs[0].phase, JobPhase::Failure);
    assert!(view.jobs[0].delivered.is_none());
    assert_eq!(view.jobs[0].terminal_count, 1);
    stop(&queue)
}

#[test]
fn generic_queue_dedup_cancel_and_no_clobber_reuse_neutral_lifecycle() -> Result<(), String> {
    // Data fixture checks queue/publisher behavior only; native Video proof is separate.
    let (_root, queue, mode) = setup(3)?;
    let url = "https://example.com/work";
    let job = queue.submit(url.into())?;
    wait(&queue, |v| v.jobs[0].phase == JobPhase::Downloading)?;
    assert!(queue.submit(format!("{url}#same")).is_err());
    assert_eq!(queue.snapshot().jobs.len(), 1);
    assert!(queue.cancel(job));
    let cancelled = wait(&queue, |v| v.jobs[0].phase == JobPhase::Cancelled)?;
    assert!(cancelled.jobs[0].resources_released);
    assert_eq!(cancelled.jobs[0].terminal_count, 1);
    assert_eq!(cancelled.active_slots, 0);
    mode.store(0, Ordering::Release);
    queue.submit(url.into())?;
    let first = wait(&queue, |v| v.jobs.len() == 2 && v.jobs[1].phase == JobPhase::Success)?;
    let saved = first.jobs[1].delivered.clone().unwrap();
    queue.submit(url.into())?;
    let second = wait(&queue, |v| v.jobs.len() == 3 && v.jobs[2].phase == JobPhase::Success)?;
    assert_ne!(saved.path, second.jobs[2].delivered.as_ref().unwrap().path);
    assert_eq!(super::runtime::hash(&fs::read(&saved.path).map_err(|e| e.to_string())?[..])?, saved.sha256);
    mode.store(4, Ordering::Release);
    queue.submit(url.into())?;
    let failed = wait(&queue, |v| v.jobs.len() == 4 && v.jobs[3].phase.terminal())?;
    assert_eq!(failed.jobs[3].phase, JobPhase::Failure);
    assert!(failed.jobs[3].delivered.is_none());
    stop(&queue)
}

#[test]
#[ignore = "Real generic extraction cancellation; requires task-owned AMEOW_GENERIC_CANCEL_ROOT with the verified runtime cache"]
fn generic_native_cancel_settles_owned_extractor_without_delivery() -> Result<(), String> {
    let root = PathBuf::from(std::env::var("AMEOW_GENERIC_CANCEL_ROOT").map_err(|e| e.to_string())?);
    fs::create_dir_all(root.join("output")).map_err(|e| e.to_string())?;
    let queue = super::composition::download_coordinator(
        root.join("runtime"), root.join("settings.json"),
        Settings { download: Default::default(), encoding: Default::default(), quality: Quality::Saver, output_dir: root.join("output"), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default() },
    )?;
    let job = queue.submit("https://www.pinterest.com/pin/664281013778109217/".into())?;
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let view = queue.snapshot();
        if view.jobs[0].phase == JobPhase::Resolving { break; }
        if view.jobs[0].phase.terminal() || Instant::now() > deadline {
            queue.stop();
            return Err(format!("Native extraction did not start: {view:?}"));
        }
        thread::sleep(Duration::from_millis(25));
    }
    // Let the owned native extractor start; this sample is cancelled before media transfer.
    thread::sleep(Duration::from_millis(750));
    assert!(queue.cancel(job));
    let view = wait(&queue, |v| v.jobs[0].phase.terminal())?;
    fs::write(root.join("cancelled.json"), serde_json::to_vec_pretty(&view).unwrap()).map_err(|e| e.to_string())?;
    assert_eq!(view.jobs[0].phase, JobPhase::Cancelled);
    assert!(view.jobs[0].resources_released);
    assert_eq!(view.jobs[0].terminal_count, 1);
    assert_eq!(view.active_slots, 0);
    assert!(view.jobs[0].delivered.is_none());
    assert!(view.jobs[0].events.iter().any(|e| e.kind.contains("process-settled:") && e.kind.contains("root_pid: Some(")));
    assert_eq!(fs::read_dir(root.join("output")).map_err(|e| e.to_string())?.count(), 0);
    queue.stop();
    let stopped = wait(&queue, |v| v.stopped)?;
    fs::write(root.join("stopped.json"), serde_json::to_vec_pretty(&stopped).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn failed_job_has_one_terminal_releases_ownership_and_rejects_stale_cancel() -> Result<(), String> {
    let (root, queue, _) = setup(1)?;
    for n in 1..=2 {
        let job = queue.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        assert_eq!(job, n);
        let view = wait(&queue, |v| v.jobs.last().is_some_and(|j| j.phase.terminal()))?;
        let item = view.jobs.last().unwrap();
        assert_eq!(item.phase, JobPhase::Failure);
        assert_eq!(item.terminal_count, 1);
        assert!(item.resources_released);
        assert_eq!(view.active_slots, 0);
        assert!(item.events.iter().any(|e| e.kind == "attempt-joined-slot-release"));
        assert_eq!(fs::read_dir(root.path().join("runtime/jobs")).map_err(|e| e.to_string())?.count(), 0);
        assert!(!queue.cancel(job));
        assert!(!queue.cancel(job + 1));
    }
    stop(&queue)
}
