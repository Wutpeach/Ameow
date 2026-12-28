//! Execution port. Uses the existing owner, supervisor and immutable runtime lease.
use super::{
    contract::{AdapterEvent, AdapterResult, ExecutionRequest, IdentityAttestation, MediaKind, ProducedBatch},
    diagnostics::{Failure, FailureCode},
    process_supervisor::{self, Control, ProcessObservation, ProcessOutcome, ProcessSpec},
    runtime::{RuntimeLease, RuntimeManager, TrustedRuntimeRequirements},
    verification::VerifierRegistry,
};
use std::{path::Path, sync::Arc, time::Duration};

pub type IdentityAdmission = Arc<dyn Fn(&IdentityAttestation) -> Result<(), String> + Send + Sync>;
pub type EventSink = Arc<dyn Fn(AdapterEvent) + Send + Sync>;
pub trait DownloaderAdapter: Send + Sync {
    fn kind(&self) -> MediaKind;
    fn requirements(&self) -> &TrustedRuntimeRequirements;
    fn requirements_for(&self, _accepted: &super::request::Accepted, _inspect_only: bool) -> TrustedRuntimeRequirements {
        self.requirements().clone()
    }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult;
    fn inspect(&self, _request: &ExecutionRequest, _context: &ExecutionContext<'_>) -> Result<super::inspection::Inspection, Failure> {
        Err(Failure::new(FailureCode::UnsupportedUrl, "resolve"))
    }
    fn execute_batch(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> Result<ProducedBatch, Failure> {
        self.execute(request, context).map(|artifact| ProducedBatch {
            artifacts: vec![artifact], failure: None, total: Some(1), collection: false, expected_paths: Vec::new(),
        })
    }
    fn evidence_files(&self) -> &[(&str, u64)];
}
#[derive(Clone)]
pub struct DownloadServices {
    pub runtime: Arc<RuntimeManager>,
    pub adapter: Arc<dyn DownloaderAdapter>,
    pub verifiers: Arc<VerifierRegistry>,
}
pub struct ManagedCommand {
    pub tool: &'static str,
    pub args: Vec<String>,
    pub stdout_limit: usize,
    pub stderr_limit: usize,
    pub timeout: Option<Duration>,
}
pub struct ExecutionContext<'a> {
    pub(crate) extractor: Option<&'a RuntimeManager>,
    pub(crate) current_page: Option<&'a super::current_page::CurrentPageContext>,
    pub(crate) bandwidth: Option<(&'a Arc<super::bandwidth::Bandwidth>, u64)>,
    pub(crate) connections_per_task: u8,
    pub(crate) media_observations: &'a super::media_observation::Observations,
    pub(crate) authentication: Option<&'a crate::browser_sessions::Attempt>,
    pub(crate) workspace: &'a Path,
    pub(crate) lease: &'a RuntimeLease,
    pub(crate) requirements: &'a TrustedRuntimeRequirements,
    pub(crate) control: &'a Control,
    pub(crate) observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>,
    pub(crate) admission: IdentityAdmission,
    pub(crate) events: EventSink,
}
impl ExecutionContext<'_> {
    pub(crate) fn with_workspace<'b>(&'b self,workspace:&'b Path)->ExecutionContext<'b>{
        ExecutionContext{extractor: self.extractor, current_page:self.current_page,bandwidth:self.bandwidth,connections_per_task:self.connections_per_task,media_observations:self.media_observations,authentication:self.authentication,workspace,lease:self.lease,requirements:self.requirements,control:self.control,observer:self.observer.clone(),admission:self.admission.clone(),events:self.events.clone()}
    }

