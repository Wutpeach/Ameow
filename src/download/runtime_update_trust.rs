//! Trust bootstrap for official downloader candidates. No local metadata is an authority.
use super::{
    contract::Downloader,
    network::{self, Route},
    preparation::{ErrorCategory, PreparationFailure, PreparationPhase, PreparationSnapshot, PreparationStage, RuntimeComponent},
    process_supervisor::{Control, ProcessObservation},
    runtime::{self, RuntimeLease, RuntimeManager, TrustedRuntimeRequirements},
    runtime_update::{RuntimeUpdateFailure, UpdateErrorCategory, UpdateService, UpdateStage},
    upstream::normalize_stable_version,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use url::Url;

const MAX_SUMS: u64 = 1024 * 1024;
const MAX_EXECUTABLE: u64 = 128 * 1024 * 1024;
const MAX_SIGNATURE: u64 = 4096;
const PROOF_MAGIC: &[u8; 8] = b"AMEOWSG1";
#[cfg(windows)]
const YT_ASSET: &str = runtime::onedir::ASSET;
#[cfg(target_os = "macos")]
const YT_ASSET: &str = "yt-dlp";
#[cfg(windows)]
const YT_FILE: &str = "yt-dlp.exe";
#[cfg(target_os = "macos")]
const YT_FILE: &str = "yt-dlp";

struct ReleaseProof {
    sums: Vec<u8>,
    signature: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProofRecovery { CachedOnly, CurrentSelection }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProofOrigin { Cached, Bootstrap, Recovery }

impl ReleaseProof {
    fn checksum(&self) -> Result<String, String> {
        super::release_signature::verify(&self.sums, &self.signature)?;
        checksum(&self.sums)
    }

    fn encode(&self) -> Vec<u8> {
        let mut bytes = PROOF_MAGIC.to_vec();
        bytes.extend_from_slice(&(self.sums.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&(self.signature.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&self.sums);
        bytes.extend_from_slice(&self.signature);
        bytes
    }

    #[cfg(test)]
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let proof = Self::decode_unverified(bytes)?;
        proof.checksum()?;
        Ok(proof)
    }
    fn decode_unverified(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 16 || &bytes[..8] != PROOF_MAGIC {
            return Err("E_UPDATE_SIGNATURE".into());
        }
        let sums = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let signature = u32::from_be_bytes(bytes[12..16].try_into().unwrap()) as usize;
        if sums == 0 || sums > MAX_SUMS as usize || signature == 0
            || signature > MAX_SIGNATURE as usize || bytes.len() != 16 + sums + signature {
            return Err("E_UPDATE_SIGNATURE".into());
        }
        let proof = Self { sums: bytes[16..16+sums].to_vec(), signature: bytes[16+sums..].to_vec() };
        Ok(proof)
    }
    fn checksum_for(&self, downloader: Downloader, _version: &str) -> Result<String, String> {
        match downloader {
            Downloader::YtDlp => self.checksum(),
            Downloader::GalleryDl => Err("E_UPDATE_COMPONENT".into()),
        }
    }

    fn persist(&self, root: &Path, version: &str) -> Result<(), String> {
        let dir = root.join("release-proofs");
        runtime::safe_dir(&dir).map_err(|_| "E_UPDATE_STORAGE")?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| "E_UPDATE_STORAGE")?;
        temp.write_all(&self.encode()).and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "E_UPDATE_STORAGE")?;
        temp.persist(dir.join(format!("{version}.proof"))).map_err(|_| "E_UPDATE_STORAGE")?;
        Ok(())
    }
}

#[cfg(test)]
fn signed_release(
    root: &Path, version: &str, fetch: impl FnMut(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<(ReleaseProof, bool), String> {
    signed_release_for(root, Downloader::YtDlp, version, fetch)
}
#[cfg(test)]
fn signed_release_for(
    root: &Path, downloader: Downloader, version: &str, fetch: impl FnMut(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<(ReleaseProof, bool), String> {
    signed_release_with_recovery(root, downloader, version, ProofRecovery::CachedOnly, fetch)
        .map(|(proof, origin)| (proof, origin != ProofOrigin::Cached))
}
fn signed_release_with_recovery(
    root: &Path, downloader: Downloader, version: &str, recovery: ProofRecovery,
    mut fetch: impl FnMut(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<(ReleaseProof, ProofOrigin), String> {
    let dir = root.join("release-proofs");
    match fs::symlink_metadata(&dir) {
        Ok(_) => { runtime::typed_safe_existing_dir(&dir).map_err(|_| "E_UPDATE_STORAGE")?; }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("E_UPDATE_STORAGE".into()),
    }
    let proof_name = if downloader == Downloader::YtDlp { version.to_owned() } else { format!("gallery-{version}") };
    let path = dir.join(format!("{proof_name}.proof"));
    let origin = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !super::is_plain_file(&meta) {
                return Err("E_UPDATE_STORAGE".into());
            }
            let file = runtime::open_identity_file(&path)
                .map_err(|_| "E_UPDATE_STORAGE")?;
            let mut bytes = Vec::new();
            file.take(MAX_SUMS + MAX_SIGNATURE + 17).read_to_end(&mut bytes)
                .map_err(|_| "E_UPDATE_STORAGE")?;
            let cached = ReleaseProof::decode_unverified(&bytes).and_then(|proof| {
                proof.checksum_for(downloader, version)?;
                Ok(proof)
            });
            match cached {
                Ok(proof) => return Ok((proof, ProofOrigin::Cached)),
                Err(_) if recovery == ProofRecovery::CurrentSelection => ProofOrigin::Recovery,
                Err(error) => return Err(error),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ProofOrigin::Bootstrap,
        Err(_) => return Err("E_UPDATE_STORAGE".into()),
    };
    let base = release_base(downloader, version);
    let sums = if downloader == Downloader::YtDlp { "SHA2-256SUMS" } else { "SHA256SUMS" };
    let proof = ReleaseProof {
        sums: fetch(&format!("{base}/{sums}"), MAX_SUMS)?,
        signature: fetch(&format!("{base}/{sums}.sig"), MAX_SIGNATURE)?,
    };
    proof.checksum_for(downloader, version)?;
    Ok((proof, origin))
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("github.com" | "release-assets.githubusercontent.com" | "codeberg.org")
        )
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn get(url: &str, control: &Control, failure: &mut RuntimeUpdateFailure) -> Result<reqwest::blocking::Response, String> {
    let mut url = Url::parse(url).map_err(|_| "E_UPDATE_URL")?;
    for _ in 0..8 {
        if control.is_cancelled() {
            return Err("E_UPDATE_CANCELLED".into());
        }
        if !allowed(&url) {
            return Err("E_UPDATE_URL".into());
        }
        failure.service = UpdateService::from_url(url.as_str());
        failure.http_status = None;
        failure.retry_after_seconds = None;
        failure.retry_at_unix_seconds = None;
        let route = network::resolve(url.as_str()).map_err(|_| "E_UPDATE_ROUTE")?;
        let mut client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300));
        if let Route::Proxy(proxy) = route {
            client = client.proxy(reqwest::Proxy::all(proxy).map_err(|_| "E_UPDATE_ROUTE")?);
        }
        let response = client
            .build()
            .map_err(|_| "E_UPDATE_NETWORK")?
            .get(url.clone())
            .header(reqwest::header::USER_AGENT, "Ameow-Next/0.1")
            .send()
            .map_err(|e| if e.is_timeout() { "E_UPDATE_TIMEOUT" } else if e.is_connect() { "E_UPDATE_CONNECT" } else { "E_UPDATE_NETWORK" })?;
        failure.response(&response);
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| { failure.response(&response); "E_UPDATE_HTTP" })?;
            url = url.join(location).map_err(|_| "E_UPDATE_URL")?;
            continue;
        }
        if !response.status().is_success() {
            failure.response(&response);
            return Err("E_UPDATE_HTTP".into());
        }
        return Ok(response);
    }
    Err("E_UPDATE_HTTP".into())
}

fn checksum(bytes: &[u8]) -> Result<String, String> {
    checksum_named(bytes, YT_ASSET)
}
fn checksum_named(bytes: &[u8], asset: &str) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "E_UPDATE_CHECKSUM")?;
    let mut found = None;
    for line in text.lines() {
        let Some((digest, name)) = line.split_once("  ") else {
            continue;
        };
        if name != asset {
            continue;
        }
        if found.is_some() || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("E_UPDATE_CHECKSUM".into());
        }
        found = Some(digest.to_ascii_uppercase());
    }
    found.ok_or_else(|| "E_UPDATE_CHECKSUM".into())
}

