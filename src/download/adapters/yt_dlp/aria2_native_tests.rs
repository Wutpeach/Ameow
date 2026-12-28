use super::super::*;
use crate::download::{process_supervisor::Control, request::Quality, runtime::RuntimeManager};
use std::{io::Write, net::{TcpListener, TcpStream}, sync::atomic::{AtomicBool, AtomicUsize, Ordering}, thread, time::Duration};

struct Server {
    address: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    requests: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    proxy_requests: Arc<AtomicUsize>,
}
impl Server {
    fn start(video: Vec<u8>, audio: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let requests = Arc::new(AtomicUsize::new(0));
        let counted = requests.clone();
        let peak = Arc::new(AtomicUsize::new(0));
        let recorded_peak = peak.clone();
        let proxy_requests = Arc::new(AtomicUsize::new(0));
        let proxy_counted = proxy_requests.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let video = Arc::new(video);
        let audio = Arc::new(audio);
        let thread = thread::spawn(move || {
            let mut workers = Vec::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                if stopping.load(Ordering::SeqCst) { break; }
                let (video, audio, active, peak, requests, proxy) = (video.clone(), audio.clone(), active.clone(), recorded_peak.clone(), counted.clone(), proxy_counted.clone());
                workers.push(thread::spawn(move || {
                    let serving = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(serving, Ordering::SeqCst);
                    requests.fetch_add(1, Ordering::SeqCst);
                    let _ = serve(&mut stream, &video, &audio, &proxy);
                    active.fetch_sub(1, Ordering::SeqCst);
                }));
            }
            for worker in workers { worker.join().unwrap(); }
            assert_eq!(active.load(Ordering::SeqCst), 0);
        });
        Self { address, stop, thread: Some(thread), requests, peak, proxy_requests }
    }
}
fn serve(stream: &mut TcpStream, video: &[u8], audio: &[u8], proxy: &AtomicUsize) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut request = Vec::new();
    let mut byte = [0];
    while request.len() < 16384 && !request.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 { return Ok(()); }
        request.push(byte[0]);
    }
    let request = String::from_utf8_lossy(&request);
    if request.starts_with("GET http://") { proxy.fetch_add(1, Ordering::SeqCst); }
    if request.lines().next().unwrap_or("").contains("/fail") {
        return stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    if !request.contains("owned_cookie=synthetic") || !request.contains("Authorization: Bearer synthetic") {
        return stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    let data = if request.lines().next().unwrap_or("").contains("/audio") { audio } else { video };
    let range = request.lines().find_map(|line| line.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("Range")))
        .and_then(|(_, v)| v.trim().strip_prefix("bytes="))
        .and_then(|v| v.split_once('-'))
        .and_then(|(a, b)| Some((a.parse::<usize>().ok()?, if b.is_empty() { data.len()-1 } else { b.parse().ok()? })));
    let (start, end) = range.unwrap_or((0, data.len()-1));
    let end = end.min(data.len()-1);
    if start > end { return Ok(()); }
    let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n", end-start+1)?;
    if range.is_some() { write!(stream, "Content-Range: bytes {start}-{end}/{}\r\n", data.len())?; }
    stream.write_all(b"\r\n")?;
    for chunk in data[start..=end].chunks(16384) {
        stream.write_all(chunk)?;
        stream.flush()?;
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
        self.thread.take().unwrap().join().unwrap();
    }
}

