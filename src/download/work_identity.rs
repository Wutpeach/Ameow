//! Stable, host-owned work identities shared by current-page and upstream proofs.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkSite {
    Douyin,
    Xiaohongshu,
    Weibo,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkKey {
    pub site: WorkSite,
    pub id: String,
}
fn decimal(value: &str) -> Option<String> {
    (!value.is_empty()
        && value.len() <= 24
        && value.bytes().all(|b| b.is_ascii_digit())
        && !value.starts_with('0'))
    .then(|| value.to_owned())
}
pub(crate) fn weibo_id(value: &str) -> Option<String> {
    if value.bytes().all(|b| b.is_ascii_digit()) {
        return decimal(value);
    }
    if value.is_empty() || value.len() > 16 {
        return None;
    }
    let alphabet = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut groups = Vec::new();
    let mut end = value.len();
    while end > 0 {
        let start = end.saturating_sub(4);
        let mut n = 0_u64;
        for byte in &value.as_bytes()[start..end] {
            n = n
                .checked_mul(62)?
                .checked_add(alphabet.iter().position(|b| b == byte)? as u64)?;
        }
        if n >= 10_000_000 {
            return None;
        }
        groups.push(n);
        end = start;
    }
    let mut id = groups.pop()?.to_string();
    while let Some(group) = groups.pop() {
        id.push_str(&format!("{group:07}"));
    }
    decimal(&id)
}
pub(crate) fn douyin_id(url: &Url, video: Option<&str>) -> Result<Option<String>, &'static str> {
    let mut ids = url.query_pairs().filter(|(key, _)| key == "modal_id");
    let modal = ids.next().map(|(_, id)| id);
    if ids.next().is_some() { return Err("E_PAGE_TARGET: ambiguous Douyin work ID"); }
    if let (Some(path), Some(query)) = (video, modal.as_deref()) && path != query {
        return Err("E_PAGE_TARGET: conflicting Douyin work IDs");
    }
    video.or(modal.as_deref()).map(|id| {
        decimal(id).filter(|id| id.parse::<u64>().is_ok()).ok_or("E_PAGE_TARGET: invalid Douyin work ID")
    }).transpose()
}
pub(crate) fn note_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/explore/").or_else(|| path.strip_prefix("/discovery/item/"))?;
    (id.len() == 24 && id.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))).then_some(id)
}
impl WorkSite {
    pub(crate) fn extractor(self) -> &'static str {
        match self {
            Self::Douyin => "Douyin",
            Self::Xiaohongshu => "XiaoHongShu",
            Self::Weibo => "Weibo",
        }
    }
}
impl WorkKey {
    // Only a validated single-work capture may associate a channel with a work.
    // Bare channel URLs remain unidentified in parse(), paste and retry.
    pub(crate) fn matches_douyin_channel(&self, document: &Url) -> bool {
        if self.site != WorkSite::Douyin || document.origin().ascii_serialization() != "https://www.douyin.com"
            || !document.username().is_empty() || document.password().is_some() || document.fragment().is_some()
        { return false; }
        let path = document.path();
        let name = path[1..].strip_suffix('/').unwrap_or(&path[1..]);
        let channel = path == "/" || (name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
            && !matches!(name, "video" | "note" | "live" | "login" | "search" | "user"));
        channel && douyin_id(document, None).is_ok_and(|id| id.is_none_or(|id| id == self.id))
    }
    // Only known projections opt out. Ordinary URLs, including new upstream
    // sites, do not need to be registered with the page adapter.
    pub(crate) fn supports_document(&self, url: &Url) -> bool {
        if Self::from_url(url).as_ref() != Some(self) { return false; }
        let path = url.path().trim_end_matches('/');
        match self.site {
            WorkSite::Douyin => path.starts_with("/video/"),
            WorkSite::Weibo if url.host_str() != Some("m.weibo.cn")
                && (path == "/newlogin" || path.starts_with("/detail/")) => false,
            _ => true,
        }
    }
    pub fn parse(input: &str) -> Option<Self> {
        let u = Url::parse(input).ok()?;
        Self::from_url(&u)
    }
    // Public links may use HTTP. Only normalize for identity comparison, never
    // for session grants, capture validation or choosing a network route.
    pub(crate) fn link_identity(url: &Url) -> Option<Self> {
        Self::identify(url, true)
    }
    pub(crate) fn from_url(u: &Url) -> Option<Self> {
        Self::identify(u, false)
    }
    fn identify(u: &Url, public_link: bool) -> Option<Self> {
        if !(u.scheme() == "https" || public_link && u.scheme() == "http")
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return None;
        }
        if u.fragment().is_some() { return None; }
        let path = u.path().trim_end_matches('/');
        let host = match u.host_str()? {
            "weibo.cn" | "www.weibo.cn" if public_link => "m.weibo.cn",
            host => host,
        };
        let (site, id) = match host {
            "www.iesdouyin.com" | "iesdouyin.com" if public_link => {
                let id = path.strip_prefix("/share/video/").or_else(|| path.strip_prefix("/video/"))?;
                (WorkSite::Douyin, douyin_id(u, Some(id)).ok()??)
            }
            "www.douyin.com" | "douyin.com" => {
                let video = path.strip_prefix("/video/");
                if video.is_none() {
                    let featured = path == "/jingxuan" && (public_link || host == "www.douyin.com");
                    let modal_page = host == "www.douyin.com" && u.scheme() == "https"
                          && (u.path() == "/" || path == "/follow" || path.starts_with("/user/") || path.starts_with("/search/"));
                    if !featured && !modal_page { return None; }
                }
                (WorkSite::Douyin, douyin_id(u, video).ok()??)
            }
            "www.xiaohongshu.com" => {
                (WorkSite::Xiaohongshu, note_id(path)?.into())
            }
            "weibo.com" | "www.weibo.com" | "m.weibo.cn" => {
                let mut layers = u.query_pairs().filter(|(k, _)| k == "layerid");
                let layer = layers.next().map(|(_, v)| v);
                if layers.next().is_some() { return None; }
                let id = if host == "m.weibo.cn" {
                    weibo_id(path.strip_prefix("/status/").or_else(|| path.strip_prefix("/detail/"))?)?
                } else if path == "/newlogin" {
                    decimal(layer.as_deref().filter(|v| v.len() == 16)?)?
                } else {
                    let (user, id) = path.strip_prefix('/')?.split_once('/')?;
                    if user == "detail" { decimal(id)? } else { decimal(user)?; weibo_id(id)? }
                };
                if layer.is_some_and(|v| v != id) { return None; }
                (WorkSite::Weibo, id)
            }
            _ => return None,
        };
        Some(Self { site, id })
    }
    pub fn matches_id(&self, id: &str) -> bool {
        if self.site == WorkSite::Weibo {
            weibo_id(id).as_deref() == Some(self.id.as_str())
        } else {
            self.id == id
        }
    }
    pub fn alias(&self) -> String {
        let site = match self.site {
            WorkSite::Douyin => "douyin",
            WorkSite::Xiaohongshu => "xiaohongshu",
            WorkSite::Weibo => "weibo",
        };
        format!(
            "current-work:{site}:{:x}",
            Sha256::digest(self.id.as_bytes())
        )
    }
    pub fn canonical(&self, original: &str) -> String {
        match self.site {
            WorkSite::Douyin => format!("https://www.douyin.com/video/{}", self.id),
            WorkSite::Xiaohongshu => format!("https://www.xiaohongshu.com/explore/{}", self.id),
            WorkSite::Weibo => {
                let u = Url::parse(original).expect("validated work URL");
                let user = u.path().trim_start_matches('/').split('/').next().unwrap();
                if decimal(user).is_some() {
                    format!("https://weibo.com/{user}/{}", self.id)
                } else {
                    format!("https://m.weibo.cn/status/{}", self.id)
                }
            }
        }
    }
}
pub(crate) fn alias(input: &str) -> Option<String> {
    WorkKey::link_identity(&Url::parse(input).ok()?).map(|key| key.alias())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_jingxuan_identity_is_shared_and_conflicts_reject() {
        let id = "7723916434111253770";
        let detail = Url::parse(&format!("https://www.douyin.com/video/{id}")).unwrap();
        let work = WorkKey::from_url(&detail).unwrap();
        assert!(work.supports_document(&detail));
        for path in ["/", "/jingxuan", "/user/example", "/search/%E7%8C%AB"] {
            let page = format!("https://www.douyin.com{path}");
            let document = Url::parse(&format!("{page}?modal_id={id}")).unwrap();
            assert_eq!(WorkKey::from_url(&document).as_ref(), Some(&work));
            assert!(!work.supports_document(&document));
            assert!(WorkKey::parse(&page).is_none());
            for invalid in ["", "0", "01", "abc", "18446744073709551616", "42&modal_id=42"] {
                assert!(WorkKey::parse(&format!("{page}?modal_id={invalid}")).is_none());
            }
        }
        for url in [
            "https://www.douyin.com/user/?modal_id=42",
            "https://www.douyin.com/search/?modal_id=42",
            "https://www.douyin.com/other?modal_id=42",
            "https://www.douyin.com/video/42?modal_id=43",
            "https://www.douyin.com/video/42?modal_id=42&modal_id=42",
            "https://douyin.com/user/example?modal_id=42",
            "http://www.douyin.com/search/example?modal_id=42",
        ] {
            assert!(WorkKey::parse(url).is_none(), "{url}");
        }
    }
    #[test]
    fn aliases_ignore_share_secrets_and_weibo_spelling() {
        assert_eq!(weibo_id("R8EBhczqm").as_deref(), Some("5320626952996110"));
        assert_eq!(
            alias("https://weibo.com/5543176559/R8EBhczqm"),
            alias("https://weibo.com/5543176559/5320626952996110?source=anything")
        );
        assert_eq!(
            alias(
                "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4?xsec_token=synthetic"
            ),
            alias("https://www.xiaohongshu.com/discovery/item/68614ad6000000000b01f1a4")
        );
        assert!(alias("https://weibo.com/5543176559/R8EBhczqm/other").is_none());
    }
}
