//! Pinned native downloader integration. All private protocols stay in this adapter.
pub(crate) mod local_output;
pub(super) mod page_media;
pub mod diagnostics;
pub mod identity;
pub mod progress;
pub mod selection;
pub(crate) mod aria2;
mod bounded_http;
mod attempt_resolution;
pub(crate) mod official;
use crate::download::sensitive::SensitiveBytes;
mod audio;
pub(crate) mod cover;
#[cfg(target_os = "macos")]
pub(crate) mod settlement_macos;
#[cfg(target_os = "macos")]
pub(crate) mod cancellation_macos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvocationPhase {
    Resolve,
    Transfer,
    #[cfg(all(test, target_os = "macos"))]
    Fixture,
}
impl InvocationPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Resolve => "resolve",
            Self::Transfer => "transfer",
            #[cfg(all(test, target_os = "macos"))]
            Self::Fixture => "fixture",
        }
    }
}
use crate::download::{
    Phase,
    adapter::{DownloaderAdapter, ExecutionContext, ManagedCommand},
    contract::{
        AdapterEvent, AdapterResult, ExecutionRequest, MediaKind, ProducedArtifact,
        VerificationRequirements, VideoExpectation,
    },
    diagnostics::{EngineFailure, Failure, FailureCode},
    network,
    process_supervisor::{self, ProcessObservation},
    runtime::TrustedRuntimeRequirements,
    request::{Accepted, Object},
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    net::ToSocketAddrs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const RESOLVED_FILE: &str = "resolved.json";
const TRANSFER_INFO_FILE: &str = "media.info.json";
const SELECTION_FILE: &str = "selection.txt";
const SELECTION_PREFIX: &str = "AMEOW_SELECTION=";
// Native output-template projection excludes request headers, URLs and downloader Cookie data.
const SAFE_METADATA: &str = "%(.{id,extractor_key,_type,_old_archive_ids,width,height,vcodec,acodec,format_id,fps,tbr,duration,ext,protocol,is_live,live_status,playlist_index,section_start,section_end,_ameow_output})j";
// Progress needs each native selected stream, rather than the merged format ID.
const SAFE_SELECTION: &str = r#"{"id":%(id)j,"extractor_key":%(extractor_key)j,"_type":%(_type)j,"_old_archive_ids":%(_old_archive_ids)j,"width":%(width)j,"height":%(height)j,"vcodec":%(vcodec)j,"acodec":%(acodec)j,"format_id":%(format_id)j,"protocol":%(protocol)j,"_ameow_selected_formats":%(requested_formats.:.{format_id,protocol,vcodec,acodec})j}"#;

const METADATA_LIMIT: usize = process_supervisor::MAX_STDOUT_CAPTURE;
const EVIDENCE: &[(&str, u64)] = &[
    ("resolve-settlement.txt", 65536),
    ("transfer-settlement.txt", 65536),
    ("final-object.txt", 4096),
    ("resolve-media.json", 65536),
    ("transfer-media.json", 65536),
];
pub struct YtDlpAdapter {
    requirements: TrustedRuntimeRequirements,
}
impl YtDlpAdapter {
    pub fn new(requirements: TrustedRuntimeRequirements) -> Self {
        Self { requirements }
    }
}
impl DownloaderAdapter for YtDlpAdapter {
    fn kind(&self) -> MediaKind {
        MediaKind::Video
    }
    fn requirements(&self) -> &TrustedRuntimeRequirements {
        &self.requirements
    }
    fn evidence_files(&self) -> &[(&str, u64)] {
        EVIDENCE
    }
    fn execute(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
        if request.accepted.pinterest_item.is_some() {
            return super::pinterest::execute(request, context);
        }
        if request.accepted.artifact == crate::download::request::RequestedArtifact::Cover {
            return cover::execute(request, context);
        }
        let accepted = &request.accepted;
        let audio_only = accepted.artifact == crate::download::request::RequestedArtifact::Audio;
        let working = context.workspace();
        let mut phase = Phase::Resolving;
        let mut engine_observation = None;
        let result = (|| {
            if context.cancelled() {
                return Err("Cancelled before extraction".into());
            }
            context.emit(AdapterEvent::Resolving);
            let route = network::engine_route(&accepted.intent.url)
                .map_err(|e| format!("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: {e}"))?;
            check_generic_destination(accepted, &route)?;
            let mut args = engine_args(context, &route, accepted.intent.quality)?;
            let quality=selection::prepare(&mut args,accepted,working,"resolve")?;
            #[cfg(all(feature = "app-update-fixture", debug_assertions))]
            append_fixture_tls(&mut args, &accepted.intent.url, &route, &std::env::args().collect::<Vec<_>>());
            let input = official::resolve(&mut args, accepted, context.current_page)?;
            let private_input = input.is_some();
            let bytes = invoke_input(context, args, input, None, &mut engine_observation, InvocationPhase::Resolve, #[cfg(target_os = "macos")] None)
                .map_err(|error| official::resolve_error(accepted, error))?;
            let metadata = parse_metadata(&bytes)?;
            media_observation(context, "resolve-media.json", &metadata);
            check_generic_object(accepted, &metadata)?;
            if let Some(range) = accepted.intent.clip { check_clip_source(&metadata, range)?; }
            let proof =
                identity::proof(accepted, &metadata).map_err(|e| format!("E_IDENTITY: {e}"))?;
            context
                .admit(&proof)
                .map_err(|failure| format!("{}: {}", failure.code, failure.reason))?;
            let canonical = identity::canonical_url(accepted, &proof.identity);
            if network::engine_route(&canonical)
                .map_err(|e| format!("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: {e}"))?
                != route
            {
                return Err("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: canonical origin differs from accepted route".into());
            }
            let input_bytes = attempt_resolution::input_bytes(&metadata, &canonical, private_input || context.authentication.is_some())?;
            if !private_input { context.write_evidence(RESOLVED_FILE, input_bytes.as_deref().unwrap_or(&bytes))?; }
            let attempt_input = input_bytes.as_ref().map(|bytes|
                attempt_resolution::AttemptResolution::open(&working.join(RESOLVED_FILE), bytes)
            ).transpose()?;
            if context.cancelled() {
                return Err("Cancelled before media transfer".into());
            }
            if audio_only && metadata["acodec"] == "none" { return Err("E_AUDIO_MISSING".into()); }
            let encoder = if audio_only { None } else { Some(crate::download::encoding::select(context, accepted.intent.encoding)?) };
            phase = Phase::Downloading;
            context.emit(AdapterEvent::Transferring);
            check_generic_destination(accepted, &route)?;
            for name in ["final-object.txt", SELECTION_FILE] {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(working.join(name))
                    .map_err(|e| e.to_string())?;
            }
            let mut args = engine_args(context, &route, accepted.intent.quality)?;
            quality.append(&mut args, accepted, "transfer");
            let section = accepted.intent.clip.is_some();
            #[cfg(windows)]
            let section = section || (private_input && context.current_page.is_some() && official::small(&metadata));
            if !audio_only { aria2::append_args(&mut args, context.optional_tool("aria2c.exe"), section, context.connections_per_task); }
            generic_args(&mut args, accepted, false);
            let _managed_sources = if audio_only { Vec::new() } else { bounded_http::prepare(&mut args, working, accepted.intent.clip, &metadata)? };
            for arg in &mut args {
                if let Some(encoder) = &encoder && arg == "AmeowOutputPolicy:when=before_dl" {
                    *arg = format!("AmeowOutputPolicy:when=before_dl;encoder={}", encoder.name());
                }
            }
            if let Some(range) = accepted.intent.clip {
                // Precision is opt-in; the ordinary section path keeps native stream copy.
                args.extend(["--download-sections".into(), range.section(), "--downloader-args".into(), "ffmpeg_i:-seekable 1 -xerror".into(),
                    "--downloader-args".into(), "ffmpeg_o:-progress pipe:1 -stats_period 0.2 -nostats".into()]);
                if range.precise { args.push("--force-keyframes-at-cuts".into()); }
            }
            #[cfg(all(feature = "app-update-fixture", debug_assertions))]
            append_fixture_tls(&mut args, &accepted.intent.url, &route, &std::env::args().collect::<Vec<_>>());
            args.extend([
                "--no-simulate".into(),
                "--merge-output-format".into(),
                "mkv".into(),
                "--output".into(),
                working.join("media.%(ext)s").display().to_string(),
                "--no-write-info-json".into(),
                "--no-overwrites".into(),
                "--newline".into(),
                "--progress".into(),
                "--progress-delta".into(),
                "0.2".into(),
                "--output-na-placeholder".into(),
                "null".into(),
                "--progress-template".into(),
                progress::DOWNLOAD_TEMPLATE.into(),
                "--progress-template".into(),
                progress::PP_TEMPLATE.into(),
                "--print-to-file".into(),
                format!("before_dl:{SELECTION_PREFIX}{}", if private_input || context.authentication.is_some() { SAFE_SELECTION } else { "%()j" }),
                working.join(SELECTION_FILE).display().to_string(),
                "--print-to-file".into(),
                "after_move:AMEOW_FINAL=%(filepath)j".into(),
                working.join("final-object.txt").display().to_string(),
            ]);
            args.extend(["--print-to-file".into(), format!("after_move:{}", if private_input || context.authentication.is_some() { SAFE_METADATA } else { "%()j" }), working.join(TRANSFER_INFO_FILE).display().to_string()]);
            let transfer_input = if private_input { Some(official::transfer(&mut args, &metadata)?) } else {
                attempt_resolution::append_input(&mut args, attempt_input.as_ref(), &canonical);
                None
            };
            let timeline = progress::Timeline::from_args();
            let feed = Mutex::new((0, progress::ProgressFeed::selected(&Value::Null).with_clip(accepted.intent.clip).with_skip(context.control.encoding_skip.clone()).with_timeline(timeline.clone())));
            let selected_path = working.join(SELECTION_FILE);
            let expected = proof.identity.canonical_key();
            let accepted_for_progress = accepted.clone();
            let events = context.events.clone();
            let encoding_key = crate::download::encoding::capability_key(context)?;
            let output = Arc::new(move |event: ProcessObservation| {
                if let ProcessObservation::Output {
                    stderr,
                    sequence,
                    text,
                } = event
                {
                    let mut state = crate::download::lock(&feed);
                    if let Ok(file) = fs::symlink_metadata(&selected_path)
                        && file.len() != state.0
                        && let Ok(selections) = read_selections(&selected_path)
                        && let Some(value) = selections.last()
                        && let Ok(proof) = identity::proof(&accepted_for_progress, value)
                        && proof.identity.canonical_key() == expected
                    {
                        state.1.update_selected(value);
                        state.0 = file.len();
                    }
                    if let Some(sample) =
                        state
                            .1
                            .push(stderr, sequence, &text, crate::download::progress::now_ms())
                    {
                        events(AdapterEvent::Progress(sample));
                    }
                    if state.1.take_encoder_failure() {
                        crate::download::encoding::encoder_failed(&encoding_key);
                    }
                }
            });
            if let Some(input) = &attempt_input { input.validate()?; }
            let transfer = invoke_input(context, args, transfer_input, Some(output), &mut engine_observation, InvocationPhase::Transfer, #[cfg(target_os = "macos")] Some(&metadata));
            if let Some(input) = &attempt_input { input.validate()?; }
            context.control.encoding_skip.close();
            let record = transfer?;
            phase = Phase::Validating;
            let final_path = parse_final_record(&record)?;
            let final_metadata = fs::symlink_metadata(&final_path).map_err(|e| e.to_string())?;
            if !crate::download::is_plain_file(&final_metadata) {
                return Err("E_MEDIA_UNVERIFIED: final path is not a regular non-reparse file".into());
            }
            let canonical_path = final_path.canonicalize().map_err(|e| e.to_string())?;
            let canonical_workspace = working.canonicalize().map_err(|e| e.to_string())?;
            let relative_path = canonical_path
                .strip_prefix(&canonical_workspace)
                .map_err(|_| "Final object escaped owned workspace")?
                .to_path_buf();
            let actual = read_metadata_file(&working.join(TRANSFER_INFO_FILE)).map_err(|error| {
                if error.starts_with("E_METADATA_") { error } else { format!("E_MEDIA_UNVERIFIED: native metadata unavailable: {error}") }
            })?;
            media_observation(context, "transfer-media.json", &actual);
            check_generic_object(accepted, &actual)?;
            let actual_proof =
                identity::transfer_proof(accepted, &metadata, &actual).map_err(|e| format!("E_IDENTITY: {e}"))?;
            if actual_proof.identity.canonical_key() != proof.identity.canonical_key()
                || !identity::consistent(&metadata, &actual) {
                return Err("E_IDENTITY: transfer differs from admitted object".into());
            }
            let selections = read_selections(&working.join(SELECTION_FILE));
            let selections = if private_input || attempt_input.is_some() { Some(selections?) } else { selections.ok() };
            if let Some(selections) = &selections {
                check_selection_identities(accepted, &metadata, selections)?;
            }
            if audio_only {
                context.emit(AdapterEvent::Finalizing);
                return audio::extract(context, &canonical_path, proof.identity);
            }
            let before = selections.as_ref().and_then(|rows| rows.last());
            let mut video = transfer_expectation(&actual, before, accepted.intent.quality)?;
            video.height_cap=accepted.quality_cap();
            check_output_quality(accepted,&actual)?;
            video.requires_audio |= selection::source_requires_audio(&metadata) || private_input && context.current_page.is_some_and(|page| page.source_audio == crate::download::current_page::SourceAudio::Required);
            apply_output(&mut video, &actual, context.control.encoding_skip.sent())?;
            let verification = if let Some(range) = accepted.intent.clip {
                if range.precise { video.codec = Some(crate::download::contract::VideoCodec::H264); }
                check_clip_source(&actual, range)?;
                check_clip_record(&actual, range)?;
                let source_duration = clip_source_duration(&actual);
                VerificationRequirements::Clip { video, range, source_duration }
            } else { VerificationRequirements::Video(video) };
            context.emit(AdapterEvent::Finalizing);
            Ok(ProducedArtifact {
                relative_path,
                identity: if private_input || context.authentication.is_some() { proof.identity } else { actual_proof.identity },
                kind: MediaKind::Video,
                verification,
            })
        })();
        result.map_err(|error: String| {
            if super::anonymous::Target::parse(&accepted.intent.url).is_none() { let _ = context.write_evidence("adapter-error.log", error.chars().take(65536).collect::<String>().as_bytes()); }
            if context.cancelled() {
                Failure::new(FailureCode::Cancelled, "cleanup")
            } else {
                let mut failure = if error == "E_AUDIO_MISSING" { crate::download::diagnostics::known(&error, "resolve") }
                else if matches!(error.as_str(),"E_QUALITY_UNAVAILABLE"|"E_QUALITY_MISMATCH"|"E_QUALITY_UNVERIFIED"){crate::download::diagnostics::known(&error,"verify")}else{diagnostics::classify(&phase, &error)};
                if accepted.exact_short_edge.is_some() && failure.code=="E_FORMAT_UNAVAILABLE" {failure=crate::download::diagnostics::known("E_QUALITY_UNAVAILABLE","resolve");}
                if failure.engine.is_none() { failure.engine = engine_observation; }
                failure
            }
        })
    }
    fn inspect(&self, request: &ExecutionRequest, context: &ExecutionContext<'_>) -> Result<crate::download::inspection::Inspection, Failure> {
        let accepted = &request.accepted;
        if accepted.pinterest_item.is_some() {
            return Err(crate::download::diagnostics::known("E_PAGE_SELECTION", "resolve"));
        }
        let mut engine_observation = None;
        let result = (|| {
            if context.cancelled() { return Err("Cancelled before extraction".into()); }
            if request.resume.is_some() || accepted.intent.clip.is_some() || matches!(accepted.object, Object::Gallery { .. }) {
                return Err("E_OBJECT_UNSUPPORTED: inspection requires one complete video".into());
            }
            context.emit(AdapterEvent::Resolving);
            let route = network::engine_route(&accepted.intent.url)
                .map_err(|e| format!("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: {e}"))?;
            check_generic_destination(accepted, &route)?;
            inspect_resolve(accepted, context, &route, &mut engine_observation)
        })();
        result.map_err(|error: String| {
            if context.cancelled() { Failure::new(FailureCode::Cancelled, "cleanup") }
            else {
                let mut failure = diagnostics::classify(&Phase::Resolving, &error);
                if failure.engine.is_none() { failure.engine = engine_observation; }
                failure
            }
        })
    }
}

fn inspect_resolve(accepted: &Accepted, context: &ExecutionContext<'_>, route: &network::Route, engine: &mut Option<EngineFailure>) -> Result<crate::download::inspection::Inspection, String> {
    let (identity,metadata)=resolve_for_inspection(accepted,context,route,engine)?;
    Ok(inspection_summary(identity,&metadata))
}
fn resolve_for_inspection(accepted: &Accepted, context: &ExecutionContext<'_>, route: &network::Route, engine: &mut Option<EngineFailure>) -> Result<(crate::download::request::Identity,Value), String> {
    let mut args = engine_args(context, route, accepted.intent.quality)?;
    let _quality=selection::prepare(&mut args,accepted,context.workspace(),"query")?;
    let input = official::resolve(&mut args, accepted, context.current_page)?;
    // Inspection keeps native output in memory only, even for anonymous attempts.
    let command = ManagedCommand { tool: "yt-dlp.exe", args, stdout_limit: METADATA_LIMIT, stderr_limit: 1024 * 1024, timeout: Some(std::time::Duration::from_secs(45)) };
    let outcome = context.run_engine(command, input, None, #[cfg(target_os = "macos")] InvocationPhase::Resolve, #[cfg(target_os = "macos")] None)?;
    *engine = Some(diagnostics::observe(&outcome, "resolve"));
    validate_engine_outcome(&outcome, "resolve").map_err(|error| official::resolve_error(accepted, error))?;
    if context.cancelled() { return Err("Cancelled after extraction".into()); }
    let metadata = parse_metadata(&outcome.stdout)?;
    check_generic_object(accepted, &metadata)?;
    let mut proof = identity::proof(accepted, &metadata).map_err(|e| format!("E_IDENTITY: {e}"))?;
    // Native titles are free-form and can echo secrets outside the CookieJar.
    proof.identity.title.clear();
    context.admit(&proof).map_err(|failure| format!("{}: {}", failure.code, failure.reason))?;
    let identity = context.public_identity(&proof.identity)?;
    if context.cancelled() { return Err("Cancelled after identity admission".into()); }
    Ok((identity,metadata))
}
pub(crate) fn quality_options(accepted:&Accepted,context:&ExecutionContext<'_>)->Result<(crate::download::quality::QualityOptions,std::time::Duration),String>{
    let default=accepted.intent.quality;let mut query=accepted.clone();query.intent.quality=crate::download::request::Quality::Highest;let accepted=&query;
    let route=network::engine_route(&accepted.intent.url).map_err(|_|"E_NETWORK_ENGINE_ROUTE_UNSUPPORTED")?;
    check_generic_destination(accepted,&route)?;
    let (identity,metadata)=resolve_for_inspection(accepted,context,&route,&mut None).map_err(|error| {
        let failure = diagnostics::classify(&Phase::Resolving, &error);
        if super::anonymous::Target::parse(&accepted.intent.url).is_some() && !context.cancelled()
            && official::gap(&failure) {
            "E_PAGE_RESOLVE_GAP".into()
        } else if failure.engine.is_some() { failure.code } else { error }
    })?;
    let (mut summary, lifetime) = quality_summary(default,&metadata);
    if matches!(accepted.object, Object::BilibiliShort { .. } | Object::Bilibili { .. }) {
        summary.work_binding = Some(identity.canonical_key());
    }
    Ok((summary, lifetime))
}
fn quality_summary(default:crate::download::request::Quality,metadata:&Value)->(crate::download::quality::QualityOptions,std::time::Duration){
    use crate::download::{quality::{QualityOptions,QualityLevel,media_size},current_page::SourceAudio};
    // yt-dlp emits formats in its native worst-to-best order using the same sort as transfer.
    let formats:Vec<_>=metadata["formats"].as_array().map(|rows|rows.iter().rev().collect()).unwrap_or_else(||vec![metadata]);
    let audio=formats.iter().copied().find(|row|row["vcodec"]=="none" && row["has_drm"]!=true && SourceAudio::codec(&row["acodec"])==SourceAudio::Required);
    let duration=metadata["duration"].as_f64().filter(|n|n.is_finite() && *n>0.);
    let bytes=|row:&Value|media_size(row,row["duration"].as_f64().or(duration),row["tbr"].as_f64().filter(|n|n.is_finite() && *n>0.).map(|n|n*1000.));
    let levels=formats.iter().copied().filter(|row|row["vcodec"]!="none" && row["has_drm"]!=true && row["_ameow_audio_viable"]!="no").filter_map(|row|{
        let separate=row["acodec"]=="none" && audio.is_some();
        let size=if separate {
            let track=audio.unwrap();
            if row["url"].as_str().is_some() && row["url"]!=track["url"] {bytes(row).and_then(|video|bytes(track).and_then(|audio|video.add(audio))).map(|mut total|{total.estimated=true;total})}else{None}
        }else if audio.is_some() && SourceAudio::codec(&row["acodec"])==SourceAudio::Unknown {None}else{bytes(row)};
        let codec=if separate{audio.unwrap()["acodec"].clone()}else{row["acodec"].clone()};
        QualityLevel::new(row["width"].as_u64(),row["height"].as_u64(),&codec,size)
    });
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let lifetime=formats.iter().filter_map(|row|row["expires_at_unix"].as_u64()).map(|expiry|std::time::Duration::from_secs(expiry.saturating_sub(now))).min().unwrap_or(std::time::Duration::from_secs(600));
    (QualityOptions::from_levels(default,levels),lifetime)
}

#[cfg(test)]
mod phase5_tests {
    use super::*;
    #[test]fn phase5_native_sizes_keep_muxed_single_and_require_complete_split_budget(){
        use crate::download::request::Quality;
        let video=serde_json::json!({"format_id":"video","width":1920,"height":1080,"vcodec":"avc1","acodec":"none","url":"https://example.com/video","filesize":100});
        let mut audio=serde_json::json!({"format_id":"audio","vcodec":"none","acodec":"aac","url":"https://example.com/audio","filesize_approx":10});
        let (summary,_)=quality_summary(Quality::Highest,&serde_json::json!({"formats":[audio,video]}));
        assert_eq!(summary.levels[0].size_bytes,Some(110));assert!(summary.levels[0].size_estimated);assert_eq!(summary.levels[0].audio,"aac");
        audio.as_object_mut().unwrap().remove("filesize_approx");
        let (summary,_)=quality_summary(Quality::Highest,&serde_json::json!({"formats":[audio,video]}));assert_eq!(summary.levels[0].size_bytes,None);
        let mut muxed=video.clone();muxed["acodec"]=serde_json::json!("aac");muxed["filesize"]=serde_json::json!(333);
        let (summary,_)=quality_summary(Quality::Highest,&serde_json::json!({"formats":[audio,video,muxed]}));
        assert_eq!(summary.levels.len(),1);assert_eq!(summary.levels[0].size_bytes,Some(333));assert!(!summary.levels[0].size_estimated);
        let mut unknown=muxed;unknown["acodec"]=Value::Null;
        let (summary,_)=quality_summary(Quality::Highest,&serde_json::json!({"formats":[audio,unknown]}));assert_eq!(summary.levels[0].size_bytes,None);
    }
}
fn inspection_summary(identity: crate::download::request::Identity, metadata: &Value) -> crate::download::inspection::Inspection {
    use crate::download::inspection::{Inspection, SelectedMedia, SizeSource, VideoCodec};
    let selected = selection::chosen(metadata).into_iter().take(8).map(|item| {
        let dimension = |key| item[key].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
        let video_codec = item["vcodec"].as_str().and_then(|value| selection::codec(value).ok()).and_then(|codec| match codec {
            crate::download::contract::VideoCodec::H264 => Some(VideoCodec::H264),
            crate::download::contract::VideoCodec::Hevc => Some(VideoCodec::Hevc),
            crate::download::contract::VideoCodec::Vp9 => Some(VideoCodec::Vp9),
            crate::download::contract::VideoCodec::Av1 => Some(VideoCodec::Av1),
            _ => None,
        });
        let audio_present = item["acodec"].as_str().and_then(|codec| match codec {
            "none" => Some(false),
            "" | "unknown" | "N/A" | "?" => None,
            _ => Some(true),
        });
        let size = |key| item[key].as_u64().filter(|n| *n > 0);
        let (bytes, size_source) = if let Some(size) = size("filesize") { (Some(size), Some(SizeSource::NativeFilesize)) }
            else if let Some(size) = size("filesize_approx") { (Some(size), Some(SizeSource::NativeEstimate)) }
            else { (None, None) };
        SelectedMedia { width: dimension("width"), height: dimension("height"), video_codec, audio_present, bytes, size_source }
    }).collect();
    Inspection { identity, duration_seconds: metadata["duration"].as_f64().filter(|n| n.is_finite() && *n > 0.), selected }
}

fn resolve_args(args: &mut Vec<String>, accepted: &Accepted) {
    generic_args(args, accepted, true);
    args.extend(["--dump-single-json".into(), "--skip-download".into(), "--".into(), accepted.intent.url.clone()]);
}

#[cfg(test)]
mod inspection_tests;
fn check_clip_source(value: &Value, range: crate::download::request::ClipRange) -> Result<(), String> {
    if value["is_live"] == true || matches!(value["live_status"].as_str(), Some("is_live" | "is_upcoming" | "post_live")) {
        return Err("E_OBJECT_UNSUPPORTED: clip requires a single on-demand video".into());
    }
    if clip_source_duration(value).is_some_and(|d| range.end_ms as f64 / 1000. > d + 0.001) {
        return Err("E_MEDIA_INVALID: clip extends beyond source duration".into());
    }
    Ok(())
}
fn clip_source_duration(value: &Value) -> Option<f64> {
    value["duration"].as_f64().filter(|d| d.is_finite() && *d > 0.)
}
fn check_clip_record(value: &Value, range: crate::download::request::ClipRange) -> Result<(), String> {
    for (name, expected) in [("section_start", range.start_ms), ("section_end", range.end_ms)] {
        if !value[name].as_f64().is_some_and(|t| t.is_finite() && (t * 1000. - expected as f64).abs() <= 1.) {
            return Err("E_MEDIA_UNVERIFIED: downloader did not attest the selected interval".into());
        }
    }
    Ok(())
}
fn media_observation(context: &ExecutionContext<'_>, name: &'static str, metadata: &Value) {
    // Only typed media measurements are durable for authenticated attempts. No wire
    // URLs, headers, titles, format tokens or free-form extractor strings are copied.
    let measurement = |value: &Value| {
        let codec = value["vcodec"].as_str().and_then(|s| selection::codec(s).ok()).and_then(|codec| match codec {
            crate::download::contract::VideoCodec::H264 => Some("h264"),
            crate::download::contract::VideoCodec::Hevc => Some("hevc"),
            crate::download::contract::VideoCodec::Vp9 => Some("vp9"),
            crate::download::contract::VideoCodec::Av1 => Some("av1"), _ => None,
        });
        serde_json::json!({"width":value["width"].as_u64(),"height":value["height"].as_u64(),"fps":value["fps"].as_f64(),"tbr":value["tbr"].as_f64(),"video_codec":codec,
            "audio_present":value["acodec"].as_str().is_some_and(|s| !matches!(s,""|"none"|"unknown"|"N/A"|"?"))})
    };
    let formats: Vec<_> = metadata["formats"].as_array().into_iter().flatten().take(128).map(&measurement).collect();
    let selected: Vec<_> = selection::chosen(metadata).into_iter().map(measurement).collect();
    context.media_observations.save(context.workspace(), name,
        serde_json::to_vec_pretty(&serde_json::json!({"formats":formats,"selected":selected})).ok());
}
fn transfer_expectation(actual: &Value, before: Option<&Value>, quality: crate::download::request::Quality) -> Result<VideoExpectation, String> {
    let mut video = selection::expectation(actual, quality);
    if let Some(before) = before {
        if !identity::consistent(before, actual) { return Err("E_IDENTITY: contradictory native object records".into()); }
        let observed = selection::expectation(before, quality);
        if !selection::consistent(&observed, &video) { return Err("E_MEDIA_INVALID: contradictory native selected media observations".into()); }
        video.height = video.height.or(observed.height);
        if video.codec.is_none() || matches!(video.codec, Some(crate::download::contract::VideoCodec::Other(_))) { video.codec = observed.codec.or(video.codec); }
        video.requires_audio |= observed.requires_audio;
    }
    Ok(video)
}
fn apply_output(video: &mut VideoExpectation, actual: &Value, requested: Option<u64>) -> Result<(), String> {
    let mut output = output_expectation(actual)?;
    let facts = &actual["_ameow_output"];
    if let Some(receipt) = facts.get("skipped_encoding") {
        let invalid = || "E_MEDIA_UNVERIFIED: invalid original-track receipt".to_string();
        if output.compatible_mp4 || requested.is_none()
            || receipt.as_str().and_then(|s| s.parse::<u64>().ok()) != requested {
            return Err(invalid());
        }
        let codec = |v: &Value| v.as_str().filter(|s| !matches!(*s, "" | "unknown" | "none"))
            .map(str::to_owned).ok_or_else(invalid);
        let audio = facts["audio_codecs"].as_array()
            .filter(|a| a.len() == output.audio_channels.len()).ok_or_else(invalid)?;
        output.original = Some(crate::download::contract::OriginalTracks {
            container: facts["container"].as_str().filter(|s| matches!(*s, "mp4" | "mkv"))
                .ok_or_else(invalid)?.into(),
            video_codec: codec(&facts["video_codec"])?,
            audio_codecs: audio.iter().map(codec).collect::<Result<_, _>>()?,
            duration: facts["duration"].as_f64().filter(|d| d.is_finite() && *d > 0.).ok_or_else(invalid)?,
        });
    } else if output.compatible_mp4 {
        // This decision follows the owned-file probe, not the extractor's codec hint.
        video.codec = Some(match actual["_ameow_output"]["video_codec"].as_str() {
            Some("h264") => crate::download::contract::VideoCodec::H264,
            Some("hevc") => crate::download::contract::VideoCodec::Hevc,
            _ => return Err("E_MEDIA_UNVERIFIED: missing compatible video codec".into()),
        });
    }
    if video.height.is_some_and(|height| height != output.height) {
        return Err("E_MEDIA_INVALID: output policy differs from selected dimensions".into());
    }
    // Check selection in encoded coordinates before FFmpeg consumes the display matrix.
    if facts["autorotate"] == true && output.compatible_mp4 {
        if matches!(output.rotation, 90 | 270) {
            std::mem::swap(&mut output.width, &mut output.height);
        }
        output.rotation = 0;
        video.height = Some(output.height);
    }
    video.output = Some(output);
    Ok(())
}
fn output_expectation(actual: &Value) -> Result<crate::download::contract::VideoOutputExpectation, String> {
    use crate::download::contract::VideoOutputExpectation;
    let value = &actual["_ameow_output"];
    let missing = || "E_MEDIA_UNVERIFIED: output policy facts missing/invalid".to_string();
    let dimension = |key: &str| value[key].as_u64().filter(|n| *n > 0).ok_or_else(missing);
    let audio = value["audio_channels"].as_array().filter(|items| items.len() <= 64).ok_or_else(missing)?;
    let audio_channels = audio.iter().map(|v| v.as_u64().filter(|n| *n > 0 && *n <= 64).ok_or_else(missing))
        .collect::<Result<Vec<_>, _>>()?;
    let source_video = selection::chosen(actual).into_iter().find(|v| v["vcodec"].as_str().is_some_and(|c| c != "none"));
    let width = dimension("width")?;
    let height = dimension("height")?;
    if source_video.is_some_and(|v| v["width"].as_u64().is_some_and(|n| n > 0 && n != width)
        || v["height"].as_u64().is_some_and(|n| n > 0 && n != height)) {
        return Err("E_MEDIA_INVALID: output policy differs from selected dimensions".into());
    }
    let fps = value["fps"].as_f64().filter(|n| n.is_finite() && *n > 0.);
    let rotation = value.get("rotation").map_or(Some(0), Value::as_i64).ok_or_else(missing)?.rem_euclid(360);
    let auxiliary = match value.get("auxiliary") {
        None => Vec::new(),
        Some(items) => serde_json::from_value(items.clone()).map_err(|_| missing())?,
    };
    Ok(VideoOutputExpectation { rotation, auxiliary, original: None, compatible_mp4: value["compatible_mp4"].as_bool().ok_or_else(missing)?, width, height, fps, audio_channels })
}
fn check_output_quality(accepted:&Accepted,actual:&Value)->Result<(),String>{
    let measured=&actual["_ameow_output"];
    accepted.check_quality(measured["width"].as_u64(),measured["height"].as_u64())
}
fn check_selection_identities(accepted: &Accepted, resolved: &Value, selections: &[Value]) -> Result<(), String> {
    let expected = identity::proof(accepted, resolved).map_err(|error| format!("E_IDENTITY: {error}"))?.identity.canonical_key();
    for selected in selections {
        check_generic_object(accepted, selected)?;
        let proof = identity::transfer_proof(accepted, resolved, selected).map_err(|error| format!("E_IDENTITY: {error}"))?;
        if proof.identity.canonical_key() != expected || !identity::consistent(resolved, selected) {
            return Err("E_IDENTITY: native selection differs from admitted object".into());
        }
    }
    Ok(())
}
pub(crate) fn indexed_x_video(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if u.scheme() != "https" || !matches!(u.host_str(), Some("x.com" | "twitter.com"))
        || u.port().is_some() || !u.username().is_empty() || u.password().is_some()
        || u.query().is_some() || u.fragment().is_some() { return false; }
    let parts = u.path().split('/').collect::<Vec<_>>();
    let ["", user, "status", id, "video", "1" | "2" | "3" | "4"] = parts.as_slice() else { return false };
    (1..=15).contains(&user.len()) && user.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !id.starts_with('0') && id.bytes().all(|c| c.is_ascii_digit()) && id.parse::<u64>().is_ok()
}
fn generic_args(args: &mut Vec<String>, accepted: &Accepted, resolving: bool) {
    let Object::Generic { url } = &accepted.object else { return };
    // TwitterIE honors /video/N only in single-video mode. Keep engine_args'
    // --no-playlist for this explicit choice; still reject any collection result.
    if indexed_x_video(url) { return; }
    // Expose collections instead of letting --no-playlist silently select one item.
    args.retain(|arg| arg != "--no-playlist");
    args.extend(["--yes-playlist".into(), "--playlist-end".into(), "2".into()]);
    if resolving { args.push("--flat-playlist".into()); }
}
fn check_generic_object(accepted: &Accepted, value: &Value) -> Result<(), String> {
    if matches!(accepted.object, Object::Generic { .. })
        && identity::is_collection(value)
    {
        return Err("E_OBJECT_UNSUPPORTED: a complete single object could not be established".into());
    }
    Ok(())
}
pub(super) fn check_generic_destination(accepted: &Accepted, route: &network::Route) -> Result<(), String> {
    let Object::Generic { url } = &accepted.object else { return Ok(()); };
    let url = crate::download::request::validate_public_url(url)
        .map_err(|_| "E_URL_UNSAFE: destination is not a public HTTP(S) URL")?;
    let addresses = match url.host().ok_or("E_URL_UNSAFE: missing host")? {
        url::Host::Ipv4(ip) => vec![ip.into()],
        url::Host::Ipv6(ip) => vec![ip.into()],
        url::Host::Domain(_) if matches!(route, network::Route::Proxy(_)) => return Ok(()),
        url::Host::Domain(host) => public_destination_addresses(host, url.port_or_known_default().ok_or("E_URL_UNSAFE: missing port")?)?,
    };
    check_public_addresses(&addresses)
}
fn public_destination_addresses(host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, String> {
    #[cfg(test)]
    if let Some(result) = network::test_support::lookup(host) { return result; }
    (host, port).to_socket_addrs()
        .map_err(|_| "E_NETWORK_TEMPORARY: destination lookup failed".to_owned())
        .map(|addresses| addresses.map(|address| address.ip()).collect())
}
fn check_public_addresses(addresses: &[std::net::IpAddr]) -> Result<(), String> {
    if addresses.is_empty() || addresses.iter().any(|ip| !crate::download::request::is_public_ip(*ip)) {
        return Err("E_URL_UNSAFE: destination resolved to a non-public address".into());
    }
    Ok(())
}
pub(crate) fn engine_args(
    context: &ExecutionContext<'_>,
    route: &network::Route,
    quality: crate::download::request::Quality,
) -> Result<Vec<String>, String> {
    let mut args = vec![
        "--ignore-config".into(),
        "--no-plugin-dirs".into(),
        "--no-js-runtimes".into(),
        "--cache-dir".into(),
        context
            .workspace()
            .join("engine-cache")
            .display()
            .to_string(),
        "--no-playlist".into(),
        "--proxy".into(),
        route.cli(),
        "--abort-on-unavailable-fragments".into(),
        "--format".into(),
        selection::expression(quality).into(),
        "--format-sort".into(),
        match quality {crate::download::request::Quality::Highest=>"res,hasaud,+vcodec:avc",crate::download::request::Quality::Balanced=>"res:1080,hasaud,+vcodec:avc",crate::download::request::Quality::Saver=>"res:480,hasaud,+vcodec:avc"}.into(),
        "--format-sort-force".into(),
    ];
    if let Some(deno) = context.optional_tool("deno.exe")? {
        args.extend(["--js-runtimes".into(), format!("deno:{}", deno.display())]);
    }
    if context.requirements.contains("ffmpeg.exe") {
        args.extend(["--ffmpeg-location".into(), context.tool("ffmpeg.exe")?.parent()
            .ok_or("Runtime parent missing")?.display().to_string()]);
    }
    if let Some(auth) = context.authentication { args.extend(auth.arguments()); }
    else { args.push("--verbose".into()); }
    Ok(args)
}
#[cfg(all(feature = "app-update-fixture", debug_assertions))]
fn append_fixture_tls(args: &mut Vec<String>, input: &str, route: &network::Route, fixture: &[String]) {
    if fixture.iter().any(|a| a == "--app-update-fixture-media-tls")
        && network::fixture_media_route(input, fixture).as_ref() == Some(route) {
        args.push("--no-check-certificates".into());
        if let Some(input) = args.iter_mut().find(|a| a.starts_with("ffmpeg_i:")) { input.push_str(" -tls_verify 0"); }
        else { args.extend(["--downloader-args".into(), "ffmpeg_i:-tls_verify 0".into()]); }
    }
}
#[cfg(all(test, feature = "app-update-fixture", debug_assertions))]
mod clip_tls_fixture_tests {
    use super::*;
    #[test]
    fn clip_tls_fixture_requires_fixed_target_and_exact_owned_port() {
        let root = tempfile::tempdir().unwrap();
        let fixture = vec!["--app-update-fixture-dir".into(), root.path().display().to_string(),
            "--app-update-fixture-media-port".into(), "54321".into(), "--app-update-fixture-media-tls".into()];
        let route = network::Route::Proxy("http://127.0.0.1:54321".into());
        let mut positive = Vec::new(); append_fixture_tls(&mut positive, "https://example.com/ameow-issue33-1.mp4", &route, &fixture);
        assert!(positive.iter().any(|s| s == "--no-check-certificates"));
        let mut clip = vec!["--downloader-args".into(), "ffmpeg_i:-seekable 1 -xerror".into()];
        append_fixture_tls(&mut clip, "https://example.com/ameow-issue33-1.mp4", &route, &fixture);
        assert!(clip.iter().any(|a| a == "ffmpeg_i:-seekable 1 -xerror -tls_verify 0"));
        for (url, route) in [("https://example.org/media", route), ("https://example.com/ameow-issue33-1.mp4", network::Route::Proxy("http://127.0.0.1:54322".into()))] {
            let mut args = Vec::new(); append_fixture_tls(&mut args, url, &route, &fixture);
            assert!(args.is_empty(), "non-fixture URL or mismatched proxy must keep normal TLS validation");
        }
    }
}
fn invoke(
    context: &ExecutionContext<'_>, args: Vec<String>,
    output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
    engine: &mut Option<EngineFailure>, invocation: InvocationPhase,
    #[cfg(target_os = "macos")] resolution: Option<&Value>,
) -> Result<Vec<u8>, String> {
    invoke_input(context, args, None, output, engine, invocation, #[cfg(target_os = "macos")] resolution)
}
fn invoke_input(
    context: &ExecutionContext<'_>,
    args: Vec<String>,
    input: Option<SensitiveBytes>,
    output: Option<Arc<dyn Fn(ProcessObservation) + Send + Sync>>,
    engine: &mut Option<EngineFailure>,
    invocation: InvocationPhase,
    #[cfg(target_os = "macos")] resolution: Option<&Value>,
) -> Result<Vec<u8>, String> {
    let label = invocation.label();
    let working = context.workspace();
    let argv = serde_json::to_vec_pretty(&args).map_err(|e| e.to_string())
        .and_then(|bytes| fs::write(working.join(format!("{label}-argv.json")), bytes).map_err(|e| e.to_string()));
    if argv.is_err() { diagnostic_unavailable(context, label); }
    let command = ManagedCommand {
        tool: "yt-dlp.exe",
        args,
        stdout_limit: if label == "resolve" {
            METADATA_LIMIT
        } else {
            4 * 1024 * 1024
        },
        stderr_limit: 1024 * 1024,
        timeout: None,
    };
    let private = input.is_some();
    let outcome = context.run_engine(command, input, output, #[cfg(target_os = "macos")] invocation, #[cfg(target_os = "macos")] resolution)?;
    *engine = Some(diagnostics::observe(&outcome, label));
    finish_record(context, outcome, label, private)
}
fn diagnostic_unavailable(context: &ExecutionContext<'_>, label: &str) {
    let name = if label == "resolve" { "resolve-diagnostics" } else { "transfer-diagnostics" };
    context.media_observations.save(context.workspace(), name, None);
}
#[cfg(test)]
fn finish_invocation(
    context: &ExecutionContext<'_>,
    outcome: process_supervisor::ProcessOutcome,
    label: &str,
) -> Result<Vec<u8>, String> {
    finish_record(context, outcome, label, false)
}
fn finish_record(context: &ExecutionContext<'_>, outcome: process_supervisor::ProcessOutcome, label: &str, private: bool) -> Result<Vec<u8>, String> {
    let working = context.workspace();
    let stdout = context.write_evidence(&format!("{label}-stdout.log"), if private { &[] } else { &outcome.stdout });
    let stderr = context.write_evidence(&format!("{label}-stderr.log"), if private { &[] } else { &outcome.stderr });
    let settlement = fs::write(
        working.join(format!("{label}-settlement.txt")),
        format!("exit_code: {}\nobserved_at_ms: {}\n{:?}", outcome.exit_code, crate::download::progress::now_ms(), outcome.facts),
    );
    if stdout.is_err() || stderr.is_err() || settlement.is_err() { diagnostic_unavailable(context, label); }
    validate_engine_outcome(&outcome, label)?;
    if label == "transfer" {
        let mut bytes = Vec::new();
        File::open(working.join("final-object.txt"))
            .map_err(|_| "Transfer final object record missing")?
            .take(4097)
            .read_to_end(&mut bytes)
            .map_err(|_| "Transfer final record unreadable")?;
        parse_final_record(&bytes)?;
        Ok(bytes)
    } else {
        Ok(outcome.stdout)
    }
}
fn read_metadata_file(path: &Path) -> Result<Value, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !super::super::is_plain_file(&meta) {
        return Err("Metadata is not a regular non-reparse owned file".into());
    }
    if meta.len() > METADATA_LIMIT as u64 {
        return Err("E_METADATA_TOO_LARGE: native metadata file exceeds bound".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(METADATA_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    parse_metadata(&bytes)
}
#[cfg(test)]
fn read_selection(path: &Path) -> Result<Value, String> {
    read_selections(path)?.pop().ok_or_else(|| "Selection marker missing".into())
}
fn read_selections(path: &Path) -> Result<Vec<Value>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !super::super::is_plain_file(&meta) || meta.len() > METADATA_LIMIT as u64
    {
        return Err("Native selection record type/bound".into());
    }
    let mut bytes = Vec::new();
    crate::download::runtime::open_identity_file(path)
        .map_err(|e| e.to_string())?
        .take(METADATA_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if !bytes.ends_with(b"\n") || bytes.len() > METADATA_LIMIT {
        return Err("Incomplete or oversized native selection observation".into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Selection UTF8")?;
    let mut selections = Vec::new();
    for line in text.lines() {
        if selections.len() == 2 { return Err("Too many native selection observations".into()); }
        let record = line.strip_prefix(SELECTION_PREFIX).ok_or("Selection marker missing")?;
        let mut metadata = parse_metadata(record.as_bytes())?;
        // Native traversal yields [] for a single stream; its root remains the selection.
        if let Some(selected) = metadata.as_object_mut().and_then(|o| o.remove("_ameow_selected_formats"))
            && selected.as_array().is_some_and(|streams| !streams.is_empty()) {
            metadata["requested_formats"] = selected;
        }
        selections.push(metadata);
    }
    if selections.is_empty() { return Err("Selection marker missing".into()); }
    Ok(selections)
}
pub(crate) fn parse_final_record(bytes: &[u8]) -> Result<PathBuf, String> {
    if bytes.len() > 4096 {
        return Err("Transfer final object record exceeds bound".into());
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| "Transfer final object record invalid UTF-8")?;
    let mut lines = text.lines();
    let record = lines
        .next()
        .and_then(|line| line.strip_prefix("AMEOW_FINAL="))
        .ok_or("Transfer final object record invalid")?;
    if lines.next().is_some() {
        return Err("Transfer did not report exactly one final object".into());
    }
    serde_json::from_str(record).map_err(|_| "Transfer final object path invalid JSON".into())
}
fn parse_metadata(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > process_supervisor::MAX_STDOUT_CAPTURE {
        return Err("E_METADATA_TOO_LARGE: complete metadata capture exceeded bound".into());
    }
    serde_json::from_slice(bytes)
        .map_err(|_| "E_METADATA_INVALID_JSON: complete output is invalid JSON".into())
}
pub(crate) fn validate_engine_outcome(
    outcome: &process_supervisor::ProcessOutcome,
    label: &str,
) -> Result<(), String> {
    if !outcome.facts.resources_releasable() {
        return Err("Engine resources were not verifiably settled".into());
    }
    if outcome.exit_code != 0 {
        return Err(format!(
            "{label} engine exit {}: {}",
            outcome.exit_code,
            diagnostics::engine_stderr(&outcome.stderr, outcome.facts.stderr_truncated)
        ));
    }
    // Transfer progress is optional. Its stdout prefix cannot decide success: the bounded
    // final-object record is checked independently after settlement, then identity/media verify.
    if outcome.facts.stdout_truncated && label != "transfer" {
        return Err(if label == "resolve" {
            "E_METADATA_TOO_LARGE: complete metadata capture exceeded bound".into()
        } else {
            "E_ENGINE_OUTPUT_LIMIT: complete engine output capture exceeded bound".into()
        });
    }
    Ok(())
}

#[cfg(test)]
mod protocol_regressions {
use super::*;
use crate::download::{request::{self, Accepted, DownloadIntent}};
    #[cfg(windows)]
    #[test]
    fn optional_js_recipe_keeps_quality_selector_and_has_no_ambient_runtime() -> Result<(), String> {
        use crate::download::{runtime::{RuntimeManager, TrustedRuntimeRequirements}, process_supervisor::Control};
        let root = tempfile::tempdir().unwrap();
        let control = Control::default();
        let requirements = TrustedRuntimeRequirements::empty();
        let base = RuntimeManager::new(root.path().join("base")).prepare(&requirements, &control, Arc::new(|_| {}), |_| {})?;
        let make = |lease, quality| {
            let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4, media_observations: &Default::default(), authentication: None, workspace: root.path(), lease,
                requirements: &requirements, control: &control, observer: Arc::new(|_| {}), admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}) };
            assert!(context.optional_tool("system-node.exe").is_err());
            engine_args(&context, &network::Route::Direct, quality)
        };
        let disabled = make(base.as_ref(), request::Quality::Highest)?;
        assert!(disabled.iter().any(|arg| arg == "--no-js-runtimes"));
        assert!(!disabled.iter().any(|arg| arg == "--js-runtimes"));
        assert!(!disabled.iter().any(|arg| arg == "--ffmpeg-location"));
        let deno = RuntimeManager::fixture_lease(&root.path().join("deno-runtime"), &["deno.exe"]);
        let enabled = crate::download::runtime::RuntimeLease::with_optional(base.clone(), vec![deno]);
        let trusted = make(enabled.as_ref(), request::Quality::Highest)?;
        assert!(trusted.windows(2).any(|args| args[0] == "--js-runtimes" && args[1].starts_with("deno:")));
        let format = |args: &[String]| args.windows(2).find(|args| args[0] == "--format").unwrap()[1].clone();
        assert_eq!(format(&disabled), format(&trusted));
        assert_eq!(format(&trusted), selection::expression(request::Quality::Highest));
        Ok(())
    }
    #[test]
    fn diagnostic_write_failures_preserve_engine_results_and_required_records() {
        use crate::download::{process_supervisor::{Control, ProcessOutcome, SettlementFacts}, runtime::RuntimeManager};
        let root = tempfile::tempdir().unwrap();
        let control = Control::default();
        let requirements = TrustedRuntimeRequirements::empty();
        let lease = RuntimeManager::new(root.path().join("runtime"))
            .prepare(&requirements, &control, Arc::new(|_| {}), |_| {}).unwrap();
        for label in ["resolve", "transfer"] {
            for fault in ["stdout.log", "stderr.log", "settlement.txt"] {
                let work = root.path().join(format!("{label}-{fault}"));
                fs::create_dir(&work).unwrap();
                fs::create_dir(work.join(format!("{label}-{fault}"))).unwrap();
                fs::write(work.join("final-object.txt"), b"AMEOW_FINAL=\"media.mkv\"\n").unwrap();
                let observations = crate::download::media_observation::Observations::default();
                let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4,
                    media_observations: &observations, authentication: None, workspace: &work,
                    lease: &lease, requirements: &requirements, control: &control,
                    observer: Arc::new(|_| {}), admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}),
                };
                let outcome = |exit_code, settled| ProcessOutcome {
                    exit_code, stdout: b"{\"id\":\"fixture\"}".to_vec(), stderr: b"synthetic-private-detail".to_vec(),
                    facts: SettlementFacts { root_waited: settled, job_active_zero: true,
                        stdout_reader_joined: true, stderr_reader_joined: true,
                        callback_consumer_joined: true, ..Default::default() },
                };
                let bytes = finish_invocation(&context, outcome(0, true), label).unwrap();
                if label == "resolve" {
                    assert_eq!(parse_metadata(&bytes).unwrap()["id"], "fixture");
                } else {
                    assert_eq!(parse_final_record(&bytes).unwrap(), PathBuf::from("media.mkv"));
                }
                assert_eq!(observations.summary(), format!("\nmedia_observation phase={label} status=unavailable\n"));
                let error = finish_invocation(&context, outcome(7, true), label).unwrap_err();
                assert!(error.starts_with(&format!("{label} engine exit 7:")), "{error}");
                assert_eq!(finish_invocation(&context, outcome(0, false), label).unwrap_err(),
                    "Engine resources were not verifiably settled");
                if label == "transfer" {
                    fs::write(work.join("final-object.txt"), b"invalid").unwrap();
                    assert!(finish_invocation(&context, outcome(0, true), label).unwrap_err().contains("final object record invalid"));
                    fs::remove_file(work.join("final-object.txt")).unwrap();
                    assert_eq!(finish_invocation(&context, outcome(0, true), label).unwrap_err(),
                        "Transfer final object record missing");
                }
            }
        }
    }
    #[test]
    fn closed_final_record_bounds_and_no_progress_are_independent_of_optional_stdout() {
        let outcome = process_supervisor::ProcessOutcome {
            exit_code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
            facts: process_supervisor::SettlementFacts {
                root_waited: true,
                job_active_zero: true,
                stdout_reader_joined: true,
                stderr_reader_joined: true,
                callback_consumer_joined: true,
                ..Default::default()
            },
        };
        validate_engine_outcome(&outcome, "transfer").unwrap();
        assert_eq!(
            parse_final_record(b"AMEOW_FINAL=\"media.mkv\"\n").unwrap(),
            PathBuf::from("media.mkv")
        );
        for record in [
            b"".as_slice(),
            b"AMEOW_FINAL=invalid\n",
            b"AMEOW_FINAL=\"media.mkv\"\nAMEOW_FINAL=\"other.mkv\"\n",
            b"unmarked\n",
            b"AMEOW_FINAL=\"partial\n",
        ] {
            assert!(parse_final_record(record).is_err());
        }
        assert!(parse_final_record(&vec![b'x'; 4097]).is_err());
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("final-object.txt");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&record)
            .unwrap();
        fs::write(&record, b"sentinel").unwrap();
        assert!(
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&record)
                .is_err()
        );
        assert_eq!(fs::read(&record).unwrap(), b"sentinel");
    }
    #[test]
    fn metadata_regressions_large_complete_identity_selection_and_bounded_archive()
    -> Result<(), String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let working = root.path().join("working");
        fs::create_dir(&working).map_err(|e| e.to_string())?;
        let mut metadata = serde_json::json!({"id":"jNQXAC9IVRw","extractor_key":"Youtube","title":"public","requested_formats":[{"format_id":"v","height":1080,"vcodec":"avc1","acodec":"aac","url":"https://cdn.example/video","protocol":"https"}]});
        metadata["bounded_fixture_padding"] = Value::String("x".repeat(12 * 1024 * 1024));
        let bytes = serde_json::to_vec(&metadata).map_err(|e| e.to_string())?;
        assert!(bytes.len() > 4 * 1024 * 1024);
        let parsed = parse_metadata(&bytes)?;
        let accepted = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://youtu.be/jNQXAC9IVRw".into(),
            quality: request::Quality::Balanced,
            output_dir: root.path().into(),
        })?;
        assert_eq!(identity::attest(&accepted, &parsed)?.id, "jNQXAC9IVRw");
        assert_eq!(
            selection::expectation(&parsed, request::Quality::Balanced).height,
            Some(1080)
        );
        fs::write(working.join("resolve-stdout.log"), &bytes).map_err(|e| e.to_string())?;
        let archived = crate::download::preserve_diagnostics(root.path(), &working, 1, EVIDENCE, &Default::default())?;
        assert!(!archived.join("resolve-stdout.log").exists());
        let overflow = vec![b'x'; process_supervisor::MAX_STDOUT_CAPTURE + 1];
        let failure = parse_metadata(&overflow).unwrap_err();
        assert!(failure.starts_with("E_METADATA_TOO_LARGE:"));
        fs::write(working.join("resolve-stdout.log"), overflow).map_err(|e| e.to_string())?;
        fs::write(working.join("resolve-settlement.txt"), vec![b'x'; 65537]).map_err(|e| e.to_string())?;
        fs::write(working.join("attempt-error.log"), &failure).map_err(|e| e.to_string())?;
        let archived = crate::download::preserve_diagnostics(root.path(), &working, 2, EVIDENCE, &Default::default())?;
        assert!(!archived.join("resolve-stdout.log").exists());
        assert!(!archived.join("resolve-stdout.log.omitted.txt").exists());
        assert!(archived.join("resolve-settlement.txt.omitted.txt").is_file());
        assert_eq!(
            fs::read_to_string(archived.join("attempt-error.log")).map_err(|e| e.to_string())?,
            failure
        );
        assert!(
            parse_metadata(b"{invalid but complete}")
                .unwrap_err()
                .starts_with("E_METADATA_INVALID_JSON:")
        );
        Ok(())
    }
    #[test]
    fn metadata_regressions_exit_zero_overflow_invalid_and_nonzero_remain_distinct() {
        let mut outcome = process_supervisor::ProcessOutcome {
            exit_code: 0,
            stdout: b"{}".to_vec(),
            stderr: Vec::new(),
            facts: process_supervisor::SettlementFacts {
                root_waited: true,
                job_active_zero: true,
                stdout_reader_joined: true,
                stderr_reader_joined: true,
                callback_consumer_joined: true,
                stdout_truncated: true,
                ..Default::default()
            },
        };
        assert_eq!(
            diagnostics::classify(
                &Phase::Resolving,
                &validate_engine_outcome(&outcome, "resolve").unwrap_err()
            )
            .code,
            "E_METADATA_TOO_LARGE"
        );
        outcome.exit_code = 1;
        outcome.stderr = b"ERROR: unknown engine failure".to_vec();
        assert_eq!(
            diagnostics::classify(
                &Phase::Resolving,
                &validate_engine_outcome(&outcome, "resolve").unwrap_err()
            )
            .code,
            "E_ENGINE_FAILED"
        );
        outcome.stderr = b"ERROR: HTTP Error 403: Forbidden".to_vec();
        let forbidden = diagnostics::classify(
            &Phase::Downloading,
            &validate_engine_outcome(&outcome, "transfer").unwrap_err(),
        );
        assert_eq!(forbidden.code, "E_HTTP_FORBIDDEN");
        outcome.exit_code = 0;
        outcome.facts.stdout_truncated = false;
        assert!(validate_engine_outcome(&outcome, "resolve").is_ok());
    }
}

