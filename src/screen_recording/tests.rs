use super::*;
use crate::download::{process_supervisor::Control, runtime::RuntimeManager};

#[test]
fn recording_pause_freezes_time_and_discards_input_until_resume() {
    let root = tempfile::tempdir().unwrap();
    let options = RecordingOptions {
        target: RecordingTarget::Display(1),
        destination: root.path().into(),
        system_audio: true,
        fps: 30,
    };
    let sink = sink::NativeSink::with_controls(
        &options,
        root.path().into(),
        RecordingControls {
            cursor: true,
            clicks: true,
            quality: RecordingQuality::Standard,
        },
    )
    .unwrap();
    sink.submit_video(4, 2, vec![1; 32]).unwrap();
    sink.configure_audio(sink::AudioFormat {
        sample_rate: 8000,
        channels: 1,
        sample_format: sink::AudioSampleFormat::I16,
    })
    .unwrap();
    sink.pause();
    let at = sink.snapshot().elapsed;
    std::thread::sleep(Duration::from_millis(15));
    sink.submit_video(4, 2, vec![9; 32]).unwrap();
    sink.submit_audio(at, vec![1, 0, 2, 0]).unwrap();
    sink.submit_pointer(10, 10, true, 1).unwrap();
    assert_eq!(sink.snapshot().phase, RecordingPhase::Paused);
    assert_eq!(sink.snapshot().elapsed, at);
    assert_eq!(lock(&sink.latest).as_ref().unwrap().bgra, vec![1; 32]);
    sink.resume();
    sink.submit_video(4, 2, vec![2; 32]).unwrap();
    sink.submit_pointer(10, 10, true, 1).unwrap();
    sink.flush_pointer().unwrap();
    let events = fs::read_to_string(root.path().join("pointer.jsonl")).unwrap();
    let sample: tracks::PointerSample = serde_json::from_str(events.trim()).unwrap();
    assert_eq!(
        sample.pressed, 0,
        "a press while paused must not become an output click"
    );
    sink.flush_audio().unwrap();
    assert_eq!(
        fs::metadata(root.path().join("system-audio.pcm"))
            .unwrap()
            .len(),
        0
    );
    assert_eq!(sink.snapshot().phase, RecordingPhase::Recording);
    assert_eq!(lock(&sink.latest).as_ref().unwrap().bgra, vec![2; 32]);
    sink.pause();
    sink.request_stop();
    assert_eq!(sink.snapshot().phase, RecordingPhase::Stopping);
    sink.resume();
    assert_eq!(sink.snapshot().phase, RecordingPhase::Stopping);
}

#[test]
fn pointer_file_omits_outside_input_and_does_not_replay_held_clicks() {
    for (cursor, clicks) in [(true, false), (false, true), (true, true), (false, false)] {
        let root = tempfile::tempdir().unwrap();
        let mut writer = tracks::PointerWriter::new(
            root.path(),
            RecordingControls {
                cursor,
                clicks,
                quality: RecordingQuality::Standard,
            },
        )
        .unwrap();
        for (ms, x, visible, buttons) in [
            (0, -42, false, 0),
            (1, 8, true, 0),
            (2, 900, false, 1),
            (3, 901, false, 1),
            (4, 8, true, 1),
            (5, 8, true, 0),
            (6, 9, true, 1),
            (7, -75, false, 0),
        ] {
            writer
                .submit(
                    tracks::PointerSample {
                        at: Duration::from_millis(ms),
                        x,
                        y: 4,
                        visible,
                        buttons,
                        pressed: 0,
                    },
                    true,
                )
                .unwrap();
        }
        writer.finish().unwrap();
        let contents = fs::read_to_string(root.path().join("pointer.jsonl")).unwrap();
        let samples: Vec<tracks::PointerSample> = contents
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let mut hidden = Vec::new();
        let mut presses = Vec::new();
        for sample in samples {
            if !sample.visible {
                assert_eq!(
                    (sample.x, sample.y, sample.buttons, sample.pressed),
                    (0, 0, 0, 0)
                );
                hidden.push(sample.at.as_millis());
            } else {
                assert!(matches!(sample.x, 8 | 9));
                if sample.x == 8 {
                    assert_eq!(sample.buttons, 0, "a button held on entry is private");
                }
                if sample.pressed != 0 {
                    presses.push(sample.at.as_millis());
                }
                if !cursor {
                    assert_ne!(sample.pressed, 0);
                }
            }
        }
        assert_eq!(hidden, if cursor { vec![2, 7] } else { vec![] });
        assert_eq!(presses, if clicks { vec![6] } else { vec![] });
    }
}

