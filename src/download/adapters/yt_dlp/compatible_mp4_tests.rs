use super::*;
use crate::download::{composition, process_supervisor::Control, request::{ClipRange, Quality}, runtime::RuntimeManager};
#[test]fn quality_exact_checks_actual_output_before_generic_source_dimension_conflict(){
 let root=tempfile::tempdir().unwrap();let mut accepted=Accepted::new(crate::download::request::DownloadIntent{url:"https://youtu.be/jNQXAC9IVRw".into(),output_dir:root.path().into(),quality:Quality::Saver,encoding:Default::default(),clip:None}).unwrap();accepted.exact_short_edge=Some(1080);
 let actual=serde_json::json!({"width":1920,"height":1080,"vcodec":"avc1","acodec":"aac","_ameow_output":{"compatible_mp4":true,"width":1280,"height":720,"audio_channels":[2]}});
 assert!(output_expectation(&actual).unwrap_err().starts_with("E_MEDIA_INVALID"));
 assert_eq!(check_output_quality(&accepted,&actual).unwrap_err(),"E_QUALITY_MISMATCH");
 assert_eq!(crate::download::diagnostics::Failure::from_error(&Phase::Validating,"E_QUALITY_MISMATCH").code,"E_QUALITY_MISMATCH");
}

#[test]
fn rotation_requires_source_evidence_and_matching_delivery() {
    use serde_json::json;
    for (angle, encode) in [(90, true), (-90, true), (180, true), (90, false), (0, true)] {
        let source = json!({"width":1280,"height":720,"vcodec":if encode {"vp9"} else {"h264"},
            "_ameow_output":{"compatible_mp4":true,"video_codec":"h264","width":1280,"height":720,
                "rotation":angle,"autorotate":encode,"audio_channels":[]}});
        let mut plan = selection::expectation(&source, Quality::Highest);
        apply_output(&mut plan, &source, None).unwrap();
        let (w,h) = if encode && matches!(angle, 90 | -90) { (720,1280) } else { (1280,720) };
        let mut media = json!({"format":{"format_name":"mov,mp4","tags":{"major_brand":"isom"}},
            "streams":[{"codec_type":"video","codec_name":"h264","profile":"High","pix_fmt":"yuv420p",
                "width":w,"height":h}]});
        let video = &mut media["streams"][0];
        if !encode { video["side_data_list"] = json!([{"side_data_type":"Display Matrix","rotation":angle}]); }
        let verify = |info: &Value| crate::download::verification::video::facts(info, &plan);
        verify(&media).unwrap();
        let mut swapped = media.clone();
        swapped["streams"][0]["width"] = json!(h);
        swapped["streams"][0]["height"] = json!(w);
        assert!(verify(&swapped).is_err());
        media["streams"][0]["side_data_list"] = json!([{"side_data_type":"Display Matrix","rotation":-90}]);
        assert!(verify(&media).is_err());
    }
}

#[test]
fn original_track_receipt_needs_a_matching_request_and_verified_file() {
    let source = serde_json::json!({"vcodec":"vp9","acodec":"opus","_ameow_output":{
        "skipped_encoding":"41","compatible_mp4":false,"container":"mkv","width":1280,"height":720,
        "video_codec":"vp9","duration":40.0,"audio_channels":[2],"audio_codecs":["opus"]}});
    let mut plan = selection::expectation(&source, Quality::Highest);
    for id in [None, Some(42)] { assert!(apply_output(&mut plan, &source, id).is_err()); }
    apply_output(&mut plan, &source, Some(41)).unwrap();
    let mut media = serde_json::json!({"format":{"format_name":"matroska,webm","duration":"40.02"},"streams":[
        {"codec_type":"video","codec_name":"vp9","width":1280,"height":720},
        {"codec_type":"audio","codec_name":"opus","channels":2}]});
    let verify = |info: &Value| crate::download::verification::video::facts(info, &plan);
    verify(&media).unwrap();
    for (key, value) in [("/streams/0/codec_name", "h264"), ("/streams/1/codec_name", "aac"),
        ("/format/duration", "4.0"), ("/format/format_name", "mov,mp4")] {
        let mut bad = media.clone();
        *bad.pointer_mut(key).unwrap() = serde_json::json!(value);
        assert!(verify(&bad).is_err());
    }
    media["streams"].as_array_mut().unwrap().pop();
    assert!(verify(&media).is_err());
}

