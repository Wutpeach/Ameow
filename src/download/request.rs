use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::net::IpAddr;
use sha2::{Digest, Sha256};
use url::Url;
use super::work_identity::WorkKey;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Quality {
    Highest,
    Balanced,
    Saver,
}
impl Quality {
    pub fn cap(self) -> u64 {
        match self {
            Self::Highest => u64::MAX,
            Self::Balanced => 1080,
            Self::Saver => 480,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DownloadIntent {
    #[serde(default)]
    pub encoding: super::encoding::EncodingPreference,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<ClipRange>,
    pub url: String,
    pub quality: Quality,
    pub output_dir: PathBuf,
}
/// A frozen source-time interval; fast stream copy unless precision is explicitly selected.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClipRange {
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub precise: bool,
}
impl ClipRange {
    pub fn validate(self) -> Result<Self, String> {
        // Millisecond integers also remain exact in browser JSON.
        if self.end_ms <= self.start_ms || self.end_ms > 9_007_199_254_740_991 {
            return Err("E_CLIP_RANGE: expected 0 <= I < O in source milliseconds".into());
        }
        Ok(self)
    }
    pub fn duration_seconds(self) -> f64 { (self.end_ms - self.start_ms) as f64 / 1000. }
    pub fn section(self) -> String {
        format!("*{}.{:03}-{}.{:03}", self.start_ms / 1000, self.start_ms % 1000, self.end_ms / 1000, self.end_ms % 1000)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Object {
    Youtube(String),
    Bilibili { id: String, part: Option<u64> },
    BilibiliShort { code: String, part: Option<u64> },
    Gallery { site: Site, id: String },
    Generic { url: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Accepted {
    /// Only a dedicated, negotiated carousel command may bind this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinterest_item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_source: Option<super::quality::QualitySource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_short_edge: Option<u64>,
    #[serde(default, skip_serializing_if = "RequestedArtifact::is_media")]
    pub artifact: RequestedArtifact,
    #[serde(default)]
    pub preferred_engine: super::contract::Downloader,
    pub intent: DownloadIntent,
    pub object: Object,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RequestedArtifact {
    #[default]
    Media,
    Cover,
    Audio,
}
impl RequestedArtifact {
    pub fn is_media(&self) -> bool { *self == Self::Media }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Site {
    Youtube,
    Bilibili,
    Imgur,
    Bluesky,
    Generic,
}

pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0 || a == 10 || a == 127 || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254) || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && (b == 168 || b == 0 || (b == 88 && c == 99)))
                || (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100)))
                || (a == 203 && b == 0 && c == 113))
        }
        IpAddr::V6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() { return is_public_ip(v4.into()); }
            let s = ip.segments();
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && (s[1] < 0x0200 || s[1] == 0x0db8))
                && !(s[0] == 0x2002)
                && !(s[0] == 0x3fff && (s[1] & 0xf000) == 0)
        }
    }
}

pub(crate) fn validate_public_url(input: &str) -> Result<Url, String> {
    if input.len() > 8192 { return Err("URL is too long".into()); }
    let mut url = Url::parse(input).map_err(|e| format!("Request URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return Err("Only public HTTP(S) media URLs without credentials are supported".into());
    }
    match url.host().ok_or("Missing site host")? {
        url::Host::Ipv4(ip) if !is_public_ip(ip.into()) => return Err("Non-public host".into()),
        url::Host::Ipv6(ip) if !is_public_ip(ip.into()) => return Err("Non-public host".into()),
        url::Host::Domain(host) => {
            let host = host.trim_end_matches('.');
            if !host.contains('.') || ["localhost", "local", "internal", "lan", "home"].iter().any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}"))) {
                return Err("Non-public host".into());
            }
        }
        _ => {}
    }
    url.set_fragment(None);
    if url.as_str().len() > 8192 { return Err("URL is too long".into()); }
    Ok(url)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub id: String,
    pub title: String,
    pub site: Site,
    pub part: Option<u64>,
}

fn short_host(host: &str) -> bool {
    matches!(host, "v.douyin.com" | "t.cn" | "xhslink.com" | "www.xhslink.com")
}

