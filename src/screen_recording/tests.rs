use super::*;
use crate::download::{process_supervisor::Control, runtime::RuntimeManager};

#[test]
fn handles_are_send_sync_and_stop_is_idempotent() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<RecordingSession>();
    send_sync::<ExportJob>();
    send_sync::<MediaRuntime>();
    send_sync::<AudioPreview>();
    let directory = tempfile::tempdir().unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: directory.path().into(),
        system_audio: false,
        fps: 30,
    };
    let sink = sink::NativeSink::new(&options, directory.path().into()).unwrap();
    sink.submit_video(4, 2, vec![0; 32]).unwrap();
    sink.request_stop();
    let first = sink.snapshot();
    std::thread::sleep(Duration::from_millis(5));
    sink.request_stop();
    let second = sink.snapshot();
    assert_eq!(first.elapsed, second.elapsed);
    assert_eq!(second.phase, RecordingPhase::Stopping);
    assert_eq!(second.system_audio, SystemAudioStatus::Disabled);
}

#[test]
fn recovery_excludes_live_sources_and_preserves_trim() {
    let root = tempfile::tempdir().unwrap();
    let root_path = fs::canonicalize(root.path()).unwrap();
    let directory = root_path.join(".ameow-recording-test");
    fs::create_dir(&directory).unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: root_path.clone(),
        system_audio: false,
        fps: 30,
    };
    let sink = sink::NativeSink::new(&options, directory.clone()).unwrap();
    assert!(recoverable_sources(root.path()).unwrap().is_empty());
    fs::write(directory.join("video.mkv"), b"retained fixture").unwrap();
    let source = RecordedSource {
        path: directory.join("video.mkv"),
        recovery_directory: directory.clone(),
        duration: Duration::from_secs(10),
        width: 640,
        height: 360,
        has_system_audio: false,
    };
    let selection = TimeRange {
        start: Duration::from_secs(2),
        end: Duration::from_secs(8),
    };
    source.save_selection(selection).unwrap();
    sink.finish(Some(source.clone()));
    drop(sink);
    let recovered = recoverable_sources(root.path()).unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].selection, Some(selection));
    assert_eq!(recovered[0].destination, root_path);
    assert_eq!(fs::read(&source.path).unwrap(), b"retained fixture");
    assert!(
        source
            .save_selection(TimeRange {
                start: Duration::from_secs(3),
                end: Duration::from_secs(2)
            })
            .is_err()
    );
    assert_eq!(source.saved_selection(), selection);
}

#[test]
fn cancelled_preparation_settles_without_component_acquisition() {
    let root = tempfile::tempdir().unwrap();
    let control = Control::default();
    control.cancel();
    assert!(MediaRuntime::prepare_with_control(root.path().into(), &control).is_err());
    assert!(!fs::read_dir(root.path()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("runtime-")
    }));
}

