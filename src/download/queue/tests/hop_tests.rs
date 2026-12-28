//! One invocation per case. scripts/test_format_hops.py owns the listeners and assertions.
use super::*;
use crate::download::{
    adapters::current_page::discover,
    current_page::{CaptureWire, CurrentPageContext, PageSubmission},
    network::test_support,
    work_identity::WorkSite,
};
use serde_json::json;

const WORK: &str = "http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4";
const INPUT: &str = "http://comparison.example.org/video";
const FIRST: &str = "http://v.xhscdn.com/owned.mp4";
const NEXT: &str = "http://second.xhscdn.com/owned.mp4";
const LAST: &str = "http://third.xhscdn.com/owned.mp4";
const AUTH: &str = "http://www.xiaohongshu.com/owned.mp4";

#[test]
#[ignore = "run via scripts/test_format_hops.py with owned loopback listeners"]
fn managed_format_hops() -> Result<(), String> {
    let env = |key| std::env::var(key).expect("missing fixture parameter");
    let mode = env("HOP_MODE");
    let case = env("HOP_CASE");
    let out = PathBuf::from(env("HOP_OUT"));
    assert!(
        out.canonicalize().unwrap().starts_with(
            std::env::current_dir()
                .unwrap()
                .join("evidence/phase5/hops")
                .canonicalize()
                .unwrap()
        )
    );
    let proxy = |key| {
        let port = env(key).parse::<u16>().unwrap();
        assert_ne!(port, 0);
        format!("http://127.0.0.1:{port}")
    };
    let a = proxy("HOP_A");
    let b = proxy("HOP_B");
    let mut routes: Vec<_> = [WORK, INPUT, FIRST, AUTH, NEXT]
        .into_iter()
        .map(|u| (u.to_owned(), a.clone()))
        .collect();
    if case != "deny" {
        routes.push((LAST.into(), if case == "switch" { b } else { a }));
    }
    let _route = test_support::managed_routes(routes);
    let (_root, backend, tools, mut lease, verified) = managed_queue_fixture(mode != "anonymous")?;
    let id = "68614ad6000000000b01f1a4";
    let page_url = WORK.replacen("http:", "https:", 1);
    let body = json!({"note":{"noteDetailMap":{(id):{"note":{"noteId":id,"type":"video","video":{"media":{"stream":{"h264":[{"masterUrl":FIRST,"width":1280,"height":720,"audioCodec":"aac"}]}}}}}}}});
    let wire = CaptureWire {
        site: WorkSite::Xiaohongshu,
        work_id: id.into(),
        tab_id: 1,
        document_id: "owned-hops".into(),
        page_epoch: 1,
        url: page_url.clone(),
        document_url: "https://www.xiaohongshu.com/explore".into(),
        body: body.to_string(),
    };
    let job = match mode.as_str() {
        "current" => backend.submit_current_page(PageSubmission {
            capture: wire,
            quality: None,
            exact_short_edge: None,
            cache_context: None,
        })?,
        "anonymous" => {
            fs::write(out.join("document.json"), body.to_string()).unwrap();
            backend.submit(WORK.into())?
        }
        "authorized" => {
            // Authenticated downloads re-extract the canonical URL, without --load-info-json.
            lease = verified;
            backend.submit(AUTH.into())?
        }
        "formats" => {
            let (_, page) = CurrentPageContext::validate(wire)?;
            page.attach_component(backend.shared.manager.extractor()?);
            let requirements = backend.shared.services.adapter.requirements().subset(&[
                "yt-dlp.exe",
                "ffmpeg.exe",
                "ffprobe.exe",
            ]);
            let discovery = discover(
                &page,
                tools.path(),
                requirements.environment(tools.path())?,
                &Control::default(),
                Arc::new(|_| {}),
            )?;
            let info = discovery.comparison_metadata(INPUT);
            assert_eq!(info["formats"][0]["url"], FIRST);
            fs::write(tools.path().join("managed-map.json"), info.to_string()).unwrap();
            backend.submit(INPUT.into())?
        }
        _ => panic!("unexpected mode"),
    };
    publish_available(&backend.shared, lease);
    let shared = backend.shared.clone();
    let owner = thread::spawn(move || dispatch(shared));
    let done = wait_until(&backend, |s| {
        s.jobs[0].phase.terminal() && s.jobs[0].resources_released && !s.jobs[0].slot_owned
    });
    backend.stop();
    let stopped = wait_until(&backend, |s| s.stopped);
    owner.join().unwrap();
    stopped?;
    let done = done.map_err(|_| "queue timeout")?;
    let row = &done.jobs[0];
    assert_eq!(
        (done.jobs.len(), row.job_id, row.attempt, row.terminal_count),
        (1, job, 1, 1)
    );
    let file = out.join("saved.mp4");
    assert!(!file.exists());
    if let Some(d) = &row.delivered {
        fs::copy(&d.path, file).unwrap();
    }
    let receipt = json!({"success":row.phase==JobPhase::Success,"code":row.failure.as_ref().map(|f|&f.code),"attempt":row.attempt,"terminals":row.terminal_count,"settled":row.resources_released,"sha256":row.delivered.as_ref().map(|d|&d.sha256)});
    fs::write(out.join("queue.json"), receipt.to_string()).unwrap();
    Ok(())
}

