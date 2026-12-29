//! Native product mapping and selected-result attestation, never candidate ranking.
use crate::download::{
    contract::{VideoCodec, VideoExpectation},
    current_page::SourceAudio,
    request::Quality,
};
use serde_json::Value;

pub fn expression(quality: Quality) -> &'static str {
    match quality {
        Quality::Highest => "bv*[_ameow_audio_viable!=?no]+ba/bv*[_ameow_audio_viable!=?no]/b[_ameow_audio_viable!=?no]",
        Quality::Balanced => "bv*[_ameow_balanced=yes][_ameow_audio_viable!=?no]+ba/bv*[_ameow_balanced=yes][_ameow_audio_viable!=?no]/b[_ameow_balanced=yes][_ameow_audio_viable!=?no]",
        Quality::Saver => "bv*[_ameow_saver=yes][_ameow_audio_viable!=?no]+ba/bv*[_ameow_saver=yes][_ameow_audio_viable!=?no]/b[_ameow_saver=yes][_ameow_audio_viable!=?no]",
    }
}
pub(super) struct PreparedQuality {
    root: std::path::PathBuf,
    _source: std::fs::File,
}
pub(super) fn prepare(args:&mut Vec<String>,accepted:&crate::download::request::Accepted,workspace:&std::path::Path,phase:&str)->Result<PreparedQuality,String>{
    use std::io::Write;
    let root=workspace.join(format!("quality-plugins-{phase}"));let directory=root.join("ameow/yt_dlp_plugins/postprocessor");
    std::fs::create_dir_all(&directory).map_err(|_|"E_STORAGE")?;
    let mut options=std::fs::OpenOptions::new();options.read(true).write(true).create_new(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);}
    let mut source=options.open(directory.join("ameow_quality.py")).map_err(|_|"E_STORAGE")?;
    source.write_all(include_bytes!("quality.py")).map_err(|_|"E_STORAGE")?;source.flush().map_err(|_|"E_STORAGE")?;
    let prepared = PreparedQuality { root, _source: source };
    prepared.append(args, accepted, phase);
    Ok(prepared)
}
impl PreparedQuality {
    // Resolution and transfer share immutable, application-authored code. Keep
    // its source lease alive while each invocation selects its own expression.
    pub(super) fn append(&self, args: &mut Vec<String>, accepted: &crate::download::request::Accepted, phase: &str) {
        let plugin = if accepted.intent.clip.is_some_and(|clip| clip.precise) {
            "AmeowQuality:when=pre_process;precise=yes"
        } else {
            "AmeowQuality:when=pre_process"
        };
        args.extend(["--plugin-dirs".into(),self.root.display().to_string(),"--use-postprocessor".into(),plugin.into()]);
        let expression=if accepted.artifact == crate::download::request::RequestedArtifact::Audio {
            // Only resolution may inspect a known silent video. Never transfer it as a fallback.
            if phase == "resolve" { "ba/b/b*" } else { "ba/b" }.into()
        } else if let Some(edge)=accepted.exact_short_edge {format!("bv*[_ameow_short_edge=edge{edge}][_ameow_audio_viable!=?no]+ba/bv*[_ameow_short_edge=edge{edge}][_ameow_audio_viable!=?no]/b[_ameow_short_edge=edge{edge}][_ameow_audio_viable!=?no]")}else{expression(accepted.intent.quality).into()};
        if let Some(index)=args.iter().position(|value|value=="--format"){args[index+1]=expression;}
        if accepted.exact_short_edge.is_some(){if let Some(index)=args.iter().position(|value|value=="--format-sort"){args[index+1]="res,hasaud,+vcodec:avc".into();}}
    }
}
fn requires_audio(row: &Value) -> bool {
    SourceAudio::codec(&row["acodec"]) == SourceAudio::Required
}