#[test]
fn independent_pointer_and_click_tracks_trim_and_refuse_missing_tracks() {
    let root = tempfile::tempdir().unwrap();
    let mut writer = tracks::PointerWriter::new(
        root.path(),
        RecordingControls {
            cursor: true,
            clicks: true,
            quality: RecordingQuality::Standard,
        },
    )
    .unwrap();
    for (millis, x, buttons) in [(0, 10, 0), (200, 20, 1), (300, 20, 0), (500, 40, 0)] {
        writer
            .submit(
                tracks::PointerSample {
                    at: Duration::from_millis(millis),
                    x,
                    y: 20,
                    visible: true,
                    buttons,
                    pressed: 0,
                },
                true,
            )
            .unwrap();
    }
    writer.finish().unwrap();
    let source = RecordedSource {
        path: root.path().join("base.mp4"),
        recovery_directory: root.path().into(),
        duration: Duration::from_secs(1),
        width: 100,
        height: 100,
        has_system_audio: false,
    };
    let range = TimeRange {
        start: Duration::from_millis(100),
        end: Duration::from_millis(600),
    };
    let clicks = tracks::overlay(
        &source,
        ExportTracks {
            clicks: true,
            ..Default::default()
        },
        range,
    )
    .unwrap()
    .unwrap();
    let text = fs::read_to_string(clicks.path()).unwrap();
    assert!(text.contains("Dialogue: 0,0:00:00.10,0:00:00.45"));
    assert!(!text.contains("Dialogue: 1,"));
    let cursor = tracks::overlay(
        &source,
        ExportTracks {
            cursor: true,
            ..Default::default()
        },
        range,
    )
    .unwrap()
    .unwrap();
    let text = fs::read_to_string(cursor.path()).unwrap();
    assert!(text.contains("Dialogue: 1,0:00:00.00,0:00:00.10"));
    assert!(!text.contains("Dialogue: 0,"));
    assert!(
        tracks::overlay(&source, ExportTracks::default(), range)
            .unwrap()
            .is_none()
    );
    assert!(
        tracks::overlay(
            &source,
            ExportTracks {
                system_audio: true,
                ..Default::default()
            },
            range
        )
        .is_err()
    );
    fs::remove_file(root.path().join("tracks.json")).unwrap();
    assert!(!source.captured_tracks().cursor);
    assert!(
        tracks::overlay(
            &source,
            ExportTracks {
                cursor: true,
                ..Default::default()
            },
            range
        )
        .is_err()
    );
}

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
#[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
fn real_media_independent_output_tracks() {
    let root = evidence_root("independent-tracks");
    let runtime = real_runtime();
    let base = root.join("clean-base.mkv");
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
                "color=black:size=160x100:rate=10",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=660:sample_rate=48000",
                "-t",
                "1.2",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-threads",
                "2",
                "-c:a",
                "aac",
            ]
            .into_iter()
            .map(str::to_owned)
            .chain([base.display().to_string()])
            .collect(),
            &root,
            &Control::default(),
            1024,
            Some(Duration::from_secs(20)),
        )
        .unwrap();
    let source = RecordedSource {
        path: base.clone(),
        recovery_directory: root.clone(),
        duration: Duration::from_millis(1200),
        width: 160,
        height: 100,
        has_system_audio: true,
    };
    let original = fs::read(&base).unwrap();
    let mut pointer = tracks::PointerWriter::new(
        &root,
        RecordingControls {
            cursor: true,
            clicks: true,
            quality: RecordingQuality::Standard,
        },
    )
    .unwrap();
    for (millis, buttons) in [(0, 0), (100, 1), (200, 0)] {
        pointer
            .submit(
                tracks::PointerSample {
                    at: Duration::from_millis(millis),
                    x: 40,
                    y: 35,
                    visible: true,
                    buttons,
                    pressed: 0,
                },
                true,
            )
            .unwrap();
    }
    pointer.finish().unwrap();
    let range = TimeRange {
        start: Duration::from_millis(100),
        end: Duration::from_millis(900),
    };
    let prepared = source
        .prepare_preview(ExportTracks {
            cursor: true,
            clicks: true,
            system_audio: false,
        })
        .unwrap();
    let pointer_path = root.join("pointer.jsonl");
    let retained_pointer = root.join("pointer-retained.jsonl");
    fs::rename(&pointer_path, &retained_pointer).unwrap();
    let a = prepared
        .frame(&runtime, Duration::from_millis(200), 160)
        .unwrap();
    let b = prepared
        .frame(&runtime, Duration::from_millis(800), 160)
        .unwrap();
    assert_ne!(
        a.rgba, b.rgba,
        "the prepared overlay reuses event data and retains time-dependent click visibility"
    );
    fs::rename(retained_pointer, pointer_path).unwrap();
    let mut decoded = Vec::new();
    for (name, selected) in [
        ("none", ExportTracks::default()),
        (
            "audio",
            ExportTracks {
                system_audio: true,
                ..Default::default()
            },
        ),
        (
            "cursor",
            ExportTracks {
                cursor: true,
                ..Default::default()
            },
        ),
        (
            "clicks",
            ExportTracks {
                clicks: true,
                ..Default::default()
            },
        ),
        (
            "cursor-clicks",
            ExportTracks {
                cursor: true,
                clicks: true,
                ..Default::default()
            },
        ),
    ] {
        for (extension, format) in [
            ("mp4", ExportFormat::Mp4),
            (
                "gif",
                ExportFormat::Gif {
                    max_width: 160,
                    fps: 10,
                },
            ),
        ] {
            let path = root.join(format!("{name}.{extension}"));
            let job = ExportJob::start_with_tracks(
                source.clone(),
                ExportOptions {
                    range,
                    destination: path.clone(),
                    format,
                },
                selected,
                runtime.clone(),
            )
            .unwrap();
            let result = job.wait();
            assert_eq!(
                result.phase,
                ExportPhase::Complete,
                "{name}.{extension}: {result:?}"
            );
            let (width, height, duration, audio) = media::probe(&runtime, &path).unwrap();
            assert_eq!(audio, extension == "mp4" && selected.system_audio);
            if audio {
                let pcm = runtime
                    .run(
                        "ffmpeg.exe",
                        vec![
                            "-v".into(),
                            "error".into(),
                            "-nostdin".into(),
                            "-i".into(),
                            path.display().to_string(),
                            "-vn".into(),
                            "-ac".into(),
                            "1".into(),
                            "-ar".into(),
                            "8000".into(),
                            "-f".into(),
                            "s16le".into(),
                            "pipe:1".into(),
                        ],
                        &root,
                        &Control::default(),
                        32000,
                        Some(Duration::from_secs(20)),
                    )
                    .unwrap();
                let samples = pcm
                    .stdout
                    .chunks_exact(2)
                    .map(|v| i16::from_le_bytes([v[0], v[1]]))
                    .collect::<Vec<_>>();
                assert!(
                    samples.len() > 4000
                        && samples.iter().any(|sample| sample.unsigned_abs() > 100),
                    "selected audio must contain the actual generated tone"
                );
            }
            assert!((duration.as_secs_f64() - 0.8).abs() < 0.15);
            let output = RecordedSource {
                path,
                recovery_directory: root.clone(),
                duration,
                width,
                height,
                has_system_audio: audio,
            };
            let frame = output
                .preview_frame_with_tracks(
                    &runtime,
                    Duration::from_millis(200),
                    160,
                    ExportTracks::default(),
                )
                .unwrap();
            if extension == "mp4" {
                decoded.push((name, frame.rgba));
            }
        }
    }
    let frame = |name: &str| &decoded.iter().find(|(key, _)| *key == name).unwrap().1;
    assert_eq!(
        frame("none"),
        frame("audio"),
        "audio selection must not change picture pixels"
    );
    assert_ne!(
        frame("none"),
        frame("cursor"),
        "cursor data must create actual output pixels"
    );
    assert_ne!(
        frame("none"),
        frame("clicks"),
        "click data must create actual output pixels"
    );
    assert_ne!(
        frame("cursor"),
        frame("cursor-clicks"),
        "click selection is independent of cursor selection"
    );
    assert_eq!(
        fs::read(&base).unwrap(),
        original,
        "output selection must preserve the clean source"
    );
    fs::write(root.join("evidence-kind.txt"), "Synthetic source and injected event records prove media composition only. Native capture and physical click input are separate evidence.\n").unwrap();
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