fn normalize_work_url(url: &Url) -> Result<Option<Url>, String> {
    let host = url.host_str().ok_or("Missing site host")?;
    let path = url.path().trim_end_matches('/');
    let route = path.trim_start_matches('/').split('/').next().unwrap_or_default();
    let has = |name: &str| url.query_pairs().any(|(key, _)| key == name);
    let invalid = "E_PAGE_TARGET: expected one work";
    match host {
        "douyin.com" | "www.douyin.com"
            if matches!(
                route,
                "" | "jingxuan" | "follow" | "video" | "user" | "search" | "collection"
            ) || has("modal_id") =>
        {
            let work = WorkKey::link_identity(url).ok_or(invalid)?;
            let mut canonical = Url::parse(&work.canonical(url.as_str())).map_err(|_| invalid)?;
            // Search and profile parameters belong to the page, not to its selected video.
            if matches!(route, "video" | "jingxuan") && let Some(query) = url.query() {
                let kept = query
                    .split('&')
                    .filter(|pair| !matches!(pair.split('=').next(), Some("modal_id" | "from")))
                    .collect::<Vec<_>>()
                    .join("&");
                if !kept.is_empty() {
                    canonical.set_query(Some(&kept));
                }
            }
            return Ok(Some(canonical));
        }
        "weibo.com" | "www.weibo.com" if matches!(route, "newlogin" | "detail") => {
            // A login return URL must never be forwarded to the status host.
            let work = WorkKey::link_identity(url).ok_or(invalid)?;
            return Url::parse(&work.canonical(url.as_str()))
                .map(Some)
                .map_err(|_| invalid.into());
        }
        "weibo.com" | "www.weibo.com"
            if matches!(route, "" | "u" | "home")
                || has("layerid")
                || route.bytes().all(|b| b.is_ascii_digit()) => {}
        "m.weibo.cn" | "weibo.cn" | "www.weibo.cn"
            if matches!(route, "" | "status" | "detail" | "profile" | "u") || has("layerid") => {}
        "www.xiaohongshu.com"
            if matches!(route, "" | "explore" | "search_result" | "user")
                || path.starts_with("/discovery/item/") => {}
        "www.iesdouyin.com" | "iesdouyin.com"
            if path.starts_with("/share/video/") || path.starts_with("/video/") || has("modal_id") => {}
        host if short_host(host) => {
            // A short code cannot attest a second ID supplied by the caller.
            let code = path.strip_prefix('/').ok_or(invalid)?;
            let max_segments = if matches!(host, "xhslink.com" | "www.xhslink.com") {
                2
            } else {
                1
            };
            if url.port().is_some()
                || has("modal_id")
                || has("layerid")
                || code.len() > 128
                || code.split('/').count() > max_segments
                || !code.split('/').all(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                })
            {
                return Err(invalid.into());
            }
            return Ok(Some(url.clone()));
        }
        _ => return Ok(None),
    }
    WorkKey::link_identity(url).ok_or(invalid)?;
    Ok(Some(url.clone()))
}