    /// Authenticated wire output stays in memory; no engine-supplied headers reach evidence.
    pub fn write_evidence(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        std::fs::write(self.workspace.join(name), if self.authentication.is_some() {
            b"Authenticated engine output omitted; see safe attempt diagnostics.\n".as_slice()
        } else { bytes }).map_err(|e| e.to_string())
    }
    pub fn workspace(&self) -> &Path {
        self.workspace
    }
    pub fn cancelled(&self) -> bool {
        if self.authentication.is_some_and(|auth| !auth.valid()) { self.control.cancel(); }
        self.control.is_cancelled()
    }
    pub fn optional_tool(&self, name: &str) -> Result<Option<std::path::PathBuf>, String> {
        if !matches!(name, "deno.exe" | "aria2c.exe" | "deno" | "aria2c") {
            return Err("Undeclared optional tool requirement".into());
        }
        #[cfg(target_os = "macos")]
        let key = name.strip_suffix(".exe").unwrap_or(name);
        #[cfg(not(target_os = "macos"))]
        let key = name;
        if !self.lease.files.contains_key(key) { return Ok(None); }
        self.lease.file(name).map(Some)
    }
    pub fn tool(&self, name: &str) -> Result<std::path::PathBuf, String> {
        if !self.requirements.contains(name) {
            return Err("Undeclared tool requirement".into());
        }
        self.lease.file(name)
    }
    pub fn admit(&self, proof: &IdentityAttestation) -> Result<(), Failure> {
        let mut proof = proof.clone();
        proof.identity = self.public_identity(&proof.identity).map_err(|_| Failure::new(FailureCode::Runtime, "resolve"))?;
        (self.admission)(&proof).map_err(|error| Failure::new(if error.starts_with("E_DUPLICATE:") { FailureCode::Duplicate } else { FailureCode::Identity }, "admission"))
    }
    pub fn public_identity(&self, identity: &super::request::Identity) -> Result<super::request::Identity, String> {
        let mut identity = identity.clone();
        let title = match self.authentication {
            Some(auth) => auth.public_text(&identity.title)?,
            None => identity.title.clone(),
        };
        identity.title = super::diagnostics::safe_title(&title);
        Ok(identity)
    }
    pub fn emit(&self, event: AdapterEvent) {
        (self.events)(event);
    }
    pub fn run(
        &self,
        command: ManagedCommand,
        output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
    ) -> Result<ProcessOutcome, String> {
        self.run_command(command, output, None, #[cfg(target_os = "macos")] None, #[cfg(target_os = "macos")] None)
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn run_ytdlp(
        &self,
        command: ManagedCommand,
        phase: super::adapters::yt_dlp::InvocationPhase,
        resolution: Option<&serde_json::Value>,
        output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
    ) -> Result<ProcessOutcome, String> {
        if !matches!(command.tool, "yt-dlp.exe" | "yt-dlp") {
            return Err("Managed yt-dlp invocation requires its declared tool".into());
        }
        self.run_command(command, output, None, Some(phase), resolution)
    }
    pub(crate) fn run_engine(
        &self, command: ManagedCommand, input: Option<super::sensitive::SensitiveBytes>,
        output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
        #[cfg(target_os = "macos")] phase: super::adapters::yt_dlp::InvocationPhase,
        #[cfg(target_os = "macos")] resolution: Option<&serde_json::Value>,
    ) -> Result<ProcessOutcome, String> {
        if command.tool != "yt-dlp.exe" { return Err("E_RUNTIME".into()); }
        self.run_command(command, output, input, #[cfg(target_os = "macos")] Some(phase), #[cfg(target_os = "macos")] resolution)
    }
    fn run_command(
        &self,
        command: ManagedCommand,
        output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
        input: Option<super::sensitive::SensitiveBytes>,
        #[cfg(target_os = "macos")] phase: Option<super::adapters::yt_dlp::InvocationPhase>,
        #[cfg(target_os = "macos")] resolution: Option<&serde_json::Value>,
    ) -> Result<ProcessOutcome, String> {
        if self.cancelled() { return Err("E_CANCELLED: authorization or attempt cancelled".into()); }
        let observer = self.observer.clone();
        let combined = Arc::new(move |event: ProcessObservation| {
            if let Some(output) = &output {
                output(event.clone());
            }
            if !matches!(event, ProcessObservation::Output { .. }) {
                observer(event);
            }
        });
        let executable = self.tool(command.tool)?;
        let mut args = command.args;
        let _bandwidth_proxy = if let Some((bandwidth, task)) = self.bandwidth
            && let Some(index) = args.iter().position(|arg| arg == "--proxy") {
            let original = args.get(index + 1).ok_or("E_BANDWIDTH: Missing engine route")?;
            let route = if original.is_empty() { super::network::Route::Direct }
                else { super::network::Route::Proxy(original.clone()) };
            let proxy = super::bandwidth::Proxy::start(bandwidth.clone(), task, route, self.control.clone())?;
            args[index + 1] = proxy.url().to_owned();
            Some(proxy)
        } else { None };
        #[cfg(target_os = "macos")]
        let (executable, args, cancellation) = if command.tool == "yt-dlp.exe" || command.tool == "yt-dlp" {
            let python = self.tool(super::runtime::PYTHON_TOOL)?;
            if phase == Some(super::adapters::yt_dlp::InvocationPhase::Transfer) {
                let (executable, args, cancellation) = super::adapters::yt_dlp::cancellation_macos::Cancellation::invocation(
                    python, &executable, args, self.lease)?;
                (executable, args, Some(cancellation))
            } else {
                let (executable, args) = super::runtime::python_zipapp(python, &executable, args)?;
                (executable, args, None)
            }
        } else { (executable, args, None) };
        let spec = ProcessSpec {
            executable,
            args,
            cwd: self.workspace.into(),
            env: self.requirements.environment(self.workspace)?,
            stdout_limit: command.stdout_limit,
            stderr_limit: command.stderr_limit,
            timeout: command.timeout,
        };
        #[cfg(target_os = "macos")]
        if let Some(phase) = phase {
            let completion = super::adapters::yt_dlp::settlement_macos::ManagedCompletion::for_invocation(
                &spec, self.lease, phase, resolution, self.authentication.is_some(), cancellation,
            )?;
            if let Some(input) = input {
                return process_supervisor::run_engine_input(spec, input, self.control, combined, completion);
            }
            return process_supervisor::run_managed(spec, completion, self.control, combined);
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(input) = input {
            return process_supervisor::run_engine_input(spec, input, self.control, combined);
        }
        process_supervisor::run(spec, self.control, combined)
    }
}
