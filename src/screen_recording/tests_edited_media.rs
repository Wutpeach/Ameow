use super::*;

#[test]
fn capture_backlog_stops_only_after_sustained_writer_delay() {
    let mut backlog = CaptureBacklog::default();
    let secs = Duration::from_secs;
    assert!(!backlog.is_sustained(secs(0), secs(2), 0, 60));
    assert!(!backlog.is_sustained(secs(1), secs(3), 0, 60));
    assert!(backlog.is_sustained(secs(2), secs(4), 0, 60));

    assert!(!backlog.is_sustained(secs(3), secs(4), 240, 60));
    assert!(!backlog.is_sustained(secs(4), secs(6), 240, 60));
    assert!(!backlog.is_sustained(secs(5), secs(7), 420, 60));
    assert!(!backlog.is_sustained(secs(6), secs(9), 420, 60));
    assert!(!backlog.is_sustained(secs(7), secs(10), 420, 60));
    assert!(backlog.is_sustained(secs(8), secs(11), 420, 60));
}

#[test]
fn capture_backlog_allows_static_sources_and_a_frozen_pause_clock() {
    let mut backlog = CaptureBacklog::default();
    for second in 0..30 {
        assert!(!backlog.is_sustained(
            Duration::from_secs(second),
            Duration::from_secs(second),
            second * 30,
            30,
        ));
    }
    for second in 30..60 {
        assert!(!backlog.is_sustained(
            Duration::from_secs(second),
            Duration::from_secs(30),
            900,
            30,
        ));
    }
}

#[cfg(windows)]
#[test]
fn capture_stop_deadline_leaves_time_to_seal_the_source_after_eof() {
    use std::os::windows::process::CommandExt;
    let root = tempfile::tempdir().unwrap();
    let sink = Arc::new(
        NativeSink::new(
            &RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: root.path().into(),
                system_audio: false,
                fps: 30,
            },
            root.path().into(),
        )
        .unwrap(),
    );
    let child = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::OpenStandardInput().CopyTo([IO.Stream]::Null); [IO.File]::WriteAllText('sealed.txt', 'sealed')",
        ])
        .current_dir(root.path())
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process = StreamingProcess::new(child).unwrap();
    let input = lock(&process.child).stdin.take().unwrap();
    let monitor = CaptureWatchdog::start(&process, sink.clone(), Duration::from_secs(3));
    sink.request_stop();
    let started = Instant::now();
    while !monitor.drain.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(4) {
        thread::sleep(Duration::from_millis(10));
    }
    drop(input);
    let status = lock(&process.child).wait().unwrap();
    drop(monitor);
    process.verify_settled().unwrap();
    assert!(
        status.success(),
        "the encoder must get EOF before forced termination"
    );
    assert_eq!(fs::read(root.path().join("sealed.txt")).unwrap(), b"sealed");
    assert!(sink.snapshot().error.unwrap().contains("drain timed out"));
}

#[cfg(windows)]
#[test]
fn capture_completed_writer_keeps_the_full_finalization_budget() {
    use std::os::windows::process::CommandExt;
    let root = tempfile::tempdir().unwrap();
    let sink = Arc::new(
        NativeSink::new(
            &RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: root.path().into(),
                system_audio: false,
                fps: 30,
            },
            root.path().into(),
        )
        .unwrap(),
    );
    let child = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::OpenStandardInput().CopyTo([IO.Stream]::Null)",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let process = StreamingProcess::new(child).unwrap();
    let input = lock(&process.child).stdin.take().unwrap();
    let monitor = CaptureWatchdog::start(&process, sink.clone(), Duration::from_secs(3));
    sink.request_stop();
    let frames = (sink.snapshot().elapsed.as_secs_f64() * f64::from(sink.fps)).ceil() as u64;
    monitor.frames.store(frames, Ordering::Release);
    thread::sleep(Duration::from_millis(2100));
    drop(input);
    let status = lock(&process.child).wait().unwrap();
    drop(monitor);
    process.verify_settled().unwrap();
    assert!(status.success());
    assert!(sink.snapshot().error.is_none());
}

