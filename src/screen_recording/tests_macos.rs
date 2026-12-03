use super::*;
use crate::screen_capture;
use std::process::{Child, Command, Stdio};

#[test]
#[ignore = "checks the current test executable's screen capture and accessibility permissions"]
fn native_permission_preflight() {
    let (screen, accessibility) = screen_capture::permissions();
    println!("executable={}", std::env::current_exe().unwrap().display());
    println!("screen_capture={screen} accessibility={accessibility}");
    assert!(screen, "E_NATIVE_SCREEN_CAPTURE_PERMISSION: test executable is not authorized; no permission request was made");
}

struct Fixture(Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn memory_sample(elapsed: Duration) -> String {
    let pid = std::process::id().to_string();
    let parent = Command::new("/bin/ps").args(["-o", "rss=", "-p", &pid]).output().unwrap();
    let children = Command::new("/bin/ps").args(["-axo", "ppid=,rss=,comm="]).output().unwrap();
    let encoder_kb: u64 = String::from_utf8_lossy(&children.stdout).lines().filter_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        (fields.len() >= 3 && fields[0] == pid && fields[2].ends_with("ffmpeg"))
            .then(|| fields[1].parse::<u64>().ok()).flatten()
    }).sum();
    format!("{},{},{}", elapsed.as_millis(), String::from_utf8_lossy(&parent.stdout).trim(), encoder_kb)
}

#[test]
#[ignore = "uses real ScreenCaptureKit and an owned AppKit window and tone"]
fn native_owned_recording() {
    let (screen, accessibility) = screen_capture::permissions();
    println!("executable={} screen_capture={screen} accessibility={accessibility}", std::env::current_exe().unwrap().display());
    assert!(screen, "E_NATIVE_SCREEN_CAPTURE_PERMISSION: no permission request made");
    let case = std::env::var("AMEOW_RECORDING_MAC_CASE").expect("set AMEOW_RECORDING_MAC_CASE");
    assert!(["region", "display", "window", "long", "closed", "exit"].contains(&case.as_str()));
    let root = super::tests::evidence_root(&format!("native-macos-{case}"));
    let runtime = super::tests::real_runtime();
    let fixture_path = std::env::var_os("AMEOW_RECORDING_MAC_FIXTURE").expect("set owned fixture path");
    let tone_path = std::env::var_os("AMEOW_RECORDING_MAC_TONE").expect("set owned tone path");
    let close = root.join("close-fixture");
    let mut fixture = Fixture(Command::new(fixture_path).arg(&close).arg(tone_path)
        .stdin(Stdio::null()).stdout(Stdio::null())
        .stderr(Stdio::from(fs::File::create(root.join("fixture.log")).unwrap())).spawn().unwrap());
    let started = Instant::now();
    let (window, display) = loop {
        assert!(fixture.0.try_wait().unwrap().is_none(), "owned fixture exited before enumeration");
        let targets = available_targets().expect("enumerate native capture targets");
        if let Some(window) = targets.windows.into_iter().find(|target| target.label == "Ameow Recording Native Fixture") {
            if let Some(display) = targets.displays.into_iter().find(|target| target.bounds.x <= window.bounds.x && target.bounds.y <= window.bounds.y && i64::from(target.bounds.x) + i64::from(target.bounds.width) > i64::from(window.bounds.x) && i64::from(target.bounds.y) + i64::from(target.bounds.height) > i64::from(window.bounds.y)) {
                break (window, display);
            }
        }
        assert!(started.elapsed() < Duration::from_secs(15), "owned fixture not enumerated by SCK");
        thread::sleep(Duration::from_millis(100));
    };
    println!("case={case} window={window:?} display={display:?} root={}", root.display());
    let target = match case.as_str() {
        "region" => RecordingTarget::Region(CaptureRect { x: window.bounds.x + 100, y: window.bounds.y + 100, width: 640, height: 360 }),
        "display" => RecordingTarget::Display(display.id),
        _ => RecordingTarget::Window(window.id),
    };
    let session = RecordingSession::start(RecordingOptions { target, destination: root.clone(), system_audio: true, fps: 15 }, runtime.clone()).unwrap();
    let started = Instant::now();
    loop {
        let snapshot = session.snapshot();
        if snapshot.phase == RecordingPhase::Recording { break; }
        assert!(snapshot.phase != RecordingPhase::Failed && started.elapsed() < Duration::from_secs(20), "start failed: {snapshot:?}");
        thread::sleep(Duration::from_millis(50));
    }
    let duration = if case == "long" { 30 } else { 3 };
    let started = Instant::now();
    let mut memory = vec!["elapsed_ms,parent_rss_kb,encoder_rss_kb".to_string()];
    while started.elapsed() < Duration::from_secs(duration) {
        memory.push(memory_sample(started.elapsed()));
        thread::sleep(Duration::from_secs(1));
    }
    if case == "closed" {
        fs::write(&close, b"close owned window").unwrap();
        let started = Instant::now();
        while fixture.0.try_wait().unwrap().is_none() && started.elapsed() < Duration::from_secs(5) { thread::sleep(Duration::from_millis(50)); }
        thread::sleep(Duration::from_secs(2));
        println!("snapshot_after_source_closed={:?}", session.snapshot());
    }
    fs::write(root.join("memory.csv"), memory.join("\n")).unwrap();
    let source = if case == "exit" {
        drop(session);
        let entries = recoverable_sources(&root).unwrap();
        let source = entries.into_iter().find_map(|entry| entry.source).expect("source missing after session drop");
        fs::write(root.join("settled.txt"), format!("session drop preserved source: {source:#?}\n")).unwrap();
        println!("session drop preserved source: {source:?}");
        source
    } else {
        session.stop();
        session.stop();
        let settled = session.wait();
        fs::write(root.join("settled.txt"), format!("{settled:#?}\n")).unwrap();
        println!("settled={settled:?}");
        if case == "closed" {
            assert_eq!(settled.phase, RecordingPhase::Failed);
            assert!(settled.error.is_some());
        } else {
            assert_eq!(settled.phase, RecordingPhase::Ready);
            assert_eq!(settled.system_audio, SystemAudioStatus::Captured);
        }
        settled.source.expect("native source missing; inspect retained recovery directory and error")
    };
    assert!(source.path.is_file());
    assert!(source.has_system_audio, "system audio was not captured");
    assert!(source.duration >= Duration::from_secs(2), "short source: {source:?}");
    let frame = source.preview_frame(&runtime, Duration::from_millis(500), 320).unwrap();
    assert!(!frame.rgba.is_empty());
    let range = TimeRange { start: Duration::from_millis(200), end: Duration::from_millis(1400) };
    for (name, format) in [("out.mp4", ExportFormat::Mp4), ("out.gif", ExportFormat::Gif { max_width: 320, fps: 10 })] {
        let output = root.join(name);
        let result = ExportJob::start(source.clone(), ExportOptions { range, destination: output.clone(), format }, runtime.clone()).unwrap().wait();
        assert_eq!(result.phase, ExportPhase::Complete, "export: {result:?}");
        assert!(output.is_file());
    }
    if source.has_system_audio {
        let preview = AudioPreview::start(source.clone(), runtime.clone(), range.start, range.end).unwrap().wait();
        println!("audio_preview={preview:?}");
        assert_eq!(preview.phase, AudioPreviewPhase::Settled);
    }
    fs::write(root.join("source-path.txt"), source.path.display().to_string()).unwrap();
    println!("EVIDENCE_ROOT={}", root.display());
}