/// Both configurations exercise the production current-page yt-dlp command.
/// Only the verified optional aria2 lease differs; no comparison metadata is injected.
#[test]
#[ignore = "run via scripts/test_lean_transport.py with owned loopback listeners"]
fn managed_media_transport() -> Result<(), String> {
    let env = |key| std::env::var(key).expect("missing transport fixture parameter");
    let mode = env("MEDIA_MODE");
    let case = env("MEDIA_CASE");
    assert!(["current", "native"].contains(&mode.as_str()));
    assert!(["range", "no-range", "headers", "credentials", "proxy-fault", "canary", "rate", "cancel", "stop"].contains(&case.as_str()));
    let out = PathBuf::from(env("MEDIA_OUT")).canonicalize().unwrap();
    let allowed = std::env::current_dir().unwrap().join("evidence/phase5/managed-media/transport").canonicalize().unwrap();
    assert!(out.starts_with(&allowed));
    let proxy = |key| {
        let port = env(key).parse::<u16>().unwrap();
        assert_ne!(port, 0);
        format!("http://127.0.0.1:{port}")
    };
    let a = proxy("MEDIA_PROXY");
    let routes: Vec<_> = [WORK, FIRST, AUTH, NEXT, LAST].into_iter()
        .map(|url| (url.to_owned(), a.clone())).collect();
    let _routes = test_support::managed_routes(routes);
    let (_root, backend, _tools, _forwarder, mut lease) = managed_queue_fixture(true)?;
    // Publish the genuine verified tools, not the resolver forwarder returned
    // by the shared fixture. This submission must never need fake extraction.
    assert!(lease.file("yt-dlp.exe")?.canonicalize().unwrap().starts_with(&allowed));
    assert!(crate::download::runtime::hash(fs::File::open(lease.file("yt-dlp.exe")?).unwrap())?
        .eq_ignore_ascii_case(&crate::download::runtime::manifest()?.components.iter()
            .find(|c| c.name == "yt-dlp").ok_or("missing yt-dlp recommendation")?.files[0].sha256));
    assert!(!lease.files.contains_key("aria2c.exe"));
    if mode == "current" {
        let requirements = backend.shared.services.adapter.requirements().subset(&["aria2c.exe"]);
        assert!(requirements.contains("aria2c.exe"), "aria2 must be declared in this platform manifest");
        let manager = RuntimeManager::new(PathBuf::from(env("AMEOW_RUNTIME_TEST_ROOT")));
        let aria = manager.prepare_cached_observed(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})
            .map_err(|e| format!("aria cache: {e:?}"))?.ok_or("no pinned aria2 cache")?;
        assert!(aria.file("aria2c.exe")?.canonicalize().unwrap().starts_with(&allowed));
        assert!(crate::download::runtime::hash(fs::File::open(aria.file("aria2c.exe")?).unwrap())?
            .eq_ignore_ascii_case(&crate::download::runtime::manifest()?.components.iter()
                .find(|c| c.name == "aria2").ok_or("missing aria2 component")?.files[0].sha256));
        lease = RuntimeLease::with_optional(lease, vec![aria]);
    }
    let limit = if ["rate", "cancel", "stop"].contains(&case.as_str()) { Some(4_000_000) } else { None };
    backend.save_download_preferences(crate::download::settings::DownloadPreferences {
        concurrent_downloads: 1, connections_per_task: 4, bandwidth_limit_bytes_per_second: limit,
    })?;
    let id = "68614ad6000000000b01f1a4";
    let page_url = WORK.replacen("http:", "https:", 1);
    let body = json!({"note":{"noteDetailMap":{(id):{"note":{"noteId":id,"type":"video","video":{"media":{"stream":{"h264":[{"masterUrl":FIRST,"width":1280,"height":720,"audioCodec":"aac"}]}}}}}}}});
    let wire = CaptureWire { site: WorkSite::Xiaohongshu, work_id: id.into(), tab_id: 1,
        document_id: "owned-managed-media".into(), page_epoch: 1, url: page_url.clone(),
        document_url: "https://www.xiaohongshu.com/explore".into(), body: body.to_string() };
    if case == "credentials" {
        let mut injected = wire.clone();
        let mut rejected = body.clone();
        rejected["http_headers"] = json!({"Authorization":"Bearer OWNED_SYNTHETIC_ONLY",
            "Cookie":"owned=OWNED_SYNTHETIC_ONLY","Proxy-Authorization":"Basic OWNED_SYNTHETIC_ONLY"});
        injected.body = rejected.to_string();
        assert!(backend.submit_current_page(PageSubmission { capture: injected, quality: None,
            exact_short_edge: None, cache_context: None }).is_err(), "capture headers must be rejected");
        assert!(backend.snapshot().jobs.is_empty(), "rejected capture must not create a task");
    }
    let job = backend.submit_current_page(PageSubmission { capture: wire, quality: None, exact_short_edge: None, cache_context: None })?;
    publish_available(&backend.shared, lease);
    let started = Instant::now();
    let shared = backend.shared.clone();
    let owner = thread::spawn(move || dispatch(shared));
    let mut samples = Vec::new();
    let mut acted = false;
    let mut error = None;
    let done = loop {
        let view = backend.snapshot();
        let row = &view.jobs[0];
        if samples.last().is_none_or(|last: &serde_json::Value| last["revision"] != row.revision) {
            samples.push(json!({"ms":started.elapsed().as_millis(),"revision":row.revision,
                "phase":row.phase,"progress":row.transfer_progress}));
        }
        if !acted && ["cancel", "stop"].contains(&case.as_str())
            && row.transfer_progress.as_ref().is_some_and(|p| p.downloaded_bytes > 1_000_000) {
            if case == "cancel" { assert!(backend.cancel(job)); } else { backend.stop(); }
            acted = true;
        }
        if row.phase.terminal() && row.resources_released && !row.slot_owned { break view; }
        if started.elapsed() > Duration::from_secs(100) {
            error = Some(format!("transport timeout: {row:?}"));
            backend.stop();
            break view;
        }
        thread::sleep(Duration::from_millis(10));
    };
    backend.stop();
    let stopped = wait_until(&backend, |view| view.stopped);
    owner.join().unwrap();
    let row = &done.jobs[0];
    if let Some(delivered) = &row.delivered { fs::copy(&delivered.path, out.join("saved.mp4")).unwrap(); }
    let receipt = json!({"mode":mode,"case":case,"job":job,"phase":row.phase,
        "success":row.phase == JobPhase::Success,"code":row.failure.as_ref().map(|f| &f.code),
        "attempt":row.attempt,"terminals":row.terminal_count,"settled":row.resources_released,
        "slot_owned":row.slot_owned,"sha256":row.delivered.as_ref().map(|d| &d.sha256),
        "elapsed_ms":started.elapsed().as_millis(),"control_acted":acted,"limit":limit,
        "stopped":stopped.is_ok(),"samples":samples,"timeout":error});
    fs::write(out.join("queue.json"), serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    stopped?;
    if let Some(error) = error { return Err(error); }
    assert_eq!((done.jobs.len(), row.job_id, row.attempt, row.terminal_count), (1, job, 1, 1));
    assert!(row.resources_released && !row.slot_owned);
    match case.as_str() {
        "cancel" | "stop" => {
            assert!(acted, "control requires observed transfer progress first");
            assert_eq!(row.phase, JobPhase::Cancelled);
            assert!(row.delivered.is_none());
        }
        "canary" | "proxy-fault" => {
            assert_eq!(row.phase, JobPhase::Failure);
            assert!(row.failure.is_some() && row.delivered.is_none());
        }
        _ => {
            assert_eq!(row.phase, JobPhase::Success);
            assert!(row.delivered.is_some());
        }
    }
    Ok(())
}


