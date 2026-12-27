//! One thumbnail from one admitted video. No media fallback and no caller-supplied image URL.
use super::*;
use crate::download::{contract::Downloader, request::RequestedArtifact};
use std::{io::Read, time::Duration};

const IDENTITY_FILE: &str = "cover-identity.json";

pub(super) fn execute(request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
    let mut engine = None;
    let result = execute_inner(request, context, &mut engine);
    result.map_err(|error| {
        if context.cancelled() { return Failure::new(FailureCode::Cancelled, "cleanup"); }
        let _ = context.write_evidence("adapter-error.log", error.as_bytes());
        if error.starts_with("E_COVER_MISSING:") || error.starts_with("E_COVER_DOWNLOAD:") {
            let missing = error.starts_with("E_COVER_MISSING:");
            return Failure {
                downloader: Some(Downloader::YtDlp), code: if missing { "E_COVER_MISSING" } else { "E_COVER_DOWNLOAD" }.into(), stage: if missing { "resolve" } else { "transfer" }.into(),
                reason: if missing { "This video did not provide a usable cover image" } else { "The video's cover could not be downloaded" }.into(),
                suggestion: if missing { "Try another supported video; no video file was downloaded" } else { "Retry the cover download; no video file was downloaded" }.into(), engine, context: None,
            };
        }
        let mut failure = diagnostics::classify(&Phase::Downloading, &error);
        if failure.engine.is_none() { failure.engine = engine; }
        failure
    })
}

