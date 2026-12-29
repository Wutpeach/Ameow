use super::tests::{evidence_root, real_runtime};
use super::*;
use crate::download::process_supervisor::Control;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

#[test]
fn paused_audio_preserves_all_pcm_pulses_at_both_sample_rates() {
    for sample_rate in [44_100, 48_000] {
        for (pauses, wall_pulses, wall_ms) in [
            (vec![], [400, 1600, 2800, 3700], 4000),
            (vec![(1000, 1600)], [400, 2200, 3400, 4300], 4600),
            (
                vec![(1000, 1400), (2400, 2900)],
                [400, 2000, 3700, 4600],
                4900,
            ),
        ] {
            let root = tempfile::tempdir().unwrap();
            let options = RecordingOptions {
                target: RecordingTarget::Display(1),
                destination: root.path().into(),
                system_audio: true,
                fps: 30,
            };
            let sink = sink::NativeSink::new(&options, root.path().into()).unwrap();
            sink.configure_audio(sink::AudioFormat {
                sample_rate,
                channels: 1,
                sample_format: sink::AudioSampleFormat::I16,
            })
            .unwrap();
            let mut clock = clock::CaptureClock::default();
            let frame = |ms: usize| ms * sample_rate as usize / 1000;
            let mut packet = vec![0i16; frame(wall_ms)];
            for &(pause, resume) in &pauses {
                clock.pause(Duration::from_millis(pause as u64));
                clock.resume(Duration::from_millis(resume as u64));
                packet[frame(pause)..frame(resume)].fill(9);
            }
            for (i, wall) in wall_pulses.into_iter().enumerate() {
                packet[frame(wall)..frame(wall + 10)].fill(i as i16 + 1);
            }
            let origin = Duration::from_secs(100);
            let now = Duration::from_millis(wall_ms as u64 + 200);
            let packet: Vec<u8> = packet.into_iter().flat_map(i16::to_le_bytes).collect();
            for (at, range) in clock.audio_segments(
                Some((origin, origin + now)),
                now,
                packet.len() / 2,
                sample_rate,
            ) {
                sink.submit_audio(at, packet[range.start * 2..range.end * 2].to_vec())
                    .unwrap();
            }
            sink.flush_audio().unwrap();
            let actual = fs::read(root.path().join("system-audio.pcm")).unwrap();
            let mut expected = vec![0i16; frame(4000)];
            for (i, media) in [400, 1600, 2800, 3700].into_iter().enumerate() {
                expected[frame(media)..frame(media + 10)].fill(i as i16 + 1);
            }
            let expected: Vec<u8> = expected.into_iter().flat_map(i16::to_le_bytes).collect();
            assert_eq!(
                actual, expected,
                "sample_rate={sample_rate}, pauses={pauses:?}"
            );
        }
    }
}

