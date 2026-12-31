use super::*;
use crate::download::request::Identity;
fn probe(path: &Path, context: &ExecutionContext<'_>) -> Result<Value, String> {
    let args = vec![
        "-v".into(),
        "error".into(),
        "-protocol_whitelist".into(),
        "file,pipe".into(),
        "-format_whitelist".into(),
        "mov".into(),
        "-enable_drefs".into(),
        "0".into(),
        "-use_absolute_path".into(),
        "0".into(),
        "-show_streams".into(),
        "-show_format".into(),
        "-of".into(),
        "json".into(),
        path.display().to_string(),
    ];
    let outcome = context
        .run(
            ManagedCommand {
                tool: "ffprobe.exe",
                args,
                stdout_limit: 1024 * 1024,
                stderr_limit: 16384,
                timeout: Some(std::time::Duration::from_secs(15)),
            },
            None,
        )
        .map_err(|_| "E_MEDIA_PROBE")?;
    if outcome.exit_code != 0
        || !outcome.facts.resources_releasable()
        || outcome.facts.stdout_truncated
    {
        return Err("E_MEDIA_PROBE".into());
    }
    serde_json::from_slice(&outcome.stdout).map_err(|_| "E_MEDIA_PROBE".into())
}
pub(crate) fn finalize(
    path: &Path,
    identity: &Identity,
    request: &ExecutionRequest,
    context: &ExecutionContext<'_>,
    source_audio: crate::download::current_page::AudioContract,
    require_audio: bool,
    selected: &Value,
) -> Result<ProducedArtifact, String> {
    let _source_guard =
        crate::download::runtime::open_identity_file(path).map_err(|_| "E_STORAGE")?;
    if !path.starts_with(context.workspace()) {
        return Err("E_STORAGE".into());
    }
    context.emit(AdapterEvent::Finalizing);
    let info = probe(path, context)?;
    let streams = info["streams"].as_array().ok_or("E_MEDIA_PROBE")?;
    let (video, auxiliary) = crate::download::verification::video::output_tracks(streams)?;
    let width = video["width"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("E_MEDIA_PROBE")?;
    let height = video["height"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("E_MEDIA_PROBE")?;
    request.accepted.check_quality(Some(width),Some(height))?;
    // The same short edge can represent several different aspect ratios.
    if selected["width"].as_u64().is_some_and(|w| w > 0 && w != width)
        || selected["height"].as_u64().is_some_and(|h| h > 0 && h != height)
    {
        return Err("E_QUALITY_MISMATCH".into());
    }
    let audio = streams
        .iter()
        .find(|stream| stream["codec_type"] == "audio");
    if require_audio && audio.is_none(){return Err("E_PAGE_AUDIO_UNVERIFIED".into());}
    let requires_audio = source_audio
        .after_probe(audio.is_some_and(|stream| stream["channels"].as_u64() != Some(0)))? || require_audio;
    if let Some(expected) = unchanged_mp4(&info, video, streams, auxiliary, (width, height), requires_audio, request.accepted.quality_cap()) {
        #[cfg(windows)]
        let verification = VerificationRequirements::ProbedVideo(expected, std::sync::Arc::new(
            crate::download::verification::video::LockedProbe { file: _source_guard, info },
        ));
        // Advisory locks on macOS cannot exclude a write. Probe the final object again.
        #[cfg(target_os = "macos")]
        let verification = VerificationRequirements::Video(expected);
        return Ok(ProducedArtifact {
            relative_path: path.strip_prefix(context.workspace()).map_err(|_| "E_STORAGE")?.into(),
            identity: identity.clone(),
            kind: MediaKind::Video,
            verification,
        });
    }
    // Conversion, remux and HDR handling stay with the managed output policy.
    let working = context.workspace();
    let local_path = working.join("media.mp4");
    drop(_source_guard);
    crate::download::output::move_no_replace(path, &local_path).map_err(|_| "E_STORAGE")?;
    let local = url::Url::from_file_path(&local_path).map_err(|_| "E_STORAGE")?;
    let metadata = serde_json::json!({"id":identity.id,"title":identity.id,"extractor":"generic","extractor_key":"Generic","url":local.as_str(),"protocol":"file","ext":"mp4","format_id":"owned-local","width":width,"height":height,"vcodec":video["codec_name"],"acodec":audio.map(|s|s["codec_name"].clone()).unwrap_or(Value::String("none".into())),"duration":info["format"]["duration"].as_str().and_then(|v|v.parse::<f64>().ok())});
    fs::write(
        working.join(RESOLVED_FILE),
        serde_json::to_vec(&metadata).map_err(|_| "E_STORAGE")?,
    )
    .map_err(|_| "E_STORAGE")?;
    let _input_guard = runtime_guard(&working.join(RESOLVED_FILE))?;
    let encoder = if crate::download::verification::video::copy_codec(video).is_some() {
        crate::download::encoding::Encoder::Cpu
    } else { crate::download::encoding::select(context, request.accepted.intent.encoding)? };
    // A local conversion never needs the authorization used to obtain the page.
    let mut local_context = context.with_workspace(working);
    local_context.authentication = None;
    let mut args = engine_args(
        &local_context,
        &network::Route::Direct,
        crate::download::request::Quality::Highest,
    )?;
    if let Some(index) = args.iter().position(|value| value == "--proxy") {
        args.drain(index..index + 2);
    }
    args.retain(|arg| arg != "--verbose");
    let _processors = bounded_http::prepare(&mut args, working, None, &metadata)?;
    for arg in &mut args {
        if arg == "AmeowOutputPolicy:when=before_dl" {
            *arg = format!(
                "AmeowOutputPolicy:when=before_dl;encoder={}",
                encoder.name()
            );
        }
    }
    for name in [SELECTION_FILE, "final-object.txt"] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(working.join(name))
            .map_err(|_| "E_STORAGE")?;
    }
    args.extend([
        "--enable-file-urls".into(),
        "--no-simulate".into(),
        "--no-write-info-json".into(),
        "--no-overwrites".into(),
        "--output".into(),
        working.join("media.%(ext)s").display().to_string(),
        "--postprocessor-args".into(),
        "ffmpeg_i:-protocol_whitelist file,pipe -format_whitelist mov,matroska -enable_drefs 0"
            .into(),
        "--postprocessor-args".into(),
        "ffprobe:-protocol_whitelist file,pipe -format_whitelist mov,matroska".into(),
        "--print-to-file".into(),
        format!("before_dl:{SELECTION_PREFIX}%()j"),
        working.join(SELECTION_FILE).display().to_string(),
        "--print-to-file".into(),
        "after_move:AMEOW_FINAL=%(filepath)j".into(),
        working.join("final-object.txt").display().to_string(),
        "--print-to-file".into(),
        "after_move:%()j".into(),
        working.join(TRANSFER_INFO_FILE).display().to_string(),
        "--load-info-json".into(),
        working.join(RESOLVED_FILE).display().to_string(),
    ]);
    let output = progress::local_output_observer(
        context.events.clone(),
        crate::download::encoding::capability_key(context).ok(),
        context.control.encoding_skip.clone(),
    );
    let mut engine = None;
    let final_record = invoke(
        context,
        args,
        Some(output),
        &mut engine,
        InvocationPhase::Transfer,
        #[cfg(target_os = "macos")]
        Some(&metadata),
    );
    context.control.encoding_skip.close();
    context.emit(AdapterEvent::Finalizing);
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let final_record = final_record.map_err(|error| diagnostics::output_error(&error).unwrap_or("E_MEDIA_LOCAL_OUTPUT"))?;
    let final_path = parse_final_record(&final_record).map_err(|_| "E_MEDIA_LOCAL_OUTPUT")?;
    let relative = final_path
        .strip_prefix(working)
        .map_err(|_| "E_STORAGE")?
        .to_path_buf();
    if !fs::symlink_metadata(&final_path)
        .is_ok_and(|metadata| crate::download::is_plain_file(&metadata))
    {
        return Err("E_STORAGE".into());
    }
    let actual = read_metadata_file(&working.join(TRANSFER_INFO_FILE))
        .map_err(|_| "E_MEDIA_LOCAL_OUTPUT")?;
    let mut expected = selection::expectation(&metadata, request.accepted.intent.quality);
    expected.requires_audio = requires_audio;
    expected.height_cap=request.accepted.quality_cap();
    apply_output(&mut expected, &actual, context.control.encoding_skip.sent()).map_err(|error| {
        if error.starts_with("E_MEDIA_INVALID:") { error } else { "E_MEDIA_LOCAL_OUTPUT".into() }
    })?;
    Ok(ProducedArtifact {
        relative_path: relative,
        identity: identity.clone(),
        kind: MediaKind::Video,
        verification: VerificationRequirements::Video(expected),
    })
}
// Only bypass the policy for a single ordinary SDR video and unchanged AAC tracks.
// Use the final verifier's compatibility rules, including MP4 brand and profiles.
fn unchanged_mp4(
    info: &Value, video: &Value, streams: &[Value], auxiliary: Vec<String>, (width, height): (u64, u64),
    requires_audio: bool, height_cap: u64,
) -> Option<VideoExpectation> {
    use crate::download::contract::VideoOutputExpectation;
    if video["color_primaries"] == "bt2020"
        || matches!(video["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67"))
        || video["side_data_list"].as_array().is_some_and(|items| !items.is_empty())
    {
        return None;
    }
    let audio_channels: Vec<_> = streams.iter().filter(|s| s["codec_type"] == "audio")
        .map(|s| s["channels"].as_u64().filter(|n| (1..=64).contains(n)))
        .collect::<Option<_>>()?;
    if audio_channels.len() > 64 { return None; }
    let expected = VideoExpectation {
        height: Some(height), codec: Some(crate::download::verification::video::copy_codec(video)?),
        requires_audio, height_cap,
        output: Some(VideoOutputExpectation {
            original: None, compatible_mp4: true, rotation: 0, auxiliary, width, height, fps: None, audio_channels,
        }),
    };
    crate::download::verification::video::facts(info, &expected).ok()?.duration_seconds?;
    Some(expected)
}

fn runtime_guard(path: &Path) -> Result<File, String> {
    crate::download::runtime::open_identity_file(path).map_err(|_| "E_STORAGE".into())
}
#[cfg(target_os = "macos")]
pub(super) fn local_invocation(
    spec: &crate::download::process_supervisor::ProcessSpec,
    value: &Value,
) -> bool {
    value["protocol"] == "file"
        && value["url"]
            .as_str()
            .and_then(|text| url::Url::parse(text).ok())
            .and_then(|url| url.to_file_path().ok())
            .is_some_and(|path| {
                path.starts_with(&spec.cwd)
                    && crate::download::public_transfer::validate_local_mp4(&path).is_ok()
            })
        && spec.args.iter().any(|arg| arg == "--enable-file-urls")
        && spec.args.windows(2).any(|pair| {
            pair[0] == "--load-info-json" && Path::new(&pair[1]) == spec.cwd.join(RESOLVED_FILE)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_unchanged_sdr_mp4_can_skip_the_output_policy() {
        let source = json!({"format":{"format_name":"mov,mp4","tags":{"major_brand":"isom"},"duration":"3"},
            "streams":[{"codec_type":"video","codec_name":"h264","width":1280,"height":720,"profile":"High","pix_fmt":"yuv420p"},
                {"codec_type":"audio","codec_name":"aac","profile":"LC","channels":2}]});
        let eligible = |info: &Value, required| {
            let streams = info["streams"].as_array().unwrap();
            let Ok((video, auxiliary)) = crate::download::verification::video::output_tracks(streams) else { return false };
            unchanged_mp4(info, video, streams, auxiliary, (1280, 720), required, 1080).is_some()
        };
        assert!(eligible(&source, true));
        let mut embedded = source.clone();
        let streams = embedded["streams"].as_array_mut().unwrap();
        streams.insert(0, json!({"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}}));
        streams.push(json!({"codec_type":"subtitle","codec_name":"mov_text"}));
        assert!(eligible(&embedded, true));
        embedded["streams"][3]["codec_name"] = json!("unknown");
        assert!(!eligible(&embedded, true));
        let mut full = source.clone();
        full["streams"][0]["pix_fmt"] = json!("yuvj420p");
        full["streams"][0]["color_range"] = json!("pc");
        assert!(eligible(&full, true));
        full["streams"][1]["codec_name"] = json!("opus");
        assert!(!eligible(&full, true));
        let mut hevc = source.clone();
        hevc["streams"][0]["codec_name"] = json!("hevc");
        hevc["streams"][0]["profile"] = json!("Main");
        hevc["streams"][0]["codec_tag_string"] = json!("hvc1");
        assert!(eligible(&hevc, true));
        for (key, value) in [("codec_tag_string", "hev1"), ("profile", "Main 10"),
            ("pix_fmt", "yuv420p10le"), ("color_transfer", "arib-std-b67")] {
            let mut changed = hevc.clone();
            changed["streams"][0][key] = json!(value);
            assert!(!eligible(&changed, true));
        }
        hevc["streams"][1]["profile"] = json!("HE-AACv2");
        assert!(!eligible(&hevc, true));
        for (key, value) in [("/format/tags/major_brand", "qt"), ("/streams/0/codec_name", "hevc"),
            ("/streams/0/pix_fmt", "yuv420p10le"), ("/streams/1/profile", "HE-AAC"), ("/streams/1/codec_name", "opus")] {
            let mut changed = source.clone();
            *changed.pointer_mut(key).unwrap() = json!(value);
            assert!(!eligible(&changed, true), "{key}");
        }
        let mut silent = source.clone();
        silent["streams"].as_array_mut().unwrap().pop();
        assert!(eligible(&silent, false));
        assert!(!eligible(&silent, true));
        silent["streams"][0]["color_transfer"] = json!("smpte2084");
        assert!(!eligible(&silent, false));
    }

    #[test]
    #[ignore = "Offline owned MP4 fixture, requires AMEOW_RUNTIME_TEST_ROOT, AMEOW_LOCAL_INPUT and a new AMEOW_LOCAL_WORK directory"]
    fn native_current_page_output_reports_only_real_encoding() -> Result<(), String> {
        use crate::download::{composition, process_supervisor::Control, request::Quality, runtime::RuntimeManager};
        use crate::download::{current_page::{AudioContract, SourceAudio}, progress::TransferPhase,
            request::{DownloadIntent, Identity, Site}, verification::VerifierRegistry};
        let env_path = |name| std::env::var(name).map(PathBuf::from).map_err(|e| e.to_string());
        let workspace = env_path("AMEOW_LOCAL_WORK")?;
        fs::create_dir(&workspace).map_err(|e| e.to_string())?;
        let input = workspace.join("source.mp4");
        fs::copy(env_path("AMEOW_LOCAL_INPUT")?, &input).map_err(|e| e.to_string())?;
        let requirements = composition::requirements().subset(crate::download::request::VIDEO_TOOLS);
        let control = Control::default();
        let lease = RuntimeManager::new(env_path("AMEOW_RUNTIME_TEST_ROOT")?)
            .prepare(&requirements, &control, Arc::new(|_| {}), |_| {})?;
        let events = Arc::new(Mutex::new(Vec::new()));
        let observed = events.clone();
        let skip = std::env::var_os("AMEOW_EXPECT_SKIP").is_some();
        let signal = control.encoding_skip.clone();
        let started = std::time::Instant::now();
        let context = ExecutionContext {
            extractor: None, current_page: None, bandwidth: None, connections_per_task: 4,
            media_observations: &Default::default(), authentication: None, workspace: &workspace,
            lease: &lease, requirements: &requirements, control: &control,
            observer: Arc::new(|_| {}), admission: Arc::new(|_| Ok(())),
            events: Arc::new(move |event| {
                if skip && let AdapterEvent::Progress(p) = &event
                    && let Some(id) = p.skip_id && p.fraction.is_some() && signal.sent().is_none()
                {
                    assert!(signal.request(id));
                    assert!(!signal.request(id));
                }
                crate::download::lock(&observed).push((started.elapsed(), event));
            }),
        };
        let live = std::env::var_os("AMEOW_EXPECT_LIVE_PROGRESS").is_some();
        let mut accepted = Accepted::new(DownloadIntent {
            url: "https://youtu.be/jNQXAC9IVRw".into(), output_dir: workspace.clone(),
            quality: if std::env::var_os("AMEOW_LOCAL_BALANCED").is_some() { Quality::Balanced } else { Quality::Highest }, clip: None,
            encoding: if live || skip { crate::download::encoding::EncodingPreference::Cpu } else { Default::default() },
        })?;
        accepted.exact_short_edge = std::env::var("AMEOW_LOCAL_EDGE").ok().map(|s| s.parse().unwrap());
        accepted.quality_source = Some(crate::download::quality::QualitySource::selected(None, accepted.exact_short_edge));
        println!("quality {:?} {:?} {:?}", accepted.intent.quality, accepted.quality_source, accepted.exact_short_edge);
        let request = ExecutionRequest { accepted, resume: None };
        let identity = Identity { id: "owned".into(), title: "owned".into(), site: Site::Generic, part: None };
        let audio = AudioContract { source: SourceAudio::Unknown, selected: SourceAudio::Unknown };
        let selected = json!({"width": std::env::var("AMEOW_LOCAL_WIDTH").ok().map(|s| s.parse::<u64>().unwrap())});
        let result = finalize(&input, &identity, &request, &context, audio, false, &selected);
        let events = crate::download::lock(&events);
        println!("finalize {:?} events {events:?}", started.elapsed());
        let artifact = result?;
        assert_eq!(artifact.identity.id, identity.id);
        if skip {
            let VerificationRequirements::Video(plan) = &artifact.verification else { panic!("missing skip verification"); };
            assert!(plan.output.as_ref().unwrap().original.is_some());
        }
        let mut verified = VerifierRegistry::video("ffprobe.exe").verify(&artifact, &workspace, &lease,
            &control, Arc::new(|_| {}))?;
        println!("verified {:?} {:?} {:?}", started.elapsed(), verified.path, verified.facts);
        let mut encoding = false;
        let mut saw_encoding = false;
        for (_, event) in events.iter() {
            if let AdapterEvent::Progress(sample) = event {
                assert!(sample.bytes_per_second.is_none());
                if let Some(fraction) = sample.fraction {
                    assert_eq!(sample.phase, TransferPhase::Transcoding);
                    assert!((0. ..1.).contains(&fraction));
                }
                assert!(!matches!(sample.phase, TransferPhase::Primary | TransferPhase::Clip));
                encoding = sample.phase == TransferPhase::Transcoding;
                saw_encoding |= encoding;
            }
        }
        if live {
            let samples: Vec<_> = events.iter().filter_map(|(at, event)| match event {
                AdapterEvent::Progress(p) if p.media_speed.is_some() => Some((*at, p.fraction?)),
                _ => None,
            }).collect();
            assert!(samples.windows(2).any(|pair| pair[1].0 > pair[0].0 + std::time::Duration::from_millis(200)
                && pair[0].1 > 0. && pair[0].1 < pair[1].1 && pair[1].1 < 0.99));
        }
        assert!(!encoding);
        assert_eq!(saw_encoding, std::env::var_os("AMEOW_EXPECT_ENCODING").is_some());
        if let Ok(destination) = env_path("AMEOW_LOCAL_DESTINATION") {
            fs::create_dir(&destination).map_err(|e| e.to_string())?;
            let mut stage = crate::download::output::DestinationStage::create_owned(&mut verified, &destination, 1)?;
            stage.fill(&verified)?;
            let saved = stage.publish(&destination, &identity.title)?;
            assert!(saved.is_file());
            println!("published {saved:?}");
        }
        Ok(())
    }
}
