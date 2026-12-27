pub mod diagnostics;
pub mod network;
#[cfg_attr(target_os = "macos", path = "output_macos.rs")]
pub mod output;
mod output_names;
pub mod contract;
pub mod adapter;
pub mod inspection;
mod media_observation;
#[cfg(all(test, feature = "dev-tools", windows))]
mod inspection_lifecycle_tests;
#[cfg(all(test, windows))]
mod session_tests;
pub mod adapters;
pub mod composition;
#[cfg(all(windows, debug_assertions, feature = "cancel-fixture"))]
pub mod cancel_fixture;
pub mod verification;
#[cfg_attr(target_os = "macos", path = "process_supervisor_macos.rs")]
pub mod process_supervisor;
pub mod progress;
pub mod preparation;
pub mod upstream;
pub mod queue;
pub mod request;
pub mod runtime;
#[cfg(target_os = "macos")]
mod macos_gallery;
pub mod runtime_update;
mod runtime_update_trust;
mod release_signature;
pub mod settings;
mod bandwidth;
pub mod encoding;
pub mod preferences;
#[cfg(test)]
mod neutral_tests;
#[cfg(test)]
mod collection_tests;
#[cfg(all(test, target_os = "macos"))]
mod runtime_macos_tests;
// Existing supervisor regression fixtures keep their original bytes; never a production path.
#[cfg(test)]
use adapters::yt_dlp::{parse_final_record, validate_engine_outcome};

use process_supervisor::{Control, ProcessObservation};
#[cfg(test)]
use process_supervisor::ProcessSpec;
use adapter::{DownloadServices, ExecutionContext, IdentityAdmission};
use contract::{AdapterEvent, ExecutionRequest};
#[cfg(test)]
use contract::MediaKind;
use request::{Accepted, Identity};
use runtime::RuntimeLease;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

