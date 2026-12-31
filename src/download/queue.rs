//! One logical download authority. Each Job has one engine execution and one settled terminal.
use super::{
    Coordinator, Phase, PreparedAttempt, Snapshot,
    adapter::DownloadServices,
    contract::IdentityAttestation,
    diagnostics::{self, Failure, FailureCode},
    lock,
    preparation::{
        ErrorCategory, PreparationFailure, PreparationPhase, PreparationSnapshot, PreparationStage,
        RuntimeComponent,
    },
    process_supervisor::{Control, ProcessObservation},
    request::{Accepted, DownloadIntent, Identity, Quality},
    runtime::RuntimeLease,
    settings::Settings,
};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::fs;
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const MAX_SLOTS: usize = 3;
#[cfg(test)]
#[path = "queue_cover_tests.rs"]
mod cover_tests;
#[path = "queue_control_recovery.rs"]
mod control_recovery;
pub use control_recovery::{CleanupRecovery, CleanupToken};
#[cfg(test)]
#[path = "queue_retry_tests.rs"]
mod short_link_retry_tests;
#[cfg(test)]
#[path = "queue_shortcut_tests.rs"]
mod shortcut_persistence_tests;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum JobPhase {
    Queued,
    Preparing,
    Resolving,
    Downloading,
    Validating,
    Publishing,
    Held,
    Inspected,
    Success,
    Partial,
    Failure,
    Cancelled,
}
const JOB_EVENT_LIMIT: usize = 96;