// Bind known identities only. Other public paths go to the native extractor.
pub(super) fn recognize(url: &Url) -> Result<Object, String> {
    let host = url.host_str().ok_or("Missing site host")?.trim_end_matches('.');
    let generic = || Object::Generic { url: url.to_string() };
    let youtube = |id: &str| {
        if id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            Ok(Object::Youtube(id.to_owned()))
        } else {
            Err("Invalid YouTube object")
        }
    };
    let mut segments = url
        .path()
        .trim_end_matches('/')
        .strip_prefix('/')
        .unwrap_or("")
        .split('/');
    let path = (segments.next(), segments.next(), segments.next());
    Ok(match host {
        "youtu.be" | "www.youtu.be" | "www.youtube.com" | "youtube.com" | "m.youtube.com"
        | "music.youtube.com" => {
            let mut ids = url.query_pairs().filter(|(key, _)| key == "v");
            let id = ids.next();
            if ids.next().is_some() {
                return Err("Ambiguous YouTube object".into());
            }
            match (matches!(host, "youtu.be" | "www.youtu.be"), path, id) {
                (true, (Some(id), None, _), None) => youtube(id)?,
                (false, (Some("watch"), None, _), Some((_, id))) => youtube(&id)?,
                (false, (Some("shorts" | "embed" | "live"), Some(id), None), None) => youtube(id)?,
                (false, (Some(route), _, _), None)
                    if !matches!(
                        route,
                        "" | "watch"
                            | "shorts"
                            | "embed"
                            | "live"
                            | "playlist"
                            | "channel"
                            | "feed"
                            | "results"
                            | "user"
                            | "c"
                    ) && !route.starts_with('@') && !url.query_pairs().any(|(key, _)| key == "list") =>
                {
                    generic()
                }
                _ => return Err("Expected one YouTube video".into()),
            }
        }
        "space.bilibili.com" | "search.bilibili.com" => return Err("Expected one Bilibili video".into()),
        "b23.tv" | "www.b23.tv" | "www.bilibili.com" | "bilibili.com" | "m.bilibili.com" => {
            let mut parts = url.query_pairs().filter(|(key, _)| key == "p");
            let part = parts.next();
            if parts.next().is_some() {
                return Err("Ambiguous Bilibili part".into());
            }
            let part = part
                .map(|(_, value)| {
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|_| value.bytes().all(|b| b.is_ascii_digit()))
                        .ok_or("Invalid Bilibili part")
                })
                .transpose()?;
            if part == Some(0) {
                return Err("Bilibili part starts at 1".into());
            }
            match (matches!(host, "b23.tv" | "www.b23.tv"), path) {
                (true, (Some(code), None, _))
                    if !code.is_empty()
                        && code.len() <= 64
                        && code.bytes().all(|b| b.is_ascii_alphanumeric()) =>
                {
                    Object::BilibiliShort {
                        code: code.into(),
                        part,
                    }
                }
                (false, (Some("video"), Some(id), None))
                    if valid_bv(id)
                        || id.strip_prefix("av").is_some_and(|n| {
                            !n.starts_with('0')
                                && n.bytes().all(|b| b.is_ascii_digit())
                                && n.parse::<u64>().is_ok()
                        }) =>
                {
                    Object::Bilibili { id: id.into(), part }
                }
                (true, _) | (false, (Some("" | "video" | "list" | "medialist" | "v"), _, _)) => {
                    return Err("Expected one Bilibili video".into());
                }
                _ => generic(),
            }
        }
        _ => generic(),
    })
}

pub(crate) const VIDEO_TOOLS:&[&str]=&["yt-dlp.exe","ffmpeg.exe","ffprobe.exe"];
pub(crate) fn pinterest_pin(url: &str) -> Option<&str> {
    url.strip_prefix("https://www.pinterest.com/pin/")?.strip_suffix('/').filter(|id| pinterest_id(id))
}
fn pinterest_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit())
}
pub(crate) fn validate_pinterest(url: &str, item: &str) -> Result<(), String> {
    if pinterest_pin(url).is_some() && item.split_once(':').is_some_and(|(a,b)| pinterest_id(a) && pinterest_id(b)) {
        Ok(())
    } else { Err("E_INVALID_REQUEST".into()) }
}
impl Accepted {
    pub(crate) fn provisional_key(&self) -> String {
        match &self.pinterest_item {
            Some(item) => format!("pinterest:{:x}", Sha256::digest(format!("{}:{item}", self.intent.url))),
            None => self.object.provisional_key(),
        }
    }
    pub(crate) fn session_url(&self) -> &str {
        // youtu.be redirects to the same YouTube work; only the destination's jar applies.
        if matches!(self.object, Object::Youtube(_)) { "https://www.youtube.com/" } else { &self.intent.url }
    }
    pub fn diagnostic_site(&self)->&'static str {
        match super::adapters::anonymous::Target::parse(&self.intent.url).map(|target|target.site){
            Some(super::work_identity::WorkSite::Douyin)=>"douyin",
            Some(super::work_identity::WorkSite::Xiaohongshu)=>"xiaohongshu",
            Some(super::work_identity::WorkSite::Weibo)=>"weibo",
            None=>self.object.site(),
        }
    }
    pub(crate) fn required_tools(&self, inspect_only:bool)->&'static [&'static str] {
        if inspect_only {&["yt-dlp.exe"]}else{VIDEO_TOOLS}
    }

    pub fn new(mut intent: DownloadIntent) -> Result<Self, String> {
        if let Some(clip) = intent.clip { clip.validate()?; }
        let mut u = validate_public_url(&intent.url)?;
        if let Some(canonical) = normalize_work_url(&u)? {
            intent.url = canonical.to_string();
            u = canonical;
        }
        let object = recognize(&u)?;
        intent.output_dir = intent
            .output_dir
            .canonicalize()
            .map_err(|e| format!("Accepted destination: {e}"))?;
        super::runtime::check_data_location(&intent.output_dir)?;
        if !intent.output_dir.is_dir() {
            return Err("Output destination must be an existing directory".into());
        }
        Ok(Self { pinterest_item: None, quality_source: None, exact_short_edge: None, intent, object, preferred_engine: Default::default(), artifact: RequestedArtifact::Media })
    }
}