pub(super) fn source_requires_audio(metadata: &Value) -> bool {
    metadata["formats"].as_array().filter(|rows| !rows.is_empty())
        .map_or_else(|| requires_audio(metadata), |rows| rows.iter().any(requires_audio))
}
pub fn codec(value: &str) -> Result<VideoCodec, String> {
    if value.starts_with("avc") || value.starts_with("h264") {
        Ok(VideoCodec::H264)
    } else if value.starts_with("hev") || value.starts_with("hvc") {
        Ok(VideoCodec::Hevc)
    } else if value.starts_with("vp9") || value.starts_with("vp09") {
        Ok(VideoCodec::Vp9)
    } else if value.starts_with("av01") || value.starts_with("av1") {
        Ok(VideoCodec::Av1)
    } else if !matches!(value, "" | "unknown" | "N/A" | "?")
        && value != "none"
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        Ok(VideoCodec::Other(value.into()))
    } else {
        Err("Selected video codec is missing/invalid".into())
    }
}
pub(super) fn chosen(metadata: &Value) -> Vec<&Value> {
    let selected = metadata
        .get("requested_formats")
        .and_then(Value::as_array)
        .or_else(|| {
            metadata
                .get("requested_downloads")
                .and_then(Value::as_array)
        })
        .map_or_else(
            || vec![metadata],
            |selected| selected.iter().collect::<Vec<_>>(),
        );
    if selected.len() == 1
        && let Some(members) = selected[0]
            .get("requested_formats")
            .and_then(Value::as_array)
    {
        return members.iter().collect();
    }
    selected
}
pub fn expectation(metadata: &Value, quality: Quality) -> VideoExpectation {
    let selected = chosen(metadata);
    let videos: Vec<_> = selected
        .iter()
        .filter(|s| s["vcodec"].as_str().is_some_and(|s| s != "none"))
        .collect();
    let video = (videos.len() == 1).then(|| *videos[0]);
    VideoExpectation {
        height: video.and_then(|v| v["height"].as_u64()).filter(|h| *h > 0),
        codec: video
            .and_then(|v| v["vcodec"].as_str())
            .and_then(|s| codec(s).ok()),
        requires_audio: selected.into_iter().any(requires_audio),
        height_cap: quality.cap(),
        output: None,
    }
}