fn verify_hash(actual: &str, expected: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err("E_UPDATE_HASH".into())
    }
}

fn read_bounded(
    mut input: impl Read,
    limit: u64,
    control: &Control,
    mut output: impl Write,
    mut progress: impl FnMut(u64),
) -> Result<(u64, String), String> {
    let mut size = 0_u64;
    let mut hash = Sha256::new();
    let mut buffer = [0_u8; 65536];
    loop {
        if control.is_cancelled() {
            return Err("E_UPDATE_CANCELLED".into());
        }
        let n = input.read(&mut buffer).map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut { "E_UPDATE_TIMEOUT" } else { "E_UPDATE_NETWORK" }
        })?;
        if n == 0 {
            break;
        }
        size = size.checked_add(n as u64).ok_or("E_UPDATE_SIZE")?;
        if size > limit {
            return Err("E_UPDATE_SIZE".into());
        }
        hash.update(&buffer[..n]);
        output
            .write_all(&buffer[..n])
            .map_err(|_| "E_UPDATE_STORAGE")?;
        progress(size);
    }
    if size == 0 {
        return Err("E_UPDATE_SIZE".into());
    }
    Ok((size, format!("{:X}", hash.finalize())))
}

fn cached_artifact(
    discovery: &runtime::CandidateDiscovery,
    file_name: &str,
    expected: &str,
    control: &Control,
) -> Result<Option<(PathBuf, u64, File)>, String> {
    for directory in &discovery.paths {
        if control.is_cancelled() {
            return Err("E_UPDATE_CANCELLED".into());
        }
        if runtime::typed_safe_existing_dir(directory).is_err() {
            continue;
        }
        let path = directory.join(file_name);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_EXECUTABLE {
            continue;
        }
        if let Ok(guard) = runtime::check_file(&path, expected) {
            let size = guard.metadata().map_err(|_| "E_UPDATE_STORAGE")?.len();
            if size > 0 && size <= MAX_EXECUTABLE {
                return Ok(Some((path, size, guard)));
            }
        }
    }
    Ok(None)
}

// Marker fields only select a candidate; RuntimeManager authenticates its complete catalog/files.
// Keeping the identity guard avoids hashing a healthy selected asset twice on restart.
#[cfg(target_os = "macos")]
fn cached_artifact_hint(discovery: &runtime::CandidateDiscovery, file_name: &str, component_name: &str, expected: &str, control: &Control) -> Result<Option<(PathBuf, u64, File)>, String> {
    for directory in &discovery.paths {
        if control.is_cancelled() { return Err("E_UPDATE_CANCELLED".into()); }
        if runtime::typed_safe_existing_dir(directory).is_err() { continue; }
        let marker = directory.join("complete.json");
        let Ok(metadata) = fs::symlink_metadata(&marker) else { continue; };
        if !super::is_plain_file(&metadata) || metadata.len() > 65536 { continue; }
        let Ok(file) = runtime::open_identity_file(&marker) else { continue; };
        let Ok(manifest) = serde_json::from_reader::<_, runtime::Manifest>(file.take(65537)) else { continue; };
        if !manifest.components.iter().any(|component| component.name == component_name && component.sha256 == expected) { continue; }
        let path = directory.join(file_name);
        let Ok(metadata) = fs::symlink_metadata(&path) else { continue; };
        if !super::is_plain_file(&metadata) { continue; }
        let Ok(guard) = runtime::open_identity_file(&path) else { continue; };
        let metadata = guard.metadata().map_err(|_| "E_UPDATE_STORAGE")?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_EXECUTABLE { continue; }
        return Ok(Some((path, metadata.len(), guard)));
    }
    Ok(None)
}

fn release_base(downloader: Downloader, version: &str) -> String {
    let _ = downloader;
    format!("https://github.com/yt-dlp/yt-dlp/releases/download/{version}")
}
fn asset_name(downloader: Downloader, _version: &str) -> String {
    let _ = downloader;
    YT_ASSET.into()
}
fn tool_name(downloader: Downloader) -> &'static str {
    let _ = downloader;
    YT_FILE
}

pub(crate) fn prepare_selected_diagnosed(
    root: PathBuf, selection: &super::runtime_update::Selection, allow_acquire: bool,
    requirements: &TrustedRuntimeRequirements, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>, progress: impl FnMut(PreparationSnapshot),
) -> Result<Arc<RuntimeLease>, RuntimeUpdateFailure> {
    prepare_selected_with_recovery(root, selection, allow_acquire, ProofRecovery::CachedOnly,
        requirements, control, observer, progress)
}

pub(crate) fn prepare_selected_recovery_diagnosed(
    root: PathBuf, selection: &super::runtime_update::Selection, allow_acquire: bool,
    requirements: &TrustedRuntimeRequirements, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>, progress: impl FnMut(PreparationSnapshot),
) -> Result<Arc<RuntimeLease>, RuntimeUpdateFailure> {
    prepare_selected_with_recovery(root, selection, allow_acquire, ProofRecovery::CurrentSelection,
        requirements, control, observer, progress)
}

