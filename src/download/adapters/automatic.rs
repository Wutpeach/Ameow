use super::{gallery_dl::GalleryDlAdapter, yt_dlp::YtDlpAdapter};
use crate::download::{
    adapter::{DownloaderAdapter, ExecutionContext},
    contract::{AdapterEvent, AdapterResult, Downloader, ExecutionRequest, MediaKind, ProducedBatch},
    diagnostics::{Failure, FailureCode},
    process_supervisor::ProcessObservation,
    request::Object,
    runtime::TrustedRuntimeRequirements,
};
use std::{fs, io::Read, path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}}};

pub struct AutomaticAdapter {
    requirements: TrustedRuntimeRequirements,
    video: YtDlpAdapter,
    gallery: GalleryDlAdapter,
}
impl AutomaticAdapter {
    pub fn new(requirements: TrustedRuntimeRequirements) -> Self {
        Self {
            video: YtDlpAdapter::new(requirements.clone()),
            gallery: GalleryDlAdapter::new(requirements.clone()),
            requirements,
        }
    }
    fn select(&self, request: &ExecutionRequest) -> &dyn DownloaderAdapter {
        match request.accepted.object {
            Object::Gallery { .. } => &self.gallery,
            _ => &self.video,
        }
    }
}
fn fallback_allowed(failure: &Failure, admitted: bool, settled: bool, cancelled: bool) -> bool {
    failure.code == "E_UNSUPPORTED_URL" && failure.stage == "resolve"
        && !admitted && settled && !cancelled
}
fn generic_batch(
    request: &ExecutionRequest, context: &ExecutionContext<'_>,
    primary: &dyn DownloaderAdapter, secondary: &dyn DownloaderAdapter,
    preferred: Downloader,
) -> Result<ProducedBatch, Failure> {
    if request.resume.is_some() { return Err(Failure::new(FailureCode::Identity, "admission")); }
    let directory = context.workspace().join("primary");
    fs::create_dir(&directory).map_err(|_| Failure::new(FailureCode::Storage, "resolve"))?;
    let admitted = Arc::new(AtomicBool::new(false));
    let attempted = admitted.clone();
    let admission = context.admission.clone();
    let settled = Arc::new(AtomicBool::new(false));
    let observed = settled.clone();
    let observer = context.observer.clone();
    let first = ExecutionContext { bandwidth: context.bandwidth, connections_per_task: context.connections_per_task,
        media_observations: context.media_observations,
        authentication: context.authentication,
        workspace: &directory, lease: context.lease, requirements: context.requirements, control: context.control,
        admission: Arc::new(move |proof| {
            // Even a refused admission may already have frozen queue identity.
            attempted.store(true, Ordering::Release);
            admission(proof)
        }),
        observer: Arc::new(move |event| {
            match &event {
                ProcessObservation::Settled(facts) => observed.store(facts.resources_releasable(), Ordering::Release),
                ProcessObservation::Running { .. } | ProcessObservation::Held(_) => observed.store(false, Ordering::Release),
                _ => {}
            }
            observer(event);
        }),
        events: context.events.clone(),
    };
    context.emit(AdapterEvent::Engine(preferred));
    let result = primary.execute_batch(request, &first);
    let _ = preserve_primary(&directory, context.workspace(), primary.evidence_files(), context.media_observations);
    match result {
        Ok(mut batch) => {
            // The verifier still receives paths relative to the original owned workspace.
            for artifact in &mut batch.artifacts { artifact.relative_path = Path::new("primary").join(&artifact.relative_path); }
            for path in &mut batch.expected_paths { *path = Path::new("primary").join(&*path); }
            Ok(batch)
        }
        Err(failure) if fallback_allowed(&failure, admitted.load(Ordering::Acquire), settled.load(Ordering::Acquire), context.cancelled()) => {
            context.emit(AdapterEvent::Fallback);
            if context.cancelled() { return Err(Failure::new(FailureCode::Cancelled, "cleanup")); }
            let tools = secondary.requirements().subset(&[
                if preferred.other() == Downloader::YtDlp { "yt-dlp.exe" } else { "gallery-dl.exe" },
                "ffmpeg.exe", "ffprobe.exe",
            ]);
            if !context.lease.satisfies(&tools) {
                let mut waiting = Failure::new(FailureCode::Runtime, "runtime");
                waiting.code = "E_WAIT_COMPONENTS".into();
                return Err(waiting);
            }
            // Only the second engine may produce results now; it cannot read primary records.
            context.emit(AdapterEvent::Engine(preferred.other()));
            let second = ExecutionContext { bandwidth: context.bandwidth, connections_per_task: context.connections_per_task,
                media_observations: context.media_observations, authentication: context.authentication,
                workspace: context.workspace, lease: context.lease, requirements: &tools,
                control: context.control, observer: context.observer.clone(), admission: context.admission.clone(), events: context.events.clone(),
            };
            secondary.execute_batch(request, &second)
        }
        Err(failure) => Err(failure),
    }
}
pub(crate) fn preserve_primary(source: &Path, target: &Path, files: &[(&str, u64)], observations: &crate::download::media_observation::Observations) -> Result<(), String> {
    for &(name, limit) in files {
        if crate::download::media_observation::optional(name) {
            observations.preserve(source, target, name, &format!("primary-{name}"), limit);
            continue;
        }
        let copied = (|| -> Result<(), String> {
            if Path::new(name).components().count() != 1 { return Err("Invalid primary evidence name".into()); }
            let path = source.join(name);
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error.to_string()),
            };
            if !super::super::is_plain_file(&metadata) { return Err("Unsafe primary evidence".into()); }
            if metadata.len() > limit { return Err("Primary diagnostic exceeded its bound".into()); }
            let mut input = fs::File::open(path).map_err(|e| e.to_string())?.take(limit + 1);
            let mut output = tempfile::NamedTempFile::new_in(source).map_err(|e| e.to_string())?;
            if std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())? > limit { return Err("Primary evidence changed".into()); }
            output.persist_noclobber(target.join(format!("primary-{name}"))).map_err(|e| e.error.to_string())?;
            Ok(())
        })();
        if copied.is_err() {
            let phase = if name.starts_with("resolve-") { "primary-resolve-diagnostics" } else { "primary-transfer-diagnostics" };
            observations.save(target, phase, None);
        }
    }
    Ok(())
}
impl DownloaderAdapter for AutomaticAdapter {
    fn kind(&self) -> MediaKind {
        MediaKind::Video
    }
    fn requirements(&self) -> &TrustedRuntimeRequirements {
        &self.requirements
    }
    fn requirements_for(&self, accepted: &crate::download::request::Accepted, inspect_only: bool) -> TrustedRuntimeRequirements {
        if inspect_only { return self.requirements.subset(&["yt-dlp.exe"]); }
        if accepted.artifact == crate::download::request::RequestedArtifact::Cover {
            return self.requirements.subset(&["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe"]);
        }
        let gallery = accepted.intent.clip.is_none() && (matches!(accepted.object, Object::Gallery { .. })
            || matches!(accepted.object, Object::Generic { .. }) && accepted.preferred_engine == Downloader::GalleryDl);
        self.requirements.subset(&[if gallery { "gallery-dl.exe" } else { "yt-dlp.exe" }, "ffmpeg.exe", "ffprobe.exe"])
    }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
        let mut batch = self.execute_batch(request, context)?;
        if let Some(failure) = batch.failure { return Err(failure); }
        if batch.artifacts.len() != 1 { return Err(Failure::new(FailureCode::Media, "verify")); }
        Ok(batch.artifacts.remove(0))
    }
    fn inspect(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> Result<crate::download::inspection::Inspection, Failure> {
        if matches!(request.accepted.object, Object::Gallery { .. }) {
            return Err(Failure::new(FailureCode::UnsupportedObject, "resolve"));
        }
        context.emit(AdapterEvent::Engine(Downloader::YtDlp));
        self.video.inspect(request, context)
    }
    fn execute_batch(
        &self,
        request: &ExecutionRequest,
        context: &ExecutionContext<'_>,
    ) -> Result<ProducedBatch, Failure> {
        if request.accepted.intent.clip.is_some() || request.accepted.artifact == crate::download::request::RequestedArtifact::Cover {
            // A gallery fallback has no interval contract and must never download the whole source.
            context.emit(AdapterEvent::Engine(Downloader::YtDlp));
            return self.video.execute_batch(request, context);
        }
        if matches!(request.accepted.object, Object::Generic { .. }) {
            let preferred = request.accepted.preferred_engine;
            let (primary, secondary): (&dyn DownloaderAdapter, &dyn DownloaderAdapter) = match preferred {
                Downloader::YtDlp => (&self.video, &self.gallery),
                Downloader::GalleryDl => (&self.gallery, &self.video),
            };
            generic_batch(request, context, primary, secondary, preferred)
        } else {
            context.emit(AdapterEvent::Engine(if matches!(request.accepted.object, Object::Gallery { .. }) { Downloader::GalleryDl } else { Downloader::YtDlp }));
            self.select(request).execute_batch(request, context)
        }
    }
    fn execute_backend(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>, backend: Downloader) -> Result<ProducedBatch, Failure> {
        context.emit(AdapterEvent::Engine(backend));
        match backend { Downloader::YtDlp => self.video.execute_batch(request, context), Downloader::GalleryDl => self.gallery.execute_batch(request, context) }
    }
    fn evidence_files(&self) -> &[(&str, u64)] {
        EVIDENCE
    }
}
const EVIDENCE: &[(&str, u64)] = &[
    ("primary-resolve-settlement.txt", 65536),
    ("primary-transfer-settlement.txt", 65536),
    ("primary-final-object.txt", 4096),
    ("primary-gallery-after.jsonl", 8 * 1024 * 1024),
    ("primary-gallery-skip.jsonl", 8 * 1024 * 1024),
    ("primary-resolve-command.json", 65536),
    ("primary-transfer-command.json", 65536),
    ("primary-resolve-settlement.log", 65536),
    ("primary-transfer-settlement.log", 65536),
    ("primary-resolve-media.json", 65536),
    ("primary-transfer-media.json", 65536),
    ("resolve-settlement.txt", 65536),
    ("transfer-settlement.txt", 65536),
    ("final-object.txt", 4096),
    ("resolve-media.json", 65536),
    ("transfer-media.json", 65536),
    ("gallery-after.jsonl", 8 * 1024 * 1024),
    ("gallery-skip.jsonl", 8 * 1024 * 1024),
    ("resolve-command.json", 8 * 1024 * 1024),
    ("transfer-command.json", 8 * 1024 * 1024),
    ("resolve-settlement.log", 65536),
    ("transfer-settlement.log", 65536),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{adapter::IdentityAdmission, contract::{IdentityAttestation, ProducedArtifact, VerificationRequirements}, process_supervisor::{Control, SettlementFacts}, request::{Accepted, DownloadIntent, Identity, Quality, Site}, runtime::RuntimeManager};
    use std::sync::atomic::AtomicUsize;

    struct Fixture { requirements: TrustedRuntimeRequirements, mode: u8, calls: AtomicUsize, diagnostic_fault: bool, budget: Option<Arc<crate::download::bandwidth::Bandwidth>> }
    impl Fixture { fn new(mode: u8) -> Self { Self { requirements: TrustedRuntimeRequirements::empty(), mode, calls: AtomicUsize::new(0), diagnostic_fault: false, budget: None } } }
    impl DownloaderAdapter for Fixture {
        fn kind(&self) -> MediaKind { MediaKind::Data }
        fn requirements(&self) -> &TrustedRuntimeRequirements { &self.requirements }
        fn evidence_files(&self) -> &[(&str,u64)] { &[("resolve-stdout.log", 1024)] }
        fn execute(&self, _: &ExecutionRequest, _: &ExecutionContext<'_>) -> AdapterResult { unreachable!() }
        fn execute_batch(&self, _: &ExecutionRequest, context: &ExecutionContext<'_>) -> Result<ProducedBatch, Failure> {
            if let Some(expected) = &self.budget {
                let (actual, job) = context.bandwidth.expect("generic engines must retain the queue budget");
                assert!(Arc::ptr_eq(expected, actual));
                assert_eq!(job, 71);
                assert_eq!(context.connections_per_task, 8);
            }
            self.calls.fetch_add(1, Ordering::AcqRel);
            let identity = Identity { id: "fixture".into(), title: "Fixture".into(), site: Site::Generic, part: None };
            if self.mode == 1 {
                context.admit(&IdentityAttestation { identity: identity.clone(), aliases: vec![] })?;
            }
            if self.mode != 2 {
                (context.observer)(ProcessObservation::Settled(SettlementFacts { root_waited: true, job_active_zero: true, stdout_reader_joined: true, stderr_reader_joined: true, callback_consumer_joined: true, ..Default::default() }));
            }
            if self.mode == 5 { context.control.cancel(); }
            fs::write(context.workspace().join("resolve-stdout.log"), format!("engine {}", self.mode)).unwrap();
            if self.diagnostic_fault {
                fs::create_dir(context.workspace().parent().unwrap().join("primary-resolve-stdout.log")).unwrap();
            }
            if self.mode == 3 || self.mode == 4 {
                Ok(ProducedBatch { artifacts: vec![ProducedArtifact { relative_path: "media.bin".into(), identity, kind: MediaKind::Data, verification: VerificationRequirements::Data }], failure: (self.mode==4).then(|| Failure::new(FailureCode::Unknown, "transfer")), total: Some(if self.mode==4 { 2 } else { 1 }), collection: self.mode==4, expected_paths: vec!["media.bin".into()] })
            } else { Err(crate::download::diagnostics::known(if self.mode == 6 { "E_ACCESS_DENIED" } else { "E_UNSUPPORTED_URL" }, "resolve")) }
        }
    }
    fn run_fixture(first: u8, second: u8, refuse_admission: bool) -> (bool, usize, Vec<String>, tempfile::TempDir) {
        run_fixture_with_cancel(first, second, refuse_admission, false, Downloader::YtDlp)
    }
    fn run_fixture_with_cancel(first: u8, second: u8, refuse_admission: bool, cancel_on_fallback: bool, preferred: Downloader) -> (bool, usize, Vec<String>, tempfile::TempDir) {
        let (result, calls, events, root) = run_fixture_case(first, second, refuse_admission, cancel_on_fallback, preferred, false);
        (result.is_ok(), calls, events, root)
    }
    fn run_fixture_case(first: u8, second: u8, refuse_admission: bool, cancel_on_fallback: bool, preferred: Downloader, diagnostic_fault: bool) -> (Result<ProducedBatch, Failure>, usize, Vec<String>, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work"); fs::create_dir(&work).unwrap();
        let control = Control::default();
        let requirements = TrustedRuntimeRequirements::empty();
        let lease = RuntimeManager::new(root.path().join("runtime")).prepare(&requirements, &control, Arc::new(|_| {}), |_| {}).unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured = events.clone();
        let event_control = control.clone();
        let admission: IdentityAdmission = Arc::new(move |_| if refuse_admission { Err("E_DUPLICATE: fixture".into()) } else { Ok(()) });
        let observations = Default::default();
        let budget = crate::download::bandwidth::Bandwidth::new(Some(100_000));
        let context = ExecutionContext { bandwidth: Some((&budget,71)), connections_per_task: 8, media_observations: &observations, authentication: None, workspace: &work, lease: &lease, requirements: &requirements, control: &control, observer: Arc::new(|_| {}), admission, events: Arc::new(move |event| { if cancel_on_fallback && matches!(event, AdapterEvent::Fallback) { event_control.cancel(); } captured.lock().unwrap().push(format!("{event:?}")); }) };
        let request = ExecutionRequest { accepted: Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: "https://example.com/work".into(), quality: Quality::Saver, output_dir: root.path().into() }).unwrap(), resume: None };
        let mut primary = Fixture::new(first); let mut secondary = Fixture::new(second);
        primary.budget = Some(budget.clone()); secondary.budget = Some(budget.clone());
        primary.diagnostic_fault = diagnostic_fault;
        let result = generic_batch(&request, &context, &primary, &secondary, preferred);
        if diagnostic_fault {
            assert!(observations.summary().contains("phase=resolve status=unavailable"));
        }
        assert_eq!(primary.calls.load(Ordering::Acquire), 1);
        if first==3 || first==4 {
            let batch = result.as_ref().unwrap();
            assert_eq!(batch.artifacts[0].relative_path, Path::new("primary/media.bin"));
            assert_eq!(batch.expected_paths, [std::path::PathBuf::from("primary/media.bin")]);
        }
        let captured = events.lock().unwrap().clone();
        (result, secondary.calls.load(Ordering::Acquire), captured, root)
    }
    #[test]
    fn primary_diagnostic_failure_preserves_results_and_fallback_barriers() {
        for mode in [0, 1, 2, 3, 4, 5, 6] {
            let (result, calls, events, _) = run_fixture_case(mode, 3, false, false, Downloader::YtDlp, true);
            assert_eq!(calls, usize::from(mode == 0), "mode {mode}");
            if mode == 0 || mode == 3 || mode == 4 {
                assert!(result.is_ok(), "mode {mode}");
            } else {
                let failure = result.err().unwrap();
                assert_eq!(failure.code, if mode == 6 { "E_ACCESS_DENIED" } else { "E_UNSUPPORTED_URL" });
                assert_eq!(events, ["Engine(YtDlp)"]);
            }
        }
        let (result, calls, events, _) = run_fixture_case(0, 3, false, true, Downloader::YtDlp, true);
        assert_eq!(result.err().unwrap().code, "E_CANCELLED");
        assert_eq!(calls, 0);
        assert_eq!(events, ["Engine(YtDlp)", "Fallback"]);
    }
    #[test]
    fn primary_diagnostic_failure_is_bounded_and_does_not_skip_later_records() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("resolve-settlement.txt"), b"settled").unwrap();
        fs::write(source.join("transfer-settlement.txt"), b"complete").unwrap();
        fs::create_dir(root.path().join("primary-resolve-settlement.txt")).unwrap();
        let observations = Default::default();
        preserve_primary(&source, root.path(), &[("resolve-settlement.txt", 16), ("transfer-settlement.txt", 16)], &observations).unwrap();
        assert_eq!(fs::read(root.path().join("primary-transfer-settlement.txt")).unwrap(), b"complete");
        assert_eq!(observations.summary(), "\nmedia_observation phase=resolve status=unavailable\n");
        fs::write(source.join("transfer-command.json"), b"oversized-private-diagnostic").unwrap();
        preserve_primary(&source, root.path(), &[("transfer-command.json", 4)], &observations).unwrap();
        assert!(!root.path().join("primary-transfer-command.json").exists());
        assert!(observations.summary().contains("phase=transfer status=unavailable"));
    }
    #[test]
    fn unavailable_secondary_is_a_waiting_boundary_after_primary_settlement_and_before_secondary_call() {
        let root = tempfile::tempdir().unwrap();
        let control = Control::default();
        let requirements = TrustedRuntimeRequirements::empty();
        let lease = RuntimeManager::new(root.path().join("runtime")).prepare(&requirements, &control, Arc::new(|_| {}), |_| {}).unwrap();
        let context = ExecutionContext { bandwidth: None, connections_per_task: 4, media_observations: &Default::default(), authentication: None, workspace: root.path(), lease: &lease,
            requirements: &requirements, control: &control, observer: Arc::new(|_| {}), admission: Arc::new(|_| panic!("must not admit")), events: Arc::new(|_| {}) };
        let request = ExecutionRequest { accepted: Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: "https://example.com/work".into(), quality: Quality::Saver, output_dir: root.path().into() }).unwrap(), resume: None };
        let primary = Fixture::new(0);
        let mut secondary = Fixture::new(3);
        secondary.requirements = TrustedRuntimeRequirements::compiled(&[("gallery-dl.exe", &["--version"])], &[]);
        let failure = generic_batch(&request, &context, &primary, &secondary, Downloader::YtDlp).err().unwrap();
        assert_eq!(failure.code, "E_WAIT_COMPONENTS");
        assert_eq!(primary.calls.load(Ordering::Acquire), 1);
        assert_eq!(secondary.calls.load(Ordering::Acquire), 0);
    }
    #[test]
    fn fallback_is_single_sequential_and_preserves_separate_engine_records() {
        let (ok, calls, events, root) = run_fixture(0, 0, false);
        assert!(!ok); assert_eq!(calls, 1); assert_eq!(events, ["Engine(YtDlp)", "Fallback", "Engine(GalleryDl)"]);
        assert_eq!(fs::read_to_string(root.path().join("work/primary-resolve-stdout.log")).unwrap(), "engine 0");
        assert!(root.path().join("work/primary/resolve-stdout.log").is_file());
        assert!(root.path().join("work/resolve-stdout.log").is_file());
        let (ok, calls, events, _) = run_fixture(0, 3, false);
        assert!(ok); assert_eq!(calls, 1); assert_eq!(events, ["Engine(YtDlp)", "Fallback", "Engine(GalleryDl)"]);
        let (ok, calls, events, _) = run_fixture_with_cancel(0, 3, false, false, Downloader::GalleryDl);
        assert!(ok); assert_eq!(calls, 1); assert_eq!(events, ["Engine(GalleryDl)", "Fallback", "Engine(YtDlp)"]);
    }
    #[test]
    fn cancellation_at_switch_does_not_start_secondary() {
        let (ok, calls, events, _) = run_fixture_with_cancel(0, 3, false, true, Downloader::YtDlp);
        assert!(!ok);
        assert_eq!(calls, 0);
        assert_eq!(events, ["Engine(YtDlp)", "Fallback"]);
    }
    #[test]
    fn success_partial_admission_unsettled_and_cancelled_results_never_switch() {
        for mode in [1,2,3,4,5] {
            let (_, calls, events, _) = run_fixture(mode, 0, false);
            assert_eq!(calls, 0, "mode {mode}"); assert_eq!(events, ["Engine(YtDlp)"]);
        }
        assert_eq!(run_fixture(1,0,true).1, 0);
    }
    #[test]
    fn only_explicit_unsupported_resolution_before_admission_can_fallback() {
        let failure = crate::download::diagnostics::known("E_UNSUPPORTED_URL", "resolve");
        assert!(fallback_allowed(&failure, false, true, false));
        assert!(!fallback_allowed(&failure, true, true, false));
        assert!(!fallback_allowed(&failure, false, false, false));
        assert!(!fallback_allowed(&failure, false, true, true));
        assert!(!fallback_allowed(&crate::download::diagnostics::known("E_UNSUPPORTED_URL", "transfer"), false, true, false));
        for code in ["E_ENGINE_FAILED","E_OBJECT_UNSUPPORTED","E_IDENTITY","E_MEDIA","E_ACCESS_DENIED","E_RATE_LIMIT","E_NETWORK_TEMPORARY","E_CANCELLED","E_STORAGE","E_URL_UNSAFE","E_ROUTE_UNSUPPORTED","E_RUNTIME","E_UNAVAILABLE","E_UNKNOWN"] {
            assert!(!fallback_allowed(&crate::download::diagnostics::known(code, "resolve"), false, true, false), "{code}");
        }
    }
}