pub fn consistent(left: &VideoExpectation, right: &VideoExpectation) -> bool {
    left.height.zip(right.height).is_none_or(|(a, b)| a == b)
        && left
            .codec
            .as_ref()
            .zip(right.codec.as_ref())
            .is_none_or(|(a, b)| {
                matches!(a, VideoCodec::Other(_)) || matches!(b, VideoCodec::Other(_)) || a == b
            })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn resolve_and_transfer_share_one_guarded_quality_source() {
        use crate::download::request::{Accepted, ClipRange, DownloadIntent, RequestedArtifact};
        for (artifact, exact, precise) in [
            (RequestedArtifact::Media, None, false),
            (RequestedArtifact::Media, Some(480), true),
            (RequestedArtifact::Audio, None, false),
            (RequestedArtifact::Cover, None, false),
        ] {
            let workspace = tempfile::tempdir().unwrap();
            let mut accepted = Accepted::new(DownloadIntent {
                url: "https://example.com/video".into(), output_dir: workspace.path().into(),
                quality: Quality::Balanced, encoding: Default::default(),
                clip: precise.then_some(ClipRange { start_ms: 1000, end_ms: 4000, precise: true }),
            }).unwrap();
            accepted.artifact = artifact;
            accepted.exact_short_edge = exact;
            let base = vec!["--format".into(), "old".into(), "--format-sort".into(), "old-sort".into()];
            let mut resolve = base.clone();
            let quality = prepare(&mut resolve, &accepted, workspace.path(), "resolve").unwrap();
            let mut transfer = base;
            quality.append(&mut transfer, &accepted, "transfer");
            let option = |args: &[String], name: &str| args.windows(2).find(|p| p[0] == name).unwrap()[1].clone();
            assert_eq!(option(&resolve, "--plugin-dirs"), option(&transfer, "--plugin-dirs"));
            // Exactly one source is created for both invocations.
            assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 1);
            let directory = quality.root.join("ameow/yt_dlp_plugins/postprocessor");
            assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
            let source = directory.join("ameow_quality.py");
            assert_eq!(std::fs::read(&source).unwrap(), include_bytes!("quality.py"));
            assert!(!workspace.path().join("quality-plugins-transfer").exists());
            assert_eq!(option(&resolve, "--use-postprocessor"), option(&transfer, "--use-postprocessor"));
            assert_eq!(option(&transfer, "--use-postprocessor").ends_with(";precise=yes"), precise);
            if artifact == RequestedArtifact::Audio {
                assert_eq!(option(&resolve, "--format"), "ba/b/b*");
                assert_eq!(option(&transfer, "--format"), "ba/b");
            } else {
                assert_eq!(option(&resolve, "--format"), option(&transfer, "--format"));
                if exact.is_some() {
                    assert!(option(&transfer, "--format").contains("_ameow_short_edge=edge480"));
                    assert_eq!(option(&transfer, "--format-sort"), "res,hasaud,+vcodec:avc");
                } else {
                    assert_eq!(option(&transfer, "--format"), expression(Quality::Balanced));
                }
            }
            #[cfg(windows)]
            assert!(std::fs::OpenOptions::new().write(true).open(&source).is_err());
        }
    }
    #[test]
    fn failed_quality_source_preparation_never_reuses_or_overwrites_existing_bytes() {
        use crate::download::request::{Accepted, DownloadIntent};
        let workspace = tempfile::tempdir().unwrap();
        let directory = workspace.path().join("quality-plugins-resolve/ameow/yt_dlp_plugins/postprocessor");
        std::fs::create_dir_all(&directory).unwrap();
        let source = directory.join("ameow_quality.py");
        std::fs::write(&source, b"existing").unwrap();
        let accepted = Accepted::new(DownloadIntent {
            url: "https://example.com/video".into(), output_dir: workspace.path().into(),
            quality: Quality::Balanced, encoding: Default::default(), clip: None,
        }).unwrap();
        let mut args = vec!["--format".into(), "old".into()];
        assert!(prepare(&mut args, &accepted, workspace.path(), "resolve").is_err());
        assert_eq!(args, ["--format", "old"]);
        assert_eq!(std::fs::read(&source).unwrap(), b"existing");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 1);
    }
    #[test]
    fn unknown_audio_is_not_proof_of_a_required_track() {
        for codec in [json!(null), json!("n/a"), json!(" ? "), json!("none"), json!("invalid codec")] {
            let row = json!({"width":1920,"height":1080,"acodec":codec});
            assert!(!expectation(&row, Quality::Balanced).requires_audio);
            assert!(!source_requires_audio(&row));
        }
        let metadata = json!({"formats":[{"acodec":"n/a"},{"acodec":"mp4a.40.2"}]});
        assert!(source_requires_audio(&metadata));
        assert!(source_requires_audio(&json!({"formats":[],"acodec":"aac"})));
    }
    #[test]
    fn native_combined_separate_and_nested_observations_agree() {
        let video = json!({"height":480,"vcodec":"avc1.64001e","acodec":"none"});
        let audio = json!({"vcodec":"none","acodec":"mp4a.40.2"});
        let separate = json!({"requested_formats":[video,audio]});
        let combined = json!({"height":480,"vcodec":"avc1.64001e","acodec":"mp4a.40.2"});
        assert_eq!(
            expectation(&combined, Quality::Saver),
            expectation(&separate, Quality::Saver)
        );
        assert_eq!(
            expectation(&combined, Quality::Saver),
            expectation(&json!({"requested_downloads":[separate]}), Quality::Saver)
        );
    }
    #[test]
    fn unknown_fields_and_private_protocols_never_become_admission_failures() {
        for metadata in [
            json!({}),
            json!({"height":null,"vcodec":null,"acodec":null}),
            json!({"requested_formats":[]}),
            json!({"height":0,"vcodec":"none","url":"native:resource","has_drm":true}),
        ] {
            let facts = expectation(&metadata, Quality::Balanced);
            assert_eq!(facts.height, None);
            assert_eq!(facts.codec, None);
            assert!(!facts.requires_audio);
            assert_eq!(facts.height_cap, 1080);
        }
        let silent = expectation(
            &json!({"height":720,"vcodec":"avc1","acodec":"none"}),
            Quality::Balanced,
        );
        assert_eq!(silent.height, Some(720));
        assert_eq!(silent.codec, Some(VideoCodec::H264));
        assert!(!silent.requires_audio);
        let unknown = expectation(&json!({}), Quality::Balanced);
        assert!(consistent(&silent, &unknown));
        let other = expectation(&json!({"height":480,"vcodec":"avc1"}), Quality::Balanced);
        assert!(!consistent(&silent, &other));
        // An observed cap violation is checked against the real file, not source admission.
        assert_eq!(
            expectation(&json!({"height":1080,"vcodec":"avc1"}), Quality::Saver).height,
            Some(1080)
        );
    }
}