fn decoded_capture_frame_count(runtime: &MediaRuntime, source: &RecordedSource) -> usize {
    let output = runtime
        .run(
            "ffmpeg.exe",
            vec![
                "-v".into(),
                "error".into(),
                "-i".into(),
                source.path.display().to_string(),
                "-an".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ],
            &source.recovery_directory,
            &Control::default(),
            1024 * 1024,
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    assert!(
        output.stderr.is_empty(),
        "the retained source must decode cleanly"
    );
    let frame_bytes = source.width as usize * source.height as usize * 4;
    assert_eq!(output.stdout.len() % frame_bytes, 0);
    output.stdout.len() / frame_bytes
}

#[test]
#[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
fn capture_writer_failure_finalizes_the_recoverable_prefix() {
    let root = super::super::tests::evidence_root("capture-writer-failure");
    let runtime = super::super::tests::real_runtime();
    let sink = Arc::new(
        NativeSink::new(
            &RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: root.clone(),
                system_audio: false,
                fps: 20,
            },
            root.clone(),
        )
        .unwrap(),
    );
    sink.submit_video(32, 32, [0, 0, 255, 255].repeat(32 * 32))
        .unwrap();
    sink.set_frame_painter(Some(Box::new(|at, _, _, _| {
        if at >= Duration::from_millis(200) {
            return Err("synthetic painter failure".into());
        }
        Ok(())
    })));
    assert_eq!(
        encode_capture(&runtime, &sink).unwrap_err(),
        "synthetic painter failure"
    );
    let original = root.join("video.mkv");
    let bytes = fs::read(&original).unwrap();
    let source = settle_capture(&runtime, &sink).unwrap().unwrap();
    assert_eq!(source.path, original);
    assert!(source.duration.abs_diff(Duration::from_millis(200)) < Duration::from_millis(50));
    assert_eq!(decoded_capture_frame_count(&runtime, &source), 4);
    sink.finish(Some(source));
    let snapshot = sink.snapshot();
    assert_eq!(snapshot.phase, RecordingPhase::Failed);
    assert!(snapshot.source.is_some());
    assert_eq!(snapshot.error.as_deref(), Some("synthetic painter failure"));
    let recovered = recover_capture(&runtime, &root).unwrap();
    assert_eq!(recovered.path, original);
    assert_eq!(fs::read(&original).unwrap(), bytes);
}

#[test]
#[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
fn capture_sustained_backlog_stops_and_retains_a_readable_source() {
    let root = super::super::tests::evidence_root("capture-backlog");
    let runtime = super::super::tests::real_runtime();
    let sink = Arc::new(
        NativeSink::new(
            &RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: root.clone(),
                system_audio: false,
                fps: 20,
            },
            root.clone(),
        )
        .unwrap(),
    );
    sink.submit_video(32, 32, [0, 255, 0, 255].repeat(32 * 32))
        .unwrap();
    sink.set_frame_painter(Some(Box::new(|_, _, _, _| {
        thread::sleep(Duration::from_millis(100));
        Ok(())
    })));
    let worker_sink = sink.clone();
    let worker_runtime = runtime.clone();
    let owner = thread::spawn(move || encode_capture(&worker_runtime, &worker_sink));
    let started = Instant::now();
    while !sink.is_stopping() && started.elapsed() < Duration::from_secs(12) {
        thread::sleep(Duration::from_millis(25));
    }
    let automatic = sink.is_stopping();
    sink.request_stop();
    let result = owner.join().unwrap();
    assert!(
        automatic,
        "sustained overload must stop without user intervention"
    );
    assert!(result.unwrap_err().contains("cannot keep up"));
    let source = settle_capture(&runtime, &sink).unwrap().unwrap();
    assert!(source.duration >= Duration::from_secs(1));
    assert!(source.duration < sink.snapshot().elapsed);
    assert!(decoded_capture_frame_count(&runtime, &source) >= 20);
    assert!(root.join("video.mkv").is_file());
    sink.finish(Some(source));
    let snapshot = sink.snapshot();
    assert_eq!(snapshot.phase, RecordingPhase::Failed);
    assert!(snapshot.source.is_some());
    assert!(snapshot.error.unwrap().contains("cannot keep up"));
}