pub(super) fn verify_independent_gif_viewer(path: &std::path::Path) {
    let root = path.parent().unwrap();
    let script = root.join("gif-viewer.ps1");
    let receipt = root.join("gif-viewer.txt");
    fs::write(&script,r#"param([string]$Gif,[string]$Receipt)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Threading;
using System.Windows.Forms;
public class AmeowPassiveForm : Form {
 [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window,int command);
 protected override void OnShown(EventArgs e){base.OnShown(e);ShowWindow(Handle,4);}
 protected override bool ShowWithoutActivation {get{return true;}}
 protected override CreateParams CreateParams {get {var p=base.CreateParams;p.ExStyle|=0x08000000;return p;}}
}
public static class AmeowGifViewer {
 public static void Run(string path,string receipt) {
  using(var image=Image.FromFile(path))
  using(var form=new AmeowPassiveForm())
  using(var picture=new PictureBox())
  using(var timer=new System.Windows.Forms.Timer()) {
   int count=image.GetFrameCount(FrameDimension.Time), changes=0;
   if(count<2) throw new Exception("GIF has no animation frames");
   form.Text="Ameow Independent GIF Viewer";
   form.ClientSize=new Size(image.Width,image.Height);
   form.ShowInTaskbar=false;
   picture.Dock=DockStyle.Fill;
   picture.Image=image;
   form.Controls.Add(picture);
   EventHandler changed=(s,e)=>Interlocked.Increment(ref changes);
   ImageAnimator.Animate(image,changed);
   timer.Interval=2500;
   timer.Tick+=(s,e)=>form.Close();
   timer.Start();
   Application.Run(form);
   ImageAnimator.StopAnimate(image,changed);
   if(changes<2) throw new Exception("Independent viewer did not advance GIF frames");
   System.IO.File.WriteAllText(receipt,"System.Drawing/WinForms independently opened GIF; frames="+count+" animationCallbacks="+changes);
  }
 }
}
'@
[AmeowGifViewer]::Run($Gif,$Receipt)
"#).unwrap();
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg(path)
        .arg(&receipt)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(
            fs::File::create(root.join("gif-viewer.log")).unwrap(),
        ))
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(
                status.success(),
                "Independent GIF viewer failed; see gif-viewer.log"
            );
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("Independent GIF viewer timed out");
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(receipt.is_file());
}

