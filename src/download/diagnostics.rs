//! Failure classification consumes local evidence; projection/copy emits ONLY trusted fields.
use super::Phase;
use serde::{Deserialize, Serialize};

const DIMENSIONS: &str = "The video dimensions or orientation differ from the selected video";
const TRACKS: &str = "The media contains unsupported tracks";
const MUX: &str = "The media container could not be written";
const AUXILIARY: &str = "The embedded cover or subtitle tracks changed";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Failure {
    #[serde(default)]
    pub downloader: Option<super::contract::Downloader>,
    pub code: String,
    pub stage: String,
    pub reason: String,
    pub suggestion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<FailureContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_failure: Option<CurrentPageCandidateFailure>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum CurrentPageCandidateFailure {
    #[serde(rename = "E_QUALITY_MISMATCH")]
    QualityMismatch,
    #[serde(rename = "E_QUALITY_UNVERIFIED")]
    QualityUnverified,
    #[serde(rename = "E_MEDIA_PROXY_HOST")]
    ProxyHost,
    #[serde(rename = "E_MEDIA_TIMEOUT")]
    Timeout,
    #[serde(rename = "E_MEDIA_DNS")]
    Dns,
    #[serde(rename = "E_MEDIA_HTTP")]
    Http,
    #[serde(rename = "E_MEDIA_REDIRECT")]
    Redirect,
    #[serde(rename = "E_MEDIA_CONTAINER")]
    Container,
    #[serde(rename = "E_MEDIA_TOO_LARGE")]
    TooLarge,
    #[serde(rename = "E_MEDIA_PROBE")]
    Probe,
    #[serde(rename = "E_MEDIA_LOCAL_OUTPUT")]
    LocalOutput,
    #[serde(rename = "E_MEDIA_TRACKS")]
    UnsupportedTracks,
    #[serde(rename = "E_MEDIA_MUX")]
    Mux,
    #[serde(rename = "E_MEDIA_DIMENSIONS")]
    Dimensions,
    #[serde(rename = "E_FORMAT_UNAVAILABLE")]
    Format,
    #[serde(rename = "E_PAGE_AUDIO_UNSUPPORTED")]
    AudioUnsupported,
    #[serde(rename = "E_PAGE_AUDIO_UNVERIFIED")]
    AudioUnverified,
    #[serde(rename = "E_PAGE_RESPONSE")]
    Response,
    #[serde(rename = "E_UNKNOWN")]
    Unknown,
}
impl CurrentPageCandidateFailure {
    pub(crate) fn from_code(code: &str) -> Self {
        match code {
            "E_QUALITY_MISMATCH" => Self::QualityMismatch,
            "E_QUALITY_UNVERIFIED" => Self::QualityUnverified,
            "E_MEDIA_PROXY_HOST" => Self::ProxyHost,
            "E_MEDIA_TIMEOUT" => Self::Timeout,
            "E_MEDIA_DNS" => Self::Dns,
            "E_MEDIA_HTTP" => Self::Http,
            "E_MEDIA_REDIRECT" => Self::Redirect,
            "E_MEDIA_CONTAINER" => Self::Container,
            "E_MEDIA_TOO_LARGE" => Self::TooLarge,
            "E_MEDIA_PROBE" => Self::Probe,
            "E_MEDIA_LOCAL_OUTPUT" => Self::LocalOutput,
            "E_MEDIA_INVALID: unsupported tracks" | "E_MEDIA_TRACKS" => Self::UnsupportedTracks,
            "E_MEDIA_MUX" => Self::Mux,
            "E_MEDIA_INVALID: output policy differs from selected dimensions" => Self::Dimensions,
            "E_FORMAT_UNAVAILABLE" => Self::Format,
            "E_PAGE_AUDIO_UNSUPPORTED" => Self::AudioUnsupported,
            "E_PAGE_AUDIO_UNVERIFIED" => Self::AudioUnverified,
            "E_PAGE_RESPONSE" => Self::Response,
            _ => Self::Unknown,
        }
    }
    pub(crate) fn diagnostic(self) -> Failure {
        let (code, stage) = match self {
            Self::QualityMismatch => ("E_QUALITY_MISMATCH","verify"),
            Self::QualityUnverified => ("E_QUALITY_UNVERIFIED","verify"),
            Self::ProxyHost => ("E_MEDIA_PROXY_HOST", "transfer"),
            Self::Timeout => ("E_MEDIA_TIMEOUT", "transfer"),
            Self::Dns => ("E_MEDIA_DNS", "transfer"),
            Self::Http => ("E_MEDIA_HTTP", "transfer"),
            Self::Redirect => ("E_MEDIA_REDIRECT", "transfer"),
            Self::Container => ("E_MEDIA_CONTAINER", "transfer"),
            Self::TooLarge => ("E_MEDIA_TOO_LARGE", "transfer"),
            Self::Probe => ("E_MEDIA_PROBE", "verify"),
            Self::LocalOutput => ("E_MEDIA_LOCAL_OUTPUT", "finalize"),
            Self::UnsupportedTracks => return known("E_MEDIA_PROBE", "verify").media_reason(TRACKS),
            Self::Mux => return known("E_MEDIA_LOCAL_OUTPUT", "finalize").media_reason(MUX),
            Self::Dimensions => return known("E_MEDIA_LOCAL_OUTPUT", "finalize").media_reason(DIMENSIONS),
            Self::Format => ("E_FORMAT_UNAVAILABLE", "resolve"),
            Self::AudioUnsupported => ("E_PAGE_AUDIO_UNSUPPORTED", "transfer"),
            Self::AudioUnverified => ("E_PAGE_AUDIO_UNVERIFIED", "verify"),
            Self::Response => ("E_PAGE_RESPONSE", "resolve"),
            Self::Unknown => ("E_UNKNOWN", "unknown"),
        };
        known(code, stage)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum EngineReport {
    Unknown,
    UnsupportedUrl,
    Http(u16),
    Timeout,
    Dns,
    Tls,
    ProxyConnection,
    ConnectionReset,
    DiskFull,
    PermissionDenied,
    FormatUnavailable,
}
impl EngineReport {
    fn description(&self) -> String {
        match self {
            Self::Http(status) if (100..=599).contains(status) => format!("HTTP {status} (reported by downloader; response not independently verified)"),
            Self::Timeout => "connection/read timed out (reported by downloader)".into(),
            Self::Dns => "DNS resolution failed (reported by downloader)".into(),
            Self::Tls => "TLS/certificate failure (reported by downloader)".into(),
            Self::ProxyConnection => "proxy connection failed (reported by downloader; target HTTP status unknown)".into(),
            Self::ConnectionReset => "connection reset (reported by downloader)".into(),
            Self::DiskFull => "disk full (reported by downloader)".into(),
            Self::PermissionDenied => "file permission denied (reported by downloader)".into(),
            Self::FormatUnavailable => "requested format unavailable (reported by downloader)".into(),
            Self::UnsupportedUrl => "unsupported URL (reported by downloader)".into(),
            _ => "unknown; no classified engine error was retained".into(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum EngineOutput { CompleteLines, NoCompleteLines, Truncated }
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum EngineStage { Resolve, Transfer }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EngineFailure {
    #[serde(default)]
    pub stage: Option<EngineStage>,
    pub exit_code: u32,
    pub observed_at_ms: u64,
    pub report: EngineReport,
    pub output: EngineOutput,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FailureContext {
    pub job_id: u64,
    pub attempt: u64,
    pub occurred_at_ms: u64,
    pub runtime_digest: Option<String>,
    pub runtime_versions: Vec<(String, String)>,
    pub executable_sha256: Option<String>,
}
impl FailureContext {
    pub(crate) fn capture(job_id: u64, attempt: u64, runtime: Option<&super::runtime::RuntimeLease>, engine: Option<&EngineFailure>) -> Self {
        static EXE_HASH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        Self {
            job_id, attempt,
            occurred_at_ms: engine.map_or_else(super::progress::now_ms, |e| e.observed_at_ms),
            runtime_digest: runtime.map(|r| r.digest.clone()),
            runtime_versions: runtime.map_or_else(Vec::new, |r| r.versions.clone()),
            executable_sha256: EXE_HASH.get_or_init(|| {
                std::env::current_exe().ok().and_then(|p| std::fs::File::open(p).ok())
                    .and_then(|f| super::runtime::hash(f).ok())
            }).clone(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum FailureCode {
    Runtime,
    Identity,
    Duplicate,
    Storage,
    Route,
    Cancelled,
    Media,
    Unknown,
    UnsupportedObject,
    UnsafeUrl,
    UnsupportedUrl,
    FallbackFailed,
    FormatUnavailable,
}
impl Failure {
    fn media_reason(mut self, reason: &str) -> Self {
        if matches!(reason, DIMENSIONS | TRACKS | MUX | AUXILIARY) {
            self.reason = reason.into();
        }
        self
    }

    pub(crate) fn media_evidence(self, error: &str) -> Self {
        match error {
            "E_MEDIA_INVALID: selected and actual video height differ"
            | "E_MEDIA_INVALID: output policy differs from selected dimensions"
            | "E_MEDIA_INVALID: output dimensions or orientation differ" => self.media_reason(DIMENSIONS),
            "E_MEDIA_INVALID: unsupported tracks" | "E_MEDIA_TRACKS" => self.media_reason(TRACKS),
            "E_MEDIA_INVALID: auxiliary tracks differ" => self.media_reason(AUXILIARY),
            "E_MEDIA_MUX" => self.media_reason(MUX),
            _ => self,
        }
    }

    pub(crate) fn safe(&self) -> Self {
        let mut safe = known(&self.code, &self.stage).media_reason(&self.reason);
        safe.downloader = self.downloader;
        safe.engine = self.engine.clone();
        safe.context = self.context.clone();
        safe.candidate_failure = self.candidate_failure;
        safe
    }
    pub fn new(code: FailureCode, stage: &str) -> Self {
        known(
            match code {
                FailureCode::Runtime => "E_RUNTIME",
                FailureCode::Identity => "E_IDENTITY",
                FailureCode::Duplicate => "E_DUPLICATE",
                FailureCode::Storage => "E_STORAGE",
                FailureCode::Route => "E_ROUTE_UNSUPPORTED",
                FailureCode::Cancelled => "E_CANCELLED",
                FailureCode::Media => "E_MEDIA",
                FailureCode::Unknown => "E_UNKNOWN",
                FailureCode::UnsupportedObject => "E_OBJECT_UNSUPPORTED",
                FailureCode::UnsafeUrl => "E_URL_UNSAFE",
                FailureCode::UnsupportedUrl => "E_UNSUPPORTED_URL",
                FailureCode::FallbackFailed => "E_FALLBACK_FAILED",
                FailureCode::FormatUnavailable => "E_FORMAT_UNAVAILABLE",
            },
            stage,
        )
    }
    pub fn local(phase: &Phase) -> Self {
        let (code, stage) = match phase {
            Phase::Preparing => (FailureCode::Runtime, "runtime"),
            Phase::Publishing => (FailureCode::Storage, "publish"),
            Phase::Validating => (FailureCode::Media, "verify"),
            _ => (FailureCode::Unknown, "unknown"),
        };
        Self::new(code, stage)
    }
    pub fn from_error(phase: &Phase, error: &str) -> Self {
        if matches!(error,"E_QUALITY_UNAVAILABLE"|"E_QUALITY_MISMATCH"|"E_QUALITY_UNVERIFIED"){return known(error,"verify");}
        if error.starts_with("E_MEDIA_UNVERIFIED:") { known("E_MEDIA_UNVERIFIED", "verify") }
        else if error.starts_with("E_MEDIA_INVALID:") { known("E_MEDIA", "verify").media_evidence(error) }
        else if error.starts_with("E_OBJECT_UNSUPPORTED:") { known("E_OBJECT_UNSUPPORTED", "verify") }
        else if error.starts_with("E_CLIP_UNSUPPORTED:") { known("E_CLIP_UNSUPPORTED", "verify") }
        else { Self::local(phase) }
    }
}
pub(crate) fn known(code: &str, stage: &str) -> Failure {
    let (reason, suggestion) = match code {
        "E_DOUYIN_DETAIL" => ("The downloader could not read the Douyin video details", "Open the video in your browser and click the Ameow cat beside the player once it plays"),
        "E_SITE_COOKIES_REQUIRED" => ("The site requests fresh cookies", "Visit the site and refresh the site session in the extension before retrying manually"),
        "E_LOGIN_REQUIRED" => ("The work needs a valid site session", "Sign in and sync the site in the extension, then retry with the work detail link"),
        "E_DOCUMENT_NETWORK" => ("The work document could not be fetched on the configured route","Check the network; no direct fallback or automatic retry was made"),
        "E_DOCUMENT_HTTP" => ("The document endpoint did not return a complete successful document","Check the original work; no automatic retry was made"),
        "E_DOCUMENT_INVALID" => ("The document was not a supported bounded text snapshot","Use the original upstream path or an explicitly authorized current-page click"),
        "E_DOCUMENT_LIMIT" => ("The document exceeded the discovery protocol bound","Use an explicitly authorized current-page click"),
        "E_ANONYMOUS_DOCUMENT" => ("Offline discovery could not establish one video from the work page","Use the original upstream path or an explicitly authorized current-page click"),
        "E_MEDIA_PROXY_UNSUPPORTED" => ("The configured system route could not be used without unsupported proxy authentication or options", "Check the existing system route; no direct fallback was made"),
        "E_MEDIA_PROXY_HOST" => ("The media destination is outside the supported platform CDN domains for this system proxy route", "Use a supported platform media destination; no arbitrary proxy target was requested"),
        "E_MEDIA_TIMEOUT" => ("The media network operation made no progress within the idle interval", "Check the network or retry manually; the media has no total-duration limit"),
        "E_PAGE_DISCOVERY" => ("The current-page component did not complete offline discovery", "Check the trusted component protocol and capture shape"),
        "E_PAGE_RESPONSE" => ("The current-page component response failed the bounded protocol checks", "Check the trusted component protocol compatibility"),
        "E_PAGE_SELECTION" => ("The captured work did not select exactly one supported primary video", "Open one ordinary video work and click download again"),
        "E_MEDIA_DNS" => ("The owned media DNS lookup failed", "Check the network and retry with a fresh current-page click"),
        "E_MEDIA_HTTP" => ("The pinned media request did not complete with a valid response", "Retry the current work for fresh media addresses"),
        "E_MEDIA_REDIRECT" => ("The media redirect response exceeded the supported bounded flow", "Retry the current work or inspect safe network diagnostics"),
        "E_MEDIA_CONTAINER" => ("The candidate was not a supported self-contained progressive MP4", "Choose another progressive candidate; manifests are not followed"),
        "E_MEDIA_TOO_LARGE" => ("The candidate media size exceeds the supported bound", "Choose a lower quality or smaller work"),
        "E_MEDIA_PROBE" => ("The owned local candidate did not pass the bounded media probe", "Inspect the safe task diagnostics; the candidate was not published"),
        "E_MEDIA_LOCAL_OUTPUT" => ("The owned local output processing did not complete", "Check the verified local runtime and safe task diagnostics"),
        "E_NETWORK_PINNING_UNAVAILABLE" => ("The current route cannot preserve verified media address pinning", "Check the existing system route; it was not bypassed"),
        "E_PAGE_AUDIO_UNSUPPORTED" => ("The selected work needs audio that this progressive stream cannot preserve", "Use an associated muxed candidate; separate-track joining is not supported here"),
        "E_PAGE_AUDIO_UNVERIFIED" => ("The saved candidate is missing audio required by the source", "Select a candidate that preserves the work audio"),
        "E_PAGE_CANDIDATE_LIMIT" => ("The current-page candidate resource budget was reached", "Click again for fresh candidates or choose a lower quality"),
        "E_PAGE_CANDIDATES_EXHAUSTED" => ("No eligible candidate produced verified media", "Click the current work again for fresh media candidates"),
        "E_PAGE_CONTEXT_EXPIRED" | "E_PAGE_CONTEXT_REQUIRED" => ("Current-page input is no longer available", "Open the intended work and click download again"),
        "E_EXTRACTOR_UNCONFIGURED" => ("Ameow Extractor is disabled or unavailable", "Enable Ameow Extractor in Components and retry the download"),
        "E_EXTRACTOR_NETWORK" => ("Could not download Ameow Extractor", "Check the network or proxy and retry in Components"),
        "E_EXTRACTOR_STORAGE" => ("Could not save Ameow Extractor", "Check free space and write access, then retry in Components"),
        "E_EXTRACTOR_PROBE" => ("Ameow Extractor failed its startup check", "Update Ameow Extractor in Components and retry"),
        "E_EXTRACTOR_INCOMPATIBLE" => ("Ameow Extractor is incompatible", "Update Ameow and retry in Components"),
        "E_EXTRACTOR_BUSY" | "E_EXTRACTOR_MISSING" => ("Ameow Extractor is not ready", "Check Components and retry the download"),
        "E_EXTRACTOR_IDENTITY" | "E_EXTRACTOR_SIGNATURE" | "E_EXTRACTOR_DOWNGRADE" => ("Ameow Extractor failed verification", "Restore the offline package or update Ameow Extractor in Components and retry"),
        "E_CLIP_UNSUPPORTED" => (
            "The source could not deliver a bounded fast clip",
            "Check the selected range and source format; no whole-video fallback was performed",
        ),
        "E_OBJECT_UNSUPPORTED" => (
            "This link did not resolve to one verifiable media object",
            "Use a public single-work link; collections are not supported here yet",
        ),
        "E_URL_UNSAFE" => (
            "This destination is not an allowed public HTTP(S) target",
            "Use a public link without credentials or local-network addresses",
        ),
        "E_UNSUPPORTED_URL" => (
            "The selected downloader could not extract this link",
            "Check the public work link and the safe attempt diagnostics",
        ),
        "E_FALLBACK_FAILED" => (
            "Neither downloader completed a verified delivery",
            "Check the public work link and review both safe attempt diagnostics",
        ),
        "E_MEDIA" => (
            "The delivered media failed verification",
            "Copy the safe diagnostics before retrying",
        ),
        "E_MEDIA_UNVERIFIED" => (
            "The delivered media could not be verified from available evidence",
            "Copy the safe diagnostics; the file has not been confirmed damaged",
        ),
        "E_RATE_LIMIT" => (
            "The site temporarily limited requests",
            "Check the original page; retry manually later",
        ),
        "E_NETWORK_TEMPORARY" => (
            "The network temporarily failed",
            "Check the connection; retry manually if needed",
        ),
        "E_ACCESS_DENIED" => (
            "The downloader reported restricted access",
            "Check access to the original page before retrying manually",
        ),
        "E_UNAVAILABLE" => (
            "This public video is unavailable",
            "Check the original video page",
        ),
        "E_IDENTITY" => (
            "A single accepted video identity could not be verified",
            "Use a clear single-video link and explicit part",
        ),
        "E_DUPLICATE" => (
            "The same video already has an unfinished job",
            "Open the existing queue item",
        ),
        "E_STORAGE" => (
            "The destination could not safely store the file",
            "Check free space and directory permissions",
        ),
        "E_ROUTE_UNSUPPORTED" => (
            "The current network route cannot be represented safely",
            "Check the existing system proxy configuration",
        ),
        "E_RUNTIME" => (
            "The fixed download runtime could not be prepared",
            "Check the connection and managed runtime",
        ),
        "E_CANCELLED" => (
            "Download cancelled",
            "Paste again to create a new job",
        ),
        "E_METADATA_TOO_LARGE" => (
            "Complete metadata exceeds the bounded resolver capacity",
            "Try a smaller public single video or copy the safe diagnostics",
        ),
        "E_METADATA_INVALID_JSON" => (
            "The resolver returned complete but invalid metadata JSON",
            "Check the public video page and copy the safe diagnostics",
        ),
        "E_QUALITY_UNAVAILABLE" => ("The requested short-edge quality is unavailable","Choose another available quality; retry keeps this exact quality"),
        "E_QUALITY_MISMATCH" => ("The saved dimensions differ from the requested quality","The file was not published; retry keeps this exact quality"),
        "E_QUALITY_UNVERIFIED" => ("The requested quality could not be verified","The file was not published; retry with a new explicit selection"),
        "E_AUDIO_MISSING" => ("This video has no available audio track", "Choose another video with audio"),
        "E_FORMAT_UNAVAILABLE" => (
            "No video format matches the selected quality",
            "Choose a different quality and submit the link again; retrying this task keeps its original quality",
        ),
        "E_ENGINE_FAILED" => (
            "The download engine exited unsuccessfully; the cause is unconfirmed",
            "Check the public video page and copy the safe diagnostics",
        ),
        "E_ENGINE_OUTPUT_LIMIT" => (
            "The download engine output exceeded its bounded capture",
            "Copy the safe diagnostics before retrying",
        ),
        "E_HTTP_FORBIDDEN" => (
            "The downloader reported HTTP 403; the cause is unconfirmed",
            "Check the public video page; no automatic retry is scheduled",
        ),
        _ => (
            "The download failed without a verified recoverable cause",
            "Check the original page and copy the safe diagnostics",
        ),
    };
    let code = if matches!(
        code,
        "E_MEDIA" | "E_DOCUMENT_NETWORK" | "E_DOCUMENT_HTTP" | "E_DOCUMENT_INVALID" | "E_DOCUMENT_LIMIT" | "E_ANONYMOUS_DOCUMENT"
            | "E_QUALITY_UNAVAILABLE" | "E_QUALITY_MISMATCH" | "E_QUALITY_UNVERIFIED"
            | "E_MEDIA_PROXY_UNSUPPORTED" | "E_MEDIA_PROXY_HOST" | "E_MEDIA_TIMEOUT"
            | "E_PAGE_DISCOVERY" | "E_PAGE_RESPONSE" | "E_PAGE_SELECTION"
            | "E_MEDIA_DNS" | "E_MEDIA_HTTP" | "E_MEDIA_REDIRECT"
            | "E_MEDIA_CONTAINER" | "E_MEDIA_TOO_LARGE" | "E_MEDIA_PROBE"
            | "E_MEDIA_LOCAL_OUTPUT" | "E_NETWORK_PINNING_UNAVAILABLE"
            | "E_PAGE_CONTEXT_EXPIRED" | "E_PAGE_CONTEXT_REQUIRED"
            | "E_EXTRACTOR_UNCONFIGURED" | "E_EXTRACTOR_IDENTITY" | "E_EXTRACTOR_NETWORK"
            | "E_EXTRACTOR_STORAGE" | "E_EXTRACTOR_PROBE" | "E_EXTRACTOR_INCOMPATIBLE"
            | "E_EXTRACTOR_BUSY" | "E_EXTRACTOR_MISSING" | "E_EXTRACTOR_SIGNATURE" | "E_EXTRACTOR_DOWNGRADE"
            | "E_PAGE_AUDIO_UNSUPPORTED" | "E_PAGE_AUDIO_UNVERIFIED"
            | "E_PAGE_CANDIDATE_LIMIT" | "E_PAGE_CANDIDATES_EXHAUSTED"
            | "E_CLIP_UNSUPPORTED"
            | "E_MEDIA_UNVERIFIED"
            | "E_OBJECT_UNSUPPORTED"
            | "E_URL_UNSAFE"
            | "E_UNSUPPORTED_URL"
            | "E_FALLBACK_FAILED"
            | "E_RATE_LIMIT"
            | "E_NETWORK_TEMPORARY"
            | "E_LOGIN_REQUIRED" | "E_SITE_COOKIES_REQUIRED" | "E_DOUYIN_DETAIL"
            | "E_ACCESS_DENIED"
            | "E_UNAVAILABLE"
            | "E_IDENTITY"
            | "E_DUPLICATE"
            | "E_STORAGE"
            | "E_ROUTE_UNSUPPORTED"
            | "E_RUNTIME"
            | "E_CANCELLED"
            | "E_METADATA_TOO_LARGE"
            | "E_METADATA_INVALID_JSON"
            | "E_ENGINE_FAILED"
            | "E_AUDIO_MISSING"
            | "E_FORMAT_UNAVAILABLE"
            | "E_ENGINE_OUTPUT_LIMIT"
            | "E_HTTP_FORBIDDEN"
    ) {
        code
    } else {
        "E_UNKNOWN"
    };
    let stage = if matches!(
        stage,
        "runtime" | "resolve" | "transfer" | "verify" | "finalize" | "publish" | "cleanup" | "admission"
            | "primary-resolve" | "fallback-resolve" | "fallback-transfer"
            | "fallback-admission" | "fallback-verify" | "fallback-publish" | "fallback-unknown"
    ) {
        stage
    } else {
        "unknown"
    };
    Failure {
        downloader: None,
        engine: None,
        context: None,
        candidate_failure: None,
        code: code.into(),
        stage: stage.into(),
        reason: reason.into(),
        suggestion: suggestion.into(),
    }
}
pub fn cancelled() -> Failure {
    known("E_CANCELLED", "cleanup")
}
pub fn identity_failure() -> Failure {
    known("E_IDENTITY", "admission")
}
#[cfg(test)]
mod resolve_regressions {
    use super::*;
    #[test]
    fn native_failure_bad_media_and_missing_evidence_remain_distinct() {
        assert_eq!(Failure::from_error(&Phase::Validating, "E_MEDIA_UNVERIFIED: missing timing").code, "E_MEDIA_UNVERIFIED");
        assert_eq!(Failure::from_error(&Phase::Validating, "E_MEDIA_INVALID: decoding failed").code, "E_MEDIA");
        let native = crate::download::adapters::yt_dlp::diagnostics::classify(&Phase::Resolving, "resolve engine exit 1: ERROR: opaque native failure");
        assert_eq!(native.code, "E_ENGINE_FAILED");
        let copy = copy_text(1, "unknown", &[Failure::from_error(&Phase::Validating, "E_MEDIA_UNVERIFIED: https://private.example/token=SECRET")]);
        assert!(copy.contains("E_MEDIA_UNVERIFIED [verify]")); assert!(!copy.contains("SECRET"));
    }
    #[test]
    fn truncated_and_invalid_metadata_have_distinct_safe_diagnostics() {
        let overflow = crate::download::adapters::yt_dlp::diagnostics::classify(
            &Phase::Resolving,
            "E_METADATA_TOO_LARGE: complete metadata capture exceeded bound",
        );
        assert_eq!(overflow.code, "E_METADATA_TOO_LARGE");
        let invalid = crate::download::adapters::yt_dlp::diagnostics::classify(
            &Phase::Resolving,
            "E_METADATA_INVALID_JSON: complete output is invalid JSON",
        );
        assert_eq!(invalid.code, "E_METADATA_INVALID_JSON");
        let copy = copy_text(1, "youtube", &[overflow, invalid]);
        assert!(copy.contains("E_METADATA_TOO_LARGE [resolve]"));
        assert!(copy.contains("E_METADATA_INVALID_JSON [resolve]"));
    }
}
pub fn safe_title(title: &str) -> String {
    title
        .split_whitespace()
        .map(|word| {
            if word.contains("://")
                || word.contains('\\')
                || word.starts_with('/')
                || word.contains('@')
                || word.to_ascii_lowercase().contains("token=")
            {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect()
}
pub fn copy_text(job: u64, site: &str, failures: &[Failure]) -> String {
    copy_with_versions(job, site, failures, &[])
}
pub fn copy_with_versions(
    job: u64,
    site: &str,
    failures: &[Failure],
    versions: &[(String, String)],
) -> String {
    // Reassemble from a closed vocabulary, never quote evidence, metadata, URL, title or paths.
    let site = if matches!(site, "youtube" | "bilibili" | "douyin" | "xiaohongshu" | "weibo") {
        site
    } else {
        "unknown"
    };
    let mut text = format!(
        "Ameow {}\nPlatform: {}\nBuild: {}\nSource commit: {}\nSource SHA256: {}\nJob: {job}\nSite: {site}\n",
        env!("CARGO_PKG_VERSION"), crate::app_update::TARGET,
        if cfg!(debug_assertions) { "debug" } else { "release" },
        fingerprint(option_env!("AMEOW_DEV_BUILD_COMMIT"), 40),
        fingerprint(option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256"), 64),
    );
    for (component, version) in versions.iter().take(8) {
        let sanitize = |value: &str| value.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).take(48).collect::<String>();
        text.push_str(&format!("Declared runtime: {} {}\n", sanitize(component), sanitize(version)));
    }
    for (index, failure) in failures.iter().take(6).enumerate() {
        let safe = failure.safe();
        if let Some(engine) = failure.downloader { text.push_str(&format!("Downloader: {}\n", engine.label())); }
        else if safe.stage == "primary-resolve" { text.push_str("Downloader: yt-dlp\n"); }
        else if safe.stage.starts_with("fallback-") { text.push_str("Downloader: gallery-dl\n"); }
        text.push_str(&format!(
            "Failure {}: {} [{}]\n{}\nSuggestion: {}\n",
            index + 1,
            safe.code,
            safe.stage,
            safe.reason,
            safe.suggestion
        ));
        if let Some(candidate) = safe.candidate_failure {
            let detail = candidate.diagnostic();
            text.push_str(&format!("Last candidate: {} [{}]\n{}\n", detail.code, detail.stage, detail.reason));
        }
        if let Some(context) = failure.context.as_ref().filter(|c| c.job_id == job) {
            text.push_str(&format!("Attempt: {}\nFailure time: {}\nEXE SHA256: {}\nRuntime digest: {}\n",
                context.attempt, crate::browser_sessions::utc_timestamp(context.occurred_at_ms / 1000),
                fingerprint(context.executable_sha256.as_deref(), 64), fingerprint(context.runtime_digest.as_deref(), 64)));
            for (name, version) in context.runtime_versions.iter().take(8) {
                if matches!(name.as_str(), "yt-dlp" | "gallery-dl" | "ffmpeg" | "ffprobe" | "deno" | "python")
                    && !version.is_empty() && version.len() <= 96
                    && version.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_')) {
                    text.push_str(&format!("Actual runtime: {name} {version}\n"));
                }
            }
        } else {
            text.push_str("Attempt/time/build/runtime identity: unknown; not retained for this failure\n");
        }
        if let Some(engine) = &failure.engine {
            text.push_str(&format!("Engine phase: {}\nEngine exit code: {}\nEngine report: {}\nEngine evidence: {}\n",
                match engine.stage { Some(EngineStage::Resolve) => "resolve", Some(EngineStage::Transfer) => "transfer", None => "unknown" },
                engine.exit_code, engine.report.description(), match engine.output {
                    EngineOutput::CompleteLines => "bounded stderr lines examined; raw text excluded",
                    EngineOutput::NoCompleteLines => "no complete stderr lines available",
                    EngineOutput::Truncated => "stderr capture truncated; cause not classified",
                }));
        } else {
            text.push_str("Engine exit/report: unknown; not retained or not an engine failure\n");
        }
    }
    // Closed ASCII vocabulary plus bounded numeric fields is the final redaction/size gate.
    text.chars()
        .filter(|c| c.is_ascii() && (!c.is_control() || *c == '\n'))
        .take(4096)
        .collect()
}
fn fingerprint(value: Option<&str>, length: usize) -> &str {
    value.filter(|s| s.len() == length && s.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or("unknown")
}
