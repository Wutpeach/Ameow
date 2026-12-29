use super::*;
use crate::download::process_supervisor::Control;
use std::{collections::BTreeMap, path::Path, time::SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Capturing,
    Finalizing,
    Reviewing,
    Ready,
    Failed,
    InterruptedAcknowledged,
    Published,
    Discarded,
}
#[derive(Serialize, Deserialize)]
struct Lifecycle {
    schema: u32,
    recorded_at: SystemTime,
    phase: Phase,
}

fn read(directory: &Path) -> Option<Lifecycle> {
    let state: Lifecycle =
        serde_json::from_slice(&fs::read(directory.join("lifecycle.json")).ok()?).ok()?;
    (state.schema == 1).then_some(state)
}
pub(super) fn recorded_at(directory: &Path) -> Option<SystemTime> {
    read(directory).map(|state| state.recorded_at).or_else(|| {
        fs::metadata(directory.join("session.json"))
            .ok()?
            .modified()
            .ok()
    })
}
fn update(
    directory: &Path,
    f: impl FnOnce(Option<Lifecycle>) -> Option<Lifecycle>,
) -> Result<(), String> {
    if !directory.join("session.json").is_file() {
        return Err("Not an Ameow recording recovery directory".into());
    }
    let _lease = sink::SessionLease::acquire_named(directory, "lifecycle.lock")?;
    if let Some(state) = f(read(directory)) {
        write_json(&directory.join("lifecycle.json"), &state)?;
    }
    Ok(())
}
fn set(directory: &Path, phase: Phase) -> Result<(), String> {
    update(directory, |current| {
        let recorded_at = current
            .as_ref()
            .map(|s| s.recorded_at)
            .or_else(|| recorded_at(directory))
            .unwrap_or_else(SystemTime::now);
        if let Some(current) = &current {
            if current.phase == Phase::Discarded
                || (current.phase == Phase::Published && phase != Phase::Discarded)
                || (phase == Phase::Finalizing && current.phase != Phase::Capturing)
            {
                return None;
            }
        }
        Some(Lifecycle {
            schema: 1,
            recorded_at,
            phase,
        })
    })
}
pub(super) fn begin(directory: &Path) -> Result<(), String> {
    set(directory, Phase::Capturing)
}
pub(super) fn finalizing(directory: &Path) -> Result<(), String> {
    set(directory, Phase::Finalizing)
}
pub(super) fn finish(directory: &Path, failed: bool) -> Result<(), String> {
    set(
        directory,
        if failed {
            Phase::Failed
        } else {
            Phase::Reviewing
        },
    )
}
pub(super) fn close_review(directory: &Path) -> Result<(), String> {
    update(directory, |state| match state {
        Some(mut state) if state.phase == Phase::Reviewing => {
            state.phase = Phase::Ready;
            Some(state)
        }
        _ => None,
    })
}
pub(super) fn mark_published(directory: &Path) -> Result<(), String> {
    set(directory, Phase::Published)
}
pub(super) fn mark_recovered(directory: &Path) -> Result<(), String> {
    mark_acknowledged(directory)
}
fn mark_acknowledged(directory: &Path) -> Result<(), String> {
    update(directory, |state| match state {
        Some(mut state)
            if matches!(
                state.phase,
                Phase::Capturing | Phase::Finalizing | Phase::Reviewing
            ) =>
        {
            state.phase = Phase::InterruptedAcknowledged;
            Some(state)
        }
        _ => None,
    })
}
pub(super) fn acknowledge(directory: &Path) -> Result<(), String> {
    let _lease = sink::SessionLease::acquire(directory)?;
    mark_acknowledged(directory)
}
/// Exclude an explicitly abandoned draft without deleting its recording files.
pub fn mark_discarded(directory: &Path) -> Result<(), String> {
    set(directory, Phase::Discarded)
}

