//! Usable video encoding capability. Preferences never depend on probe completion.
use super::adapter::{ExecutionContext, ManagedCommand};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::{Mutex, OnceLock}, time::Duration};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EncodingPreference {
    #[default]
    Auto,
    Hardware,
    Cpu,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Encoder { Nvenc, Qsv, Amf, VideoToolbox, Cpu }
impl Encoder {
    pub fn name(self) -> &'static str {
        match self { Self::Nvenc => "h264_nvenc", Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf", Self::VideoToolbox => "h264_videotoolbox", Self::Cpu => "libx264" }
    }
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Nvenc => &["-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "18", "-b:v", "0", "-spatial-aq", "1", "-temporal-aq", "1"],
            Self::Qsv => &["-preset", "medium", "-global_quality", "20"],
            Self::Amf => &["-quality", "balanced", "-rc", "cqp", "-qp_i", "20", "-qp_p", "22"],
            Self::VideoToolbox => &["-allow_sw", "0", "-q:v", "65"],
            Self::Cpu => &["-preset", "faster", "-crf", "18", "-threads", "4"],
        }
    }
}

const CACHE_AGE_MS: u64 = 60 * 60 * 1000;
#[derive(Clone)]
struct Capability { encoder: Encoder, tested_at: u64 }
static CAPABILITIES: OnceLock<Mutex<BTreeMap<String, Capability>>> = OnceLock::new();

/// Runs only on the owned download worker. No startup, UI or settings call awaits detection.
pub(crate) fn select(context: &ExecutionContext<'_>, preference: EncodingPreference) -> Result<Encoder, String> {
    if preference == EncodingPreference::Cpu { return Ok(Encoder::Cpu); }
    let key = capability_key(context)?;
    let now = super::progress::now_ms();
    if let Some(cached) = super::lock(CAPABILITIES.get_or_init(Default::default)).get(&key).cloned()
        && now >= cached.tested_at && now - cached.tested_at < CACHE_AGE_MS {
        return Ok(cached.encoder);
    }
    #[cfg(windows)]
    let candidates = [Encoder::Nvenc, Encoder::Qsv, Encoder::Amf];
    #[cfg(target_os = "macos")]
    let candidates = [Encoder::VideoToolbox];
    #[cfg(not(any(windows, target_os = "macos")))]
    let candidates: [Encoder; 0] = [];
    let mut selected = Encoder::Cpu;
    for encoder in candidates {
        if context.cancelled() { return Err("E_CANCELLED: encoding detection cancelled".into()); }
        if usable(context, encoder)? { selected = encoder; break; }
    }
    let mut cache = super::lock(CAPABILITIES.get_or_init(Default::default));
    if cache.len() >= 32 { cache.clear(); }
    cache.insert(key, Capability { encoder: selected, tested_at: now });
    Ok(selected)
}

pub(crate) fn capability_key(context: &ExecutionContext<'_>) -> Result<String, String> {
    Ok(format!("{}|{}|{}|{}", context.lease.digest,
        context.tool("ffmpeg.exe")?.display(), context.tool("ffprobe.exe")?.display(), device_fingerprint()))
}
pub(crate) fn encoder_failed(key: &str) {
    if let Some(capability) = super::lock(CAPABILITIES.get_or_init(Default::default)).get_mut(key) {
        capability.encoder = Encoder::Cpu;
        capability.tested_at = super::progress::now_ms();
    }
}

fn usable(context: &ExecutionContext<'_>, encoder: Encoder) -> Result<bool, String> {
    let directory = tempfile::Builder::new().prefix("encoding-probe-").tempdir_in(context.workspace())
        .map_err(|_| "E_ENCODING_PROBE: cannot create probe workspace")?;
    let path = directory.path().join("probe.mp4");
    let mut args = words(&["-hide_banner", "-nostdin", "-v", "error", "-threads", "4", "-filter_threads", "2", "-f", "lavfi", "-i",
        "testsrc2=size=1920x1080:rate=30", "-frames:v", "6", "-an", "-c:v", encoder.name()]);
    args.extend(words(encoder.options()));
    args.extend(words(&["-pix_fmt", "yuv420p", "-fps_mode", "passthrough", "-y"]));
    args.push(path.display().to_string());
    if run(context, "ffmpeg.exe", args)?.is_none() { return Ok(false); }
    let mut args = words(&["-v", "error", "-show_streams", "-show_format", "-of", "json"]);
    args.push(path.display().to_string());
    let Some(bytes) = run(context, "ffprobe.exe", args)? else { return Ok(false); };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Ok(false); };
    if !probe_matches(&value) { return Ok(false); }
    let mut args = words(&["-hide_banner", "-nostdin", "-v", "error", "-threads", "4", "-xerror", "-i"]);
    args.push(path.display().to_string());
    args.extend(words(&["-map", "0:v:0", "-f", "null", "-"]));
    Ok(run(context, "ffmpeg.exe", args)?.is_some())
}
fn probe_matches(value: &serde_json::Value) -> bool {
    let Some(streams) = value["streams"].as_array() else { return false; };
    streams.len() == 1 && streams[0]["codec_type"] == "video" && streams[0]["codec_name"] == "h264"
        && streams[0]["pix_fmt"] == "yuv420p" && streams[0]["width"] == 1920 && streams[0]["height"] == 1080
        && streams[0]["nb_frames"].as_str().and_then(|s| s.parse::<u64>().ok()) == Some(6)
        && value["format"]["duration"].as_str().and_then(|s| s.parse::<f64>().ok())
            .is_some_and(|duration| duration.is_finite() && (0.15..0.3).contains(&duration))
}
fn run(context: &ExecutionContext<'_>, tool: &'static str, args: Vec<String>) -> Result<Option<Vec<u8>>, String> {
    let result = context.run(ManagedCommand { tool, args, stdout_limit: 65536, stderr_limit: 16384,
        timeout: Some(Duration::from_secs(15)) }, None)?;
    if context.cancelled() { return Err("E_CANCELLED: encoding detection cancelled".into()); }
    if !result.facts.resources_releasable() { return Err("E_ENCODING_PROBE: resources not settled".into()); }
    Ok((result.exit_code == 0 && !result.facts.stdout_truncated && !result.facts.stderr_truncated).then_some(result.stdout))
}
fn words(values: &[&str]) -> Vec<String> { values.iter().map(|s| (*s).into()).collect() }

