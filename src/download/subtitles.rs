//! One explicitly selected caption, using only cached, managed tools.
use super::{
    adapter::{ExecutionContext, ManagedCommand},
    adapters::yt_dlp,
    media_observation::Observations,
    network, output_names,
    process_supervisor::{Control, MAX_STDOUT_CAPTURE},
    queue::BrowserCatalogue,
    request::{self, Accepted, DownloadIntent, Object, Quality},
    sensitive::SensitiveBytes,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const UNAVAILABLE: &str = "E_SUBTITLE_UNAVAILABLE";
const MISSING: &str = "E_SUBTITLE_MISSING";
const SAVE: &str = "E_SUBTITLE_SAVE";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(serde::Serialize, Debug, PartialEq, Eq)]
pub(crate) struct Track {
    language: String,
    automatic: bool,
}
impl Track {
    fn key(&self) -> &'static str {
        if self.automatic {
            "automatic_captions"
        } else {
            "subtitles"
        }
    }
    fn source<'a>(&self, metadata: &'a Value) -> Option<(&'static str, &'a Value)> {
        let rows = metadata[self.key()][&self.language].as_array()?;
        ["srt", "vtt"].into_iter().find_map(|ext| {
            rows.iter()
                .rev()
                .find(|row| {
                    row["ext"] == ext
                        && match row["url"].as_str() {
                            None => row["data"].as_str().is_some_and(|s| !s.is_empty()),
                            Some(url) => request::validate_public_url(url).is_ok_and(|url| {
                                metadata["extractor_key"] != "Youtube"
                                    || !url.query_pairs().any(|(key, _)| key == "tlang")
                            }),
                        }
                })
                .map(|row| (ext, row))
        })
    }
}

fn valid_language(code: &str) -> bool {
    (1..=40).contains(&code.len())
        && code.as_bytes()[0].is_ascii_alphabetic()
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && !matches!(code, "live_chat" | "all")
}
fn tracks(metadata: &Value) -> Vec<Track> {
    let mut items = Vec::new();
    for automatic in [false, true] {
        let key = if automatic {
            "automatic_captions"
        } else {
            "subtitles"
        };
        for language in metadata[key].as_object().into_iter().flat_map(|m| m.keys()) {
            let track = Track {
                language: language.clone(),
                automatic,
            };
            if valid_language(language) && track.source(metadata).is_some() {
                items.push(track);
            }
        }
    }
    items
}

pub(crate) fn options(catalogue: &BrowserCatalogue, url: String) -> Result<Vec<Track>> {
    resolve(catalogue, url, None, |_, _, metadata, _| {
        Ok(tracks(&metadata))
    })
}

pub(crate) fn save(
    catalogue: &BrowserCatalogue,
    instance: Option<&Path>,
    url: String,
    language: String,
    automatic: bool,
) -> Result<&'static str> {
    if !valid_language(&language) {
        return Err(MISSING);
    }
    let fallback = match instance {
        Some(dir) => dir.join("output"),
        None => downloads_directory().ok_or(SAVE)?,
    };
    let destination = catalogue.settings(fallback).map_err(|_| SAVE)?.output_dir;
    let track = Track {
        language,
        automatic,
    };
    resolve(
        catalogue,
        url,
        Some(destination),
        |context, accepted, metadata, args| {
            let (ext, input, args) = selection(metadata, &track, args)?;
            run(context, args, input).map_err(|_| SAVE)?;
            let path = context
                .workspace()
                .join(format!("caption.{}.{ext}", track.language));
            let bytes = read_caption(&path, ext).ok_or(SAVE)?;
            let converted = if ext == "vtt" {
                convert(context, &path)
            } else {
                None
            };
            let (format, data) = converted.as_ref().map_or((ext, &bytes), |srt| ("srt", srt));
            if context.cancelled() {
                return Err(SAVE);
            }
            let id = match &accepted.object {
                Object::Youtube(id) => id.clone(),
                Object::Bilibili { id, part } => format!("{id}_p{}", part.unwrap_or(1)),
                _ => accepted.object.provisional_key(),
            };
            let source = if automatic { ".auto" } else { "" };
            let stem = format!(
                "{}.{}{source}",
                output_names::safe_filename(&id),
                track.language
            );
            publish(&accepted.intent.output_dir, &stem, format, data)?;
            Ok(format)
        },
    )
}

#[cfg(windows)]
fn downloads_directory() -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let result = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0.cast()));
        result
    }
}
#[cfg(not(windows))]
fn downloads_directory() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads"))
}