pub(super) fn evidence_root(name: &str) -> PathBuf {
    let root = PathBuf::from(
        std::env::var_os("AMEOW_RECORDING_EVIDENCE_ROOT")
            .expect("Set AMEOW_RECORDING_EVIDENCE_ROOT to a retained evidence directory"),
    );
    let root = root.join(name);
    fs::create_dir_all(&root).unwrap();
    let retained = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(root)
        .unwrap()
        .keep();
    fs::canonicalize(retained).unwrap()
}
pub(super) fn real_runtime() -> MediaRuntime {
    let cache = std::env::var_os("AMEOW_RECORDING_TEST_RUNTIME_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| RuntimeManager::default_root().unwrap());
    MediaRuntime::prepare(cache).unwrap()
}

#[test]
#[ignore = "uses real trusted FFmpeg and writes retained recording evidence"]
fn real_media_trim_gif_cancel_retry_and_no_overwrite() {
    let root = evidence_root("media");
    let runtime = real_runtime();
    let source_path = root.join("fixture.mkv");
    if !source_path.exists() {
        runtime
            .run(
                "ffmpeg.exe",
                [
                    "-v",
                    "error",
                    "-nostdin",
                    "-n",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x180:rate=15",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000",
                    "-t",
                    "3",
                    "-af",
                    "volume=0.08",
                    "-c:v",
                    "libx264",
                    "-threads",
                    "2",
                    "-preset",
                    "ultrafast",
                    "-c:a",
                    "aac",
                ]
                .into_iter()
                .map(str::to_owned)
                .chain([source_path.display().to_string()])
                .collect(),
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(30)),
            )
            .unwrap();
    }
    let (width, height, duration, has_system_audio) = media::probe(&runtime, &source_path).unwrap();
    let source = RecordedSource {
        path: source_path.clone(),
        recovery_directory: root.clone(),
        duration,
        width,
        height,
        has_system_audio,
    };
    let range = TimeRange {
        start: Duration::from_millis(400),
        end: Duration::from_millis(1800),
    };
    let before = fs::read(&source.path).unwrap();
    let frame = source
        .preview_frame(&runtime, Duration::from_millis(800), 240)
        .unwrap();
    assert_eq!(
        (frame.width, frame.height, frame.rgba.len()),
        (240, 135, 240 * 135 * 4)
    );
    for (format, name) in [
        (ExportFormat::Mp4, "trim.mp4"),
        (
            ExportFormat::Gif {
                max_width: 240,
                fps: 10,
            },
            "trim.gif",
        ),
    ] {
        let path = root.join(name);
        if path.exists() {
            let existing = fs::read(&path).unwrap();
            assert!(
                ExportJob::start(
                    source.clone(),
                    ExportOptions {
                        range,
                        destination: path.clone(),
                        format: format.clone()
                    },
                    runtime.clone()
                )
                .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), existing);
            continue;
        }
        let job = ExportJob::start(
            source.clone(),
            ExportOptions {
                range,
                destination: path.clone(),
                format: format.clone(),
            },
            runtime.clone(),
        )
        .unwrap();
        let outcome = job.wait();
        assert_eq!(outcome.phase, ExportPhase::Complete, "{outcome:?}");
        let (w, h, length, audio) = media::probe(&runtime, &path).unwrap();
        assert!((length.as_secs_f64() - 1.4).abs() < 0.2, "{length:?}");
        if name.ends_with("gif") {
            assert_eq!((w, h, audio), (240, 135, false));
            assert!(fs::read(&path).unwrap().starts_with(b"GIF8"));
            let output = runtime
                .run(
                    "ffprobe.exe",
                    vec![
                        "-v".into(),
                        "error".into(),
                        "-count_frames".into(),
                        "-select_streams".into(),
                        "v:0".into(),
                        "-show_entries".into(),
                        "stream=nb_read_frames".into(),
                        "-of".into(),
                        "csv=p=0".into(),
                        path.display().to_string(),
                    ],
                    &root,
                    &Control::default(),
                    1024,
                    Some(Duration::from_secs(30)),
                )
                .unwrap();
            assert!(
                String::from_utf8_lossy(&output.stdout)
                    .trim()
                    .parse::<u64>()
                    .unwrap()
                    >= 10
            );
            let gif_source = RecordedSource {
                path: path.clone(),
                recovery_directory: root.clone(),
                duration: length,
                width: w,
                height: h,
                has_system_audio: false,
            };
            let a = gif_source
                .preview_frame(&runtime, Duration::from_millis(100), 240)
                .unwrap();
            let b = gif_source
                .preview_frame(&runtime, Duration::from_millis(900), 240)
                .unwrap();
            assert_ne!(a.rgba, b.rgba, "GIF independently decodes changing frames");
            #[cfg(windows)]
            super::tests_windows::verify_independent_gif_viewer(&path);
        } else {
            assert!(audio);
        }
        let bytes = fs::read(&path).unwrap();
        assert!(
            ExportJob::start(
                source.clone(),
                ExportOptions {
                    range,
                    destination: path.clone(),
                    format
                },
                runtime.clone()
            )
            .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    let cancelled_path = root.join("cancelled.gif");
    let job = ExportJob::start(
        source.clone(),
        ExportOptions {
            range,
            destination: cancelled_path.clone(),
            format: ExportFormat::Gif {
                max_width: 1920,
                fps: 30,
            },
        },
        runtime.clone(),
    )
    .unwrap();
    job.cancel();
    job.cancel();
    assert_eq!(job.wait().phase, ExportPhase::Cancelled);
    assert!(!cancelled_path.exists());
    assert_eq!(source.saved_selection(), range);
    assert_eq!(fs::read(&source.path).unwrap(), before);
    let audio =
        AudioPreview::start(source.clone(), runtime.clone(), range.start, range.end).unwrap();
    let played = audio.wait();
    assert_eq!(played.phase, AudioPreviewPhase::Settled, "{played:?}");
    assert!(played.settled);
    assert_eq!(played.position, range.end);
    let audio =
        AudioPreview::start(source.clone(), runtime.clone(), range.start, range.end).unwrap();
    audio.stop();
    audio.stop();
    assert!(audio.wait().settled);
    assert_eq!(fs::read(&source.path).unwrap(), before);
    let retry = ExportJob::start(
        source.clone(),
        ExportOptions {
            range,
            destination: cancelled_path.clone(),
            format: ExportFormat::Gif {
                max_width: 240,
                fps: 10,
            },
        },
        runtime.clone(),
    )
    .unwrap();
    let retried = retry.wait();
    assert_eq!(retried.phase, ExportPhase::Complete, "{retried:?}");
    let broken = root.join("broken-source.mkv");
    fs::write(&broken, b"invalid media fixture").unwrap();
    let mut broken_source = source.clone();
    broken_source.path = broken.clone();
    let failed_path = root.join("failed.mp4");
    let failed = ExportJob::start(
        broken_source,
        ExportOptions {
            range,
            destination: failed_path.clone(),
            format: ExportFormat::Mp4,
        },
        runtime.clone(),
    )
    .unwrap()
    .wait();
    assert_eq!(failed.phase, ExportPhase::Failed);
    assert!(!failed_path.exists());
    assert_eq!(fs::read(broken).unwrap(), b"invalid media fixture");
    assert_eq!(fs::read(&source.path).unwrap(), before);
    fs::write(root.join("result.txt"), format!("Trusted FFmpeg fixture passed. Source={} bytes={} duration={duration:?}; MP4 keeps audio, GIF independently decodes changing frames, selected 0.4..1.8s, cancel retains source and selection, existing outputs rejected. Native acquisition is a separate test.", source.path.display(), before.len())).unwrap();
}