impl JobPhase {
    pub fn terminal(&self) -> bool {
        matches!(self, Self::Inspected | Self::Success | Self::Partial | Self::Failure | Self::Cancelled)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveredFile {
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub width:Option<u64>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub height:Option<u64>,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobEvent {
    pub timestamp_ms: u64,
    pub attempt: u32,
    pub kind: String,
    pub active_slots: usize,
    pub start_order: Option<u64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobSnapshot {
    #[serde(default)]
    pub inspect_only: bool,
    #[serde(default)]
    pub inspection: Option<super::inspection::Inspection>,
    #[serde(default)]
    pub engine: Option<super::contract::Downloader>,
    pub job_id: u64,
    pub revision: u64,
    pub attempt: u32,
    pub phase: JobPhase,
    pub accepted: Accepted,
    pub identity: Option<Identity>,
    pub title: String,
    pub message: String,
    pub failure: Option<Failure>,
    pub transfer_progress: Option<super::progress::TransferProgress>,
    #[serde(default)]
    pub cancellation_requested: bool,
    pub delivered: Option<DeliveredFile>,
    #[serde(default)]
    pub collection: Option<super::contract::CollectionState>,
    #[serde(default)]
    pub gallery_progress: Option<(usize, Option<usize>)>,
    #[serde(default)]
    pub owner_lost: bool,
    pub slot_owned: bool,
    pub resources_released: bool,
    pub start_order: Option<u64>,
    pub terminal_count: u32,
    pub events: Vec<JobEvent>,
}

#[cfg(all(test, windows))]
#[path = "../../tests/support/windows_process_fixture.rs"]
mod preparation_fixture;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settlement_latest_terminal_waits_for_outer_owner_and_releases_once() {
        let root = tempfile::tempdir().unwrap();
        let backend = DownloadCoordinator::update_test_queue(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into()).unwrap();
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job; state.snapshot.attempt = 1; state.snapshot.revision = 1;
            state.snapshot.phase = Phase::Downloading; state.snapshot.resources_released = false;
            state.publish();
        }
        let (finish, finishing) = std::sync::mpsc::channel();
        let (exit, exiting) = std::sync::mpsc::channel();
        let worker = runner.clone();
        let owner = thread::spawn(move || {
            finishing.recv_timeout(Duration::from_secs(2)).unwrap();
            super::super::terminal(&worker.state, job, 1, Phase::Success, "late valid terminal".into());
            exiting.recv_timeout(Duration::from_secs(2)).unwrap();
        });
        {
            let mut model = lock(&backend.shared.model); assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt { runner: runner.clone(), owner, seen_revision: 0, seen_settlements: 0 });
        }
        let dispatcher = backend.update_test_start_owner();
        assert!(settlement_wait(|| backend.snapshot().jobs[0].phase == JobPhase::Downloading));
        finish.send(()).unwrap();
        assert!(settlement_wait(|| runner.snapshot().phase == Phase::Success));
        let live = backend.snapshot();
        assert_eq!(live.active_slots, 1); assert_eq!(live.jobs[0].terminal_count, 0);
        assert!(!live.jobs[0].owner_lost);
        exit.send(()).unwrap();
        let settled = settlement_wait(|| backend.snapshot().jobs[0].phase == JobPhase::Success);
        backend.stop();
        let stopped = settlement_wait(|| backend.snapshot().stopped);
        backend.update_test_stop_owner(); dispatcher.join().unwrap();
        assert!(settled && stopped);
        let view = backend.snapshot();
        assert_eq!(view.active_slots, 0); assert_eq!(view.jobs[0].terminal_count, 1);
        assert!(view.jobs[0].resources_released && !view.jobs[0].owner_lost);
    }
    #[test]
    fn settlement_wrong_identity_or_missing_release_cannot_settle_even_with_full_history() {
        for mode in 0..4 {
            let root = tempfile::tempdir().unwrap();
            let backend = DownloadCoordinator::update_test_queue(root.path());
            let job = backend.submit("https://youtu.be/00000000001".into()).unwrap();
            let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
            {
                let mut state = lock(&runner.state);
                state.snapshot.job_id = if mode == 0 { job + 1 } else { job };
                state.snapshot.attempt = if mode == 1 { 2 } else { 1 };
                state.snapshot.revision = 1; state.snapshot.phase = Phase::Success;
                state.snapshot.resources_released = mode != 2; state.publish();
            }
            let owner = thread::spawn(move || { if mode == 3 { panic!("controlled unwind after synthetic terminal"); } });
            assert!(settlement_wait(|| owner.is_finished()));
            {
                let mut model = lock(&backend.shared.model); assert_eq!(model.launch(), Some(job));
                for _ in 0..100 { model.event(job, "synthetic-history"); }
                model.records.get_mut(&job).unwrap().running = Some(RunningAttempt { runner: runner.clone(), owner, seen_revision: 0, seen_settlements: 0 });
            }
            let dispatcher = backend.update_test_start_owner();
            let classified = settlement_wait(|| backend.snapshot().jobs[0].owner_lost);
            backend.stop(); backend.update_test_stop_owner(); dispatcher.join().unwrap();
            let view = backend.snapshot();
            assert!(classified); assert_eq!(view.active_slots, 1);
            assert!(!view.stopped && !view.jobs[0].resources_released);
            assert_eq!(view.jobs[0].terminal_count, 0); assert_eq!(view.jobs[0].events.len(), 96);
            assert!(view.jobs[0].events.iter().any(|event| event.kind == "unverified-owner-held"));
            let mut without_history = view.jobs[0].clone();
            without_history.events.clear();
            assert!(without_history.owner_lost, "diagnostics cannot decide owner liveness");
            assert!(Arc::ptr_eq(lock(&backend.shared.model).records[&job].unverified_owner.as_ref().unwrap(), &runner));
        }
    }
    #[test]
    fn settlement_workspace_old_retry_does_not_cross_barriers_or_spin() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = tempfile::tempdir().unwrap();
        let backend = DownloadCoordinator::update_test_queue(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into()).unwrap();
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let path = root.path().join("workspace"); fs::create_dir(&path).unwrap();
        let control = {
            let mut state = lock(&runner.state); state.snapshot.job_id = job; state.snapshot.attempt = 1;
            state.snapshot.phase = Phase::Held; state.snapshot.resources_released = false;
            state.snapshot.workspace = Some(path.clone()); state.publish(); state.control.clone()
        };
        control.retry_cleanup(); // The preceding barrier already consumed this signal.
        let (entered, reached) = std::sync::mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0)); let count = calls.clone(); let worker = runner.clone();
        let owner = thread::spawn(move || {
            super::super::settle_workspace(&worker.state, &control, job, 1, &path, |path| {
                let call = count.fetch_add(1, Ordering::SeqCst) + 1;
                if call <= 2 { entered.send(call).unwrap(); Err(std::io::Error::other("controlled barrier")) }
                else { fs::remove_dir_all(path) }
            });
            super::super::terminal(&worker.state, job, 1, Phase::Failure, "controlled completed cleanup".into());
        });
        {
            let mut model = lock(&backend.shared.model); assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt { runner, owner, seen_revision: 0, seen_settlements: 0 });
        }
        let dispatcher = backend.update_test_start_owner();
        assert_eq!(reached.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        assert!(reached.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1); assert_eq!(backend.snapshot().active_slots, 1);
        assert!(backend.retry_cleanup(job));
        assert_eq!(reached.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
        assert!(reached.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2); assert!(!backend.snapshot().jobs[0].resources_released);
        assert!(backend.retry_cleanup(job));
        let settled = settlement_wait(|| backend.snapshot().jobs[0].phase == JobPhase::Failure);
        backend.stop(); let stopped = settlement_wait(|| backend.snapshot().stopped);
        backend.update_test_stop_owner(); dispatcher.join().unwrap();
        assert!(settled && stopped); assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(backend.snapshot().jobs[0].terminal_count, 1);
        // Normal removal has no retry requirement.
        let clean = root.path().join("normal"); fs::create_dir(&clean).unwrap();
        let coordinator = Coordinator::with_services(composition::services(root.path().into()));
        super::super::settle_workspace(&coordinator.state, &Control::default(), 1, 1, &clean, |path| fs::remove_dir_all(path));
        assert!(!clean.exists());
    }
    fn settlement_wait(check: impl Fn() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(2);
        while !check() {
            if Instant::now() >= until { return false; }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }
    #[test]
    fn settlement_finished_owner_without_proof_is_retained_and_not_actionable() {
        for panic in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let backend = DownloadCoordinator::update_test_queue(root.path());
            let job = backend.submit("https://youtu.be/00000000001".into()).unwrap();
            let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
            {
                let mut state = lock(&runner.state);
                state.snapshot.job_id = job; state.snapshot.attempt = 1;
                state.snapshot.revision = 1; state.snapshot.phase = Phase::Downloading;
                state.snapshot.resources_released = false;
                let workspace = root.path().join("retained-workspace");
                fs::create_dir(&workspace).unwrap();
                fs::write(workspace.join("synthetic-evidence"), b"retained").unwrap();
                state.snapshot.workspace = Some(workspace);
                state.publish();
            }
            let owner = thread::spawn(move || { if panic { panic!("controlled finished owner without settlement"); } });
            assert!(settlement_wait(|| owner.is_finished()));
            {
                let mut model = lock(&backend.shared.model);
                assert_eq!(model.launch(), Some(job));
                model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                    runner: runner.clone(), owner, seen_revision: 0, seen_settlements: 0,
                });
            }
            let dispatch = backend.update_test_start_owner();
            let observed = settlement_wait(|| backend.snapshot().jobs[0].events.iter().any(|e| e.kind == "unverified-owner-held"));
            assert_eq!(backend.cancel_outcome(job), CancelOutcome::OwnerUnavailable);
            assert!(!backend.retry_cleanup(job));
            assert!(backend.retry(job).is_err());
            backend.stop();
            backend.update_test_stop_owner();
            dispatch.join().unwrap();
            let view = backend.snapshot();
            assert_eq!(view.active_slots, 1);
            assert!(view.stopping && !view.stopped);
            assert!(!view.jobs[0].resources_released);
            assert_eq!(view.jobs[0].terminal_count, 0);
            assert_eq!(fs::read(runner.snapshot().workspace.as_ref().unwrap().join("synthetic-evidence")).unwrap(), b"retained");
            println!("controlled owner panic={panic} classified={observed} slots={} terminal={} released={}", view.active_slots, view.jobs[0].terminal_count, view.jobs[0].resources_released);
            assert!(observed, "real dispatcher did not classify the finished unverified owner");
            assert_eq!(view.jobs[0].phase, JobPhase::Held);
            assert_eq!(view.jobs[0].events.iter().filter(|e| e.kind == "unverified-owner-held").count(), 1);
        }
    }
    #[test]
    fn settlement_workspace_single_retry_during_removal_advances() {
        let root = tempfile::tempdir().unwrap();
        let backend = DownloadCoordinator::update_test_queue(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into()).unwrap();
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let path = root.path().join("workspace"); fs::create_dir(&path).unwrap();
        let control = {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job; state.snapshot.attempt = 1; state.snapshot.revision = 1;
            state.snapshot.phase = Phase::Held; state.snapshot.resources_released = false;
            state.publish(); state.control.clone()
        };
        let (entered, at_remove) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (done, result) = std::sync::mpsc::channel();
        let worker = runner.clone(); let cleanup_control = control.clone();
        let owner = thread::spawn(move || {
            let mut calls = 0;
            super::super::settle_workspace(&worker.state, &cleanup_control, job, 1, &path, |path| {
                calls += 1;
                if calls == 1 {
                    entered.send(()).unwrap(); wait.recv_timeout(Duration::from_secs(2)).unwrap();
                    Err(std::io::Error::other("controlled removal failure"))
                } else { fs::remove_dir_all(path) }
            });
            done.send(calls).unwrap();
            super::super::terminal(&worker.state, job, 1, Phase::Failure, "controlled workspace removed".into());
        });
        {
            let mut model = lock(&backend.shared.model); assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt { runner, owner, seen_revision: 0, seen_settlements: 0 });
        }
        let dispatcher = backend.update_test_start_owner();
        at_remove.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(settlement_wait(|| backend.snapshot().jobs[0].phase == JobPhase::Held));
        assert!(backend.retry_cleanup(job));
        release.send(()).unwrap();
        let first = result.recv_timeout(Duration::from_millis(250));
        if first.is_err() { control.retry_cleanup(); }
        let calls = first.as_ref().copied().unwrap_or_else(|_| result.recv_timeout(Duration::from_secs(2)).unwrap());
        let settled = settlement_wait(|| backend.snapshot().jobs[0].phase == JobPhase::Failure);
        backend.stop(); let stopped = settlement_wait(|| backend.snapshot().stopped);
        backend.update_test_stop_owner(); dispatcher.join().unwrap();
        assert!(settled && stopped);
        assert_eq!(backend.snapshot().jobs[0].terminal_count, 1);
        println!("single retry received during remove advanced={} calls={calls}", first.is_ok());
        assert!(first.is_ok(), "one accepted cleanup retry was swallowed");
        assert_eq!(calls, 2);
    }

    #[test]
    fn waiting_and_drain_publish_each_transition_once() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let before = backend.shared_snapshot();
        {
            let mut model = lock(&backend.shared.model);
            for _ in 0..100 {
                assert!(model.select_available(&backend.shared, None).is_none());
                assert_eq!(model.revision, before.revision + 1);
                assert_eq!(model.records[&job].view.revision, before.jobs[0].revision + 1);
            }
            backend.shared.publish(&model);
        }
        let waiting = backend.shared_snapshot();
        assert!(!backend.drain_for_app_update());
        let draining = backend.shared_snapshot();
        assert!(draining.app_update_draining);
        assert_eq!(draining.revision, waiting.revision + 1);
        assert!(!backend.drain_for_app_update());
        assert!(Arc::ptr_eq(&draining, &backend.shared_snapshot()));
        Ok(())
    }

    #[test]
    fn shared_snapshot_reuses_publication_and_preserves_prior_jobs() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let before = backend.shared_snapshot();
        for _ in 0..100 {
            assert!(backend.shared.poll_attempts().is_empty());
            assert!(Arc::ptr_eq(&before, &backend.shared_snapshot()));
        }
        assert!(backend.submit("".into()).is_err());
        assert_eq!(backend.shared_snapshot().jobs.len(), 1);
        backend.submit("https://youtu.be/00000000002".into())?;
        let after = backend.shared_snapshot();
        assert!(after.revision > before.revision);
        assert_eq!(before.jobs.len(), 1);
        assert_eq!(before.jobs[0].job_id, job);
        assert_eq!(after.jobs.len(), 2);
        Ok(())
    }

    #[test]
    fn download_preferences_control_fifo_admission_and_preserve_owners_when_lowered() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let preferences = super::super::settings::DownloadPreferences { concurrent_downloads: 6,
            connections_per_task: 8, bandwidth_limit_bytes_per_second: Some(500_000) };
        let saved = backend.save_download_preferences(preferences)?;
        assert_eq!(saved.download, preferences);
        let jobs = (1..=6).map(|n| backend.submit(format!("https://youtu.be/{n:011}"))).collect::<Result<Vec<_>, _>>()?;
        {
            let mut model = lock(&backend.shared.model);
            for job in &jobs { assert_eq!(model.launch(), Some(*job)); }
            assert_eq!(model.launch(), None);
        }
        backend.save_download_preferences(super::super::settings::DownloadPreferences { concurrent_downloads: 1, ..preferences })?;
        let next = backend.submit("https://youtu.be/00000000007".into())?;
        let mut model = lock(&backend.shared.model);
        assert_eq!(model.active(), 6);
        assert_eq!(model.launch(), None, "lowering never cancels active owners or starts more");
        for job in jobs { model.records.get_mut(&job).unwrap().view.slot_owned = false; }
        assert_eq!(model.launch(), Some(next));
        assert_eq!(Settings::load(&backend.shared.settings_path, saved)?.download.concurrent_downloads, 1);
        Ok(())
    }
    #[test]
    fn invalid_download_preferences_do_not_publish_or_replace_saved_settings() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let saved = backend.save_download_preferences(Default::default())?;
        let before = fs::read(&backend.shared.settings_path).unwrap();
        for invalid in [
            super::super::settings::DownloadPreferences { concurrent_downloads: 0, ..Default::default() },
            super::super::settings::DownloadPreferences { connections_per_task: 3, ..Default::default() },
            super::super::settings::DownloadPreferences { bandwidth_limit_bytes_per_second: Some(0), ..Default::default() },
        ] {
            assert!(backend.save_download_preferences(invalid).is_err());
            assert_eq!(backend.snapshot().settings, saved);
            assert_eq!(fs::read(&backend.shared.settings_path).unwrap(), before);
        }
        Ok(())
    }
    #[test]
    fn encoding_is_frozen_on_acceptance_and_preference_save_uses_existing_owner() -> Result<(), String> {
        use crate::download::encoding::EncodingPreference;
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let initial = backend.snapshot().settings;
        backend.save_settings(Settings { encoding: EncodingPreference::Hardware, ..initial.clone() })?;
        let first = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        backend.save_settings(Settings { encoding: EncodingPreference::Cpu, ..initial })?;
        let second = backend.submit("https://youtu.be/dQw4w9WgXcQ".into())?;
        let snapshot = backend.snapshot();
        assert_eq!(snapshot.jobs.iter().find(|job| job.job_id == first).unwrap().accepted.intent.encoding, EncodingPreference::Hardware);
        assert_eq!(snapshot.jobs.iter().find(|job| job.job_id == second).unwrap().accepted.intent.encoding, EncodingPreference::Cpu);
        assert_eq!(Settings::load(&backend.shared.settings_path, snapshot.settings.clone())?.encoding, EncodingPreference::Cpu);
        Ok(())
    }
    use crate::download::{
        adapters::yt_dlp::{diagnostics as native_diagnostics, identity as native_identity},
        composition,
        runtime::RuntimeManager,
    };
    use serde_json::{Value, json};
    trait NativeFixture {
        fn identity(&self, metadata: &Value) -> Result<Identity, String>;
    }
    impl NativeFixture for Accepted {
        fn identity(&self, metadata: &Value) -> Result<Identity, String> {
            native_identity::attest(self, metadata)
        }
    }
    fn admit_fixture(
        shared: &Shared,
        job: u64,
        identity: &Identity,
        metadata: &Value,
    ) -> Result<(), String> {
        let accepted = lock(&shared.model).records[&job].view.accepted.clone();
        let mut proof = native_identity::proof(&accepted, metadata)?;
        proof.identity = identity.clone();
        admit_identity(shared, job, &proof)
    }
    use std::time::Instant;
    #[cfg(windows)]
    struct ReadinessFixture {
        requirements: super::super::runtime::TrustedRuntimeRequirements,
        inner: super::super::neutral_tests::DataAdapter,
    }
    #[cfg(windows)]
    impl super::super::adapter::DownloaderAdapter for ReadinessFixture {
        fn kind(&self) -> super::super::contract::MediaKind { super::super::contract::MediaKind::Data }
        fn requirements(&self) -> &super::super::runtime::TrustedRuntimeRequirements { &self.requirements }
        fn requirements_for(&self, accepted: &Accepted, _: bool) -> super::super::runtime::TrustedRuntimeRequirements {
            self.requirements.subset(&[if accepted.intent.url.contains("waiting") { "deno.exe" } else { "ffprobe.exe" }])
        }
        fn execute(&self, request: &super::super::contract::ExecutionRequest, context: &super::super::adapter::ExecutionContext<'_>) -> super::super::contract::AdapterResult {
            super::super::adapter::DownloaderAdapter::execute(&self.inner, request, context)
        }
        fn evidence_files(&self) -> &[(&str, u64)] { &[] }
    }
    #[cfg(windows)]
    #[test]
    fn missing_gallery_does_not_block_ready_job_and_original_waiter_resumes_with_frozen_intent() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        let root = tempfile::tempdir().unwrap();
        let mut backend = fake_backend(root.path());
        let all = TrustedRuntimeRequirements::compiled(&[("ffprobe.exe", &["-version"]), ("deno.exe", &["--version"])], &[]);
        Arc::get_mut(&mut backend.shared).unwrap().services.adapter = Arc::new(ReadinessFixture {
            requirements: all,
            inner: super::super::neutral_tests::DataAdapter { requirements: TrustedRuntimeRequirements::empty(), mode: Arc::new(std::sync::atomic::AtomicU8::new(0)) },
        });
        Arc::get_mut(&mut backend.shared).unwrap().services.verifiers = Arc::new(super::super::verification::VerifierRegistry::data());
        lock(&backend.shared.model).preparation_requested = false;
        let first = backend.submit("https://example.com/waiting".into())?;
        let frozen = backend.snapshot().jobs[0].accepted.intent.clone();
        let second = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("video-runtime"), &["ffprobe.exe"]));
        let shared = backend.shared.clone(); let owner = thread::spawn(move || dispatch(shared));
        let ready = wait_until(&backend, |s| s.jobs.iter().any(|j| j.job_id == second && j.phase == JobPhase::Success))?;
        assert_eq!(ready.jobs[0].job_id, first);
        assert_eq!(ready.jobs[0].attempt, 0);
        assert!(!ready.jobs[0].slot_owned);
        assert_eq!(ready.jobs[0].terminal_count, 0);
        assert!(ready.jobs[1].delivered.as_ref().is_some_and(|f| f.bytes > 0));
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("gallery-runtime"), &["deno.exe"]));
        let completed = wait_until(&backend, |s| s.jobs.iter().any(|j| j.job_id == first && j.phase == JobPhase::Success))?;
        let row = completed.jobs.iter().find(|j| j.job_id == first).unwrap();
        assert_eq!(row.attempt, 1); assert_eq!(row.terminal_count, 1);
        assert_eq!(row.accepted.intent.quality, frozen.quality);
        assert_eq!(row.accepted.intent.output_dir, frozen.output_dir);
        assert_eq!(row.accepted.intent.url, frozen.url);
        backend.stop(); wait_until(&backend, |s| s.stopped)?;
        owner.join().map_err(|_| "dispatcher panic")?;
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn cancelled_inspection_cannot_lend_its_runtime_to_a_download() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let inspection = backend.inspect("https://youtu.be/00000000001".into(), Quality::Saver)?;
        let download = backend.submit("https://youtu.be/00000000002".into())?;
        assert!(backend.cancel(inspection));
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("partial"), &["yt-dlp.exe"]));
        let mut model = lock(&backend.shared.model);
        assert!(model.select_available(&backend.shared, None).is_none());
        assert_eq!(model.records[&download].view.attempt, 0);
        assert_eq!(model.active(), 0);
        Ok(())
    }

    #[cfg(windows)]
    fn cancelled_ready_and_missing_component(cancel_first: bool) -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        let root = tempfile::tempdir().unwrap();
        let mut backend = fake_backend(root.path());
        let shared = Arc::get_mut(&mut backend.shared).unwrap();
        shared.services.adapter = Arc::new(ReadinessFixture {
            requirements: TrustedRuntimeRequirements::compiled(&[("ffprobe.exe", &["-version"]), ("deno.exe", &["--version"])], &[]),
            inner: super::super::neutral_tests::DataAdapter {
                requirements: TrustedRuntimeRequirements::empty(),
                mode: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            },
        });
        shared.services.verifiers = Arc::new(super::super::verification::VerifierRegistry::data());
        lock(&shared.model).preparation_requested = false;
        let video_url = "https://youtu.be/jNQXAC9IVRw";
        let gallery_url = "https://example.com/waiting";
        let (video, gallery) = if cancel_first {
            (backend.submit(video_url.into())?, backend.submit(gallery_url.into())?)
        } else {
            let gallery = backend.submit(gallery_url.into())?;
            (backend.submit(video_url.into())?, gallery)
        };
        assert!(backend.cancel(video));
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("video"), &["ffprobe.exe"]));
        let owner = backend.update_test_start_owner();
        let result = (|| -> Result<(), String> {
            let observed = wait_until(&backend, |snapshot| snapshot.jobs.iter().any(|row| {
                row.job_id == gallery && (row.slot_owned || row.phase == JobPhase::Preparing)
            }))?;
            let waiting = observed.jobs.iter().find(|row| row.job_id == gallery).unwrap();
            if waiting.slot_owned || waiting.attempt != 0 {
                return Err(format!("Missing component consumed a slot: {:?}, attempt {}", waiting.phase, waiting.attempt));
            }
            publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("gallery"), &["deno.exe"]));
            let completed = wait_until(&backend, |snapshot| snapshot.jobs.iter().all(|row| row.phase.terminal()))?;
            let done = completed.jobs.iter().find(|row| row.job_id == gallery).unwrap();
            assert_eq!(done.phase, JobPhase::Success);
            assert_eq!((done.attempt, done.terminal_count), (1, 1));
            assert!(done.resources_released && !done.slot_owned);
            let cancelled = completed.jobs.iter().find(|row| row.job_id == video).unwrap();
            assert_eq!((cancelled.phase.clone(), cancelled.attempt), (JobPhase::Cancelled, 0));
            backend.stop();
            assert_eq!(wait_until(&backend, |snapshot| snapshot.stopped)?.active_slots, 0);
            Ok(())
        })();
        backend.update_test_stop_owner();
        owner.join().map_err(|_| "dispatcher panic")?;
        result
    }

    #[cfg(windows)]
    #[test]
    fn cancelled_ready_before_waiting_job_preserves_the_slot() -> Result<(), String> {
        cancelled_ready_and_missing_component(true)
    }

    #[cfg(windows)]
    #[test]
    fn cancelled_ready_after_waiting_job_preserves_the_slot() -> Result<(), String> {
        cancelled_ready_and_missing_component(false)
    }

    #[cfg(windows)]
    #[test]
    fn failed_preparation_survives_rescans_and_lease_loss_without_blocking_ready_jobs() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        let root = tempfile::tempdir().unwrap();
        let mut backend = fake_backend(root.path());
        Arc::get_mut(&mut backend.shared).unwrap().services.adapter = Arc::new(ReadinessFixture {
            requirements: TrustedRuntimeRequirements::compiled(&[("ffprobe.exe", &["-version"]), ("deno.exe", &["--version"])], &[]),
            inner: super::super::neutral_tests::DataAdapter {
                requirements: TrustedRuntimeRequirements::empty(),
                mode: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            },
        });
        let first = backend.submit("https://example.com/waiting".into())?;
        let ready = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let lease = RuntimeManager::fixture_lease(&root.path().join("partial"), &["ffprobe.exe"]);
        publish_available(&backend.shared, lease.clone());
        {
            let mut model = lock(&backend.shared.model);
            model.preparation_requested = false;
            let failure = PreparationFailure::new(RuntimeComponent::Deno, PreparationStage::Acquire, ErrorCategory::Timeout);
            model.preparation.observe(PreparationPhase::Failed, Some(failure.component), failure.stage, 0, None, Some(failure));
        }
        let late = backend.submit("https://example.com/waiting-late".into())?;
        {
            let mut model = lock(&backend.shared.model);
            let expected = model.records[&late].view.message.clone();
            assert!(expected.contains("Deno") && expected.contains("timeout") && expected.contains("manual preparation Retry"));
            let revision = model.revision;
            let first_rev = model.records[&first].view.revision;
            let late_rev = model.records[&late].view.revision;
            for _ in 0..3 {
                let selected = model.select_available(&backend.shared, None).unwrap();
                assert_eq!(selected.job, ready);
                assert_eq!(model.records[&late].view.message, expected);
                assert_eq!(model.records[&first].view.message, expected);
                assert_eq!(model.records[&first].view.revision, first_rev + 1);
                assert_eq!(model.records[&late].view.revision, late_rev);
                assert_eq!(model.revision, revision + 1);
            }
            let selected = model.select_available(&backend.shared, None).unwrap();
            let ready_rev = model.records[&ready].view.revision;
            lease.revoke_test_identity();
            assert!(model.claim_available(selected).is_none());
            assert_eq!(model.records[&ready].view.message, expected);
            assert_eq!(model.records[&ready].view.revision, ready_rev + 1);
            assert!(model.select_available(&backend.shared, None).is_none());
            assert_eq!(model.revision, revision + 2);
            assert_eq!(model.active(), 0);
        }
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("replacement"), &["ffprobe.exe"]));
        let mut model = lock(&backend.shared.model);
        let selected = model.select_available(&backend.shared, None).unwrap();
        assert_eq!(model.claim_available(selected).unwrap().job, ready);
        assert_eq!(model.records[&ready].view.phase, JobPhase::Resolving);
        assert!(!model.records[&ready].view.message.contains("Retry"));
        assert_eq!(model.ready, [first, late]);
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn full_slots_do_not_reorder_waiters_and_next_runnable_keeps_fifo_place() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let mut backend = fake_backend(root.path());
        let all = super::super::runtime::TrustedRuntimeRequirements::compiled(&[("ffprobe.exe", &["-version"]), ("deno.exe", &["--version"])], &[]);
        Arc::get_mut(&mut backend.shared).unwrap().services.adapter = Arc::new(ReadinessFixture {
            requirements: all, inner: super::super::neutral_tests::DataAdapter {
                requirements: super::super::runtime::TrustedRuntimeRequirements::empty(), mode: Arc::new(std::sync::atomic::AtomicU8::new(0)) },
        });
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("video"), &["ffprobe.exe"]));
        let first = backend.submit("https://example.com/waiting".into())?;
        let second = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let mut model = lock(&backend.shared.model);
        let selected = model.select_available(&backend.shared, None);
        assert_eq!(selected.and_then(|selected| model.claim_available(selected)).map(|selected| selected.job), Some(second));
        assert_eq!(model.ready.front(), Some(&first));
        for n in 1..MAX_SLOTS { let id = model.accept(accepted(root.path(), n as u64 + 10)?, None)?; model.records.get_mut(&id).unwrap().view.slot_owned = true; }
        let queue = model.ready.clone();
        assert_eq!(model.select_available(&backend.shared, None).map(|selected| selected.job), None);
        assert_eq!(model.ready, queue);
        Ok(())
    }
    #[cfg(windows)]
    fn prestart_identity_loss_preserves_waiting_job() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        let root = tempfile::tempdir().unwrap();
        let mut backend = fake_backend(root.path());
        let shared = Arc::get_mut(&mut backend.shared).unwrap();
        shared.services.adapter = Arc::new(ReadinessFixture {
            requirements: TrustedRuntimeRequirements::compiled(&[("ffprobe.exe", &["-version"]), ("deno.exe", &["--version"])], &[]),
            inner: super::super::neutral_tests::DataAdapter {
                requirements: TrustedRuntimeRequirements::empty(), mode: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            },
        });
        shared.services.verifiers = Arc::new(super::super::verification::VerifierRegistry::data());
        lock(&shared.model).preparation_requested = false;
        let first = backend.submit("https://example.com/waiting".into())?;
        let second = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let third = backend.submit("https://youtu.be/00000000003".into())?;
        let lease = RuntimeManager::fixture_lease(&root.path().join("revoked"), &["ffprobe.exe"]);
        publish_available(&backend.shared, lease.clone());
        let expected_attempt = 1;
        {
            let mut model = lock(&backend.shared.model);

            let before = model.records[&second].view.clone();
            let queue = model.ready.clone();
            let next_start = model.next_start;
            let selected = model.select_available(&backend.shared, None).ok_or("Missing ready job")?;
            assert_eq!(selected.job, second);
            lease.revoke_test_identity();
            let revision = model.revision;
            assert!(model.claim_available(selected).is_none());
            assert_eq!(model.revision, revision + 1);
            assert_eq!(model.records[&second].view.revision, before.revision + 1);
            let record = &model.records[&second];
            assert_eq!(record.view.phase, JobPhase::Preparing);
            assert_eq!(record.view.attempt, before.attempt);
            assert_eq!(record.view.resources_released, before.resources_released);
            assert_eq!(record.view.start_order, before.start_order);
            assert_eq!(record.view.terminal_count, before.terminal_count);
            assert_eq!(record.view.events.len(), before.events.len());

            assert!(!record.view.slot_owned && record.running.is_none());
            assert_eq!(model.ready, queue);
            assert_eq!(model.next_start, next_start);
            assert_eq!(model.active(), 0);
            assert!(model.select_available(&backend.shared, None).is_none());
            refresh_available(&backend.shared, &mut model);
            assert!(lock(&backend.shared.available).is_empty());
        }
        publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("replacement"), &["ffprobe.exe"]));
        let owner = backend.update_test_start_owner();
        let result = (|| -> Result<(), String> {
            let done = wait_until(&backend, |snapshot| [second, third].iter().all(|job|
                snapshot.jobs.iter().any(|row| row.job_id == *job && row.phase == JobPhase::Success)))?;
            let second_row = done.jobs.iter().find(|row| row.job_id == second).unwrap();
            let third_row = done.jobs.iter().find(|row| row.job_id == third).unwrap();
            assert_eq!(second_row.attempt, expected_attempt);
            assert_eq!(second_row.terminal_count, 1);
            assert_eq!(second_row.events.iter().filter(|event| event.kind == "slot-start").count(), 1);
            assert!(second_row.start_order < third_row.start_order);
            let waiting = done.jobs.iter().find(|row| row.job_id == first).unwrap();
            assert_eq!((waiting.attempt, waiting.terminal_count, waiting.slot_owned), (0, 0, false));

            publish_available(&backend.shared, RuntimeManager::fixture_lease(&root.path().join("gallery"), &["deno.exe"]));
            wait_until(&backend, |snapshot| snapshot.jobs.iter().all(|row| row.phase == JobPhase::Success))?;
            backend.stop();
            wait_until(&backend, |snapshot| snapshot.stopped)?;
            Ok(())
        })();
        backend.update_test_stop_owner();
        owner.join().map_err(|_| "dispatcher panic")?;
        result
    }
    #[cfg(windows)]
    #[test]
    fn prestart_identity_loss_preserves_fifo_and_first_attempt_until_components_return() -> Result<(), String> {
        prestart_identity_loss_preserves_waiting_job()
    }
    #[cfg(windows)]
    #[test]
    #[ignore="requires owned public runtime, synthetic media and verified offline Extractor; no internet"]
    fn managed_anonymous_gap_queue_delivers_with_real_component_and_unknown_never_fetches()->Result<(),String>{converge_delivery_case(None,false)}
    #[cfg(windows)]
    #[test]
    #[ignore="explicit verified runtime/component and self-made media; owned HTTP only"]
    fn converge_current_pages_and_real_native_format_transfer()->Result<(),String>{
        use super::super::work_identity::WorkSite;
        converge_delivery_case(Some(WorkSite::Douyin),false)?;
        converge_delivery_case(Some(WorkSite::Xiaohongshu),false)?;
        converge_delivery_case(Some(WorkSite::Weibo),false)?;
        converge_delivery_case(None,true)
    }
    #[test]
    fn converge_old_preferences_and_preparation_history_are_preserved_without_retired_activation()->Result<(),String>{
        let root=tempfile::tempdir().unwrap();let backend=DownloadCoordinator::update_test_queue(root.path());
        lock(&backend.shared.model).preparation_requested=false;
        let preferences=backend.shared.settings_path.with_extension("downloaders.json");
        let old=b"unrecognized legacy downloader preference; retain bytes";fs::write(&preferences,old).unwrap();
        fs::create_dir_all(&backend.shared.manager.root).unwrap();
        let mut event=PreparationSnapshot::default();
        event.observe(PreparationPhase::Failed,Some(RuntimeComponent::GalleryDl),PreparationStage::Probe,0,None,None);
        let history=serde_json::to_vec(&event.history).unwrap();let path=backend.shared.manager.root.join("preparation-history.json");fs::write(&path,&history).unwrap();
        let owner=backend.update_test_start_owner();
        let loaded=wait_until(&backend,|snapshot|snapshot.preparation.history.iter().any(|row|row.component==Some(RuntimeComponent::GalleryDl)));
        assert!(backend.request_downloader_operation(super::super::contract::Downloader::GalleryDl,None).is_err());
        backend.stop();let stopped=wait_until(&backend,|snapshot|snapshot.stopped);owner.join().map_err(|_|"owned history dispatcher")?;loaded?;stopped?;
        assert_eq!(fs::read(&preferences).unwrap(),old);assert!(!preferences.with_extension("invalid").exists());assert_eq!(fs::read(path).unwrap(),history);
        assert!(backend.snapshot().jobs.is_empty());Ok(())
    }
    #[cfg(windows)]
    mod hop_tests;
    #[cfg(windows)]
    mod skip_tests;

    #[cfg(windows)]
    mod session_page_tests;

    #[cfg(windows)]
    fn managed_queue_fixture(authorized: bool) -> Result<(tempfile::TempDir, DownloadCoordinator, tempfile::TempDir, Arc<RuntimeLease>, Arc<RuntimeLease>), String> {
        managed_queue_with_component(authorized, true)
    }
    #[cfg(windows)]
    fn managed_queue_with_component(authorized: bool, installed: bool) -> Result<(tempfile::TempDir, DownloadCoordinator, tempfile::TempDir, Arc<RuntimeLease>, Arc<RuntimeLease>), String> {
        let (tools,mut lease)=super::super::adapters::yt_dlp::route_tests::dispatch_fixture()?;
        let root=tempfile::tempdir().unwrap();let mut backend=DownloadCoordinator::update_test_queue(root.path());
        {let shared=Arc::get_mut(&mut backend.shared).unwrap();shared.services.runtime=shared.manager.clone();}
        let requirements=backend.shared.services.adapter.requirements().subset(&["yt-dlp.exe","ffmpeg.exe","ffprobe.exe"]);
        let manager=RuntimeManager::new(std::env::var_os("AMEOW_RUNTIME_TEST_ROOT").ok_or("owned runtime required")?.into());
        let verified=manager.prepare_cached_observed(&requirements,&Control::default(),Arc::new(|_|{}),|_|{}).map_err(|_|"cache validation")?.ok_or("no verified tools")?;
        fs::write(tools.path().join("managed-real-ytdlp.txt"),verified.file("yt-dlp.exe")?.to_string_lossy().as_bytes()).unwrap();
        let files=&mut Arc::get_mut(&mut lease).unwrap().files;files.remove("aria2c.exe");for name in ["ffmpeg.exe","ffprobe.exe"]{files.insert(name.into(),verified.file(name)?);}
        if installed { provision_fixture_component(&backend)?; }
        if authorized {
            let store=crate::browser_sessions::Store::new(&backend.shared.manager.root);
            store.apply(crate::browser_sessions::Operation::Authorize{site:"xiaohongshu.com".into(),source_id:"a".repeat(32),source_name:"Owned synthetic".into(),grant_id:"b".repeat(32),replaces:None,cookies:vec![crate::browser_sessions::Cookie{domain:".xiaohongshu.com".into(),path:"/".into(),name:"fixture_secret".into(),value:"OWNED_SYNTHETIC_ONLY".into(),secure:false,http_only:true,host_only:false,expires:None}],skipped_partitioned:0})?;
        }
        Ok((root,backend,tools,lease,verified))
    }
    #[cfg(windows)]
    fn provision_fixture_component(backend: &DownloadCoordinator) -> Result<(), String> {
        backend.provision_local_extractor(std::path::Path::new(&std::env::var_os("AMEOW_TEST_EXTRACTOR").ok_or("component input required")?),&std::env::var("AMEOW_TEST_EXTRACTOR_SHA256").map_err(|_|"component hash")?)
    }
    #[cfg(windows)]
    fn converge_delivery_case(page_site:Option<super::super::work_identity::WorkSite>,comparison:bool)->Result<(),String>{
        converge_delivery(page_site, comparison, false)
    }
    #[cfg(windows)]
    #[test]
    #[ignore="requires verified offline Extractor, runtime and synthetic local media"]
    fn douyin_first_order_resumes_once_after_component_becomes_ready() -> Result<(),String> {
        converge_delivery(Some(super::super::work_identity::WorkSite::Douyin), false, true)
    }
    #[cfg(windows)]
    fn converge_delivery(page_site:Option<super::super::work_identity::WorkSite>,comparison:bool, cold:bool)->Result<(),String>{
        use std::{io::{Read,Write},net::TcpListener,sync::atomic::{AtomicBool,Ordering}};
        const WORK:&str="http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4";
        let media_url:&str=match page_site{Some(super::super::work_identity::WorkSite::Douyin)=>"http://v3.douyinvod.com/managed-owned-fixture.mp4",Some(super::super::work_identity::WorkSite::Weibo)=>"http://video.weibocdn.com/managed-owned-fixture.mp4",_=>"http://v.xhscdn.com/managed-owned-fixture.mp4"};
        let listener=TcpListener::bind("127.0.0.1:0").map_err(|_|"fixture bind")?;listener.set_nonblocking(true).unwrap();let address=listener.local_addr().unwrap();
        let stopped=Arc::new(AtomicBool::new(false));let stopping=stopped.clone();let stats=Arc::new(Mutex::new((0usize,0usize,false)));let seen=stats.clone();
        let bytes=fs::read(std::env::var_os("AMEOW_TEST_MEDIA").ok_or("synthetic source required")?).map_err(|_|"fixture read")?;
        let document=serde_json::json!({"note":{"noteDetailMap":{"68614ad6000000000b01f1a4":{"note":{"noteId":"68614ad6000000000b01f1a4","type":"video","video":{"media":{"stream":{"h264":[{"masterUrl":media_url,"width":1280,"height":720,"audioCodec":"aac"}]}}}}}}}}).to_string().into_bytes();
        let current_document=document.clone();
        let server=thread::spawn(move||{
            while !stopping.load(Ordering::Acquire){
                match listener.accept(){Ok((mut socket,_))=>{socket.set_nonblocking(false).unwrap();socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();let mut header=Vec::new();while !header.ends_with(b"\r\n\r\n") && header.len()<16384{let mut one=[0];if socket.read(&mut one).unwrap_or(0)==0{break;}header.push(one[0]);}
                    let text=String::from_utf8_lossy(&header);let lower=text.to_ascii_lowercase();let page=text.lines().next().is_some_and(|line|line.starts_with(&format!("GET {WORK} ")));let media=text.lines().next().is_some_and(|line|line.starts_with(&format!("GET {media_url} ")));
                    {let mut stats=lock(&seen);stats.0+=usize::from(page);stats.1+=usize::from(media);stats.2|=lower.contains("cookie:")||lower.contains("authorization:");}
                    let body=if page{document.as_slice()}else if media{bytes.as_slice()}else{b""};let mime=if page{"application/json"}else{"video/mp4"};let status=if page||media{"200 OK"}else{"400 Bad Request"};
                    let head=format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len());let _=socket.write_all(head.as_bytes());let _=socket.write_all(body);
                },Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(5)),Err(_)=>break}
            }
        });
        struct OwnedProxy(Arc<AtomicBool>,Option<std::thread::JoinHandle<()>>);
        impl Drop for OwnedProxy{fn drop(&mut self){self.0.store(true,Ordering::Release);if let Some(owner)=self.1.take(){let _=owner.join();}}}
        let proxy_owner=OwnedProxy(stopped.clone(),Some(server));
        let route=super::super::network::test_support::managed_fixture(vec![WORK.into(),format!("{WORK}?case=unknown"),media_url.into(),"http://comparison.example.org/video".into(),"https://www.douyin.com/video/7722326767524023579".into()],format!("http://{address}"));
        let (root,backend,tools,lease,verified)=managed_queue_with_component(page_site.is_some() || comparison, !cold)?;
        let requirements=backend.shared.services.adapter.requirements().subset(&["yt-dlp.exe","ffmpeg.exe","ffprobe.exe"]);
        let site=page_site.unwrap_or(super::super::work_identity::WorkSite::Xiaohongshu);
        let is_douyin=site==super::super::work_identity::WorkSite::Douyin;
        let is_weibo=site==super::super::work_identity::WorkSite::Weibo;
        let work_id=if cold{"7722326767524023579"}else if is_douyin{"7000000000000000001"}else if is_weibo{"5000000000000001"}else{"68614ad6000000000b01f1a4"};
        let url=if is_douyin{format!("https://www.douyin.com/video/{work_id}")}else if is_weibo{format!("https://weibo.com/detail/{work_id}")}else{format!("https://www.xiaohongshu.com/explore/{work_id}")};
        let body=if is_douyin{serde_json::json!({"aweme_detail":{"aweme_id":work_id,"video":{"width":1280,"height":720,"play_addr":{"url_list":[media_url]},"has_audio":true}}}).to_string()}else if is_weibo{serde_json::json!({"idstr":work_id,"mid":work_id,"page_info":{"type":"video","object_type":"video","media_info":{"playback_list":[{"play_info":{"url":media_url,"width":1280,"height":720,"video_codec":"h264","audio_codec":"aac"}}]}}}).to_string()}else{String::from_utf8(current_document).unwrap()};
        // This owned fixture exercises supplemental parsing, so use real projection shapes.
        let document_url=if cold {url.clone()} else if is_douyin {format!("https://www.douyin.com/jingxuan?modal_id={work_id}")}
            else if is_weibo {"https://weibo.com/".into()} else {"https://www.xiaohongshu.com/explore".into()};
        let wire=super::super::current_page::CaptureWire{site,work_id:work_id.into(),tab_id:1,document_id:"owned-converge-fixture".into(),page_epoch:1,url,document_url,body};
        if comparison {
            let(_,page)=super::super::current_page::CurrentPageContext::validate(wire.clone())?;
            page.attach_component(backend.shared.manager.extractor()?);
            let discovered=super::super::adapters::current_page::discover(&page,tools.path(),requirements.environment(tools.path())?,&Control::default(),Arc::new(|_|{}))?;
            fs::write(tools.path().join("managed-map.json"),serde_json::to_vec(&discovered.comparison_metadata("http://comparison.example.org/video")).unwrap()).unwrap();
        }
        publish_available(&backend.shared,lease);
        let query = page_site.is_none() && !comparison;
        if query {
            let before = backend.snapshot();
            let summary = backend.quality_options(WORK.into(), None, &Control::default())?;
            assert_eq!(summary.levels.iter().map(|level| level.short_edge).collect::<Vec<_>>(), [720]);
            assert_eq!(backend.snapshot().revision, before.revision);
            assert!(backend.snapshot().jobs.is_empty());
        }
        let job=if comparison{backend.submit("http://comparison.example.org/video".into())?}else if page_site.is_some(){backend.submit_current_page(super::super::current_page::PageSubmission{capture:wire,quality:None,exact_short_edge:None,cache_context:None})?}else{backend.submit_exact(WORK.into(),None,None,None,Some(720))?};
        if cold {
            assert!(lock(&backend.shared.model).records[&job].input.page().unwrap().uses_official());
            assert!(!backend.current_page_ready());
            provision_fixture_component(&backend)?;
        }
        let shared=backend.shared.clone();let owner=thread::spawn(move||dispatch(shared));
        let done=wait_until(&backend,|snapshot|snapshot.jobs[0].phase.terminal()&&snapshot.jobs[0].resources_released&&!snapshot.jobs[0].slot_owned);
        let next=backend.submit(format!("{WORK}?case=unknown"));let unknown=if let Ok(id)=next{wait_until(&backend,|snapshot|snapshot.jobs.iter().any(|j|j.job_id==id&&j.phase.terminal()&&j.resources_released))}else{Err("counterexample admission failed".into())};
        backend.stop();let settled=wait_until(&backend,|snapshot|snapshot.stopped);owner.join().map_err(|_|"owned dispatcher")?;drop(proxy_owner);drop(route);settled?;
        let done=done?;let row=&done.jobs[0];eprintln!("managed queue: phase={:?}, code={:?}",row.phase,row.failure.as_ref().map(|failure|failure.code.as_str()));assert_eq!((done.jobs.len(),row.job_id,row.attempt,row.terminal_count),(1,job,1,1));assert_eq!(row.phase,JobPhase::Success);
        let delivered=row.delivered.as_ref().ok_or("single verified file missing")?;assert_eq!((delivered.width,delivered.height),(Some(1280),Some(720)));assert_eq!(fs::metadata(&delivered.path).unwrap().len(),delivered.bytes);assert!(super::super::runtime::hash(fs::File::open(&delivered.path).unwrap())?.eq_ignore_ascii_case(&delivered.sha256));
        let decode=super::super::process_supervisor::run(super::super::process_supervisor::ProcessSpec{executable:verified.file("ffmpeg.exe")?,args:vec!["-v".into(),"error".into(),"-protocol_whitelist".into(),"file,pipe".into(),"-i".into(),delivered.path.to_string_lossy().into_owned(),"-map".into(),"0:v:0".into(),"-map".into(),"0:a:0".into(),"-f".into(),"null".into(),"-".into()],cwd:root.path().into(),env:requirements.environment(root.path())?,stdout_limit:1024,stderr_limit:16384,timeout:Some(Duration::from_secs(20))},&Control::default(),Arc::new(|_|{}))?;assert_eq!(decode.exit_code,0);assert!(decode.facts.resources_releasable());
        let unknown=unknown?;assert_eq!(unknown.jobs[1].failure.as_ref().unwrap().code,"E_ENGINE_FAILED");
        let negative=unknown.jobs[1].failure.as_ref().unwrap().engine.as_ref().unwrap();assert_eq!(negative.report,crate::download::diagnostics::EngineReport::Unknown);assert_eq!(negative.output,crate::download::diagnostics::EngineOutput::CompleteLines);assert_eq!(negative.exit_code,1);assert_eq!(*lock(&stats),(2 * usize::from(query),1,false));assert_eq!(backend.quality_parse_count(),usize::from(query));assert!(lock(&backend.shared.model).records[&job].input.page().is_none_or(|page|page.request().is_err()));
        if let Some(evidence)=std::env::var_os("AMEOW_MANAGED_EVIDENCE_ROOT"){
            let evidence=std::path::PathBuf::from(evidence).join(if comparison{"controlled-formats"}else if is_douyin{"douyin-current"}else if is_weibo{"weibo-current"}else if page_site.is_some(){"xhs-current"}else{"anonymous"});let allowed=std::env::current_dir().unwrap().join("evidence/phase5/converge/host");
            assert!(evidence.is_absolute()&&evidence.starts_with(&allowed));fs::create_dir_all(&evidence).unwrap();let saved=evidence.join("queue-delivered.mp4");assert!(!saved.exists());fs::copy(&delivered.path,&saved).unwrap();
            let receipt=serde_json::json!({"schema":1,"controlled_fixture":true,"real_automatic_adapter":true,"real_component":true,"source":if comparison{"controlled_native_formats"}else if page_site.is_some(){"browser_current_page_fixture"}else{"anonymous_document"},"browser_authorization":false,"tasks_at_success":done.jobs.len(),"attempt":row.attempt,"terminal_count":row.terminal_count,"owner_settled":row.resources_released,"bytes":delivered.bytes,"sha256":delivered.sha256,"width":delivered.width,"height":delivered.height,"full_video_audio_decode":decode.exit_code==0&&decode.facts.resources_releasable(),"document_requests":lock(&stats).0,"media_requests":lock(&stats).1,"credentials_exported":lock(&stats).2,"unknown_negative":{"code":unknown.jobs[1].failure.as_ref().unwrap().code,"report":negative.report,"output":negative.output,"exit_code":negative.exit_code,"extra_document_requests":0,"extra_media_requests":0},"quality_query_parse_count":backend.quality_parse_count(),"local_input_in_place":!comparison});
            let path=evidence.join("receipt.json");assert!(!path.exists());fs::write(path,serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
        }
        println!("converge real AutomaticAdapter: source={} saved 1280x720 video+audio; one task/attempt/terminal, SHA and full decode verified; Unknown performed zero extra requests",if comparison{"controlled-native-formats"}else if page_site.is_some(){"current-page-fixture"}else{"anonymous-document"});
        Ok(())
    }
    #[test]
    fn quality_query_ownership_blocks_exit_and_rejects_late_queries() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let queue = DownloadCoordinator::update_test_queue(root.path());
        lock(&queue.shared.model).preparation_requested = false;
        let query = queue.quality_query_handle().unwrap();
        queue.stop();
        assert!(queue.quality_query_handle().is_none());
        let owner = queue.update_test_start_owner();
        thread::sleep(Duration::from_millis(150));
        assert!(!queue.snapshot().stopped);
        drop(query);
        wait_until(&queue, |state| state.stopped)?;
        owner.join().unwrap();
        Ok(())
    }
    #[test]
    fn inspection_is_available_without_development_features() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        lock(&backend.shared.model).settings.output_dir = root.path().join("missing");
        let job = backend.inspect("https://youtu.be/jNQXAC9IVRw".into(), Quality::Saver)?;
        let snapshot = backend.snapshot();
        let inspected = snapshot.jobs.iter().find(|item| item.job_id == job).ok_or("missing inspection")?;
        assert!(inspected.inspect_only);
        assert_eq!(inspected.accepted.intent.quality, Quality::Saver);
        assert!(inspected.delivered.is_none());
        assert!(backend.inspect("file:///private".into(), Quality::Highest).is_err());
        Ok(())
    }
    #[test]
    fn update_progress_tracks_cache_download_and_probe_for_recommended_runtime() -> Result<(), String> {
        use super::super::runtime_update::RuntimeUpdatePhase;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        {
            let mut model = lock(&backend.shared.model);
            model.update_preparing = true;
            model.preparation_requested = false;
            model.preparation.phase = PreparationPhase::Failed;
            model.runtime_update.phase = RuntimeUpdatePhase::Preparing;
            assert!(!model.can_retry_preparation());
        }
        let mut event = PreparationSnapshot::default();
        for (phase, stage, expected) in [
            (PreparationPhase::Preparing, PreparationStage::Cache, RuntimeUpdatePhase::Preparing),
            (PreparationPhase::Downloading, PreparationStage::Acquire, RuntimeUpdatePhase::Downloading),
            (PreparationPhase::Verifying, PreparationStage::Probe, RuntimeUpdatePhase::Verifying),
        ] {
            event.observe(phase, None, stage, 0, None, None);
            observe_preparation(&backend.shared, event.clone());
            assert_eq!(backend.snapshot().runtime_update.phase, expected);
            assert_eq!(runtime_update_phase(phase), Some(expected));
        }
        Ok(())
    }
    #[test]
    fn attempt_terminals_never_publish_before_owner_join() {
        for phase in [Phase::Inspected, Phase::Success, Phase::Partial, Phase::Failure, Phase::Cancelled] {
            assert_eq!(live_attempt(&phase, false), None);
        }
        assert_eq!(live_attempt(&Phase::Held, true).unwrap().0, JobPhase::Held);
        assert_eq!(live_attempt(&Phase::Resolving, true).unwrap().1, "Trying alternate downloader");
        assert_eq!(live_attempt(&Phase::Preparing, true).unwrap().1, "Resolving one accepted video");
    }
    #[test]
    fn cancelled_held_job_waits_for_cleanup_and_outer_join_without_stopping_another_job() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let first = backend.submit("https://youtu.be/00000000001".into())?;
        let second = backend.submit("https://youtu.be/00000000002".into())?;
        let first_runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let second_runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        for (runner, job, phase) in [(&first_runner, first, Phase::Held), (&second_runner, second, Phase::Downloading)] {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job;
            state.snapshot.attempt = 1;
            state.snapshot.revision = 1;
            state.snapshot.phase = phase;
            state.snapshot.resources_released = false;
            state.publish();
        }
        let first_state = first_runner.state.clone();
        let first_control = lock(&first_runner.state).control.clone();
        let second_state = second_runner.state.clone();
        let second_control = lock(&second_runner.state).control.clone();
        let epoch = first_control.cleanup_revision();
        let worker_control = first_control.clone();
        let (terminal_sent, terminal_seen) = std::sync::mpsc::channel();
        let (release_first, wait_first) = std::sync::mpsc::channel();
        let (release_second, wait_second) = std::sync::mpsc::channel();
        let first_owner = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !worker_control.is_cancelled() || worker_control.cleanup_revision() == epoch {
                assert!(Instant::now() < deadline, "cleanup retry was not delivered");
                thread::sleep(Duration::from_millis(5));
            }
            super::super::terminal(&first_state, first, 1, Phase::Cancelled, String::new());
            terminal_sent.send(()).unwrap();
            wait_first.recv_timeout(Duration::from_secs(10)).unwrap();
        });
        let second_owner = thread::spawn(move || {
            wait_second.recv_timeout(Duration::from_secs(10)).unwrap();
            super::super::terminal(&second_state, second, 1, Phase::Failure, String::new());
        });
        {
            let mut model = lock(&backend.shared.model);
            model.preparation_requested = false;
            assert_eq!(model.launch(), Some(first));
            assert_eq!(model.launch(), Some(second));
            model.records.get_mut(&first).unwrap().running = Some(RunningAttempt {
                runner: first_runner, owner: first_owner, seen_revision: 0, seen_settlements: 0,
            });
            model.records.get_mut(&second).unwrap().running = Some(RunningAttempt {
                runner: second_runner, owner: second_owner, seen_revision: 0, seen_settlements: 0,
            });
            backend.shared.publish(&model);
        }
        let shared = backend.shared.clone();
        let dispatcher = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |v| v.jobs[0].phase == JobPhase::Held)?;
        assert!(backend.cancel(first));
        let cancelling = backend.snapshot();
        assert!(cancelling.jobs[0].cancellation_requested);
        assert_eq!(cancelling.jobs[0].phase, JobPhase::Held);
        assert!(!cancelling.jobs[1].cancellation_requested);
        assert!(!second_control.is_cancelled());
        assert!(backend.cancel(first));
        assert_eq!(first_control.cleanup_revision(), epoch);
        assert!(backend.retry_cleanup(first));
        assert_eq!(first_control.cleanup_revision(), epoch + 1);
        terminal_seen.recv_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?;
        let waiting = backend.snapshot();
        assert_eq!(waiting.active_slots, 2);
        assert!(waiting.jobs[0].slot_owned);
        assert_eq!(waiting.jobs[0].terminal_count, 0);
        assert!(!backend.retry_cleanup(first));
        release_first.send(()).unwrap();
        let joined = wait_until(&backend, |v| v.jobs[0].phase == JobPhase::Cancelled)?;
        assert_eq!(joined.active_slots, 1);
        assert_eq!(joined.jobs[0].terminal_count, 1);
        assert!(joined.jobs[0].resources_released);
        assert!(joined.jobs[0].cancellation_requested);
        assert!(joined.jobs[0].events.iter().any(|event| event.kind == "attempt-joined-slot-release"));
        assert_eq!(joined.jobs[1].phase, JobPhase::Downloading);
        assert!(!second_control.is_cancelled());
        release_second.send(()).unwrap();
        wait_until(&backend, |v| v.jobs[1].phase == JobPhase::Failure)?;
        backend.stop();
        wait_until(&backend, |v| v.stopped)?;
        dispatcher.join().map_err(|_| "dispatcher panic")?;
        Ok(())
    }

    #[test]
    fn cancel_rejects_lost_owner_and_old_snapshots_default_to_no_request() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job;
            state.snapshot.attempt = 1;
            state.snapshot.phase = Phase::Held;
        }
        let owner = thread::spawn(|| panic!("synthetic owner loss"));
        while !owner.is_finished() { thread::yield_now(); }
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                runner, owner, seen_revision: 0, seen_settlements: 0,
            });
            backend.shared.publish(&model);
        }
        assert_eq!(backend.cancel_receipt(job), CancelReceipt {
            attempt: Some(1), outcome: CancelOutcome::OwnerUnavailable,
        });
        assert!(!backend.cancel(job));
        assert!(!backend.retry_cleanup(job));
        let snapshot = backend.snapshot();
        assert!(!snapshot.jobs[0].cancellation_requested);
        assert!(snapshot.jobs[0].slot_owned);
        let mut old = serde_json::to_value(&snapshot.jobs[0]).map_err(|e| e.to_string())?;
        old.as_object_mut().unwrap().remove("cancellation_requested");
        let restored: JobSnapshot = serde_json::from_value(old).map_err(|e| e.to_string())?;
        assert!(!restored.cancellation_requested);
        let owner = lock(&backend.shared.model).records.get_mut(&job).unwrap().running.take().unwrap().owner;
        assert!(owner.join().is_err());
        {
            let mut model = lock(&backend.shared.model);
            model.preparation_held = true;
            *lock(&backend.shared.preparation_owner_live) = true;
        }
        let preparation_control = lock(&backend.shared.preparation_control).clone();
        let epoch = preparation_control.cleanup_revision();
        assert_eq!(backend.cancel_outcome(job), CancelOutcome::OwnerUnavailable);
        assert!(!backend.cancel(job));
        assert!(!backend.retry_cleanup(job));
        assert_eq!(preparation_control.cleanup_revision(), epoch);
        Ok(())
    }

    #[test]
    fn cancellation_fact_matches_publish_arbitration() -> Result<(), String> {
        use super::super::{contract::{MediaKind, VerifiedFacts}, output::{DestinationStage, VerifiedMedia}};
        for _ in 0..20 {
            let root = tempfile::tempdir().map_err(|e| e.to_string())?;
            let source = root.path().join("source.mkv");
            fs::write(&source, b"settled output").map_err(|e| e.to_string())?;
            let media = VerifiedMedia {
                path: source, bytes: 14, sha256: super::super::runtime::hash(&b"settled output"[..])?,
                kind: MediaKind::Data, facts: VerifiedFacts::default(), identity_guard: None,
            };
            let mut stage = DestinationStage::create(&media, root.path(), 1)?;
            stage.fill(&media)?;
            let partial = stage.path.clone();
            let backend = fake_backend(root.path());
            let job = backend.submit("https://youtu.be/00000000001".into())?;
            let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
            {
                let mut state = lock(&runner.state);
                state.snapshot.job_id = job;
                state.snapshot.attempt = 1;
                state.snapshot.phase = Phase::Publishing;
                state.snapshot.resources_released = false;
                state.publish();
            }
            let (release, wait) = std::sync::mpsc::channel();
            {
                let mut model = lock(&backend.shared.model);
                assert_eq!(model.launch(), Some(job));
                model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                    runner: runner.clone(), owner: thread::spawn(move || { let _ = wait.recv(); }),
                    seen_revision: 0, seen_settlements: 0,
                });
                backend.shared.publish(&model);
            }
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let start = barrier.clone();
            let publisher = runner.clone();
            let destination = root.path().to_path_buf();
            let worker = thread::spawn(move || {
                start.wait();
                let result = super::super::commit_delivery(&publisher.state, job, 1, &mut stage, &destination, "delivered", media);
                stage.cleanup()?;
                result
            });
            barrier.wait();
            let outcome = backend.cancel_outcome(job);
            assert!(matches!(outcome, CancelOutcome::Accepted | CancelOutcome::AlreadyCommitted));
            let cancelled = outcome == CancelOutcome::Accepted;
            let result = worker.join().map_err(|_| "publisher panic")?;
            assert_eq!(backend.snapshot().jobs[0].cancellation_requested, cancelled);
            if cancelled {
                assert!(result.is_err());
                assert!(runner.snapshot().delivered.is_none());
                assert!(!root.path().join("delivered.mkv").exists());
            } else {
                result?;
                let delivered = runner.snapshot().delivered.ok_or("Missing delivered media")?;
                assert_eq!(fs::read(delivered.path).map_err(|e| e.to_string())?, b"settled output");
                assert!(!backend.cancel(job));
            }
            assert!(!partial.exists());
            release.send(()).unwrap();
            let owner = lock(&backend.shared.model).records.get_mut(&job).unwrap().running.take().unwrap().owner;
            owner.join().map_err(|_| "synthetic owner panic")?;
        }
        Ok(())
    }

    #[test]
    fn committed_file_rejects_cancel_before_cleanup_and_owner_join_even_when_held() -> Result<(), String> {
        use super::super::{contract::{MediaKind, VerifiedFacts}, output::{DestinationStage, VerifiedMedia}};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = root.path().join("source.mkv");
        fs::write(&source, b"settled output").map_err(|e| e.to_string())?;
        let media = VerifiedMedia {
            path: source, bytes: 14, sha256: super::super::runtime::hash(&b"settled output"[..])?,
            kind: MediaKind::Data, facts: VerifiedFacts::default(), identity_guard: None,
        };
        let mut stage = DestinationStage::create(&media, root.path(), 1)?;
        stage.fill(&media)?;
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        {
            let mut state = lock(&runner.state);
            state.snapshot.job_id = job;
            state.snapshot.attempt = 1;
            state.snapshot.phase = Phase::Publishing;
            state.snapshot.resources_released = false;
            state.publish();
        }
        let (release, wait) = std::sync::mpsc::channel();
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                runner: runner.clone(), owner: thread::spawn(move || { let _ = wait.recv(); }),
                seen_revision: 0, seen_settlements: 0,
            });
            backend.shared.publish(&model);
        }
        super::super::commit_delivery(&runner.state, job, 1, &mut stage, root.path(), "delivered", media)?;
        let delivered = runner.snapshot().delivered.ok_or("Missing committed file")?.path;
        let control = lock(&runner.state).control.clone();
        for phase in [Phase::Publishing, Phase::Held] {
            super::super::update(&runner.state, job, 1, phase, String::new());
            let snapshot = runner.snapshot();
            {
                let mut model = lock(&backend.shared.model);
                project_attempt(&mut model, job, &snapshot);
                backend.shared.publish(&model);
            }
            let before = backend.snapshot();
            assert!(before.jobs[0].delivered.is_none(), "queue delivery is projected only after join");
            assert!(before.jobs[0].slot_owned);
            assert!(!before.jobs[0].cancellation_requested);
            assert_eq!(backend.cancel_receipt(job), CancelReceipt {
                attempt: Some(1), outcome: CancelOutcome::AlreadyCommitted,
            });
            assert!(!backend.cancel(job));
            assert!(matches!(backend.apply(QueueCommand::Cancel(job)), CommandReply::Applied(false)));
            assert!(!control.is_cancelled());
            assert_eq!(backend.snapshot().revision, before.revision);
            assert_eq!(fs::read(&delivered).map_err(|e| e.to_string())?, b"settled output");
        }
        let epoch = control.cleanup_revision();
        assert!(backend.retry_cleanup(job));
        assert_eq!(control.cleanup_revision(), epoch + 1);
        stage.cleanup()?;
        super::super::terminal(&runner.state, job, 1, Phase::Success, String::new());
        assert_eq!(backend.cancel_outcome(job), CancelOutcome::AlreadyCommitted);
        assert!(backend.snapshot().jobs[0].slot_owned);
        assert!(!control.is_cancelled());
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if lock(&backend.shared.model).records[&job].running.as_ref().unwrap().owner.is_finished() {
                break;
            }
            assert!(Instant::now() < deadline, "owner did not exit");
            thread::yield_now();
        }
        assert_eq!(backend.cancel_receipt(job), CancelReceipt {
            attempt: Some(1), outcome: CancelOutcome::AlreadyCommitted,
        });
        let owner = lock(&backend.shared.model).records.get_mut(&job).unwrap().running.take().unwrap().owner;
        owner.join().map_err(|_| "synthetic owner panic")?;
        assert_eq!(fs::read(delivered).map_err(|e| e.to_string())?, b"settled output");
        Ok(())
    }

    #[test]
    fn retry_of_unstarted_ordinary_url_queues_behind_existing_waiters() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let gallery = backend.submit("https://imgur.com/a/abcde".into())?;
        lock(&backend.shared.model).terminal(gallery, JobPhase::Failure);
        let waiting = backend.submit("https://youtu.be/00000000001".into())?;
        let retried=backend.retry(gallery)?;assert_ne!(retried,gallery);
        let mut model = lock(&backend.shared.model);
        assert_eq!(model.launch(), Some(waiting));
        assert_eq!(model.launch(), Some(retried));
        assert_eq!(model.launch(), None);
        Ok(())
    }

    #[test]
    fn pending_cancel_is_terminal_and_ordinary_retry_has_no_cancellation_request() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let pending = backend.submit("https://youtu.be/00000000001".into())?;
        assert_eq!(backend.cancel_receipt(pending), CancelReceipt {
            attempt: Some(0), outcome: CancelOutcome::Accepted,
        });
        let cancelled = backend.snapshot();
        assert_eq!(cancelled.jobs[0].phase, JobPhase::Cancelled);
        assert!(cancelled.jobs[0].cancellation_requested);
        assert_eq!(backend.cancel_outcome(pending), CancelOutcome::Terminal);
        assert!(!backend.cancel(pending));
        assert_eq!(backend.cancel_receipt(pending + 1), CancelReceipt {
            attempt: None, outcome: CancelOutcome::UnknownJob,
        });
        let gallery = backend.submit("https://imgur.com/a/abcde".into())?;
        {
            let mut model = lock(&backend.shared.model);
            model.terminal(gallery, JobPhase::Partial);
            let record = model.records.get_mut(&gallery).unwrap();
            record.cancelled = true;
            record.view.cancellation_requested = true;
            backend.shared.publish(&model);
        }
        let retried=backend.retry(gallery)?;assert_ne!(retried,gallery);
        let view = backend.snapshot();
        let gallery = view.jobs.iter().find(|item| item.job_id == retried).unwrap();
        assert_eq!(gallery.phase, JobPhase::Queued);
        assert!(!gallery.cancellation_requested);
        Ok(())
    }

    #[test]
    fn cancellation_receipt_captures_attempt_at_the_same_authority_as_launch() -> Result<(), String> {
        for _ in 0..30 {
            let root = tempfile::tempdir().map_err(|e| e.to_string())?;
            let backend = Arc::new(fake_backend(root.path()));
            let job = backend.submit("https://youtu.be/00000000001".into())?;
            let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
            {
                let mut state = lock(&runner.state);
                state.snapshot.job_id = job;
                state.snapshot.attempt = 1;
                state.snapshot.phase = Phase::Downloading;
            }
            let (release, wait) = std::sync::mpsc::channel();
            let owner = thread::spawn(move || { let _ = wait.recv(); });
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let start = barrier.clone();
            let launcher = backend.clone();
            let launch = thread::spawn(move || {
                start.wait();
                let mut model = lock(&launcher.shared.model);
                if model.launch() == Some(job) {
                    model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                        runner, owner, seen_revision: 0, seen_settlements: 0,
                    });
                }
                launcher.shared.publish(&model);
            });
            barrier.wait();
            let receipt = backend.cancel_receipt(job);
            launch.join().map_err(|_| "launcher panic")?;
            let snapshot = backend.snapshot();
            assert_eq!(receipt.outcome, CancelOutcome::Accepted);
            assert_eq!(receipt.attempt, Some(snapshot.jobs[0].attempt));
            assert!(matches!(receipt.attempt, Some(0 | 1)));
            assert!(snapshot.jobs[0].cancellation_requested);
            let _ = release.send(());
            let running = lock(&backend.shared.model).records.get_mut(&job).unwrap().running.take();
            if let Some(running) = running {
                running.owner.join().map_err(|_| "synthetic owner panic")?;
            }
        }
        Ok(())
    }
    #[test]
    fn stopping_during_candidate_preparation_does_not_commit() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        use super::super::runtime_update::Selection;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let entered = Arc::new(AtomicBool::new(false));
        let calls_worker = calls.clone();
        let entered_worker = entered.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            if calls_worker.fetch_add(1, Ordering::AcqRel) > 0 {
                entered_worker.store(true, Ordering::Release);
                while !control.is_cancelled() { thread::sleep(Duration::from_millis(5)); }
            }
            manager.prepare(&TrustedRuntimeRequirements::empty(), &control, observer, |_| {})
                .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |view| view.preparation.phase == PreparationPhase::Ready)?;
        {
            let mut model = lock(&backend.shared.model);
            model.runtime_update.active_version = Some("2026.08.19".into());
            backend.shared.publish(&model);
        }
        assert!(matches!(backend.apply(QueueCommand::UpgradeEngine { version: "2026.10.01".into() }), CommandReply::Applied(true)));
        wait_until(&backend, |_| entered.load(Ordering::Acquire))?;
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        assert_eq!(Selection::load(root.path())?, Selection::default());
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[test]
    fn candidate_waits_for_owned_slot_before_committing() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        use super::super::runtime_update::{RuntimeSelectionPolicy, RuntimeUpdatePhase, Selection};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            manager.prepare(&TrustedRuntimeRequirements::empty(), &control, observer, |_| {})
                .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |view| view.preparation.phase == PreparationPhase::Ready)?;
        let job;
        {
            let mut model = lock(&backend.shared.model);
            model.runtime_update.active_version = Some("2026.08.19".into());
            job = model.accept(accepted(root.path(), 42)?, None)?;
            model.records.get_mut(&job).unwrap().view.slot_owned = true;
            model.ready.clear();
            backend.shared.publish(&model);
        }
        assert!(matches!(backend.apply(QueueCommand::UpgradeEngine { version: "2026.10.01".into() }), CommandReply::Applied(true)));
        let waiting = wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::Waiting)?;
        assert_eq!(waiting.preparation.phase, PreparationPhase::Ready);
        assert_eq!(Selection::load(root.path())?.policy, RuntimeSelectionPolicy::FollowAmeow);
        thread::sleep(Duration::from_millis(80));
        assert_eq!(backend.snapshot().runtime_update.phase, RuntimeUpdatePhase::Waiting);
        {
            let mut model = lock(&backend.shared.model);
            model.records.get_mut(&job).unwrap().view.slot_owned = false;
            model.terminal(job, JobPhase::Cancelled);
            backend.shared.publish(&model);
        }
        wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::Activated)?;
        assert_eq!(Selection::load(root.path())?.policy, RuntimeSelectionPolicy::UserSelected);
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[test]
    fn failed_pinned_restart_can_retry_without_replacing_selection() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        use super::super::runtime_update::{RuntimeSelectionPolicy, RuntimeUpdatePhase, Selection};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let selected = Selection { policy: RuntimeSelectionPolicy::UserSelected, version: Some("2026.10.01".into()), previous: None, ..Default::default() };
        selected.persist(root.path())?;
        let backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_worker = attempts.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            if attempts_worker.fetch_add(1, Ordering::AcqRel) == 0 {
                let mut failure = Failure::new(FailureCode::Runtime, "runtime");
                failure.reason = super::super::runtime_update::candidate_error("E_UPDATE_HTTP");
                Err(failure)
            } else {
                manager.prepare(&TrustedRuntimeRequirements::empty(), &control, observer, |_| {})
                    .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
            }
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        let failed = wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::RecoveryRequired)?;
        assert!(failed.runtime_update.error.as_deref().unwrap_or_default().starts_with("E_UPDATE_HTTP:"));
        assert!(failed.preparation_retry_allowed);
        assert_eq!(Selection::load(root.path())?, selected);
        assert!(backend.retry_preparation());
        assert!(!backend.retry_preparation());
        wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::Activated)?;
        assert_eq!(attempts.load(Ordering::Acquire), 2);
        assert_eq!(Selection::load(root.path())?, selected);
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn selection_commit_failure_keeps_previous_policy_and_lease() -> Result<(), String> {
        use std::os::windows::fs::OpenOptionsExt;
        use super::super::runtime::TrustedRuntimeRequirements;
        use super::super::runtime_update::{RuntimeUpdatePhase, Selection};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let original = Selection::default();
        original.persist(root.path())?;
        let backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            manager.prepare(&TrustedRuntimeRequirements::empty(), &control, observer, |_| {})
                .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |view| view.preparation.phase == PreparationPhase::Ready)?;
        {
            let mut model = lock(&backend.shared.model);
            model.runtime_update.active_version = Some("2026.08.19".into());
            backend.shared.publish(&model);
        }
        let guard = fs::OpenOptions::new().read(true).share_mode(0)
            .open(root.path().join("runtime-selection.json")).map_err(|e| e.to_string())?;
        assert!(matches!(backend.apply(QueueCommand::UpgradeEngine { version: "2026.10.01".into() }), CommandReply::Applied(true)));
        let view = wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::RolledBack)?;
        assert_eq!(view.runtime_update.active_version.as_deref(), Some("2026.08.19"));
        assert_eq!(view.runtime_update.policy, original.policy);
        assert_eq!(view.preparation.phase, PreparationPhase::Ready);
        drop(guard);
        assert_eq!(Selection::load(root.path())?, original);
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[test]
    fn restart_revalidates_user_selection_before_activation() -> Result<(), String> {
        use super::super::runtime::TrustedRuntimeRequirements;
        use super::super::runtime_update::{RuntimeSelectionPolicy, RuntimeUpdatePhase, Selection};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let selected = Selection { policy: RuntimeSelectionPolicy::UserSelected, version: Some("2025.01.01".into()), previous: None, ..Default::default() };
        let baseline = super::super::runtime::manifest()?.components.into_iter()
            .find(|component| component.name == "yt-dlp").ok_or("Missing baseline")?.version;
        assert_eq!(super::super::upstream::compare_stable_versions(selected.version.as_deref().unwrap(), &baseline), Some(std::cmp::Ordering::Less));
        selected.persist(root.path())?;
        let backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let entered_worker = entered.clone();
        let release_worker = release.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            entered_worker.store(true, std::sync::atomic::Ordering::Release);
            while !release_worker.load(std::sync::atomic::Ordering::Acquire) && !control.is_cancelled() {
                thread::sleep(Duration::from_millis(5));
            }
            manager.prepare(&TrustedRuntimeRequirements::empty(), &control, observer, |_| {})
                .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |_| entered.load(std::sync::atomic::Ordering::Acquire))?;
        assert_ne!(backend.snapshot().runtime_update.phase, RuntimeUpdatePhase::Activated);
        assert_eq!(backend.snapshot().runtime_update.requested_version, selected.version);
        assert_eq!(Selection::load(root.path())?, selected);
        release.store(true, std::sync::atomic::Ordering::Release);
        wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::Activated)?;
        assert_eq!(Selection::load(root.path())?, selected);
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[test]
    fn malformed_selection_blocks_startup_instead_of_using_baseline() -> Result<(), String> {
        use super::super::runtime_update::RuntimeUpdatePhase;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        fs::write(root.path().join("runtime-selection.json"), b"{broken").map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_worker = attempts.clone();
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |_, _| {
            attempts_worker.fetch_add(1, Ordering::AcqRel);
            Err(Failure::new(FailureCode::Runtime, "runtime"))
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        let view = wait_until(&backend, |view| view.runtime_update.phase == RuntimeUpdatePhase::RecoveryRequired)?;
        assert!(view.runtime_update.active_version.is_none());
        thread::sleep(Duration::from_millis(80));
        assert_eq!(attempts.load(Ordering::Acquire), 0);
        assert!(!backend.retry_preparation());
        assert_eq!(fs::read(root.path().join("runtime-selection.json")).map_err(|e| e.to_string())?, b"{broken");
        backend.stop();
        wait_until(&backend, |view| view.stopped)?;
        owner.join().map_err(|_| "dispatch panic")?;
        Ok(())
    }
    #[test]
    fn runtime_activation_requires_all_owners_settled() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        assert!(model.can_activate_update(false));
        assert!(!model.can_activate_update(true));
        model.preparing = true;
        assert!(!model.can_activate_update(false));
        model.preparing = false;
        model.preparation_held = true;
        assert!(!model.can_activate_update(false));
        model.preparation_held = false;
        model.preparation_owner_lost = true;
        assert!(!model.can_activate_update(false));
        model.preparation_owner_lost = false;
        let job = model.accept(accepted(root.path(), 42)?, None)?;
        model.records.get_mut(&job).unwrap().view.slot_owned = true;
        assert!(!model.can_activate_update(false));
        model.records.get_mut(&job).unwrap().view.slot_owned = false;
        model.stopping = true;
        assert!(!model.can_activate_update(false));
        Ok(())
    }
    #[test]
    fn r7_preparation_projection_and_retry_gate() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        model.verified_runtime_versions = vec![("deno".into(), "verified".into())];
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        model.preparation.phase = PreparationPhase::Ready;
        assert_eq!(model.snapshot().verified_runtime_versions.len(), 1);
        model.preparing = true;
        assert_eq!(model.snapshot().verified_runtime_versions.len(), 1);
        model.preparing = false;
        model.preparation_held = true;
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        model.preparation_held = false;
        model.preparation_owner_lost = true;
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        model.preparation_owner_lost = false;
        model.stopping = true;
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        model.stopping = false;
        model.stopped = true;
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        model.stopped = false;
        model.preparation.phase = PreparationPhase::Failed;
        assert!(model.snapshot().verified_runtime_versions.is_empty());
        assert!(!model.snapshot().preparation_retry_allowed);
        model.preparation_requested = false;
        assert!(model.snapshot().preparation_retry_allowed);
        model.preparation_held = true;
        assert!(!model.snapshot().preparation_retry_allowed);
        model.preparation_held = false;
        model.preparation_owner_lost = true;
        assert!(!model.snapshot().preparation_retry_allowed);
        model.preparation_owner_lost = false;
        model.stopping = true;
        assert!(!model.snapshot().preparation_retry_allowed);
        model.stopping = false;
        let job = model.accept(accepted(root.path(), 1)?, None)?;
        model.records.get_mut(&job).unwrap().view.slot_owned = true;
        assert!(model.snapshot().preparation_retry_allowed);
        Ok(())
    }
    #[test]
    fn r7_copy_preparation_diagnostic_preserves_state_and_redacts_payload() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        {
            let mut model = lock(&backend.shared.model);
            model.preparation_owner_lost = true;
            model.stopping = true;
            let mut failure = PreparationFailure::new(RuntimeComponent::Deno, PreparationStage::Probe, ErrorCategory::Probe);
            failure.message = "https://secret.invalid C:\\secret".into();
            failure.suggestion = "secret".into();
            model.preparation.failure = Some(failure);
            backend.shared.publish(&model);
        }
        let CommandReply::Diagnostic(text) = backend.apply(QueueCommand::CopyPreparationDiagnostic) else { panic!("missing diagnostic") };
        assert!(text.contains("owner_lost=true held=false preparing=false stopping=true stopped=false"));
        assert!(text.contains("Deno"));
        assert!(!text.contains("secret"));
        assert!(text.len() <= 4096);
        Ok(())
    }
    #[test]
    fn r12_startup_shared_failure_manual_retry_resumes_same_fifo_jobs_and_preserves_history()
    -> Result<(), String> {
        use crate::download::{
            neutral_tests::DataAdapter, runtime::TrustedRuntimeRequirements,
            verification::VerifierRegistry,
        };
        use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut backend = fake_backend(root.path());
        let manager = backend.shared.manager.clone();
        Arc::get_mut(&mut backend.shared).unwrap().services = DownloadServices {
            runtime: manager.clone(),
            adapter: Arc::new(DataAdapter {
                requirements: TrustedRuntimeRequirements::empty(),
                mode: Arc::new(AtomicU8::new(3)),
            }),
            verifiers: Arc::new(VerifierRegistry::data()),
        };
        let release = Arc::new(AtomicBool::new(false));
        let released = release.clone();
        let weak = Arc::downgrade(&backend.shared);
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            let shared = weak.upgrade().unwrap();
            let attempt = lock(&shared.model).preparation.attempt;
            if attempt == 1 {
                while !released.load(Ordering::Acquire) && !control.is_cancelled() {
                    thread::sleep(Duration::from_millis(5));
                }
                let failure = PreparationFailure::new(
                    RuntimeComponent::Deno,
                    PreparationStage::Acquire,
                    ErrorCategory::Timeout,
                );
                let mut event = lock(&shared.model).preparation.clone();
                event.phase = PreparationPhase::Failed;
                event.component = Some(failure.component);
                event.stage = failure.stage;
                event.failure = Some(failure);
                observe_preparation(&shared, event);
                Err(Failure::new(FailureCode::Runtime, "runtime"))
            } else {
                manager
                    .prepare(
                        &TrustedRuntimeRequirements::empty(),
                        &control,
                        observer,
                        |_| {},
                    )
                    .map_err(|_| Failure::new(FailureCode::Runtime, "runtime"))
            }
        }));
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        wait_until(&backend, |v| v.preparing)?;
        assert!(backend.snapshot().jobs.is_empty());
        assert_eq!(backend.snapshot().active_slots, 0);
        for n in 1..=5 {
            backend.submit(format!("https://youtu.be/{n:011}"))?;
        }
        assert!(!backend.retry_preparation());
        release.store(true, Ordering::Release);
        let failed = wait_until(&backend, |v| {
            !v.preparing && v.preparation.phase == PreparationPhase::Failed
        })?;
        assert_eq!(failed.active_slots, 0);
        assert_eq!(failed.unfinished, 5);
        assert_eq!(failed.failures, 0);
        assert!(failed.jobs.iter().all(|j| j.phase == JobPhase::Preparing
            && j.message.contains("manual preparation Retry")
            && j.attempt == 0
            && j.terminal_count == 0));
        {
            let mut model = lock(&backend.shared.model);
            let revision = model.revision;
            for _ in 0..3 {
                assert!(model.select_available(&backend.shared, None).is_none());
                assert_eq!(model.revision, revision);
                assert!(model.records.values().all(|r| r.view.message.contains("manual preparation Retry")));
            }
        }
        assert_eq!(backend.snapshot().preparation.attempt, 1);
        let copied = match backend.apply(QueueCommand::CopyPreparationDiagnostic) {
            CommandReply::Diagnostic(text) => text,
            _ => panic!("missing safe diagnostic"),
        };
        assert!(copied.contains("Deno"));
        assert!(copied.contains("timeout"));
        let late_job = backend.submit("https://youtu.be/00000000006".into())?;
        let late = backend.snapshot();
        let late = late.jobs.iter().find(|job| job.job_id == late_job).unwrap();
        assert_eq!(late.phase, JobPhase::Preparing);
        assert!(late.message.contains("Deno"));
        assert!(late.message.contains("timeout"));
        assert!(late.message.contains("manual preparation Retry"));
        assert!(backend.cancel(late_job));
        assert!(backend.retry_preparation());
        assert!(!backend.retry_preparation());
        let running = wait_until(&backend, |v| v.active_slots == 3)?;
        assert_eq!(
            running.jobs.iter().map(|j| j.job_id).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5, 6]
        );
        assert_eq!(
            running
                .jobs
                .iter()
                .filter(|j| j.slot_owned)
                .map(|j| j.start_order)
                .collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(3)]
        );
        assert!(backend.cancel(2));
        let resumed = wait_until(&backend, |v| v.jobs[3].slot_owned)?;
        assert_eq!(resumed.jobs[3].start_order, Some(4));
        assert!(
            resumed
                .preparation
                .history
                .iter()
                .any(|e| e.attempt == 1 && e.category == Some(ErrorCategory::Timeout))
        );
        assert!(resumed.preparation.history.iter().any(|e| e.attempt == 2));
        backend.stop();
        wait_until(&backend, |v| v.stopped)?;
        owner.join().map_err(|_| "dispatcher panic")?;
        let persisted = fs::read_to_string(root.path().join("preparation-history.json"))
            .map_err(|e| e.to_string())?;
        assert!(persisted.contains("Timeout"));
        Ok(())
    }
    #[test]
    fn progress_projection_rejects_stale_identity_and_clears_manual_retry_cancel_stop_terminal()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let mut job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let sample = super::super::progress::TransferProgress {
            downloaded_bytes: 25,
            exact_total_bytes: Some(100),
            bytes_per_second: Some(5.),
            fraction: Some(0.25),
            observed_at_ms: 1,
            merging: false,
            ..Default::default()
        };
        let mut snapshot = Snapshot {
            job_id: job,
            attempt: 1,
            revision: 10,
            phase: Phase::Downloading,
            transfer_progress: Some(sample.clone()),
            gallery_progress: Some((1, Some(3))),
            ..Default::default()
        };
        let (release, wait) = std::sync::mpsc::channel();
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                runner: runner.clone(),
                owner: thread::spawn(|| {}),
                seen_revision: 0,
                seen_settlements: 0,
            });
            snapshot.job_id += 1;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_none());
            snapshot.job_id = job;
            snapshot.attempt = 2;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_none());
            snapshot.attempt = 1;
            project_attempt(&mut model, job, &snapshot);
            assert_eq!(
                model.records[&job].view.transfer_progress,
                Some(sample.clone())
            );
            snapshot.revision = 9;
            snapshot.phase = Phase::Held;
            project_attempt(&mut model, job, &snapshot);
            assert_eq!(model.records[&job].view.phase, JobPhase::Downloading);
            snapshot.revision = 10;
            project_attempt(&mut model, job, &snapshot);
            assert_eq!(model.records[&job].view.phase, JobPhase::Downloading);
            snapshot.revision = 11;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_none());
            snapshot.revision = 12;
            snapshot.phase = Phase::Downloading;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_some());
            let running = model.records.get_mut(&job).unwrap().running.take().unwrap();
            running.owner.join().unwrap();
            model.settled(job, temporary());
            assert!(model.records[&job].view.transfer_progress.is_none());
            assert_eq!(model.records[&job].view.phase, JobPhase::Failure);
            let original = job;
            let accepted = model.records[&original].view.accepted.clone();
            job = model.accept(accepted, None)?;
            assert_ne!(job, original);
            assert_eq!(model.launch(), Some(job));
            assert_eq!(model.records[&job].view.attempt, 1);
            assert!(model.records[&job].view.transfer_progress.is_none());
            model.records.get_mut(&job).unwrap().running = Some(RunningAttempt {
                runner: runner.clone(),
                owner: thread::spawn(move || { let _ = wait.recv(); }),
                seen_revision: 0,
                seen_settlements: 0,
            });
            {
                let mut state = lock(&runner.state);
                state.snapshot.job_id = job;
                state.snapshot.attempt = 1;
                state.snapshot.phase = Phase::Downloading;
            }
            snapshot.job_id = job;
            snapshot.attempt = 1;
            snapshot.revision = 20;
            project_attempt(&mut model, job, &snapshot);
            backend.shared.publish(&model);
        }
        assert_eq!(backend.cancel_receipt(job), CancelReceipt {
            attempt: Some(1), outcome: CancelOutcome::Accepted,
        });
        let accepted = backend.snapshot();
        let accepted_job = accepted.jobs.iter().find(|item| item.job_id == job).unwrap();
        assert!(accepted_job.cancellation_requested);
        assert!(accepted_job.transfer_progress.is_none());
        assert!(accepted_job.gallery_progress.is_none());
        assert!(backend.cancel(job));
        assert_eq!(backend.snapshot().revision, accepted.revision);
        {
            let mut model = lock(&backend.shared.model);
            snapshot.revision += 1;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_none());
            assert!(model.records[&job].view.gallery_progress.is_none());
            assert!(model.records[&job].view.cancellation_requested);
            snapshot.phase = Phase::Held;
            snapshot.revision += 1;
            project_attempt(&mut model, job, &snapshot);
            assert_eq!(model.records[&job].view.phase, JobPhase::Held);
            assert!(model.records[&job].view.cancellation_requested);
            release.send(()).unwrap();
            let running = model.records.get_mut(&job).unwrap().running.take().unwrap();
            running.owner.join().unwrap();
            model.settled(
                job,
                Snapshot {
                    phase: Phase::Cancelled,
                    ..Default::default()
                },
            );
            assert_eq!(model.records[&job].view.phase, JobPhase::Cancelled);
            snapshot.revision += 1;
            project_attempt(&mut model, job, &snapshot);
            assert!(model.records[&job].view.transfer_progress.is_none());
        }
        let next = backend.submit("https://youtu.be/dQw4w9WgXcQ".into())?;
        {
            let mut model = lock(&backend.shared.model);
            model.records.get_mut(&next).unwrap().view.transfer_progress = Some(sample);
        }
        backend.stop();
        assert!(
            backend
                .snapshot()
                .jobs
                .iter()
                .all(|job| job.transfer_progress.is_none())
        );
        Ok(())
    }
    #[cfg(windows)]
    fn clear_fixture_readonly(path: &std::path::Path) -> Result<(), String> {
        use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, SetFileAttributesW,
        };
        let attributes = fs::metadata(path)
            .map_err(|error| error.to_string())?
            .file_attributes()
            & !FILE_ATTRIBUTE_READONLY;
        let attributes = if attributes == 0 {
            FILE_ATTRIBUTE_NORMAL
        } else {
            attributes
        };
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // These Windows-only fixtures deliberately retain readonly stages until explicit repair.
        if unsafe { SetFileAttributesW(path.as_ptr(), attributes) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }
    fn accepted(root: &std::path::Path, n: u64) -> Result<Accepted, String> {
        Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: format!("https://youtu.be/{n:011}"),
            quality: Quality::Balanced,
            output_dir: root.into(),
        })
    }
    fn defaults(root: &std::path::Path) -> Settings {
        Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Balanced,
            output_dir: root.into(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        }
    }
    #[test]
    fn pinterest_items_have_independent_admission_and_retry_keeps_both_ids() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let queue = fake_backend(root.path());
        let url = "https://www.pinterest.com/pin/123/";
        let a = "9007199254740993001:9007199254740993991";
        let b = "9007199254740993002:9007199254740993992";
        assert_eq!(queue.submit_pinterest(url.into(), a.into(), None, None).unwrap_err(), "E_CURRENT_PAGE_UNAVAILABLE");
        assert!(queue.snapshot().jobs.is_empty());
        let submit = |item: &str| queue.submit_kind(url.into(),None,None,None,false,
            super::super::request::RequestedArtifact::Media,Some(720),None,Some(item.into()));
        let first = submit(a)?;
        let second = submit(b)?;
        assert_ne!(first,second);
        assert!(submit(b).unwrap_err().starts_with("E_DUPLICATE"));
        {
            let mut model = lock(&queue.shared.model);
            let job = model.records.get_mut(&second).unwrap();
            job.view.phase = JobPhase::Failure;
            job.view.terminal_count = 1;
        }
        let retry = queue.retry(second)?;
        let snapshot = queue.snapshot();
        let accepted = &snapshot.jobs.iter().find(|j| j.job_id == retry).unwrap().accepted;
        assert_eq!(accepted.pinterest_item.as_deref(), Some(b));
        assert_eq!(accepted.intent.url, url);
        assert_eq!(accepted.exact_short_edge, Some(720));
        assert!(submit(b).unwrap_err().starts_with("E_DUPLICATE"));
        Ok(())
    }
    #[test]
    fn clip_ranges_are_distinct_and_retry_keeps_the_frozen_interval() -> Result<(), String> {
        use super::super::request::ClipRange;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let url = "https://youtu.be/jNQXAC9IVRw".to_string();
        let first = ClipRange { start_ms: 1250, end_ms: 4750, precise: false };
        let second = ClipRange { precise: true, ..first };
        backend.submit(url.clone())?;
        backend.submit_clip(url.clone(), None, None, Some(first))?;
        let clip = backend.submit_clip(url.clone(), None, None, Some(second))?;
        assert!(backend.submit_clip(url.clone(), None, None, Some(first)).unwrap_err().starts_with("E_DUPLICATE"));
        assert!(backend.submit_clip(url, None, None, Some(ClipRange { start_ms: 5, end_ms: 5, precise: false })).is_err());
        {
            let mut model = lock(&backend.shared.model);
            let record = model.records.get_mut(&clip).unwrap();
            record.view.phase = JobPhase::Failure;
            record.view.resources_released = true;
            record.view.terminal_count = 1;
            record.frozen_identity = Some("youtube:jNQXAC9IVRw".into());
        }
        let retried = backend.retry(clip)?;
        let view = backend.snapshot();
        assert_eq!(view.jobs.iter().find(|j| j.job_id == retried).unwrap().accepted.intent.clip, Some(second));
        assert_eq!(view.jobs.iter().find(|j| j.job_id == clip).unwrap().phase, JobPhase::Failure);
        Ok(())
    }
    #[test]
    fn quality_changes_without_touching_disconnected_output_but_reselection_checks_it() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("drive");
        fs::create_dir(&output).unwrap();
        let backend = fake_backend(root.path());
        let initial = backend.save_settings(defaults(&output))?;
        backend.submit("https://youtu.be/00000000001".into())?;
        fs::rename(&output, root.path().join("disconnected")).unwrap();
        let next = Settings { quality: Quality::Saver, ..initial.clone() };
        let saved = backend.save_settings(next.clone())?;
        assert_eq!(saved.output_dir.as_os_str(), initial.output_dir.as_os_str());
        assert!(!output.exists());
        let path = &backend.shared.settings_path;
        assert_eq!(Settings::load(path, defaults(root.path()))?, next);
        let view = backend.shared_snapshot();
        assert_eq!(view.settings, next);
        assert_eq!(view.jobs[0].accepted.intent.quality, initial.quality);
        assert_eq!(view.jobs[0].accepted.intent.output_dir, initial.output_dir);
        let bytes = fs::read(path).unwrap();
        for candidate in [next.clone(), Settings { output_dir: root.path().join("missing"), ..next.clone() },
            Settings { output_dir: next.output_dir.join(""), quality: Quality::Highest, ..next.clone() }] {
            assert!(backend.save_settings(candidate).is_err());
            assert!(Arc::ptr_eq(&view, &backend.shared_snapshot()));
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        let held = root.path().join("held.json");
        fs::rename(path, &held).unwrap();
        fs::create_dir(path).unwrap();
        assert!(backend.save_settings(initial).is_err());
        assert!(Arc::ptr_eq(&view, &backend.shared_snapshot()));
        assert_eq!(fs::read(held).unwrap(), bytes);
        Ok(())
    }

    #[test]
    fn preferences_save_when_output_disappears_without_changing_frozen_job() -> Result<(), String> {
        use super::super::settings::{LanguagePreference, ThemePreference, TrayIconPreference};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let output = root.path().join("output");
        fs::create_dir(&output).map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let saved = backend.save_settings(Settings { output_dir: output.clone(), ..defaults(root.path()) })?;
        let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let frozen = backend.snapshot().jobs.iter().find(|row| row.job_id == job).unwrap().accepted.intent.clone();
        fs::remove_dir(&output).map_err(|e| e.to_string())?;
        let icon_changed = Settings { tray_icon: TrayIconPreference::Apricot, cat_appearance: Some(crate::cat_appearance::CatAppearance::Apricot), shortcut: Default::default(), ..saved };
        assert_eq!(backend.save_settings(icon_changed.clone())?, icon_changed);
        let changed = Settings { theme: ThemePreference::Dark, language: LanguagePreference::Chinese, ..icon_changed };
        assert_eq!(backend.save_settings(changed.clone())?, changed);
        assert_eq!(Settings::load(&backend.shared.settings_path, defaults(root.path()))?, changed);
        let after = backend.snapshot();
        let intent = &after.jobs.iter().find(|row| row.job_id == job).unwrap().accepted.intent;
        assert_eq!(intent.quality, frozen.quality);
        assert_eq!(intent.output_dir, frozen.output_dir);
        let before = fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?;
        assert!(backend.save_settings(Settings { output_dir: root.path().join("missing"), ..changed.clone() }).is_err());
        assert_eq!(fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?, before);
        assert_eq!(backend.snapshot().settings, changed);
        Ok(())
    }
    pub(super) fn fake_backend(root: &std::path::Path) -> DownloadCoordinator {
        let model = Model::new(defaults(root));
        let snapshot = model.snapshot();
        DownloadCoordinator {
            shared: Arc::new(Shared { bandwidth: crate::download::bandwidth::Bandwidth::new(None),
                model: Mutex::new(model),
                published: Mutex::new(Arc::new(snapshot)),
                manager: Arc::new(RuntimeManager::new(root.into())),
            available: Mutex::new(Vec::new()),
                services: composition::services(root.into()),
                settings_path: root.join("defaults.json"),
                quality_cache: Default::default(),
            command_gate: Mutex::new(()),
                preparation_control: Mutex::new(Control::default()),
                preparation_generation: Mutex::new(0),
                preparation_owner_live: Mutex::new(false),
                #[cfg(target_os = "macos")]
                dispatch_progress: std::sync::atomic::AtomicU64::new(0),
                probe: Mutex::new(None),
                preparation_test: Mutex::new(None),
                dispatch_test_exit: std::sync::atomic::AtomicBool::new(false),
                preparation_test_joined: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }
    #[test]
    fn app_update_closes_admission_but_preserves_queued_work_and_settings() {
        let root = tempfile::tempdir().unwrap(); let backend = fake_backend(root.path());
        let id = backend.submit("https://youtu.be/00000000001".into()).unwrap();
        assert!(!backend.drain_for_app_update());
        let before = backend.snapshot();
        assert!(!before.stopping); assert!(!before.stopped);
        assert!(!before.jobs.iter().find(|j| j.job_id == id).unwrap().phase.terminal());
        assert!(backend.submit("https://youtu.be/00000000002".into()).is_err());
        assert!(backend.save_settings(defaults(root.path())).is_err());
        assert!(!backend.retry_preparation());
        assert!(matches!(backend.apply(QueueCommand::RestoreRecommended), CommandReply::Error(_)));
    }
    #[test]
    fn app_update_waits_for_each_actual_owner_barrier() {
        let root = tempfile::tempdir().unwrap();
        for barrier in ["preparing", "held", "owner-lost", "component-operation"] {
            let backend = fake_backend(root.path());
            {
                let mut model = lock(&backend.shared.model);
                match barrier {
                    "preparing" => model.preparing = true,
                    "held" => model.preparation_held = true,
                    "owner-lost" => model.preparation_owner_lost = true,
                    _ => model.update_preparing = true,
                }
            }
            assert!(!backend.drain_for_app_update(), "{barrier}");
            assert!(!backend.snapshot().stopping, "{barrier}");
        }
    }
    #[test]
    fn automatic_app_update_preserves_every_resource_owner_barrier() {
        let root = tempfile::tempdir().unwrap();
        for barrier in ["requested", "preparing", "held", "owner-lost", "component-operation", "pending-component"] {
            let backend = fake_backend(root.path());
            {
                let mut model = lock(&backend.shared.model);
                match barrier {
                    "requested" => model.preparation_requested = true,
                    "preparing" => { model.preparation_requested = false; model.preparing = true; }
                    "held" => { model.preparation_requested = false; model.preparation_held = true; }
                    "owner-lost" => { model.preparation_requested = false; model.preparation_owner_lost = true; }
                    "component-operation" => { model.preparation_requested = false; model.update_preparing = true; }
                    _ => { model.preparation_requested = false; model.update_request = Some(Default::default()); }
                }
            }
            assert!(!backend.begin_idle_app_update(), "{barrier}");
            assert!(!backend.snapshot().stopping, "{barrier}");
        }
    }
    #[test]
    fn app_update_does_not_treat_stop_request_as_resource_release() {
        let root = tempfile::tempdir().unwrap(); let backend = fake_backend(root.path());
        // This backend has no dispatcher: no owner can acknowledge completed joins.
        assert!(!backend.drain_for_app_update());
        assert!(backend.snapshot().stopping); assert!(!backend.snapshot().stopped);
    }
    fn success() -> Snapshot {
        Snapshot {
            phase: Phase::Success,
            resources_released: true,
            ..Default::default()
        }
    }
    fn temporary() -> Snapshot {
        Snapshot {
            phase: Phase::Failure,
            resources_released: true,
            failure: Some(native_diagnostics::classify(
                &Phase::Resolving,
                "resolve engine exit 1: ERROR: ConnectionResetError: connection reset by peer",
            )),
            ..Default::default()
        }
    }
    #[test]
    fn r8_engine_final_failure_is_terminal_and_never_restarts_the_job() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        for n in 1..=4 {
            model.accept(accepted(root.path(), n)?, None)?;
        }
        assert_eq!(
            (model.launch(), model.launch(), model.launch()),
            (Some(1), Some(2), Some(3))
        );
        assert_eq!(model.launch(), None);
        model.settled(1, temporary());
        let view = model.snapshot();
        assert_eq!(view.jobs[0].phase, JobPhase::Failure);
        assert_eq!(view.jobs[0].attempt, 1);
        assert_eq!(view.jobs[0].terminal_count, 1);
        assert_eq!(view.failures, 1);
        assert_eq!(view.active_slots, 2);
        assert_eq!(model.launch(), Some(4));
        assert_eq!(model.launch(), None);
        Ok(())
    }
    #[test]
    fn r8_diagnostic_has_no_application_attempt_budget_or_retry_delay() {
        let failure = native_diagnostics::classify(
            &Phase::Downloading,
            "transfer engine exit 1: ERROR: HTTP Error 429: Too Many Requests\nRetry-After: 123\n",
        );
        let text = diagnostics::copy_text(1, "youtube", &[failure]);
        assert!(!text.contains("Attempts:"));
        assert!(!text.contains("/6"));
        assert!(!text.contains("retry delay"));
    }
    #[test]
    fn legacy_fallback_record_keeps_one_job_one_terminal_and_two_safe_attempt_diagnostics() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        let accepted = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: "https://example.com/private?token=SECRET".into(), quality: Quality::Saver, output_dir: root.path().into() })?;
        let job = model.accept(accepted, None)?;
        assert_eq!(model.launch(), Some(job));
        let mut failure = diagnostics::known("E_ENGINE_FAILED", "resolve");
        failure.reason = "Cookie: SECRET".into();
        model.settled(job, Snapshot { phase: Phase::Failure, fallback: true, failure: Some(failure), ..Default::default() });
        let view = model.snapshot();
        assert_eq!(view.jobs.len(), 1);
        assert_eq!(view.jobs[0].phase, JobPhase::Failure);
        assert_eq!(view.jobs[0].terminal_count, 1);
        assert_eq!(view.jobs[0].attempt, 1);
        assert_eq!(view.active_slots, 0);
        assert_eq!(view.jobs[0].failure.as_ref().unwrap().code, "E_FALLBACK_FAILED");
        let diagnostic = diagnostics::copy_text(job, "generic", &model.records[&job].history);
        assert!(diagnostic.contains("Downloader: yt-dlp"));
        assert!(diagnostic.contains("Downloader: gallery-dl"));
        assert!(diagnostic.contains("E_UNSUPPORTED_URL [primary-resolve]"));
        assert!(diagnostic.contains("E_ENGINE_FAILED [fallback-resolve]"));
        assert!(!diagnostic.contains("SECRET"));
        assert!(!diagnostic.contains("example.com"));
        assert!(!view.jobs[0].message.contains("SECRET"));
        model.settled(job, success());
        assert_eq!(model.snapshot().jobs[0].terminal_count, 1);
        Ok(())
    }
    #[test]
    fn fifo_three_slots_keeps_held_until_joined_and_refills_in_order() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        for n in 1..=5 {
            model.accept(accepted(root.path(), n)?, None)?;
        }
        assert_eq!(
            (
                model.launch(),
                model.launch(),
                model.launch(),
                model.launch()
            ),
            (Some(1), Some(2), Some(3), None)
        );
        let held = model.records.get_mut(&1).ok_or("Missing Job")?;
        held.view.phase = JobPhase::Held;
        // Cancellation/terminal request alone is unable to release a retained owner.
        model.terminal(1, JobPhase::Cancelled);
        assert_eq!(model.active(), 3);
        assert_eq!(model.launch(), None);
        assert_eq!(model.snapshot().unfinished, 5);
        assert_eq!(model.snapshot().main_job, Some(1));
        model.settled(2, success());
        assert_eq!(model.launch(), Some(4));
        model.settled(3, success());
        assert_eq!(model.launch(), Some(5));
        assert_eq!(model.active(), 3);
        for job in [1, 4, 5] {
            model.settled(job, success());
        }
        assert_eq!(model.snapshot().unfinished, 0);
        assert!(
            model
                .snapshot()
                .jobs
                .iter()
                .all(|r| r.terminal_count == 1 && r.resources_released && !r.slot_owned)
        );
        let revision = model.revision;
        model.settled(1, temporary());
        assert_eq!(model.revision, revision);
        assert_eq!(model.snapshot().jobs[0].phase, JobPhase::Success);
        Ok(())
    }
    #[test]
    fn engine_observations_keep_one_job_and_slot_until_actual_owner_join() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut model = Model::new(defaults(root.path()));
        for n in 1..=4 {
            model.accept(accepted(root.path(), n)?, None)?;
        }
        assert_eq!(
            (model.launch(), model.launch(), model.launch()),
            (Some(1), Some(2), Some(3))
        );
        let runner = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let (release, wait) = std::sync::mpsc::channel();
        model.records.get_mut(&1).unwrap().running = Some(RunningAttempt {
            runner,
            owner: thread::spawn(move || {
                wait.recv().unwrap();
            }),
            seen_revision: 0,
            seen_settlements: 0,
        });
        for revision in 1..=3 {
            project_attempt(
                &mut model,
                1,
                &Snapshot {
                    job_id: 1,
                    attempt: 1,
                    revision,
                    phase: Phase::Downloading,
                    resources_released: false,
                    ..Default::default()
                },
            );
            let snapshot = model.snapshot();
            assert_eq!(snapshot.jobs.len(), 4);
            assert_eq!(snapshot.active_slots, 3);
            assert_eq!(snapshot.jobs[0].attempt, 1);
            assert_eq!(snapshot.jobs[0].terminal_count, 0);
            assert_eq!(model.launch(), None);
        }
        let mut final_failure = temporary();
        final_failure.job_id = 1;
        final_failure.attempt = 1;
        final_failure.revision = 4;
        project_attempt(&mut model, 1, &final_failure);
        assert_eq!(model.snapshot().jobs[0].phase, JobPhase::Downloading);
        assert_eq!(model.active(), 3);
        assert_eq!(model.launch(), None);
        release.send(()).unwrap();
        let running = model.records.get_mut(&1).unwrap().running.take().unwrap();
        running.owner.join().unwrap();
        model.settled(1, final_failure);
        assert_eq!(model.snapshot().jobs[0].phase, JobPhase::Failure);
        assert_eq!(model.snapshot().jobs[0].terminal_count, 1);
        assert_eq!(model.launch(), Some(4));
        assert_eq!(model.launch(), None);
        Ok(())
    }
    #[test]
    fn cancelling_pending_job_does_not_cancel_shared_preparation_until_stop() -> Result<(), String>
    {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        assert!(backend.cancel(job));
        assert!(!lock(&backend.shared.preparation_control).is_cancelled());
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), None);
            assert_eq!(model.records[&job].view.attempt, 0);
            assert_eq!(model.records[&job].view.phase, JobPhase::Cancelled);
        }
        backend.stop();
        assert!(lock(&backend.shared.preparation_control).is_cancelled());
        assert!(
            backend
                .submit("https://youtu.be/dQw4w9WgXcQ".into())
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn saved_defaults_are_atomic_frozen_and_failed_save_keeps_previous_acknowledged_values()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let out_a = root.path().join("a");
        let out_b = root.path().join("b");
        fs::create_dir(&out_a)
            .and_then(|_| fs::create_dir(&out_b))
            .map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let a = backend.save_settings(Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Saver,
            output_dir: out_a, theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        })?;
        let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let b = backend.save_settings(Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Highest,
            output_dir: out_b, theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        })?;
        let view = backend.snapshot();
        let accepted = &view
            .jobs
            .iter()
            .find(|r| r.job_id == job)
            .ok_or("Missing Job")?
            .accepted
            .intent;
        assert_eq!(accepted.quality, a.quality);
        assert_eq!(accepted.output_dir, a.output_dir);
        let future = backend.submit("https://youtu.be/dQw4w9WgXcQ".into())?;
        let future_view = backend.snapshot();
        let future_intent = &future_view.jobs.iter().find(|r| r.job_id == future)
            .ok_or("Missing future Job")?.accepted.intent;
        assert_eq!(future_intent.quality, b.quality);
        assert_eq!(future_intent.output_dir, b.output_dir);
        assert_eq!(
            Settings::load(&backend.shared.settings_path, defaults(root.path()))?,
            b
        );
        #[cfg(windows)]
        {
            let bytes = fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?;
            // Real Windows file share denial makes atomic replacement fail; old persisted file survives.
            use std::os::windows::fs::OpenOptionsExt;
            let guard = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&backend.shared.settings_path)
                .map_err(|e| e.to_string())?;
            assert!(backend.save_settings(a).is_err());
            assert_eq!(backend.snapshot().settings, b);
            assert_eq!(
                fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?,
                bytes
            );
            drop(guard);
        }
        assert_eq!(
            Settings::load(&backend.shared.settings_path, defaults(root.path()))?,
            b
        );
        Ok(())
    }
    #[test]
    fn per_job_options_leave_defaults_untouched_and_retry_preserves_them() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let default_dir = root.path().join("default");
        let override_dir = root.path().join("override");
        fs::create_dir(&default_dir).and_then(|_| fs::create_dir(&override_dir)).map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let defaults = backend.save_settings(Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Balanced, output_dir: default_dir,
            theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        })?;
        let settings_bytes = fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?;
        let job = match backend.apply(QueueCommand::SubmitWithOptions {
            clip: None,
            url: "https://youtu.be/jNQXAC9IVRw".into(), quality: Some(Quality::Highest),
            output_dir: Some(override_dir.clone()),
        }) {
            CommandReply::Accepted(job) => job,
            reply => return Err(format!("Expected acceptance: {reply:?}")),
        };
        assert!(backend.submit_with_options("https://youtu.be/abcdefghijk".into(), None, Some(root.path().join("missing"))).is_err());
        let ordinary = backend.submit("https://youtu.be/dQw4w9WgXcQ".into())?;
        let view = backend.snapshot();
        assert_eq!(view.settings, defaults);
        assert_eq!(fs::read(&backend.shared.settings_path).map_err(|e| e.to_string())?, settings_bytes);
        let intent = &view.jobs.iter().find(|j| j.job_id == job).ok_or("missing override job")?.accepted.intent;
        assert_eq!(intent.quality, Quality::Highest);
        assert_eq!(intent.output_dir, override_dir.canonicalize().map_err(|e| e.to_string())?);
        let intent = &view.jobs.iter().find(|j| j.job_id == ordinary).ok_or("missing ordinary job")?.accepted.intent;
        assert_eq!(intent.quality, defaults.quality);
        assert_eq!(intent.output_dir, defaults.output_dir);
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.settled(job, Snapshot { phase: Phase::Failure, resources_released: true, ..Default::default() });
            backend.shared.publish(&model);
        }
        let retry = backend.retry(job)?;
        let view = backend.snapshot();
        let intent = &view.jobs.iter().find(|j| j.job_id == retry).ok_or("missing retry job")?.accepted.intent;
        assert_eq!(intent.quality, Quality::Highest);
        assert_eq!(intent.output_dir, override_dir.canonicalize().map_err(|e| e.to_string())?);
        assert_eq!(view.settings, defaults);
        Ok(())
    }
    #[test]
    fn manual_retry_creates_new_job_with_original_values_identity_and_double_click_dedup()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let metadata = json!({"id":"jNQXAC9IVRw","extractor_key":"Youtube","title":"public"});
        let identity = lock(&backend.shared.model)
            .records
            .get(&job)
            .ok_or("Missing Job")?
            .view
            .accepted
            .identity(&metadata)?;
        admit_fixture(&backend.shared, job, &identity, &metadata)?;
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.settled(
                job,
                Snapshot {
                    phase: Phase::Failure,
                    failure: Some(native_diagnostics::classify(
                        &Phase::Resolving,
                        "HTTP Error 403: Forbidden",
                    )),
                    resources_released: true,
                    ..Default::default()
                },
            );
            backend.shared.publish(&model);
        }
        backend.save_settings(Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Saver,
            output_dir: root.path().into(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        })?;
        let new = backend.retry(job)?;
        assert!(new > job);
        assert!(backend.retry(job).is_err());
        let view = backend.snapshot();
        assert_eq!(view.jobs[0].phase, JobPhase::Failure);
        assert_eq!(view.jobs[0].terminal_count, 1);
        assert_eq!(view.jobs[1].accepted.intent.quality, Quality::Balanced);
        assert_eq!(view.jobs[1].attempt, 0);
        let changed = Identity {
            id: "dQw4w9WgXcQ".into(),
            site: super::super::request::Site::Youtube,
            part: None,
            title: "changed".into(),
        };
        assert!(admit_fixture(&backend.shared, new, &changed, &metadata).is_err());
        assert!(
            backend
                .submit("https://youtube.com/shorts/jNQXAC9IVRw".into())
                .is_err()
        );
        assert!(backend.diagnostic(job)?.contains("E_HTTP_FORBIDDEN"));
        assert!(backend.diagnostic(new).is_err());
        Ok(())
    }
    #[test]
    fn aliases_admit_only_one_transfer_and_ambiguous_parts_never_get_identity() -> Result<(), String>
    {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let av = backend.submit("https://bilibili.com/video/av170001?p=2".into())?;
        let bv = backend.submit("https://bilibili.com/video/BV17x411w7KC?p=2".into())?;
        let short = backend.submit("https://b23.tv/AbCd12?p=2".into())?;
        let metadata = json!({"id":"BV17x411w7KC_p2","extractor_key":"BiliBili","title":"public","_old_archive_ids":["bilibili 170001_part2"]});
        let identity = lock(&backend.shared.model)
            .records
            .get(&av)
            .ok_or("Missing Job")?
            .view
            .accepted
            .identity(&metadata)?;
        assert!(admit_fixture(&backend.shared, bv, &identity, &metadata).is_err()); // unresolved earlier av wins
        admit_fixture(&backend.shared, av, &identity, &metadata)?;
        assert!(admit_fixture(&backend.shared, short, &identity, &metadata).is_err());
        assert!(
            backend
                .submit("https://bilibili.com/video/BV17x411w7KC?p=2".into())
                .is_err()
        );
        let unparted = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://b23.tv/AbCd12".into(),
            quality: Quality::Saver,
            output_dir: root.path().into(),
        })?;
        assert!(unparted.identity(&metadata).is_err());
        assert!(
            unparted
                .identity(&json!({"entries":[metadata.clone()]}))
                .is_err()
        );
        assert!(
            unparted
                .identity(
                    &json!({"id":"BV17x411w7KC_pbad","extractor_key":"BiliBili","title":"unknown"})
                )
                .is_err()
        );
        for url in [
            "https://b23.tv/AbCd12?p=1&p=2",
            "https://b23.tv/AbCd12?p=0",
        ] {
            assert!(backend.submit(url.into()).is_err());
        }
        let generic = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://other.example/BV17x411w7KC".into(),
            quality: Quality::Saver,
            output_dir: root.path().into(),
        })?;
        assert!(matches!(generic.object, crate::download::request::Object::Generic { .. }));
        assert_eq!(generic.identity(&metadata)?.site, crate::download::request::Site::Generic);
        Ok(())
    }
    #[test]
    fn conservative_failure_classification_and_copy_privacy_ignore_attacker_controlled_fields() {
        for raw in [
            "HTTP Error 403: Forbidden",
            "429 http number without status evidence",
            "C:\\Users\\secret\\token.txt",
            "https://cdn.example/signed-secret-path?token=SECRET",
            "Authorization: Bearer SECRET",
            "Cookie: SID=SECRET",
        ] {
            let failure = native_diagnostics::classify(&Phase::Resolving, raw);
            let safe = diagnostics::copy_text(1, "youtube", &[failure]);
            assert!(!safe.contains("SECRET"));
        }
        let attack = Failure {
            downloader: None,
            candidate_failure: None,
            engine: None,
            context: None,
            code: "E_UNKNOWN\nCookie: SECRET".into(),
            stage: "transfer https://cdn/signed?x=SECRET".into(),
            reason: "C:\\Users\\secret\\private".into(),
            suggestion: "Authorization: SECRET".into(),
        };
        let text = diagnostics::copy_text(8, "https://proxy:password@secret", &vec![attack; 200]);
        for forbidden in [
            "SECRET",
            "secret",
            "Cookie",
            "Authorization",
            "://",
            "C:\\",
            "token=",
        ] {
            assert!(!text.contains(forbidden), "{forbidden}");
        }
        assert!(text.len() <= 4096);
        assert_eq!(text.matches("Failure ").count(), 6);
        assert!(
            diagnostics::safe_title("public https://cdn/signed?token=secret C:\\Users\\private")
                .contains("[redacted]")
        );
    }
    #[test]
    fn copy_command_keeps_typed_failure_facts_and_actual_runtime_identity() -> Result<(), String> {
        let root = tempfile::tempdir().unwrap();
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        let mut failure = native_diagnostics::classify(&Phase::Downloading,
            "transfer engine exit 17: ERROR: HTTP Error 403: Forbidden Cookie: PRIVATE https://cdn.example/?token=PRIVATE");
        failure.context = Some(diagnostics::FailureContext {
            job_id: job, attempt: 1, occurred_at_ms: 1_795_000_000_000,
            runtime_digest: Some("a".repeat(64)), runtime_versions: vec![("yt-dlp".into(), "2099.01.01".into())],
            executable_sha256: Some("b".repeat(64)),
        });
        let persisted = serde_json::to_vec(&failure.safe()).unwrap();
        let failure: Failure = serde_json::from_slice(&persisted).unwrap();
        {
            let mut model = lock(&backend.shared.model);
            assert_eq!(model.launch(), Some(job));
            model.settled(job, Snapshot { failure: Some(failure.clone()), phase: Phase::Failure, engine: Some(super::super::contract::Downloader::YtDlp),
                resources_released: true, ..Default::default() });
        }
        let CommandReply::Diagnostic(text) = backend.apply(QueueCommand::CopyDiagnostic(job)) else { panic!("copy refused") };
        for fact in ["[transfer]", "Attempt: 1", "Failure time:", "Engine exit code: 17", "HTTP 403 (reported by downloader",
            "Actual runtime: yt-dlp 2099.01.01", &format!("Runtime digest: {}", "a".repeat(64)), &format!("EXE SHA256: {}", "b".repeat(64))] {
            assert!(text.contains(fact), "{fact}: {text}");
        }
        assert!(!text.contains("PRIVATE") && !text.contains("://") && !text.contains("Cookie"));
        let mut legacy = serde_json::to_value(failure).unwrap();
        legacy.as_object_mut().unwrap().remove("engine");
        legacy.as_object_mut().unwrap().remove("context");
        let legacy: Failure = serde_json::from_value(legacy).unwrap();
        assert!(legacy.engine.is_none() && legacy.context.is_none());
        assert!(diagnostics::copy_text(job, "youtube", &[legacy]).contains("Engine exit/report: unknown"));
        Ok(())
    }
    #[test]
    fn opaque_http_failure_copy_does_not_invent_headers_or_application_recovery() {
        let limited = native_diagnostics::classify(
            &Phase::Downloading,
            "transfer engine exit 1: ERROR: HTTP Error 429: Too Many Requests\nRetry-After: 123\n",
        );
        assert_eq!(limited.code, "E_RATE_LIMIT");
        let text = diagnostics::copy_text(1, "youtube", &[limited]);
        assert!(!text.contains("Retry-After"));
        assert!(!text.contains("123"));
        assert!(!text.contains("retry delay"));
    }
    #[test]
    fn exact_private_video_error_is_access_denied_but_debug_url_status_cannot_trigger_retry() {
        let private = native_diagnostics::classify(
            &Phase::Resolving,
            "resolve engine exit 1: [debug] fixed runtime\nERROR: [youtube] 2lAe1cqCOXo: Private video\n",
        );
        assert_eq!(private.code, "E_ACCESS_DENIED");

        let attacker = native_diagnostics::classify(
            &Phase::Resolving,
            "resolve engine exit 1: [debug] Command-line config: ['https://youtube.com/watch?v=jNQXAC9IVRw&title=HTTP Error 429: Too Many Requests']\nERROR: [youtube] jNQXAC9IVRw: Unexpected object schema\n",
        );
        assert_eq!(attacker.code, "E_ENGINE_FAILED");

        let forbidden = native_diagnostics::classify(
            &Phase::Downloading,
            "transfer engine exit 1: [debug] fixed runtime\nERROR: unable to download video: HTTP Error 403: Forbidden\n",
        );
        assert_eq!(forbidden.code, "E_HTTP_FORBIDDEN");
    }
    fn wait_until(
        backend: &DownloadCoordinator,
        check: impl Fn(&QueueSnapshot) -> bool,
    ) -> Result<QueueSnapshot, String> {
        let start = Instant::now();
        loop {
            let view = backend.snapshot();
            if check(&view) {
                return Ok(view);
            }
            if start.elapsed() > Duration::from_secs(90) {
                return Err(format!("Timed out: {view:?}"));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    #[test]
    fn bilibili_single_and_explicit_first_part_are_not_guessed_equivalent()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let single = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://bilibili.com/video/BV17x411w7KC".into(),
            quality: Quality::Saver,
            output_dir: root.path().into(),
        })?;
        let part = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://bilibili.com/video/BV17x411w7KC?p=1".into(),
            quality: Quality::Saver,
            output_dir: root.path().into(),
        })?;
        assert_ne!(
            single.object.provisional_key(),
            part.object.provisional_key()
        );
        let meta = json!({"id":"BV17x411w7KC","extractor_key":"BiliBili","title":"single"});
        assert!(single.identity(&meta).is_ok());
        assert!(part.identity(&meta).is_err());
        Ok(())
    }
    #[test]
    fn corrupt_saved_defaults_are_reported_instead_of_acknowledging_an_unsaved_fallback()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = root.path().join("defaults.json");
        fs::write(&path, b"{broken-private-path").map_err(|e| e.to_string())?;
        let error = Settings::load(&path, defaults(root.path()))
            .err()
            .ok_or("Corrupt settings unexpectedly loaded")?;
        assert!(error.contains("E_SETTINGS_READ"));
        assert!(!error.contains("private"));
        Ok(())
    }
    #[test]
    fn preparation_started_panic_refuses_phantom_cleanup_and_stop() -> Result<(), String> {
        use std::sync::atomic::Ordering;
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        *lock(&backend.shared.preparation_test) = Some(Arc::new(|_, _| {
            panic!("test-only started preparation panic, no native process");
        }));
        // Startup preparation can now fail before later admission. Seed the pending
        // Job before starting the owner to test the intended unresolved-Job barrier.
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        struct DispatchGuard(Arc<Shared>);
        impl Drop for DispatchGuard {
            fn drop(&mut self) {
                self.0.dispatch_test_exit.store(true, Ordering::Release);
            }
        }
        let guard = DispatchGuard(backend.shared.clone());
        let started = Instant::now();
        while !backend
            .shared
            .preparation_test_joined
            .load(Ordering::Acquire)
        {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "preparation join deadline"
            );
            thread::sleep(Duration::from_millis(5));
        }
        let control = lock(&backend.shared.preparation_control).clone();
        let epoch = control.cleanup_revision();
        assert!(
            !backend.retry_cleanup(0),
            "finished/unwound owner cannot receive cleanup retry"
        );
        assert_eq!(control.cleanup_revision(), epoch);
        let view = backend.snapshot();
        assert!(view.preparation_owner_lost);
        assert!(!view.preparing);
        assert!(!view.preparation_held);
        assert_eq!(view.unfinished, 1);
        assert!(!view.jobs[0].resources_released);
        assert!(!backend.cancel(job));
        assert!(!backend.snapshot().jobs[0].cancellation_requested);
        let error = backend
            .submit("https://youtu.be/00000000002".into())
            .unwrap_err();
        assert!(error.starts_with("E_RUNTIME_OWNER_LOST"));
        assert_eq!(backend.snapshot().jobs.len(), 1);
        backend.stop();
        let view = backend.snapshot();
        assert!(!view.stopped);
        assert!(!view.jobs[0].cancellation_requested);
        assert!(!view.jobs[0].phase.terminal());
        assert_eq!(view.jobs[0].job_id, job);
        assert_eq!(view.jobs[0].terminal_count, 0);
        drop(guard);
        let started = Instant::now();
        while !owner.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        owner.join().map_err(|_| "test dispatcher panicked")?;
        Ok(())
    }
    #[test]
    fn preparation_unwind_clears_retry_recipient_before_dispatch_can_join() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        let job = backend.submit("https://youtu.be/00000000001".into())?;
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || {
            *lock(&shared.preparation_owner_live) = true;
            let _recipient = PreparationOwnerGuard(shared.clone());
            // Only seed a stale observer bit to test refusal, not native Held recovery.
            lock(&shared.model).preparation_held = true;
            panic!("test-only unwind before dispatcher join");
        });
        let started = Instant::now();
        while !owner.is_finished() {
            assert!(started.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            backend.snapshot().preparation_owner_lost,
            "unwind must be recognized before dispatcher join"
        );
        assert!(!lock(&backend.shared.model).preparation_held);
        assert!(!*lock(&backend.shared.preparation_owner_live));
        let control = lock(&backend.shared.preparation_control).clone();
        let epoch = control.cleanup_revision();
        assert!(!backend.retry_cleanup(0));
        assert_eq!(control.cleanup_revision(), epoch);
        assert!(!backend.snapshot().preparation_held);
        assert!(
            !backend.cancel(job),
            "pre-join unwind must not become a released terminal during Cancel"
        );
        let error = backend
            .submit("https://youtu.be/00000000002".into())
            .unwrap_err();
        assert!(error.starts_with("E_RUNTIME_OWNER_LOST"));
        assert_eq!(
            backend.snapshot().jobs.len(),
            1,
            "pre-join unwind cannot admit a new pending Job"
        );
        backend.stop();
        let view = backend.snapshot();
        let pending = view
            .jobs
            .iter()
            .find(|record| record.job_id == job)
            .unwrap();
        assert!(
            !pending.phase.terminal(),
            "pre-join unwind must not become a released terminal during Stop"
        );
        assert!(!pending.resources_released);
        assert_eq!(pending.terminal_count, 0);
        assert_eq!(view.unfinished, 1);
        assert!(!view.stopped);
        assert!(owner.join().is_err());
        Ok(())
    }
    #[test]
    fn preparation_cleanup_zero_refuses_stale_held_without_a_live_recipient() -> Result<(), String>
    {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(root.path());
        assert!(!backend.retry_cleanup(0));
        {
            let mut model = lock(&backend.shared.model);
            model.preparing = true;
            model.preparation_held = true;
            backend.shared.publish(&model);
        }
        let control = lock(&backend.shared.preparation_control).clone();
        let baseline = control.cleanup_revision();
        assert!(!backend.retry_cleanup(0));
        assert_eq!(control.cleanup_revision(), baseline);
        let view = backend.snapshot();
        assert!(!view.preparation_held);
        assert!(view.preparing);
        assert!(!view.stopped);
        assert_eq!(view.active_slots, 0);
        assert!(view.jobs.is_empty());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    fn native_shared_preparation_held_retry_waits_for_settlement_and_outer_join()
    -> Result<(), String> {
        use super::super::process_supervisor::{
            ProcessSpec, SettlementFacts, run_with_test_query_failure,
        };
        use std::sync::atomic::{AtomicBool, Ordering};
        let native_root = preparation_fixture::case("queue-shared-preparation-held");
        let output = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = fake_backend(output.path());
        let query_failure = Arc::new(AtomicBool::new(true));
        let hold_completion = Arc::new(AtomicBool::new(true));
        let facts = Arc::new(Mutex::new(None::<SettlementFacts>));
        let recorded = facts.clone();
        let query = query_failure.clone();
        let finish = hold_completion.clone();
        let spec = ProcessSpec {
            executable: preparation_fixture::fixture(),
            args: vec![
                "tree".into(),
                native_root.join("markers.txt").to_string_lossy().into(),
            ],
            cwd: native_root.clone(),
            env: vec![("PATH".into(), String::new())],
            stdout_limit: 4 * 1024 * 1024,
            stderr_limit: 1024 * 1024,
            timeout: None,
        };
        *lock(&backend.shared.preparation_test) = Some(Arc::new(move |control, observer| {
            let callback_facts = recorded.clone();
            let outcome = run_with_test_query_failure(
                spec.clone(),
                &control,
                Arc::new(move |event| {
                    let settled = match &event {
                        ProcessObservation::Settled(facts) => Some(facts.clone()),
                        _ => None,
                    };
                    observer(event);
                    if let Some(facts) = settled {
                        *lock(&callback_facts) = Some(facts);
                    }
                }),
                query.clone(),
            );
            preparation_fixture::write_record(
                &spec.cwd,
                "native-run-result.txt",
                format!("{outcome:#?}"),
            );
            let started = Instant::now();
            while finish.load(Ordering::Acquire) {
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "test-only outer completion gate"
                );
                thread::sleep(Duration::from_millis(5));
            }
            Err(native_diagnostics::classify(
                &Phase::Preparing,
                "Cancelled after native test preparation settlement",
            ))
        }));
        struct Recovery {
            shared: Arc<Shared>,
            query: Arc<AtomicBool>,
            finish: Arc<AtomicBool>,
        }
        impl Drop for Recovery {
            fn drop(&mut self) {
                self.query.store(false, Ordering::Release);
                self.finish.store(false, Ordering::Release);
                let control = lock(&self.shared.preparation_control).clone();
                control.cancel();
                control.retry_cleanup();
                self.shared
                    .dispatch_test_exit
                    .store(true, Ordering::Release);
            }
        }
        let _recovery = Recovery {
            shared: backend.shared.clone(),
            query: query_failure.clone(),
            finish: hold_completion.clone(),
        };
        let shared = backend.shared.clone();
        let owner = thread::spawn(move || dispatch(shared));
        backend.submit("https://youtu.be/00000000003".into())?;
        let marker = native_root.join("markers.txt");
        preparation_fixture::wait_for(
            || backend.snapshot().preparation_held && preparation_fixture::tree_ready(&marker),
            "real shared preparation Held tree",
        );
        let handles = preparation_fixture::retain_tree(&marker);
        assert_eq!(handles.len(), 3);
        assert!(handles.iter().all(|handle| !handle.stopped()));
        let view = backend.snapshot();
        assert!(view.preparing);
        assert!(!view.preparation_owner_lost);
        assert_eq!(view.active_slots, 0);
        assert!(!backend.drain_for_app_update());
        assert!(!backend.snapshot().stopping);
        assert!(handles.iter().all(|handle| !handle.stopped()));
        assert!(!lock(&backend.shared.preparation_control).is_cancelled());
        preparation_fixture::write_record(&native_root, "app-update-deferred.txt",
            "Update admission closed; real Held tree remains alive and uncancelled; switching refused");
        backend.stop();
        assert!(backend.retry_cleanup(0));
        thread::sleep(Duration::from_millis(75));
        assert!(
            !backend.snapshot().stopped,
            "failed native query cannot authorize stop"
        );
        assert!(lock(&facts).is_none());
        query_failure.store(false, Ordering::Release);
        assert!(backend.retry_cleanup(0));
        preparation_fixture::wait_for(|| lock(&facts).is_some(), "native settlement facts");
        let settled = lock(&facts).clone().ok_or("Missing native facts")?;
        assert!(settled.resources_releasable());
        assert!(settled.membership_verified_before_resume);
        assert!(handles.iter().all(|handle| handle.stopped()));
        assert!(
            !backend.snapshot().stopped,
            "native settlement alone is not outer owner join"
        );
        assert!(
            !backend
                .shared
                .preparation_test_joined
                .load(Ordering::Acquire)
        );
        assert!(
            !backend.retry_cleanup(0),
            "settled native process is no longer Held despite the still-live outer thread"
        );
        // An owner whose native Held process has settled is completing, not a cleanup recipient.
        hold_completion.store(false, Ordering::Release);
        preparation_fixture::wait_for(|| backend.snapshot().stopped, "outer join then stopped");
        assert!(
            !backend.snapshot().preparation_owner_lost,
            "normal Err with settled facts is not an outer unwind"
        );
        assert!(
            backend
                .shared
                .preparation_test_joined
                .load(Ordering::Acquire)
        );
        assert!(!backend.retry_cleanup(0));
        preparation_fixture::wait_for(|| owner.is_finished(), "queue owner exit");
        owner
            .join()
            .map_err(|_| "Native shared preparation dispatcher panic")?;
        preparation_fixture::write_record(
            &native_root,
            "facts.txt",
            format!("{settled:#?}\nfinal={:#?}", backend.snapshot()),
        );
        Ok(())
    }
    #[cfg(windows)]
    fn run_attempt_retention(owner_panic: bool) -> Result<(), String> {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
        let output = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = composition::download_coordinator(
            root.clone(), output.path().join("settings.json"), defaults(output.path()),
        )?;
        let query_failure = Arc::new(AtomicBool::new(true));
        *lock(&backend.shared.probe) = Some(Arc::new(super::super::TestProbe {
            query_failure: query_failure.clone(), owner_panic, stage_cleanup: false,
        }));
        let url = "https://youtu.be/jNQXAC9IVRw";
        let job = backend.submit(url.into())?;
        let held = wait_until(&backend, |v| v.jobs[0].phase == JobPhase::Held)?;
        assert_eq!(held.active_slots, 1);
        assert_eq!(held.jobs[0].terminal_count, 0);
        assert!(!held.jobs[0].resources_released);
        let runner = lock(&backend.shared.model).records[&job].running.as_ref().unwrap().runner.clone();
        let retained = runner.snapshot();
        let workspace = retained.workspace.ok_or("Held lost workspace")?;
        let deno = root.join(format!("runtime-{}", retained.runtime_digest.ok_or("Held lost lease")?)).join("deno.exe");
        assert!(workspace.is_dir());
        assert!(fs::OpenOptions::new().write(true).open(&deno).is_err());
        assert!(backend.submit(url.into()).is_err(), "Held object remains admitted");
        assert!(!backend.retry_cleanup(job + 1));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(backend.snapshot().jobs[0].phase, JobPhase::Held);
        assert!(workspace.is_dir());
        query_failure.store(false, Ordering::Release);
        assert!(backend.retry_cleanup(job));
        let terminal = wait_until(&backend, |v| v.jobs[0].phase == JobPhase::Failure)?;
        assert!(terminal.jobs[0].resources_released);
        assert_eq!(terminal.jobs[0].terminal_count, 1);
        assert_eq!(terminal.active_slots, 0);
        assert!(terminal.jobs[0].events.iter().any(|event| event.kind == "attempt-joined-slot-release"));
        assert!(!workspace.exists());
        assert!(runner.snapshot().workspace.is_none());
        assert!(!backend.cancel(job));
        // The shared queue lease remains live until Stop joins all owners.
        assert!(fs::OpenOptions::new().write(true).open(&deno).is_err());
        backend.stop();
        wait_until(&backend, |v| v.stopped)?;
        assert!(fs::OpenOptions::new().write(true).open(deno).is_ok());
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires genuine production-prepared cache via AMEOW_RUNTIME_TEST_ROOT"]
    fn coordinator_retains_real_runtime_and_workspace_while_process_held() -> Result<(), String> {
        run_attempt_retention(false)
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires genuine production-prepared cache via AMEOW_RUNTIME_TEST_ROOT"]
    fn coordinator_owner_unwind_retains_real_runtime_until_explicit_cleanup() -> Result<(), String> {
        run_attempt_retention(true)
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires genuine production-prepared cache via AMEOW_RUNTIME_TEST_ROOT"]
    fn destination_cleanup_failure_retains_stage_runtime_workspace_and_requires_retry() -> Result<(), String> {
        let root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
        let output = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = composition::download_coordinator(
            root.clone(), output.path().join("settings.json"), defaults(output.path()),
        )?;
        *lock(&backend.shared.probe) = Some(Arc::new(super::super::TestProbe {
            query_failure: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            owner_panic: false, stage_cleanup: true,
        }));
        let url = "https://youtu.be/jNQXAC9IVRw";
        let job = backend.submit(url.into())?;
        let held = wait_until(&backend, |v| v.jobs[0].phase == JobPhase::Held)?;
        let runner = lock(&backend.shared.model).records[&job].running.as_ref().unwrap().runner.clone();
        let retained = runner.snapshot();
        let partial = retained.destination_stage.ok_or("Held lost exact partial")?;
        let workspace = retained.workspace.ok_or("Held lost workspace")?;
        let deno = root.join(format!("runtime-{}", retained.runtime_digest.ok_or("Held lost lease")?)).join("deno.exe");
        assert_eq!(held.active_slots, 1);
        assert_eq!(held.jobs[0].terminal_count, 0);
        assert!(!held.jobs[0].resources_released);
        assert!(partial.is_file());
        assert!(workspace.is_dir());
        assert!(backend.submit(url.into()).is_err());
        assert!(fs::OpenOptions::new().write(true).open(&deno).is_err());
        backend.stop();
        assert!(backend.submit(url.into()).is_err());
        assert!(backend.retry_cleanup(job));
        thread::sleep(Duration::from_millis(100));
        let stopping = backend.snapshot();
        assert!(!stopping.stopped);
        assert_eq!(stopping.jobs[0].phase, JobPhase::Held);
        assert_eq!(stopping.active_slots, 1);
        assert!(partial.exists());
        clear_fixture_readonly(&partial)?;
        thread::sleep(Duration::from_millis(100));
        assert_eq!(backend.snapshot().jobs[0].phase, JobPhase::Held);
        assert!(partial.exists(), "clearing the obstruction alone must not retry cleanup");
        assert!(backend.retry_cleanup(job));
        let stopped = wait_until(&backend, |v| v.stopped)?;
        assert_eq!(stopped.jobs[0].phase, JobPhase::Cancelled);
        assert_eq!(stopped.jobs[0].terminal_count, 1);
        assert!(stopped.jobs[0].resources_released);
        assert_eq!(stopped.active_slots, 0);
        assert!(stopped.jobs[0].events.iter().any(|event| event.kind == "attempt-joined-slot-release"));
        assert!(runner.snapshot().destination_stage.is_none());
        assert!(!partial.exists());
        assert!(!workspace.exists());
        assert!(fs::OpenOptions::new().write(true).open(deno).is_ok());
        assert!(!backend.retry_cleanup(job));
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires genuine production-prepared cache via AMEOW_RUNTIME_TEST_ROOT"]
    fn native_queued_destination_disappearance_fails_without_substituting_new_defaults()
    -> Result<(), String> {
        let root =
            PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
        let output = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = composition::download_coordinator(
            root,
            output.path().join("defaults.json"),
            defaults(output.path()),
        )?;
        *lock(&backend.shared.probe) = Some(Arc::new(super::super::TestProbe {
            query_failure: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            owner_panic: false,
            stage_cleanup: true,
        }));
        for n in 1..=3 {
            backend.submit(format!("https://youtu.be/{n:011}"))?;
        }
        wait_until(&backend, |v| {
            v.active_slots == 3 && v.jobs.iter().all(|j| j.phase == JobPhase::Held)
        })?;
        let destination = output.path().join("queued-destination");
        fs::create_dir(&destination).map_err(|e| e.to_string())?;
        let frozen = backend.save_settings(Settings { download: Default::default(), encoding: Default::default(),
            quality: Quality::Saver,
            output_dir: destination.clone(), theme: Default::default(), language: Default::default(), tray_icon: Default::default(), cat_appearance: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default(), shortcut: Default::default(),
        })?;
        let queued = backend.submit("https://youtu.be/jNQXAC9IVRw".into())?;
        fs::remove_dir(&destination).map_err(|e| e.to_string())?;
        backend.save_settings(defaults(output.path()))?;
        let stages: Vec<_> = {
            let model = lock(&backend.shared.model);
            model
                .records
                .values()
                .filter_map(|r| {
                    r.running
                        .as_ref()
                        .map(|a| (r.view.job_id, a.runner.snapshot().destination_stage))
                })
                .collect()
        };
        for (job, stage) in stages {
            let stage = stage.ok_or("Missing exact stage")?;
            clear_fixture_readonly(&stage)?;
            assert!(backend.retry_cleanup(job));
        }
        let finished = wait_until(&backend, |v| v.unfinished == 0)?;
        let job = finished
            .jobs
            .iter()
            .find(|j| j.job_id == queued)
            .ok_or("Missing queued Job")?;
        assert_eq!(job.phase, JobPhase::Failure);
        assert_eq!(job.attempt, 1);
        assert_eq!(
            job.failure
                .as_ref()
                .ok_or("Missing classified failure")?
                .code,
            "E_STORAGE"
        );
        assert_eq!(job.accepted.intent.output_dir, frozen.output_dir);
        assert_eq!(job.accepted.intent.quality, Quality::Saver);
        assert!(job.delivered.is_none());
        assert!(job.identity.is_none());
        assert!(
            job.events
                .iter()
                .all(|event| !event.kind.starts_with("process-settled:"))
        );
        backend.stop();
        wait_until(&backend, |v| v.stopped)?;
        Ok(())
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires genuine production-prepared cache via AMEOW_RUNTIME_TEST_ROOT"]
    fn native_held_three_slots_stop_retains_exact_partials_until_cleanup_and_join()
    -> Result<(), String> {
        let root =
            PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
        let output = tempfile::tempdir().map_err(|e| e.to_string())?;
        let backend = composition::download_coordinator(
            root.clone(),
            output.path().join("defaults.json"),
            defaults(output.path()),
        )?;
        *lock(&backend.shared.probe) = Some(Arc::new(super::super::TestProbe {
            query_failure: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            owner_panic: false,
            stage_cleanup: true,
        }));
        for n in 1..=4 {
            backend.submit(format!("https://youtu.be/{n:011}"))?;
        }
        let held = wait_until(&backend, |v| {
            v.active_slots == 3 && v.jobs.iter().filter(|j| j.phase == JobPhase::Held).count() == 3
        })?;
        assert_eq!(held.jobs[3].attempt, 0);
        assert_eq!(held.jobs[3].phase, JobPhase::Queued);
        assert!(backend.cancel(2));
        {
            let model = lock(&backend.shared.model);
            for job in [1, 3] {
                assert!(
                    !lock(
                        &model
                            .records
                            .get(&job)
                            .ok_or("Missing Job")?
                            .running
                            .as_ref()
                            .ok_or("Missing attempt")?
                            .runner
                            .state
                    )
                    .control
                    .is_cancelled()
                );
            }
        }
        let mut owned = Vec::new();
        {
            let model = lock(&backend.shared.model);
            for record in model.records.values().filter(|r| r.view.slot_owned) {
                let snapshot = record
                    .running
                    .as_ref()
                    .ok_or("Missing owner")?
                    .runner
                    .snapshot();
                owned.push((
                    record.view.job_id,
                    snapshot.destination_stage.ok_or("Lost partial")?,
                    snapshot.workspace.ok_or("Lost workspace")?,
                    snapshot.runtime_digest.ok_or("Lost lease")?,
                ));
            }
        }
        backend.stop();
        thread::sleep(Duration::from_millis(100));
        let stopping = backend.snapshot();
        assert!(!stopping.stopped);
        assert_eq!(stopping.active_slots, 3);
        assert_eq!(stopping.jobs[3].phase, JobPhase::Cancelled);
        for (job, partial, workspace, digest) in &owned {
            assert!(partial.is_file());
            assert!(workspace.is_dir());
            assert!(
                fs::OpenOptions::new()
                    .write(true)
                    .open(root.join(format!("runtime-{digest}")).join("deno.exe"))
                    .is_err()
            );
            clear_fixture_readonly(partial)?;
            assert!(backend.retry_cleanup(*job));
        }
        let stopped = wait_until(&backend, |v| v.stopped)?;
        assert_eq!(stopped.active_slots, 0);
        assert!(
            stopped
                .jobs
                .iter()
                .all(|j| j.terminal_count == 1 && j.resources_released)
        );
        for (_, partial, workspace, digest) in owned {
            assert!(!partial.exists());
            assert!(!workspace.exists());
            assert!(
                fs::OpenOptions::new()
                    .write(true)
                    .open(root.join(format!("runtime-{digest}")).join("deno.exe"))
                    .is_ok()
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QueueSnapshot {
    #[serde(default)]
    pub browser_sessions: crate::browser_sessions::Status,
    pub revision: u64,
    #[serde(default)]
    pub runtime_update: super::runtime_update::RuntimeUpdateSnapshot,
    pub jobs: Vec<JobSnapshot>,
    pub settings: Settings,
    pub unfinished: usize,
    pub failures: usize,
    pub active_slots: usize,
    pub preparing: bool,
    pub preparation: PreparationSnapshot,
    pub preparation_held: bool,
    /// The outer preparation owner unwound without verified process/file settlement facts.
    pub preparation_owner_lost: bool,
    #[serde(default)]
    pub verified_runtime_versions: Vec<(String, String)>,
    #[serde(default)]
    pub preparation_retry_allowed: bool,
    #[serde(skip)]
    pub app_update_draining: bool,
    pub stopping: bool,
    pub stopped: bool,
    pub main_job: Option<u64>,
}
impl QueueSnapshot {
    pub fn component_update(&self, downloader: super::contract::Downloader) -> super::runtime_update::RuntimeUpdateSnapshot {
        let mut state = self.runtime_update.clone();
        if state.downloader != downloader {
            state.downloader = downloader;
            state.operation_generation = 0; state.started_at_ms = None;
            state.phase = super::runtime_update::RuntimeUpdatePhase::Idle;
            state.requested_version = None; state.error = None; state.failure = None;
        }
        state.policy = self.runtime_update.selected.iter().find(|item| item.downloader == downloader)
            .map(|item| item.policy).unwrap_or_else(|| if self.runtime_update.downloader == downloader { self.runtime_update.policy } else { Default::default() });
        state.active_version = self.verified_runtime_versions.iter().find(|(name, _)| name == downloader.label()).map(|(_, version)| version.clone())
            .or_else(|| (self.runtime_update.downloader == downloader).then(|| self.runtime_update.active_version.clone()).flatten());
        state
    }
}
pub enum QueueCommand {
    Inspect { url: String, quality: Quality },
    InstallBrowserBridge,
    RemoveBrowserSession { site: String, grant_id: String },
    UpgradeEngine { version: String },
    RestoreRecommended,
    UpgradeDownloader { downloader: super::contract::Downloader, version: String },
    RestoreRecommendedDownloader { downloader: super::contract::Downloader },
    Submit { url: String },
    SubmitWithOptions { url: String, quality: Option<Quality>, output_dir: Option<PathBuf>, clip: Option<super::request::ClipRange> },
    SaveSettings(Settings),
    Cancel(u64),
    SkipEncoding { job: u64, attempt: u32, skip_id: u64 },
    Retry(u64),
    RetryCleanup(u64),
    Stop,
    CopyDiagnostic(u64),
    RetryPreparation,
    CopyPreparationDiagnostic,
}
#[derive(Clone, Debug)]
pub enum CommandReply {
    Accepted(u64),
    SettingsSaved(Settings),
    Applied(bool),
    Stopping,
    Diagnostic(String),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    Accepted,
    AlreadyCommitted,
    Terminal,
    OwnerUnavailable,
    UnknownJob,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelReceipt {
    pub attempt: Option<u32>,
    pub outcome: CancelOutcome,
}

struct RunningAttempt {
    runner: Arc<Coordinator>,
    owner: JoinHandle<()>,
    seen_revision: u64,
    seen_settlements: usize,
}
struct Record {
    input: super::current_page::AttemptInput,
    view: JobSnapshot,
    running: Option<RunningAttempt>,
    unverified_owner: Option<Arc<Coordinator>>,
    frozen_identity: Option<String>,
    share_target: Arc<std::sync::OnceLock<String>>,
    history: Vec<Failure>,
    cancelled: bool,
}
impl Record {
    fn wait_for_components(&mut self, message: &str) -> bool {
        if self.view.phase == JobPhase::Preparing && self.view.message == message { return false; }
        self.view.phase = JobPhase::Preparing;
        self.view.message = message.into();
        self.view.revision += 1;
        true
    }
}
struct AvailableLaunch {
    job: u64,
    requirements: super::runtime::TrustedRuntimeRequirements,
    lease: Arc<RuntimeLease>,
}
struct Model {
    browser_sessions: crate::browser_sessions::Status,
    records: BTreeMap<u64, Record>,
    runtime_update: super::runtime_update::RuntimeUpdateSnapshot,
    update_request: Option<super::runtime_update::Selection>,
    update_preparing: bool,
    ready: VecDeque<u64>,
    next_job: u64,
    next_start: u64,
    revision: u64,
    settings: Settings,
    preparing: bool,
    preparation: PreparationSnapshot,
    preparation_requested: bool,
    preparation_held: bool,
    preparation_owner_lost: bool,
    verified_runtime_versions: Vec<(String, String)>,
    quality_queries: usize,
    stopping: bool,
    stopped: bool,
    app_update_draining: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueWait {
    Components,
    ComponentCleanup,
    ComponentOwnerLost,
    Tasks,
}
impl QueueWait {
    pub(crate) fn phase(self) -> &'static str {
        match self {
            Self::Components => "waiting_for_components",
            Self::ComponentCleanup => "waiting_for_component_cleanup",
            Self::ComponentOwnerLost => "component_cleanup_unconfirmed",
            Self::Tasks => "waiting_for_tasks",
        }
    }
}
impl Model {
    fn app_update_idle(&self) -> bool {
        if self.preparation_requested {return false;}
        !self.stopping
            && !self.stopped
            && !self.preparing
            && !self.preparation_held
            && !self.preparation_owner_lost
            && !self.update_preparing
            && self.update_request.is_none()
            && self.records.values().all(|r| {
                r.view.phase.terminal()
                    && r.view.resources_released
                    && r.running.is_none()
                    && !r.view.slot_owned
            })
    }
    fn mark_preparation_owner_lost(&mut self) {
        if self.preparation_owner_lost {
            return;
        }
        // Unexpected unwind provides no SettlementFacts or physical-resource proof.
        // Reserve unresolved accounting before any command can manufacture release.
        self.preparation_owner_lost = true;
        self.verified_runtime_versions.clear();
        self.preparing = false;
        self.preparation_held = false;
        self.revision += 1;
        for record in self
            .records
            .values_mut()
            .filter(|r| !r.view.phase.terminal() && !r.view.slot_owned)
        {
            record.view.phase = JobPhase::Preparing;
            record.view.resources_released = false;
            record.view.message =
                "Runtime preparation owner ended; cleanup unconfirmed; safe exit blocked".into();
            record.view.revision += 1;
        }
    }
    fn new(settings: Settings) -> Self {
        Self {
            browser_sessions: Default::default(),

            records: BTreeMap::new(),
            runtime_update: Default::default(),
            update_request: None,
            update_preparing: false,
            ready: VecDeque::new(),
            next_job: 0,
            next_start: 0,
            revision: 0,
            settings,
            preparing: false,
            preparation: PreparationSnapshot::default(),
            preparation_requested: true,
            preparation_held: false,
            preparation_owner_lost: false,
            verified_runtime_versions: Vec::new(),
            quality_queries: 0,
            stopping: false,
            stopped: false,
            app_update_draining: false,
        }
    }
    fn active(&self) -> usize {
        self.records.values().filter(|r| r.view.slot_owned).count()
    }
    fn can_activate_update(&self, preparation_owner_outstanding: bool) -> bool {
        !self.stopping && self.active() == 0 && !self.preparing && !self.preparation_held
            && !self.preparation_owner_lost && !preparation_owner_outstanding
    }
    fn can_retry_preparation(&self) -> bool {
        !self.stopping && !self.app_update_draining && !self.stopped && !self.preparing && !self.preparation_held
            && !self.preparation_owner_lost && !self.preparation_requested
            && self.update_request.is_none()
            && !matches!(self.runtime_update.phase, super::runtime_update::RuntimeUpdatePhase::Preparing | super::runtime_update::RuntimeUpdatePhase::Downloading | super::runtime_update::RuntimeUpdatePhase::Verifying | super::runtime_update::RuntimeUpdatePhase::Waiting)
            && (self.preparation.phase == PreparationPhase::Failed ||
                (self.runtime_update.phase == super::runtime_update::RuntimeUpdatePhase::RecoveryRequired
                    && (self.runtime_update.policy == super::runtime_update::RuntimeSelectionPolicy::UserSelected
                        || self.runtime_update.selected.iter().any(|item| item.policy == super::runtime_update::RuntimeSelectionPolicy::UserSelected))))
    }
    fn selected_recovery_downloader(&self, selection: &super::runtime_update::Selection) -> Option<super::contract::Downloader> {
        use super::contract::Downloader;
        let downloader = match self.preparation.failure.as_ref().map(|failure| failure.component) {
            Some(RuntimeComponent::YtDlp) => Downloader::YtDlp,
            Some(RuntimeComponent::GalleryDl) => return None,
            _ => self.runtime_update.downloader,
        };
        selection.version_for(downloader).is_some().then_some(downloader)
    }
    fn event(&mut self, job: u64, kind: &str) {
        let active_slots = self.active();
        if let Some(record) = self.records.get_mut(&job) {
            record.view.revision += 1;
            if record.view.events.len() < JOB_EVENT_LIMIT {
                record.view.events.push(JobEvent {
                    timestamp_ms: timestamp(),
                    attempt: record.view.attempt,
                    kind: kind.into(),
                    active_slots,
                    start_order: record.view.start_order,
                });
            }
        }
        self.revision += 1;
    }
    fn snapshot(&self) -> QueueSnapshot {
        let jobs: Vec<_> = self.records.values().map(|record| JobSnapshot {
            owner_lost: record.unverified_owner.is_some(),
            ..record.view.clone()
        }).collect();
        QueueSnapshot {
            browser_sessions: self.browser_sessions.clone(),
            revision: self.revision,
            runtime_update: self.runtime_update.clone(),
            unfinished: jobs.iter().filter(|r| !r.phase.terminal()).count(),
            failures: jobs.iter().filter(|r| matches!(r.phase, JobPhase::Failure | JobPhase::Partial)).count(),
            active_slots: self.active(),
            preparing: self.preparing,
            preparation: self.preparation.clone(),
            preparation_held: self.preparation_held,
            preparation_owner_lost: self.preparation_owner_lost,
            verified_runtime_versions: if (self.preparation.phase == PreparationPhase::Ready || !self.preparation.ready_tools.is_empty()
                || self.update_preparing && self.runtime_update.active_version.is_some()) && !self.preparation_held && !self.preparation_owner_lost
                && !self.stopping && !self.stopped {
                self.verified_runtime_versions.clone()
            } else { Vec::new() },
            preparation_retry_allowed: self.can_retry_preparation(),
            app_update_draining: self.app_update_draining,
            stopping: self.stopping,
            stopped: self.stopped,
            settings: self.settings.clone(),
            main_job: jobs
                .iter()
                .filter(|r| r.slot_owned)
                .min_by_key(|r| r.start_order)
                .map(|r| r.job_id),
            jobs,
        }
    }
    fn expire_current_pages(&mut self)->bool{
        let expired:Vec<_>=self.records.iter().filter(|(_,record)|!record.view.phase.terminal() && !record.view.slot_owned && record.input.page().is_some_and(|page|page.expired())).map(|(job,_)|*job).collect();
        let changed=!expired.is_empty();
        for job in expired {
            if let Some(record)=self.records.get_mut(&job){record.view.failure=Some(diagnostics::known("E_PAGE_CONTEXT_EXPIRED","resolve"));record.view.message="Current-page input expired; click the work again".into();}
            self.terminal(job,JobPhase::Failure);
        }
        changed
    }
    fn accept(&mut self, accepted: Accepted, frozen: Option<String>) -> Result<u64, String> {
        if self.stopping || self.app_update_draining {
            return Err("E_STOPPING: Downloads are stopping".into());
        }
        if self.preparation_owner_lost {
            return Err("E_RUNTIME_OWNER_LOST: Runtime preparation ended without confirmed cleanup; further downloads are blocked".into());
        }
        let key = accepted.provisional_key();
        if let Some(existing) = self.records.values().find(|r| {
            !r.view.phase.terminal()
                && r.view.accepted.artifact == accepted.artifact
                && r.view.accepted.intent.clip == accepted.intent.clip
                && (super::work_identity::alias(&accepted.intent.url).is_some_and(|alias|super::work_identity::alias(&r.view.accepted.intent.url)==Some(alias))
                    || r.view.accepted.provisional_key() == key
                    || r.frozen_identity.as_ref() == Some(&key)
                    || r.view
                        .identity
                        .as_ref()
                        .is_some_and(|id| id.canonical_key() == key)
                    || frozen.as_ref().is_some_and(|key| {
                        r.frozen_identity.as_ref() == Some(key)
                            || r.view
                                .identity
                                .as_ref()
                                .is_some_and(|id| id.canonical_key() == *key)
                    }))
        }) {
            return Err(format!(
                "E_DUPLICATE: Existing unfinished Job {}",
                existing.view.job_id
            ));
        }
        self.next_job = self
            .next_job
            .checked_add(1)
            .ok_or("E_LIMIT: Job IDs exhausted")?;
        let job = self.next_job;
        self.records.insert(
            job,
            Record {
                input: Default::default(),
                view: JobSnapshot {
                    inspect_only: false,
                    inspection: None,
                    engine: None,
                    job_id: job,
                    revision: 0,
                    attempt: 0,
                    phase: if self.preparing || self.preparation.phase == PreparationPhase::Failed {
                        JobPhase::Preparing
                    } else {
                        JobPhase::Queued
                    },
                    accepted,
                    identity: None,
                    title: "Waiting for media identity".into(),
                    message: if self.preparation.phase == PreparationPhase::Failed {
                        self.component_wait_message().into_owned()
                    } else if self.preparing {
                        "Waiting for shared download components".into()
                    } else {
                        "Queued in acceptance order".into()
                    },
                    failure: None,
                    transfer_progress: None,
                    cancellation_requested: false,
                    delivered: None,
                    collection: None,
                    gallery_progress: None,
                    owner_lost: false,
                    slot_owned: false,
                    resources_released: true,
                    start_order: None,
                    terminal_count: 0,
                    events: Vec::new(),
                },
                running: None,
                unverified_owner: None,
                frozen_identity: frozen,
                share_target: Default::default(),
                history: Vec::new(),
                cancelled: false,
            },
        );
        self.ready.push_back(job);
        self.event(job, "accepted");
        Ok(job)
    }
    fn terminal(&mut self, job: u64, phase: JobPhase) {
        if let Some(record) = self.records.get_mut(&job) {
            if record.view.phase.terminal() || record.view.slot_owned {
                return;
            }
            record.input.clear();
            record.view.phase = phase;
            record.view.transfer_progress = None;
            record.view.resources_released = true;
            record.view.slot_owned = false;
            record.view.terminal_count += 1;
        }
        self.ready.retain(|waiting| *waiting != job);
        self.event(job, "logical-terminal");
    }
    // A missing lease does not clear a failed preparation. Other jobs may still
    // have a usable lease, so keep scanning rather than suspending the queue.
    fn component_wait_message(&self) -> std::borrow::Cow<'static, str> {
        if self.preparation.phase != PreparationPhase::Failed {
            return "Waiting for required download components".into();
        }
        match &self.preparation.failure {
            Some(failure) => format!("{failure}; waiting for manual preparation Retry").into(),
            None => "Components failed; waiting for manual preparation Retry".into(),
        }
    }
    fn select_available(&mut self, shared: &Shared, prepared: Option<&Arc<RuntimeLease>>) -> Option<AvailableLaunch> {
        if self.stopping || self.preparation_held || self.preparation_owner_lost || self.active() >= usize::from(self.settings.download.concurrent_downloads) { return None; }
        let mut selected = None;
        let waiting = self.component_wait_message();
        for job in &self.ready {
            let Some(record) = self.records.get_mut(job) else { continue; };
            if record.view.phase.terminal() || record.view.slot_owned || record.cancelled { continue; }
            let requirements = record_requirements(&shared.services, record);
            let lease = available_lease(shared, &requirements)
                .or_else(|| prepared.filter(|lease| lease.satisfies(&requirements)).cloned());
            if let Some(lease) = lease {
                if selected.is_none() { selected = Some(AvailableLaunch { job: *job, requirements, lease }); }
            } else if record.wait_for_components(&waiting) {
                self.revision += 1;
            }
        }
        let mut selected = selected?;
        let extras = lock(&shared.available).iter().filter(|lease| !Arc::ptr_eq(lease, &selected.lease)
            && lease.validate_identity().is_ok()
            && lease.files.keys().any(|name| matches!(name.as_str(), "deno.exe" | "deno" | "aria2c.exe" | "aria2c")))
            .cloned().collect();
        selected.lease = RuntimeLease::with_optional(selected.lease, extras);
        Some(selected)
    }
    fn claim_available(&mut self, selected: AvailableLaunch) -> Option<AvailableLaunch> {
        if !selected.lease.satisfies(&selected.requirements) {
            let waiting = self.component_wait_message();
            if let Some(record) = self.records.get_mut(&selected.job)
                && !record.view.phase.terminal() && !record.view.slot_owned && !record.cancelled
                && record.wait_for_components(&waiting) {
                self.revision += 1;
            }
            return None;
        }
        self.claim(selected.job)?;
        Some(selected)
    }
    fn claim(&mut self, job: u64) -> Option<u64> {
        if self.stopping || self.preparation_held || self.preparation_owner_lost || self.active() >= usize::from(self.settings.download.concurrent_downloads) { return None; }
        let record = self.records.get_mut(&job)?;
        if record.view.phase.terminal() || record.cancelled || record.view.slot_owned { return None; }
        let index = self.ready.iter().position(|ready| *ready == job)?;
        self.ready.remove(index);
        self.next_start += 1;
        record.view.attempt += 1;
        record.view.phase = JobPhase::Resolving;
        record.view.message = RESOLVING_MESSAGE.into();
        record.view.slot_owned = true;
        record.view.resources_released = false;
        record.view.start_order = Some(self.next_start);
        record.view.failure = None;
        record.view.transfer_progress = None;
        self.event(job, "slot-start");
        Some(job)
    }
    #[cfg(test)]
    fn launch(&mut self) -> Option<u64> {
        let job = self.ready.iter().find(|job| self.records.get(job).is_some_and(|record|
            !record.view.phase.terminal() && !record.cancelled && !record.view.slot_owned)).copied()?;
        self.claim(job)
    }
    // Called ONLY after resources_released AND actual attempt-owner join.
    fn settled(&mut self, job: u64, snapshot: Snapshot) {
        let Some(record) = self.records.get_mut(&job) else {
            return;
        };
        if record.view.phase.terminal() {
            return;
        }
        record.view.slot_owned = false;
        record.view.transfer_progress = None;
        record.view.resources_released = true;
        record.running = None;
        record.view.engine = snapshot.engine;
        if snapshot.fallback {
            let mut primary = diagnostics::known("E_UNSUPPORTED_URL", "primary-resolve");
            primary.downloader = Some(record.view.accepted.preferred_engine);
            record.history.push(primary);
        }
        record.view.collection = snapshot.collection.clone();
        record.view.gallery_progress = None;
        record.view.delivered = snapshot.delivered.as_ref().map(|media| DeliveredFile {
            width:media.facts.video_width,height:media.facts.video_height,
            path: media.path.clone(),
            bytes: media.bytes,
            sha256: media.sha256.clone(),
        });
        self.event(job, "attempt-joined-slot-release");
        if snapshot.phase == Phase::Inspected && !self.stopping && !self.records[&job].cancelled {
            if let Some(record) = self.records.get_mut(&job) {
                record.view.inspection = snapshot.inspection;
                record.view.message = "Metadata inspected; no media downloaded".into();
            }
            self.terminal(job, JobPhase::Inspected);
            return;
        }
        if snapshot.phase == Phase::Success {
            if let Some(record) = self.records.get_mut(&job) {
                record.view.message = "Verified media safely delivered".into();
            }
            self.terminal(job, JobPhase::Success);
            return;
        }
        let Some(record) = self.records.get_mut(&job) else {
            return;
        };
        if record.cancelled || self.stopping || snapshot.phase == Phase::Cancelled {
            record.view.message = "Cancelled after safe resource settlement".into();
            self.terminal(job, JobPhase::Cancelled);
            return;
        }
        let failure = snapshot
            .failure
            .unwrap_or_else(|| Failure::new(FailureCode::Unknown, "unknown"));
        let mut attempt_failure = if snapshot.fallback {
            let mut tagged = failure.clone();
            tagged.stage = diagnostics::known(&failure.code, &format!("fallback-{}", failure.stage)).stage;
            tagged
        } else { failure.clone() };
        attempt_failure.downloader = snapshot.engine;
        record.history.push(attempt_failure);
        let display_failure = if snapshot.fallback {
            let mut display = Failure::new(FailureCode::FallbackFailed, &failure.stage);
            display.engine = failure.engine.clone();
            display.context = failure.context.clone();
            display
        } else { failure.clone() };
        record.view.message = format!("{}: {}", display_failure.code, display_failure.reason);
        record.view.failure = Some(display_failure);
        if failure.code == "E_DUPLICATE" {
            self.terminal(job, JobPhase::Cancelled);
        } else {
            self.terminal(job, if snapshot.phase == Phase::Partial { JobPhase::Partial } else { JobPhase::Failure });
        }
    }
}
fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(u64::MAX as u128) as u64)
}
#[cfg(target_os = "macos")]
fn dispatch_millis() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_millis().min((u64::MAX - 1) as u128) as u64 + 1
}
struct Shared {
    bandwidth: Arc<super::bandwidth::Bandwidth>,
    model: Mutex<Model>,
    published: Mutex<Arc<QueueSnapshot>>,
    manager: Arc<super::runtime::RuntimeManager>,
    available: Mutex<Vec<Arc<RuntimeLease>>>,
    services: DownloadServices,
    settings_path: PathBuf,
    quality_cache: super::quality_cache::QualityCache,
    command_gate: Mutex<()>,
    preparation_control: Mutex<Control>,
    preparation_generation: Mutex<u64>,
    // Cleanup retry and owner completion/unwind serialize on this gate. Held observations alone
    // cannot establish that a preparation owner still exists to receive the signal.
    preparation_owner_live: Mutex<bool>,
    #[cfg(target_os = "macos")]
    dispatch_progress: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    probe: Mutex<Option<Arc<super::TestProbe>>>,
    #[cfg(test)]
    preparation_test: Mutex<Option<PreparationTest>>,
    #[cfg(test)]
    dispatch_test_exit: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    preparation_test_joined: std::sync::atomic::AtomicBool,
}
#[cfg(test)]
type PreparationTest = Arc<
    dyn Fn(
            Control,
            Arc<dyn Fn(ProcessObservation) + Send + Sync>,
        ) -> Result<Arc<RuntimeLease>, Failure>
        + Send
        + Sync,
>;
impl Shared {
    fn poll_attempts(&self) -> Vec<(u64, RunningAttempt)> {
        let mut model = lock(&self.model);
        let revision = model.revision;
        let running: Vec<_> = model.records.iter()
            .filter_map(|(&job, record)| record.running.as_ref().map(|run| {
                (job, run.owner.is_finished(), run.runner.shared_snapshot())
            })).collect();
        let mut finished = Vec::new();
        for (job, ready, snapshot) in running {
            project_attempt(&mut model, job, &snapshot);
            // Held attempts keep their slot until their actual owner finishes.
            if ready && let Some(attempt) = model.records.get_mut(&job).unwrap().running.take() {
                finished.push((job, attempt));
            }
        }
        if model.revision != revision { self.publish(&model); }
        finished
    }
    fn publish(&self, model: &Model) {
        let mut snapshot = model.snapshot();
        snapshot.preparation_held &= *lock(&self.preparation_owner_live);
        *lock(&self.published) = Arc::new(snapshot);
    }
}
struct PreparationOwnerGuard(Arc<Shared>);
impl Drop for PreparationOwnerGuard {
    fn drop(&mut self) {
        // Commands and owner-loss recognition serialize on the model lock. Mark
        // unwind before clearing the recipient, so no pre-join command can mistake
        // an ended owner for ordinary completion and publish a released terminal.
        let mut model = lock(&self.0.model);
        if thread::panicking() {
            model.mark_preparation_owner_lost();
        }
        *lock(&self.0.preparation_owner_live) = false;
        model.revision += 1;
        self.0.publish(&model);
    }
}
pub(crate) mod catalogue;
pub(crate) use catalogue::BrowserCatalogue;
use catalogue::quality_options_shared;
pub(crate) struct QualityQueryHandle(Arc<Shared>);
impl Drop for QualityQueryHandle {
    fn drop(&mut self) {
        lock(&self.0.model).quality_queries -= 1;
    }
}
impl QualityQueryHandle {
    pub(crate) fn pinterest_candidates(&self, url: &str, control: &Control) -> Result<serde_json::Value, String> {
        catalogue::pinterest_shared(&self.0, url, control)
    }
    pub(crate) fn quality_options(&self,url:String,capture:Option<super::current_page::CaptureWire>,cache_context:Option<String>,control:&Control)->Result<super::quality::QualityOptions,String>{quality_options_shared(&self.0,url,capture,cache_context,control)}}
pub struct DownloadCoordinator {
    shared: Arc<Shared>,
}
impl DownloadCoordinator {
    pub fn new(
        services: DownloadServices,
        settings_path: PathBuf,
        defaults: Settings,
    ) -> Result<Self, String> {
        super::runtime::check_data_location(&services.runtime.root)?;
        super::runtime::check_data_location(&settings_path)?;
        let settings = Settings::load(&settings_path, defaults)?;
        let mut model = Model::new(settings);
        model.browser_sessions.notice = crate::browser_sessions::native::refresh_registration(&services.runtime.root).err();

        let published = Mutex::new(Arc::new(model.snapshot()));
        let shared = Arc::new(Shared {
            bandwidth: super::bandwidth::Bandwidth::new(model.settings.download.bandwidth_limit_bytes_per_second),
            model: Mutex::new(model),
            published,
            manager: services.runtime.clone(),
            available: Mutex::new(Vec::new()),
            services,
            settings_path,
            quality_cache: Default::default(),
            command_gate: Mutex::new(()),
            preparation_control: Mutex::new(Control::default()),
            preparation_generation: Mutex::new(0),
            preparation_owner_live: Mutex::new(false),
            #[cfg(target_os = "macos")]
            dispatch_progress: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)]
            probe: Mutex::new(None),
            #[cfg(test)]
            preparation_test: Mutex::new(None),
            #[cfg(test)]
            dispatch_test_exit: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            preparation_test_joined: std::sync::atomic::AtomicBool::new(false),
        });
        let worker = shared.clone();
        thread::Builder::new()
            .name("download-queue-owner".into())
            .spawn(move || dispatch(worker))
            .map_err(|_| "E_RUNTIME: Cannot create queue owner")?;
        Ok(Self { shared })
    }
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub fn notes_fixture_queue(root: &std::path::Path) -> Self {
        let mut model = Model::new(Settings { download: Default::default(), output_dir: root.join("output"), quality: Quality::Balanced,
            encoding: Default::default(), theme: Default::default(), language: Default::default(),
            tray_icon: Default::default(), cat_appearance: Default::default(), shortcut: Default::default(), notes_shortcut: crate::shortcut::ShortcutPreference::notes_default() });
        model.preparation_requested = false;
        let snapshot = model.snapshot();
        Self { shared: Arc::new(Shared { bandwidth: crate::download::bandwidth::Bandwidth::new(None),
            model: Mutex::new(model), published: Mutex::new(Arc::new(snapshot)),
            manager: Arc::new(super::runtime::RuntimeManager::new(root.into())), available: Mutex::new(Vec::new()),
            services: super::composition::services(root.into()), settings_path: root.join("fixture-settings.json"),
            quality_cache: Default::default(),
            command_gate: Mutex::new(()), preparation_control: Mutex::new(Control::default()),
            preparation_generation: Mutex::new(0), preparation_owner_live: Mutex::new(false),
            #[cfg(target_os = "macos")] dispatch_progress: std::sync::atomic::AtomicU64::new(0),
            #[cfg(test)] probe: Mutex::new(None),
            #[cfg(test)] preparation_test: Mutex::new(None),
            #[cfg(test)] dispatch_test_exit: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)] preparation_test_joined: std::sync::atomic::AtomicBool::new(false),
        }) }
    }
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub fn notes_fixture_stop_ack(&self) {
        let mut model = lock(&self.shared.model);
        assert!(model.stopping);
        model.stopped = true;
        self.shared.publish(&model);
    }
    #[cfg(all(feature = "notes-fixture", feature = "screen-tools-fixture", debug_assertions))]
    pub fn exit_fixture_queue(root: &std::path::Path) -> Self {
        let mut queue = Self::notes_fixture_queue(root);
        let blocked = root.join("download-runtime-disabled");
        std::fs::write(&blocked, b"Exit fixture does not prepare download tools").unwrap();
        let state = Arc::get_mut(&mut queue.shared).unwrap();
        let runtime = Arc::new(super::runtime::RuntimeManager::new(blocked));
        state.manager = runtime.clone();
        state.services.runtime = runtime;
        let shared = queue.shared.clone();
        thread::Builder::new().name("exit-fixture-real-queue".into())
            .spawn(move || dispatch(shared)).expect("fixture queue dispatcher");
        queue
    }
    #[cfg(all(feature = "notes-fixture", feature = "screen-tools-fixture", debug_assertions))]
    pub fn exit_fixture_assert_no_preparation(&self) {
        let model = lock(&self.shared.model);
        assert!(!model.preparation_requested && !model.preparing);
        assert_eq!(model.preparation.attempt, 0);
        assert_eq!(*lock(&self.shared.preparation_generation), 0);
        assert!(lock(&self.shared.available).is_empty());
        assert!(model.records.values().all(|r| r.running.is_none() && r.view.attempt == 0));
        assert!(self.shared.manager.root.is_file());
    }
    pub fn snapshot(&self) -> QueueSnapshot {
        (*self.shared_snapshot()).clone()
    }
    /// Share the immutable publication without copying jobs and their event histories.
    pub fn shared_snapshot(&self) -> Arc<QueueSnapshot> {
        lock(&self.shared.published).clone()
    }
    #[cfg(target_os = "macos")]
    pub fn app_update_owner_progress(&self) -> u64 {
        self.shared.dispatch_progress.load(std::sync::atomic::Ordering::Acquire)
    }
    #[cfg(target_os = "macos")]
    pub fn app_update_owner_is_active(&self) -> bool {
        let progress = self.app_update_owner_progress();
        progress != 0 && dispatch_millis().saturating_sub(progress) <= 500
    }
    pub fn current_page_ready(&self) -> bool {
        self.shared.manager.extractor().is_ok_and(|component| component.file().is_ok())
    }
    pub(crate) fn quality_query_handle(&self) -> Option<QualityQueryHandle> {
        // Register before spawning so shutdown also covers a worker that has not started.
        let mut model = lock(&self.shared.model);
        if model.stopping || model.app_update_draining { return None; }
        model.quality_queries += 1;
        Some(QualityQueryHandle(self.shared.clone()))
    }
    #[cfg(test)] pub(crate) fn quality_parse_count(&self)->usize{self.shared.quality_cache.parses.load(std::sync::atomic::Ordering::SeqCst)}
    pub fn quality_options(&self,url:String,capture:Option<super::current_page::CaptureWire>,control:&Control)->Result<super::quality::QualityOptions,String>{quality_options_shared(&self.shared,url,capture,None,control)}
    pub fn quality_options_context(&self,url:String,capture:Option<super::current_page::CaptureWire>,cache_context:Option<String>,control:&Control)->Result<super::quality::QualityOptions,String>{quality_options_shared(&self.shared,url,capture,cache_context,control)}
    pub fn submit_current_page(&self, submission: super::current_page::PageSubmission) -> Result<u64,String> {
        super::quality::validate(submission.quality,submission.exact_short_edge,false)?;
        super::quality_cache::validate_context(submission.cache_context.as_deref())?;
        let _ordered=lock(&self.shared.command_gate);
        let (canonical,page)=super::current_page::CurrentPageContext::validate_with_runtime(
            submission.capture, Some(&self.shared.manager),
        )?;
        // A cached fallback is usable only with its original component. Do not
        // probe that executable or require its availability on the official path.
        let component = if page.uses_official() {
            submission.cache_context.as_ref().and_then(|_| self.shared.manager.extractor().ok())
        } else {
            match page.component().or_else(|_| self.shared.manager.extractor()) {
                // The execution owner has cancellation and a bounded page lifetime.
                Err(code) if code == "E_EXTRACTOR_MISSING" => None,
                other => Some(other?),
            }
        };
        if let Some(component)=component {
            if !page.uses_official() { component.file()?; }
            let key=super::quality_cache::key(submission.cache_context.as_deref(),&[page.work.alias().as_bytes(),page.fingerprint(),component.sha256().as_bytes()]);
            if let Some(prepared)=self.shared.quality_cache.take_prepared(key){page.attach_prepared(prepared);}
            page.attach_component(component);
        }
        let mut model=lock(&self.shared.model);
        let settings=model.settings.clone();
        let mut accepted=Accepted::new(super::request::DownloadIntent{url:canonical,quality:submission.quality.unwrap_or(settings.quality),output_dir:settings.output_dir,encoding:settings.encoding,clip:None}).map_err(|_|"E_PAGE_TARGET")?;
        accepted.exact_short_edge=submission.exact_short_edge;
        accepted.quality_source=Some(super::quality::QualitySource::selected(submission.quality,submission.exact_short_edge));
        let job=model.accept(accepted,None)?;
        model.records.get_mut(&job).ok_or("E_RUNTIME")?.input=super::current_page::AttemptInput::CurrentPage(page);
        self.shared.publish(&model);
        Ok(job)
    }
    #[cfg(any(test, all(feature = "dev-tools", debug_assertions)))]
    pub fn provision_local_extractor(&self,path:&std::path::Path,expected:&str)->Result<(),String>{
        self.shared.manager.provision_local_extractor(path,expected,&Control::default())
    }
    pub fn submit(&self, url: String) -> Result<u64, String> {
        self.submit_with_options(url, None, None)
    }
    pub fn submit_with_options(&self, url: String, quality: Option<Quality>, output_dir: Option<PathBuf>) -> Result<u64, String> {
        self.submit_clip(url, quality, output_dir, None)
    }
    pub fn submit_clip(&self, url: String, quality: Option<Quality>, output_dir: Option<PathBuf>, clip: Option<super::request::ClipRange>) -> Result<u64, String> {
        self.submit_kind(url, quality, output_dir, clip, false, super::request::RequestedArtifact::Media,None,None,None)
    }
    pub fn submit_exact(&self,url:String,quality:Option<Quality>,output_dir:Option<PathBuf>,clip:Option<super::request::ClipRange>,exact:Option<u64>)->Result<u64,String>{
        self.submit_bound(url,quality,output_dir,clip,exact,None)
    }
    pub(crate) fn submit_bound(&self, url: String, quality: Option<Quality>, output_dir: Option<PathBuf>,
        clip: Option<super::request::ClipRange>, exact: Option<u64>, binding: Option<String>) -> Result<u64,String> {
        super::quality::validate(quality,exact,clip.is_some())?;
        self.submit_kind(url,quality,output_dir,clip,false,super::request::RequestedArtifact::Media,exact,binding,None)
    }
    pub fn inspect(&self, url: String, quality: Quality) -> Result<u64, String> {
        self.submit_kind(url, Some(quality), None, None, true, super::request::RequestedArtifact::Media,None,None,None)
    }
    pub fn submit_audio(&self, url: String) -> Result<u64, String> {
        self.submit_kind(url, Some(Quality::Highest), None, None, false, super::request::RequestedArtifact::Audio,None,None,None)
    }
    pub fn submit_cover(&self, url: String) -> Result<u64, String> {
        self.submit_kind(url, Some(Quality::Highest), None, None, false, super::request::RequestedArtifact::Cover,None,None,None)
    }
    pub(crate) fn submit_pinterest(&self, url: String, item: String, quality: Option<Quality>, exact: Option<u64>) -> Result<u64,String> {
        super::request::validate_pinterest(&url, &item)?;
        super::quality::validate(quality, exact, false)?;
        self.shared.manager.pinterest_extractor()?;
        self.submit_kind(url, quality, None, None, false, super::request::RequestedArtifact::Media, exact, None, Some(item))
    }
    fn submit_kind(&self, url: String, quality: Option<Quality>, output_dir: Option<PathBuf>, clip: Option<super::request::ClipRange>, inspect_only: bool, artifact: super::request::RequestedArtifact, exact:Option<u64>, binding:Option<String>, pinterest_item:Option<String>) -> Result<u64, String> {
        let _ordered = lock(&self.shared.command_gate);
        let settings = lock(&self.shared.model).settings.clone();
        if inspect_only { super::runtime::safe_dir(&self.shared.manager.root)?; }
        let mut accepted = Accepted::new(DownloadIntent { clip,
            encoding: settings.encoding,
            url,
            quality: quality.unwrap_or(settings.quality),
            output_dir: if inspect_only { self.shared.manager.root.clone() } else { output_dir.unwrap_or(settings.output_dir) },
        })
        .map_err(|_| "E_INPUT: Use a public single-video URL and existing destination")?;
        accepted.pinterest_item = pinterest_item;
        accepted.artifact = artifact;
        if exact.is_some() && matches!(accepted.object,super::request::Object::Gallery{..}) {return Err("E_QUALITY_UNAVAILABLE".into());}
        accepted.exact_short_edge=exact;
        accepted.quality_source=Some(super::quality::QualitySource::selected(quality,exact));
        let mut model = lock(&self.shared.model);
        accepted.preferred_engine = super::contract::Downloader::YtDlp;
        if artifact == super::request::RequestedArtifact::Audio && matches!(accepted.object, super::request::Object::Gallery { .. }) {
            return Err("E_AUDIO_UNSUPPORTED: audio requires one supported video work".into());
        }
        if artifact == super::request::RequestedArtifact::Cover && matches!(accepted.object, super::request::Object::Gallery { .. }) {
            return Err("E_COVER_UNSUPPORTED: cover requires one supported video work".into());
        }
        if inspect_only && matches!(accepted.object, super::request::Object::Gallery { .. }) { return Err("E_OBJECT_UNSUPPORTED: inspection requires one yt-dlp work".into()); }
        let binding = if let Some(expected) = binding {
            if !super::quality_cache::valid_binding(&accepted, &expected) { return Err("E_INVALID_REQUEST".into()); }
            Some(expected)
        } else if accepted.pinterest_item.is_none() && !inspect_only && artifact.is_media() && (exact.is_some() || quality.is_some()) {
            self.shared.quality_cache.summary(super::quality_cache::share_key(&accepted))
                .and_then(|summary| summary.work_binding)
        } else { None };
        let job = model.accept(accepted, binding)?;
        model.records.get_mut(&job).ok_or("E_RUNTIME")?.view.inspect_only = inspect_only;
        let requirements = record_requirements(&self.shared.services, &model.records[&job]);
        if !model.preparing && available_lease(&self.shared, &requirements).is_none()
            && lock(&self.shared.available).iter().any(|lease| requirements.names().iter().all(|name| lease.files.contains_key(*name))) {
            model.preparation_requested = true;
        }
        self.shared.publish(&model);
        Ok(job)
    }
    pub fn save_settings(&self, settings: Settings) -> Result<Settings, String> {
        let _ordered = lock(&self.shared.command_gate);
        self.save_settings_ordered(settings)
    }
    fn save_settings_ordered(&self, settings: Settings) -> Result<Settings, String> {
        let preferences_only = {
            let model = lock(&self.shared.model);
            if model.stopping || model.app_update_draining {
                return Err("E_STOPPING: Downloads are stopping".into());
            }
            // An unchanged submission may be an explicit folder re-selection.
            settings.output_dir.as_os_str() == model.settings.output_dir.as_os_str()
                && settings != model.settings
        };
        let saved = if preferences_only {
            settings.persist_preferences(&self.shared.settings_path)?
        } else {
            settings.persist(&self.shared.settings_path)?
        };
        let mut model = lock(&self.shared.model);
        self.shared.bandwidth.set_limit(saved.download.bandwidth_limit_bytes_per_second);
        model.settings = saved.clone();
        model.revision += 1;
        self.shared.publish(&model);
        Ok(saved)
    }
    pub fn save_download_preferences(&self, preferences: super::settings::DownloadPreferences) -> Result<Settings, String> {
        let _ordered = lock(&self.shared.command_gate);
        let mut settings = lock(&self.shared.model).settings.clone();
        settings.download = preferences;
        self.save_settings_ordered(settings)
    }
    pub fn cancel(&self, job: u64) -> bool {
        self.cancel_outcome(job) == CancelOutcome::Accepted
    }
    pub fn cancel_outcome(&self, job: u64) -> CancelOutcome {
        self.cancel_receipt(job).outcome
    }
    pub fn cancel_receipt(&self, job: u64) -> CancelReceipt {
        let mut model = lock(&self.shared.model);
        let unresolved_preparation = model.preparation_owner_lost;
        let Some(record) = model.records.get_mut(&job) else {
            return CancelReceipt { attempt: None, outcome: CancelOutcome::UnknownJob };
        };
        let attempt = Some(record.view.attempt);
        let receipt = |outcome| CancelReceipt { attempt, outcome };
        if record.view.phase.terminal() {
            return receipt(CancelOutcome::Terminal);
        }
        if record.view.slot_owned && record.running.is_none() {
            return receipt(CancelOutcome::OwnerUnavailable);
        }
        if unresolved_preparation && !record.view.slot_owned {
            return receipt(CancelOutcome::OwnerUnavailable);
        }
        if let Some(running) = &record.running {
            let outcome = running.runner.cancel_outcome(job, || !running.owner.is_finished());
            if outcome != CancelOutcome::Accepted {
                return receipt(outcome);
            }
            if record.cancelled {
                return receipt(CancelOutcome::Accepted);
            }
            record.cancelled = true;
            record.view.cancellation_requested = true;
            record.view.transfer_progress = None;
            record.view.gallery_progress = None;
            record.view.message = "Cancellation requested; waiting for ownership barriers".into();
            model.event(job, "cancel-requested");
        } else {
            record.cancelled = true;
            record.view.cancellation_requested = true;
            record.view.message = "Cancelled before execution".into();
            model.terminal(job, JobPhase::Cancelled);
        }
        self.shared.publish(&model);
        receipt(CancelOutcome::Accepted)
    }
    pub fn retry(&self, failed_job: u64) -> Result<u64, String> {
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if model.app_update_draining { return Err("E_APP_UPDATE_DRAINING".into()); }
        let old = model
            .records
            .get(&failed_job)
            .ok_or("E_RETRY: Unknown Job")?;
        if old.view.inspect_only { return Err("E_RETRY: Submit a new inspection explicitly".into()); }
        if !matches!(old.view.phase, JobPhase::Failure | JobPhase::Partial) {
            return Err("E_RETRY: Only failed or partially completed downloads can retry".into());
        }
        if old.view.collection.is_some() {
            if model.stopping || model.preparation_owner_lost {
                return Err("E_RETRY: Downloads are stopping or components unavailable".into());
            }
            let record = model.records.get_mut(&failed_job).ok_or("E_RETRY: Unknown Job")?;
            record.view.phase = JobPhase::Queued;
            record.view.failure = None;
            record.view.terminal_count = 0;
            record.cancelled = false;
            record.view.cancellation_requested = false;
            model.ready.push_back(failed_job);
            model.event(failed_job, "collection-retry-queued");
            self.shared.publish(&model);
            return Ok(failed_job);
        }
        // A manual retry starts a URL attempt. The execution owner reads the current
        // site grant then, without replaying a capture or its prepared streams.
        let accepted = old.view.accepted.clone();
        if let Some(page) = old.input.page()
            && super::work_identity::WorkKey::parse(&accepted.intent.url).as_ref() != Some(&page.work)
        {
            return Err("E_PAGE_CONTEXT_REQUIRED: Click the current work again".into());
        }
        let frozen = old
            .frozen_identity
            .clone()
            .or_else(|| old.view.identity.as_ref().map(Identity::canonical_key));
        let share_target = old.share_target.clone();
        let job = model.accept(accepted, frozen)?;
        model.records.get_mut(&job).ok_or("E_RUNTIME")?.share_target = share_target;
        self.shared.publish(&model);
        Ok(job)
    }
    pub fn retry_cleanup(&self, job: u64) -> bool {
        let model = lock(&self.shared.model);
        // Zero addresses shared preparation, including after stop withdraws all pending Jobs.
        if job == 0 {
            return self.retry_preparation_cleanup(&model);
        }
        let Some(record) = model.records.get(&job) else {
            return false;
        };
        if let Some(attempt) = &record.running {
            return !attempt.owner.is_finished() && attempt.runner.retry_cleanup(job);
        }
        if record.view.slot_owned {
            return false;
        }
        self.retry_preparation_cleanup(&model)
    }
    fn retry_preparation_cleanup(&self, model: &Model) -> bool {
        let live = lock(&self.shared.preparation_owner_live);
        if model.preparation_held && !model.preparation_owner_lost && *live {
            lock(&self.shared.preparation_control).retry_cleanup();
            return true;
        }
        false
    }
    pub fn stop(&self) {
        let _ordered = lock(&self.shared.command_gate);
        stop_shared(&self.shared);
    }
    /// Close admission without cancelling queued/running work. Stop only after the
    /// existing owners finish; stopped is published after native joins and lease drop.
    pub fn drain_for_app_update(&self) -> bool {
        let _ordered = lock(&self.shared.command_gate);
        let safe_to_stop = {
            let mut model = lock(&self.shared.model);
            if !model.app_update_draining {
                model.app_update_draining = true;
                model.revision += 1;
                self.shared.publish(&model);
            }
            model.records.values().all(|r| r.view.phase.terminal() && r.view.resources_released)
                && model.active() == 0 && !model.preparing && !model.preparation_held
                && !model.preparation_owner_lost && model.update_request.is_none()
                && !model.update_preparing
        };
        if safe_to_stop { stop_shared(&self.shared); }
        lock(&self.shared.model).stopped
    }
    /// Reversible waiting phase. Notes permission is required before the later stop.
    pub fn reserve_app_update(&self) {
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if !model.app_update_draining {
            model.app_update_draining = true;
            model.revision += 1;
            self.shared.publish(&model);
        }
    }
    #[cfg(test)]
    pub(crate) fn update_test_queue(root:&std::path::Path)->Self { let queue=tests::fake_backend(root);lock(&queue.shared.model).preparation_requested=false;queue }
    #[cfg(test)]
    pub(crate) fn update_test_start_owner(&self) -> JoinHandle<()> {
        self.shared.dispatch_test_exit.store(false, std::sync::atomic::Ordering::Release);
        let shared = self.shared.clone();
        thread::spawn(move || dispatch(shared))
    }
    #[cfg(test)]
    pub(crate) fn update_test_stop_owner(&self) {
        self.shared.dispatch_test_exit.store(true, std::sync::atomic::Ordering::Release);
    }
    #[cfg(test)]
    pub(crate) fn update_test_preparing(&self, preparing: bool) {
        let mut model = lock(&self.shared.model);
        model.preparation_requested = false;
        model.preparing = preparing;
    }
    /// Classify only a blocked queue, under the same lock as the safety check.
    pub(crate) fn app_update_wait(&self) -> Option<QueueWait> {
        let model = lock(&self.shared.model);
        if model.app_update_idle() {
            None
        } else if model.preparation_owner_lost {
            Some(QueueWait::ComponentOwnerLost)
        } else if model.preparation_held {
            Some(QueueWait::ComponentCleanup)
        } else if model.preparing || model.preparation_requested || model.update_preparing {
            Some(QueueWait::Components)
        } else {
            Some(QueueWait::Tasks)
        }
    }
    pub fn app_update_idle(&self) -> bool {
        lock(&self.shared.model).app_update_idle()
    }
    pub fn begin_idle_app_update(&self) -> bool {
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if !model.app_update_idle() {
            return false;
        }
        model.app_update_draining = true;
        drop(model);
        stop_shared(&self.shared);
        true
    }
    pub fn cancel_app_update_drain(&self) -> bool {
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if model.stopping {
            return false;
        }
        if model.app_update_draining {
            model.app_update_draining = false;
            model.revision += 1;
            self.shared.publish(&model);
        }
        true
    }
    pub fn diagnostic(&self, job: u64) -> Result<String, String> {
        let model = lock(&self.shared.model);
        let record = model.records.get(&job).ok_or("E_DIAGNOSTIC: Unknown Job")?;
        if !matches!(record.view.phase, JobPhase::Failure | JobPhase::Partial) {
            return Err("E_DIAGNOSTIC: Only failed or partially completed downloads have diagnostics".into());
        }
        Ok(diagnostics::copy_with_versions(
            job,
            record.view.accepted.diagnostic_site(),
            &record.history,
            &self.shared.services.adapter.requirements().versions(),
        ))
    }
    pub fn apply(&self, command: QueueCommand) -> CommandReply {
        match command {
            QueueCommand::Inspect { url, quality } => self.inspect(url, quality).map(CommandReply::Accepted).unwrap_or_else(CommandReply::Error),
            QueueCommand::InstallBrowserBridge => {
                if lock(&self.shared.model).stopping { return CommandReply::Applied(false); }
                let result = if super::runtime::RuntimeManager::default_root().as_ref().is_ok_and(|root| root == &self.shared.manager.root) {
                    crate::browser_sessions::native::companion().and_then(|path| crate::browser_sessions::native::install(&path))
                } else { Err("E_SESSION_ISOLATED".into()) };
                let mut model = lock(&self.shared.model);
                model.browser_sessions.notice = Some(result.as_ref().map_or_else(|e| e.clone(), |_| "installed".into()));
                model.revision += 1; self.shared.publish(&model);
                CommandReply::Applied(result.is_ok())
            }
            QueueCommand::RemoveBrowserSession { site, grant_id } => {
                let result = crate::browser_sessions::Store::new(&self.shared.manager.root).remove(&site, &grant_id);
                let mut model = lock(&self.shared.model);
                model.browser_sessions.notice = result.as_ref().err().cloned();
                if result.is_ok() { model.browser_sessions.sites.retain(|s| s.site != site || s.grant_id != grant_id); }
                model.revision += 1; self.shared.publish(&model);
                CommandReply::Applied(result.is_ok())
            }
            QueueCommand::UpgradeEngine { version } => self.request_downloader_selection(super::contract::Downloader::YtDlp, Some(version)),
            QueueCommand::RestoreRecommended => self.request_downloader_selection(super::contract::Downloader::YtDlp, None),
            QueueCommand::UpgradeDownloader { downloader, version } => self.request_downloader_selection(downloader, Some(version)),
            QueueCommand::RestoreRecommendedDownloader { downloader } => self.request_downloader_selection(downloader, None),
            QueueCommand::RetryPreparation => CommandReply::Applied(self.retry_preparation()),
            QueueCommand::CopyPreparationDiagnostic => {
                let snapshot = self.snapshot();
                let components = [super::contract::Downloader::YtDlp]
                    .map(|downloader| snapshot.component_update(downloader).diagnostic()).join("\n");
                let current_failure = serde_json::json!({"current_preparation_failure": snapshot.preparation.failure.as_ref().map(|failure| {
                    let safe = failure.safe();
                    serde_json::json!({"component": safe.component, "stage": safe.stage, "category": safe.category,
                        "http_status": safe.http_status, "operation": safe.operation, "raw_os_error": safe.raw_os_error})
                })});
                let text = format!(
                    "{components}\n{current_failure}\nPreparation state: owner_lost={} held={} preparing={} stopping={} stopped={}\n{}",
                    snapshot.preparation_owner_lost, snapshot.preparation_held, snapshot.preparing,
                    snapshot.stopping, snapshot.stopped, snapshot.preparation.diagnostic()
                );
                CommandReply::Diagnostic(super::runtime_update::bounded_diagnostic(text))
            }
            QueueCommand::Submit { url } => self
                .submit(url)
                .map(CommandReply::Accepted)
                .unwrap_or_else(CommandReply::Error),
            QueueCommand::SubmitWithOptions { url, quality, output_dir, clip } => self
                .submit_clip(url, quality, output_dir, clip)
                .map(CommandReply::Accepted)
                .unwrap_or_else(CommandReply::Error),
            QueueCommand::SaveSettings(settings) => self
                .save_settings(settings)
                .map(CommandReply::SettingsSaved)
                .unwrap_or_else(CommandReply::Error),
            QueueCommand::SkipEncoding { job, attempt, skip_id } => {
                let model = lock(&self.shared.model);
                let applied = !model.stopping && !model.stopped && model.records.get(&job).is_some_and(|r| {
                    !r.cancelled && r.view.attempt == attempt && r.view.phase == JobPhase::Downloading
                        && r.view.accepted.intent.clip.is_none() && !r.view.owner_lost
                        && r.running.as_ref().is_some_and(|running| !running.owner.is_finished()
                            && running.runner.skip_encoding(job, attempt, skip_id))
                });
                CommandReply::Applied(applied)
            }
            QueueCommand::Cancel(job) => CommandReply::Applied(self.cancel(job)),
            QueueCommand::Retry(job) => self
                .retry(job)
                .map(CommandReply::Accepted)
                .unwrap_or_else(CommandReply::Error),
            QueueCommand::RetryCleanup(job) => CommandReply::Applied(self.retry_cleanup(job)),
            QueueCommand::CopyDiagnostic(job) => self
                .diagnostic(job)
                .map(CommandReply::Diagnostic)
                .unwrap_or_else(CommandReply::Error),
            QueueCommand::Stop => {
                self.stop();
                CommandReply::Stopping
            }
        }
    }
    fn request_downloader_selection(&self, downloader: super::contract::Downloader, version: Option<String>) -> CommandReply {
        if downloader != super::contract::Downloader::YtDlp { return CommandReply::Applied(false); }
        self.request_downloader_operation(downloader, version).map(|_| CommandReply::Applied(true)).unwrap_or_else(CommandReply::Error)
    }
    /// Admission and its generation are one transaction; reading a later snapshot is not a receipt.
    pub fn request_downloader_operation(&self, downloader: super::contract::Downloader, version: Option<String>) -> Result<super::runtime_update::ComponentOperation, String> {
        if downloader != super::contract::Downloader::YtDlp { return Err("E_RUNTIME_UPDATE: Component unavailable".into()); }
        use super::{contract::Downloader, runtime_update::{RuntimeSelectionPolicy, RuntimeUpdatePhase, Selection}};
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if model.stopping || model.stopped || model.app_update_draining || model.preparing || model.preparation_held || model.preparation_owner_lost
            || model.update_request.is_some() || model.runtime_update.phase == RuntimeUpdatePhase::Waiting {
            return Err("E_RUNTIME_UPDATE: Update unavailable".into());
        }
        if let Some(version) = &version {
            let current = model.verified_runtime_versions.iter().find(|(name, _)| name == downloader.label()).map(|(_, version)| version.as_str())
                .or_else(|| (model.runtime_update.downloader == downloader).then(|| model.runtime_update.active_version.as_deref()).flatten());
            let valid_version = match downloader { Downloader::YtDlp => super::upstream::normalize_stable_version(version), Downloader::GalleryDl => None };
            let newer = current.is_some_and(|current| match downloader {
                Downloader::YtDlp => super::upstream::compare_stable_versions(version, current) == Some(std::cmp::Ordering::Greater),
                Downloader::GalleryDl => false,
            });
            if valid_version.as_deref() != Some(version.as_str()) || !newer { return Err("E_RUNTIME_UPDATE: Invalid version".into()); }
        }
        let operation = super::runtime_update::next_operation(model.runtime_update.operation_generation)
            .ok_or("E_RUNTIME_UPDATE: Operation generation exhausted")?;
        // The dispatch's committed projection is authoritative even when the next disk transaction cannot be written.
        let mut next = Selection::default();
        for selected in &model.runtime_update.selected {
            next.select(selected.downloader, selected.version.clone());
        }
        if model.runtime_update.selected.is_empty() && model.runtime_update.policy == RuntimeSelectionPolicy::UserSelected {
            next.select(model.runtime_update.downloader, model.runtime_update.active_version.clone());
        }
        let retained_version = model.verified_runtime_versions.iter().find(|(name, _)| name == downloader.label()).map(|(_, version)| version.clone())
            .or_else(|| (model.runtime_update.downloader == downloader).then(|| model.runtime_update.active_version.clone()).flatten());
        model.runtime_update.downloader = downloader;
        model.runtime_update.policy = if next.version_for(downloader).is_some() { RuntimeSelectionPolicy::UserSelected } else { RuntimeSelectionPolicy::FollowAmeow };
        model.runtime_update.active_version = retained_version;
        next.select(downloader, version.clone());
        model.update_request = Some(next);
        model.runtime_update.requested_version = version;
        model.runtime_update.operation_generation = operation.operation_generation;
        model.runtime_update.started_at_ms = Some(operation.started_at_ms);
        model.runtime_update.phase = RuntimeUpdatePhase::Preparing; model.runtime_update.error = None; model.runtime_update.failure = None;
        model.revision += 1; self.shared.publish(&model);
        Ok(operation)
    }
    pub fn retry_preparation(&self) -> bool {
        let _ordered = lock(&self.shared.command_gate);
        let mut model = lock(&self.shared.model);
        if !model.can_retry_preparation() {
            return false;
        }
        let Some(operation) = super::runtime_update::next_operation(model.runtime_update.operation_generation) else { return false; };
        if model.runtime_update.phase == super::runtime_update::RuntimeUpdatePhase::RecoveryRequired
            && (model.runtime_update.policy == super::runtime_update::RuntimeSelectionPolicy::UserSelected
                || model.runtime_update.selected.iter().any(|item| item.policy == super::runtime_update::RuntimeSelectionPolicy::UserSelected)) {
            let Ok(mut selection) = super::runtime_update::Selection::load(&self.shared.manager.root) else { return false; };
            if selection.version.is_none() { return false; }
            if let Some(downloader) = model.selected_recovery_downloader(&selection) { selection.downloader = downloader; }
            model.runtime_update.downloader = selection.downloader;
            model.update_request = Some(selection.clone());
            model.runtime_update.requested_version = selection.version_for(selection.downloader).map(str::to_owned);
            model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Preparing;
            model.runtime_update.error = None;
            model.runtime_update.failure = None;
        } else {
            self.shared.manager.reset_retries();
            model.preparation_requested = true;
        }
        model.revision += 1;
        model.runtime_update.operation_generation = operation.operation_generation;
        model.runtime_update.started_at_ms = Some(operation.started_at_ms);
        self.shared.publish(&model);
        true
    }
}
impl Drop for DownloadCoordinator {
    fn drop(&mut self) {
        self.stop();
    }
}
fn stop_shared(shared: &Shared) {
    let mut model = lock(&shared.model);
    if model.stopping {
        return;
    }
    model.stopping = true;
    model.verified_runtime_versions.clear();
    model.revision += 1;
    lock(&shared.preparation_control).cancel();
    let jobs: Vec<_> = model.records.keys().copied().collect();
    let unresolved_preparation = model.preparation_owner_lost;
    for job in jobs {
        if let Some(record) = model.records.get_mut(&job) {
            record.view.transfer_progress = None;
            record.view.gallery_progress = None;
            if record.view.phase.terminal() {
                continue;
            }
            if let Some(attempt) = &record.running {
                // Publication arbitration stays with the attempt owner; committed success survives stop/cancel.
                if !attempt.owner.is_finished() && attempt.runner.cancel(job) {
                    record.cancelled = true;
                    record.view.cancellation_requested = true;
                }
                record.view.message = "Stopping; waiting for exact ownership settlement".into();
                model.event(job, "stop-requested");
            } else if !record.view.slot_owned {
                record.cancelled = true;
                if unresolved_preparation {
                    record.view.message =
                        "Runtime preparation owner ended; cleanup unconfirmed; safe exit blocked"
                            .into();
                } else {
                    record.view.cancellation_requested = true;
                    record.view.message = "Withdrawn during stop".into();
                    model.terminal(job, JobPhase::Cancelled);
                }
            }
        }
    }
    model.ready.clear();
    shared.publish(&model);
}
pub fn run_commands(
    backend: Arc<DownloadCoordinator>,
    receiver: Receiver<QueueCommand>,
    replies: Sender<CommandReply>,
) {
    loop {
        match receiver.recv_timeout(Duration::from_millis(20)) {
            Ok(command) => {
                let _ = replies.send(backend.apply(command));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                backend.stop();
                thread::sleep(Duration::from_millis(20));
            }
        }
        if backend.snapshot().stopped {
            break;
        }
    }
}

fn admit_identity(shared: &Shared, job: u64, proof: &IdentityAttestation) -> Result<(), String> {
    let mut model = lock(&shared.model);
    let identity = &proof.identity;
    let key = identity.canonical_key();
    let current = model
        .records
        .get(&job)
        .ok_or("E_IDENTITY: Unknown logical Job")?;
    if current.cancelled || model.stopping {
        return Err("Cancelled before identity admission".into());
    }
    if current
        .frozen_identity
        .as_ref()
        .is_some_and(|expected| *expected != key)
    {
        return Err("E_IDENTITY: Manual retry resolved a changed media object".into());
    }
    if proof.aliases.len() > 16
        || proof
            .aliases
            .iter()
            .any(|alias| alias.len() > 192 || !alias.is_ascii())
    {
        return Err("E_IDENTITY: bounded neutral alias contract violated".into());
    }
    let aliases = &proof.aliases;
    // Earlier accepted unresolved aliases win too; identity admission is serialized before transfer.
    if let Some(existing) = model.records.values().find(|record| {
        record.view.job_id != job
            && !record.view.phase.terminal()
            && record.view.accepted.artifact == current.view.accepted.artifact
            && record.view.accepted.intent.clip == current.view.accepted.intent.clip
            && (record.frozen_identity.as_ref() == Some(&key)
                || record
                    .view
                    .identity
                    .as_ref()
                    .is_some_and(|id| id.canonical_key() == key)
                || (record.view.job_id < job
                    && aliases.contains(&record.view.accepted.provisional_key())))
    }) {
        return Err(format!(
            "E_DUPLICATE: Existing unfinished Job {}",
            existing.view.job_id
        ));
    }
    let record = model
        .records
        .get_mut(&job)
        .ok_or("E_IDENTITY: Missing logical Job")?;
    record.frozen_identity = Some(key);
    record.view.identity = Some(identity.clone());
    record.view.title = diagnostics::safe_title(&identity.title);
    model.event(job, "identity-admitted");
    shared.publish(&model);
    Ok(())
}
const RESOLVING_MESSAGE: &str = "Resolving one accepted video";
fn live_attempt(phase: &Phase, fallback: bool) -> Option<(JobPhase, &'static str)> {
    Some(match phase {
        Phase::Resolving if fallback => (JobPhase::Resolving, "Trying alternate downloader"),
        Phase::Idle | Phase::Accepted | Phase::Preparing | Phase::Resolving => {
            (JobPhase::Resolving, RESOLVING_MESSAGE)
        }
        Phase::Downloading => (JobPhase::Downloading, "Downloading or merging selected video/audio"),
        Phase::Validating => (JobPhase::Validating, "Verifying delivered media"),
        Phase::Publishing => (JobPhase::Publishing, "Saving verified media without overwrite"),
        Phase::Held => (JobPhase::Held, "Ownership retained; retry cleanup to continue"),
        Phase::Inspected | Phase::Success | Phase::Partial | Phase::Failure | Phase::Cancelled => return None,
    })
}
fn project_attempt(model: &mut Model, job: u64, snapshot: &Snapshot) {
    let Some(record) = model.records.get_mut(&job) else {
        return;
    };
    let Some(running) = record.running.as_mut() else {
        return;
    };
    if snapshot.job_id != job
        || snapshot.attempt != u64::from(record.view.attempt)
        || snapshot.revision <= running.seen_revision
        || record.view.phase.terminal()
    {
        return;
    }
    running.seen_revision = snapshot.revision;
    let engine_changed = snapshot.engine.is_some() && record.view.engine != snapshot.engine;
    record.view.engine = snapshot.engine;
    record.view.gallery_progress = if !record.cancelled && !model.stopping {
        snapshot.gallery_progress
    } else {
        None
    };
    record.view.collection = snapshot.collection.clone();
    record.view.transfer_progress =
        if snapshot.phase == Phase::Downloading && !record.cancelled && !model.stopping {
            snapshot.transfer_progress.clone()
        } else {
            None
        };
    let settlements: Vec<_> = snapshot
        .settlements
        .iter()
        .skip(running.seen_settlements)
        .cloned()
        .collect();
    running.seen_settlements = snapshot.settlements.len();
    // Internal attempt terminal never leaks as a logical terminal before the actual owner join.
    if let Some((phase, message)) = live_attempt(&snapshot.phase, snapshot.fallback) {
        record.view.phase = phase;
        record.view.message = message.into();
    }
    if let Some(identity) = &snapshot.identity {
        record.view.identity = Some(identity.clone());
        record.view.title = diagnostics::safe_title(&identity.title);
    }
    record.view.revision += 1;
    model.revision += 1;
    for facts in settlements {
        model.event(job, &format!("process-settled: {facts}"));
    }
    if snapshot.fallback && !model.records[&job].view.events.iter().any(|e| e.kind == "fallback-start") {
        model.event(job, "fallback-start");
    }
    if engine_changed { model.event(job, &format!("engine-start: {}", snapshot.engine.unwrap().label())); }
}
fn persist_preparation(shared: &Shared, history: &[super::preparation::PreparationEvent]) {
    // A separate safe history leaves the historical raw R11 evidence untouched.
    let result = (|| -> Result<(), std::io::Error> {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new_in(&shared.manager.root)?;
        serde_json::to_writer(&mut file, history)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(shared.manager.root.join("preparation-history.json"))
            .map_err(|e| e.error)?;
        Ok(())
    })();
    if result.is_err() {
        // Keep the failure in memory even if the same filesystem prevents diagnostic persistence.
        let mut model = lock(&shared.model);
        model.revision += 1;
        shared.publish(&model);
    }
}
fn observe_preparation(shared: &Shared, event: PreparationSnapshot) {
    let history = {
        let mut model = lock(&shared.model);
        if model.update_preparing && let Some(phase) = runtime_update_phase(event.phase) {
            model.runtime_update.phase = phase;
        }
        model.preparation.root_source = if event.root_source == super::preparation::RuntimeRootSource::Unknown {
            shared.manager.root_source
        } else { event.root_source };
        let changed = model.preparation.observe(
            event.phase,
            event.component,
            event.stage,
            event.downloaded_bytes,
            event.total_bytes,
            event.failure,
        );
        model.revision += 1;
        shared.publish(&model);
        changed.then(|| model.preparation.history.clone())
    };
    if let Some(history) = history {
        persist_preparation(shared, &history);
    }
}
fn runtime_update_phase(phase: PreparationPhase) -> Option<super::runtime_update::RuntimeUpdatePhase> {
    use super::runtime_update::RuntimeUpdatePhase as Update;
    match phase {
        PreparationPhase::Preparing => Some(Update::Preparing),
        PreparationPhase::Downloading => Some(Update::Downloading),
        PreparationPhase::Verifying => Some(Update::Verifying),
        PreparationPhase::Idle | PreparationPhase::Ready | PreparationPhase::Failed => None,
    }
}
fn record_requirements(services: &DownloadServices, record: &Record) -> super::runtime::TrustedRuntimeRequirements {
    services.adapter.requirements_for(&record.view.accepted, record.view.inspect_only)
}
fn available_lease(shared: &Shared, requirements: &super::runtime::TrustedRuntimeRequirements) -> Option<Arc<RuntimeLease>> {
    lock(&shared.available).iter().find(|lease| lease.satisfies(requirements)).cloned()
}
fn publish_available(shared: &Shared, lease: Arc<RuntimeLease>) {
    {
        let mut available = lock(&shared.available);
        if !available.iter().any(|old| Arc::ptr_eq(old, &lease)) { available.push(lease); }
    }
    let mut model = lock(&shared.model);
    refresh_available(shared, &mut model);
    model.revision += 1;
    shared.publish(&model);
}
fn refresh_available(shared: &Shared, model: &mut Model) {
    let mut available = lock(&shared.available);
    available.retain(|lease| lease.validate_identity().is_ok());
    model.verified_runtime_versions.clear();
    model.preparation.ready_tools.clear();
    for lease in available.iter() {
        for version in &lease.versions {
            if !model.verified_runtime_versions.iter().any(|(name, _)| name == &version.0) { model.verified_runtime_versions.push(version.clone()); }
        }
        for name in lease.files.keys() {
            if !model.preparation.ready_tools.contains(name) { model.preparation.ready_tools.push(name.clone()); }
        }
    }
}
fn prepare_available(
    shared: &Arc<Shared>, selection: &super::runtime_update::Selection, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>,
) -> Result<Arc<RuntimeLease>, PreparationFailure> {
    let mut groups = Vec::new();
    {
        let mut model = lock(&shared.model);
        refresh_available(shared, &mut model);
        shared.publish(&model);
        for job in &model.ready {
            if let Some(record) = model.records.get(job) {
                groups.push(record_requirements(&shared.services, record));
            }
        }
    }
    // Prefer a reusable complete download environment; cache-only inspection below
    // still releases an already installed inspection capability before any acquisition.
    let mut defaults = super::composition::preparation_groups(shared.services.adapter.requirements());
    if defaults.len() > 1 { defaults.swap(0, 1); }
    groups.extend(defaults);
    let mut seen = std::collections::BTreeSet::new();
    groups.retain(|requirements| requirements.identity().is_ok_and(|key| seen.insert(key)));
    for requirements in &groups {
        if control.is_cancelled() { break; }
        let selected = [super::contract::Downloader::YtDlp].iter().any(|downloader|
            requirements.contains("yt-dlp.exe") && selection.version_for(*downloader).is_some());
        if selected { continue; }
        match shared.manager.prepare_cached_observed(requirements, control, observer.clone(), |_| {}) {
            Ok(Some(lease)) => publish_available(shared, lease),
            Ok(None) => {},
            Err(failure) => {
                let mut event = lock(&shared.model).preparation.clone();
                event.observe(PreparationPhase::Failed, Some(failure.component), failure.stage, 0, None, Some(failure));
                observe_preparation(shared, event);
            }
        }
    }
    let mut pending = groups.into_iter().map(|requirements| (requirements, Some(std::time::Instant::now()))).collect::<Vec<_>>();
    let mut last_failure = None;
    loop {
        if control.is_cancelled() { return Err(PreparationFailure::new(RuntimeComponent::Runtime, PreparationStage::Cache, ErrorCategory::Cancelled)); }
        let mut next = None;
        for (requirements, due) in &mut pending {
            if available_lease(shared, requirements).is_some() { *due = None; continue; }
            let Some(at) = *due else { continue; };
            if at > std::time::Instant::now() { next = Some(next.map_or(at, |old: std::time::Instant| old.min(at))); continue; }
            let selected = [super::contract::Downloader::YtDlp].iter().any(|downloader|
                requirements.contains("yt-dlp.exe") && selection.version_for(*downloader).is_some());
            let result = if selected {
                super::runtime_update_trust::prepare_selected_diagnosed(shared.manager.root.clone(), selection, false, requirements,
                    control, observer.clone(), |event| observe_preparation(shared, event))
                    .map_err(|error| error.preparation_failure())
            } else { shared.manager.prepare_observed(requirements, control, observer.clone(), |event| observe_preparation(shared, event)) };
            match result {
                Ok(lease) => { publish_available(shared, lease); *due = None; },
                Err(failure) => {
                    *due = shared.manager.retry_for(requirements);
                    if let Some(at) = *due { next = Some(next.map_or(at, |old| old.min(at))); }
                    let mut event = lock(&shared.model).preparation.clone();
                    event.observe(PreparationPhase::Failed, Some(failure.component), failure.stage, 0, None, Some(failure.clone()));
                    observe_preparation(shared, event);
                    last_failure = Some(failure);
                }
            }
        }
        {
            let mut model = lock(&shared.model);
            model.preparation.retry_at_ms = next.map(|at| timestamp().saturating_add(at.saturating_duration_since(std::time::Instant::now()).as_millis() as u64));
            model.revision += 1;
            shared.publish(&model);
        }
        if next.is_none() { break; }
        // A single owned thread waits; no media slot and no file lock survives backoff.
        thread::sleep(Duration::from_millis(50));
    }
    if pending.iter().all(|(requirements, _)| available_lease(shared, requirements).is_some()) { last_failure = None; }
    if let Some(failure) = last_failure {
        let mut model = lock(&shared.model);
        model.preparation.observe(PreparationPhase::Failed, Some(failure.component), failure.stage, 0, None, Some(failure.clone()));
        shared.publish(&model);
        return Err(failure);
    }
    lock(&shared.available).first().cloned().ok_or_else(|| PreparationFailure::new(RuntimeComponent::Runtime, PreparationStage::Cache, ErrorCategory::Hash))
}
fn dispatch(shared: Arc<Shared>) {
    // Desktop composition supplies a root source. Headless queues and fixtures do not.
    let extractor_control = Control::default();
    let mut extractor_owner = if shared.manager.root_source != super::preparation::RuntimeRootSource::Unknown {
        let manager = shared.manager.clone();
        let control = extractor_control.clone();
        thread::Builder::new().name("extractor-preparation".into()).spawn(move || {
            let _ = manager.require_extractor(&control);
        }).ok()
    } else { None };
    // Background-only bounded read. Never restore Jobs or infer a live preparation from disk.
    if let Ok(file) = std::fs::File::open(shared.manager.root.join("preparation-history.json")) {
        use std::io::Read;
        if let Ok(history) = serde_json::from_reader::<_, Vec<super::preparation::PreparationEvent>>(
            file.take(65537),
        ) && history.len() <= 96
        {
            let mut model = lock(&shared.model);
            model.preparation.attempt =
                history.iter().map(|event| event.attempt).max().unwrap_or(0);
            model.preparation.history = history;
            shared.publish(&model);
        }
    }

    let mut prepared: Option<Arc<RuntimeLease>> = None;
    let mut preparation: Option<JoinHandle<Result<Arc<RuntimeLease>, Failure>>> = None;
    let mut update_owner: Option<super::runtime_update::Selection> = None;
    let mut candidate: Option<(super::runtime_update::Selection, Arc<RuntimeLease>)> = None;
    let mut selection_invalid = false;
    let mut selection = match super::runtime_update::Selection::load(&shared.manager.root) {
        Ok(selection) => {
            if selection.version.is_some() {
                let mut model = lock(&shared.model);
                model.preparation_requested = true;
                model.runtime_update.downloader = selection.downloader;
                if let Some(operation) = super::runtime_update::next_operation(model.runtime_update.operation_generation) {
                    model.runtime_update.operation_generation = operation.operation_generation;
                    model.runtime_update.started_at_ms = Some(operation.started_at_ms);
                }
                model.runtime_update.selected = selection.selected();
                model.runtime_update.policy = if selection.version_for(selection.downloader).is_some() { super::runtime_update::RuntimeSelectionPolicy::UserSelected } else { super::runtime_update::RuntimeSelectionPolicy::FollowAmeow };
                model.runtime_update.requested_version = selection.version_for(selection.downloader).map(str::to_owned);
                model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Idle;
                shared.publish(&model);
            }
            selection
        }
        Err(error) => {
            selection_invalid = true;
            let mut model = lock(&shared.model);
            model.preparation_requested = false;
            model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::RecoveryRequired;
            model.runtime_update.error = Some(error);
            shared.publish(&model);
            super::runtime_update::Selection::default()
        }
    };
    let mut sessions_checked = std::time::Instant::now() - Duration::from_secs(2);
    loop {
        if sessions_checked.elapsed() >= Duration::from_secs(1) {
            let sessions = crate::browser_sessions::Store::new(&shared.manager.root).list();
            let mut model = lock(&shared.model);
            let mut next = model.browser_sessions.clone();
            match sessions { Ok(sites) => { next.sites = sites; next.error = None; }, Err(error) => { next.sites.clear(); next.error = Some(error); } }
            if model.browser_sessions != next { model.browser_sessions = next; model.revision += 1; shared.publish(&model); }
            sessions_checked = std::time::Instant::now();
        }
        #[cfg(test)]
        if shared
            .dispatch_test_exit
            .load(std::sync::atomic::Ordering::Acquire)
        {
            break;
        }

        let finished = shared.poll_attempts();
        for (job, attempt) in finished {
            let joined = attempt.owner.join();
            let snapshot = attempt.runner.snapshot();
            let mut model = lock(&shared.model);
            let verified = model.records.get(&job).is_some_and(|record|
                snapshot.job_id == job && snapshot.attempt == u64::from(record.view.attempt)
                    && snapshot.resources_released
                    && snapshot.phase.terminal());
            if joined.is_ok() && verified {

                model.settled(job, snapshot);
            } else {
                // Unexpected unwind outside the ownership boundary cannot prove release.
                if let Some(record) = model.records.get_mut(&job) {
                    record.view.phase = JobPhase::Held;
                    record.view.message = "Attempt owner ended; cleanup unconfirmed; safe exit blocked".into();
                    record.view.resources_released = false;
                    record.view.transfer_progress = None;
                    record.view.gallery_progress = None;
                    record.unverified_owner = Some(attempt.runner);
                    if record.view.events.len() >= JOB_EVENT_LIMIT { record.view.events.remove(0); }
                }
                model.event(job, "unverified-owner-held");
            }
            shared.publish(&model);
        }
        if preparation.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(owner) = preparation.take()
        {
            let result = owner.join();
            let mut model = lock(&shared.model);
            model.preparing = false;
            model.update_preparing = false;
            model.preparation_held = false;
            model.revision += 1;
            if let Some(request) = update_owner.take() {
                match result {
                    Ok(Ok(lease)) if !model.stopping => {
                        if let Some(old) = &prepared {
                            model.verified_runtime_versions = old.versions.clone();
                            if !lock(&shared.available).is_empty() { refresh_available(&shared, &mut model); }
                            model.preparation.observe(PreparationPhase::Ready, None, PreparationStage::Publish, 0, None, None);
                        }
                        candidate = Some((request, lease));
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Waiting;
                    }
                    Ok(Err(failure)) => {
                        if let Some(lease) = &prepared {
                            model.verified_runtime_versions = lease.versions.clone();
                            if !lock(&shared.available).is_empty() { refresh_available(&shared, &mut model); }
                            model.preparation.observe(PreparationPhase::Ready, None, PreparationStage::Publish, 0, None, None);
                        } else {
                            let failure = PreparationFailure::new(RuntimeComponent::Runtime, PreparationStage::Cache, ErrorCategory::Unknown);
                            model.preparation.observe(PreparationPhase::Failed, Some(failure.component), failure.stage, 0, None, Some(failure));
                        }
                        model.runtime_update.phase = if prepared.is_some() { super::runtime_update::RuntimeUpdatePhase::Failed } else { super::runtime_update::RuntimeUpdatePhase::RecoveryRequired };
                        model.runtime_update.error = Some(failure.reason);
                    }
                    Ok(Ok(_)) => {
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Failed;
                        model.runtime_update.error = Some("Update cancelled while stopping".into());
                    }
                    Err(_) => {
                        model.mark_preparation_owner_lost();
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::RecoveryRequired;
                        model.runtime_update.error = Some("Candidate owner ended without confirmed cleanup".into());
                    }
                }
                shared.publish(&model);
                drop(model);
                continue;
            }
            match result {
                Ok(Ok(lease)) => {
                    if selection.version.is_some() {
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Activated;
                    }
                    model.runtime_update.active_version = lease.versions.iter().find(|(name, _)| name == model.runtime_update.downloader.label()).map(|(_, version)| version.clone());
                    if !model.stopping && !model.stopped && !model.preparation_owner_lost {
                        if lock(&shared.available).is_empty() { model.verified_runtime_versions = lease.versions.clone(); }
                    }
                    model.preparation.observe(
                        PreparationPhase::Ready,
                        None,
                        PreparationStage::Publish,
                        0,
                        None,
                        None,
                    );
                    prepared = Some(lease);
                    for record in model
                        .records
                        .values_mut()
                        .filter(|r| !r.view.phase.terminal() && !r.view.slot_owned)
                    {
                        record.view.phase = JobPhase::Queued;
                        record.view.message = "Queued in acceptance order".into();
                        record.view.revision += 1;
                    }
                }
                Ok(Err(failure)) => {
                    if let Some(downloader) = model.selected_recovery_downloader(&selection)
                        && !model.verified_runtime_versions.iter().any(|(name, _)| name == downloader.label()) {
                        model.runtime_update.downloader = downloader;
                        model.runtime_update.policy = super::runtime_update::RuntimeSelectionPolicy::UserSelected;
                        model.runtime_update.requested_version = selection.version_for(downloader).map(str::to_owned);
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::RecoveryRequired;
                        model.runtime_update.error = Some(failure.reason.clone());
                    }
                    // Failed components stay discoverable without consuming media slots or
                    // manufacturing terminal media Jobs. An explicit preparation Retry resumes them.
                    if model.preparation.phase != PreparationPhase::Failed {
                        let safe = PreparationFailure::new(
                            RuntimeComponent::Runtime,
                            PreparationStage::Cache,
                            ErrorCategory::Unknown,
                        );
                        model.preparation.observe(
                            PreparationPhase::Failed,
                            Some(safe.component),
                            safe.stage,
                            0,
                            None,
                            Some(safe),
                        );
                    }
                    let message = model.component_wait_message();
                    for record in model
                        .records
                        .values_mut()
                        .filter(|r| !r.view.phase.terminal() && !r.view.slot_owned)
                    {
                        record.wait_for_components(&message);
                    }
                }
                Err(_) => {
                    // A consumed failed join is not a live native Held owner. No
                    // SettlementFacts prove physical retention or release after unwind.
                    model.mark_preparation_owner_lost();
                }
            }
            shared.publish(&model);
            let history = model.preparation.history.clone();
            drop(model);
            persist_preparation(&shared, &history);
            #[cfg(test)]
            shared
                .preparation_test_joined
                .store(true, std::sync::atomic::Ordering::Release);
        }
        let need_preparation = {
            let mut model = lock(&shared.model);
            let need = !model.stopping
                && preparation.is_none()
                && !model.preparation_held
                && !model.preparation_owner_lost
                && (model.update_request.is_some() || model.preparation_requested);
            let need = need && {
                let mut generation = lock(&shared.preparation_generation);
                if let Some(next) = generation.checked_add(1) {
                    *generation = next;
                    true
                } else {
                    model.mark_preparation_owner_lost();
                    shared.publish(&model);
                    false
                }
            };
            if need {
                update_owner = model.update_request.take();
                model.update_preparing = update_owner.is_some();

                *lock(&shared.preparation_control) = Control::default();
                model.preparing = true;
                model.preparation_requested = false;
                model.preparation.attempt = model.preparation.attempt.saturating_add(1);
                model.preparation.observe(
                    PreparationPhase::Preparing,
                    None,
                    PreparationStage::Cache,
                    0,
                    None,
                    None,
                );
                model.revision += 1;
                for record in model
                    .records
                    .values_mut()
                    .filter(|r| !r.view.phase.terminal() && !r.view.slot_owned)
                {
                    record.view.phase = JobPhase::Preparing;
                    record.view.message = "Preparing shared official runtime".into();
                    record.view.revision += 1;
                }
                shared.publish(&model);
            }
            need
        };
        if need_preparation {
            let control = lock(&shared.preparation_control).clone();
            if prepared.is_none() { prepared = lock(&shared.available).first().cloned(); }
            let allow_acquire = prepared.is_some();
            let worker = shared.clone();
            let update = update_owner.clone();
            let current_selection = selection.clone();
            let observer_shared = shared.clone();
            let observer = Arc::new(move |event: ProcessObservation| {
                if let ProcessObservation::Settled(_) = &event {
                    let mut model = lock(&observer_shared.model);
                    model.preparation_held = false;
                    model.revision += 1;
                    for record in model
                        .records
                        .values_mut()
                        .filter(|r| r.view.phase == JobPhase::Held && !r.view.slot_owned)
                    {
                        record.view.phase = JobPhase::Preparing;
                        record.view.message = "Preparing shared official runtime".into();
                        record.view.revision += 1;
                    }
                    observer_shared.publish(&model);
                }
                if let ProcessObservation::Held(_) = event {
                    let mut model = lock(&observer_shared.model);
                    if !*lock(&observer_shared.preparation_owner_live) {
                        return;
                    }
                    model.preparation_held = true;
                    model.verified_runtime_versions.clear();
                    model.revision += 1;
                    for record in model
                        .records
                        .values_mut()
                        .filter(|r| !r.view.phase.terminal() && !r.view.slot_owned)
                    {
                        record.view.phase = JobPhase::Held;
                        record.view.message =
                            "Shared runtime ownership retained; retry cleanup".into();
                        record.view.revision += 1;
                    }
                    observer_shared.publish(&model);
                }
            });
            let spawn = thread::Builder::new()
                .name("download-shared-preparation".into())
                .spawn(move || {
                    *lock(&worker.preparation_owner_live) = true;
                    let _recipient = PreparationOwnerGuard(worker.clone());
                    #[cfg(test)]
                    if let Some(test) = lock(&worker.preparation_test).clone() {
                        return test(control, observer);
                    }
                    if let Some(request) = update {
                        let requirements = worker.services.adapter.requirements().subset(&[
                            "yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe",
                        ]);
                        let recovery = request.version_for(request.downloader).is_some()
                            && request.version_for(request.downloader) == current_selection.version_for(request.downloader);
                        let prepare = if recovery {
                            super::runtime_update_trust::prepare_selected_recovery_diagnosed
                        } else {
                            super::runtime_update_trust::prepare_selected_diagnosed
                        };
                        return prepare(
                            worker.manager.root.clone(), &request, allow_acquire, &requirements,
                            &control, observer, |event: PreparationSnapshot| {
                                let mut model = lock(&worker.model);
                                if let Some(phase) = runtime_update_phase(event.phase) {
                                    model.runtime_update.phase = phase;
                                }
                                model.revision += 1;
                                worker.publish(&model);
                            },
                        ).map_err(|mut error| {
                            let mut failure = Failure::new(FailureCode::Runtime, "runtime update");
                            failure.reason = super::runtime_update::candidate_error(error.code());
                            let mut model = lock(&worker.model);
                            error.active_version = error.component.and_then(|component| model.verified_runtime_versions.iter()
                                .find(|(name, _)| name.eq_ignore_ascii_case(component.label())).map(|(_, version)| version.clone()));
                            model.runtime_update.failure = Some(error);
                            failure
                        });
                    }
                    let result = prepare_available(&worker, &current_selection, &control, observer);
                    if let Err(failure) = &result {
                        let mut event = lock(&worker.model).preparation.clone();
                        event.phase = PreparationPhase::Failed;
                        event.component = Some(failure.component);
                        event.stage = failure.stage;
                        event.failure = Some(failure.clone());
                        observe_preparation(&worker, event);
                    }
                    result.map_err(|error| Failure {
                        downloader: None,
                        candidate_failure: None,
                        engine: None,
                        context: None,
                        code: "E_RUNTIME".into(),
                        stage: "runtime".into(),
                        reason: error.message,
                        suggestion: error.suggestion,
                    })
                });
            match spawn {
                Ok(owner) => preparation = Some(owner),
                Err(_) => {
                    if update_owner.take().is_some() {
                        let mut model = lock(&shared.model);
                        model.preparing = false;
                        model.update_preparing = false;
                        if let Some(lease) = &prepared {
                            model.verified_runtime_versions = lease.versions.clone();
                            if !lock(&shared.available).is_empty() { refresh_available(&shared, &mut model); }
                            model.preparation.observe(PreparationPhase::Ready, None, PreparationStage::Publish, 0, None, None);
                        }
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Failed;
                        model.runtime_update.error = Some("Cannot start candidate preparation".into());
                        model.revision += 1;
                        shared.publish(&model);
                        continue;
                    }
                    let failure = Failure::new(FailureCode::Runtime, "runtime");
                    let mut model = lock(&shared.model);
                    model.preparing = false;
                    let safe = PreparationFailure::new(
                        RuntimeComponent::Runtime,
                        PreparationStage::Cache,
                        ErrorCategory::Unknown,
                    );
                    model.preparation.observe(
                        PreparationPhase::Failed,
                        Some(safe.component),
                        safe.stage,
                        0,
                        None,
                        Some(safe),
                    );
                    let jobs: Vec<_> = model
                        .records
                        .iter()
                        .filter(|(_, r)| !r.view.phase.terminal())
                        .map(|(job, _)| *job)
                        .collect();
                    for job in jobs {
                        if let Some(r) = model.records.get_mut(&job) {
                            r.history.push(failure.clone());
                            r.view.failure = Some(failure.clone());
                        }
                        model.terminal(job, JobPhase::Failure);
                    }
                    shared.publish(&model);
                }
            }
        }
        if candidate.is_some() {
            let mut model = lock(&shared.model);
            if model.stopping {
                candidate.take();
            } else if model.can_activate_update(preparation.is_some()) {
                let (mut next, lease) = candidate.take().unwrap();
                let unchanged = !selection_invalid && next.policy == selection.policy && next.version == selection.version && next.gallery_version == selection.gallery_version;
                if !unchanged {
                    let mut previous = selection.clone();
                    previous.previous = None;
                    next.previous = Some(Box::new(previous));
                }
                let committed = if unchanged { Ok(()) } else { next.persist(&shared.manager.root) };
                match committed {
                    Ok(()) => {
                        model.verified_runtime_versions = lease.versions.clone();
                        model.runtime_update.active_version = lease.versions.iter().find(|(name, _)| name == model.runtime_update.downloader.label()).map(|(_, version)| version.clone());
                        model.runtime_update.downloader = next.downloader;
                        model.runtime_update.policy = if next.version_for(next.downloader).is_some() { super::runtime_update::RuntimeSelectionPolicy::UserSelected } else { super::runtime_update::RuntimeSelectionPolicy::FollowAmeow };
                        model.runtime_update.selected = next.selected();
                        model.runtime_update.requested_version = None;
                        model.runtime_update.error = None;
                        model.runtime_update.failure = None;
                        model.runtime_update.phase = super::runtime_update::RuntimeUpdatePhase::Activated;
                        model.preparation.observe(PreparationPhase::Ready, None, PreparationStage::Publish, 0, None, None);
                        {
                            let mut available = lock(&shared.available);
                            let tool = "yt-dlp.exe";
                            #[cfg(target_os = "macos")]
                            let tool = tool.strip_suffix(".exe").unwrap_or(tool);
                            available.retain(|old| !old.files.contains_key(tool));
                            available.push(lease.clone());
                        }
                        refresh_available(&shared, &mut model);
                        prepared = Some(lease);
                        selection = next;
                        selection_invalid = false;
                    }
                    Err(_) => {
                        if let Some(old) = &prepared {
                            model.verified_runtime_versions = old.versions.clone();
                            if !lock(&shared.available).is_empty() { refresh_available(&shared, &mut model); }
                            model.preparation.observe(PreparationPhase::Ready, None, PreparationStage::Publish, 0, None, None);
                        }
                        model.runtime_update.phase = if prepared.is_some() { super::runtime_update::RuntimeUpdatePhase::RolledBack } else { super::runtime_update::RuntimeUpdatePhase::RecoveryRequired };
                        model.runtime_update.error = Some("Cannot save runtime selection; previous selection retained".into());
                        let mut failure = super::runtime_update::RuntimeUpdateFailure::new(next.downloader, super::runtime_update::UpdateStage::Activate, super::runtime_update::UpdateService::Local);
                        failure.classify("E_UPDATE_STORAGE");
                        failure.target_version = lease.versions.iter().find(|(name, _)| name == next.downloader.label()).map(|(_, version)| version.clone());
                        failure.active_version = model.verified_runtime_versions.iter().find(|(name, _)| name == next.downloader.label()).map(|(_, version)| version.clone());
                        model.runtime_update.failure = Some(failure);
                    }
                }
                model.revision += 1;
                shared.publish(&model);
            }
        }
        {
            let mut model=lock(&shared.model);
            if model.expire_current_pages(){shared.publish(&model);}
            shared.quality_cache.prune();
        }
        if candidate.is_none() {
            loop {
                let mut model = lock(&shared.model);
                let revision = model.revision;
                let Some(selected) = model.select_available(&shared, prepared.as_ref()) else {
                    if model.revision != revision { shared.publish(&model); }
                    break;
                };
                let job = selected.job;
                let runner = Arc::new(Coordinator::with_services(shared.services.clone()));
                #[cfg(test)]
                {
                    lock(&runner.state).probe = lock(&shared.probe).clone();
                }
                let gate_shared = shared.clone();
                let admit = Arc::new(move |proof: &IdentityAttestation| {
                    admit_identity(&gate_shared, job, proof)
                });
                let connections_per_task = model.settings.download.connections_per_task;
                let Some(selected) = model.claim_available(selected) else { shared.publish(&model); break; };
                let record = model.records.get_mut(&job).unwrap();
                let accepted = record.view.accepted.clone();
                let attempt = record.view.attempt;
                match runner.start_prepared(
                    accepted,
                    job,
                    attempt as u64,
                    PreparedAttempt {
                        input: record.input.clone(),
                        share_target: record.share_target.clone(),
                        bandwidth: shared.bandwidth.clone(),
                        connections_per_task,

                        inspect_only: record.view.inspect_only,
                        lease: selected.lease,
                        requirements: selected.requirements,
                        admit,
                        resume: record.view.collection.clone(),
                    },
                ) {
                    Ok(owner) => {
                        record.running = Some(RunningAttempt {
                            runner,
                            owner,
                            seen_revision: 0,
                            seen_settlements: 0,
                        })
                    }
                    Err(_error) => model.settled(
                        job,
                        Snapshot {
                            phase: Phase::Failure,
                            resources_released: true,
                            failure: Some(Failure::new(FailureCode::Runtime, "runtime")),
                            ..Default::default()
                        },
                    ),
                }
                shared.publish(&model);
            }
        }
        let (stopping, no_ownership) = {
            let model = lock(&shared.model);
            (
                model.stopping,
                model.active() == 0
                    && model.quality_queries == 0
                    && !model.preparing
                    && !model.preparation_owner_lost
                    && preparation.is_none(),
            )
        };
        if stopping { extractor_control.cancel(); }
        if extractor_owner.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(owner) = extractor_owner.take()
        {
            let _ = owner.join();
        }
        if stopping && no_ownership && extractor_owner.is_none() {
            drop(prepared.take());
            lock(&shared.available).clear();
            let mut model = lock(&shared.model);
            model.stopped = true;
            shared.quality_cache.clear();
            model.revision += 1;
            shared.publish(&model);
            break;
        }
        #[cfg(target_os = "macos")]
        shared.dispatch_progress.store(dispatch_millis(), std::sync::atomic::Ordering::Release);
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]mod current_page_tests {
use super::*;use crate::download::current_page::{CurrentPageContext,CaptureWire,WorkSite,AttemptInput,PageSubmission};
#[cfg(all(feature="dev-tools",debug_assertions))]
#[test]
#[ignore="requires explicitly provided verified offline component, no network"]
fn phase5_real_offline_cache_concurrency_defaults_expiry_and_submit_consumption(){
 use std::sync::atomic::Ordering;
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 let component=std::env::var_os("AMEOW_TEST_EXTRACTOR").unwrap();let expected=std::env::var("AMEOW_TEST_EXTRACTOR_SHA256").unwrap();
 queue.provision_local_extractor(std::path::Path::new(&component),&expected).unwrap();
 lock(&queue.shared.model).settings.quality=Quality::Saver;let mut wire=capture();wire.url=wire.document_url.clone();
 wire.document_url=format!("https://www.douyin.com/jingxuan?modal_id={}",wire.work_id);
 wire.body=serde_json::json!({"aweme_detail":{"aweme_id":wire.work_id,"video":{"bitRateList":[{"width":1920,"height":1080,"playAddr":{"urlList":["https://example.com/synthetic.mp4"],"dataSize":12345}}]}}}).to_string();
 let context="a".repeat(64);let workers:Vec<_>=(0..4).map(|_|{let owner=queue.quality_query_handle().unwrap();let wire=wire.clone();let context=context.clone();std::thread::spawn(move||owner.quality_options(wire.url.clone(),Some(wire),Some(context),&Control::default()).unwrap())}).collect();
 for worker in workers{let summary=worker.join().unwrap();assert_eq!(summary.default_quality,Some(Quality::Saver));assert_eq!(summary.levels[0].size_bytes,Some(12345));}
 assert_eq!(queue.shared.quality_cache.parses.load(Ordering::SeqCst),1);assert!(queue.snapshot().jobs.is_empty());assert!(lock(&queue.shared.available).is_empty());
 lock(&queue.shared.model).settings.quality=Quality::Highest;
 let summary=queue.quality_options_context(wire.url.clone(),Some(wire.clone()),Some(context.clone()),&Control::default()).unwrap();assert_eq!(summary.default_quality,Some(Quality::Highest));assert_eq!(queue.shared.quality_cache.parses.load(Ordering::SeqCst),1);
 let mut changed=wire.clone();changed.page_epoch+=1;queue.quality_options_context(changed.url.clone(),Some(changed),Some(context.clone()),&Control::default()).unwrap();assert_eq!(queue.shared.quality_cache.parses.load(Ordering::SeqCst),2);
 queue.shared.quality_cache.expire_for_test();queue.quality_options_context(wire.url.clone(),Some(wire.clone()),Some(context.clone()),&Control::default()).unwrap();assert_eq!(queue.shared.quality_cache.parses.load(Ordering::SeqCst),3);
 let job=queue.submit_current_page(PageSubmission{cache_context:Some(context),capture:wire,quality:None,exact_short_edge:Some(1080)}).unwrap();
 {let model=lock(&queue.shared.model);let page=model.records[&job].input.page().unwrap();assert!(page.take_prepared().is_some());assert!(page.take_prepared().is_none());}
 assert_eq!(queue.snapshot().jobs.len(),1);assert_eq!(queue.shared.quality_cache.parses.load(Ordering::SeqCst),3);
 println!("phase5 offline parser calls: concurrent=1, changed-input=2, expired=3, submitted=3; queued_tasks=1");
}
#[test]fn quality_origin_freezes_default_and_explicit_equal_policy_across_retry(){
 use crate::download::quality::QualitySource;
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 lock(&queue.shared.model).settings.quality=Quality::Balanced;
 let default=queue.submit("https://youtu.be/00000000001".into()).unwrap();
 let explicit=queue.submit_with_options("https://youtu.be/00000000002".into(),Some(Quality::Balanced),None).unwrap();
 {let mut model=lock(&queue.shared.model);
  model.settings.quality=Quality::Saver;
  let record=model.records.get_mut(&explicit).unwrap();record.view.phase=JobPhase::Failure;record.view.resources_released=true;
 }
 let retry=queue.retry(explicit).unwrap();let view=queue.snapshot();
 for (id,source) in [(default,QualitySource::DesktopDefault),(explicit,QualitySource::PolicyOverride),(retry,QualitySource::PolicyOverride)]{
  let accepted=&view.jobs.iter().find(|j|j.job_id==id).unwrap().accepted;
  assert_eq!(accepted.intent.quality,Quality::Balanced);assert_eq!(accepted.quality_source,Some(source));
 }
 let json=serde_json::to_value(&view).unwrap();
 assert_eq!(json["jobs"].as_array().unwrap().iter().find(|job|job["job_id"]==default).unwrap()["accepted"]["quality_source"],"desktop_default");
}
#[cfg(all(feature = "dev-tools", debug_assertions))]
#[test]
#[ignore = "requires a local verified offline component and its expected SHA-256"]
fn quality_current_page_first_query_without_downloader_cache() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let component = std::env::var_os("AMEOW_TEST_EXTRACTOR").unwrap();
    let expected = std::env::var("AMEOW_TEST_EXTRACTOR_SHA256").unwrap();
    queue.provision_local_extractor(std::path::Path::new(&component), &expected).unwrap();
    assert_first_snapshot_query(&queue);
    let mut wire = capture();
    wire.url = wire.document_url.clone();
    let job = queue.submit_current_page(PageSubmission {
        capture: wire, quality: None, exact_short_edge: Some(720), cache_context: None,
    }).unwrap();
    let model = lock(&queue.shared.model);
    let page = model.records[&job].input.page().unwrap();
    assert!(!page.uses_official());
    assert!(page.component().is_ok());
    assert!(page.official_input().is_err());
}
#[cfg(debug_assertions)]
#[test]
#[ignore = "run the test binary from the versioned app layout with a signed offline extractor"]
fn extractor_first_snapshot_from_signed_offline_layout() {
    let root = tempfile::tempdir().unwrap();
    let status = crate::download::runtime::manage_extractor(
        root.path(), crate::download::runtime::ExtractorAction::Status, &Control::default(),
    ).unwrap();
    assert!(status.ready && !status.local);
    let queue = DownloadCoordinator::update_test_queue(root.path());
    assert_first_snapshot_query(&queue);
    assert!(!root.path().join("extractor-v1").exists());
}
#[cfg(debug_assertions)]
fn assert_first_snapshot_query(queue: &DownloadCoordinator) {
    {
        let mut model = lock(&queue.shared.model);
        model.settings.quality = Quality::Saver;
        queue.shared.publish(&model);
    }
    let before = queue.snapshot();
    let mut wire = capture();
    wire.url = wire.document_url.clone();
    wire.document_url = format!("https://www.douyin.com/jingxuan?modal_id={}",wire.work_id);
    let rows: Vec<_> = [(1920, 1080), (1280, 720), (854, 480)].into_iter().map(|(width, height)| {
        serde_json::json!({"width":width,"height":height,"format":"mp4",
            "playAddr":[{"src":format!("https://example.com/{height}.mp4")}]})
    }).collect();
    wire.body = serde_json::json!({"aweme_detail":{"aweme_id":wire.work_id,
        "video":{"bitRateList":rows}}}).to_string();
    assert!(lock(&queue.shared.available).is_empty());
    assert!(queue.current_page_ready());
    for document in [wire.document_url.clone(), wire.url.clone()] {
        wire.document_url = document;
        let options = queue.quality_options(wire.url.clone(), Some(wire.clone()), &Control::default()).unwrap();
        assert_eq!(options.default_quality, Some(Quality::Saver));
        assert_eq!(options.levels.iter().map(|l| l.short_edge).collect::<Vec<_>>(), [1080, 720, 480]);
    }
    let ordinary = queue.quality_options("https://youtu.be/jNQXAC9IVRw".into(), None, &Control::default()).unwrap();
    assert_eq!(ordinary.reason.as_deref(), Some("failed"));
    assert!(lock(&queue.shared.available).is_empty());
    let after = queue.snapshot();
    assert_eq!(after.settings.quality, Quality::Saver);
    assert_eq!(after.revision, before.revision);
    assert!(after.jobs.is_empty());
}
#[test]fn quality_query_is_read_only_and_exact_freezes_over_default(){
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());let before=queue.snapshot();
 let options=queue.quality_options("https://youtu.be/jNQXAC9IVRw".into(),None,&Control::default()).unwrap();
 assert_eq!(options.default_quality,Some(before.settings.quality));assert_eq!(options.reason.as_deref(),Some("failed"));
 assert_eq!(queue.snapshot().jobs.len(),0);assert_eq!(queue.snapshot().revision,before.revision);
 let job=queue.submit_exact("https://youtu.be/jNQXAC9IVRw".into(),None,None,None,Some(2160)).unwrap();
 let accepted=&queue.snapshot().jobs[0].accepted;assert_eq!(accepted.exact_short_edge,Some(2160));assert_eq!(accepted.quality_cap(),u64::MAX);
 assert_eq!(accepted.quality_source,Some(crate::download::quality::QualitySource::Exact));
 {let mut model=lock(&queue.shared.model);let record=model.records.get_mut(&job).unwrap();record.view.phase=JobPhase::Failure;record.view.resources_released=true;}
 let retry=queue.retry(job).unwrap();assert_eq!(queue.snapshot().jobs.iter().find(|j|j.job_id==retry).unwrap().accepted.exact_short_edge,Some(2160));
 assert!(queue.submit_exact("https://youtu.be/00000000001".into(),Some(Quality::Saver),None,None,Some(1080)).is_err());
}
#[test]fn quality_xhs_share_query_without_runtime_keeps_policy_and_download_semantics(){
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 let url="https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4?xsec_token=SYNTHETIC_SHARE&xsec_source=pc_feed";
 let result=queue.quality_options(url.into(),None,&Control::default()).unwrap();assert_eq!(result.reason.as_deref(),Some("policy"));assert!(result.levels.is_empty());
 assert!(queue.snapshot().jobs.is_empty());assert!(!queue.snapshot().stopping);
 let job=queue.submit(url.into()).unwrap();assert_eq!(queue.snapshot().jobs.iter().find(|j|j.job_id==job).unwrap().accepted.intent.url,url);
}
#[test]fn quality_jingxuan_capture_validates_both_origins_and_dedupes_detail(){
 let mut wire=capture();wire.document_url="https://www.douyin.com/jingxuan?modal_id=7000000000000000001".into();
 assert!(CurrentPageContext::validate(wire.clone()).is_ok());
 wire.document_url="https://www.douyin.com/jingxuan?modal_id=7000000000000000002".into();assert!(CurrentPageContext::validate(wire).is_err());
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 queue.submit("https://www.douyin.com/jingxuan?modal_id=7000000000000000001".into()).unwrap();
 assert!(queue.submit("https://www.douyin.com/video/7000000000000000001".into()).unwrap_err().starts_with("E_DUPLICATE"));
}
fn capture()->CaptureWire{CaptureWire{site:WorkSite::Douyin,work_id:"7000000000000000001".into(),tab_id:1,document_id:"doc-1".into(),page_epoch:1,url:"https://www.douyin.com/video/7000000000000000001?secret=SYNTHETIC_CAPTURE".into(),document_url:"https://www.douyin.com/video/7000000000000000001".into(),body:r#"{"aweme_detail":{"aweme_id":"7000000000000000001","video":{}}}"#.into()}}
#[test]
fn modal_capture_and_paste_bind_the_same_foreground_work() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    for path in ["/follow", "/follow/?tab=1", "/", "/jingxuan"] {
        assert!(queue.submit(format!("https://www.douyin.com{path}")).is_err());
    }
    assert!(queue.snapshot().jobs.is_empty());
    for path in ["/", "/jingxuan", "/follow", "/user/self", "/search/example"] {
        let mut wire = capture();
        wire.url = format!("https://www.douyin.com/video/{}", wire.work_id);
        wire.document_url = format!("https://www.douyin.com{path}?modal_id={}", wire.work_id);
        let (url, page) = CurrentPageContext::validate(wire.clone()).unwrap();
        assert_eq!(url, wire.url);
        assert!(!page.uses_official());
        let request: serde_json::Value = serde_json::from_slice(&page.request().unwrap().0).unwrap();
        assert_eq!(request["current_page"]["document_url"], wire.url);
        assert_eq!(crate::download::work_identity::alias(&wire.document_url), Some(page.work.alias()));
        wire.document_url = wire.document_url.replace(&wire.work_id, "7000000000000000002");
        assert!(CurrentPageContext::validate(wire).is_err());
    }
}
#[test]fn current_page_waiting_expiry_releases_capture_and_retry_uses_work_url(){
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 let(canonical,mut page)=CurrentPageContext::validate(capture()).unwrap();Arc::get_mut(&mut page).unwrap().expire_for_test();
 let job=queue.submit(canonical).unwrap();let mut model=lock(&queue.shared.model);
 model.records.get_mut(&job).unwrap().input=AttemptInput::CurrentPage(page.clone());
 model.expire_current_pages();assert_eq!(model.records[&job].view.phase,JobPhase::Failure);assert!(model.records[&job].view.resources_released);assert!(page.request().is_err());drop(model);
 let retry=queue.retry(job).unwrap();
 let model=lock(&queue.shared.model);
 assert!(model.records[&retry].input.page().is_none());
 assert_eq!(model.records[&retry].view.accepted.intent.url,"https://www.douyin.com/video/7000000000000000001");
}
#[test]
fn signed_extractor_waits_for_execution_before_installing() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut projected = capture();
    projected.document_url = "https://www.douyin.com/jingxuan?modal_id=7000000000000000001".into();
    assert!(!queue.current_page_ready());
    queue.submit_current_page(PageSubmission {
        cache_context: None, exact_short_edge: None, capture: projected, quality: None,
    }).unwrap();
    assert_eq!(queue.snapshot().jobs.len(), 1);
    assert!(!root.path().join("extractor-v1").exists());
    assert!(!serde_json::to_string(&queue.snapshot()).unwrap().contains("SYNTHETIC_CAPTURE"));
}
#[test]
fn current_page_missing_optional_component_does_not_disable_url_queue() {
    use crate::download::runtime::{manage_extractor, ExtractorAction};
    let root = tempfile::tempdir().unwrap();
    assert!(manage_extractor(root.path(), ExtractorAction::Uninstall, &Control::default()).unwrap().disabled);
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut projected = capture();
    projected.document_url = "https://www.douyin.com/jingxuan?modal_id=7000000000000000001".into();
    let error = queue.submit_current_page(PageSubmission {
        cache_context: None, exact_short_edge: None, capture: projected, quality: None,
    }).unwrap_err();
    assert_eq!(error, "E_EXTRACTOR_UNCONFIGURED");
    assert!(queue.snapshot().jobs.is_empty());
    let job = queue.submit_current_page(PageSubmission {
        cache_context: None, exact_short_edge: Some(720), capture: capture(), quality: None,
    }).unwrap();
    queue.submit("https://youtu.be/00000000001".into()).unwrap();
    assert_eq!(queue.snapshot().jobs.len(), 2);
    assert!(lock(&queue.shared.model).records[&job].input.page().unwrap().uses_official());
    assert!(!serde_json::to_string(&queue.snapshot()).unwrap().contains("SYNTHETIC_CAPTURE"));
}
#[test]fn current_page_capture_expiry_does_not_stop_an_owned_download(){
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 let(canonical,mut page)=CurrentPageContext::validate(capture()).unwrap();Arc::get_mut(&mut page).unwrap().expire_for_test();
 let job=queue.submit(canonical).unwrap();let mut model=lock(&queue.shared.model);
 let record=model.records.get_mut(&job).unwrap();record.input=AttemptInput::CurrentPage(page);record.view.slot_owned=true;record.view.phase=JobPhase::Downloading;
 assert!(!model.expire_current_pages());assert_eq!(model.records[&job].view.phase,JobPhase::Downloading);assert!(model.records[&job].view.failure.is_none());
 let record=model.records.get_mut(&job).unwrap();record.view.slot_owned=false;record.input.clear();
}
#[test]fn current_page_shared_alias_dedupes_share_parameters_but_not_cover(){
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
 assert!(queue.submit("https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4?xsec_token=one".into()).is_ok());
 assert!(queue.submit("https://www.xiaohongshu.com/discovery/item/68614ad6000000000b01f1a4?xsec_token=two".into()).unwrap_err().starts_with("E_DUPLICATE"));
 assert!(queue.submit_cover("https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4".into()).is_ok());
}
}