// Synthetic site resolution, followed by the real production transfer, merge/cut and delivery.
#[test]
#[ignore = "owned loopback proxy and synthetic tracks required"]
fn managed_pasted_work() -> Result<(), String> {
    use crate::download::request::ClipRange;
    let mode = std::env::var("MEDIA_PASTE").unwrap();
    let (input, canonical, extractor, id) = match mode.as_str() {
        "layer" => ("https://weibo.com/newlogin?layerid=5381083499861662", "https://m.weibo.cn/status/5381083499861662", "Weibo", "5381083499861662"),
        "jingxuan" => ("https://www.douyin.com/jingxuan?modal_id=7000000000000000001", "https://www.douyin.com/video/7000000000000000001", "Douyin", "7000000000000000001"),
        "note" => ("https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4", "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4", "XiaoHongShu", "68614ad6000000000b01f1a4"),
        "split" | "clip" => (INPUT, INPUT, "Generic", "owned"),
        _ => panic!("unknown fixture"),
    };
    let out = PathBuf::from(std::env::var_os("MEDIA_OUT").unwrap()).canonicalize().unwrap();
    assert!(out.starts_with(std::env::current_dir().unwrap().join("evidence/phase5/managed-media").canonicalize().unwrap()));
    let port = std::env::var("MEDIA_PROXY").unwrap().parse::<u16>().unwrap();
    assert!(port > 0);
    let _routes = test_support::managed_fixture(vec![canonical.into()],format!("http://127.0.0.1:{port}"));
    let (_root, backend, tools, lease, _verified) = managed_queue_fixture(false)?;
    let av = json!({"format_id":"av","url":"http://media.example.org/full.mp4","protocol":"http","ext":"mp4","width":1280,"height":720,"vcodec":"h264","acodec":"aac"});
    let split = json!([
        {"format_id":"v","url":"http://media.example.org/video.mp4","protocol":"http","ext":"mp4","width":1280,"height":720,"vcodec":"h264","acodec":"none"},
        {"format_id":"a","url":"http://media.example.org/audio.m4a","protocol":"http","ext":"m4a","vcodec":"none","acodec":"aac"}
    ]);
    let formats = if mode == "split" {split} else {json!([av])};
    let info=json!({"extractor_key":extractor,"extractor":"fixture","title":"owned","id":id,"webpage_url":canonical,"duration":180,"formats":formats});
    fs::write(tools.path().join("managed-map.json"),info.to_string()).unwrap();
    let clip=(mode=="clip").then_some(ClipRange {start_ms:0,end_ms:3500,precise:false});
    let job=backend.submit_clip(input.into(),None,None,clip)?;
    publish_available(&backend.shared,lease);
    let shared=backend.shared.clone();
    let owner=thread::spawn(move||dispatch(shared));
    let done=wait_until(&backend,|s| s.jobs[0].phase.terminal() && s.jobs[0].resources_released && !s.jobs[0].slot_owned);
    backend.stop();
    let stopped=wait_until(&backend,|s|s.stopped);
    owner.join().unwrap();
    stopped?;
    let done=done?;
    let row=&done.jobs[0];
    assert_eq!((done.jobs.len(),row.job_id,row.attempt,row.terminal_count),(1,job,1,1));
    let receipt=json!({"mode":mode,"phase":row.phase,"code":row.failure.as_ref().map(|f|&f.code),"terminals":row.terminal_count,"released":row.resources_released,"sha256":row.delivered.as_ref().map(|f|&f.sha256)});
    fs::write(out.join("queue.json"),receipt.to_string()).unwrap();
    let file=row.delivered.as_ref().ok_or_else(||receipt.to_string())?;
    assert_eq!(row.phase, JobPhase::Success);
    assert!(!out.join("saved.mp4").exists());
    fs::copy(&file.path,out.join("saved.mp4")).unwrap();
    Ok(())
}

