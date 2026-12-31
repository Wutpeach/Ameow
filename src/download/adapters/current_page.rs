use crate::download::{
    adapter::ExecutionContext,
    contract::{AdapterEvent, AdapterResult, IdentityAttestation},
    current_page::{AudioContract, CurrentPageContext, SourceAudio},
    diagnostics::{self, CurrentPageCandidateFailure, Failure, FailureCode},
    process_supervisor::{self, ProcessSpec},
    request::{Identity, Site},
    work_identity::WorkSite,
};
use serde_json::Value;
use std::time::Duration;
#[derive(Clone)]
pub(crate) struct Discovery {
    item_id: String,
    streams: Vec<Value>,
    associated_audio: Vec<Value>,
    source_audio: SourceAudio,
    duration: Option<f64>,
}
pub(crate) struct PreparedDiscovery {
    pub(crate) until: std::time::Instant,
    pub(crate) discovery: Discovery,
}
impl PreparedDiscovery {
    pub(crate) fn new(discovery: Discovery)->Self {
        Self {until: std::time::Instant::now()+discovery.lifetime().min(Duration::from_secs(120)),discovery}
    }
}
pub(crate) fn discover(
    page: &CurrentPageContext,
    workspace: &std::path::Path,
    env: Vec<(String, String)>,
    control: &process_supervisor::Control,
    observer: std::sync::Arc<dyn Fn(process_supervisor::ProcessObservation) + Send + Sync>,
) -> Result<Discovery, String> {
    let component = page.component()?;
    let (executable, _guard) = component.file()?;
    let spec = ProcessSpec {
        executable, args: vec!["--offline".into(), "--request".into(), "-".into()],
        cwd: workspace.into(), env, stdout_limit: 1024 * 1024 + 1, stderr_limit: 16384,
        timeout: Some(Duration::from_secs(10)),
    };
    let outcome = process_supervisor::run_sensitive(spec, page.request()?, control, observer);
    if control.is_cancelled() { return Err("E_CANCELLED".into()); }
    let outcome = outcome.map_err(|_| "E_PAGE_DISCOVERY")?;
    if outcome.exit_code!=0 || !outcome.facts.resources_releasable() || outcome.facts.stdout_truncated || outcome.facts.stderr_truncated || !outcome.stderr.is_empty(){return Err("E_PAGE_DISCOVERY".into());}
    parse(&outcome.stdout,page)
}
fn parse(bytes: &[u8], page: &CurrentPageContext) -> Result<Discovery, String> {
    parse_bound(bytes,&page.work,page.source_audio,Some(page),None)
}
pub(crate) fn parse_anonymous(bytes:&[u8],work:&crate::download::work_identity::WorkKey,json:Option<&Value>)->Result<Discovery,String>{
    let audio=json.map(SourceAudio::from_capture).unwrap_or(SourceAudio::Unknown);
    let split=json.map(crate::download::current_page::split_streams).unwrap_or_default();
    parse_bound(bytes,work,audio,None,Some(&split))
}
fn parse_bound(bytes:&[u8],work:&crate::download::work_identity::WorkKey,source_audio:SourceAudio,page:Option<&CurrentPageContext>,split:Option<&std::collections::HashSet<[u8;32]>>)->Result<Discovery,String>{
    if bytes.len() > 1024 * 1024 + 1 {
        return Err("E_PAGE_RESPONSE".into());
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|_| "E_PAGE_RESPONSE")?;
    if value["version"] != 1 || value["ok"] != true || !value["error"].is_null() {
        return Err("E_PAGE_DISCOVERY".into());
    }
    let result = &value["result"];
    let site = match work.site {
        WorkSite::Douyin => "douyin",
        WorkSite::Xiaohongshu => "xiaohongshu",
        WorkSite::Weibo => "weibo",
    };
    if result["work"]["site"] != site
        || result["target"]["site"] != site
        || !result["target"]["id"]
            .as_str()
            .is_some_and(|id| work.matches_id(id))
        || !result["work"]["id"]
            .as_str()
            .is_some_and(|id| work.matches_id(id))
    {
        return Err("E_IDENTITY".into());
    }
    if result["status"] != "media_found"
        || result["selection"]["required"] != false
        || result["source_context"]["request_count"] != 0
        || result["source_context"]["cookie_used"] != false
    {
        return Err("E_PAGE_SELECTION".into());
    }
    let items = result["work"]["items"]
        .as_array()
        .filter(|items| !items.is_empty() && items.len() <= 256)
        .ok_or("E_PAGE_RESPONSE")?;
    let primary: Vec<_> = items
        .iter()
        .filter(|item| item["kind"] != "audio")
        .collect();
    if primary.len() != 1
        || primary[0]["kind"] != "video"
        || primary[0]["id"] != result["selection"]["selected_item_id"]
    {
        return Err("E_PAGE_SELECTION".into());
    }
    let count = items
        .iter()
        .try_fold(0usize, |count, item| {
            item["streams"]
                .as_array()
                .map(|streams| count + streams.len())
        })
        .ok_or("E_PAGE_RESPONSE")?;
    if count > 1024 {
        return Err("E_PAGE_RESPONSE".into());
    }
    let mut streams = primary[0]["streams"]
        .as_array()
        .ok_or("E_PAGE_RESPONSE")?
        .clone();
    streams.retain(|stream|stream["url"].as_str().is_some_and(|url|{
        use sha2::Digest;
        page.is_none_or(|page|page.permits_stream(url)) && split.is_none_or(|split|!split.contains(&<[u8;32]>::from(sha2::Sha256::digest(url.as_bytes()))))
    }));
    for stream in &mut streams {
        if let Some(size)=stream["url"].as_str().and_then(|url|page.and_then(|page|page.size_hint(url))) {
            stream["filesize"]=if size.estimated {Value::Null}else{Value::from(size.bytes)};
            if size.estimated {stream["filesize_approx"]=Value::from(size.bytes);}
        }
    }
    for stream in items
        .iter()
        .flat_map(|item| item["streams"].as_array().into_iter().flatten())
    {
        if !stream["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= 256)
            || !stream["url"].as_str().is_some_and(|url| url.len() <= 16384)
        {
            return Err("E_PAGE_RESPONSE".into());
        }
    }
    let item_id = primary[0]["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256)
        .ok_or("E_PAGE_RESPONSE")?
        .to_owned();
    let associated_audio: Vec<_> = items
        .iter()
        .filter(|item| item["kind"] == "audio")
        .cloned()
        .collect();
    let source_audio = if source_audio == SourceAudio::Required
        || !associated_audio.is_empty()
        || streams
            .iter()
            .any(|stream| SourceAudio::codec(&stream["audio_codec"]) == SourceAudio::Required)
    {
        SourceAudio::Required
    } else {
        source_audio
    };
    Ok(Discovery {
        item_id,
        streams,
        associated_audio,
        source_audio,
        duration: primary[0]["duration_seconds"].as_f64().or_else(|| result["work"]["duration_seconds"].as_f64()).filter(|n|n.is_finite() && *n>0.),
    })
}
// Hints only. The selected file still goes through the owned-media probe.
fn delivery_rank(stream: &Value) -> (u8, u8) {
    let video = stream["video_codec"].as_str().unwrap_or("").to_ascii_lowercase();
    let audio = stream["audio_codec"].as_str().unwrap_or("").to_ascii_lowercase();
    let copy = matches!(video.as_str(), "h264" | "avc" | "avc1" | "hevc" | "h265" | "hvc1" | "hev1")
        || ["avc1.42", "avc1.4d", "avc1.64", "hev1.1.", "hvc1.1."].iter().any(|p| video.starts_with(p));
    let video_rank = if copy && stream["bit_depth"].as_u64().is_none_or(|n| n == 8)
        && matches!(stream["dynamic_range"].as_str(), None | Some("SDR" | "sdr")) { 0 }
        else if matches!(video.as_str(), "" | "unknown" | "none") { 1 } else { 2 };
    let audio_rank = match audio.as_str() { "mp4a.40.2" | "aac-lc" => 0, "aac" => 1, _ => 2 };
    (video_rank, audio_rank)
}
impl Discovery {
    pub(super) fn progressive(item_id: String, streams: Vec<Value>, duration: Option<f64>) -> Self {
        let source_audio = if streams.iter().any(|stream| SourceAudio::codec(&stream["audio_codec"]) == SourceAudio::Required) {
            SourceAudio::Required
        } else { SourceAudio::Unknown };
        Self { item_id, streams, duration, source_audio, associated_audio: Vec::new() }
    }
    pub(super) fn item_id(&self) -> &str { &self.item_id }
    pub(super) fn streams(&self) -> &[Value] { &self.streams }

    #[cfg(test)]
    pub(crate) fn comparison_metadata(&self,input:&str)->Value {
        use sha2::Digest;
        // Controlled-fixture experiment only. Production never gives remote
        // discovered addresses to yt-dlp's opaque redirect or manifest handling.
        let formats:Vec<_>=self.streams.iter().enumerate().map(|(index,row)|serde_json::json!({
            "format_id":format!("f{index}_{:x}",sha2::Sha256::digest(row["id"].as_str().unwrap_or("").as_bytes())),
            "url":row["url"],"protocol":row["protocol"],"width":row["width"],"height":row["height"],
            "vcodec":row["video_codec"],"acodec":row["audio_codec"],"tbr":row["bitrate"].as_f64().map(|n|n/1000.),"ext":"mp4"
        })).collect();
        serde_json::json!({"id":"converge-owned","title":"Owned comparison","extractor":"generic","extractor_key":"Generic","webpage_url":input,"formats":formats})
    }
    pub(crate) fn lifetime(&self)->Duration {
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        self.streams.iter().filter_map(|row|row["expires_at_unix"].as_u64()).map(|expiry|Duration::from_secs(expiry.saturating_sub(now))).min().unwrap_or(Duration::from_secs(600)).min(Duration::from_secs(600))
    }
    pub(crate) fn quality_options(&self,default:crate::download::request::Quality)->crate::download::quality::QualityOptions {
        use crate::download::{quality::{QualityOptions,QualityLevel,media_size},request::Quality};
        QualityOptions::from_levels(default,self.choices_exact(Quality::Highest,None).into_iter().filter(|row|AudioContract{source:self.source_audio,selected:SourceAudio::codec(&row["audio_codec"])}.transferable().is_ok()).filter_map(|row|{
            let bitrate=if self.source_audio==SourceAudio::Absent && SourceAudio::codec(&row["audio_codec"])==SourceAudio::Absent {row["bitrate"].as_f64().filter(|n|n.is_finite() && *n>0.)}else{None};
            QualityLevel::new(row["width"].as_u64(),row["height"].as_u64(),&row["audio_codec"],media_size(row,self.duration,bitrate))
        }))
    }
    #[cfg(test)]
    fn choices(&self, quality: crate::download::request::Quality) -> Vec<&Value> { self.choices_exact(quality,None) }
    fn choices_exact(&self, quality: crate::download::request::Quality, exact: Option<u64>) -> Vec<&Value> {
        let mut choices: Vec<_> = self
            .streams
            .iter()
            .filter(|stream| {
                matches!(stream["protocol"].as_str(), Some("http" | "https"))
                    && match (exact, super::super::quality::short_edge(stream["width"].as_u64(),stream["height"].as_u64())) {
                        (Some(wanted), edge) => edge == Some(wanted),
                        (None, edge) => edge.is_none_or(|edge| edge <= quality.cap()),
                    }
            })
            .collect();
        choices.sort_by_key(|stream| {
            (
                SourceAudio::codec(&stream["audio_codec"]) == SourceAudio::Absent && self.source_audio == SourceAudio::Required,
                super::super::quality::short_edge(stream["width"].as_u64(),stream["height"].as_u64()).is_none(),
                std::cmp::Reverse(super::super::quality::short_edge(stream["width"].as_u64(),stream["height"].as_u64()).unwrap_or(0)),
                SourceAudio::codec(&stream["audio_codec"]).rank(),
                std::cmp::Reverse(stream["width"].as_u64().max(stream["height"].as_u64())),
                std::cmp::Reverse(stream["fps"].as_f64().filter(|fps| *fps > 0.).map(f64::to_bits)),
                delivery_rank(stream),
                std::cmp::Reverse(stream["bitrate"].as_u64().unwrap_or(0)),
            )
        });
        let mut seen = std::collections::HashSet::new();
        choices.retain(|stream| stream["url"].as_str().is_some_and(|url| seen.insert(url)));
        choices
    }
}
pub(in crate::download) fn try_candidates<T>(
    choices: &[&Value],
    last_failure: &mut Option<CurrentPageCandidateFailure>,
    mut attempt: impl FnMut(usize, &Value) -> Result<T, String>,
) -> Result<T, String> {
    *last_failure = None;
    if choices.is_empty() {
        return Err("E_PAGE_SELECTION".into());
    }
    let mut audio_failure = None;
    let mut only_proxy_host = true;
    for (index, stream) in choices.iter().enumerate() {
        match attempt(index, stream) {
            Ok(result) => return Ok(result),
            Err(code)
                if matches!(
                    code.as_str(),
                    "E_CANCELLED"
                        | "E_URL_UNSAFE"
                        | "E_IDENTITY"
                        | "E_DUPLICATE"
                        | "E_NETWORK_PINNING_UNAVAILABLE"
                        | "E_STORAGE"
                        | "E_SKIP_OUTPUT"
                        | "E_MEDIA_PROXY_UNSUPPORTED"
                ) =>
            {
                return Err(code);
            }
            Err(code) => {
                only_proxy_host &= code == "E_MEDIA_PROXY_HOST";
                *last_failure = Some(CurrentPageCandidateFailure::from_code(&code));
                if matches!(code.as_str(),"E_QUALITY_MISMATCH"|"E_QUALITY_UNVERIFIED") && audio_failure.is_none(){audio_failure=Some(if code=="E_QUALITY_MISMATCH"{"E_QUALITY_MISMATCH"}else{"E_QUALITY_UNVERIFIED"});}
                if code == "E_PAGE_AUDIO_UNVERIFIED" {
                    audio_failure = Some("E_PAGE_AUDIO_UNVERIFIED");
                } else if code == "E_PAGE_AUDIO_UNSUPPORTED" && audio_failure.is_none() {
                    audio_failure = Some("E_PAGE_AUDIO_UNSUPPORTED");
                }
            }
        }
    }
    Err(audio_failure
        .unwrap_or(if only_proxy_host {
            "E_MEDIA_PROXY_HOST"
        } else {
            "E_PAGE_CANDIDATES_EXHAUSTED"
        })
        .into())
}

pub(super) fn failure(code: &str) -> Failure {
    match code {
        "E_QUALITY_UNAVAILABLE"|"E_QUALITY_MISMATCH"|"E_QUALITY_UNVERIFIED"=>diagnostics::known(code,"verify"),
        "E_CANCELLED" => Failure::new(FailureCode::Cancelled, "transfer"),
        "E_DUPLICATE" => Failure::new(FailureCode::Duplicate, "admission"),
        "E_IDENTITY" => Failure::new(FailureCode::Identity, "admission"),
        "E_URL_UNSAFE" => Failure::new(FailureCode::UnsafeUrl, "transfer"),
        "E_NETWORK_PINNING_UNAVAILABLE"
        | "E_MEDIA_PROXY_UNSUPPORTED"
        | "E_MEDIA_PROXY_HOST"
        | "E_MEDIA_TIMEOUT" => diagnostics::known(code, "transfer"),
        "E_STORAGE" => Failure::new(FailureCode::Storage, "transfer"),
        "E_RUNTIME" => Failure::new(FailureCode::Runtime, "runtime"),
        "E_PAGE_DISCOVERY" | "E_PAGE_RESPONSE" => diagnostics::known(code, "resolve"),
        "E_PAGE_SELECTION" => diagnostics::known(code, "admission"),
        "E_MEDIA_PROBE" | "E_PAGE_AUDIO_UNVERIFIED" => diagnostics::known(code, "verify"),
        "E_SKIP_OUTPUT" => diagnostics::known("E_MEDIA_LOCAL_OUTPUT", "finalize"),
        "E_MEDIA_LOCAL_OUTPUT" => diagnostics::known(code, "finalize"),
        "E_MEDIA_DNS" | "E_MEDIA_HTTP" | "E_MEDIA_REDIRECT" | "E_MEDIA_CONTAINER"
        | "E_MEDIA_TOO_LARGE" => diagnostics::known(code, "transfer"),
        "E_FORMAT_UNAVAILABLE" => diagnostics::known(code, "resolve"),
        "E_PAGE_CONTEXT_EXPIRED" | "E_PAGE_CONTEXT_REQUIRED" => diagnostics::known(code, "resolve"),
        code if code.starts_with("E_EXTRACTOR_") => diagnostics::known(code, "runtime"),
        "E_PAGE_AUDIO_UNSUPPORTED" | "E_PAGE_CANDIDATE_LIMIT" | "E_PAGE_CANDIDATES_EXHAUSTED" => {
            diagnostics::known(code, "transfer")
        }
        _ => Failure::new(FailureCode::Unknown, "resolve"),
    }
}
pub(crate) fn execute(
    request: &super::super::contract::ExecutionRequest,
    page: &CurrentPageContext,
    context: &ExecutionContext<'_>,
) -> AdapterResult {
    let mut candidate_failure = None;
    let mut run = || -> Result<_, String> {
        if context.authentication.is_some()
            || request.accepted.intent.clip.is_some()
            || request.accepted.artifact != crate::download::request::RequestedArtifact::Media
        {
            return Err("E_PAGE_SELECTION".into());
        }
        context.emit(AdapterEvent::Resolving);
        if page.component().is_err() && !page.uses_official() {
            if page.expired() { return Err("E_PAGE_CONTEXT_EXPIRED".into()); }
            let manager = context.extractor.ok_or("E_EXTRACTOR_UNCONFIGURED")?;
            page.attach_component(manager.require_extractor(context.control)?);
        }
        let component=page.component()?;let (_path,_guard)=component.file()?;
        let discovery=match page.take_prepared(){
            Some(discovery)=>discovery,
            None=>discover(page,context.workspace(),context.requirements.environment(context.workspace())?,context.control,context.observer.clone())?,
        };
        transfer_discovery(request,Binding::Work(&page.work),discovery,component.sha256(),"browser_current_page",context,&mut candidate_failure)
    };
    let result = run().map_err(|code| {
        let mut failure = failure(&code);
        if failure.code == "E_PAGE_CANDIDATES_EXHAUSTED" {
            failure.candidate_failure = candidate_failure;
        }
        failure
    });
    page.clear();
    result
}
pub(crate) fn execute_discovery(request:&crate::download::contract::ExecutionRequest,work:&crate::download::work_identity::WorkKey,discovery:Discovery,extractor_sha:&str,input_source:&str,context:&ExecutionContext<'_>)->Result<crate::download::contract::ProducedArtifact,String>{
    transfer_discovery(request,Binding::Work(work),discovery,extractor_sha,input_source,context,&mut None)
}
// The capsule entry has already excluded clips and covers. Document fallback shares this path.
// With aria2's -k1M a range shorter than two minimum pieces cannot split.
#[cfg(windows)]
pub(super) fn small_browser_mp4(input_source: &str, stream: &Value) -> bool {
    const TWO_PIECES: u64 = 2 * 1024 * 1024;
    input_source == "browser_current_page"
        && stream["filesize"]
            .as_u64()
            .is_some_and(|bytes| (1..TWO_PIECES).contains(&bytes))
}

pub(super) enum Binding<'a> {
    Work(&'a crate::download::work_identity::WorkKey),
    Pinterest,
}

pub(super) fn transfer_discovery(
    request: &crate::download::contract::ExecutionRequest,
    binding: Binding<'_>,
    discovery: Discovery,
    extractor_sha: &str,
    input_source: &str,
    context: &ExecutionContext<'_>,
    candidate_failure: &mut Option<CurrentPageCandidateFailure>,
) -> Result<crate::download::contract::ProducedArtifact, String> {
    use crate::download::public_transfer::MediaSite;
    use sha2::Digest;
    let key = request.accepted.provisional_key();
    let (site, id, title, aliases) = match binding {
        Binding::Work(work) => (MediaSite::Work(work.site), work.alias(), work.id.clone(), vec![work.alias(), key]),
        Binding::Pinterest => {
            if request.accepted.pinterest_item.as_deref() != Some(discovery.item_id.as_str()) {
                return Err("E_IDENTITY".into());
            }
            let pin = crate::download::request::pinterest_pin(&request.accepted.intent.url).ok_or("E_IDENTITY")?;
            (MediaSite::Pinterest, key.clone(), format!("Pinterest {pin}"), vec![key])
        }
    };
    let identity = Identity { id, title, site: Site::Generic, part: None };
    let proof = IdentityAttestation { identity: identity.clone(), aliases };
    context.admit(&proof).map_err(|failure| failure.code)?;
    let choices = discovery.choices_exact(request.accepted.intent.quality,request.accepted.exact_short_edge);
    if choices.is_empty() && request.accepted.exact_short_edge.is_some() {return Err("E_QUALITY_UNAVAILABLE".into());}
    let result=try_candidates(&choices, candidate_failure, |index, stream| {
        let audio = AudioContract {
            source: discovery.source_audio,
            selected: SourceAudio::codec(&stream["audio_codec"]),
        };
        audio.transferable()?;
        let name = format!("candidate-{index}");
        let directory = context.workspace().join(&name);
        std::fs::create_dir(&directory).map_err(|_| "E_STORAGE")?;
        let attempt = context.with_workspace(&directory);
        context.emit(AdapterEvent::Transferring);
        let (source, routing) = super::yt_dlp::page_media::download(
            stream["url"].as_str().ok_or("E_PAGE_RESPONSE")?,
            site,
            #[cfg(windows)]
            small_browser_mp4(input_source, stream),
            &attempt,
        )?;
        crate::download::public_transfer::validate_local_mp4(&source)?;
        let require_audio = matches!(input_source, "anonymous_document" | "authorized_document")
            && discovery.source_audio == SourceAudio::Unknown;
        let mut artifact = super::yt_dlp::local_output::finalize(
            &source, &identity, request, &attempt, audio, require_audio, stream,
        ).map_err(|code| {
            // Never download a second candidate after the user chose the original.
            if context.control.encoding_skip.sent().is_some() && code != "E_CANCELLED" {
                "E_SKIP_OUTPUT".to_string()
            } else { code }
        })?;
        artifact.relative_path = std::path::Path::new(&name).join(&artifact.relative_path);
        let receipt = serde_json::json!({"schema":1,"input_source":input_source,"extractor_protocol":1,"extractor_sha256":extractor_sha,"work_alias":identity.id,"item_sha256":format!("{:x}",sha2::Sha256::digest(discovery.item_id.as_bytes())),"stream_sha256":format!("{:x}",sha2::Sha256::digest(stream["id"].as_str().unwrap_or("").as_bytes())),"source_audio":discovery.source_audio,"selected_audio":audio.selected,"associated_audio_items":discovery.associated_audio.len(),"candidate_index":index,"quality":request.accepted.intent.quality,"exact_short_edge":request.accepted.exact_short_edge,"selected_width":stream["width"].as_u64(),"selected_height":stream["height"].as_u64(),"transfer":routing,"downloader":"yt-dlp","output":"local_only"});
        context
            .write_evidence(
                "current-page-selection.json",
                &serde_json::to_vec(&receipt).map_err(|_| "E_STORAGE")?,
            )
            .map_err(|_| "E_STORAGE")?;
        Ok(artifact)
    });
    result.map_err(|code|if request.accepted.exact_short_edge.is_some() && code=="E_PAGE_CANDIDATES_EXHAUSTED"{"E_QUALITY_UNAVAILABLE".into()}else{code})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn small_browser_mp4_requires_exact_candidate_bytes_and_capsule_origin() {
        use serde_json::json;
        let capsule = |s: Value| small_browser_mp4("browser_current_page", &s);
        for (bytes, expected) in [
            (0, false), (1, true), (2_097_151, true), (2_097_152, false), (2_097_153, false),
        ] {
            assert_eq!(capsule(json!({"filesize": bytes})), expected, "{bytes}");
        }
        for stream in [json!({}), json!({"filesize_approx": 42}), json!({"filesize": null, "filesize_approx": 42})] {
            assert!(!capsule(stream));
        }
        for source in ["anonymous_document", "authorized_document", "url"] {
            assert!(!small_browser_mp4(source, &json!({"filesize": 42})));
        }
    }

    #[cfg(windows)]
    #[test]
    fn small_browser_mp4_rechecks_each_fallback_candidate() {
        use serde_json::json;
        let choices = [
            &json!({"filesize": 42}),
            &json!({"filesize_approx": 42}),
            &json!({"filesize": 2_097_152}),
            &json!({"filesize": 1}),
        ];
        let mut native = Vec::new();
        try_candidates(&choices, &mut None, |index, stream| {
            native.push(small_browser_mp4("browser_current_page", stream));
            if index == 3 {
                Ok(())
            } else {
                Err("E_MEDIA_HTTP".into())
            }
        }).unwrap();
        assert_eq!(native, [true, false, false, true]);
    }

    #[test]fn phase5_current_page_ambiguous_bitrate_never_omits_audio_from_budget(){
        let mut value=result();value["result"]["work"]["duration_seconds"]=serde_json::json!(10.);
        value["result"]["work"]["items"][0]["streams"]=serde_json::json!([{"id":"av","url":"https://media.example.com/av","protocol":"https","width":1920,"height":1080,"audio_codec":"aac","bitrate":8000}]);
        let mut discovery=parse(&serde_json::to_vec(&value).unwrap(),&page()).unwrap();
        assert_eq!(discovery.quality_options(crate::download::request::Quality::Highest).levels[0].size_bytes,None);
        discovery.source_audio=SourceAudio::Absent;discovery.streams[0]["audio_codec"]=serde_json::json!("none");
        let level=discovery.quality_options(crate::download::request::Quality::Highest).levels.remove(0);
        assert_eq!(level.size_bytes,Some(10000));assert!(level.size_estimated);
    }
    #[test]fn phase5_current_page_size_representative_and_one_shot_prepared_expiry(){
        let mut wire=CaptureWire{site:WorkSite::Douyin,work_id:"7000000000000000001".into(),tab_id:1,document_id:"doc-1".into(),page_epoch:1,url:"https://www.douyin.com/video/7000000000000000001".into(),document_url:"https://www.douyin.com/video/7000000000000000001".into(),body:String::new()};
        wire.body=serde_json::json!({"aweme_detail":{"aweme_id":wire.work_id,"video":{"play_addr":{"url_list":["https://media.example.com/h264"],"data_size":12345}}}}).to_string();
        let (_,page)=CurrentPageContext::validate(wire).unwrap();let mut value=result();
        value["result"]["work"]["items"][0]["streams"]=serde_json::json!([
            {"id":"unknown","url":"https://media.example.com/unknown","protocol":"https","width":1920,"height":1080,"audio_codec":null},
            {"id":"av1","url":"https://media.example.com/av1","protocol":"https","width":1920,"height":1080,"video_codec":"av01","audio_codec":"aac"},
            {"id":"h264","url":"https://media.example.com/h264","protocol":"https","width":1920,"height":1080,"video_codec":"avc1","audio_codec":"aac"},
            {"id":"larger","url":"https://media.example.com/large","protocol":"https","width":3840,"height":2160,"audio_codec":null}]);
        let discovery=parse(&serde_json::to_vec(&value).unwrap(),&page).unwrap();
        assert_eq!(discovery.choices_exact(crate::download::request::Quality::Saver,Some(1080))[0]["id"],"h264");
        let levels=discovery.quality_options(crate::download::request::Quality::Highest).levels;
        assert_eq!(levels[0].short_edge,2160);assert_eq!(levels[0].size_bytes,None);assert_eq!(levels[1].size_bytes,Some(12345));assert!(!levels[1].size_estimated);
        page.attach_prepared(PreparedDiscovery::new(discovery.clone()));assert!(page.take_prepared().is_some());assert!(page.take_prepared().is_none());
        page.attach_prepared(PreparedDiscovery{until:std::time::Instant::now()-Duration::from_secs(1),discovery});assert!(page.take_prepared().is_none());
        assert!(page.request().is_ok(),"expired reuse falls back to the fresh captured input");
    }
    #[test]
    fn page_delivery_prefers_copy_then_lc_at_matching_quality() {
        let mut value = result();
        value["result"]["work"]["items"][0]["streams"] = serde_json::json!([
            {"id":"av1","url":"https://media.example.com/1","protocol":"https","width":3840,"height":2160,"video_codec":"av01","audio_codec":"aac"},
            {"id":"he","url":"https://media.example.com/2","protocol":"https","width":3840,"height":2160,"video_codec":"hev1.1.6","audio_codec":"mp4a.40.29"},
            {"id":"lc","url":"https://media.example.com/3","protocol":"https","width":3840,"height":2160,"video_codec":"hvc1.1.6","audio_codec":"mp4a.40.2"}
        ]);
        let discovery = parse(&serde_json::to_vec(&value).unwrap(), &page()).unwrap();
        let rows = discovery.choices_exact(crate::download::request::Quality::Highest, Some(2160));
        assert_eq!(rows.iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), ["lc", "he", "av1"]);
    }
    #[test]fn quality_current_page_prefers_high_unknown_audio_and_exact_short_edge(){
        let mut value=result();
        value["result"]["work"]["items"][0]["streams"]=serde_json::json!([
            {"id":"low","url":"https://media.example.com/low.mp4","protocol":"https","width":1280,"height":720,"audio_codec":"aac"},
            {"id":"high","url":"https://media.example.com/high.mp4","protocol":"https","width":2160,"height":3840,"audio_codec":null},
            {"id":"silent","url":"https://media.example.com/silent.mp4","protocol":"https","width":4320,"height":7680,"audio_codec":"none"},
            {"id":"same","url":"https://media.example.com/same.mp4","protocol":"https","width":3840,"height":2160,"audio_codec":null},
            {"id":"dash","url":"https://media.example.com/manifest.mpd","protocol":"dash","width":3840,"height":2160}
        ]);
        let discovery=parse(&serde_json::to_vec(&value).unwrap(),&page()).unwrap();
        let options=discovery.quality_options(crate::download::request::Quality::Highest);
        assert!(!options.levels.iter().any(|level|level.short_edge==4320));assert!(options.levels.iter().any(|level|level.short_edge==2160));
        let choices=discovery.choices(crate::download::request::Quality::Highest);
        assert_eq!(choices[0]["id"],"high");assert_eq!(choices[1]["id"],"same");assert_eq!(choices[2]["id"],"low");
        assert_eq!(discovery.choices_exact(crate::download::request::Quality::Saver,Some(2160)).len(),2);
        assert_eq!(discovery.choices(crate::download::request::Quality::Balanced)[0]["id"],"low");
        let exact=discovery.choices_exact(crate::download::request::Quality::Saver,Some(2160));let mut failure=None;let mut attempts=vec![];
        let chosen=try_candidates(&exact,&mut failure,|index,stream|{attempts.push(stream["id"].clone());if index==0{Err("E_QUALITY_MISMATCH".into())}else{Ok(index)}}).unwrap();
        assert_eq!(chosen,1);assert_eq!(attempts,vec![serde_json::json!("high"),serde_json::json!("same")]);
    }
    use crate::download::current_page::CaptureWire;
    #[test]fn quality_current_page_split_rows_and_alias_cannot_become_silent_files(){
        let body=serde_json::json!({"aweme_detail":{"aweme_id":"7000000000000000001","video":{"playAddr":{"urlList":["https://media.example.com/split"]},"bitRateList":[{"format":"dash","audioFileId":"associated","playAddr":{"urlList":["https://media.example.com/split"]}},{"format":"mp4","playAddr":{"urlList":["https://media.example.com/full"]}}]}}});
        let(_,page)=CurrentPageContext::validate(CaptureWire{site:WorkSite::Douyin,work_id:"7000000000000000001".into(),tab_id:1,document_id:"doc-1".into(),page_epoch:1,url:"https://www.douyin.com/video/7000000000000000001".into(),document_url:"https://www.douyin.com/video/7000000000000000001".into(),body:body.to_string()}).unwrap();
        assert_eq!(page.source_audio,SourceAudio::Required);
        let mut value=result();value["result"]["work"]["items"][0]["streams"]=serde_json::json!([{"id":"alias","url":"https://media.example.com/split","protocol":"https","width":3840,"height":2160},{"id":"full","url":"https://media.example.com/full","protocol":"https","width":3840,"height":2160}]);
        let discovery=parse(&serde_json::to_vec(&value).unwrap(),&page).unwrap();assert_eq!(discovery.streams.len(),1);assert_eq!(discovery.streams[0]["id"],"full");
        assert!(AudioContract{source:discovery.source_audio,selected:SourceAudio::Unknown}.after_probe(false).is_err());
        let silent=Discovery{item_id:"silent".into(),streams:vec![serde_json::json!({"id":"silent","url":"https://media.example.com/silent.mp4","protocol":"https","width":1920,"height":1080,"audio_codec":"none"})],associated_audio:vec![],source_audio:SourceAudio::Absent,duration:None};
        assert_eq!(silent.quality_options(crate::download::request::Quality::Highest).levels[0].audio,"absent");
    }
    fn page() -> std::sync::Arc<CurrentPageContext> {
        CurrentPageContext::validate(CaptureWire {
            site: WorkSite::Douyin,
            work_id: "7000000000000000001".into(),
            tab_id: 1,
            document_id: "doc-1".into(),
            page_epoch: 1,
            url: "https://www.douyin.com/video/7000000000000000001".into(),
            document_url: "https://www.douyin.com/video/7000000000000000001".into(),
            body: r#"{"aweme_detail":{"aweme_id":"7000000000000000001","video":{}}}"#.into(),
        })
        .unwrap()
        .1
    }
    fn result() -> Value {
        serde_json::json!({"version":1,"ok":true,"error":null,"result":{"target":{"site":"douyin","id":"7000000000000000001"},"work":{"site":"douyin","id":"7000000000000000001","items":[{"id":"video","kind":"video","streams":[{"id":"u","url":"https://media.example.com/a","protocol":"https","height":null,"audio_codec":null}]}]},"status":"media_found","selection":{"required":false,"selected_item_id":"video"},"source_context":{"request_count":0,"cookie_used":false}}})
    }
    #[test]
    fn preserve_unknown_and_reject_unavailable_sibling() {
        let p = page();
        let mut value = result();
        assert!(
            parse(&serde_json::to_vec(&value).unwrap(), &p)
                .unwrap()
                .streams[0]["height"]
                .is_null()
        );
        value["result"]["work"]["items"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"id":"unavailable","kind":"video","streams":[]}));
        assert!(parse(&serde_json::to_vec(&value).unwrap(), &p).is_err());
    }
    #[test]
    fn audio_never_replaces_primary() {
        let mut value = result();
        value["result"]["work"]["items"][0]["kind"] = serde_json::json!("audio");
        assert!(parse(&serde_json::to_vec(&value).unwrap(), &page()).is_err());
    }
    #[test]
    fn current_page_candidates_deduplicate_exact_urls_without_discarding_unknown_metadata() {
        let mut value = result();
        let first = value["result"]["work"]["items"][0]["streams"][0].clone();
        value["result"]["work"]["items"][0]["streams"] = serde_json::json!([first.clone(), first]);
        let discovery = parse(&serde_json::to_vec(&value).unwrap(), &page()).unwrap();
        let choices = discovery.choices(crate::download::request::Quality::Highest);
        assert_eq!(choices.len(), 1);
        assert!(choices[0]["height"].is_null());
        assert!(choices[0]["audio_codec"].is_null());
    }
    #[test]
    fn current_page_audio_candidates_prefer_muxed_and_reject_unjoined_separate() {
        let mut value = result();
        value["result"]["work"]["items"][0]["streams"] = serde_json::json!([
            {"id":"silent","url":"https://media.example.com/silent.mp4","protocol":"https","height":1080,"audio_codec":"none"},
            {"id":"muxed","url":"https://media.example.com/muxed.mp4","protocol":"https","height":720,"audio_codec":"aac"}]);
        value["result"]["work"]["items"].as_array_mut().unwrap().push(serde_json::json!({"id":"associated","kind":"audio","streams":[{"id":"audio","url":"https://media.example.com/audio.m4a","protocol":"https","audio_codec":"aac"}]}));
        let discovery = parse(&serde_json::to_vec(&value).unwrap(), &page()).unwrap();
        assert_eq!(discovery.associated_audio.len(), 1);
        assert_eq!(discovery.source_audio, SourceAudio::Required);
        let choices = discovery.choices(crate::download::request::Quality::Highest);
        assert_eq!(choices[0]["id"], "muxed");
        let silent = AudioContract {
            source: discovery.source_audio,
            selected: SourceAudio::codec(&choices[1]["audio_codec"]),
        };
        assert_eq!(
            silent.transferable().unwrap_err(),
            "E_PAGE_AUDIO_UNSUPPORTED"
        );
        let muxed = AudioContract {
            source: discovery.source_audio,
            selected: SourceAudio::codec(&choices[0]["audio_codec"]),
        };
        assert_eq!(
            muxed.after_probe(false).unwrap_err(),
            "E_PAGE_AUDIO_UNVERIFIED"
        );
        assert!(muxed.after_probe(true).unwrap());
    }
    #[test]
    fn current_page_all_eligible_candidates_include_ninth_and_invalid_container_backup() {
        let candidates: Vec<_> = (0..10)
            .map(|index| serde_json::json!({"id":index}))
            .collect();
        let choices: Vec<_> = candidates.iter().collect();
        let mut seen = Vec::new();
        let value = try_candidates(&choices, &mut None, |index, _| {
            seen.push(index);
            if index == 8 {
                Ok(index)
            } else {
                Err(if index == 0 {
                    "E_MEDIA_CONTAINER"
                } else {
                    "E_MEDIA_HTTP"
                }
                .into())
            }
        })
        .unwrap();
        assert_eq!(value, 8);
        assert_eq!(seen.len(), 9);
    }
    #[test]
    fn current_page_attempt_exhaustion_and_safety_errors_are_distinct() {
        let candidate = serde_json::json!({"id":"only"});
        let choices = vec![&candidate, &candidate];
        let exhausted =
            try_candidates::<()>(&choices, &mut None, |_, _| Err("E_MEDIA_CONTAINER".into()))
                .unwrap_err();
        assert_eq!(exhausted, "E_PAGE_CANDIDATES_EXHAUSTED");
        for code in [
            "E_URL_UNSAFE",
            "E_CANCELLED",
            "E_IDENTITY",
            "E_NETWORK_PINNING_UNAVAILABLE",
        ] {
            let mut attempts = 0;
            assert_eq!(
                try_candidates::<()>(&choices, &mut None, |_, _| {
                    attempts += 1;
                    Err(code.into())
                })
                .unwrap_err(),
                code
            );
            assert_eq!(attempts, 1);
        }
    }
    #[test]
    fn current_page_host_failure_codes_keep_fixed_stages_without_external_text() {
        for (code, stage) in [
            ("E_PAGE_DISCOVERY", "resolve"),
            ("E_PAGE_RESPONSE", "resolve"),
            ("E_PAGE_SELECTION", "admission"),
            ("E_MEDIA_DNS", "transfer"),
            ("E_MEDIA_HTTP", "transfer"),
            ("E_MEDIA_REDIRECT", "transfer"),
            ("E_MEDIA_CONTAINER", "transfer"),
            ("E_MEDIA_TOO_LARGE", "transfer"),
            ("E_MEDIA_PROBE", "verify"),
            ("E_MEDIA_LOCAL_OUTPUT", "finalize"),
            ("E_NETWORK_PINNING_UNAVAILABLE", "transfer"),
            ("E_STORAGE", "transfer"),
        ] {
            let safe = failure(code).safe();
            assert_eq!(safe.code, code);
            assert_eq!(safe.stage, stage);
            assert!(diagnostics::copy_text(1, "unknown", &[safe]).contains(code));
        }
        let opaque =
            failure("E_MEDIA_HTTP: https://private.invalid/SECRET Authorization=SECRET").safe();
        assert_eq!(opaque.code, "E_UNKNOWN");
        assert!(!serde_json::to_string(&opaque).unwrap().contains("SECRET"));
    }
    #[test]
    fn current_page_exhaustion_retains_only_an_allowlisted_candidate_cause() {
        let candidate = serde_json::json!({"id":"only"});
        let choices = vec![&candidate, &candidate];
        let mut cause = None;
        let exhausted = try_candidates::<()>(&choices, &mut cause, |index, _| {
            Err(if index == 0 {
                "E_MEDIA_HTTP"
            } else {
                "E_MEDIA_LOCAL_OUTPUT"
            }
            .into())
        })
        .unwrap_err();
        assert_eq!(exhausted, "E_PAGE_CANDIDATES_EXHAUSTED");
        assert_eq!(cause, Some(CurrentPageCandidateFailure::LocalOutput));
        let mut terminal = failure(&exhausted);
        terminal.candidate_failure = cause;
        let safe = terminal.safe();
        assert_eq!(
            serde_json::to_value(&safe).unwrap()["candidate_failure"],
            "E_MEDIA_LOCAL_OUTPUT"
        );
        let copy = diagnostics::copy_text(1, "unknown", &[safe]);
        assert!(copy.contains("E_PAGE_CANDIDATES_EXHAUSTED [transfer]"));
        assert!(copy.contains("E_MEDIA_LOCAL_OUTPUT [finalize]"));
        let unsafe_code = "E_MEDIA_HTTP SECRET https://private.invalid";
        assert_eq!(
            CurrentPageCandidateFailure::from_code(unsafe_code),
            CurrentPageCandidateFailure::Unknown
        );
        assert!(
            serde_json::from_str::<CurrentPageCandidateFailure>(r#""E_MEDIA_HTTP SECRET""#)
                .is_err()
        );
    }
}
