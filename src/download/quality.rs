use super::request::{Accepted, Quality};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualitySource {
    DesktopDefault,
    PolicyOverride,
    Exact,
}
impl QualitySource {
    pub fn selected(policy: Option<Quality>, exact: Option<u64>) -> Self {
        if exact.is_some() { Self::Exact }
        else if policy.is_some() { Self::PolicyOverride }
        else { Self::DesktopDefault }
    }
}

pub fn short_edge(width: Option<u64>, height: Option<u64>) -> Option<u64> {
    width.filter(|n| *n > 0).zip(height.filter(|n| *n > 0)).map(|(w,h)| w.min(h))
}
pub fn validate(quality: Option<Quality>, exact: Option<u64>, clip: bool) -> Result<(), String> {
    if exact.is_some_and(|n| n == 0) || exact.is_some() && (quality.is_some() || clip) {
        return Err("E_INVALID_REQUEST".into());
    }
    Ok(())
}
pub(crate) fn share_query_policy_only(input:&str)->bool {
    url::Url::parse(input).is_ok_and(|url|url.host_str()==Some("www.xiaohongshu.com") && url.query().is_some_and(|query|!query.is_empty()))
}
impl Accepted {
    pub fn quality_cap(&self) -> u64 { if self.exact_short_edge.is_some() { u64::MAX } else { self.intent.quality.cap() } }
    pub fn check_quality(&self, width: Option<u64>, height: Option<u64>) -> Result<(), String> {
        match (self.exact_short_edge, short_edge(width,height)) {
            (Some(_), None) => Err("E_QUALITY_UNVERIFIED".into()),
            (Some(exact), Some(actual)) if exact != actual => Err("E_QUALITY_MISMATCH".into()),
            (None, Some(actual)) if actual > self.quality_cap() => Err("E_QUALITY_MISMATCH".into()),
            _ => Ok(()),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QualityLevel {
    pub short_edge: u64,
    pub width: u64,
    pub height: u64,
    pub audio: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub size_estimated: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MediaSize { pub bytes: u64, pub estimated: bool }
impl MediaSize {
    pub(crate) fn add(self, other: Self) -> Option<Self> {
        Some(Self { bytes: self.bytes.checked_add(other.bytes)?, estimated: self.estimated || other.estimated })
    }
}
pub(crate) fn media_size(row: &Value, duration: Option<f64>, total_bitrate: Option<f64>) -> Option<MediaSize> {
    for (key, estimated) in [("filesize", false), ("data_size", false), ("dataSize", false), ("size_bytes", false), ("filesize_approx", true)] {
        if let Some(bytes) = row[key].as_u64().filter(|n| *n > 0) { return Some(MediaSize { bytes, estimated }); }
    }
    let duration=duration.filter(|n|n.is_finite() && *n>0.)?;
    let bitrate=total_bitrate.filter(|n|n.is_finite() && *n>0.)?;
    let bytes = duration * bitrate / 8.;
    (bytes.is_finite() && bytes >= 1. && bytes < u64::MAX as f64).then_some(MediaSize { bytes: bytes as u64, estimated: true })
}
impl QualityLevel {
    pub(crate) fn new(width: Option<u64>, height: Option<u64>, codec: &Value, size: Option<MediaSize>) -> Option<Self> {
        Some(Self { short_edge: short_edge(width, height)?, width: width?, height: height?, audio: audio(codec).into(),
            size_bytes: size.map(|size| size.bytes), size_estimated: size.is_some_and(|size| size.estimated) })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QualityOptions {
    pub default_quality: Option<Quality>,
    pub levels: Vec<QualityLevel>,
    pub reason: Option<String>,
}
pub fn audio(value: &Value) -> &'static str {
    match value.as_str().map(str::trim) {
        Some("none") => "absent",
        Some("aac" | "mp4a.40.2" | "mp4a.40.5") => "aac",
        Some("opus") => "opus",
        Some("mp3") => "mp3",
        Some("vorbis") => "vorbis",
        Some("flac") => "flac",
        Some("ac3") => "ac3",
        Some("eac3") => "eac3",
        _ => "unknown",
    }
}
impl QualityOptions {
    pub(crate) fn from_levels(default: Quality, rows: impl IntoIterator<Item=QualityLevel>) -> Self {
        let mut levels=Vec::<QualityLevel>::new();
        // Callers supply actual candidate order; the first usable representative wins.
        for level in rows { if !levels.iter().any(|old| old.short_edge==level.short_edge) { levels.push(level); } }
        levels.sort_by_key(|level| std::cmp::Reverse(level.short_edge));
        Self { default_quality: Some(default), reason: levels.is_empty().then(|| "unknown".into()), levels }
    }
    pub fn empty(default: Quality, reason: &str) -> Self { Self {default_quality:Some(default), levels:vec![], reason:Some(reason.into())} }
    pub fn from_rows(default: Quality, rows: impl IntoIterator<Item=(Option<u64>,Option<u64>,Value)>) -> Self {
        let mut levels: Vec<QualityLevel> = vec![];
        for (width,height,codec) in rows {
            let Some(edge) = short_edge(width,height) else { continue };
            let level=QualityLevel {short_edge:edge,width:width.unwrap(),height:height.unwrap(),audio:audio(&codec).into(),size_bytes:None,size_estimated:false};
            if let Some(old) = levels.iter_mut().find(|old| old.short_edge == edge) {
                if old.audio == "absent" && level.audio != "absent" || old.audio == "unknown" && !matches!(level.audio.as_str(), "absent" | "unknown") { *old=level; }
            } else { levels.push(level); }
        }
        levels.sort_by_key(|level| std::cmp::Reverse(level.short_edge));
        Self {default_quality:Some(default), reason:levels.is_empty().then(|| "unknown".into()),levels}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn phase5_size_reports_estimates_and_never_partial_audio_totals() {
        let exact=media_size(&serde_json::json!({"filesize":1234,"filesize_approx":9999}),Some(10.),Some(8000.)).unwrap();
        assert_eq!(exact,MediaSize{bytes:1234,estimated:false});
        assert_eq!(media_size(&Value::Null,Some(10.),Some(8000.)),Some(MediaSize{bytes:10000,estimated:true}));
        assert!(media_size(&Value::Null,Some(f64::NAN),Some(8000.)).is_none());
        assert!(media_size(&serde_json::json!({"filesize":0}),None,None).is_none());
        assert!(MediaSize{bytes:u64::MAX,estimated:false}.add(exact).is_none());
        let options=QualityOptions::from_levels(Quality::Highest,[QualityLevel::new(Some(1920),Some(1080),&serde_json::json!("aac"),Some(exact)).unwrap()]);
        let json=serde_json::to_value(options).unwrap();assert_eq!(json["levels"][0]["size_bytes"],1234);assert!(json["levels"][0].get("size_estimated").is_none());
        let legacy:QualityLevel=serde_json::from_value(serde_json::json!({"short_edge":720,"width":1280,"height":720,"audio":"unknown"})).unwrap();
        assert_eq!(legacy.size_bytes,None);assert!(!legacy.size_estimated);
    }
    #[test] fn quality_short_edge_and_safe_levels() {
        assert_eq!(short_edge(Some(1080),Some(1920)),Some(1080));
        let options=QualityOptions::from_rows(Quality::Balanced,[(Some(1080),Some(1920),Value::Null),(Some(1920),Some(1080),Value::String("aac".into())),(None,Some(2160),Value::Null),(Some(2880),Some(2160),Value::Null)]);
        assert_eq!(options.levels.len(),2);assert_eq!(options.levels[0].short_edge,2160);assert_eq!(options.levels[1].audio,"aac");
        assert!(validate(Some(Quality::Saver),Some(2160),false).is_err());assert!(validate(None,Some(0),false).is_err());assert!(validate(None,Some(1080),true).is_err());
    }
    #[test]fn quality_exact_overrides_default_and_requires_verified_dimensions(){
        let root=tempfile::tempdir().unwrap();
        let mut accepted=Accepted::new(super::super::request::DownloadIntent{url:"https://youtu.be/jNQXAC9IVRw".into(),output_dir:root.path().into(),quality:Quality::Saver,encoding:Default::default(),clip:None}).unwrap();
        assert!(accepted.check_quality(Some(480),Some(854)).is_ok());
        assert_eq!(accepted.check_quality(Some(1080),Some(1920)).unwrap_err(),"E_QUALITY_MISMATCH");
        accepted.exact_short_edge=Some(2160);
        assert!(accepted.check_quality(Some(3840),Some(2160)).is_ok());
        assert_eq!(accepted.check_quality(Some(1920),Some(1080)).unwrap_err(),"E_QUALITY_MISMATCH");
        assert_eq!(accepted.check_quality(None,Some(2160)).unwrap_err(),"E_QUALITY_UNVERIFIED");
        assert_eq!(accepted.quality_cap(),u64::MAX);
        let mut legacy=serde_json::to_value(&accepted).unwrap();
        legacy.as_object_mut().unwrap().remove("quality_source");
        legacy.as_object_mut().unwrap().remove("exact_short_edge");
        let restored:Accepted=serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.quality_source,None);
        assert_eq!(restored.exact_short_edge,None);
    }
}