fn prepare_selected_with_recovery(
    root: PathBuf, selection: &super::runtime_update::Selection, allow_acquire: bool, recovery: ProofRecovery,
    requirements: &TrustedRuntimeRequirements, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>, progress: impl FnMut(PreparationSnapshot),
) -> Result<Arc<RuntimeLease>, RuntimeUpdateFailure> {
    let mut failure = RuntimeUpdateFailure::new(selection.downloader, UpdateStage::Unknown, UpdateService::Unknown);
    prepare_selected_inner(root, selection, allow_acquire, recovery, requirements, control, observer, progress, &mut failure,
        |downloader, url, limit, failure| {
            let mut bytes = Vec::new();
            set_context(failure, downloader, UpdateStage::FetchMetadata, UpdateService::from_url(url));
            read_bounded(get(url, control, failure)?, limit, control, &mut bytes, |_| {})?;
            Ok(bytes)
        })
        .map_err(|error| {
            if failure.category == UpdateErrorCategory::Unknown { failure.classify(&error); }
            let component_name = failure.component.map(|component| match component {
                RuntimeComponent::YtDlp => "yt-dlp", RuntimeComponent::GalleryDl => "gallery-dl",
                RuntimeComponent::Deno => "deno", RuntimeComponent::Aria2 => "aria2", RuntimeComponent::Ffmpeg => "ffmpeg", RuntimeComponent::Runtime => "runtime",
            });
            failure.target_version = match failure.component {
                Some(RuntimeComponent::YtDlp) => selection.version_for(Downloader::YtDlp).map(str::to_owned),
                Some(RuntimeComponent::GalleryDl) => selection.version_for(Downloader::GalleryDl).map(str::to_owned),
                _ => None,
            }.or_else(|| runtime::manifest().ok().and_then(|manifest| manifest.components.into_iter()
                .find(|component| Some(component.name.as_str()) == component_name).map(|component| component.version)));
            failure.downloader = selection.downloader;
            failure
        })
}

fn set_context(failure: &mut RuntimeUpdateFailure, downloader: Downloader, stage: UpdateStage, service: UpdateService) {
    *failure = RuntimeUpdateFailure::new(downloader, stage, service);
}

fn preparation_error(failure: &mut RuntimeUpdateFailure, error: &PreparationFailure) {
    failure.candidates = error.candidates;
    failure.operation = error.operation;
    failure.raw_os_error = error.raw_os_error;
    failure.component = Some(error.component);
    if let Some(downloader) = match error.component { RuntimeComponent::YtDlp => Some(Downloader::YtDlp), RuntimeComponent::GalleryDl => Some(Downloader::GalleryDl), _ => None } {
        failure.downloader = downloader;
    }
    failure.stage = match error.stage {
        PreparationStage::Acquire => UpdateStage::Download,
        PreparationStage::Verify | PreparationStage::Extract | PreparationStage::Probe | PreparationStage::Cache => UpdateStage::Verify,
        PreparationStage::Publish => UpdateStage::Activate,
    };
    failure.service = UpdateService::Unknown;
    failure.http_status = error.http_status;
    failure.retry_after_seconds = None;
    failure.retry_at_unix_seconds = None;
    failure.category = match error.category {
        ErrorCategory::Timeout => UpdateErrorCategory::Timeout,
        ErrorCategory::Connect => UpdateErrorCategory::Connect,
        ErrorCategory::ProxyRouting => UpdateErrorCategory::Route,
        ErrorCategory::Http => UpdateErrorCategory::Http,
        ErrorCategory::Size => UpdateErrorCategory::Size,
        ErrorCategory::Hash => UpdateErrorCategory::Hash,
        ErrorCategory::Probe => UpdateErrorCategory::Probe,
        ErrorCategory::Permission | ErrorCategory::Storage => UpdateErrorCategory::Storage,
        ErrorCategory::Cancelled => UpdateErrorCategory::Cancelled,
        ErrorCategory::Extract | ErrorCategory::Unknown => UpdateErrorCategory::Unknown,
    };
    if error.category != ErrorCategory::Cancelled {
        use super::preparation::PreparationOperation as O;
        failure.category = match error.operation {
            Some(O::CandidateLimit) => UpdateErrorCategory::CandidateLimit,
            Some(O::CandidateDiscoveryBudget) => UpdateErrorCategory::DiscoveryBudget,
            Some(O::CandidateCountIncomplete) => UpdateErrorCategory::CountIncomplete,
            _ => failure.category,
        };
    }
}

fn matches_recommended(selection: &super::runtime_update::Selection, catalog: &runtime::Manifest, requirements: &TrustedRuntimeRequirements) -> bool {
    [Downloader::YtDlp].into_iter().all(|downloader| {
        !requirements.contains(tool_name(downloader)) || selection.version_for(downloader).is_none_or(|version| catalog.components.iter()
            .any(|component| component.name == downloader.label() && component.version == version))
    })
}

#[cfg(windows)]
#[derive(Default)]
struct ProbeBarrier(std::sync::atomic::AtomicUsize);

#[cfg(windows)]
impl ProbeBarrier {
    // A probe stage can fail before Running is delivered. Only the supervisor's final
    // settlement callback clears a pending child, including on opaque run errors.
    fn begin(&self, count: usize) {
        self.0.fetch_add(count.max(1), std::sync::atomic::Ordering::SeqCst);
    }
    fn observe(&self, event: &ProcessObservation) {
        use std::sync::atomic::Ordering::SeqCst;
        match event {
            ProcessObservation::Settled(facts) if facts.resources_releasable() => {
                let _ = self.0.try_update(SeqCst, SeqCst, |n| n.checked_sub(1));
            }
            _ => { self.0.fetch_max(1, SeqCst); }
        }
    }
    fn released(&self) -> bool { self.0.load(std::sync::atomic::Ordering::SeqCst) == 0 }
}

#[cfg(windows)]
fn selected_startup(root: &Path, version: &str, allow_acquire: bool, recovery: ProofRecovery) -> bool {
    !allow_acquire && recovery == ProofRecovery::CachedOnly
        && super::runtime_update::Selection::load(root).is_ok_and(|active|
            active.version_for(Downloader::YtDlp) == Some(version))
}

