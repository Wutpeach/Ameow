use super::tests::{evidence_root, real_runtime};
use super::*;
use crate::download::process_supervisor::Control;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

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
    if !wav.exists() {
        runtime
            .run(
                "ffmpeg.exe",
                vec![
                    "-v".into(),
                    "error".into(),
                    "-n".into(),
                    "-f".into(),
                    "lavfi".into(),
                    "-i".into(),
                    "sine=frequency=523:sample_rate=48000".into(),
                    "-t".into(),
                    "2".into(),
                    "-af".into(),
                    "volume=0.08".into(),
                    "-c:a".into(),
                    "pcm_s16le".into(),
                    wav.display().to_string(),
                ],
                &root,
                &Control::default(),
                1024,
                Some(Duration::from_secs(20)),
            )
            .unwrap();
    }
    let script = root.join("owned-fixture.ps1");
    let close = root.join("close-fixture");
    if close.exists() {
        fs::remove_file(&close).unwrap();
    }
    let script_text = r#"param([string]$Tone,[string]$Close)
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
$player.PlayLooping()
$clock = [Diagnostics.Stopwatch]::StartNew()
$timer = New-Object Windows.Forms.Timer
$timer.Interval = 100
$timer.Add_Tick({
  $label.Text = 'Native target ' + [Math]::Round($clock.Elapsed.TotalSeconds,1)
  if ((Test-Path -LiteralPath $Close) -or $clock.Elapsed.TotalSeconds -gt 240) { $f.Close() }
})
$timer.Start()
[Windows.Forms.Application]::Run($f)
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
    let mut fixture = OwnedFixture { child, close };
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
        session.stop();
        session.stop();
        fs::write(root.join(format!("{name}-memory.csv")), memory.join("\n")).unwrap();
        let settled = session.wait();
        assert_eq!(settled.phase, RecordingPhase::Ready, "{settled:?}");
        let source = settled.source.clone().unwrap();
        assert!(source.has_system_audio, "{settled:?}");
        assert_eq!(settled.system_audio, SystemAudioStatus::Captured);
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
    child: std::process::Child,
    close: PathBuf,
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
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