#[test]
#[ignore = "requires an owned loopback page, yt-dlp and FFmpeg fixtures"]
fn managed_balanced_local_delivery() -> Result<(), String> {
    let url = "http://example.com/owned";
    let port = std::env::var("AMEOW_BALANCED_PROXY").unwrap().parse::<u16>().unwrap();
    assert_ne!(port, 0);
    let _routes = test_support::managed_fixture(vec![url.into()], format!("http://127.0.0.1:{port}"));
    let root = tempfile::tempdir().unwrap();
    let backend = DownloadCoordinator::update_test_queue(root.path());
    // Only the fixture's tools and loopback proxy are injected. No resolver stub or cache marker.
    let mut lease = backend.shared.manager.prepare(
        &crate::download::runtime::TrustedRuntimeRequirements::empty(),
        &Control::default(), Arc::new(|_| {}), |_| {},
    )?;
    let files = &mut Arc::get_mut(&mut lease).unwrap().files;
    let engine = PathBuf::from(std::env::var_os("AMEOW_BALANCED_ENGINE").unwrap());
    let ffmpeg = PathBuf::from(std::env::var_os("AMEOW_BALANCED_FFMPEG").unwrap());
    assert!(engine.is_absolute() && ffmpeg.is_absolute());
    files.insert("yt-dlp.exe".into(), engine);
    for name in ["ffmpeg.exe", "ffprobe.exe"] { files.insert(name.into(), ffmpeg.join(name)); }
    for (name, path) in files.iter() {
        let expected = if name == "yt-dlp.exe" {
            std::env::var("AMEOW_BALANCED_SHA256").unwrap()
        } else {
            crate::download::runtime::manifest()?.components.into_iter().flat_map(|c| c.files)
                .find(|file| file.name == *name).unwrap().sha256
        };
        let actual = crate::download::runtime::hash(fs::File::open(path).unwrap())?;
        assert!(expected.eq_ignore_ascii_case(&actual));
    }
    publish_available(&backend.shared, lease);
    let job = backend.submit(url.into())?;
    let owner = backend.update_test_start_owner();
    let done = wait_until(&backend, |s| s.jobs[0].phase.terminal() && s.jobs[0].resources_released && !s.jobs[0].slot_owned);
    backend.stop();
    owner.join().unwrap();
    let done = done?;
    let row = &done.jobs[0];
    assert_eq!(row.accepted.intent.quality, Quality::Balanced);
    assert_eq!((done.jobs.len(), row.job_id, row.attempt, row.terminal_count), (1, job, 1, 1));
    let file = row.delivered.as_ref().ok_or_else(|| format!("{:?}", row.failure))?;
    assert_eq!(row.phase, JobPhase::Success);
    let out = PathBuf::from(std::env::var_os("AMEOW_BALANCED_OUT").unwrap());
    let mut saved = fs::File::create_new(out.join("saved.mp4")).unwrap();
    std::io::copy(&mut fs::File::open(&file.path).unwrap(), &mut saved).unwrap();
    println!("Balanced: one terminal, owner released, SHA256 {}", file.sha256);
    Ok(())
}

#[cfg(all(feature = "dev-tools", debug_assertions))]
#[path = "aria2_slim.rs"]
mod aria2_slim;