#[test]
#[ignore = "Requires task-owned runtime and generated video32.mp4/audio32.m4a via AMEOW_RUNTIME_TEST_ROOT and AMEOW_ARIA_NATIVE_ROOT"]
fn managed_aria_transfer_progress_merge_cancel_and_failure() -> Result<(), String> {
    let root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
    let fixture = PathBuf::from(std::env::var("AMEOW_ARIA_NATIVE_ROOT").map_err(|e| e.to_string())?);
    let requirements = TrustedRuntimeRequirements::compiled(&[
        ("yt-dlp.exe", &["--ignore-config", "--no-plugin-dirs", "--version"]),
        ("ffmpeg.exe", &["-version"]), ("ffprobe.exe", &["-version"]),
        ("aria2c.exe", &["--version"]),
    ], &[]);
    let lease = RuntimeManager::new(root).prepare(&requirements, &Control::default(), Arc::new(|_| {}), |_| {})?;
    assert!(!requirements.contains("deno.exe"));
    assert!(lease.file("deno.exe").is_err(), "use a genuine no-Deno lease");
    let video = fs::read(fixture.join("media/video32.mp4")).map_err(|e| e.to_string())?;
    let audio = fs::read(fixture.join("media/audio32.m4a")).map_err(|e| e.to_string())?;
    assert!(video.len() > 4 * 1024 * 1024);
    let server = Server::start(video, audio);
    let mut receipts = Vec::new();
    for mode in ["merge", "http-proxy", "cancel", "failure"] {
        let workspace = tempfile::Builder::new().prefix(&format!("native-{mode}-"))
            .tempdir_in(&fixture).map_err(|e| e.to_string())?.keep();
        eprintln!("Managed aria {mode} workspace: {}", workspace.display());
        let control = Control::default();
        let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4, media_observations:&Default::default(), authentication:None,
            workspace:&workspace, lease:&lease, requirements:&requirements, control:&control,
            observer:Arc::new({
                let path = workspace.join("process-observations.log");
                move |event| {
                    let mut log = fs::OpenOptions::new().append(true).create(true).open(&path).unwrap();
                    writeln!(log, "{event:?}").unwrap();
                }
            }), admission:Arc::new(|_| Ok(())), events:Arc::new(|_| {}) };
        let stream = |id: &str, path: &str, ext: &str, video: &str, audio: &str| serde_json::json!({
            "id":"owned", "title":"owned", "extractor":"generic", "extractor_key":"Generic",
            "url":format!("http://{}{path}", server.address), "protocol":"http", "ext":ext, "format_id":id,
            "vcodec":video,"acodec":audio,"width":320,"height":180,"fps":24,"duration":32,
            "http_headers":{"Authorization":"Bearer synthetic"}
        });
        let video = stream("v", if mode == "failure" { "/fail" } else { "/video" }, "mp4", "h264", "none");
        let metadata = if mode == "merge" {
            let mut info = video.clone();
            info["format_id"] = serde_json::json!("v+a");
            info["requested_formats"] = serde_json::json!([video, stream("a", "/audio", "m4a", "none", "aac")]);
            info["formats"] = info["requested_formats"].clone();
            info
        } else { video };
        fs::write(workspace.join(RESOLVED_FILE), serde_json::to_vec(&metadata).unwrap()).map_err(|e| e.to_string())?;
        for name in [SELECTION_FILE, "final-object.txt"] {
            fs::OpenOptions::new().write(true).create_new(true).open(workspace.join(name)).map_err(|e| e.to_string())?;
        }
        fs::write(workspace.join("cookies.txt"), b"# Netscape HTTP Cookie File\n127.0.0.1\tFALSE\t/\tFALSE\t0\towned_cookie\tsynthetic\n").map_err(|e| e.to_string())?;
        let route = if mode == "http-proxy" { network::Route::Proxy(format!("http://{}", server.address)) } else { network::Route::Direct };
        let mut args = engine_args(&context, &route, Quality::Highest)?;
        assert!(!args.iter().any(|arg| arg.starts_with("deno:")));
        super::append_args(&mut args, context.optional_tool("aria2c.exe"), false, context.connections_per_task);
        let _guards = bounded_http::prepare(&mut args, &workspace, None, &metadata)?;
        args.extend(["--cookies".into(), workspace.join("cookies.txt").display().to_string(),
            "--no-simulate".into(), "--no-write-info-json".into(), "--newline".into(), "--progress".into(),
            "--output-na-placeholder".into(), "null".into(), "--progress-template".into(), progress::DOWNLOAD_TEMPLATE.into(),
            "--output".into(), workspace.join("media.%(ext)s").display().to_string(),
            "--print-to-file".into(), format!("before_dl:{SELECTION_PREFIX}%()j"), workspace.join(SELECTION_FILE).display().to_string(),
            "--print-to-file".into(), "after_move:%()j".into(), workspace.join(TRANSFER_INFO_FILE).display().to_string(),
            "--print-to-file".into(), "after_move:AMEOW_FINAL=%(filepath)j".into(), workspace.join("final-object.txt").display().to_string(),
            "--load-info-json".into(), workspace.join(RESOLVED_FILE).display().to_string()]);
        let samples = Arc::new(Mutex::new(Vec::new()));
        let observed = samples.clone();
        let cancel = control.clone();
        let output = Arc::new(move |event| {
            if let ProcessObservation::Output { text, .. } = event {
                for line in text.lines() {
                    if let Some(line) = line.strip_prefix("AMEOW_PROGRESS=")
                        && let Ok(sample) = serde_json::from_str::<Value>(line) {
                        if mode == "cancel" && sample["status"] == "downloading" && sample["downloaded_bytes"].as_u64().unwrap_or(0) > 0 { cancel.cancel(); }
                        crate::download::lock(&observed).push(sample);
                    }
                }
            }
        });
        let command = ManagedCommand { tool:"yt-dlp.exe", args, stdout_limit:65536, stderr_limit:65536, timeout:Some(Duration::from_secs(45)) };
        #[cfg(target_os = "macos")]
        let outcome = context.run_ytdlp(command, InvocationPhase::Transfer, Some(&metadata), Some(output))?;
        #[cfg(not(target_os = "macos"))]
        let outcome = context.run(command, Some(output))?;
        fs::write(workspace.join("stdout.log"), &outcome.stdout).map_err(|e| e.to_string())?;
        fs::write(workspace.join("stderr.log"), &outcome.stderr).map_err(|e| e.to_string())?;
        assert!(outcome.facts.resources_releasable(), "{mode}");
        assert!(outcome.facts.total_processes >= 2, "{mode}");
        let samples = crate::download::lock(&samples);
        let mut delivered = Value::Null;
        if matches!(mode, "merge" | "http-proxy") {
            assert_eq!(outcome.exit_code, 0, "{}", String::from_utf8_lossy(&outcome.stderr));
            assert!(samples.iter().filter(|s| s["status"] == "downloading" && s["downloaded_bytes"].as_u64().unwrap_or(0) > 0).count() >= 2);
            if mode == "merge" { assert!(samples.iter().any(|s| s["format_id"] == "a" && s["status"] == "finished")); }
            else { assert!(server.proxy_requests.load(Ordering::SeqCst) > 0); }
            let metadata = read_metadata_file(&workspace.join(TRANSFER_INFO_FILE))?;
            let mut expected = selection::expectation(&metadata, Quality::Highest);
            expected.output = Some(output_expectation(&metadata)?);
            let path = PathBuf::from(metadata["filepath"].as_str().ok_or("missing output")?);
            assert_eq!(parse_final_record(&fs::read(workspace.join("final-object.txt")).map_err(|e| e.to_string())?)?, path);
            assert!(!read_selections(&workspace.join(SELECTION_FILE))?.is_empty());
            let verified = crate::download::verification::video::verify(&path, &workspace, &expected, &lease, &Control::default(), Arc::new(|_| {}), "ffprobe.exe")?;
            assert_eq!(verified.facts.extension.as_deref(), Some("mp4"));
            assert_eq!(verified.facts.audio_present, mode == "merge");
            assert!(server.peak.load(Ordering::SeqCst) >= 4);
            let output = fixture.join("delivered");
            fs::create_dir_all(&output).map_err(|e| e.to_string())?;
            let mut stage = crate::download::output::DestinationStage::create(&verified, &output, 1)?;
            stage.fill(&verified)?;
            let published = stage.publish(&output, &format!("owned-{mode}"))?;
            assert_eq!(crate::download::runtime::hash(File::open(&published).map_err(|e| e.to_string())?)?, verified.sha256);
            delivered = serde_json::json!({"path":published,"bytes":verified.bytes,"sha256":verified.sha256,"facts":verified.facts});
        } else {
            assert_ne!(outcome.exit_code, 0);
            assert_eq!(control.is_cancelled(), mode == "cancel");
            assert!(!workspace.join(TRANSFER_INFO_FILE).exists());
            if mode == "failure" { assert!(String::from_utf8_lossy(&outcome.stderr).contains("403")); }
        }
        #[cfg(target_os = "macos")]
        let cancellation_receipt = if matches!(mode, "cancel" | "failure") {
            let cancelled = mode == "cancel";
            if cancelled { assert_eq!(outcome.exit_code, 130); }
            let receipt = read_metadata_file(&workspace.join(if cancelled { "transfer-cancel.json" } else { "transfer-failure.json" }))?;
            assert_eq!(receipt["kind"], if cancelled { "cancelled" } else { "failed" });
            if !cancelled { assert_eq!(receipt["exit_code"], outcome.exit_code); }
            for key in ["work_creation_closed", "workers_joined", "direct_children_waited"] { assert_eq!(receipt[key], true); }
            receipt
        } else { Value::Null };
        #[cfg(not(target_os = "macos"))]
        let cancellation_receipt = Value::Null;
        receipts.push(serde_json::json!({"mode":mode,"exit_code":outcome.exit_code,"samples":*samples,"delivered":delivered,
            "cancellation_receipt":cancellation_receipt,"deno_in_lease":false,
            "processes":outcome.facts.total_processes,"resources_releasable":outcome.facts.resources_releasable(),
            "root_waited":outcome.facts.root_waited,"job_active_zero":outcome.facts.job_active_zero,
            "stdout_reader_joined":outcome.facts.stdout_reader_joined,"stderr_reader_joined":outcome.facts.stderr_reader_joined}));
        fs::write(fixture.join("native-transfer-receipt.json"), serde_json::to_vec_pretty(&receipts).unwrap()).map_err(|e| e.to_string())?;
        drop(samples);
        drop(_guards);
        fs::remove_dir_all(&workspace).map_err(|e| e.to_string())?;
        assert!(!workspace.exists());
    }
    receipts.push(serde_json::json!({"requests":server.requests.load(Ordering::SeqCst),"peak_requests":server.peak.load(Ordering::SeqCst),"proxy_requests":server.proxy_requests.load(Ordering::SeqCst)}));
    drop(server);
    fs::write(fixture.join("native-transfer-receipt.json"), serde_json::to_vec_pretty(&receipts).unwrap()).map_err(|e| e.to_string())?;
    Ok(())
}
