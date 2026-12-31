use super::yt_dlp::YtDlpAdapter;
use crate::download::{
    adapter::{DownloaderAdapter, ExecutionContext},
    contract::{AdapterResult, Downloader, ExecutionRequest, MediaKind},
    diagnostics::Failure,
    process_supervisor::ProcessObservation,
    request::Accepted,
    runtime::TrustedRuntimeRequirements,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
pub struct AutomaticAdapter {
    video: YtDlpAdapter,
}
impl AutomaticAdapter {
    pub fn new(requirements: TrustedRuntimeRequirements) -> Self {
        Self {
            video: YtDlpAdapter::new(requirements),
        }
    }
}
fn managed_document_gap(
    request: &ExecutionRequest,
    context: &ExecutionContext<'_>,
    run: impl FnOnce(&ExecutionContext<'_>) -> AdapterResult,
) -> AdapterResult {
    let (Some(manager), Some(target)) = (context.extractor, super::anonymous::target_for(request)) else {
        return run(context);
    };
    let admitted = Arc::new(AtomicBool::new(false));
    let settled = Arc::new(AtomicBool::new(false));
    let seen = admitted.clone();
    let done = settled.clone();
    let admission = context.admission.clone();
    let observer = context.observer.clone();
    let mut tracked = context.with_workspace(context.workspace());
    tracked.observer = Arc::new(move |event| {
        match &event {
            ProcessObservation::Settled(facts) => {
                done.store(facts.resources_releasable(), Ordering::Release)
            }
            ProcessObservation::Running { .. } | ProcessObservation::Held(_) => {
                done.store(false, Ordering::Release)
            }
            _ => {}
        }
        observer(event)
    });
    tracked.admission = Arc::new(move |proof| {
        seen.store(true, Ordering::Release);
        admission(proof)
    });
    match run(&tracked) {
        Err(failure)
            if super::anonymous::eligible(&failure, admitted.load(Ordering::Acquire),
                settled.load(Ordering::Acquire), context.cancelled())
                =>
        {
            if context.current_page.is_some_and(|page| page.expired()) { return Err(failure); }
            // Acquisition belongs to the already settled, eligible gap only.
            let component = manager.require_extractor(context.control)
                .map_err(|code| crate::download::diagnostics::known(&code, "runtime"))?;
            if context.cancelled() { return Err(crate::download::diagnostics::known("E_CANCELLED", "runtime")); }
            if let Some(page) = context.current_page {
                if page.expired() { return Err(failure); }
                if page.component().is_ok_and(|cached| cached.sha256()!=component.sha256()) {
                    page.take_prepared();
                }
                page.attach_component(component.clone());
                super::current_page::execute(request, page, &tracked)
            } else {
                super::anonymous::execute(target, request, &tracked, &component)
            }
        }
        result => result,
    }
}
impl DownloaderAdapter for AutomaticAdapter {
    fn kind(&self) -> MediaKind {
        MediaKind::Video
    }
    fn requirements(&self) -> &TrustedRuntimeRequirements {
        self.video.requirements()
    }
    fn requirements_for(
        &self,
        accepted: &Accepted,
        inspect_only: bool,
    ) -> TrustedRuntimeRequirements {
        self.requirements()
            .subset(accepted.required_tools(inspect_only))
    }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
        if request.accepted.pinterest_item.is_some() {
            return super::pinterest::execute(request, context);
        }
        if let Some(page) = context.current_page.filter(|p| !p.uses_official()) {
            return super::current_page::execute(request, page, context);
        }
        context.emit(crate::download::contract::AdapterEvent::Engine(
            Downloader::YtDlp,
        ));
        let result = managed_document_gap(request, context, |context| self.video.execute(request, context));
        if let Some(page) = context.current_page { page.clear(); }
        result
    }
    fn inspect(
        &self,
        request: &ExecutionRequest,
        context: &ExecutionContext<'_>,
    ) -> Result<crate::download::inspection::Inspection, Failure> {
        context.emit(crate::download::contract::AdapterEvent::Engine(
            Downloader::YtDlp,
        ));
        self.video.inspect(request, context)
    }
    fn evidence_files(&self) -> &[(&str, u64)] {
        EVIDENCE
    }
}
const EVIDENCE: &[(&str, u64)] = &[
    ("anonymous-document.json", 4096),
    ("current-page-selection.json", 4096),
    ("resolve-settlement.txt", 65536),
    ("transfer-settlement.txt", 65536),
    ("final-object.txt", 4096),
    ("resolve-media.json", 65536),
    ("transfer-media.json", 65536),
];

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::download::{
        composition, network,
        process_supervisor::Control,
        request::{DownloadIntent, Quality},
    };
    #[test]
    fn ordinary_weibo_former_gallery_and_generic_have_one_native_attempt_without_retired_tools(
    ) -> Result<(), String> {
        let urls = [
            "https://weibo.com/1234567890/unsupported",
            "https://imgur.com/a/abcde",
            "https://bsky.app/profile/owned.test/post/abc",
            "https://ordinary.example/video",
            "https://www.youtube.com/new-path/abc",
            "https://www.bilibili.com/new-path/abc",
        ];
        let _route = network::test_support::managed_fixture(
            urls.iter().map(|url| (*url).into()).collect(),
            "http://127.0.0.1:9".into(),
        );
        let (tools, mut lease) = super::super::yt_dlp::route_tests::dispatch_fixture()?;
        Arc::get_mut(&mut lease).unwrap().files.remove("aria2c.exe");
        assert!(!lease.files.contains_key("gallery-dl.exe"));
        let requirements =
            composition::requirements().subset(&["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe"]);
        let adapter = AutomaticAdapter::new(requirements.clone());
        for (index, url) in urls.iter().enumerate() {
            let root = tempfile::tempdir_in(tools.path()).unwrap();
            let control = Control::default();
            let observations = Default::default();
            let context = ExecutionContext {
                extractor: None,
                current_page: None,
                bandwidth: None,
                connections_per_task: 1,
                media_observations: &observations,
                authentication: None,
                workspace: root.path(),
                lease: &lease,
                requirements: &requirements,
                control: &control,
                observer: Arc::new(|_| {}),
                admission: Arc::new(|_| Ok(())),
                events: Arc::new(|_| {}),
            };
            let request = ExecutionRequest {
                accepted: Accepted::new(DownloadIntent {
                    url: (*url).into(),
                    quality: Quality::Highest,
                    output_dir: root.path().into(),
                    encoding: crate::download::encoding::EncodingPreference::Cpu,
                    clip: None,
                })?,
                resume: None,
            };
            let failure = adapter.execute_batch(&request, &context).unwrap_err();
            if index == 0 {
                assert_eq!(failure.code, "E_UNSUPPORTED_URL");
                assert_eq!(
                    std::fs::read_to_string(tools.path().join("dispatch.txt"))
                        .unwrap()
                        .lines()
                        .collect::<Vec<_>>(),
                    ["yt-dlp"]
                );
            } else {
                assert_eq!(
                    std::fs::read_to_string(root.path().join("invocations.txt"))
                        .unwrap()
                        .lines()
                        .collect::<Vec<_>>(),
                    ["resolve", "transfer"]
                );
                assert_eq!(
                    failure.engine.as_ref().unwrap().stage,
                    Some(crate::download::diagnostics::EngineStage::Transfer)
                );
            }
        }
        Ok(())
    }
}