#[cfg(test)]
mod retired_gallery_tests {
    use super::*;
    #[test]
    fn former_gallery_urls_use_the_single_native_video_route() {
        let output=tempfile::tempdir().unwrap();
        for url in ["https://imgur.com/a/abcde","https://imgur.com/search","https://bsky.app/profile/owned.test/post/12345","https://weibo.com/1234567890/AbCdEf"] {
            let accepted=Accepted::new(DownloadIntent{url:url.into(),quality:Quality::Balanced,output_dir:output.path().into(),encoding:Default::default(),clip:None}).unwrap();
            assert!(matches!(accepted.object,Object::Generic{..}));
            assert_eq!(accepted.preferred_engine,crate::download::contract::Downloader::YtDlp);
            assert_eq!(accepted.required_tools(false),["yt-dlp.exe","ffmpeg.exe","ffprobe.exe"]);
            assert_eq!(accepted.required_tools(true),["yt-dlp.exe"]);
        }
        let legacy:crate::download::contract::Downloader=serde_json::from_str("\"gallery_dl\"").unwrap();
        assert_eq!(legacy.label(),"gallery-dl");
    }
}

pub fn valid_bv(id: &str) -> bool {
    id.starts_with("BV") && id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
impl Object {
    pub fn provisional_key(&self) -> String {
        match self {
            Self::Youtube(id) => format!("youtube:{id}"),
            Self::Bilibili { id, part } => format!(
                "bilibili:{id}:{}",
                part.map_or_else(|| "single".into(), |p| p.to_string())
            ),
            Self::BilibiliShort { code, part } => format!(
                "b23:{code}:{}",
                part.map_or_else(|| "single".into(), |p| p.to_string())
            ),
            Self::Gallery { site, id } => format!("gallery:{}:{id}", match site { Site::Imgur => "imgur", Site::Bluesky => "bluesky", _ => "invalid" }),
            Self::Generic { url } => {
                if let Ok(link) = Url::parse(url) {
                    if let Some(work) = WorkKey::link_identity(&link) { return work.alias(); }
                    let host = link.host_str().unwrap_or_default();
                    if short_host(host) {
                        let host = host.trim_start_matches("www.");
                        let code = link.path().trim_end_matches('/');
                        return format!("share:{host}:{:x}", Sha256::digest(code.as_bytes()));
                    }
                }
                format!("generic-url:{:x}", Sha256::digest(url.as_bytes()))
            }
        }
    }
    pub fn site(&self) -> &'static str {
        match self {
            Self::Youtube(_) => "youtube",
            Self::Bilibili { .. } | Self::BilibiliShort { .. } => "bilibili",
            Self::Gallery { site: Site::Imgur, .. } => "imgur",
            Self::Gallery { site: Site::Bluesky, .. } => "bluesky",
            Self::Gallery { .. } => "invalid",
            Self::Generic { .. } => "generic",
        }
    }
}
impl Identity {
    pub fn canonical_key(&self) -> String {
        match self.site {
            Site::Youtube => format!("youtube:{}", self.id),
            Site::Bilibili => format!("bilibili:{}:{}", self.id, self.part.unwrap_or(1)),
            Site::Imgur => format!("gallery:imgur:{}", self.id),
            Site::Bluesky => format!("gallery:bluesky:{}", self.id),
            // The public URL and both resolvers use this same site-scoped alias.
            Site::Generic if self.id.starts_with("current-work:") => self.id.clone(),
            Site::Generic => format!("generic:{}", self.id),
        }
    }
}