/// Find playable drafts using only an already installed, trusted media runtime.
/// This runs media probes and is intended for a background thread.
pub fn find_recordings(root: &Path, output: &Path) -> Result<Vec<RecoverableRecording>, String> {
    let mut destinations = std::collections::BTreeSet::new();
    if output.is_dir() {
        destinations.insert(output.to_path_buf());
    }
    let catalog = root.join("screen-recording-recovery");
    if let Ok(entries) = fs::read_dir(catalog) {
        for entry in entries.flatten() {
            let Some(value) = fs::read(entry.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            else {
                continue;
            };
            if let Some(path) = value.get("destination").and_then(|v| v.as_str()) {
                destinations.insert(PathBuf::from(path));
            }
        }
    }
    let mut candidates = BTreeMap::new();
    for destination in destinations {
        let Ok(entries) = recoverable_sources(&destination) else {
            continue;
        };
        for entry in entries {
            candidates.insert(entry.recovery_directory.clone(), entry);
        }
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    // Keep at most two independent probes in flight. Both workers share the same
    // trusted lease and take the per-session lock before inspecting any media.
    let parallel = candidates.len() > 1;
    let queue = Mutex::new(candidates.into_values());
    let runtime = std::sync::OnceLock::new();
    let scan = || {
        let entries = std::iter::from_fn(|| lock(&queue).next());
        inspect_recordings(root, entries, &runtime)
    };
    let mut found = thread::scope(|scope| -> Result<_, String> {
        let helper = if parallel {
            thread::Builder::new().spawn_scoped(scope, &scan).ok()
        } else {
            None
        };
        let mut found = scan()?;
        if let Some(helper) = helper {
            found.extend(
                helper
                    .join()
                    .map_err(|_| "Recording recovery worker panicked")??,
            );
        }
        Ok(found)
    })?;
    found.sort_by(|a, b| {
        b.recorded_at
            .cmp(&a.recorded_at)
            .then_with(|| a.recovery_directory.cmp(&b.recovery_directory))
    });
    Ok(found)
}

fn inspect_recordings(
    root: &Path,
    entries: impl Iterator<Item = RecoverableRecording>,
    runtime: &std::sync::OnceLock<Result<MediaRuntime, String>>,
) -> Result<Vec<RecoverableRecording>, String> {
    let mut found = Vec::new();
    for mut entry in entries {
        let Ok(_lease) = sink::SessionLease::acquire(&entry.recovery_directory) else {
            continue;
        };
        let state = read(&entry.recovery_directory);
        if state
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Published | Phase::Discarded))
        {
            continue;
        }
        let directory = &entry.recovery_directory;
        let source_path = entry.source.as_ref().map(|s| s.path.clone());
        let video_path = directory.join("video.mkv");
        let mut paths = Vec::new();
        if let Some(path) = source_path {
            paths.push(path);
        }
        if !paths.contains(&video_path) {
            paths.push(video_path);
        }
        paths.retain(|path| {
            let Ok(canonical) = fs::canonicalize(path) else {
                return false;
            };
            canonical.parent() == Some(directory.as_path())
                && fs::metadata(canonical).is_ok_and(|m| m.is_file() && m.len() > 0)
        });
        if paths.is_empty() {
            continue;
        }
        let runtime = runtime
            .get_or_init(|| {
                MediaRuntime::cached(root.to_path_buf())?.ok_or_else(|| {
                    "The trusted recording media tools are not available locally".to_owned()
                })
            })
            .as_ref()
            .map_err(Clone::clone)?;
        runtime
            .lease
            .file("ffmpeg.exe")
            .map_err(|error| format!("Media runtime unavailable: {error}"))?;
        runtime
            .lease
            .file("ffprobe.exe")
            .map_err(|error| format!("Media runtime unavailable: {error}"))?;
        let mut valid = false;
        for path in paths {
            let is_recorded_source = entry
                .source
                .as_ref()
                .is_some_and(|source| source.path == path);
            let facts = match media::inspect_video(runtime, &path) {
                Ok(facts) => facts,
                Err(error) if error.starts_with("Media runtime unavailable:") => return Err(error),
                Err(_) => {
                    if is_recorded_source {
                        entry.source = None;
                        entry.selection = None;
                    }
                    continue;
                }
            };
            {
                let (width, height, duration, audio) = facts;
                if width == 0 || height == 0 {
                    if is_recorded_source {
                        entry.source = None;
                        entry.selection = None;
                    }
                    continue;
                }
                let frame = runtime.run(
                    "ffmpeg.exe",
                    vec![
                        "-v".into(),
                        "error".into(),
                        "-nostdin".into(),
                        "-threads".into(),
                        "2".into(),
                        "-i".into(),
                        path.display().to_string(),
                        "-frames:v".into(),
                        "1".into(),
                        "-vf".into(),
                        "scale=2:2".into(),
                        "-pix_fmt".into(),
                        "rgba".into(),
                        "-threads".into(),
                        "2".into(),
                        "-f".into(),
                        "rawvideo".into(),
                        "pipe:1".into(),
                    ],
                    directory,
                    &Control::default(),
                    16,
                    Some(Duration::from_secs(30)),
                );
                if let Err(error) = &frame
                    && error.starts_with("Media runtime unavailable:")
                {
                    return Err(error.clone());
                }
                if !frame.is_ok_and(|output| output.stdout.len() == 16) {
                    if is_recorded_source {
                        entry.source = None;
                        entry.selection = None;
                    }
                    continue;
                }
                if let (true, Some(duration)) = (is_recorded_source, duration) {
                    entry.source = Some(RecordedSource {
                        path,
                        recovery_directory: directory.clone(),
                        duration,
                        width,
                        height,
                        has_system_audio: audio,
                    });
                    entry.selection = entry.source.as_ref().map(RecordedSource::saved_selection);
                } else {
                    entry.source = None;
                    entry.selection = None;
                }
                valid = true;
                break;
            }
        }
        if !valid {
            continue;
        }
        entry.interrupted = state.as_ref().is_some_and(|s| {
            matches!(
                s.phase,
                Phase::Capturing
                    | Phase::Finalizing
                    | Phase::Reviewing
                    | Phase::InterruptedAcknowledged
            )
        });
        entry.prompt_pending = state.as_ref().is_some_and(|s| {
            matches!(
                s.phase,
                Phase::Capturing | Phase::Finalizing | Phase::Reviewing
            )
        });
        found.push(entry);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn lifecycle_acknowledges_without_erasing_material_or_reopening_terminal_drafts() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".ameow-recording-example");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("session.json"), b"{}").unwrap();
        fs::write(directory.join("video.mkv"), b"fixture remains").unwrap();
        begin(&directory).unwrap();
        finalizing(&directory).unwrap();
        acknowledge(&directory).unwrap();
        acknowledge(&directory).unwrap();
        assert_eq!(
            read(&directory).unwrap().phase,
            Phase::InterruptedAcknowledged
        );
        mark_discarded(&directory).unwrap();
        mark_published(&directory).unwrap();
        assert_eq!(read(&directory).unwrap().phase, Phase::Discarded);
        assert_eq!(
            fs::read(directory.join("video.mkv")).unwrap(),
            b"fixture remains"
        );
        let ready = root.path().join(".ameow-recording-ready");
        fs::create_dir(&ready).unwrap();
        fs::write(ready.join("session.json"), b"{}").unwrap();
        begin(&ready).unwrap();
        finalizing(&ready).unwrap();
        finish(&ready, false).unwrap();
        close_review(&ready).unwrap();
        finalizing(&ready).unwrap();
        assert_eq!(read(&ready).unwrap().phase, Phase::Ready);
    }

    #[test]
    fn locked_lifecycle_cannot_turn_a_finished_source_into_a_failed_capture() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".ameow-recording-locked");
        fs::create_dir(&directory).unwrap();
        let options = RecordingOptions {
            target: RecordingTarget::Display(1),
            destination: root.path().into(),
            system_audio: false,
            fps: 30,
        };
        let sink = sink::NativeSink::new(&options, directory.clone()).unwrap();
        finalizing(&directory).unwrap();
        let lock = sink::SessionLease::acquire_named(&directory, "lifecycle.lock").unwrap();
        let path = directory.join("video.mkv");
        fs::write(&path, b"retained source").unwrap();
        sink.finish(Some(RecordedSource {
            path: path.clone(),
            recovery_directory: directory.clone(),
            duration: Duration::from_secs(1),
            width: 32,
            height: 32,
            has_system_audio: false,
        }));
        let snapshot = sink.snapshot();
        assert_eq!(snapshot.phase, RecordingPhase::Ready);
        assert_eq!(snapshot.source.unwrap().path, path);
        assert!(snapshot.error.is_none());
        assert!(snapshot.recovery_warning.is_some());
        assert_eq!(read(&directory).unwrap().phase, Phase::Finalizing);
        drop(lock);
        drop(RecordingSession {
            sink: Arc::new(sink),
            owner: Mutex::new(None),
        });
        assert_eq!(read(&directory).unwrap().phase, Phase::Ready);
        assert_eq!(fs::read(path).unwrap(), b"retained source");
    }

    #[test]
    fn unfinished_sink_is_active_until_lease_release_and_failure_is_not_interruption() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join(".ameow-recording-failed");
        fs::create_dir(&directory).unwrap();
        let options = RecordingOptions {
            target: RecordingTarget::Display(1),
            destination: root.path().into(),
            system_audio: false,
            fps: 30,
        };
        let sink = sink::NativeSink::new(&options, directory.clone()).unwrap();
        assert_eq!(read(&directory).unwrap().phase, Phase::Capturing);
        assert!(sink::SessionLease::acquire(&directory).is_err());
        sink.fail("fixture failure".into());
        finalizing(&directory).unwrap();
        sink.finish(None);
        assert_eq!(read(&directory).unwrap().phase, Phase::Failed);
        drop(sink);
        assert!(sink::SessionLease::acquire(&directory).is_ok());
    }

    #[test]
    #[ignore = "child for the isolated process interruption test"]
    fn leave_an_unfinished_session() {
        let Some(base) = std::env::var_os("AMEOW_TEST_UNFINISHED_ROOT").map(PathBuf::from) else {
            return;
        };
        let directory = base.join("output/.ameow-recording-interrupted");
        fs::create_dir(&directory).unwrap();
        let options = RecordingOptions {
            target: RecordingTarget::Display(1),
            destination: base.join("output"),
            system_audio: false,
            fps: 10,
        };
        let _sink = sink::NativeSink::new(&options, directory.clone()).unwrap();
        fs::copy(base.join("fixture.mkv"), directory.join("video.mkv")).unwrap();
        // Exit this test child without running close/drop handlers, as on process interruption.
        std::process::exit(17);
    }

    #[test]
    #[ignore = "uses trusted FFmpeg and retained isolated media evidence"]
    fn find_recordings_filters_real_media_and_persists_interruption() {
        let root = super::super::tests::evidence_root("recovery-lifecycle");
        let cache = std::env::var_os("AMEOW_RECORDING_TEST_RUNTIME_ROOT")
            .map(PathBuf::from)
            .expect("Set AMEOW_RECORDING_TEST_RUNTIME_ROOT to an isolated runtime");
        let runtime = super::super::tests::real_runtime();
        let input = root.join("fixture.mkv");
        runtime
            .run(
                "ffmpeg.exe",
                [
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=red:s=64x32:r=10:d=1",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    input.to_str().unwrap(),
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        let interrupted_input = root.join("unfinished.mkv");
        runtime
            .run(
                "ffmpeg.exe",
                [
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=blue:s=64x32:r=10:d=1",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-live",
                    "1",
                    interrupted_input.to_str().unwrap(),
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        let output = root.join("output");
        fs::create_dir(&output).unwrap();
        let make = |name: &str, phase: Option<Phase>, valid: bool| {
            let dir = output.join(format!(".ameow-recording-{name}"));
            fs::create_dir(&dir).unwrap();
            write_json(
                &dir.join("session.json"),
                &serde_json::json!({"destination": output}),
            )
            .unwrap();
            if valid {
                fs::copy(&input, dir.join("video.mkv")).unwrap();
            }
            if let Some(phase) = phase {
                set(&dir, phase).unwrap();
            }
            dir
        };
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "screen_recording::recovery::tests::leave_an_unfinished_session",
            ])
            .env("AMEOW_TEST_UNFINISHED_ROOT", &root)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(17));
        let interrupted = output.join(".ameow-recording-interrupted");
        assert_eq!(read(&interrupted).unwrap().phase, Phase::Capturing);
        let finalizing = make("finalizing", Some(Phase::Finalizing), true);
        fs::copy(&interrupted_input, finalizing.join("video.mkv")).unwrap();
        let reviewing = make("reviewing", Some(Phase::Reviewing), true);
        let ready = make("ready", Some(Phase::Ready), true);
        let failed = make("failed", Some(Phase::Failed), true);
        let legacy = make("legacy", None, true);
        fs::write(legacy.join("source.json"), b"invalid metadata").unwrap();
        let _published = make("published", Some(Phase::Published), true);
        let _discarded = make("discarded", Some(Phase::Discarded), true);
        let _empty = make("empty", Some(Phase::Capturing), false);
        let broken = make("broken", Some(Phase::Capturing), false);
        fs::write(broken.join("video.mkv"), b"invalid").unwrap();
        let live = make("live", Some(Phase::Capturing), true);
        let held = sink::SessionLease::acquire(&live).unwrap();
        let catalog = cache.join("screen-recording-recovery");
        fs::create_dir_all(&catalog).unwrap();
        let mut catalog_entry = tempfile::NamedTempFile::new_in(&catalog).unwrap();
        serde_json::to_writer(
            catalog_entry.as_file_mut(),
            &serde_json::json!({"destination": output}),
        )
        .unwrap();
        catalog_entry.as_file_mut().flush().unwrap();
        let found = find_recordings(&cache, &root.join("different-current-destination")).unwrap();
        assert_eq!(
            found
                .iter()
                .filter(|item| item.recovery_directory.parent() == Some(output.as_path()))
                .count(),
            6
        );
        assert!(
            found
                .windows(2)
                .all(|pair| pair[0].recorded_at >= pair[1].recorded_at)
        );
        fn get<'a>(found: &'a [RecoverableRecording], path: &Path) -> &'a RecoverableRecording {
            found
                .iter()
                .find(|item| item.recovery_directory == path)
                .unwrap()
        }
        for path in [&interrupted, &finalizing, &reviewing] {
            assert!(get(&found, path).interrupted && get(&found, path).prompt_pending);
        }
        for path in [&ready, &failed, &legacy] {
            assert!(!get(&found, path).interrupted && !get(&found, path).prompt_pending);
        }
        assert!(
            get(&found, &legacy).source.is_none(),
            "fallback video must use retry_finalize"
        );
        let recovered = get(&found, &finalizing).retry_finalize(&runtime).unwrap();
        assert!(recovered.duration > Duration::ZERO);
        assert!(find_recordings(&cache, &output).unwrap().iter().any(
            |item| item.recovery_directory == finalizing
                && item.interrupted
                && !item.prompt_pending
        ));
        let source = RecordedSource {
            path: ready.join("video.mkv"),
            recovery_directory: ready.clone(),
            duration: Duration::from_secs(1),
            width: 64,
            height: 32,
            has_system_audio: false,
        };
        let range = source.full_range();
        let options = |destination| ExportOptions {
            range,
            destination,
            format: ExportFormat::Mp4,
        };
        assert!(ExportJob::start(source.clone(), options(input.clone()), runtime.clone()).is_err());
        assert!(
            find_recordings(&cache, &output)
                .unwrap()
                .iter()
                .any(|item| item.recovery_directory == ready),
            "failed export must retain the draft"
        );
        let job =
            ExportJob::start(source, options(root.join("published.mp4")), runtime.clone()).unwrap();
        let result = job.wait();
        assert_eq!(result.phase, ExportPhase::Complete, "{:?}", result.error);
        assert!(
            find_recordings(&cache, &output)
                .unwrap()
                .iter()
                .all(|item| item.recovery_directory != ready),
            "published export must leave recovery list"
        );
        get(&found, &interrupted)
            .acknowledge_interruption()
            .unwrap();
        let found_again = find_recordings(&cache, &output).unwrap();
        let entry = found_again
            .iter()
            .find(|item| item.recovery_directory == interrupted)
            .unwrap();
        assert!(entry.interrupted && !entry.prompt_pending);
        mark_discarded(&interrupted).unwrap();
        assert!(
            find_recordings(&cache, &output)
                .unwrap()
                .iter()
                .all(|item| item.recovery_directory != interrupted)
        );
        assert!(interrupted.join("video.mkv").is_file());
        drop(held);
        println!("Evidence: {}", root.display());
    }
}