#[test]
fn edit_validation_keeps_default_and_rejects_invalid_geometry_and_speed() {
    let source = RecordedSource {
        path: PathBuf::new(),
        recovery_directory: PathBuf::new(),
        duration: Duration::from_secs(1),
        width: 100,
        height: 80,
        has_system_audio: false,
    };
    assert_eq!(VideoEdits::default().speed, 1.0);
    assert!(VideoEdits::default().validate(&source).is_ok());
    assert!(
        VideoEdits {
            crop: Some(CaptureRect {
                x: 90,
                y: 0,
                width: 11,
                height: 20
            }),
            speed: 1.0
        }
        .validate(&source)
        .is_err()
    );
    assert!(
        VideoEdits {
            crop: None,
            speed: f64::NAN
        }
        .validate(&source)
        .is_err()
    );
}

#[test]
#[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
fn edited_media_export_and_frame_painter() {
    let root_dir = super::super::tests::evidence_root("edited-media");
    let root = root_dir.as_path();
    let runtime = super::super::tests::real_runtime();
    let run = |args: Vec<String>| {
        runtime
            .run(
                "ffmpeg.exe",
                args,
                root,
                &Control::default(),
                1024 * 1024,
                Some(Duration::from_secs(60)),
            )
            .unwrap()
    };
    let fixture = root.join("source.mkv");
    run(vec![
        "-v".into(),
        "error".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "color=black:s=64x32:r=20:d=2,drawbox=x=32:y=0:w=32:h=32:color=red:t=fill,drawbox=x=32:y=0:w=32:h=32:color=white:t=fill:enable='between(t,0.6,0.85)+between(t,1.4,1.65)'".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "sine=frequency=440:sample_rate=48000:duration=2,volume='if(between(t,0.6,0.85)+between(t,1.4,1.65),1,0)':eval=frame".into(),
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        fixture.display().to_string(),
    ]);
    let source = RecordedSource {
        path: fixture,
        recovery_directory: root.into(),
        duration: Duration::from_secs(2),
        width: 64,
        height: 32,
        has_system_audio: true,
    };
    fs::write(
        root.join("tracks.json"),
        br#"{"clean_base":true,"cursor":false,"clicks":true}"#,
    )
    .unwrap();
    fs::write(root.join("pointer.jsonl"), "{\"at\":{\"secs\":0,\"nanos\":300000000},\"x\":48,\"y\":16,\"visible\":true,\"buttons\":1,\"pressed\":1}\n").unwrap();
    let tracks = ExportTracks {
        system_audio: true,
        cursor: false,
        clicks: true,
    };
    let edits = VideoEdits {
        crop: Some(CaptureRect {
            x: 32,
            y: 0,
            width: 32,
            height: 32,
        }),
        speed: 2.0,
    };
    let at = Duration::from_millis(400);
    let preview = source
        .prepare_preview_edited(tracks, edits)
        .unwrap()
        .frame(&runtime, at, 64)
        .unwrap();
    assert_eq!((preview.width, preview.height), (32, 32));
    assert!(
        preview.rgba[0] > 150 && preview.rgba[1] < 70,
        "crop should reveal the red half"
    );
    let clean = source
        .prepare_preview_edited(
            ExportTracks {
                clicks: false,
                ..tracks
            },
            edits,
        )
        .unwrap()
        .frame(&runtime, at, 64)
        .unwrap();
    assert!(
        preview
            .rgba
            .iter()
            .zip(&clean.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > 20)
            .count()
            > 20,
        "click should be composited before crop"
    );
    let range = TimeRange {
        start: Duration::from_millis(200),
        end: Duration::from_millis(1800),
    };
    let mp4 = root.join("edited.mp4");
    let job = ExportJob::start_edited(
        source.clone(),
        ExportOptions {
            range,
            destination: mp4.clone(),
            format: ExportFormat::Mp4,
        },
        tracks,
        edits,
        runtime.clone(),
    )
    .unwrap();
    let result = job.wait();
    assert_eq!(result.phase, ExportPhase::Complete, "{:?}", result.error);
    let (w, h, duration, audio) = probe(&runtime, &mp4).unwrap();
    assert_eq!((w, h, audio), (32, 32, true));
    assert!(
        (0.7..1.0).contains(&duration.as_secs_f64()),
        "unexpected output duration {duration:?}"
    );
    let exported_click = run(vec![
        "-v".into(),
        "error".into(),
        "-ss".into(),
        "0.1".into(),
        "-i".into(),
        mp4.display().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-f".into(),
        "rawvideo".into(),
        "pipe:1".into(),
    ]);
    assert!(
        exported_click
            .stdout
            .chunks_exact(4)
            .filter(|p| p[2] > p[0] && p[2] > 80)
            .count()
            > 5,
        "the selected click must appear at the retimed position"
    );
    let decoded = runtime
        .run(
            "ffmpeg.exe",
            vec![
                "-v".into(),
                "error".into(),
                "-i".into(),
                mp4.display().to_string(),
                "-map".into(),
                "0:a:0".into(),
                "-f".into(),
                "f32le".into(),
                "-ac".into(),
                "1".into(),
                "-ar".into(),
                "48000".into(),
                "pipe:1".into(),
            ],
            root,
            &Control::default(),
            1024 * 1024,
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    let samples: Vec<f32> = decoded
        .stdout
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    assert!(
        (32000..50000).contains(&samples.len()),
        "audio must have the edited duration"
    );
    assert!(
        samples.iter().any(|s| s.abs() > 0.02),
        "edited audio must contain sound"
    );
    {
        let frames = run(vec![
            "-v".into(),
            "error".into(),
            "-i".into(),
            mp4.display().to_string(),
            "-an".into(),
            "-pix_fmt".into(),
            "rgb24".into(),
            "-f".into(),
            "rawvideo".into(),
            "pipe:1".into(),
        ]);
        let mut previous = false;
        let mut video_edges = Vec::new();
        for (i, frame) in frames.stdout.chunks_exact(32 * 32 * 3).enumerate() {
            let white = frame.chunks_exact(3).filter(|p| p[1] > 180).count() > 700;
            if white && !previous {
                video_edges.push(i as f64 / 20.);
            }
            previous = white;
        }
        previous = false;
        let mut audio_edges = Vec::new();
        for (i, blk) in samples.chunks_exact(480).enumerate() {
            let tone = blk.iter().any(|s| s.abs() > 0.035);
            if tone && !previous {
                audio_edges.push(i as f64 / 100.);
            }
            previous = tone;
        }
        assert_eq!(video_edges.len(), 2);
        assert_eq!(audio_edges.len(), 2);
        for ((v, a), expected) in video_edges.iter().zip(&audio_edges).zip([0.2, 0.6]) {
            assert!(
                (v - expected).abs() <= 0.051 && (v - a).abs() <= 0.06,
                "2× sync markers {video_edges:?} / {audio_edges:?}"
            );
        }
        use std::io::Read;
        let decoder = runtime.audio_decoder(&source, range, 0.5).unwrap();
        let mut pipe = lock(&decoder.child).stdout.take().unwrap();
        let mut pcm = Vec::new();
        pipe.read_to_end(&mut pcm).unwrap();
        drop(pipe);
        assert!(lock(&decoder.child).wait().unwrap().success());
        decoder.verify_settled().unwrap();
        let seconds = pcm.len() as f64 / (48000.0 * 2.0 * 4.0);
        assert!(
            (2.8..3.4).contains(&seconds),
            "slow audio preview duration: {seconds}"
        );
    }
    let cancelled = root.join("cancelled.mp4");
    let start = |dest: PathBuf| {
        ExportJob::start_edited(
            source.clone(),
            ExportOptions {
                range,
                destination: dest,
                format: ExportFormat::Mp4,
            },
            tracks,
            edits,
            runtime.clone(),
        )
    };
    assert!(start(mp4.clone()).is_err());
    let cancelling = start(cancelled.clone()).unwrap();
    cancelling.cancel();
    assert_eq!(cancelling.wait().phase, ExportPhase::Cancelled);
    assert!(!cancelled.exists() && source.path.exists());
    let retried = start(cancelled).unwrap().wait();
    assert_eq!(retried.phase, ExportPhase::Complete, "{:?}", retried.error);
    let gif = root.join("edited.gif");
    let job = ExportJob::start_edited(
        source,
        ExportOptions {
            range,
            destination: gif.clone(),
            format: ExportFormat::Gif {
                max_width: 64,
                fps: 20,
            },
        },
        tracks,
        edits,
        runtime.clone(),
    )
    .unwrap();
    let result = job.wait();
    assert_eq!(result.phase, ExportPhase::Complete, "{:?}", result.error);
    let (w, h, duration, _) = probe(&runtime, &gif).unwrap();
    assert_eq!((w, h), (32, 32));
    assert!((0.65..1.05).contains(&duration.as_secs_f64()));

    let capture = root.join("capture");
    fs::create_dir(&capture).unwrap();
    let sink = Arc::new(
        NativeSink::new(
            &RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: capture.clone(),
                system_audio: false,
                fps: 20,
            },
            capture.clone(),
        )
        .unwrap(),
    );
    sink.submit_video(32, 32, [0u8, 0, 0, 255].repeat(32 * 32))
        .unwrap();
    sink.set_frame_painter(Some(Box::new(|at, w, h, pixels| {
        assert_eq!((w, h), (32, 32));
        if at < Duration::from_millis(300) {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        Ok(())
    })));
    let worker_sink = sink.clone();
    let worker_runtime = runtime.clone();
    let owner = thread::spawn(move || encode_capture(&worker_runtime, &worker_sink));
    thread::sleep(Duration::from_millis(800));
    sink.request_stop();
    owner.join().unwrap().unwrap();
    let captured = RecordedSource {
        path: capture.join("video.mkv"),
        recovery_directory: capture,
        duration: Duration::from_millis(750),
        width: 32,
        height: 32,
        has_system_audio: false,
    };
    let plain = ExportTracks {
        system_audio: false,
        cursor: false,
        clicks: false,
    };
    let prepared = captured.prepare_preview(plain).unwrap();
    let before = prepared
        .frame(&runtime, Duration::from_millis(100), 32)
        .unwrap();
    let after = prepared
        .frame(&runtime, Duration::from_millis(500), 32)
        .unwrap();
    assert!(before.rgba[0] > 150, "paint must be encoded");
    assert!(
        after.rgba[0] < 50,
        "undo must reveal the unchanged base frame"
    );
    println!("Evidence: {}", root.display());
}

#[test]
#[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
fn preview_visible_frame_at_tail_and_between_pts() {
    let root = super::super::tests::evidence_root("preview-tail");
    let runtime = super::super::tests::real_runtime();
    for (name, count, pts, extra) in [
        ("short", 5, "PTS", 0),
        ("long-gop", 240, "PTS", 0),
        ("offset", 5, "PTS+3/TB", 0),
        ("vfr", 5, "PTS+if(gte(N,3),8,0)", 8),
    ] {
        // Lossless 8-bit frame numbers, zero based. One GOP spans the whole clip.
        let raw = root.join("numbers.gray");
        let bytes: Vec<_> = (0..count).flat_map(|i| [i as u8; 32 * 32]).collect();
        fs::write(&raw, bytes).unwrap();
        let path = root.join(format!("{name}.mp4"));
        let filter = format!("setpts='{pts}'");
        runtime
            .run(
                "ffmpeg.exe",
                [
                    "-v",
                    "error",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "gray",
                    "-s",
                    "32x32",
                    "-r",
                    "30",
                    "-i",
                    "numbers.gray",
                    "-vf",
                    &filter,
                    "-fps_mode",
                    "passthrough",
                    "-c:v",
                    "libx264rgb",
                    "-g",
                    "300",
                    "-crf",
                    "0",
                    "-threads",
                    "2",
                    path.to_str().unwrap(),
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        let duration = Duration::from_secs_f64(f64::from(count + extra) / 30.);
        let source = RecordedSource {
            path,
            recovery_directory: root.clone(),
            duration,
            width: 32,
            height: 32,
            has_system_audio: false,
        };
        let original = fs::read(&source.path).unwrap();
        let last = (count - 1) as u8;
        for (at, expected) in [
            (duration, last),
            (duration - Duration::from_millis(1), last),
            (Duration::from_millis(34), 1),
            (Duration::ZERO, 0),
            (Duration::from_millis(if extra == 0 { 90 } else { 350 }), 2),
        ] {
            let frame = source.preview_frame(&runtime, at, 32).unwrap();
            println!("{name} {at:?} frame {}", frame.rgba[0]);
            assert_eq!(frame.rgba[0], expected, "{name} {at:?}");
            assert_eq!(frame.at, at);
        }
        assert_eq!(original, fs::read(&source.path).unwrap());
    }
}