#[test]
#[ignore = "opens owned WinForms fixture, plays generated tone, records real WGC/WASAPI"]
fn real_windows_targets_loopback_and_source_loss() {
    let root = evidence_root("windows-native");
    let runtime = real_runtime();
    let wav = root.join("render-tone.wav");
    write_marker_wave(&wav);
    let script = root.join("owned-fixture.ps1");
    let close = root.join("close-fixture");
    if close.exists() {
        fs::remove_file(&close).unwrap();
    }
    let script_text = r#"param([string]$Tone,[string]$Close)
$ErrorActionPreference = 'Stop'
function FixturePath([string]$Value) {if ($Value.StartsWith('\\?\UNC\')) {return '\\' + $Value.Substring(8)} elseif ($Value.StartsWith('\\?\')) {return $Value.Substring(4)};return $Value}
$Tone = FixturePath $Tone
$Close = FixturePath $Close
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition @'
public class AmeowPassiveFixture : System.Windows.Forms.Form {
 [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool ShowWindow(System.IntPtr window,int command);
 protected override void OnShown(System.EventArgs e){base.OnShown(e);ShowWindow(Handle,4);}
 protected override bool ShowWithoutActivation {get{return true;}}
 protected override System.Windows.Forms.CreateParams CreateParams {
  get {var p=base.CreateParams;p.ExStyle|=0x08000000;return p;}
 }
}
'@
$f = New-Object AmeowPassiveFixture
$f.Text = 'Ameow Recording Native Fixture'
$f.StartPosition = 'Manual'
$f.Location = New-Object Drawing.Point(180,180)
$f.ClientSize = New-Object Drawing.Size(640,360)
$f.BackColor = [Drawing.Color]::FromArgb(22,92,162)
$f.ShowInTaskbar = $false
$label = New-Object Windows.Forms.Label
$label.AutoSize = $true
$label.ForeColor = [Drawing.Color]::White
$label.Font = New-Object Drawing.Font('Segoe UI',20)
$label.Location = New-Object Drawing.Point(25,25)
$f.Controls.Add($label)
$player = New-Object Media.SoundPlayer($Tone)
$clock = [Diagnostics.Stopwatch]::StartNew()
$player.PlayLooping()
$timer = New-Object Windows.Forms.Timer
$timer.Interval = 20
$timer.Add_Tick({
  $phase = $clock.Elapsed.TotalSeconds % 2
  if ($phase -lt 0.12) {$f.BackColor = [Drawing.Color]::White} else {$f.BackColor = [Drawing.Color]::FromArgb(22,92,162)}
  $label.Text = 'Sync marker ' + [Math]::Round($clock.Elapsed.TotalSeconds,2)
  if ((Test-Path -LiteralPath $Close) -or $clock.Elapsed.TotalSeconds -gt 240) { $f.Close() }
})
$timer.Start()
[Windows.Forms.Application]::Run($f)
[IO.File]::WriteAllText($Close + '.settled','native form loop ended')
$timer.Stop()
$player.Stop()
$player.Dispose()
$f.Dispose()
"#;
    fs::write(&script, script_text).unwrap();
    let child = Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .arg(&wav)
        .arg(&close)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(
            fs::File::create(root.join("fixture.log")).unwrap(),
        ))
        .spawn()
        .unwrap();
    let mut fixture = OwnedFixture {
        process: media::StreamingProcess::new(child).unwrap(),
        close,
    };
    let started = Instant::now();
    let window = loop {
        let targets = available_targets().unwrap();
        if let Some(target) = targets
            .windows
            .into_iter()
            .find(|w| w.label == "Ameow Recording Native Fixture")
        {
            break target;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "Owned fixture did not open"
        );
        thread::sleep(Duration::from_millis(100));
    };
    let display = available_targets()
        .unwrap()
        .displays
        .into_iter()
        .find(|d| {
            d.bounds.x <= window.bounds.x
                && d.bounds.y <= window.bounds.y
                && i64::from(d.bounds.x) + i64::from(d.bounds.width) > i64::from(window.bounds.x)
                && i64::from(d.bounds.y) + i64::from(d.bounds.height) > i64::from(window.bounds.y)
        })
        .unwrap();
    let mut report = Vec::new();
    let alternate = std::env::var_os("AMEOW_RECORDING_TEST_CAPTURE_ALTERNATION").is_some();
    let capture_fixture = |stage: &str| {
        let frame = crate::screen_capture::capture_window(window.id as isize).unwrap();
        frame.validate().unwrap();
        assert!(frame.width > 1 && frame.height > 1);
        image::save_buffer_with_format(
            root.join(format!("{stage}.png")),
            &frame.rgba,
            frame.width,
            frame.height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        format!(
            "{stage}: real WGC screenshot {}x{}",
            frame.width, frame.height
        )
    };
    let capture_seconds = std::env::var("AMEOW_RECORDING_NATIVE_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(3)
        .clamp(3, 120);
    let capture_scope = std::env::var("AMEOW_RECORDING_NATIVE_TARGETS")
        .unwrap_or_else(|_| "region,display,window".into());
    for (name, target) in [
        (
            "region",
            RecordingTarget::Region(CaptureRect {
                x: window.bounds.x + 20,
                y: window.bounds.y + 40,
                width: 400,
                height: 220,
            }),
        ),
        ("display", RecordingTarget::Display(display.id)),
        ("window", RecordingTarget::Window(window.id)),
    ] {
        if !capture_scope.split(',').any(|scope| scope == name) {
            continue;
        }
        if alternate {
            report.push(capture_fixture(&format!("{name}-before-recording")));
        }
        let display_marker = matches!(&target, RecordingTarget::Display(_)).then_some((
            (i64::from(window.bounds.x) + i64::from(window.bounds.width / 2)
                - i64::from(display.bounds.x))
            .max(0) as u32,
            (i64::from(window.bounds.y) + i64::from(window.bounds.height / 2)
                - i64::from(display.bounds.y))
            .max(0) as u32,
        ));
        let session = RecordingSession::start(
            RecordingOptions {
                target,
                destination: root.clone(),
                system_audio: true,
                fps: 15,
            },
            runtime.clone(),
        )
        .unwrap();
        let started = Instant::now();
        let mut memory = vec!["elapsed_ms,parent_working_set,encoder_working_set".to_string()];
        let mut next_sample = Duration::ZERO;
        let mut pause_verified = false;
        loop {
            let snapshot = session.snapshot();
            if started.elapsed() >= next_sample {
                let encoder = fs::read(snapshot.recovery_directory.join("encoder-process.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                    .and_then(|json| json.get("pid").and_then(|v| v.as_u64()))
                    .and_then(|pid| working_set(pid as u32));
                memory.push(format!(
                    "{},{},{}",
                    started.elapsed().as_millis(),
                    working_set(std::process::id())
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                    encoder.map(|v| v.to_string()).unwrap_or_default()
                ));
                next_sample = started.elapsed() + Duration::from_secs(1);
            }
            assert_ne!(snapshot.phase, RecordingPhase::Failed, "{snapshot:?}");
            if name == "window"
                && !pause_verified
                && snapshot.phase == RecordingPhase::Recording
                && snapshot.elapsed > Duration::from_secs(1)
            {
                session.pause();
                let paused = session.snapshot();
                assert_eq!(paused.phase, RecordingPhase::Paused);
                thread::sleep(Duration::from_millis(700));
                let still_paused = session.snapshot();
                assert_eq!(still_paused.phase, RecordingPhase::Paused);
                assert_eq!(
                    still_paused.elapsed, paused.elapsed,
                    "real WGC/WASAPI input must not advance paused media time"
                );
                session.resume();
                assert_eq!(session.snapshot().phase, RecordingPhase::Recording);
                pause_verified = true;
            }
            if snapshot.phase == RecordingPhase::Recording
                && snapshot.elapsed > Duration::from_secs(capture_seconds)
            {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(capture_seconds + 20),
                "{snapshot:?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
        let wall_duration = started.elapsed();
        session.stop();
        session.stop();
        fs::write(root.join(format!("{name}-memory.csv")), memory.join("\n")).unwrap();
        let settled = session.wait();
        assert_eq!(settled.phase, RecordingPhase::Ready, "{settled:?}");
        let source = settled.source.clone().unwrap();
        if name == "window" {
            assert!(pause_verified);
            assert!(
                source.duration + Duration::from_millis(400) < wall_duration,
                "settled media must omit the actual paused interval: media={:?}, wall={wall_duration:?}",
                source.duration
            );
            report.push(format!("window recording pause/resume: paused 700ms, frozen media clock confirmed, settled media={:?}, wall={wall_duration:?}", source.duration));
        }
        assert!(source.has_system_audio, "{settled:?}");
        assert_eq!(settled.system_audio, SystemAudioStatus::Captured);
        if alternate {
            report.push(capture_fixture(&format!("{name}-after-recording")));
        }
        measure_marker_timing(&runtime, &source, display_marker, &root, name);
        let preview = source
            .preview_frame(&runtime, source.duration / 2, 640)
            .unwrap();
        assert!(preview.rgba.iter().any(|&v| v > 20));
        let raw = root.join(format!("{name}-preview.rgba"));
        fs::write(&raw, &preview.rgba).unwrap();
        runtime
            .run(
                "ffmpeg.exe",
                vec![
                    "-v".into(),
                    "error".into(),
                    "-n".into(),
                    "-f".into(),
                    "rawvideo".into(),
                    "-pixel_format".into(),
                    "rgba".into(),
                    "-video_size".into(),
                    format!("{}x{}", preview.width, preview.height),
                    "-i".into(),
                    raw.display().to_string(),
                    "-frames:v".into(),
                    "1".into(),
                    "-threads".into(),
                    "2".into(),
                    "-update".into(),
                    "1".into(),
                    root.join(format!("{name}-preview.png"))
                        .display()
                        .to_string(),
                ],
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(20)),
            )
            .unwrap();
        for (format, suffix) in [
            (ExportFormat::Mp4, "mp4"),
            (
                ExportFormat::Gif {
                    max_width: 640,
                    fps: 10,
                },
                "gif",
            ),
        ] {
            let output = root.join(format!("{name}.{suffix}"));
            if !output.exists() {
                let job = ExportJob::start(
                    source.clone(),
                    ExportOptions {
                        range: TimeRange {
                            start: Duration::from_millis(300),
                            end: Duration::from_millis(2300),
                        },
                        destination: output.clone(),
                        format,
                    },
                    runtime.clone(),
                )
                .unwrap();
                let result = job.wait();
                assert_eq!(result.phase, ExportPhase::Complete, "{result:?}");
            }
        }
        let stats = runtime
            .run(
                "ffmpeg.exe",
                vec![
                    "-hide_banner".into(),
                    "-i".into(),
                    source.path.display().to_string(),
                    "-vn".into(),
                    "-af".into(),
                    "astats=metadata=0:reset=0".into(),
                    "-f".into(),
                    "null".into(),
                    "pipe:1".into(),
                ],
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(30)),
            )
            .unwrap();
        let text = String::from_utf8_lossy(&stats.stderr);
        assert!(
            text.lines()
                .any(|line| line.contains("RMS level dB:") && !line.contains("-inf")),
            "System loopback captured no audible signal: {text}"
        );
        fs::write(root.join(format!("{name}-audio-stats.log")), &stats.stderr).unwrap();
        report.push(format!(
            "{name}: source={} duration={:?} size={}x{} audio={:?}",
            source.path.display(),
            source.duration,
            source.width,
            source.height,
            settled.system_audio
        ));
        drop(session);
    }
    let session = RecordingSession::start(
        RecordingOptions {
            target: RecordingTarget::Window(window.id),
            destination: root.clone(),
            system_audio: false,
            fps: 15,
        },
        runtime.clone(),
    )
    .unwrap();
    let started = Instant::now();
    while session.snapshot().elapsed < Duration::from_secs(2) {
        assert!(started.elapsed() < Duration::from_secs(20));
        assert_ne!(session.snapshot().phase, RecordingPhase::Failed);
        thread::sleep(Duration::from_millis(50));
    }
    fixture.close();
    let closing = Instant::now();
    while unsafe {
        windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(windows::Win32::Foundation::HWND(
            window.id as usize as *mut _,
        )))
    }
    .as_bool()
    {
        assert!(
            closing.elapsed() < Duration::from_secs(5),
            "Owned fixture did not destroy its HWND after close request"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let started = Instant::now();
    while !matches!(
        session.snapshot().phase,
        RecordingPhase::Ready | RecordingPhase::Failed
    ) {
        assert!(
            started.elapsed() < Duration::from_secs(25),
            "source loss did not settle"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let settled = session.wait();
    assert_eq!(settled.phase, RecordingPhase::Failed);
    assert!(
        settled.source.as_ref().is_some_and(|s| s.path.is_file()),
        "{settled:?}"
    );
    report.push(format!("window source loss: {settled:?}"));
    fs::write(root.join("result.txt"), report.join("\n")).unwrap();
}
struct OwnedFixture {
    process: media::StreamingProcess,
    close: PathBuf,
}

fn write_marker_wave(path: &std::path::Path) {
    use std::io::Write;
    let rate = 48000u32;
    let frames = rate * 2;
    let bytes = frames * 4;
    let mut wave = Vec::with_capacity(bytes as usize + 44);
    wave.extend_from_slice(b"RIFF");
    wave.extend_from_slice(&(bytes + 36).to_le_bytes());
    wave.extend_from_slice(b"WAVEfmt ");
    wave.extend_from_slice(&16u32.to_le_bytes());
    wave.extend_from_slice(&1u16.to_le_bytes());
    wave.extend_from_slice(&2u16.to_le_bytes());
    wave.extend_from_slice(&rate.to_le_bytes());
    wave.extend_from_slice(&(rate * 4).to_le_bytes());
    wave.extend_from_slice(&4u16.to_le_bytes());
    wave.extend_from_slice(&16u16.to_le_bytes());
    wave.extend_from_slice(b"data");
    wave.extend_from_slice(&bytes.to_le_bytes());
    for frame in 0..frames {
        let value = if frame < 5760 {
            ((f64::from(frame) * 523. * std::f64::consts::TAU / f64::from(rate)).sin() * 200.)
                as i16
        } else {
            0
        };
        wave.extend_from_slice(&value.to_le_bytes());
        wave.extend_from_slice(&value.to_le_bytes());
    }
    let mut file = fs::File::create(path).unwrap();
    file.write_all(&wave).unwrap();
    file.sync_all().unwrap();
}

fn rising_edges(values: &[f64], step: f64, threshold: f64) -> Vec<f64> {
    let mut edges = Vec::new();
    let mut above = false;
    for (index, value) in values.iter().enumerate() {
        let next = *value >= threshold;
        if next && !above {
            edges.push(index as f64 * step);
        }
        above = next;
    }
    edges
}

fn measure_marker_timing(
    runtime: &MediaRuntime,
    source: &RecordedSource,
    marker: Option<(u32, u32)>,
    root: &std::path::Path,
    name: &str,
) {
    let (x, y) = marker.unwrap_or((source.width / 2, source.height / 2));
    let length = source.duration.min(Duration::from_secs(125));
    let pixels = runtime
        .run(
            "ffmpeg.exe",
            vec![
                "-v".into(),
                "error".into(),
                "-nostdin".into(),
                "-i".into(),
                source.path.display().to_string(),
                "-t".into(),
                decimal_time(length),
                "-vf".into(),
                format!(
                    "format=rgb24,crop=1:1:{}:{},fps=30",
                    x.min(source.width - 1),
                    y.min(source.height - 1)
                ),
                "-pix_fmt".into(),
                "rgb24".into(),
                "-threads".into(),
                "2".into(),
                "-f".into(),
                "rawvideo".into(),
                "pipe:1".into(),
            ],
            root,
            &Control::default(),
            64 * 1024,
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    let brightness: Vec<f64> = pixels
        .stdout
        .chunks_exact(3)
        .map(|pixel| pixel.iter().map(|&v| f64::from(v)).sum())
        .collect();
    let video_edges = rising_edges(&brightness, 1. / 30., 690.);
    let audio = runtime
        .run(
            "ffmpeg.exe",
            vec![
                "-v".into(),
                "error".into(),
                "-nostdin".into(),
                "-i".into(),
                source.path.display().to_string(),
                "-t".into(),
                decimal_time(length),
                "-vn".into(),
                "-ac".into(),
                "1".into(),
                "-ar".into(),
                "16000".into(),
                "-c:a".into(),
                "pcm_f32le".into(),
                "-threads".into(),
                "2".into(),
                "-f".into(),
                "f32le".into(),
                "pipe:1".into(),
            ],
            root,
            &Control::default(),
            16 * 1024 * 1024,
            Some(Duration::from_secs(30)),
        )
        .unwrap();
    let samples: Vec<f64> = audio
        .stdout
        .chunks_exact(4)
        .map(|sample| f64::from(f32::from_le_bytes(sample.try_into().unwrap())))
        .collect();
    let rms: Vec<f64> = samples
        .chunks(80)
        .map(|chunk| (chunk.iter().map(|v| v * v).sum::<f64>() / chunk.len() as f64).sqrt())
        .collect();
    let peak = rms.iter().copied().fold(0., f64::max);
    let threshold = (peak * 0.3).max(0.0008);
    let audio_edges = rising_edges(&rms, 0.005, threshold);
    let mut used = std::collections::BTreeSet::new();
    let mut pairs = Vec::new();
    for &video in video_edges
        .iter()
        .filter(|&&t| t >= 0.25 && t <= length.as_secs_f64() - 0.2)
    {
        if let Some((index, &sound)) = audio_edges
            .iter()
            .enumerate()
            .filter(|(index, t)| !used.contains(index) && (**t - video).abs() < 0.75)
            .min_by(|a, b| ((a.1 - video).abs()).total_cmp(&(b.1 - video).abs()))
        {
            used.insert(index);
            pairs.push((video, sound, (sound - video) * 1000.));
        }
    }
    let mut csv =
        String::from("video_marker_seconds,audio_envelope_seconds,audio_minus_video_ms\n");
    for (video, audio, offset) in &pairs {
        csv.push_str(&format!("{video:.6},{audio:.6},{offset:.3}\n"));
    }
    fs::write(root.join(format!("{name}-marker-timing.csv")), csv).unwrap();
    let envelope = std::iter::once("seconds,rms".to_string())
        .chain(
            rms.iter()
                .enumerate()
                .map(|(index, value)| format!("{:.6},{value:.9}", index as f64 * 0.005)),
        )
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(root.join(format!("{name}-audio-envelope.csv")), envelope).unwrap();
    let markers = std::iter::once("seconds,rgb_sum".to_string())
        .chain(
            brightness
                .iter()
                .enumerate()
                .map(|(index, value)| format!("{:.6},{value:.1}", index as f64 / 30.)),
        )
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(root.join(format!("{name}-video-marker.csv")), markers).unwrap();
    let observations = serde_json::json!({"kind":"recorded-fixture-end-to-end-marker-timing","source":source.path,"video_edges_seconds":video_edges,"audio_edges_seconds":audio_edges,"paired_events":pairs.len(),"audio_rms_threshold":threshold,"captured_video_fps":15,"video_analysis_fps":30,"audio_envelope_step_ms":5,"roi":{"x":x,"y":y},"automatic_conclusion":if pairs.is_empty(){"inconclusive: no isolated matching markers"}else{"timing observations only; not a capture-only synchronization pass"},"limitation":"WinForms timer painting, SoundPlayer asynchronous device startup/loop timing, native output latency and capture/encoding are combined. Fixture source delay is not independently calibrated. System mix may contain unrelated audio. Positive offset means recorded audio envelope follows recorded white flash. Video timing is quantized by 15fps acquisition; 30fps analysis does not improve native timing precision."});
    write_json(
        &root.join(format!("{name}-marker-timing.json")),
        &observations,
    )
    .unwrap();
    let job = ExportJob::start(
        source.clone(),
        ExportOptions {
            range: TimeRange {
                start: Duration::ZERO,
                end: source.duration.min(Duration::from_secs(6)),
            },
            destination: root.join(format!("{name}-sync-review.mp4")),
            format: ExportFormat::Mp4,
        },
        runtime.clone(),
    )
    .unwrap();
    let result = job.wait();
    assert_eq!(result.phase, ExportPhase::Complete, "{result:?}");
}

fn working_set(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::OpenProcess};
    #[repr(C)]
    struct Counters {
        bytes: u32,
        faults: u32,
        sizes: [usize; 8],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(
            process: windows_sys::Win32::Foundation::HANDLE,
            counters: *mut Counters,
            bytes: u32,
        ) -> i32;
    }
    unsafe {
        let process = OpenProcess(0x0410, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut counters = Counters {
            bytes: std::mem::size_of::<Counters>() as u32,
            faults: 0,
            sizes: [0; 8],
        };
        let result = K32GetProcessMemoryInfo(
            process,
            &mut counters,
            std::mem::size_of::<Counters>() as u32,
        );
        CloseHandle(process);
        (result != 0).then_some(counters.sizes[1] as u64)
    }
}
impl OwnedFixture {
    fn close(&mut self) {
        let _ = fs::write(&self.close, b"close");
    }
}
impl Drop for OwnedFixture {
    fn drop(&mut self) {
        self.close();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if lock(&self.process.child)
                .try_wait()
                .ok()
                .flatten()
                .is_some()
            {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        self.process.terminator().terminate();
        let _ = lock(&self.process.child).wait();
    }
}