fn prepare_selected_inner(
    root: PathBuf, selection: &super::runtime_update::Selection, allow_acquire: bool, recovery: ProofRecovery,
    requirements: &TrustedRuntimeRequirements, control: &Control,
    observer: Arc<dyn Fn(ProcessObservation) + Send + Sync>, mut progress: impl FnMut(PreparationSnapshot),
    failure: &mut RuntimeUpdateFailure,
    mut fetch_metadata: impl FnMut(Downloader, &str, u64, &mut RuntimeUpdateFailure) -> Result<Vec<u8>, String>,
) -> Result<Arc<RuntimeLease>, String> {
    set_context(failure, selection.downloader, UpdateStage::Verify, UpdateService::Local);
    runtime::check_data_location(&root)?;
    runtime::safe_dir(&root).map_err(|_| "E_UPDATE_STORAGE")?;
    let mut catalog = runtime::manifest().map_err(|_| "E_UPDATE_MANIFEST")?;
    // Matching selections use compiled trust, so a new recommended dependency can be prepared on restart.
    if matches_recommended(selection, &catalog, requirements) {
        let lease = RuntimeManager::new(root).prepare_observed(requirements, control, observer, progress)
            .map_err(|error| { preparation_error(failure, &error); failure.code().to_owned() })?;
        #[cfg(windows)]
        if requirements.contains(YT_FILE) && let Some(version) = selection.version_for(Downloader::YtDlp)
            && !lease.versions.iter().any(|(name, installed)| name == "yt-dlp" && installed == version) {
            return Err("E_UPDATE_CACHE".into());
        }
        return Ok(lease);
    }
    if allow_acquire && recovery == ProofRecovery::CachedOnly && let Some(version) = selection.version_for(selection.downloader) {
        let installability = super::upstream::query_installability_diagnosed(selection.downloader, version)
            .map_err(|error| { *failure = error; failure.code() })?;
        if installability != super::upstream::Installability::Installable {
            set_context(failure, selection.downloader, UpdateStage::CheckVersion, UpdateService::Unknown);
            return Err("E_UPDATE_REQUIRES_AMEOW".into());
        }
    }
    set_context(failure, selection.downloader, UpdateStage::Verify, UpdateService::Local);
    let temp = tempfile::Builder::new().prefix("candidate-").tempdir_in(&root).map_err(|_| "E_UPDATE_STORAGE")?;
    let mut artifacts = Vec::new();
    let mut proofs = Vec::new();
    let mut guards = Vec::new();
    let mut discovery = None;
    #[cfg(windows)]
    let mut legacy = None;
    for downloader in [Downloader::YtDlp] {
        if !requirements.contains(tool_name(downloader)) { continue; }
        let Some(version) = selection.version_for(downloader) else { continue; };
        set_context(failure, downloader, UpdateStage::FetchMetadata, UpdateService::Local);
        let normalized = match downloader {
            Downloader::YtDlp => normalize_stable_version(version),
            Downloader::GalleryDl => None,
        }.ok_or("E_UPDATE_VERSION")?;
        if normalized != version { return Err("E_UPDATE_VERSION".into()); }
        let file_name = tool_name(downloader);
        let component_id = RuntimeComponent::from_name(downloader.label());
        let mut snapshot = PreparationSnapshot::default();
        snapshot.observe(PreparationPhase::Preparing, Some(component_id), PreparationStage::Cache, 0, None, None);
        progress(snapshot.clone());
        let proof_recovery = if downloader == selection.downloader { recovery } else { ProofRecovery::CachedOnly };
        #[cfg(windows)]
        if selected_startup(&root, version, allow_acquire, recovery)
            && let Some(hash) = runtime::onedir::previous_pin(version)
            && fs::symlink_metadata(root.join("release-proofs").join(format!("{version}.proof")))
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            && let Some(lease) = runtime::onedir::legacy_cached(&root, &catalog, version, hash,
                requirements, control, observer.clone()) {
            return Ok(lease);
        }
        let (proof, origin) = signed_release_with_recovery(&root, downloader, version, proof_recovery, |url, limit| {
            if control.is_cancelled() { return Err("E_UPDATE_CANCELLED".into()); }
            fetch_metadata(downloader, url, limit, failure)
        }).map_err(|error| {
            if matches!(error.as_str(), "E_UPDATE_SIGNATURE" | "E_UPDATE_CHECKSUM") {
                set_context(failure, downloader, UpdateStage::Verify, UpdateService::Local);
            }
            error
        })?;
        set_context(failure, downloader, UpdateStage::Verify, UpdateService::Local);
        let expected = proof.checksum_for(downloader, version)?;
        let asset = asset_name(downloader, version);
        let base = release_base(downloader, version);
        #[cfg(target_os = "macos")]
        let cached_name = file_name;
        #[cfg(windows)]
        let cached_name = "yt-dlp.artifact";
        if discovery.is_none() {
            discovery = Some(runtime::discover_candidates(&root, control).map_err(|error| {
                preparation_error(failure, &error); failure.code().to_owned()
            })?);
        }
        let discovered = discovery.as_ref().unwrap();
        #[cfg(windows)]
        let cached = cached_artifact(discovered, cached_name, &expected, control)?;
        #[cfg(target_os = "macos")]
        let cached = if origin == ProofOrigin::Recovery {
            cached_artifact(discovered, cached_name, &expected, control)?
        } else {
            let cached = cached_artifact_hint(discovered, cached_name, downloader.label(), &expected, control)?;
            if cached.is_none() && allow_acquire { cached_artifact(discovered, cached_name, &expected, control)? } else { cached }
        };
        if cached.is_none() && discovered.exhausted() {
            failure.candidates = Some(discovered.counts());
            return Err("E_UPDATE_DISCOVERY_BUDGET".into());
        }
        #[cfg(windows)]
        if selected_startup(&root, version, allow_acquire, recovery) && origin != ProofOrigin::Recovery
            && let Ok(hash) = checksum_named(&proof.sums, YT_FILE) {
            legacy = Some((version, hash, catalog.clone()));
        }
        let (artifact, size) = if let Some((path, size, guard)) = cached {
            guards.push(guard); (path, size)
        } else {
            #[cfg(windows)]
            if legacy.is_some() {
                if origin != ProofOrigin::Cached { proofs.push((downloader, proof, version.to_owned())); }
                break;
            }
            if !allow_acquire || origin == ProofOrigin::Recovery { return Err("E_UPDATE_CACHE".into()); }
            let artifact = temp.path().join(&asset);
            let mut file = File::create(&artifact).map_err(|_| "E_UPDATE_STORAGE")?;
            set_context(failure, downloader, UpdateStage::Download, UpdateService::from_url(&base));
            let response = get(&format!("{base}/{asset}"), control, failure)?;
            #[cfg(windows)]
            if response.content_length().is_some_and(|n| n == 0 || n > MAX_EXECUTABLE) { return Err("E_UPDATE_SIZE".into()); }
            let total = response.content_length().filter(|n| *n > 0 && *n <= MAX_EXECUTABLE);
            let (size, actual) = read_bounded(response, MAX_EXECUTABLE, control, &mut file, |bytes| {
                snapshot.observe(PreparationPhase::Downloading, Some(component_id), PreparationStage::Acquire, bytes, total, None);
                progress(snapshot.clone());
            })?;
            #[cfg(windows)]
            if total.is_some_and(|length| length != size) { return Err("E_UPDATE_SIZE".into()); }
            file.sync_all().map_err(|_| "E_UPDATE_STORAGE")?;
            set_context(failure, downloader, UpdateStage::Verify, UpdateService::Local);
            verify_hash(&actual, &expected)?;
            (artifact, size)
        };
        snapshot.observe(PreparationPhase::Verifying, Some(component_id), PreparationStage::Verify, size, Some(size), None);
        progress(snapshot);
        let component = catalog.components.iter_mut().find(|c| c.name == downloader.label()).ok_or("E_UPDATE_MANIFEST")?;
        #[cfg(target_os = "macos")]
        if component.files.len() != 1 || component.files[0].name != file_name || component.files[0].archive_path.is_some() {
            return Err("E_UPDATE_MANIFEST".into());
        }
        component.version = version.into(); component.bytes = size; component.sha256 = expected.clone();
        component.url = format!("{base}/{asset}");
        component.source = match downloader {
            Downloader::YtDlp => format!("https://github.com/yt-dlp/yt-dlp/tree/{version}"),
            Downloader::GalleryDl => return Err("E_UPDATE_COMPONENT".into()),
        };
        #[cfg(target_os = "macos")]
        if downloader == Downloader::YtDlp {
            component.files[0].sha256 = expected;
            component.files[0].version_contains = version.into();
        }
        artifacts.push((downloader.label().to_owned(), artifact, file_name.to_owned()));
        if origin != ProofOrigin::Cached { proofs.push((downloader, proof, if downloader == Downloader::YtDlp { version.to_owned() } else { format!("gallery-{version}") })); }
    }
    set_context(failure, selection.downloader, UpdateStage::Verify, UpdateService::Local);
    #[cfg(windows)]
    let barrier = Arc::new(ProbeBarrier::default());
    #[cfg(windows)]
    let candidate_observer: Arc<dyn Fn(ProcessObservation) + Send + Sync> = {
        let barrier = barrier.clone();
        let observer = observer.clone();
        Arc::new(move |event| { barrier.observe(&event); observer(event); })
    };
    #[cfg(target_os = "macos")]
    let candidate_observer = observer;
    let prepared = (|| -> Result<Arc<RuntimeLease>, String> {
        #[cfg(windows)]
        {
            let (_, artifact, _) = artifacts.first().ok_or("E_UPDATE_CACHE")?;
            let component = catalog.components.iter_mut().find(|c| c.name == "yt-dlp").ok_or("E_UPDATE_MANIFEST")?;
            let guard = runtime::check_file(artifact, &component.sha256).map_err(|_| "E_UPDATE_HASH")?;
            component.files = runtime::onedir::members(artifact, &component.version, control)
                .map_err(|error| { preparation_error(failure, &error); failure.code().to_owned() })?;
            guards.push(guard);
        }
        #[cfg(windows)]
        let expected_probes = catalog.components.iter().map(|component| (
            RuntimeComponent::from_name(&component.name),
            component.files.iter().filter(|file| requirements.contains(&file.name)).count(),
        )).collect::<Vec<_>>();
        RuntimeManager::candidates(root.clone(), catalog, artifacts, allow_acquire)
            .prepare_observed(requirements, control, candidate_observer, |event| {
                if let Some(component) = event.component {
                    #[cfg(windows)]
                    if event.stage == PreparationStage::Probe && event.failure.is_none() {
                        let count = expected_probes.iter().find(|(id, _)| *id == component).map_or(1, |(_, n)| *n);
                        barrier.begin(count);
                    }
                    failure.component = Some(component);
                    match component { RuntimeComponent::YtDlp => failure.downloader = Downloader::YtDlp, RuntimeComponent::GalleryDl => failure.downloader = Downloader::GalleryDl, _ => {} }
                }
                progress(event);
            }).map_err(|error| { preparation_error(failure, &error); failure.code().to_owned() })
    })();
    #[cfg(windows)]
    let prepared = prepared.or_else(|original| {
        if !control.is_cancelled() && barrier.released()
            && let Some((version, hash, catalog)) = legacy
            && selected_startup(&root, version, allow_acquire, recovery)
            && let Some(lease) = runtime::onedir::legacy_cached(&root, &catalog, version, &hash,
                requirements, control, observer)
            && !control.is_cancelled() && selected_startup(&root, version, allow_acquire, recovery) {
            return Ok(lease);
        }
        Err(original)
    });
    let lease = prepared?;
    for (downloader, proof, name) in proofs {
        set_context(failure, downloader, UpdateStage::Activate, UpdateService::Local);
        if control.is_cancelled() { return Err("E_UPDATE_CANCELLED".into()); }
        lease.validate_identity().map_err(|_| "E_UPDATE_CACHE")?;
        proof.persist(&root, &name)?;
    }
    Ok(lease)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proof_fixture(downloader: Downloader) -> (&'static str, ReleaseProof) {
        match downloader {
            Downloader::YtDlp => ("2026.10.26", authentic_proof()),
            Downloader::GalleryDl => panic!("retired component"),
        }
    }
    fn proof_name(downloader: Downloader, version: &str) -> String {
        if downloader == Downloader::YtDlp { version.to_owned() } else { format!("gallery-{version}") }
    }

    #[test]
    fn explicit_recovery_authenticates_one_official_pair_and_atomic_persist_replaces_bad_bytes() {
        for downloader in [Downloader::YtDlp] {
            let (version, fixture) = proof_fixture(downloader);
            let mut wrong_signature = fixture.encode(); *wrong_signature.last_mut().unwrap() ^= 1;
            for broken in [b"truncated-proof".to_vec(), wrong_signature, vec![0; (MAX_SUMS + MAX_SIGNATURE + 17) as usize]] {
                let root = tempfile::tempdir().unwrap();
                let name = proof_name(downloader, version);
                fs::create_dir(root.path().join("release-proofs")).unwrap();
                let path = root.path().join("release-proofs").join(format!("{name}.proof"));
                fs::write(&path, &broken).unwrap();
                assert!(signed_release_for(root.path(), downloader, version, |_, _| panic!("automatic preparation cannot repair an existing bad proof")).is_err());
                let mut urls = Vec::new();
                let (proof, origin) = signed_release_with_recovery(root.path(), downloader, version, ProofRecovery::CurrentSelection, |url, limit| {
                    urls.push(url.to_owned());
                    assert_eq!(limit, if url.ends_with(".sig") { MAX_SIGNATURE } else { MAX_SUMS });
                    Ok(if url.ends_with(".sig") { fixture.signature.clone() } else { fixture.sums.clone() })
                }).unwrap();
                assert_eq!(origin, ProofOrigin::Recovery);
                assert_eq!(urls.len(), 2);
                assert!(urls.iter().all(|url| url.starts_with(&format!("{}/", release_base(downloader, version)))));
                assert_eq!(proof.checksum_for(downloader, version).unwrap(), fixture.checksum_for(downloader, version).unwrap());
                assert_eq!(fs::read(&path).unwrap(), broken, "metadata validation does not publish proof");
                proof.persist(root.path(), &name).unwrap();
                assert_eq!(fs::read(&path).unwrap(), fixture.encode());
                let (_, origin) = signed_release_with_recovery(root.path(), downloader, version, ProofRecovery::CurrentSelection, |_, _| panic!("healthy proof remains offline")).unwrap();
                assert_eq!(origin, ProofOrigin::Cached);
            }
        }
    }

    #[test]
    fn offline_invalid_new_signature_and_cancellation_preserve_the_old_proof() {
        for downloader in [Downloader::YtDlp] {
            let (version, fixture) = proof_fixture(downloader);
            let root = tempfile::tempdir().unwrap();
            let name = proof_name(downloader, version);
            fs::create_dir(root.path().join("release-proofs")).unwrap();
            let path = root.path().join("release-proofs").join(format!("{name}.proof"));
            fs::write(&path, b"old-damaged-proof").unwrap();
            for code in ["E_UPDATE_CONNECT", "E_UPDATE_CANCELLED"] {
                let mut calls = 0;
                let error = signed_release_with_recovery(root.path(), downloader, version, ProofRecovery::CurrentSelection, |_, _| {
                    calls += 1; Err(code.into())
                }).err().unwrap();
                assert_eq!(error, code); assert_eq!(calls, 1);
                assert_eq!(fs::read(&path).unwrap(), b"old-damaged-proof");
            }
            let mut calls = 0;
            let error = signed_release_with_recovery(root.path(), downloader, version, ProofRecovery::CurrentSelection, |url, _| {
                calls += 1;
                Ok(if url.ends_with(".sig") { vec![0; 128] } else { fixture.sums.clone() })
            }).err().unwrap();
            assert_eq!(error, "E_UPDATE_SIGNATURE"); assert_eq!(calls, 2);
            assert_eq!(fs::read(&path).unwrap(), b"old-damaged-proof");
        }
    }

    #[test]
    fn proof_directories_are_storage_failures_without_a_metadata_request() {
        for downloader in [Downloader::YtDlp] {
            let (version, _) = proof_fixture(downloader);
            let root = tempfile::tempdir().unwrap();
            fs::create_dir_all(root.path().join("release-proofs").join(format!("{}.proof", proof_name(downloader, version)))).unwrap();
            let error = signed_release_with_recovery(root.path(), downloader, version, ProofRecovery::CurrentSelection, |_, _| panic!("unsafe proof storage cannot authorize fetching")).err().unwrap();
            assert_eq!(error, "E_UPDATE_STORAGE");
        }
    }

    #[test]
    #[cfg(windows)]
    fn unreadable_proof_does_not_fetch_and_failed_atomic_replace_preserves_bytes() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("release-proofs")).unwrap();
        let path = root.path().join("release-proofs/2026.10.26.proof");
        fs::write(&path, b"preserve-damaged-proof").unwrap();
        let blocked = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let error = signed_release_with_recovery(root.path(), Downloader::YtDlp, "2026.10.26", ProofRecovery::CurrentSelection, |_, _| panic!("open failure cannot authorize fetching")).err().unwrap();
        assert_eq!(error, "E_UPDATE_STORAGE");
        drop(blocked);
        let guard = runtime::open_identity_file(&path).unwrap();
        assert_eq!(authentic_proof().persist(root.path(), "2026.10.26").err().unwrap(), "E_UPDATE_STORAGE");
        drop(guard);
        assert_eq!(fs::read(path).unwrap(), b"preserve-damaged-proof");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn symlinked_proof_is_a_storage_failure_without_fetching() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside"); fs::write(&outside, b"preserve").unwrap();
        fs::create_dir(root.path().join("release-proofs")).unwrap();
        std::os::unix::fs::symlink(&outside, root.path().join("release-proofs/2026.10.26.proof")).unwrap();
        let error = signed_release_with_recovery(root.path(), Downloader::YtDlp, "2026.10.26", ProofRecovery::CurrentSelection, |_, _| panic!("symlink cannot authorize fetching")).err().unwrap();
        assert_eq!(error, "E_UPDATE_STORAGE");
        assert_eq!(fs::read(outside).unwrap(), b"preserve");
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "requires AMEOW_PROOF_REPAIR_TEST_ASSET pointing to official yt-dlp_win.zip 2026.10.26; isolated root only"]
    fn genuine_proof_repair_uses_full_manager_authentication_probe_and_atomic_persist() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let executable = PathBuf::from(std::env::var_os("AMEOW_PROOF_REPAIR_TEST_ASSET").expect("official test asset"));
        let proof = authentic_proof();
        let expected = proof.checksum_for(Downloader::YtDlp, "2026.10.26").unwrap();
        drop(runtime::check_file(&executable, &expected).unwrap());
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(format!("runtime-{}-recovered-official", "A".repeat(64)));
        fs::create_dir(&directory).unwrap();
        fs::copy(&executable, directory.join("yt-dlp.artifact")).unwrap();
        fs::create_dir(root.path().join("release-proofs")).unwrap();
        let path = root.path().join("release-proofs/2026.10.26.proof");
        fs::write(&path, b"preserve-until-authenticated").unwrap();
        let mut selection = super::super::runtime_update::Selection::default();
        selection.select(Downloader::YtDlp, Some("2026.10.26".into()));
        let selected = serde_json::to_vec(&selection).unwrap();
        let requirements = TrustedRuntimeRequirements::compiled(&[(YT_FILE, &["--version"])], &[]);
        let running = Arc::new(AtomicUsize::new(0)); let settled = Arc::new(AtomicUsize::new(0));
        let received = (running.clone(), settled.clone());
        let observer = Arc::new(move |event| match event {
            ProcessObservation::Running { .. } => { received.0.fetch_add(1, Ordering::SeqCst); },
            ProcessObservation::Settled(facts) => { assert!(facts.resources_releasable()); received.1.fetch_add(1, Ordering::SeqCst); },
            ProcessObservation::Held(_) => panic!("official --version probe must settle"),
            _ => {},
        });
        let mut failure = RuntimeUpdateFailure::default();
        let mut calls = 0;
        let lease = prepare_selected_inner(root.path().into(), &selection, false, ProofRecovery::CurrentSelection, &requirements,
            &Control::default(), observer, |event| assert_ne!(event.phase, PreparationPhase::Downloading), &mut failure,
            |downloader, url, _, _| {
                assert_eq!(downloader, Downloader::YtDlp);
                assert!(url.starts_with("https://github.com/yt-dlp/yt-dlp/releases/download/2026.10.26/SHA2-256SUMS"));
                calls += 1;
                Ok(if url.ends_with(".sig") { proof.signature.clone() } else { proof.sums.clone() })
            }).unwrap();
        assert_eq!(calls, 2);
        assert_eq!(running.load(Ordering::SeqCst), 1); assert_eq!(settled.load(Ordering::SeqCst), 1);
        assert_eq!(fs::read(path).unwrap(), proof.encode());
        assert_eq!(serde_json::to_vec(&selection).unwrap(), selected);
        assert_eq!(lease.versions, vec![("yt-dlp".into(), "2026.10.26".into())]);
        assert!(lease.directory.join("complete.json").is_file());
        assert_ne!(lease.directory, directory);
        let members = runtime::onedir::members(&executable, "2026.10.26", &Control::default()).unwrap();
        drop(runtime::check_file(&lease.file(YT_FILE).unwrap(), &members[0].sha256).unwrap());
        let offline = prepare_selected_diagnosed(root.path().into(), &selection, false, &requirements,
            &Control::default(), Arc::new(|_| panic!("healthy selected restart must not probe")), |_| {}).unwrap();
        assert_eq!(offline.directory, lease.directory);
        println!("{{\"metadata_requests\":2,\"acquired_assets\":0,\"official_version_probes\":1,\"settled\":1,\"proof_persisted\":true,\"selection_retained\":true,\"offline_restart\":true}}");
    }
    #[test]
    fn offline_missing_selected_asset_keeps_cache_error_and_its_own_target() {
        let root = tempfile::tempdir().unwrap();
        authentic_proof().persist(root.path(), "2026.10.26").unwrap();
        let mut selection = super::super::runtime_update::Selection::default();
        selection.select(Downloader::YtDlp, Some("2026.10.26".into()));
        let requirements = TrustedRuntimeRequirements::compiled(&[(YT_FILE, &["--version"])], &[]);
        let error = prepare_selected_diagnosed(root.path().to_owned(), &selection, false, &requirements,
            &Control::default(), Arc::new(|_| {}), |_| {}).err().unwrap();
        assert_eq!(error.category, UpdateErrorCategory::Cache);
        assert_eq!(error.code(), "E_UPDATE_CACHE");
        assert_eq!(error.target_version.as_deref(), Some("2026.10.26"));
        assert_eq!(error.component, Some(RuntimeComponent::YtDlp));
    }
    fn authentic_proof() -> ReleaseProof {
        ReleaseProof {
            sums: include_bytes!("../../assets/test/yt-dlp-2026.10.26-SHA2-256SUMS").to_vec(),
            signature: include_bytes!("../../assets/test/yt-dlp-2026.10.26-SHA2-256SUMS.sig").to_vec(),
        }
    }

    #[test]
    fn offline_proof_is_reauthenticated_without_fetching_and_tampering_fails_closed() {
        let root = tempfile::tempdir().unwrap();
        let proof = authentic_proof();
        proof.persist(root.path(), "2026.10.26").unwrap();
        let (cached, new) = signed_release(root.path(), "2026.10.26", |_, _| panic!("offline cache must not fetch")).unwrap();
        assert!(!new);
        #[cfg(windows)]
        let expected = "FD51B212CF8380C7A52EE08C0D6BE7F3C59B2F2C832EAF7B45ACFAE6EAB57419";
        #[cfg(target_os = "macos")]
        let expected = "E51E69E89489F199530F13D32A4342DA3DDB2CF34842F364603A066DB05AFBF3";
        assert_eq!(cached.checksum().unwrap(), expected);
        let mut tampered = proof.encode();
        tampered[16] ^= 1;
        fs::write(root.path().join("release-proofs/2026.10.26.proof"), tampered).unwrap();
        assert!(signed_release(root.path(), "2026.10.26", |_, _| panic!("tampered proof must not fetch or silently repair")).is_err());
    }

    #[test]
    fn legacy_bootstrap_fetches_only_signed_metadata_and_does_not_publish_before_probes() {
        let root = tempfile::tempdir().unwrap();
        let fixture = authentic_proof();
        let mut urls = Vec::new();
        let (proof, new) = signed_release(root.path(), "2026.10.26", |url, _| {
            urls.push(url.to_owned());
            Ok(if url.ends_with(".sig") { fixture.signature.clone() } else { fixture.sums.clone() })
        }).unwrap();
        assert!(new);
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|url| url.starts_with("https://github.com/yt-dlp/yt-dlp/releases/download/2026.10.26/SHA2-256SUMS")));
        assert!(proof.checksum().is_ok());
        assert!(!root.path().join("release-proofs").exists());
        assert!(ReleaseProof::decode(&proof.encode()[..15]).is_err());
        let mut extra = proof.encode();
        extra.push(0);
        assert!(ReleaseProof::decode(&extra).is_err());
    }

    #[test]
    fn forged_unsigned_local_proof_cannot_supply_a_digest() {
        let proof = ReleaseProof { sums: format!("{}  yt-dlp.exe\n", "0".repeat(64)).into_bytes(), signature: vec![0; 128] };
        assert!(ReleaseProof::decode(&proof.encode()).is_err());
    }
    #[test]
    fn trusted_hosts_and_checksum_are_strict() {
        for u in [
            "https://github.com/a",
            "https://release-assets.githubusercontent.com/a?sig=x",
        ] {
            assert!(allowed(&Url::parse(u).unwrap()));
        }
        for u in [
            "http://github.com/a",
            "https://github.com.evil/a",
            "https://user@github.com/a",
            "https://github.com:444/a",
            "https://example.com/a",
        ] {
            assert!(!allowed(&Url::parse(u).unwrap()));
        }
        let hash = "a".repeat(64);
        assert_eq!(
            checksum(format!("{hash}  {YT_ASSET}\n").as_bytes()).unwrap(),
            hash.to_ascii_uppercase()
        );
        for s in [
            format!("{hash}  other.exe"),
            format!("{hash}  {YT_ASSET}\n{hash}  {YT_ASSET}"),
            format!("xyz  {YT_ASSET}"),
        ] {
            assert!(checksum(s.as_bytes()).is_err());
        }
    }
    #[test]
    fn bounded_asset_reads_hash_actual_bytes_and_rejects_oversize() {
        let control = Control::default();
        let mut out = Vec::new();
        let mut updates = Vec::new();
        let (size, hash) =
            read_bounded(&b"abc"[..], 3, &control, &mut out, |n| updates.push(n)).unwrap();
        assert_eq!(size, 3);
        assert_eq!(updates, vec![3]);
        assert_eq!(hash, runtime::hash(&b"abc"[..]).unwrap());
        assert!(verify_hash(&hash, &hash).is_ok());
        assert_eq!(
            verify_hash(&hash, &"0".repeat(64)),
            Err("E_UPDATE_HASH".into())
        );
        assert!(read_bounded(&b"abcd"[..], 3, &control, Vec::new(), |_| {}).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn cached_artifact_requires_official_hash_and_retains_read_only_guard() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(format!("runtime-{}", "A".repeat(64)));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("yt-dlp.exe"), b"verified").unwrap();
        let expected = runtime::hash(&b"verified"[..]).unwrap();
        let discovery = runtime::discover_candidates(root.path(), &Control::default()).unwrap();
        let (_, size, guard) = cached_artifact(&discovery, YT_FILE, &expected, &Control::default())
            .unwrap()
            .unwrap();
        assert_eq!(size, 8);
        assert!(
            fs::OpenOptions::new()
                .write(true)
                .open(dir.join("yt-dlp.exe"))
                .is_err()
        );
        drop(guard);
        assert!(
            cached_artifact(&discovery, YT_FILE, &"0".repeat(64), &Control::default())
                .unwrap()
                .is_none()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cached_zipapp_is_rechecked_against_the_expected_hash() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(format!("runtime-{}", "A".repeat(64)));
        fs::create_dir(&directory).unwrap();
        let artifact = directory.join(YT_FILE);
        fs::write(&artifact, b"verified").unwrap();
        let expected = runtime::hash(&b"verified"[..]).unwrap();
        let discovery = runtime::discover_candidates(root.path(), &Control::default()).unwrap();
        let (path, size, guard) = cached_artifact(&discovery, YT_FILE, &expected, &Control::default())
            .unwrap().unwrap();
        assert_eq!(path, artifact);
        assert_eq!(size, 8);
        drop(guard);
        fs::write(&artifact, b"tampered").unwrap();
        assert!(cached_artifact(&discovery, YT_FILE, &expected, &Control::default()).unwrap().is_none());
    }
}