fn resolve<T>(
    catalogue: &BrowserCatalogue,
    url: String,
    destination: Option<PathBuf>,
    action: impl FnOnce(&ExecutionContext<'_>, &Accepted, Value, Vec<String>) -> Result<T>,
) -> Result<T> {
    let services = catalogue.services();
    let root = &services.runtime.root;
    let saving = destination.is_some();
    if url.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return Err(UNAVAILABLE);
    }
    let parsed = request::validate_public_url(&url).map_err(|_| UNAVAILABLE)?;
    // Signed share queries are for the video extractor, not the subtitle probe.
    if parsed.host_str() == Some("www.xiaohongshu.com")
        && parsed.query().is_some_and(|query| !query.is_empty())
    {
        return Err(UNAVAILABLE);
    }
    super::runtime::safe_dir(root).map_err(|_| UNAVAILABLE)?;
    let accepted = Accepted::new(DownloadIntent {
        url,
        output_dir: destination.unwrap_or_else(|| root.clone()),
        quality: Quality::Highest,
        encoding: Default::default(),
        clip: None,
    })
    .map_err(|_| if saving { SAVE } else { UNAVAILABLE })?;
    let url = &accepted.intent.url;
    let route = network::engine_route(url).map_err(|_| UNAVAILABLE)?;
    if let Object::Generic { url } = &accepted.object {
        use std::net::ToSocketAddrs;
        let parsed = request::validate_public_url(url).map_err(|_| UNAVAILABLE)?;
        if matches!(route, network::Route::Direct) {
            let mut addresses = (
                parsed.host_str().ok_or(UNAVAILABLE)?,
                parsed.port_or_known_default().ok_or(UNAVAILABLE)?,
            )
                .to_socket_addrs()
                .map_err(|_| UNAVAILABLE)?
                .peekable();
            if addresses.peek().is_none() || addresses.any(|addr| !request::is_public_ip(addr.ip()))
            {
                return Err(UNAVAILABLE);
            }
        }
    }
    let workspace = tempfile::Builder::new()
        .prefix("subtitle-")
        .tempdir_in(root)
        .map_err(|_| UNAVAILABLE)?;
    let control = Control::default();
    let cached = |names: &[&str]| {
        let requirements = services.adapter.requirements().subset(names);
        let lease = services
            .runtime
            .prepare_cached_observed(&requirements, &control, Arc::new(|_| {}), |_| {})
            .ok()??;
        Some((requirements, lease))
    };
    let (requirements, lease) = saving
        .then(|| cached(&["yt-dlp.exe", "ffmpeg.exe"]))
        .flatten()
        .or_else(|| cached(&["yt-dlp.exe"]))
        .ok_or(UNAVAILABLE)?;
    let auth = if super::adapters::anonymous::is_short_link(url) {
        None
    } else {
        crate::browser_sessions::Store::new(root)
            .snapshot(url, workspace.path())
            .map_err(|_| UNAVAILABLE)?
    };
    let _watch = auth
        .as_ref()
        .map(|auth| auth.watch(control.clone()))
        .transpose()
        .map_err(|_| UNAVAILABLE)?;
    let context = ExecutionContext {
        extractor: None,
        current_page: None,
        bandwidth: None,
        connections_per_task: 1,
        media_observations: &Observations::default(),
        authentication: auth.as_ref(),
        workspace: workspace.path(),
        lease: &lease,
        requirements: &requirements,
        control: &control,
        observer: Arc::new(|_| {}),
        admission: Arc::new(|_| Ok(())),
        events: Arc::new(|_| {}),
    };
    let mut args =
        yt_dlp::engine_args(&context, &route, Quality::Highest).map_err(|_| UNAVAILABLE)?;
    args.retain(|arg| arg != "--verbose");
    args.extend(["--skip-download".into(), "--ignore-no-formats-error".into()]);
    let (query, input) = query(&accepted, args.clone());
    let bytes = run(&context, query, input)?;
    let metadata: Value = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    verify(&accepted, &metadata)?;
    action(&context, &accepted, metadata, args)
}