#[cfg(test)]
mod selection_record_tests;
#[cfg(all(test, windows))]
mod compatible_mp4_tests;
#[cfg(all(test, windows))]
pub(in crate::download) mod route_tests;

#[cfg(test)]
mod generic_tests {
    use super::*;
    use crate::download::request::{DownloadIntent, Quality};
    use serde_json::json;
    fn accepted(url: &str) -> Accepted {
        Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: url.into(), quality: Quality::Balanced, output_dir: std::env::temp_dir() }).unwrap()
    }
    #[test]
    fn optional_before_dl_can_be_missing_or_sparse_while_known_contradictions_fail() {
        let actual = json!({"id":"one","height":null,"vcodec":"unknown","acodec":null});
        for before in [None, Some(json!({})), Some(json!({"height":null,"acodec":"unknown"}))] {
            let selected = transfer_expectation(&actual, before.as_ref(), Quality::Balanced).unwrap();
            assert_eq!(selected.height, None); assert_eq!(selected.codec, None); assert!(!selected.requires_audio);
        }
        let before = json!({"id":"one","height":720,"vcodec":"avc1","acodec":"aac"});
        let selected = transfer_expectation(&actual, Some(&before), Quality::Balanced).unwrap();
        assert_eq!(selected.height, Some(720)); assert!(selected.requires_audio);
        assert_eq!(selected.codec, Some(crate::download::contract::VideoCodec::H264));
        assert!(transfer_expectation(&json!({"id":"other"}), Some(&before), Quality::Balanced).unwrap_err().starts_with("E_IDENTITY:"));
        assert!(transfer_expectation(&json!({"height":480,"vcodec":"h264"}), Some(&before), Quality::Balanced).unwrap_err().starts_with("E_MEDIA_INVALID:"));
    }
    #[test]
    fn x_video_index_survives_resolve_and_transfer_without_relaxing_collection_checks() {
        for host in ["x.com", "twitter.com"] {
            let url = format!("https://{host}/example/status/1600649710662213632/video/2");
            let item = accepted(&url);
            let mut resolve = vec!["--no-playlist".into()];
            resolve_args(&mut resolve, &item);
            assert_eq!(resolve.last(), Some(&url));
            assert!(resolve.iter().any(|s| s == "--no-playlist"));
            assert!(!resolve.iter().any(|s| s == "--yes-playlist" || s == "--flat-playlist"));
            let mut transfer = vec!["--no-playlist".into()];
            generic_args(&mut transfer, &item, false);
            assert_eq!(transfer, ["--no-playlist"]);
            assert!(check_generic_object(&item, &json!({"entries":[{},{}]})).is_err());
        }
        for url in ["https://x.com/a/status/42", "https://x.com/a/status/42/video/0", "https://x.com/a/status/42/video/5", "https://x.com/a/status/42/video/2?x=1", "https://x.com.evil/a/status/42/video/2", "https://x.com/a/status/42/photo/1"] {
            let mut args = vec!["--no-playlist".into()];
            generic_args(&mut args, &accepted(url), true);
            assert!(args.iter().any(|s| s == "--yes-playlist"), "{url}");
        }
    }
    #[test]
    fn generic_exposes_bounded_collections_and_rejects_even_one_or_empty_entry() {
        let a = accepted("https://example.com/work");
        let mut args = vec!["--no-playlist".into(), "--ignore-config".into()];
        generic_args(&mut args, &a, true);
        assert!(!args.iter().any(|arg| arg == "--no-playlist"));
        assert!(args.windows(3).any(|w| w == ["--yes-playlist", "--playlist-end", "2"]));
        assert!(args.iter().any(|arg| arg == "--flat-playlist"));
        for v in [json!({"entries":[]}), json!({"entries":[{"id":"one"}]}), json!({"_type":"playlist"})] {
            let error = check_generic_object(&a, &v).unwrap_err();
            assert_eq!(diagnostics::classify(&Phase::Resolving, &error).code, "E_OBJECT_UNSUPPORTED");
        }
        assert!(check_generic_object(&a, &json!({"_type":"video","playlist_id":null})).is_ok());
        for v in [json!({}), json!({"_type":null}), json!({"playlist_index":null}), json!({"entries":null})] {
            assert!(check_generic_object(&a, &v).is_ok());
            assert!(identity::attest(&a, &v).is_ok());
        }
        let known = accepted("https://youtu.be/jNQXAC9IVRw");
        let mut known_args = vec!["--no-playlist".into()];
        generic_args(&mut known_args, &known, true);
        assert_eq!(known_args, ["--no-playlist"]);
    }
    #[test]
    fn generic_destination_rejects_empty_private_and_mixed_dns_answers() {
        for addresses in [vec![], vec!["127.0.0.1"], vec!["8.8.8.8", "192.168.1.1"], vec!["::1"], vec!["2001:db8::1"]] {
            let ips: Vec<_> = addresses.iter().map(|a| a.parse().unwrap()).collect();
            assert!(check_public_addresses(&ips).is_err());
        }
        assert!(check_public_addresses(&["8.8.8.8".parse().unwrap(), "2606:4700:4700::1111".parse().unwrap()]).is_ok());
        assert!(check_generic_destination(&accepted("https://[2606:4700:4700::1111]/work"), &network::Route::Direct).is_ok());
    }
    #[test]
    fn proxy_destination_keeps_lexical_and_literal_address_boundaries() {
        for route in [network::Route::Direct, network::Route::Proxy("http://127.0.0.1:7897".into())] {
            let (_, policy) = network::test_support::with_policy(vec![], Err("unexpected lookup".into()), || {
                for url in [
                    "file:///private/file.mp4", "https://user:pass@example.com/video",
                    "http://localhost/video", "http://printer/video", "http://example.local/video",
                    "http://example.internal/video", "http://example.lan/video", "http://example.home/video",
                    "http://127.0.0.1/video", "http://192.168.1.1/video", "http://[::1]/video",
                    "http://[::ffff:127.0.0.1]/video", "http://[2001:db8::1]/video",
                ] {
                    let mut request = accepted("https://example.com/video");
                    request.intent.url = url.into();
                    request.object = Object::Generic { url: url.into() };
                    assert!(check_generic_destination(&request, &route).unwrap_err().starts_with("E_URL_UNSAFE:"), "{url}");
                }
                assert!(check_generic_destination(&accepted("http://8.8.8.8/video"), &route).is_ok());
                assert!(check_generic_destination(&accepted("https://[2606:4700:4700::1111]/video"), &route).is_ok());
            });
            assert!(policy.lookups.is_empty());
        }
    }
    #[test]
    fn unsupported_engine_error_cannot_be_spoofed_by_verbose_argv() {
        for evidence in [
            "resolve engine exit 1: ERROR: HTTP Error 429: Too Many Requests (unsupported URL: https://example.com/)",
            "resolve engine exit 1: ERROR: download failed at https://example.com/?unsupported URL: injected",
            "resolve engine exit 1: ERROR: Unsupported URL: https://example.com/\nERROR: other error",
            "resolve engine exit 1: ERROR: Unsupported URL: not-a-url",
        ] {
            assert_ne!(diagnostics::classify(&Phase::Resolving, evidence).code, "E_UNSUPPORTED_URL");
        }
        assert_eq!(diagnostics::classify(&Phase::Resolving, "resolve engine exit 1: ERROR: Unsupported URL: https://example.com/").code, "E_UNSUPPORTED_URL");
        assert_eq!(diagnostics::classify(&Phase::Resolving, "resolve engine exit 1: [debug] URL unsupported url: fake\nERROR: other error").code, "E_ENGINE_FAILED");
    }
}
