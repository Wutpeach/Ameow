use super::*;
use crate::download::{
    adapter::{ExecutionContext, ManagedCommand},
    runtime::{RuntimeManager, TrustedRuntimeRequirements},
};
use std::{fs, path::PathBuf};

#[test]
#[ignore = "Requires isolated pinned runtime and generated video32.mp4 via AMEOW_NETWORK_PROBE_ROOT"]
fn genuine_aria_fragments_and_ffmpeg_sections_keep_the_managed_proxy() -> Result<(), String> {
    let root = PathBuf::from(std::env::var("AMEOW_NETWORK_PROBE_ROOT").map_err(|e| e.to_string())?);
    let requirements = TrustedRuntimeRequirements::compiled(
        &[
            (
                "yt-dlp.exe",
                &["--ignore-config", "--no-plugin-dirs", "--version"],
            ),
            ("aria2c.exe", &["--version"]),
            ("ffmpeg.exe", &["-version"]),
            ("ffprobe.exe", &["-version"]),
        ],
        &[],
    );
    let lease = RuntimeManager::new(root.join("runtime")).prepare(
        &requirements,
        &Control::default(),
        Arc::new(|_| {}),
        |_| {},
    )?;
    let video = fs::read(root.join("video32.mp4")).map_err(|e| e.to_string())?;
    let mut receipts = Vec::new();
    for (mode, connections) in [
        ("aria", 1),
        ("aria", 4),
        ("fragments", 1),
        ("fragments", 4),
        ("section", 4),
    ] {
        let payload = if mode == "fragments" {
            vec![0x5a; 200_000]
        } else {
            video.clone()
        };
        let server = Server::with_payload(payload.clone(), None);
        let bandwidth = Bandwidth::new(Some(2_000_000));
        let workspace = tempfile::Builder::new()
            .prefix(&format!("native-{mode}-{connections}-"))
            .tempdir_in(&root)
            .map_err(|e| e.to_string())?
            .keep();
        let metadata = if mode == "fragments" {
            serde_json::json!({"id":"owned", "title":"owned", "extractor":"generic", "extractor_key":"Generic", "ext":"mp4",
                "url":format!("http://{}/media",server.address),"protocol":"http_dash_segments", "format_id":"native-fragments",
                "fragments":(0..8).map(|n|serde_json::json!({"url":format!("http://{}/media/{n}",server.address)})).collect::<Vec<_>>()})
        } else {
            serde_json::json!({"id":"owned", "title":"owned", "extractor":"generic", "extractor_key":"Generic", "ext":"mp4",
            "url":format!("http://{}/media.mp4",server.address), "protocol":"http", "format_id":"native", "vcodec":"h264", "acodec":"none", "duration":32})
        };
        let info = workspace.join("info.json");
        fs::write(&info, serde_json::to_vec(&metadata).unwrap()).map_err(|e| e.to_string())?;
        let control = Control::default();
        let context = ExecutionContext { extractor: None, current_page: None,
            bandwidth: Some((&bandwidth, 1)),
            connections_per_task: connections,
            media_observations: &Default::default(),
            authentication: None,
            workspace: &workspace,
            lease: &lease,
            requirements: &requirements,
            control: &control,
            observer: Arc::new(|_| {}),
            admission: Arc::new(|_| Ok(())),
            events: Arc::new(|_| {}),
        };
        let output = workspace.join("media.mp4");
        let mut args = vec![
            "--ignore-config".into(),
            "--no-plugin-dirs".into(),
            "--proxy".into(),
            String::new(),
            "--no-simulate".into(),
            "--no-part".into(),
            "--no-mtime".into(),
            "--no-write-info-json".into(),
            "--fixup".into(),
            "never".into(),
            "--ffmpeg-location".into(),
            lease
                .file("ffmpeg.exe")?
                .parent()
                .unwrap()
                .display()
                .to_string(),
            "--output".into(),
            output.display().to_string(),
            "--load-info-json".into(),
            info.display().to_string(),
        ];
        crate::download::adapters::yt_dlp::aria2::append_args(
            &mut args,
            context.optional_tool("aria2c.exe"),
            mode == "section",
            connections,
        );
        if mode == "section" {
            args.extend([
                "--download-sections".into(),
                "*0-2".into(),
                "--downloader-args".into(),
                "ffmpeg_i:-seekable 1 -xerror".into(),
            ]);
        }
        let outcome = context.run(
            ManagedCommand {
                tool: "yt-dlp.exe",
                args,
                stdout_limit: 65536,
                stderr_limit: 65536,
                timeout: Some(Duration::from_secs(45)),
            },
            None,
        )?;
        fs::write(workspace.join("stdout.log"), &outcome.stdout).map_err(|e| e.to_string())?;
        fs::write(workspace.join("stderr.log"), &outcome.stderr).map_err(|e| e.to_string())?;
        assert_eq!(
            outcome.exit_code,
            0,
            "{mode}/{connections}: {}",
            String::from_utf8_lossy(&outcome.stderr)
        );
        assert!(outcome.facts.resources_releasable());
        let received = fs::read(&output).map_err(|e| e.to_string())?;
        if mode == "section" {
            assert!(!received.is_empty());
        } else {
            assert_eq!(
                received,
                if mode == "fragments" {
                    payload.repeat(8)
                } else {
                    payload
                }
            );
        }
        let peak = server.peak.load(Ordering::Acquire);
        if mode != "section" {
            assert!(
                peak <= usize::from(connections),
                "{mode} concurrency {peak} exceeds {connections}"
            );
            if connections == 4 {
                assert!(peak >= 2, "{mode} must really transfer concurrently");
            }
        }
        receipts.push(serde_json::json!({"mode":mode,"connections":connections,"observed_peak_origin_requests":peak,
            "output_bytes":received.len(),"processes":outcome.facts.total_processes,"resources_releasable":true,"workspace":workspace}));
    }
    fs::write(
        root.join("native-paths-receipt.json"),
        serde_json::to_vec_pretty(&receipts).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    eprintln!("{}", serde_json::to_string(&receipts).unwrap());
    Ok(())
}

#[test]
#[ignore = "Requires isolated pinned runtime via AMEOW_NETWORK_PROBE_ROOT"]
fn genuine_concurrent_ytdlp_transfers_use_the_same_aggregate_budget() -> Result<(), String> {
    let root = PathBuf::from(std::env::var("AMEOW_NETWORK_PROBE_ROOT").map_err(|e| e.to_string())?);
    let requirements = TrustedRuntimeRequirements::compiled(
        &[
            (
                "yt-dlp.exe",
                &["--ignore-config", "--no-plugin-dirs", "--version"],
            ),
        ],
        &[],
    );
    let lease = RuntimeManager::new(root.join("runtime")).prepare(
        &requirements,
        &Control::default(),
        Arc::new(|_| {}),
        |_| {},
    )?;
    let server = Server::start(300_000);
    let bandwidth = Bandwidth::new(Some(200_000));
    let mut owners = Vec::new();
    for (job, tool) in [(1, "yt-dlp.exe"), (2, "yt-dlp.exe")] {
        let workspace = tempfile::Builder::new()
            .prefix("native-transfer-")
            .tempdir_in(&root)
            .map_err(|e| e.to_string())?
            .keep();
        let url = format!("http://{}/media.jpg", server.address);
        let args = if job == 1 {
            let metadata = serde_json::json!({"id":"owned", "title":"owned", "extractor":"generic", "extractor_key":"Generic",
                "url":url, "protocol":"http", "ext":"mp4", "format_id":"native", "vcodec":"unknown", "acodec":"unknown",
                "future_native_field":{"preserve":true}});
            let path = workspace.join("info.json");
            fs::write(&path, serde_json::to_vec(&metadata).unwrap()).map_err(|e| e.to_string())?;
            vec![
                "--ignore-config".into(),
                "--no-plugin-dirs".into(),
                "--proxy".into(),
                String::new(),
                "--no-simulate".into(),
                "--no-part".into(),
                "--no-mtime".into(),
                "--no-write-info-json".into(),
                "--output".into(),
                workspace.join("media.mp4").display().to_string(),
                "--load-info-json".into(),
                path.display().to_string(),
            ]
        } else {
            vec![
                "--config-ignore".into(),
                "--proxy".into(),
                String::new(),
                "--destination".into(),
                workspace.join("output").display().to_string(),
                "-o".into(),
                "extractor.ytdl.enabled=false".into(),
                "-o".into(),
                "downloader.ytdl.enabled=false".into(),
                url,
            ]
        };
        let (requirements, lease, bandwidth) =
            (requirements.clone(), lease.clone(), bandwidth.clone());
        owners.push(thread::spawn(move || -> Result<serde_json::Value, String> {
            let observations = Default::default();
            let control = Control::default();
            let context = ExecutionContext { extractor: None, current_page: None, bandwidth:Some((&bandwidth,job)), connections_per_task:4,
                media_observations:&observations, authentication:None, workspace:&workspace, lease:&lease, requirements:&requirements,
                control:&control, observer:Arc::new(|_| {}), admission:Arc::new(|_| Ok(())), events:Arc::new(|_| {}) };
            let outcome = context.run(ManagedCommand { tool, args, stdout_limit:65536, stderr_limit:65536, timeout:Some(Duration::from_secs(30)) }, None)?;
            fs::write(workspace.join("stdout.log"), &outcome.stdout).map_err(|e| e.to_string())?;
            fs::write(workspace.join("stderr.log"), &outcome.stderr).map_err(|e| e.to_string())?;
            assert_eq!(outcome.exit_code, 0, "{tool}: {}", String::from_utf8_lossy(&outcome.stderr));
            assert!(outcome.facts.resources_releasable());
            let media = if job == 1 { workspace.join("media.mp4") }
                else { fs::read_dir(workspace.join("output")).unwrap().flat_map(|entry| {
                    let path = entry.unwrap().path();
                    if path.is_dir() { fs::read_dir(path).unwrap().map(|entry| entry.unwrap().path()).collect::<Vec<_>>() } else { vec![path] }
                }).find(|path| path.is_file()).ok_or("missing gallery output")? };
            assert_eq!(fs::read(&media).map_err(|e| e.to_string())?, vec![0x5a; 300_000]);
            Ok(serde_json::json!({"engine":tool,"bytes":300000,"sha256":crate::download::runtime::hash(fs::File::open(&media).unwrap())?,
                "workspace":workspace,"resources_releasable":outcome.facts.resources_releasable()}))
        }));
    }
    let mut receipts = Vec::new();
    for owner in owners {
        receipts.push(owner.join().unwrap()?);
    }
    let elapsed = lock(&server.first_request).unwrap().elapsed();
    assert!(
        elapsed >= Duration::from_millis(2800),
        "600k must share one 200k/s budget after first origin request, got {elapsed:?}"
    );
    let receipt = serde_json::json!({"scope":"actual pinned downloader HTTP transfers; generated bytes, no media decoding or native user UX claim",
        "total_bytes":600000,"aggregate_limit_bytes_per_second":200000,"elapsed_from_first_origin_request_ms":elapsed.as_millis(),"engines":receipts});
    fs::write(
        root.join("native-transfer-receipt.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    eprintln!("{receipt}");
    Ok(())
}