#[cfg(all(test, windows))]
mod selected_onedir_tests {
    use super::*;
    use crate::download::{process_supervisor::SettlementFacts, runtime_update::Selection};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn fallback_requires_active_selection_and_confirmed_probe_settlement() {
        let root = tempfile::tempdir().unwrap();
        let version = "2026.11.23";
        assert!(!selected_startup(root.path(), version, false, ProofRecovery::CachedOnly));
        let mut selection = Selection::default();
        selection.select(Downloader::YtDlp, Some(version.into()));
        selection.persist(root.path()).unwrap();
        assert!(selected_startup(root.path(), version, false, ProofRecovery::CachedOnly));
        assert!(!selected_startup(root.path(), version, true, ProofRecovery::CachedOnly));
        assert!(!selected_startup(root.path(), version, false, ProofRecovery::CurrentSelection));
        assert!(!selected_startup(root.path(), "2026.10.26", false, ProofRecovery::CachedOnly));
        let barrier = ProbeBarrier::default();
        assert!(barrier.released());
        barrier.begin(1);
        assert!(!barrier.released(), "opaque startup error without Settled is not a release");
        barrier.observe(&ProcessObservation::Running { pid: 1 });
        barrier.observe(&ProcessObservation::Held("test".into()));
        barrier.observe(&ProcessObservation::Settled(SettlementFacts::default()));
        assert!(!barrier.released());
        let settled = ProcessObservation::Settled(SettlementFacts {
            root_waited: true, job_active_zero: true, stdout_reader_joined: true,
            stderr_reader_joined: true, callback_consumer_joined: true, ..Default::default()
        });
        barrier.observe(&settled);
        assert!(barrier.released());
        barrier.begin(2);
        barrier.observe(&settled);
        assert!(!barrier.released());
        barrier.observe(&settled);
        assert!(barrier.released());
    }