#[test]
fn output_receipt_is_separate_from_source_codec_and_rejects_dimension_changes() {
    let source = serde_json::json!({"width":1920,"height":1080,"vcodec":"vp9","acodec":"opus",
        "_ameow_output":{"compatible_mp4":true,"width":1920,"height":1080,"fps":60.,"audio_channels":[6,2]}});
    assert_eq!(selection::expectation(&source, Quality::Highest).codec, Some(crate::download::contract::VideoCodec::Vp9));
    let mut plan = selection::expectation(&source, Quality::Highest);
    assert!(apply_output(&mut plan, &source, None).is_err());
    for (codec, expected) in [("h264", crate::download::contract::VideoCodec::H264),
                              ("hevc", crate::download::contract::VideoCodec::Hevc)] {
        let mut actual = source.clone();
        actual["_ameow_output"]["video_codec"] = serde_json::json!(codec);
        apply_output(&mut plan, &actual, None).unwrap();
        assert_eq!(plan.codec, Some(expected));
    }
    let output = output_expectation(&source).unwrap();
    assert!(output.compatible_mp4);
    assert_eq!(output.audio_channels, vec![6, 2]);
    assert!(output_expectation(&serde_json::json!({})).is_err());
    let mut wrong = source.clone(); wrong["_ameow_output"]["width"] = serde_json::json!(1280);
    assert!(output_expectation(&wrong).unwrap_err().starts_with("E_MEDIA_INVALID:"));
    let mut silent = source.clone(); silent["_ameow_output"]["audio_channels"] = serde_json::json!([]);
    assert!(output_expectation(&silent).unwrap().audio_channels.is_empty());
}

#[test]
#[ignore = "Scheduled existing-media verification; requires AMEOW_RUNTIME_TEST_ROOT, AMEOW_EXISTING_MEDIA and AMEOW_EXISTING_MEDIA_EVIDENCE_ROOT"]
fn native_existing_media_rejects_saver_cap_and_accepts_balanced() -> Result<(), String> {
    let runtime_root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
    let source = PathBuf::from(std::env::var("AMEOW_EXISTING_MEDIA").map_err(|e| e.to_string())?);
    let evidence = PathBuf::from(std::env::var("AMEOW_EXISTING_MEDIA_EVIDENCE_ROOT").map_err(|e| e.to_string())?);
    let requirements = composition::requirements();
    let lease = RuntimeManager::new(runtime_root).prepare(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})?;
    fs::create_dir(&evidence).map_err(|e| e.to_string())?;
    let mut expected = selection::expectation(&serde_json::json!({}), Quality::Saver);
    let saver_workspace = evidence.join("saver");
    fs::create_dir(&saver_workspace).map_err(|e| e.to_string())?;
    let saver_source = saver_workspace.join("source.mkv");
    fs::hard_link(&source, &saver_source).map_err(|e| e.to_string())?;
    let rejected = crate::download::verification::video::verify(&saver_source, &saver_workspace, &expected,
        &lease, &Control::default(), Arc::new(|_| {}), "ffprobe.exe").unwrap_err();
    assert_eq!(rejected, "E_MEDIA_INVALID: delivered video exceeds frozen quality cap");
    expected.height_cap = Quality::Balanced.cap();
    let balanced_workspace = evidence.join("balanced");
    fs::create_dir(&balanced_workspace).map_err(|e| e.to_string())?;
    let balanced_source = balanced_workspace.join("source.mkv");
    fs::hard_link(&source, &balanced_source).map_err(|e| e.to_string())?;
    let accepted = crate::download::verification::video::verify(&balanced_source, &balanced_workspace, &expected,
        &lease, &Control::default(), Arc::new(|_| {}), "ffprobe.exe")?;
    assert_eq!((accepted.facts.video_width, accepted.facts.video_height), (Some(1920), Some(1080)));
    fs::write(evidence.join("result.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "source":source, "runner":std::env::current_exe().map_err(|e| e.to_string())?,
        "saver_cap":Quality::Saver.cap(), "saver_error":rejected,
        "balanced_cap":Quality::Balanced.cap(), "balanced_facts":accepted.facts,
        "scope":"Existing owned public sample, production verifier only, no network/download or output policy change"
    })).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