#[cfg(test)]
mod generic_tests {
    use super::*;
    #[test]
    fn clip_milliseconds_are_validated_without_changing_source_identity() {
        for (start_ms, end_ms) in [(0, 0), (5, 4), (0, u64::MAX)] { assert!(ClipRange { start_ms, end_ms, precise: false }.validate().is_err()); }
        let clip = ClipRange { start_ms: 1250, end_ms: 4750, precise: false }.validate().unwrap();
        assert_eq!(clip.section(), "*1.250-4.750");
        let original = accept("https://youtu.be/jNQXAC9IVRw").unwrap();
        let mut intent = original.intent.clone(); intent.clip = Some(clip);
        let selected = Accepted::new(intent).unwrap();
        assert_eq!(selected.object, original.object);
        assert!(serde_json::from_value::<ClipRange>(serde_json::json!({"start_ms":0,"end_ms":1,"mode":"copy"})).is_err());
    }
    #[test]
    fn precise_clip_is_explicit_and_legacy_intervals_keep_fast_semantics() {
        let legacy = serde_json::json!({"start_ms":1250,"end_ms":4750});
        let range: ClipRange = serde_json::from_value(legacy.clone()).unwrap();
        assert!(!range.precise);
        assert_eq!(serde_json::to_value(range).unwrap(), legacy);
        let exact: ClipRange = serde_json::from_value(serde_json::json!({"start_ms":1250,"end_ms":4750,"precise":true})).unwrap();
        assert!(exact.precise);
        assert_ne!(exact, range);
        for invalid in [serde_json::json!(null), serde_json::json!("true"), serde_json::json!(1)] {
            assert!(serde_json::from_value::<ClipRange>(serde_json::json!({"start_ms":0,"end_ms":1,"precise":invalid})).is_err());
        }
    }
    fn accept(url: &str) -> Result<Accepted, String> {
        Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: url.into(), quality: Quality::Balanced, output_dir: std::env::temp_dir() })
    }
    #[test]
    fn public_url_boundary_and_normalization() {
        for url in ["http://localhost/a", "http://x.local/a", "http://x.internal/a", "http://x.lan/a", "http://x.home/a", "http://intranet/a", "http://127.0.0.1/a", "http://10.1.2.3/a", "http://169.254.1.1/a", "http://[::1]/a", "http://[::ffff:192.168.1.1]/a", "https://user@example.com/a", "file://example.com/a"] {
            assert!(validate_public_url(url).is_err(), "{url}");
        }
        assert!(validate_public_url(&format!("https://example.com/{}", "x".repeat(8192))).is_err());
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(!is_public_ip("2001:db8::1".parse().unwrap()));
        let accepted = accept("HTTPS://Example.COM:443/a?p=bad&list=x#secret").unwrap();
        assert_eq!(accepted.object, Object::Generic { url: "https://example.com/a?p=bad&list=x".into() });
        assert!(accepted.object.provisional_key().starts_with("generic-url:"));
        assert!(!accepted.object.provisional_key().contains("example"));
    }
    #[test]
    fn douyin_single_work_urls_share_transport_and_object_without_guessing() {
        let canonical = "https://www.douyin.com/video/7702352846469090602";
        let expected = accept(canonical).unwrap();
        for url in [
            "https://www.douyin.com/?feed=private&modal_id=7702352846469090602",
            "https://www.douyin.com/user/example?modal_id=7702352846469090602&tab=private",
            "https://www.douyin.com/search/example?keyword=private&modal_id=7702352846469090602",
            "https://www.douyin.com/jingxuan?modal_id=7702352846469090602",
            "https://www.douyin.com/follow?modal_id=7702352846469090602",
            "https://douyin.com/jingxuan/?from=feed&modal_id=7702352846469090602#player",
            "http://douyin.com/video/7702352846469090602/?modal_id=7702352846469090602",
            "https://www.douyin.com/video/7702352846469090602#player",
        ] {
            let accepted = accept(url).unwrap();
            assert_eq!(accepted.intent.url, canonical, "{url}");
            assert_eq!(accepted.object, expected.object, "{url}");
            assert_eq!(crate::download::work_identity::WorkKey::parse(&accepted.intent.url).map(|w| w.id).as_deref(), Some("7702352846469090602"));
        }
        for url in [
            "https://www.douyin.com/jingxuan?modal_id=7702352846469090602&modal_id=7702352846469090602",
            "https://www.douyin.com/jingxuan?modal_id=abc",
            "https://www.douyin.com/jingxuan?modal_id=0",
            "https://www.douyin.com/jingxuan?modal_id=07702352846469090602",
            "https://www.douyin.com/video/7702352846469090602?modal_id=7702352846469090603",
            "https://www.douyin.com/video/not-an-id",
            "https://www.douyin.com/jingxuan",
            "https://www.douyin.com/follow",
            "https://www.douyin.com/follow/?tab=1",
            "https://www.douyin.com/",
            "https://www.douyin.com/user/example",
            "https://www.douyin.com/search/example?keyword=private",
            "https://www.douyin.com/user/?modal_id=7702352846469090602",
            "https://www.douyin.com/search/?modal_id=7702352846469090602",
            "https://www.douyin.com/search/example?modal_id=1&modal_id=2",
            "https://www.douyin.com/user/example?modal_id=01",
            "https://www.douyin.com/?modal_id=18446744073709551616",
            "https://www.douyin.com:8443/jingxuan?modal_id=7702352846469090602",
            "https://www.douyin.com/jingxuan?modal_id=18446744073709551616",
        ] { assert!(accept(url).is_err(), "{url}"); }
        let other = "https://www.douyin.com.evil.example/jingxuan?modal_id=7702352846469090602";
        assert_eq!(accept(other).unwrap().intent.url, other);
        assert_eq!(WorkKey::parse(other), None);
    }
    #[test]
    fn weibo_entry_keeps_one_status_and_discards_login_parameters() {
        let status = "https://m.weibo.cn/status/5381083499861662";
        for path in ["newlogin?layerid=5381083499861662&url=synthetic", "detail/5381083499861662?layerid=5381083499861662"] {
            let accepted = accept(&format!("https://weibo.com/{path}")).unwrap();
            assert_eq!(accepted.intent.url, status);
            assert_eq!(accepted.object, Object::Generic { url: status.into() });
        }
        for path in ["detail/5381083499861662?layerid=5381083499861663", "newlogin?layerid=0381083499861662", "newlogin?layerid=5381083499861662&layerid=5381083499861662"] {
            assert!(accept(&format!("https://weibo.com/{path}")).is_err());
        }
    }
    #[test]
    fn unrecognized_site_syntax_reaches_native_resolution() {
        for url in ["https://youtube.com/new-path/abc", "https://bilibili.com/invalid", "https://bsky.app/?x=1"] { assert!(matches!(accept(url).unwrap().object, Object::Generic { .. }), "{url}"); }
        assert!(matches!(accept("https://imgur.com/a/abcde?x=1").unwrap().object, Object::Generic { .. }));
        assert!(accept("https://youtube.com/watch?v=jNQXAC9IVRw&v=dQw4w9WgXcQ").is_err());
        assert!(accept("https://youtu.be/abcdefghijk?p=not-a-number").is_ok());
        assert!(accept("https://b23.tv/abc?p=not-a-number").is_err());
    }

    #[test]
    fn lists_and_ambiguous_works_do_not_fall_through_to_generic() {
        for url in [
            "https://youtu.be/",
            "https://youtu.be/jNQXAC9IVRw?v=dQw4w9WgXcQ",
            "https://youtube.com/playlist?list=abc",
            "https://youtube.com/watch?list=abc",
            "https://youtube.com/watch/other?v=jNQXAC9IVRw",
            "https://youtube.com/shorts/jNQXAC9IVRw?v=dQw4w9WgXcQ",
            "https://youtube.com/@channel/videos",
            "https://b23.tv/invalid/path",
            "https://bilibili.com/list/ml123",
            "https://space.bilibili.com/123456/video",
            "https://bilibili.com/video/BV1vL411G7N7?p=%2B2",
            "https://www.iesdouyin.com/share/video/7000000000000000001?modal_id=7000000000000000002",
            "https://v.douyin.com/abc/?modal_id=7000000000000000002",
            "https://www.xiaohongshu.com/explore",
            "https://www.xiaohongshu.com/user/profile/68614ad6000000000b01f1a4",
            "https://xhslink.com/",
            "https://weibo.com/",
            "https://weibo.com/5543176559/R8EBhczqm?layerid=5320626952996111",
            "https://m.weibo.cn/detail/5320626952996110?layerid=5320626952996111",
            "https://t.cn/abc?layerid=5320626952996111",
        ] { assert!(accept(url).is_err(), "{url}"); }
    }

    #[test]
    fn share_keys_bind_one_work_without_rewriting_access_parameters() {
        for (input, equivalent) in [
            ("https://youtube.com/watch?v=jNQXAC9IVRw&list=abc", "https://www.youtube.com/watch?v=jNQXAC9IVRw"),
            ("https://youtu.be/jNQXAC9IVRw?si=secret", "https://www.youtube.com/watch?v=jNQXAC9IVRw"),
            ("https://b23.tv/AbCd12?p=2&share=secret", "https://www.b23.tv/AbCd12/?p=2"),
            ("https://www.iesdouyin.com/share/video/7000000000000000001?verify=secret", "https://www.douyin.com/jingxuan?modal_id=7000000000000000001"),
            ("https://v.douyin.com/AbC/?share=secret", "https://v.douyin.com/AbC"),
            ("https://www.xiaohongshu.com/discovery/item/68614ad6000000000b01f1a4?xsec_token=secret%2Bx&xsec_source=pc_feed", "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4"),
            ("http://xhslink.com/a/AbC?share=secret", "https://www.xhslink.com/a/AbC/"),
            ("https://weibo.com/5543176559/R8EBhczqm?share=secret", "http://weibo.cn/detail/5320626952996110"),
            ("https://t.cn/AbC?share=secret", "https://t.cn/AbC/"),
        ] {
            let accepted = accept(input).unwrap();
            assert_eq!(accepted.intent.url, input);
            let key = accepted.object.provisional_key();
            assert_eq!(key, accept(equivalent).unwrap().object.provisional_key());
            assert!(!key.contains("secret"));
        }
        let projection = accept("https://www.douyin.com/jingxuan?verify=secret%2Bvalue&modal_id=7000000000000000001").unwrap();
        assert_eq!(projection.intent.url, "https://www.douyin.com/video/7000000000000000001?verify=secret%2Bvalue");
    }

    #[test]
    fn bilibili_parts_stay_host_scoped_and_reach_canonical_and_short_identities() {
        for host in ["www.bilibili.com", "bilibili.com", "m.bilibili.com"] {
            for (suffix, part) in [("", None), ("?p=2", Some(2))] {
                for id in ["BV1vL411G7N7", "av42"] {
                    let accepted = accept(&format!("https://{host}/video/{id}{suffix}")).unwrap();
                    assert_eq!(accepted.object, Object::Bilibili { id: id.into(), part });
                }
            }
        }
        for host in ["b23.tv", "www.b23.tv"] {
            let accepted = accept(&format!("https://{host}/Abc123?p=2")).unwrap();
            assert_eq!(accepted.object, Object::BilibiliShort { code: "Abc123".into(), part: Some(2) });
        }
        for host in ["www.bilibili.com", "bilibili.com", "m.bilibili.com", "b23.tv", "www.b23.tv"] {
            for query in ["p=0", "p=bad", "p=1&p=2"] {
                assert!(accept(&format!("https://{host}/video/BV1vL411G7N7?{query}")).is_err());
            }
        }
        for url in [
            "https://youtube.com/watch?v=jNQXAC9IVRw&p=bad&p=2",
            "https://example.com/video/BV1vL411G7N7?p=bad&p=2",
        ] {
            assert!(accept(url).is_ok(), "{url}");
        }
    }
}
