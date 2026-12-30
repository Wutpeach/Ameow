//! Explicit loopback exercise with the real transfer, progress, verification and publish paths.
use super::*;
use crate::download::{adapters::yt_dlp::route_tests, network::test_support};
use serde_json::json;

#[test]
#[ignore = "Owned loopback proxy, prepared tools and fresh output root required"]
fn managed_skip_encoding() -> Result<(), String> {
    let env = |key| std::env::var(key).expect("missing fixture input");
    let out = PathBuf::from(env("AMEOW_SKIP_OUT"));
    fs::create_dir(&out).map_err(|e| e.to_string())?;
    let split = env("AMEOW_SKIP_SOURCE") == "split";
    let action = env("AMEOW_SKIP_ACTION");
    let cancel = action == "cancel";
    let fail_save = action == "fail-save";
    let input = "http://comparison.example.org/video";
    let v = "http://media.example.org/video.mp4";
    let a = "http://media.example.org/audio.m4a";
    let port = env("AMEOW_SKIP_PORT").parse::<u16>().unwrap();
    let _route = test_support::managed_fixture(vec![input.into(), v.into(), a.into()], format!("http://127.0.0.1:{port}"));
    let (tools, mut lease) = route_tests::dispatch_fixture()?;
    let root = tempfile::tempdir().unwrap();
    let backend = DownloadCoordinator::update_test_queue(root.path());
    lock(&backend.shared.model).settings.encoding = crate::download::encoding::EncodingPreference::Cpu;
    let requirements = backend.shared.services.adapter.requirements().subset(crate::download::request::VIDEO_TOOLS);
    let manager = RuntimeManager::new(PathBuf::from(env("AMEOW_RUNTIME_TEST_ROOT")));
    let verified = manager.prepare_cached_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})
        .map_err(|_| "cache validation")?.ok_or("no verified tools")?;
    fs::write(tools.path().join("managed-real-ytdlp.txt"), verified.file("yt-dlp.exe")?.to_string_lossy().as_bytes()).unwrap();
    let files = &mut Arc::get_mut(&mut lease).unwrap().files;
    files.remove("aria2c.exe");
    for name in ["ffmpeg.exe", "ffprobe.exe"] { files.insert(name.into(), verified.file(name)?); }
    let mut formats = vec![json!({"format_id":"v","url":v,"protocol":"http","ext":"mp4",
        "width":1280,"height":720,"vcodec":"mpeg4","acodec":if split {"none"} else {"aac"}})];
    if split { formats.push(json!({"format_id":"a","url":a,"protocol":"http","ext":"m4a","vcodec":"none","acodec":"aac"})); }
    let info = json!({"id":"owned","title":"Owned skip","extractor":"generic","extractor_key":"Generic",
        "webpage_url":input,"formats":formats});
    fs::write(tools.path().join("managed-map.json"), info.to_string()).unwrap();
    let job = backend.submit_clip(input.into(), None, Some(out.clone()), None)?;
    publish_available(&backend.shared, lease);
    let owner = backend.update_test_start_owner();
    let ready = wait_until(&backend, |s| s.jobs[0].phase.terminal() || s.jobs[0].transfer_progress.as_ref()
        .is_some_and(|p| p.skip_id.is_some() && p.fraction.is_some()))?;
    let row = &ready.jobs[0];
    let sample = row.transfer_progress.as_ref().expect("encoding never became available");
    let token = sample.skip_id.unwrap();
    let click = |job, attempt, skip_id| matches!(backend.apply(QueueCommand::SkipEncoding { job, attempt, skip_id }), CommandReply::Applied(true));
    assert!(!click(job + 1, 1, token) && !click(job, 2, token) && !click(job, 1, token ^ 1));
    if let Some(path) = std::env::var_os("AMEOW_SKIP_BRIDGE") {
        let path = PathBuf::from(path);
        fs::write(path.with_extension("json"), json!({"job":job,"attempt":row.attempt,"skip_id":token,
            "fraction":sample.fraction,"rate":sample.media_speed}).to_string()).unwrap();
        let start = Instant::now();
        while !path.exists() && start.elapsed() < Duration::from_secs(6) { thread::sleep(Duration::from_millis(10)); }
        let expected = if cancel { format!("cancel {job}") } else { format!("skip {job} 1 {token}") };
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
    }
    if fail_save {
        // The fixture owns this fresh empty destination. Prevent recreation as a directory.
        fs::remove_dir(&out).unwrap();
        fs::write(&out, b"occupied").unwrap();
    }
    if cancel { assert!(backend.cancel(job)); } else { assert!(click(job, 1, token)); }
    assert!(!click(job, 1, token));
    let done = wait_until(&backend, |s| s.jobs[0].phase.terminal() && s.jobs[0].resources_released && !s.jobs[0].slot_owned)?;
    backend.stop();
    wait_until(&backend, |s| s.stopped)?;
    owner.join().unwrap();
    let row = &done.jobs[0];
    eprintln!("phase {:?}, failure {:?}, delivered {:?}", row.phase, row.failure, row.delivered);
    assert_eq!((row.attempt, row.terminal_count), (1, 1));
    if fail_save {
        assert_eq!(row.phase, JobPhase::Failure);
        assert!(row.delivered.is_none());
        assert_eq!(fs::read(out).unwrap(), b"occupied");
        return Ok(());
    }
    assert_eq!(row.phase, if cancel { JobPhase::Cancelled } else { JobPhase::Success });
    assert_eq!(row.delivered.is_some(), !cancel);
    assert_eq!(fs::read_dir(&out).unwrap().count(), usize::from(!cancel));
    assert!(!click(job, 1, token));
    Ok(())
}