#[ignore = "Scheduled managed media check; requires AMEOW_RUNTIME_TEST_ROOT and AMEOW_MP4_NATIVE_ROOT"]
fn native_compatible_outputs_use_production_verifier_and_processing_cancel_settles() -> Result<(), String> {
    use std::{sync::atomic::{AtomicBool, Ordering}, thread, time::{Duration, Instant}};
    let root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
    let media_root = PathBuf::from(std::env::var("AMEOW_MP4_NATIVE_ROOT").map_err(|e| e.to_string())?);
    let requirements = composition::requirements();
    let lease = RuntimeManager::new(root.clone()).prepare(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})?;
    for name in ["copy", "audio", "video", "both", "silent", "multi-audio", "fast", "fast-vp8", "precise", "precise-multi", "merge", "sixty", "quicktime", "hdr-preserve"] {
        let result = read_metadata_file(&media_root.join(name).join("result.json"))?;
        let mut expected = selection::expectation(&result, Quality::Highest);
        apply_output(&mut expected, &result, None)?;
        let path = PathBuf::from(result["filepath"].as_str().ok_or("sample path missing")?);
        let workspace = media_root.join(name).join("production-verifier");
        fs::create_dir(&workspace).map_err(|e| e.to_string())?;
        let owned_path = workspace.join(path.file_name().ok_or("sample filename missing")?);
        fs::hard_link(&path, &owned_path).map_err(|e| e.to_string())?;
        let verified = if matches!(name, "fast" | "fast-vp8" | "precise" | "precise-multi") {
            crate::download::verification::video::verify_clip(&owned_path, &workspace, &expected, ClipRange { start_ms:1250, end_ms:4750, precise:name.starts_with("precise") }, Some(8.),
                &lease, &Control::default(), Arc::new(|_| {}), "ffprobe.exe")?
        } else {
            crate::download::verification::video::verify(&owned_path, &workspace, &expected, &lease, &Control::default(), Arc::new(|_| {}), "ffprobe.exe")?
        };
        assert_eq!(verified.facts.extension.as_deref(), Some(if name == "hdr-preserve" { "mkv" } else { "mp4" }));
        drop(verified);
    }
    let workspace = media_root.join("processing-cancel");
    fs::create_dir(&workspace).map_err(|e| e.to_string())?;
    let control = Control::default();
    let settled = Arc::new(Mutex::new(Vec::new()));
    let observed = settled.clone();
    let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4, media_observations:&Default::default(), authentication:None, workspace:&workspace, lease:&lease, requirements:&requirements, control:&control,
        observer:Arc::new(move |event| if let ProcessObservation::Settled(facts) = event { lock_facts(&observed).push(facts); }),
        admission:Arc::new(|_| Ok(())), events:Arc::new(|_| {}) };
    let source = media_root.join("vp9.mkv");
    let metadata = serde_json::json!({"id":"owned","title":"owned","extractor":"generic","extractor_key":"Generic",
        "url":url::Url::from_file_path(&source).map_err(|_| "file URL")?.as_str(),
        "protocol":"file","ext":"mkv","format_id":"owned","vcodec":"vp9","acodec":"opus"});
    let input = workspace.join("input.json");
    fs::write(&input, serde_json::to_vec(&metadata).unwrap()).map_err(|e| e.to_string())?;
    let mut args = engine_args(&context, &network::Route::Direct, Quality::Highest)?;
    let _guards = bounded_http::prepare(&mut args, &workspace, None, &metadata)?;
    args.extend(["--enable-file-urls".into(), "--no-simulate".into(), "--no-write-info-json".into(),
        "--output".into(), workspace.join("media.%(ext)s").display().to_string(), "--load-info-json".into(), input.display().to_string()]);
    let cancel = control.clone();
    let watch = workspace.join("media.compatible.temp.mp4");
    let stopped = Arc::new(AtomicBool::new(false));
    let stopping = stopped.clone();
    let watcher = thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(20) && !stopping.load(Ordering::SeqCst) {
            if fs::metadata(&watch).is_ok_and(|m| m.len() > 0) { cancel.cancel(); return true; }
            thread::sleep(Duration::from_millis(5));
        }
        false
    });
    let outcome = context.run(ManagedCommand { tool:"yt-dlp.exe", args, stdout_limit:65536, stderr_limit:65536, timeout:Some(Duration::from_secs(30)) }, None);
    stopped.store(true, Ordering::SeqCst);
    let cancelled_during_output = watcher.join().map_err(|_| "cancel watcher panicked")?;
    let outcome = outcome?;
    assert!(cancelled_during_output && control.is_cancelled());
    let encoding: Vec<serde_json::Value> = String::from_utf8_lossy(&outcome.stdout).lines()
        .filter_map(|line| line.strip_prefix("AMEOW_ENCODING="))
        .filter_map(|raw| serde_json::from_str(raw).ok()).collect();
    assert!(encoding.iter().any(|event| event["state"] == "begin"));
    assert!(!encoding.iter().any(|event| event["state"] == "recovery"), "cancellation never retries encoding");
    assert!(outcome.facts.resources_releasable());
    assert!(outcome.facts.total_processes >= 2);
    assert_eq!(lock_facts(&settled).len(), 1);
    let facts = &outcome.facts;
    fs::write(workspace.join("settlement.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "cancelled_after_output_open":cancelled_during_output,"root_pid":facts.root_pid,"total_processes":facts.total_processes,
        "root_waited":facts.root_waited,"job_active_zero":facts.job_active_zero,"stdout_reader_joined":facts.stdout_reader_joined,
        "stderr_reader_joined":facts.stderr_reader_joined,"callback_consumer_joined":facts.callback_consumer_joined
    })).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}

fn lock_facts(value: &Mutex<Vec<process_supervisor::SettlementFacts>>) -> std::sync::MutexGuard<'_, Vec<process_supervisor::SettlementFacts>> {
    crate::download::lock(value)
}