fn query(accepted: &Accepted, mut args: Vec<String>) -> (Vec<String>, SensitiveBytes) {
    if matches!(accepted.object, Object::Youtube(_)) {
        args.extend([
            "--extractor-args".into(),
            "youtube:skip=translated_subs".into(),
        ]);
    }
    if matches!(accepted.object, Object::Generic { .. })
        && !yt_dlp::indexed_x_video(&accepted.intent.url)
    {
        args.retain(|arg| arg != "--no-playlist");
        args.extend([
            "--flat-playlist".into(),
            "--playlist-end".into(),
            "2".into(),
        ]);
    }
    // Some extractors load captions only when explicitly requested. Never write on inspection.
    args.extend(
        [
            "--simulate",
            "--write-subs",
            "--write-auto-subs",
            "--dump-single-json",
            "--batch-file",
            "-",
        ]
        .map(String::from),
    );
    (
        args,
        SensitiveBytes(format!("{}\n", accepted.intent.url).into_bytes()),
    )
}
fn verify(accepted: &Accepted, metadata: &Value) -> Result<()> {
    if !matches!(metadata["_type"].as_str(), None | Some("video")) || !metadata["entries"].is_null()
    {
        return Err(UNAVAILABLE);
    }
    yt_dlp::identity::attest(accepted, metadata).map_err(|_| UNAVAILABLE)?;
    if let Object::Generic { url } = &accepted.object
        && metadata["webpage_url"] != *url
    {
        return Err(UNAVAILABLE);
    }
    Ok(())
}
fn run(
    context: &ExecutionContext<'_>,
    args: Vec<String>,
    input: SensitiveBytes,
) -> Result<Vec<u8>> {
    let command = ManagedCommand {
        tool: "yt-dlp.exe",
        args,
        stdout_limit: MAX_STDOUT_CAPTURE,
        stderr_limit: 1024 * 1024,
        timeout: Some(Duration::from_secs(45)),
    };
    let outcome = context
        .run_engine(
            command,
            Some(input),
            None,
            #[cfg(target_os = "macos")]
            yt_dlp::InvocationPhase::Resolve,
            #[cfg(target_os = "macos")]
            None,
        )
        .map_err(|_| UNAVAILABLE)?;
    yt_dlp::validate_engine_outcome(&outcome, "subtitle").map_err(|_| UNAVAILABLE)?;
    if context.cancelled() {
        return Err(UNAVAILABLE);
    }
    Ok(outcome.stdout)
}

