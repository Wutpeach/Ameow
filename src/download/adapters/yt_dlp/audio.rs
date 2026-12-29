//! Extract one track from an identity-checked, workspace-owned transfer.
use super::*;
use crate::download::request::Identity;
use std::time::Duration;

fn output(codec: &str) -> (&'static str, &'static str) {
    match codec {
        "aac" | "alac" => ("audio.m4a", "copy"),
        "mp3" => ("audio.mp3", "copy"),
        _ => ("audio.m4a", "aac"),
    }
}

pub(super) fn extract(context: &ExecutionContext<'_>, path: &Path, identity: Identity) -> Result<ProducedArtifact, String> {
    let input = path.display().to_string();
    let probe = context.run(ManagedCommand {
        tool: "ffprobe.exe",
        args: ["-v", "error", "-protocol_whitelist", "file", "-select_streams", "a:0", "-show_entries", "stream=codec_name", "-of", "json", &input].map(String::from).into(),
        stdout_limit: 65536, stderr_limit: 65536, timeout: Some(Duration::from_secs(30)),
    }, None)?;
    if probe.exit_code != 0 || !probe.facts.resources_releasable() || probe.facts.stdout_truncated {
        return Err("E_MEDIA_UNVERIFIED: audio probe failed".into());
    }
    let info: Value = serde_json::from_slice(&probe.stdout).map_err(|_| "E_MEDIA_UNVERIFIED: invalid audio probe")?;
    let streams = info["streams"].as_array().ok_or("E_MEDIA_UNVERIFIED: audio streams unknown")?;
    let stream = streams.first().ok_or("E_AUDIO_MISSING")?;
    let (name, codec) = output(stream["codec_name"].as_str().unwrap_or_default());
    let mut args = vec!["-nostdin", "-n", "-v", "error", "-xerror", "-protocol_whitelist", "file", "-i", &input,
        "-map", "0:a:0", "-map_metadata", "-1", "-map_chapters", "-1", "-vn", "-c:a", codec];
    if codec == "aac" { args.extend(["-b:a", "192k"]); }
    args.push(name);
    let result = context.run(ManagedCommand {
        tool: "ffmpeg.exe", args: args.into_iter().map(String::from).collect(),
        stdout_limit: 65536, stderr_limit: 65536, timeout: None,
    }, None)?;
    if result.exit_code != 0 || !result.facts.resources_releasable() {
        return Err("E_MEDIA_INVALID: audio extraction failed".into());
    }
    Ok(ProducedArtifact { relative_path: name.into(), identity, kind: MediaKind::Audio, verification: VerificationRequirements::Audio })
}

#[test]
fn audio_preserves_compatible_codecs() {
    assert_eq!(output("aac"), ("audio.m4a", "copy"));
    assert_eq!(output("mp3"), ("audio.mp3", "copy"));
    assert_eq!(output("opus"), ("audio.m4a", "aac"));
}