    #[test]
    #[ignore = "requires AMEOW_SELECTED_ONEDIR_ZIP beside SHA2-256SUMS and .sig, AMEOW_SELECTED_LEGACY_EXE and AMEOW_SELECTED_VERSION (non-recommended)"]
    fn signed_selected_zip_publish_failure_reuses_same_version_legacy_only_on_startup() {
        let zip = PathBuf::from(std::env::var_os("AMEOW_SELECTED_ONEDIR_ZIP").expect("official ZIP"));
        let exe = PathBuf::from(std::env::var_os("AMEOW_SELECTED_LEGACY_EXE").expect("official standalone"));
        let version = std::env::var("AMEOW_SELECTED_VERSION").expect("non-recommended stable tag");
        let proof = ReleaseProof {
            sums: fs::read(zip.with_file_name("SHA2-256SUMS")).unwrap(),
            signature: fs::read(zip.with_file_name("SHA2-256SUMS.sig")).unwrap(),
        };
        let zip_hash = proof.checksum().unwrap();
        let exe_hash = checksum_named(&proof.sums, YT_FILE).unwrap();
        let _zip_guard = runtime::check_file(&zip, &zip_hash).unwrap();
        let _exe_guard = runtime::check_file(&exe, &exe_hash).unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut selection = Selection::default();
        selection.select(Downloader::YtDlp, Some(version.clone()));
        selection.persist(root.path()).unwrap();
        proof.persist(root.path(), &version).unwrap();
        let requirements = TrustedRuntimeRequirements::compiled(&[(YT_FILE, &["--ignore-config", "--no-plugin-dirs", "--version"])], &[]);
        let mut catalog = runtime::manifest().unwrap();
        assert!(!matches_recommended(&selection, &catalog, &requirements), "exercise selected trust, not recommended fallback");
        catalog.components.retain(|c| c.name == "yt-dlp");
        let component = &mut catalog.components[0];
        component.version = version.clone();
        component.url = format!("{}/{YT_FILE}", release_base(Downloader::YtDlp, &version));
        component.sha256 = exe_hash.clone();
        component.bytes = fs::metadata(&exe).unwrap().len();
        component.files.truncate(1);
        component.files[0].archive_path = None;
        component.files[0].version_contains = version.clone();
        component.files[0].sha256 = exe_hash.clone();
        let marker = serde_json::to_vec(&catalog).unwrap();
        let previous = root.path().join(format!("runtime-{}", runtime::hash(&marker[..]).unwrap()));
        fs::create_dir(&previous).unwrap();
        fs::copy(&exe, previous.join(YT_FILE)).unwrap();
        fs::write(previous.join("complete.json"), &marker).unwrap();
        let leftover = root.path().join(format!("runtime-{}-recovered-leftover", "A".repeat(64)));
        fs::create_dir(&leftover).unwrap();
        fs::copy(&zip, leftover.join("yt-dlp.artifact")).unwrap();
        let settled = Arc::new(AtomicUsize::new(0));
        let observed = settled.clone();
        let mut blocked = false;
        let mut failure = RuntimeUpdateFailure::default();
        let lease = prepare_selected_inner(root.path().into(), &selection, false, ProofRecovery::CachedOnly,
            &requirements, &Control::default(), Arc::new(move |event| {
                if let ProcessObservation::Settled(facts) = event {
                    assert!(facts.resources_releasable()); observed.fetch_add(1, Ordering::SeqCst);
                }
            }), |event| {
                if event.stage == PreparationStage::Publish {
                    let stage = runtime::discover_candidates(root.path(), &Control::default()).unwrap().paths
                        .into_iter().find(|p| p != &previous && p != &leftover).unwrap();
                    fs::write(stage.join("complete.pending"), b"occupied").unwrap();
                    blocked = true;
                }
            }, &mut failure, |_, _, _, _| panic!("signed proof must stay offline")).unwrap();
        assert!(blocked);
        assert_eq!(settled.load(Ordering::SeqCst), 1);
        assert_eq!(lease.directory, previous);
        assert_eq!(lease.versions, vec![("yt-dlp".to_owned(), version.clone())]);
        assert!(runtime::check_file(&lease.file(YT_FILE).unwrap(), &exe_hash).is_ok());
        assert_eq!(fs::read(previous.join("complete.json")).unwrap(), marker);
        assert_eq!(Selection::load(root.path()).unwrap(), selection);
        assert_eq!(fs::read(root.path().join("release-proofs").join(format!("{version}.proof"))).unwrap(), proof.encode());
        drop(lease);
        let count = runtime::discover_candidates(root.path(), &Control::default()).unwrap().managed_count as usize;
        for i in count..runtime::CANDIDATE_CAPACITY {
            fs::create_dir(root.path().join(format!("runtime-{i:064X}"))).unwrap();
        }
        let prepare = |recovery| {
            let mut failure = RuntimeUpdateFailure::default();
            let result = prepare_selected_inner(root.path().into(), &selection, false, recovery, &requirements,
                &Control::default(), Arc::new(|_| panic!("capacity must fail before probe")), |_| {}, &mut failure,
                |_, _, _, _| panic!("no proof fetch"));
            (result, failure)
        };
        let (ordinary, _) = prepare(ProofRecovery::CachedOnly);
        assert_eq!(ordinary.unwrap().directory, previous);
        let (repair, failure) = prepare(ProofRecovery::CurrentSelection);
        assert!(repair.is_err());
        assert_eq!(failure.category, UpdateErrorCategory::CandidateLimit);
        let proof_path = root.path().join("release-proofs").join(format!("{version}.proof"));
        let mut corrupt = proof.encode();
        *corrupt.last_mut().unwrap() ^= 1;
        fs::write(&proof_path, corrupt).unwrap();
        let (invalid_proof, _) = prepare(ProofRecovery::CachedOnly);
        assert_eq!(invalid_proof.err().as_deref(), Some("E_UPDATE_SIGNATURE"));
        proof.persist(root.path(), &version).unwrap();
        fs::write(previous.join(YT_FILE), b"no longer trusted").unwrap();
        let (untrusted, failure) = prepare(ProofRecovery::CachedOnly);
        assert!(untrusted.is_err());
        assert_eq!(failure.category, UpdateErrorCategory::CandidateLimit);
        assert_eq!(Selection::load(root.path()).unwrap(), selection);
    }
}