// Freeze a single native row. No retry via webpage_url, no regex from the caller,
// and no same-language fallback between automatic and author-provided captions.
fn selection(
    mut metadata: Value,
    track: &Track,
    mut args: Vec<String>,
) -> Result<(&'static str, SensitiveBytes, Vec<String>)> {
    let (ext, row) = track.source(&metadata).ok_or(MISSING)?;
    let selected = json!({(track.language.as_str()):[row]});
    let object = metadata.as_object_mut().ok_or(MISSING)?;
    for key in [
        "webpage_url",
        "original_url",
        "subtitles",
        "automatic_captions",
        "requested_subtitles",
        "requested_downloads",
    ] {
        object.remove(key);
    }
    object.insert(track.key().into(), selected);
    args.extend([
        if track.automatic {
            "--write-auto-subs"
        } else {
            "--write-subs"
        }
        .into(),
        "--sub-langs".into(),
        track.language.clone(),
        "--sub-format".into(),
        ext.into(),
        "--no-simulate".into(),
        "--no-overwrites".into(),
        "--abort-on-error".into(),
        "--output".into(),
        "caption.%(ext)s".into(),
        "--load-info-json".into(),
        "-".into(),
    ]);
    Ok((
        ext,
        SensitiveBytes(serde_json::to_vec(&metadata).map_err(|_| SAVE)?),
        args,
    ))
}
fn read_caption(path: &Path, ext: &str) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !super::is_plain_file(&meta) || meta.len() > 16 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let text = std::str::from_utf8(&bytes)
        .ok()?
        .trim_start_matches('\u{feff}');
    if text.contains('\0') || (ext == "vtt" && !text.starts_with("WEBVTT")) {
        return None;
    }
    let mut lines = text.lines();
    if ext == "srt" && !lines.next()?.trim().bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let time = |t: &str| {
        t.contains(':')
            && t.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b':' | b',' | b'.'))
    };
    lines
        .any(|line| {
            line.split_once(" --> ").is_some_and(|(a, b)| {
                time(a.trim()) && b.split_whitespace().next().is_some_and(time)
            })
        })
        .then_some(bytes)
}
fn convert(context: &ExecutionContext<'_>, path: &Path) -> Option<Vec<u8>> {
    if !context.requirements.contains("ffmpeg.exe") {
        return None;
    }
    let command = ManagedCommand {
        tool: "ffmpeg.exe",
        args: [
            "-nostdin",
            "-v",
            "error",
            "-n",
            "-protocol_whitelist",
            "file",
            "-f",
            "webvtt",
            "-i",
            path.file_name()?.to_str()?,
            "-f",
            "srt",
            "converted.srt",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        stdout_limit: 65536,
        stderr_limit: 65536,
        timeout: Some(Duration::from_secs(15)),
    };
    let outcome = context.run(command, None).ok()?;
    yt_dlp::validate_engine_outcome(&outcome, "subtitle").ok()?;
    read_caption(&context.workspace().join("converted.srt"), "srt")
}
fn publish(dir: &Path, stem: &str, format: &str, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| SAVE)?;
    file.write_all(bytes).map_err(|_| SAVE)?;
    for index in 0..10000 {
        let suffix = output_names::collision_suffix(index);
        match file.persist_noclobber(dir.join(format!("{stem}{suffix}.{format}"))) {
            Ok(_) => return Ok(()),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                file = error.file
            }
            Err(_) => return Err(SAVE),
        }
    }
    Err(SAVE)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtitles_are_scoped_to_a_single_verified_work_and_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let accepted = Accepted::new(DownloadIntent {
            url: "https://youtu.be/00000000001".into(),
            quality: Quality::Highest,
            encoding: Default::default(),
            output_dir: dir.path().into(),
            clip: None,
        })
        .unwrap();
        let (args, input) = query(&accepted, vec![]);
        assert_eq!(input.0, b"https://youtu.be/00000000001\n");
        assert_eq!(
            args,
            [
                "--extractor-args",
                "youtube:skip=translated_subs",
                "--simulate",
                "--write-subs",
                "--write-auto-subs",
                "--dump-single-json",
                "--batch-file",
                "-"
            ]
        );
        let mut metadata = json!({"id":"00000000001","extractor_key":"Youtube"});
        assert!(verify(&accepted, &metadata).is_ok());
        metadata["id"] = json!("00000000002");
        assert_eq!(verify(&accepted, &metadata), Err(UNAVAILABLE));
        metadata["id"] = json!("00000000001");
        metadata["entries"] = json!([]);
        assert_eq!(verify(&accepted, &metadata), Err(UNAVAILABLE));
    }
    #[test]
    fn subtitles_select_one_language_and_origin_and_prefer_srt() {
        let srt = json!({"ext":"srt","url":"https://example.org/manual"});
        let vtt = json!({"ext":"vtt","url":"https://example.org/auto"});
        let metadata = json!({"webpage_url":"https://example.org/video","subtitles":{"en":[vtt,srt],"live_chat":[vtt],"bad":[{"ext":"json3"}],"../escape":[vtt]},"automatic_captions":{"en":[vtt],"zh-Hans":[vtt]}});
        let list = tracks(&metadata);
        assert_eq!(
            serde_json::to_value(&list).unwrap(),
            json!([{"language":"en","automatic":false},{"language":"en","automatic":true},{"language":"zh-Hans","automatic":true}])
        );
        for (track, expected, flag) in [
            (&list[0], "srt", "--write-subs"),
            (&list[1], "vtt", "--write-auto-subs"),
        ] {
            let (ext, input, args) =
                selection(metadata.clone(), track, vec!["--skip-download".into()]).unwrap();
            assert_eq!(ext, expected);
            assert!(args.iter().any(|arg| arg == flag));
            assert!(args.iter().any(|arg| arg == "--skip-download"));
            let frozen: Value = serde_json::from_slice(&input.0).unwrap();
            assert_eq!(
                frozen,
                json!({(track.key()):{"en":[if track.automatic {&vtt} else {&srt}]}})
            );
        }
        let absent = Track {
            language: "zh-Hans".into(),
            automatic: false,
        };
        assert_eq!(selection(metadata, &absent, vec![]).unwrap_err(), MISSING);
        for invalid in [
            "",
            "--help",
            "all",
            "en,fr",
            "en.*",
            "../escape",
            "a/b",
            "x\\y",
            "en\n",
        ] {
            assert!(!valid_language(invalid));
        }
    }
    #[test]
    fn subtitles_reject_html_and_never_replace_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let path = dir.join("video.en.vtt");
        fs::write(&path, "<html>login</html>").unwrap();
        assert!(read_caption(&path, "vtt").is_none());
        let bytes = b"WEBVTT\n\n00:00.000 --> 00:01.000\nhello\n";
        publish(dir, "video.en", "vtt", bytes).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"<html>login</html>");
        assert_eq!(
            read_caption(&dir.join("video.en (1).vtt"), "vtt").unwrap(),
            bytes
        );
    }
}