pub(crate) fn is_plain_file(metadata: &fs::Metadata) -> bool {
    if !metadata.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 == 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Accepted,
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
impl Phase {
    pub fn terminal(&self) -> bool {
        matches!(self, Self::Inspected | Self::Success | Self::Partial | Self::Failure | Self::Cancelled)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub pending_backend: Option<contract::Downloader>,
    #[serde(default)]
    pub inspection: Option<inspection::Inspection>,
    pub job_id: u64,
    pub attempt: u64,
    pub revision: u64,
    pub phase: Phase,
    pub accepted: Option<Accepted>,
    pub identity: Option<Identity>,
    pub message: String,
    pub delivered: Option<output::VerifiedMedia>,
    #[serde(default)]
    pub collection: Option<contract::CollectionState>,
    #[serde(default)]
    pub gallery_progress: Option<(usize, Option<usize>)>,
    pub terminal_count: u32,
    pub workspace: Option<PathBuf>,
    pub runtime_digest: Option<String>,
    pub diagnostics: Option<PathBuf>,
    pub resources_released: bool,
    pub settlements: Vec<String>,
    pub destination_stage: Option<PathBuf>,
    pub failure: Option<diagnostics::Failure>,
    pub transfer_progress: Option<progress::TransferProgress>,
    #[serde(default)]
    pub fallback: bool,
    #[serde(default)]
    pub engine: Option<contract::Downloader>,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            inspection: None,
            pending_backend: None,
            job_id: 0,
            attempt: 0,
            revision: 0,
            phase: Phase::Idle,
            accepted: None,
            identity: None,
            message: String::new(),
            delivered: None,
            collection: None,
            gallery_progress: None,
            terminal_count: 0,
            workspace: None,
            runtime_digest: None,
            diagnostics: None,
            resources_released: true,
            settlements: Vec::new(),
            destination_stage: None,
            failure: None,
            transfer_progress: None,
            fallback: false,
            engine: None,
        }
    }
}
struct State {
    pending_backend: Option<PendingBackend>,
    snapshot: Snapshot,
    control: Control,
    published: Arc<Mutex<Arc<Snapshot>>>,
    #[cfg(test)]
    probe: Option<Arc<TestProbe>>,
}
#[cfg(test)]
struct TestProbe {
    query_failure: Arc<std::sync::atomic::AtomicBool>,
    owner_panic: bool,
    stage_cleanup: bool,
}
impl State {
    fn publish(&self) {
        let snapshot = Arc::new(self.snapshot.clone());
        *lock(&self.published) = snapshot;
    }
}
struct Coordinator {
    state: Arc<Mutex<State>>,
    services: DownloadServices,
    published: Arc<Mutex<Arc<Snapshot>>>,
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(v) => v,
        Err(e) => e.into_inner(),
    }
}
impl Coordinator {
    fn with_services(services: DownloadServices) -> Self {
        let published = Arc::new(Mutex::new(Arc::new(Snapshot::default())));
        Self {
            state: Arc::new(Mutex::new(State {
                snapshot: Snapshot::default(),
                pending_backend: None,
                control: Control::default(),
                published: published.clone(),
                #[cfg(test)]
                probe: None,
            })),
            services,
            published,
        }
    }
    fn snapshot(&self) -> Snapshot {
        // Projection lock never surrounds filesystem/process/authority operations. The full
        // previous authoritative snapshot remains readable during a slow atomic publication.
        let snapshot = { lock(&self.published).clone() };
        (*snapshot).clone()
    }
    // The logical queue owns admission, shared preparation and the actual attempt join.
    fn take_pending_backend(&self) -> Option<PendingBackend> { lock(&self.state).pending_backend.take() }
    fn start_prepared(
        &self,
        accepted: Accepted,
        job: u64,
        attempt: u64,
        prepared: PreparedAttempt,
    ) -> Result<thread::JoinHandle<()>, String> {
        let mut state = lock(&self.state);
        if !matches!(state.snapshot.phase, Phase::Idle) {
            return Err("Attempt runner already started".into());
        }
        state.control = Control::default();
        state.snapshot = Snapshot {
            job_id: job,
            attempt,
            revision: 1,
            phase: Phase::Accepted,
            collection: prepared.resume.clone(),
            fallback: prepared.pending_backend.is_some(),
            accepted: Some(accepted.clone()),
            resources_released: false,
            ..Default::default()
        };
        state.publish();
        let shared = self.state.clone();
        let services = self.services.clone();
        let control = state.control.clone();
        thread::Builder::new()
            .name(format!("download-attempt-{job}-{attempt}"))
            .spawn(move || {
                execute(
                    shared,
                    services,
                    accepted,
                    control,
                    job,
                    attempt,
                    prepared,
                )
            })
            .map_err(|_| "E_RUNTIME: Cannot create attempt owner".into())
    }
    fn cancel(&self, job: u64) -> bool {
        self.cancel_outcome(job, || true) == queue::CancelOutcome::Accepted
    }
    fn cancel_outcome(&self, job: u64, owner_live: impl FnOnce() -> bool) -> queue::CancelOutcome {
        use queue::CancelOutcome;
        let mut state = lock(&self.state);
        if state.snapshot.job_id != job || state.snapshot.phase == Phase::Idle {
            return CancelOutcome::OwnerUnavailable;
        }
        if state.snapshot.delivered.is_some() && state.snapshot.collection.is_none() {
            return CancelOutcome::AlreadyCommitted;
        }
        if state.snapshot.phase.terminal() {
            return CancelOutcome::Terminal;
        }
        if !owner_live() {
            return CancelOutcome::OwnerUnavailable;
        }
        if state.control.is_cancelled() {
            return CancelOutcome::Accepted;
        }
        state.control.cancel();
        state.snapshot.transfer_progress = None;
        state.snapshot.gallery_progress = None;
        state.snapshot.revision += 1;
        state.snapshot.message = "Cancellation requested; waiting for ownership barriers".into();
        state.publish();
        CancelOutcome::Accepted
    }
    fn retry_cleanup(&self, job: u64) -> bool {
        let state = lock(&self.state);
        if state.snapshot.job_id != job || state.snapshot.phase != Phase::Held {
            return false;
        }
        state.control.retry_cleanup();
        true
    }
    fn cleanup_token(&self, job: u64) -> Option<queue::CleanupToken> {
        let state = lock(&self.state);
        (state.snapshot.job_id == job && state.snapshot.phase == Phase::Held).then(|| {
            queue::CleanupToken::Attempt {
                job_id: job,
                attempt: state.snapshot.attempt,
                epoch: state.control.cleanup_revision(),
            }
        })
    }
    fn retry_cleanup_expected(
        &self, job: u64, expected: &queue::CleanupToken,
    ) -> Result<queue::CleanupRecovery, String> {
        let state = lock(&self.state);
        let queue::CleanupToken::Attempt { job_id, attempt, epoch } = expected else {
            return Err("E_CLEANUP_STALE: Cleanup recipient changed".into());
        };
        if *job_id != job || state.snapshot.job_id != job || state.snapshot.attempt != *attempt {
            return Err("E_CLEANUP_STALE: Download attempt changed".into());
        }
        let current = state.control.cleanup_revision();
        if *epoch > current {
            return Err("E_CLEANUP_STALE: Unknown cleanup epoch".into());
        }
        if state.snapshot.phase != Phase::Held {
            return Ok(queue::CleanupRecovery { applied: false, status: "not_held" });
        }
        if *epoch < current {
            return Ok(queue::CleanupRecovery { applied: false, status: "already_requested" });
        }
        if current == u64::MAX {
            return Err("E_CLEANUP_STALE: Cleanup epoch exhausted".into());
        }
        state.control.retry_cleanup();
        Ok(queue::CleanupRecovery { applied: true, status: "requested" })
    }
}
struct PendingBackend {
    backend: contract::Downloader,
    authentication: Option<crate::browser_sessions::ParkedAttempt>,
}
impl PendingBackend {
    fn valid(&self) -> bool { self.authentication.as_ref().is_none_or(|auth| auth.valid()) }
}
struct PreparedAttempt {
    bandwidth: Arc<bandwidth::Bandwidth>,
    connections_per_task: u8,
    pending_backend: Option<PendingBackend>,
    inspect_only: bool,
    lease: Arc<RuntimeLease>,
    requirements: runtime::TrustedRuntimeRequirements,
    admit: IdentityAdmission,
    resume: Option<contract::CollectionState>,
}
fn update(state: &Arc<Mutex<State>>, job: u64, attempt: u64, phase: Phase, _message: String) {
    let mut state = lock(state);
    if state.snapshot.job_id == job
        && state.snapshot.attempt == attempt
        && !state.snapshot.phase.terminal()
    {
        state.snapshot.phase = phase.clone();
        if phase != Phase::Downloading {
            state.snapshot.transfer_progress = None;
            state.snapshot.gallery_progress = None;
        }
        state.snapshot.message = match phase {
            Phase::Held => "Ownership retained; explicit cleanup retry required".into(),
            Phase::Preparing => "Preparing fixed official runtime".into(),
            Phase::Resolving => "Resolving one accepted video".into(),
            Phase::Downloading => "Downloading or merging selected media streams".into(),
            Phase::Validating => "Verifying video/audio and output integrity".into(),
            Phase::Publishing => "Saving verified media without overwrite".into(),
            _ => "Waiting for download ownership settlement".into(),
        };
        state.snapshot.revision += 1;
        state.publish();
    }
}
fn terminal(state: &Arc<Mutex<State>>, job: u64, attempt: u64, phase: Phase, message: String) {
    let mut state = lock(state);
    if state.snapshot.job_id == job
        && state.snapshot.attempt == attempt
        && !state.snapshot.phase.terminal()
    {
        state.snapshot.phase = phase;
        state.snapshot.transfer_progress = None;
        state.snapshot.gallery_progress = None;
        state.snapshot.message = message;
        state.snapshot.terminal_count += 1;
        state.snapshot.resources_released = true;
        state.snapshot.revision += 1;
        state.publish();
    }
}
fn publish_progress(
    state: &Arc<Mutex<State>>,
    job: u64,
    attempt: u64,
    sample: progress::TransferProgress,
) {
    let mut state = lock(state);
    if state.snapshot.job_id == job
        && state.snapshot.attempt == attempt
        && state.snapshot.phase == Phase::Downloading
        && !state.control.is_cancelled()
    {
        state.snapshot.transfer_progress = Some(sample);
        state.snapshot.revision += 1;
        state.publish();
    }
}
fn execute(
    state: Arc<Mutex<State>>,
    services: DownloadServices,
    accepted: Accepted,
    control: Control,
    job: u64,
    attempt: u64,
    mut prepared: PreparedAttempt,
) {
    let manager = services.runtime.clone();
    let mut adapter_failure = None;
    let mut waiting_backend = None;
    let resumed_backend = prepared.pending_backend.as_ref().map(|pending| pending.backend);
    // Resources are owned outside the catch boundary, so unwind cannot release them prematurely.
    let mut workspace = None;
    let mut lease = None;
    let mut destination_stage = None;
    let mut authentication = None;
    let mut authorization_watch = None;
    let media_observations = media_observation::Observations::default();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime::check_data_location(&manager.root)?;
        runtime::check_data_location(&accepted.intent.output_dir)?;
        if !accepted.intent.output_dir.is_dir() {
            adapter_failure = Some(diagnostics::Failure::new(
                diagnostics::FailureCode::Storage,
                "publish",
            ));
            return Err("E_STORAGE: Frozen output directory no longer exists".into());
        }
        fs::create_dir_all(manager.root.join("jobs"))
            .map_err(|e| format!("Job workspace root: {e}"))?;
        let owned = tempfile::Builder::new()
            .prefix(&format!("job-{job}-"))
            .tempdir_in(manager.root.join("jobs"))
            .map_err(|e| e.to_string())?;
        {
            let mut state = lock(&state);
            state.snapshot.workspace = Some(owned.path().into());
            state.snapshot.revision += 1;
            state.publish();
        }
        workspace = Some(owned);
        let working = workspace.as_ref().ok_or("Missing owned workspace")?.path();
        update(
            &state,
            job,
            attempt,
            Phase::Preparing,
            "Preparing fixed official runtime".into(),
        );
        let observe_state = state.clone();
        let observer: Arc<dyn Fn(ProcessObservation) + Send + Sync> =
            Arc::new(move |event| match event {
                ProcessObservation::Held(_) => update(
                    &observe_state,
                    job,
                    attempt,
                    Phase::Held,
                    "Ownership retained".into(),
                ),
                // Raw engine output is captured in private local evidence by invoke, never in projections.
                ProcessObservation::Output { .. } => {}
                ProcessObservation::Settled(facts) => {
                    let mut state = lock(&observe_state);
                    if state.snapshot.settlements.len() < 16 {
                        state.snapshot.settlements.push(format!("{facts:?}"));
                        state.snapshot.revision += 1;
                        state.publish();
                    }
                }
                _ => {}
            });
        lease = Some(prepared.lease.clone());
        let runtime = lease.as_ref().ok_or("Runtime lease unavailable")?;
        {
            let mut state = lock(&state);
            state.snapshot.runtime_digest = Some(runtime.digest.clone());
            state.snapshot.revision += 1;
            state.publish();
        }
        #[cfg(test)]
        let test_probe = { lock(&state).probe.clone() };
        #[cfg(test)]
        if let Some(probe) = test_probe {
            if probe.owner_panic {
                panic!("test-only coordinator owner unwind after runtime binding");
            }
            if probe.stage_cleanup {
                let path = working.join("cleanup-fixture.mkv");
                fs::write(&path, b"settled fixture").map_err(|e| e.to_string())?;
                let media = output::VerifiedMedia {
                    path,
                    bytes: 15,
                    sha256: runtime::hash(&b"settled fixture"[..])?,
                    kind: MediaKind::Data,
                    facts: contract::VerifiedFacts::default(),
                    identity_guard: None,
                };
                destination_stage = Some(output::DestinationStage::create(
                    &media,
                    &accepted.intent.output_dir,
                    job,
                )?);
                let stage = destination_stage.as_mut().ok_or("Stage missing")?;
                stage.fill(&media)?;
                let mut permissions = fs::metadata(&stage.path)
                    .map_err(|e| e.to_string())?
                    .permissions();
                permissions.set_readonly(true);
                fs::set_permissions(&stage.path, permissions).map_err(|e| e.to_string())?;
                return Err("Test-only destination cleanup failure".into());
            }
            process_supervisor::run_with_test_query_failure(
                ProcessSpec {
                    executable: runtime.file("deno.exe")?,
                    args: vec![
                        "eval".into(),
                        "--no-config".into(),
                        "--no-remote".into(),
                        "await new Promise(r => setTimeout(r, 10000));".into(),
                    ],
                    cwd: working.into(),
                    env: services.adapter.requirements().environment(working)?,
                    stdout_limit: 1024,
                    stderr_limit: 1024,
                    timeout: Some(Duration::from_secs(20)),
                },
                &control,
                observer.clone(),
                probe.query_failure.clone(),
            )?;
            return Err("Test-only retained process probe completed".into());
        }
        if control.is_cancelled() {
            return Err("Cancelled before media resolution".into());
        }
        let admitted_state = state.clone();
        let admission = prepared.admit.clone();
        let admit = Arc::new(move |proof: &contract::IdentityAttestation| {
            admission(proof)?;
            let mut state = lock(&admitted_state);
            if state.snapshot.job_id != job
                || state.snapshot.attempt != attempt
                || state.control.is_cancelled()
            {
                return Err("E_IDENTITY: stale or cancelled identity admission".into());
            }
            state.snapshot.identity = Some(proof.identity.clone());
            state.snapshot.revision += 1;
            state.publish();
            Ok(())
        });
        let event_state = state.clone();
        let events = Arc::new(move |event| match event {
            AdapterEvent::Engine(engine) => {
                let mut state = lock(&event_state);
                if state.snapshot.job_id == job && state.snapshot.attempt == attempt
                    && !state.snapshot.phase.terminal() && !state.control.is_cancelled() {
                    state.snapshot.engine = Some(engine);
                    state.publish();
                }
            }
            AdapterEvent::Resolving => update(&event_state, job, attempt, Phase::Resolving, String::new()),
            AdapterEvent::Fallback => {
                let mut state = lock(&event_state);
                if state.snapshot.job_id == job && state.snapshot.attempt == attempt
                    && !state.snapshot.phase.terminal() && !state.control.is_cancelled() {
                    state.snapshot.fallback = true;
                    state.snapshot.transfer_progress = None;
                    state.snapshot.revision += 1;
                    state.publish();
                }
            }
            AdapterEvent::Transferring => update(&event_state, job, attempt, Phase::Downloading, String::new()),
            AdapterEvent::Finalizing => {
                let mut state = lock(&event_state);
                if state.snapshot.job_id == job
                    && state.snapshot.attempt == attempt
                    && !state.snapshot.phase.terminal()
                {
                    state.snapshot.transfer_progress = None;
                    state.snapshot.revision += 1;
                    state.publish();
                }
            }
            AdapterEvent::Progress(sample) => publish_progress(&event_state, job, attempt, sample),
            AdapterEvent::Files { completed, total } => {
                let mut state = lock(&event_state);
                if state.snapshot.job_id == job && state.snapshot.attempt == attempt
                    && !state.snapshot.phase.terminal() && !state.control.is_cancelled() {
                    state.snapshot.gallery_progress = Some((completed, total));
                    state.snapshot.revision += 1;
                    state.publish();
                }
            }
        });
        authentication = if let Some(pending) = prepared.pending_backend.take() {
            if !pending.valid() { control.cancel(); return Err("E_CANCELLED: original authorization revoked".into()); }
            pending.authentication.map(|auth| auth.restore(working)).transpose()?
        } else { crate::browser_sessions::Store::new(&manager.root).snapshot(&accepted.intent.url, working)? };
        if let Some(auth) = &authentication { authorization_watch = Some(auth.watch(control.clone())?); }
        let context = ExecutionContext {
            bandwidth: Some((&prepared.bandwidth, job)),
            connections_per_task: prepared.connections_per_task,
            media_observations: &media_observations,
            authentication: authentication.as_ref(),
            workspace: working,
            lease: runtime,
            requirements: &prepared.requirements,
            control: &control,
            observer: observer.clone(),
            admission: admit,
            events,
        };
        if prepared.inspect_only {
            let result = services.adapter.inspect(&ExecutionRequest { accepted: accepted.clone(), resume: None }, &context)
                .map_err(|failure| {
                    let message = format!("{}: {}", failure.code, failure.reason);
                    adapter_failure = Some(failure);
                    message
                })?;
            if context.cancelled() { return Err("Cancelled after settled inspection".into()); }
            let mut state = lock(&state);
            state.snapshot.inspection = Some(result);
            state.publish();
            return Ok(());
        }
        let mut resume = prepared.resume.clone();
        if let Some(saved) = &mut resume {
            saved.files.retain(|entry| {
                output::verify_data(&entry.delivered.path, &accepted.intent.output_dir)
                    .is_ok_and(|file| file.bytes == entry.delivered.bytes && file.sha256 == entry.delivered.sha256)
            });
        }
        {
            let mut state = lock(&state);
            state.snapshot.collection = resume.clone();
            state.publish();
        }
        let request = ExecutionRequest { accepted: accepted.clone(), resume };
        let result = match resumed_backend {
            Some(backend) => services.adapter.execute_backend(&request, &context, backend),
            None => services.adapter.execute_batch(&request, &context),
        };
        let mut batch = match result {
            Err(failure) if failure.code == "E_WAIT_COMPONENTS" && !context.cancelled() => {
                waiting_backend = Some(PendingBackend {
                    backend: accepted.preferred_engine.other(),
                    authentication: authentication.as_ref().map(crate::browser_sessions::ParkedAttempt::capture).transpose()?,
                });
                return Ok(());
            }
            Err(failure) => {
                let message = format!("{}: {}", failure.code, failure.reason);
                adapter_failure = Some(failure); return Err(message);
            }
            Ok(batch) => batch,
        };
        for artifact in &mut batch.artifacts { artifact.identity = context.public_identity(&artifact.identity)?; }
        if batch.collection {
            let failure = batch.failure.clone();
            adapter_failure = failure.clone();
            deliver_collection(&state, &services, &context, &accepted, job, attempt, batch, &mut destination_stage)?;
            if let Some(failure) = failure {
                let message = format!("{}: {}", failure.code, failure.reason);
                adapter_failure = Some(failure);
                return Err(message);
            }
            if control.is_cancelled() { return Err("Cancelled after settled collection transfer".into()); }
            return Ok(());
        }
        let artifact = batch.artifacts.into_iter().next().ok_or("Missing produced artifact")?;
        let expected_kind = if accepted.artifact == request::RequestedArtifact::Cover { contract::MediaKind::Data } else { services.adapter.kind() };
        if artifact.kind != expected_kind
            || lock(&state)
                .snapshot
                .identity
                .as_ref()
                .is_none_or(|id| id.canonical_key() != artifact.identity.canonical_key())
        {
            return Err("Artifact kind or admitted identity mismatch".into());
        }
        if artifact.verification.height_cap().is_some_and(|cap| cap != accepted.intent.quality.cap())
        {
            return Err("Artifact verification changed frozen video requirements".into());
        }
        if control.is_cancelled() {
            return Err("Cancelled after settled transfer".into());
        }
        update(&state, job, attempt, Phase::Validating, String::new());
        let identity = artifact.identity.clone();
        let mut media = services
            .verifiers
            .verify(&artifact, working, runtime, &control, observer)?;
        if accepted.artifact == request::RequestedArtifact::Cover {
            media.facts.extension = Some(adapters::yt_dlp::cover::image_extension(&media.path)?.to_owned());
        }
        update(
            &state,
            job,
            attempt,
            Phase::Publishing,
            "Staging verified output in fixed destination".into(),
        );
        destination_stage = Some(
            output::DestinationStage::create(&media, &accepted.intent.output_dir, job)
                .map_err(|error| format!("E_STORAGE: {error}"))?,
        );
        let staged = destination_stage
            .as_mut()
            .ok_or("Owned destination stage missing")?;
        {
            let mut state = lock(&state);
            state.snapshot.destination_stage = staged.owned_path().map(PathBuf::from);
            state.snapshot.revision += 1;
            state.publish();
        }
        staged
            .fill(&media)
            .map_err(|error| format!("E_STORAGE: {error}"))?;
        let name = output::media_basename(&identity.title, &identity.id, &media.facts);
        commit_delivery(
            &state,
            job,
            attempt,
            staged,
            &accepted.intent.output_dir,
            &name,
            media,
        )?;
        Ok::<(), String>(())
    }));
    let error_phase = lock(&state).snapshot.phase.clone();
    let (mut phase, mut message) = match outcome {
        Ok(Ok(())) if waiting_backend.is_some() => (Phase::Preparing, "Waiting for fallback download components".into()),
        Ok(Ok(())) if prepared.inspect_only => (Phase::Inspected, "Metadata inspected; no media downloaded".into()),
        Ok(Ok(())) => (Phase::Success, "Verified media safely delivered".into()),
        Ok(Err(error)) => (
            if control.is_cancelled() {
                Phase::Cancelled
            } else if lock(&state).snapshot.collection.as_ref().is_some_and(|c| !c.files.is_empty()) {
                Phase::Partial
            } else {
                Phase::Failure
            },
            error,
        ),
        Err(_) => {
            let baseline = control.cleanup_revision();
            update(
                &state,
                job,
                attempt,
                Phase::Held,
                "Job owner panic caught; retained runtime/workspace for explicit cleanup".into(),
            );
            // Process run owns and catches its own unwind; unwinding here only occurs after a settled run.
            // Still retain ownership until the user explicitly requests cleanup rather than infer recovery.
            while control.cleanup_revision() == baseline {
                thread::sleep(Duration::from_millis(50));
            }
            (
                Phase::Failure,
                "Owner panic; explicit cleanup accepted after settled process boundary".into(),
            )
        }
    };
    let mut failure = if matches!(phase, Phase::Failure | Phase::Partial) {
        Some(adapter_failure.unwrap_or_else(|| diagnostics::Failure::from_error(&error_phase, &message)))
    } else if phase == Phase::Cancelled {
        Some(diagnostics::cancelled())
    } else {
        None
    };
    if matches!(phase, Phase::Failure | Phase::Partial) && let Some(failure) = &mut failure {
        failure.downloader = lock(&state).snapshot.engine;
        failure.context = Some(diagnostics::FailureContext::capture(job, attempt, lease.as_deref(), failure.engine.as_ref()));
    }
    if (authentication.is_some() || prepared.inspect_only) && let Some(failure) = &failure {
        message = format!("{}: {}", failure.code, failure.reason);
    }
    if let Some(working) = workspace.as_ref() {
        let summary = failure.as_ref().map(|f| serde_json::to_string(&f.safe()).expect("typed safe failure")).unwrap_or_else(|| message.clone());
        let _ = fs::write(working.path().join("attempt-error.log"), summary);
    }
    if let Some(stage) = destination_stage.as_mut() {
        {
            let mut state = lock(&state);
            state.snapshot.destination_stage = stage.owned_path().map(PathBuf::from);
            state.snapshot.revision += 1;
            state.publish();
        }
        settle_destination(&state, &control, job, attempt, stage);
    }
    // Every run returned only after proved barriers. Preserve bounded diagnostics, then remove only
    // this owner's exact workspace. A failed cleanup remains Held with its runtime lease retained.
    drop(authorization_watch.take());
    if let Some(owned) = workspace {
        let path = owned.keep();
        let mut evidence: Vec<_> = services
            .adapter
            .evidence_files()
            .iter()
            .chain(services.verifiers.evidence_files().iter())
            .copied()
            .collect();
        if authentication.is_some() || prepared.inspect_only {
            evidence.retain(|(name, _)| name.contains("settlement") || name.ends_with("-media.json"));
        }
        match preserve_diagnostics(&manager.root, &path, job, &evidence, &media_observations) {
            Ok(diagnostics) => {
                let mut state = lock(&state);
                state.snapshot.diagnostics = Some(diagnostics);
                state.snapshot.revision += 1;
                state.publish();
            }
            Err(error) => message.push_str(&format!("; diagnostics preservation: {error}")),
        }
        settle_workspace(&state, &control, job, attempt, &path, |path| fs::remove_dir_all(path));
    }
    drop(authorization_watch);
    if prepared.inspect_only && authentication.as_ref().is_some_and(|auth| !auth.valid()) { control.cancel(); }
    if phase == Phase::Inspected && control.is_cancelled() {
        phase = Phase::Cancelled;
        failure = Some(diagnostics::cancelled());
        lock(&state).snapshot.inspection = None;
    }
    drop(authentication);
    drop(lease);
    drop(prepared); // shared attempt lease is released before this runner publishes resources_released.
    {
        let mut state = lock(&state);
        state.snapshot.workspace = None;
        state.snapshot.failure = failure.clone();
        state.snapshot.revision += 1;
        state.publish();
    }
    if let Some(pending) = waiting_backend {
        if !control.is_cancelled() && pending.valid() {
            let mut state = lock(&state);
            state.snapshot.pending_backend = Some(pending.backend);
            state.pending_backend = Some(pending);
            state.snapshot.phase = Phase::Preparing;
            state.snapshot.resources_released = true;
            state.snapshot.revision += 1;
            state.publish();
            return;
        }
        phase = Phase::Cancelled;
    }
    let inspected = phase == Phase::Inspected;
    terminal(
        &state,
        job,
        attempt,
        phase,
        failure.map_or_else(
            || if inspected { "Metadata inspected; no media downloaded".into() } else { "Verified media safely delivered".into() },
            |failure| format!("{}: {}", failure.code, failure.reason),
        ),
    );
}
fn settle_workspace(
    state: &Arc<Mutex<State>>, control: &Control, job: u64, attempt: u64, path: &std::path::Path,
    mut remove: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) {
    loop {
        let baseline = control.cleanup_revision();
        match remove(path) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => {
                update(
                    &state,
                    job,
                    attempt,
                    Phase::Held,
                    format!("Settled workspace cleanup retained: {error}"),
                );
                while control.cleanup_revision() == baseline {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}
fn deliver_collection(
    state: &Arc<Mutex<State>>,
    services: &DownloadServices,
    context: &ExecutionContext<'_>,
    accepted: &Accepted,
    job: u64,
    attempt: u64,
    batch: contract::ProducedBatch,
    destination_stage: &mut Option<output::DestinationStage>,
) -> Result<(), String> {
    let identity = lock(state).snapshot.identity.clone().ok_or("Collection identity missing")?;
    if batch.artifacts.iter().any(|a| a.identity.canonical_key() != identity.canonical_key()) {
        return Err("Collection artifact identity differs from admitted post".into());
    }
    let mut saved = lock(state).snapshot.collection.clone().unwrap_or_default();
    saved.total = batch.total;
    saved.expected_paths = batch.expected_paths;
    if saved.directory.is_none() && (batch.total != Some(1) || batch.artifacts.len() > 1) {
        saved.directory = Some(output::collection_directory(&accepted.intent.output_dir, &identity.title)?);
    }
    let destination = saved.directory.as_deref().unwrap_or(&accepted.intent.output_dir);
    runtime::check_data_location(destination)?;
    runtime::safe_dir(destination)?;
    if !destination.canonicalize().map_err(|e| e.to_string())?
        .starts_with(&accepted.intent.output_dir) {
        return Err("E_STORAGE: Collection directory escaped accepted destination".into());
    }
    {
        let mut state = lock(state);
        state.snapshot.collection = Some(saved.clone());
        state.publish();
    }
    let mut invalid = None;
    let verification_started = std::time::Instant::now();
    for artifact in batch.artifacts {
        if artifact.verification.height_cap().is_some_and(|cap| cap != accepted.intent.quality.cap()) {
            invalid = Some("Artifact verification changed frozen quality requirements".into());
            continue;
        }
        // Best-effort salvage is bounded; cancellation must not decode an entire large album.
        if context.cancelled() && verification_started.elapsed() >= Duration::from_secs(2) { break; }
        update(state, job, attempt, Phase::Validating, String::new());
        let media = match services.verifiers.verify(
            &artifact, context.workspace, context.lease, context.control, context.observer.clone(),
        ) {
            Ok(media) => media,
            Err(error) => { invalid = Some(error); continue; }
        };
        if saved.files.iter().any(|f| f.relative_path == artifact.relative_path
            && f.delivered.sha256 == media.sha256) { continue; }
        update(state, job, attempt, Phase::Publishing, String::new());
        let destination = saved.directory.as_deref().unwrap_or(&accepted.intent.output_dir);
        *destination_stage = Some(output::DestinationStage::create(&media, destination, job)?);
        let staged = destination_stage.as_mut().ok_or("Collection stage missing")?;
        {
            let mut state = lock(state);
            state.snapshot.destination_stage = staged.owned_path().map(PathBuf::from);
            state.publish();
        }
        staged.fill(&media)?;
        let fallback = artifact.relative_path.file_stem().and_then(|s| s.to_str()).ok_or("Missing collection filename")?;
        let name = output::media_basename(&artifact.identity.title, fallback, &media.facts);
        // Completed collection files survive cancellation; no transfer is running at this point.
        let mut delivered = media;
        delivered.path = staged.publish(destination, &name)?;
        delivered.identity_guard = None;
        saved.files.retain(|f| f.relative_path != artifact.relative_path);
        saved.files.push(contract::CollectionFile { relative_path: artifact.relative_path, delivered });
        let mut state = lock(state);
        state.snapshot.collection = Some(saved.clone());
        state.snapshot.destination_stage = None;
        state.snapshot.revision += 1;
        state.publish();
    }
    if let Some(error) = invalid { return Err(error); }
    if saved.files.is_empty() { return Err("No verified collection files were delivered".into()); }
    if batch.failure.is_none() && batch.total.is_some_and(|n| n != saved.files.len()) {
        return Err("Collection completion count differs from verified saved files".into());
    }
    Ok(())
}
fn commit_delivery(
    state: &Arc<Mutex<State>>,
    job: u64,
    attempt: u64,
    staged: &mut output::DestinationStage,
    destination: &std::path::Path,
    name: &str,
    mut media: output::VerifiedMedia,
) -> Result<(), String> {
    let mut authority = lock(state);
    if authority.snapshot.job_id != job
        || authority.snapshot.attempt != attempt
        || authority.snapshot.phase.terminal()
        || authority.snapshot.delivered.is_some()
    {
        return Err("Stale or already delivered publication".into());
    }
    if authority.control.is_cancelled() {
        return Err("Cancelled before atomic publication".into());
    }
    media.path = staged
        .publish(destination, name)
        .map_err(|error| format!("E_STORAGE: {error}"))?;
    media.identity_guard = None;
    authority.snapshot.delivered = Some(media);
    authority.snapshot.destination_stage = None;
    authority.snapshot.message = "Verified media published; releasing settled resources".into();
    authority.snapshot.revision += 1;
    authority.publish();
    Ok(())
}
fn settle_destination(
    state: &Arc<Mutex<State>>,
    control: &Control,
    job: u64,
    attempt: u64,
    stage: &mut output::DestinationStage,
) {
    loop {
        let baseline = control.cleanup_revision();
        match stage.cleanup() {
            Ok(()) => {
                let mut state = lock(state);
                state.snapshot.destination_stage = None;
                state.snapshot.revision += 1;
                state.publish();
                break;
            }
            Err(error) => {
                update(state, job, attempt, Phase::Held, error);
                while control.cleanup_revision() == baseline {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
}
fn preserve_diagnostics(
    root: &std::path::Path,
    working: &std::path::Path,
    job: u64,
    files: &[(&str, u64)],
    observations: &media_observation::Observations,
) -> Result<PathBuf, String> {
    fs::create_dir_all(root.join("diagnostics")).map_err(|e| e.to_string())?;
    let dir = tempfile::Builder::new()
        .prefix(&format!("job-{job}-"))
        .tempdir_in(root.join("diagnostics"))
        .map_err(|e| e.to_string())?;
    let mut archived_bytes = 0_u64;
    let common = [
        ("runtime-events.log", 8 * 1024 * 1024),
        ("attempt-error.log", 8 * 1024 * 1024),
    ];
    for &(name, limit) in files.iter().chain(common.iter()) {
        if media_observation::optional(name) {
            archived_bytes += observations.preserve(working, dir.path(), name, name, limit.min(64 * 1024 * 1024 - archived_bytes));
            continue;
        }
        if PathBuf::from(name).components().count() != 1
            || !PathBuf::from(name)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err("Evidence filename is not owned relative".into());
        }
        let source = working.join(name);
        match fs::symlink_metadata(&source) {
            Ok(meta) if is_plain_file(&meta) => {
                if meta.len() <= limit
                    && archived_bytes.saturating_add(meta.len()) <= 64 * 1024 * 1024
                {
                    fs::copy(&source, dir.path().join(name)).map_err(|e| e.to_string())?;
                    archived_bytes += meta.len();
                } else {
                    fs::write(dir.path().join(format!("{name}.omitted.txt")), format!("Bounded local diagnostic omitted: bytes={} per_file_limit={limit}; original failure unchanged\n", meta.len())).map_err(|e| e.to_string())?;
                }
            }
            Ok(_) => return Err(format!("Diagnostics bound/type {name}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    observations.append_summary(dir.path(), 64 * 1024 * 1024 - archived_bytes);
    Ok(dir.keep())
}
#[cfg(test)]
mod ownership_tests {
    use super::*;
    #[test]
    fn progress_publication_rejects_other_identity_phase_cancel_and_terminal() {
        let root = tempfile::tempdir().unwrap();
        let coordinator = Coordinator::with_services(composition::services(root.path().into()));
        {
            let mut state = lock(&coordinator.state);
            state.snapshot.job_id = 1;
            state.snapshot.attempt = 2;
            state.snapshot.phase = Phase::Downloading;
        }
        let sample = progress::TransferProgress {
            downloaded_bytes: 25,
            exact_total_bytes: Some(100),
            bytes_per_second: Some(5.),
            fraction: Some(0.25),
            observed_at_ms: 1,
            merging: false,
            ..Default::default()
        };
        publish_progress(&coordinator.state, 2, 2, sample.clone());
        publish_progress(&coordinator.state, 1, 1, sample.clone());
        assert!(coordinator.snapshot().transfer_progress.is_none());
        publish_progress(&coordinator.state, 1, 2, sample.clone());
        assert!(coordinator.snapshot().transfer_progress.is_some());
        update(&coordinator.state, 1, 2, Phase::Validating, String::new());
        assert!(coordinator.snapshot().transfer_progress.is_none());
        publish_progress(&coordinator.state, 1, 2, sample.clone());
        assert!(coordinator.snapshot().transfer_progress.is_none());
        update(&coordinator.state, 1, 2, Phase::Downloading, String::new());
        publish_progress(&coordinator.state, 1, 2, sample.clone());
        assert!(coordinator.cancel(1));
        assert!(coordinator.snapshot().transfer_progress.is_none());
        publish_progress(&coordinator.state, 1, 2, sample.clone());
        assert!(coordinator.snapshot().transfer_progress.is_none());
        terminal(&coordinator.state, 1, 2, Phase::Cancelled, String::new());
        publish_progress(&coordinator.state, 1, 2, sample);
        assert!(coordinator.snapshot().transfer_progress.is_none());
        assert_eq!(coordinator.snapshot().terminal_count, 1);
    }
    #[test]
    fn observation_messages_are_closed_phase_templates_not_metadata_or_private_logs()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let coordinator = Coordinator::with_services(composition::services(root.path().into()));
        {
            let mut state = lock(&coordinator.state);
            state.snapshot.job_id = 1;
            state.snapshot.attempt = 1;
            state.snapshot.phase = Phase::Accepted;
            state.publish();
        }
        for phase in [
            Phase::Preparing,
            Phase::Resolving,
            Phase::Downloading,
            Phase::Validating,
            Phase::Publishing,
            Phase::Held,
        ] {
            update(&coordinator.state,1,1,phase.clone(),"https://cdn/signed-SECRET?token=SECRET C:\\Users\\PRIVATE Authorization: SECRET Cookie: SECRET".into());
            let snapshot = coordinator.snapshot();
            assert_eq!(snapshot.phase, phase);
            for secret in [
                "SECRET",
                "PRIVATE",
                "://",
                "Cookie",
                "Authorization",
                "C:\\",
            ] {
                assert!(!snapshot.message.contains(secret));
            }
        }
        Ok(())
    }
    #[test]
    fn cancel_and_publication_arbitrate_without_removing_delivery() -> Result<(), String> {
        for _ in 0..20 {
            let root = tempfile::tempdir().map_err(|e| e.to_string())?;
            let source = root.path().join("source.mkv");
            fs::write(&source, b"settled output").map_err(|e| e.to_string())?;
            let media = output::VerifiedMedia {
                path: source,
                bytes: 14,
                sha256: runtime::hash(&b"settled output"[..])?,
                kind: MediaKind::Data,
                facts: contract::VerifiedFacts::default(),
                identity_guard: None,
            };
            let mut stage = output::DestinationStage::create(&media, root.path(), 1)?;
            stage.fill(&media)?;
            let partial = stage.path.clone();
            let coordinator = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
            {
                let mut state = lock(&coordinator.state);
                state.snapshot.job_id = 1;
                state.snapshot.attempt = 1;
                state.snapshot.phase = Phase::Publishing;
                state.snapshot.resources_released = false;
                state.publish();
            }
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let publisher = coordinator.clone();
            let start = barrier.clone();
            let destination = root.path().to_path_buf();
            let worker = thread::spawn(move || {
                let mut stage = stage;
                start.wait();
                let result = commit_delivery(
                    &publisher.state,
                    1,
                    1,
                    &mut stage,
                    &destination,
                    "delivered",
                    media,
                );
                stage.cleanup()?;
                result
            });
            barrier.wait();
            let cancelled = coordinator.cancel(1);
            let result = worker.join().map_err(|_| "Publication test owner panic")?;
            if cancelled {
                assert!(result.is_err());
                assert!(coordinator.snapshot().delivered.is_none());
                assert!(!root.path().join("delivered.mkv").exists());
            } else {
                result?;
                let snapshot = coordinator.snapshot();
                let delivered = snapshot.delivered.ok_or("Missing delivered media")?;
                assert_eq!(
                    fs::read(&delivered.path).map_err(|e| e.to_string())?,
                    b"settled output"
                );
                assert!(!coordinator.cancel(1));
            }
            assert!(!partial.exists());
        }
        Ok(())
    }
    #[test]
    fn snapshot_remains_readable_during_publication_authority_checkpoint() -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let coordinator = Arc::new(Coordinator::with_services(composition::services(root.path().into())));
        let mut held = lock(&coordinator.state);
        held.snapshot.job_id = 7;
        held.snapshot.attempt = 3;
        held.snapshot.revision = 42;
        held.snapshot.phase = Phase::Publishing;
        held.snapshot.resources_released = false;
        held.publish();
        let reader = coordinator.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            let _ = tx.send(reader.snapshot());
        });
        let result = rx.recv_timeout(Duration::from_millis(100));
        drop(held);
        worker.join().map_err(|_| "Snapshot reader panic")?;
        let snapshot = result.map_err(|_| "Snapshot blocked behind publication authority")?;
        assert_eq!(snapshot.phase, Phase::Publishing);
        assert_eq!(snapshot.job_id, 7);
        assert_eq!(snapshot.attempt, 3);
        assert_eq!(snapshot.revision, 42);
        assert!(!snapshot.resources_released);
        Ok(())
    }

}