fn execute_inner(request: &ExecutionRequest, context: &ExecutionContext<'_>, engine: &mut Option<EngineFailure>) -> Result<ProducedArtifact, String> {
    let accepted = &request.accepted;
    if accepted.artifact != RequestedArtifact::Cover || request.resume.is_some()
        || accepted.intent.clip.is_some() || matches!(accepted.object, Object::Gallery { .. }) {
        return Err("E_OBJECT_UNSUPPORTED: cover requires one complete video work".into());
    }
    if context.cancelled() { return Err("Cancelled before cover extraction".into()); }
    context.emit(AdapterEvent::Resolving);
    let route = network::engine_route(&accepted.intent.url)
        .map_err(|error| format!("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: {error}"))?;
    check_generic_destination(accepted, &route)?;
    let mut args = engine_args(context, &route, accepted.intent.quality)?;
    #[cfg(all(feature = "app-update-fixture", debug_assertions))]
    append_fixture_tls(&mut args, &accepted.intent.url, &route, &std::env::args().collect::<Vec<_>>());
    resolve_args(&mut args, accepted);
    let bytes = invoke(context, args, None, engine, InvocationPhase::Resolve, #[cfg(target_os = "macos")] None)?;
    let metadata = parse_metadata(&bytes)?;
    check_generic_object(accepted, &metadata)?;
    let proof = identity::proof(accepted, &metadata).map_err(|error| format!("E_IDENTITY: {error}"))?;
    context.admit(&proof).map_err(|failure| format!("{}: {}", failure.code, failure.reason))?;
    if !has_cover(&metadata) { return Err("E_COVER_MISSING: extractor returned no thumbnail".into()); }
    let canonical = identity::canonical_url(accepted, &proof.identity);
    if network::engine_route(&canonical).map_err(|error| error.to_string())? != route {
        return Err("E_NETWORK_ENGINE_ROUTE_UNSUPPORTED: cover canonical origin changed".into());
    }
    let input_bytes = attempt_resolution::input_bytes(&metadata, &canonical, context.authentication.is_some())?;
    context.write_evidence(RESOLVED_FILE, input_bytes.as_deref().unwrap_or(&bytes))?;
    let input = input_bytes.as_ref().map(|bytes|
        attempt_resolution::AttemptResolution::open(&context.workspace().join(RESOLVED_FILE), bytes)
    ).transpose()?;
    let mut args = engine_args(context, &route, accepted.intent.quality)?;
    generic_args(&mut args, accepted, false);
    #[cfg(all(feature = "app-update-fixture", debug_assertions))]
    append_fixture_tls(&mut args, &accepted.intent.url, &route, &std::env::args().collect::<Vec<_>>());
    append_cover_args(&mut args, context.workspace());
    attempt_resolution::append_input(&mut args, input.as_ref(), &canonical);
    if let Some(input) = &input { input.validate()?; }
    if context.cancelled() { return Err("Cancelled before cover transfer".into()); }
    check_generic_destination(accepted, &route)?;
    context.emit(AdapterEvent::Transferring);
    let outcome = context.run(ManagedCommand {
        tool: "yt-dlp.exe", args, stdout_limit: 65536, stderr_limit: 1024 * 1024,
        timeout: Some(Duration::from_secs(120)),
    }, None)?;
    *engine = Some(diagnostics::observe(&outcome, "transfer"));
    context.write_evidence("cover-stderr.log", &outcome.stderr)?;
    validate_engine_outcome(&outcome, "transfer")?;
    if let Some(input) = &input { input.validate()?; }
    let actual = read_metadata_file(&context.workspace().join(IDENTITY_FILE))?;
    let final_proof = identity::proof(accepted, &actual).map_err(|error| format!("E_IDENTITY: {error}"))?;
    if final_proof.identity.canonical_key() != proof.identity.canonical_key() {
        return Err("E_IDENTITY: downloaded cover belongs to a changed work".into());
    }
    let mut files = fs::read_dir(context.workspace()).map_err(|error| error.to_string())?
        .filter_map(|entry| entry.ok()).filter(|entry| entry.file_name().to_string_lossy().starts_with("cover."))
        .map(|entry| entry.path()).collect::<Vec<_>>();
    if files.is_empty() { return Err("E_COVER_DOWNLOAD: advertised thumbnail was not downloaded".into()); }
    if files.len() != 1 { return Err("E_MEDIA_UNVERIFIED: expected exactly one cover".into()); }
    let file = files.pop().unwrap();
    image_extension(&file)?;
    let relative_path = file.strip_prefix(context.workspace()).map_err(|_| "Cover escaped workspace")?.to_path_buf();
    if context.cancelled() { return Err("Cancelled after cover transfer".into()); }
    context.emit(AdapterEvent::Finalizing);
    Ok(ProducedArtifact { relative_path, identity: proof.identity, kind: MediaKind::Data, verification: VerificationRequirements::Data })
}

fn has_cover(metadata: &Value) -> bool {
    metadata["thumbnail"].as_str().is_some_and(|url| !url.is_empty())
        || metadata["thumbnails"].as_array().is_some_and(|images|
            images.iter().any(|image| image["url"].as_str().is_some_and(|url| !url.is_empty())))
}

fn append_cover_args(args: &mut Vec<String>, workspace: &Path) {
    args.extend([
        "--skip-download".into(), "--write-thumbnail".into(), "--no-simulate".into(),
        "--no-write-info-json".into(), "--no-write-playlist-metafiles".into(), "--no-overwrites".into(),
        "--output".into(), format!("thumbnail:{}", workspace.join("cover.%(ext)s").display()),
        "--print-to-file".into(), "after_video:%(.{id,extractor_key,_type,_old_archive_ids})j".into(),
        workspace.join(IDENTITY_FILE).display().to_string(),
    ]);
}

pub(crate) fn image_extension(path: &Path) -> Result<&'static str, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !crate::download::is_plain_file(&metadata) || metadata.len() == 0 {
        return Err("E_MEDIA_INVALID: cover is not one regular nonempty image".into());
    }
    let mut prefix = [0u8; 32];
    let count = File::open(path).and_then(|mut file| file.read(&mut prefix)).map_err(|error| error.to_string())?;
    match image::guess_format(&prefix[..count]) {
        Ok(image::ImageFormat::Png) => Ok("png"),
        Ok(image::ImageFormat::Jpeg) => Ok("jpg"),
        Ok(image::ImageFormat::WebP) => Ok("webp"),
        Ok(image::ImageFormat::Avif) => Ok("avif"),
        _ => Err("E_MEDIA_INVALID: cover bytes are not a supported still image".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_command_never_requests_video_or_all_thumbnails() {
        let mut args = Vec::new(); append_cover_args(&mut args, Path::new("owned"));
        assert!(args.iter().any(|arg| arg == "--skip-download"));
        assert!(args.iter().any(|arg| arg == "--write-thumbnail"));
        assert!(!args.iter().any(|arg| matches!(arg.as_str(), "--write-all-thumbnails" | "--download-sections" | "--merge-output-format")));
        assert!(args.iter().any(|arg| arg.starts_with("thumbnail:") && arg.ends_with("cover.%(ext)s")));
    }
    #[test]
    fn missing_thumbnail_is_distinct_from_image_download_failure() {
        assert!(!has_cover(&serde_json::json!({"id":"one","thumbnails":[]})));
        assert!(has_cover(&serde_json::json!({"id":"one","thumbnail":"https://example.com/image.jpg"})));
        assert!(has_cover(&serde_json::json!({"thumbnails":[{"url":"https://example.com/image.jpg"}]})));
    }
    #[test]
    fn image_identity_uses_bytes_instead_of_a_video_or_html_extension() {
        let root = tempfile::tempdir().unwrap(); let path = root.path().join("cover.jpg");
        fs::write(&path, b"<html>no image</html>").unwrap(); assert!(image_extension(&path).is_err());
        fs::write(&path, b"\x89PNG\r\n\x1a\nrest").unwrap(); assert_eq!(image_extension(&path).unwrap(), "png");
    }
}