#[cfg(windows)]
fn device_fingerprint() -> String {
    use windows::{core::PCWSTR, Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW}};
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let string = |units: &[u16]| String::from_utf16_lossy(&units[..units.iter().position(|u| *u == 0).unwrap_or(units.len())]);
    let mut devices = Vec::new();
    for index in 0..32 {
        let mut device = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut device, 0) }.as_bool() { break; }
        let key = string(&device.DeviceKey);
        let key = key.strip_prefix("\\Registry\\Machine\\").unwrap_or(&key);
        let key: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
        let name: Vec<u16> = "DriverVersion".encode_utf16().chain(Some(0)).collect();
        let mut version = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&version) as u32;
        let driver = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ,
            std::ptr::null_mut(), version.as_mut_ptr().cast(), &mut bytes) };
        devices.push(format!("{}|{}|{}", string(&device.DeviceID), string(&device.DeviceString),
            if driver == 0 { string(&version) } else { String::new() }));
    }
    devices.sort();
    devices.join(";")
}
#[cfg(target_os = "macos")]
fn device_fingerprint() -> String {
    let mut parts = Vec::new();
    for name in [c"hw.model", c"kern.osversion"] {
        let mut buffer = [0u8; 256];
        let mut length = buffer.len();
        if unsafe { libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut length, std::ptr::null_mut(), 0) } == 0 {
            parts.push(String::from_utf8_lossy(&buffer[..length.min(buffer.len())]).trim_end_matches('\0').to_owned());
        }
    }
    parts.join(";")
}
#[cfg(not(any(windows, target_os = "macos")))]
fn device_fingerprint() -> String { String::new() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "actual managed encoder probe; requires AMEOW_RUNTIME_TEST_ROOT and AMEOW_ENCODING_EVIDENCE_ROOT"]
    fn native_managed_hardware_probe_and_cpu_override() -> Result<(), String> {
        use super::super::{composition, process_supervisor::{Control, ProcessObservation}, runtime::RuntimeManager};
        use std::{fs, path::PathBuf, sync::Arc};
        let root = PathBuf::from(std::env::var("AMEOW_RUNTIME_TEST_ROOT").map_err(|e| e.to_string())?);
        let evidence = PathBuf::from(std::env::var("AMEOW_ENCODING_EVIDENCE_ROOT").map_err(|e| e.to_string())?);
        fs::create_dir_all(&evidence).map_err(|e| e.to_string())?;
        let requirements = composition::requirements().subset(&["ffmpeg.exe", "ffprobe.exe"]);
        let control = Control::default();
        let lease = RuntimeManager::new(root).prepare(&requirements, &control, Arc::new(|_| {}), |_| {})?;
        let observations = Default::default();
        let settlements = Arc::new(Mutex::new(Vec::new()));
        let seen = settlements.clone();
        let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4, media_observations: &observations, authentication: None, workspace: &evidence, lease: &lease,
            requirements: &requirements, control: &control, observer: Arc::new(move |event| {
                if let ProcessObservation::Settled(facts) = event { super::super::lock(&seen).push(facts); }
            }), admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}) };
        assert_eq!(select(&context, EncodingPreference::Cpu)?, Encoder::Cpu);
        assert!(super::super::lock(&settlements).is_empty(), "CPU preference never waits on a probe");
        let selected = select(&context, EncodingPreference::Auto)?;
        let count = super::super::lock(&settlements).len();
        if let Ok(expected) = std::env::var("AMEOW_EXPECT_ENCODER") { assert_eq!(selected.name(), expected); }
        assert_eq!(select(&context, EncodingPreference::Hardware)?, selected);
        assert_eq!(super::super::lock(&settlements).len(), count, "capability cache does not rerun tools");
        assert_eq!(select(&context, EncodingPreference::Cpu)?, Encoder::Cpu);
        let facts = super::super::lock(&settlements);
        assert!(!facts.is_empty() && facts.iter().all(|f| f.resources_releasable()));
        fs::write(evidence.join("capability.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "encoder":selected.name(), "managed_digest":lease.digest, "device":device_fingerprint(),
            "cpu_override_processes":0, "cache_hit":true, "settled_processes":facts.len(),
            "all_resources_released":true, "runner":std::env::current_exe().map_err(|e| e.to_string())?
        })).unwrap()).map_err(|e| e.to_string())?;
        Ok(())
    }
    #[test]
    fn probe_requires_actual_h264_frames_and_expected_geometry() {
        let valid = serde_json::json!({"streams":[{"codec_type":"video","codec_name":"h264","pix_fmt":"yuv420p","width":1920,"height":1080,"nb_frames":"6"}],"format":{"duration":"0.200000"}});
        assert!(probe_matches(&valid));
        for (key, value) in [("codec_name", serde_json::json!("hevc")), ("pix_fmt", serde_json::json!("yuv420p10le")),
            ("width", serde_json::json!(1280)), ("nb_frames", serde_json::json!("0"))] {
            let mut invalid = valid.clone(); invalid["streams"][0][key] = value;
            assert!(!probe_matches(&invalid), "{key}");
        }
    }
}
