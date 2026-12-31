//! One-shot browser input. Only the IPC DTO is serializable, never the queue context.
pub use super::work_identity::WorkSite;
mod audio;
use super::{request::Quality, sensitive::SensitiveBytes, work_identity::WorkKey};
pub(crate) use audio::{AudioContract, SourceAudio};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
pub const MAX_WIRE: usize = 384 * 1024;
pub const MAX_BODY: usize = 256 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureWire {
    pub site: WorkSite,
    pub work_id: String,
    pub tab_id: i64,
    pub document_id: String,
    pub page_epoch: u64,
    pub url: String,
    pub document_url: String,
    pub body: String,
}
impl std::fmt::Debug for CaptureWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CaptureWire(<sensitive>)")
    }
}
impl Drop for CaptureWire {
    fn drop(&mut self) {
        self.url.clear();
        self.document_url.clear();
        self.body.clear();
    }
}
#[derive(Clone, Debug, Default)]
pub(crate) enum AttemptInput {
    #[default]
    Url,
    CurrentPage(Arc<CurrentPageContext>),
}
impl AttemptInput {
    pub fn page(&self) -> Option<&CurrentPageContext> {
        match self {
            Self::CurrentPage(page) => Some(page),
            Self::Url => None,
        }
    }
    pub fn clear(&self) {
        if let Some(page) = self.page() {
            page.clear();
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageSource { Document, Permalink, Snapshot }

// A canonical identity or projected /detail URL is not a network input.
impl CaptureWire {
    fn source(&self, work: &WorkKey, document: &url::Url) -> PageSource {
        if work.supports_document(document) { return PageSource::Document; }
        if work.site == WorkSite::Weibo && url::Url::parse(&self.url).is_ok_and(|link|
            link.origin() == document.origin() && work.supports_document(&link)) {
            return PageSource::Permalink;
        }
        PageSource::Snapshot
    }
}

pub(crate) struct CurrentPageContext {
    source: PageSource,
    fingerprint: [u8;32],
    sizes: std::collections::HashMap<[u8;32], Option<super::quality::MediaSize>>,
    prepared: Mutex<Option<super::adapters::current_page::PreparedDiscovery>>,
    split_streams: std::collections::HashSet<[u8;32]>,
    pub work: WorkKey,
    pub source_audio: SourceAudio,
    received: Instant,
    capture: Mutex<Option<CaptureWire>>,
    component: Mutex<Option<Arc<super::runtime::OptionalToolLease>>>,
}
impl std::fmt::Debug for CurrentPageContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CurrentPageContext(<sensitive>)")
    }
}
fn invalid() -> String {
    "E_PAGE_TARGET".into()
}
fn bounded_json(value: &serde_json::Value, depth: usize, nodes: &mut usize) -> bool {
    *nodes += 1;
    if depth > 32 || *nodes > 32768 {
        return false;
    }
    match value {
        serde_json::Value::Object(map) => map.iter().all(|(key, value)| {
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "cookie"
                    | "cookies"
                    | "authorization"
                    | "headers"
                    | "http_headers"
                    | "access_token"
                    | "refresh_token"
            ) && bounded_json(value, depth + 1, nodes)
        }),
        serde_json::Value::Array(values) => {
            values.len() <= 1024
                && values
                    .iter()
                    .all(|value| bounded_json(value, depth + 1, nodes))
        }
        serde_json::Value::String(value) => value.len() <= 16384,
        _ => true,
    }
}
impl CurrentPageContext {
    pub fn validate(wire: CaptureWire) -> Result<(String, Arc<Self>), String> {
        Self::validate_with_runtime(wire, None)
    }
    pub(crate) fn validate_with_runtime(
        wire: CaptureWire,
        runtime: Option<&super::runtime::RuntimeManager>,
    ) -> Result<(String, Arc<Self>), String> {
        if wire.body.len() > MAX_BODY
            || wire.url.len() > 16384
            || wire.document_url.len() > 16384
            || wire.tab_id < 0
            || wire.document_id.is_empty()
            || wire.document_id.len() > 128
            || !wire
                .document_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid());
        }
        let work = WorkKey::parse(&wire.url).ok_or_else(invalid)?;
        if work.site != wire.site || !work.matches_id(&wire.work_id) {
            return Err(invalid());
        }
        let value: serde_json::Value = serde_json::from_str(&wire.body).map_err(|_| invalid())?;
        if !value.is_object() || !bounded_json(&value, 0, &mut 0) {
            return Err(invalid());
        }
        let document = url::Url::parse(&wire.document_url).map_err(|_| invalid())?;
        let explore = work.site == WorkSite::Xiaohongshu
            && document.origin().ascii_serialization() == "https://www.xiaohongshu.com"
            && document.username().is_empty() && document.password().is_none()
            && document.fragment().is_none() && matches!(document.path(), "/explore" | "/explore/");
        // A feed is a document, never a work URL. Only the extension's single-post
        // projection may associate it with the captured article.
        let weibo_home = work.site == WorkSite::Weibo && document.path() == "/";
        if weibo_home {
            let target = url::Url::parse(&wire.url).map_err(|_| invalid())?;
            let mut layers = document.query_pairs().filter(|(key, _)| key == "layerid");
            if !matches!(document.origin().ascii_serialization().as_str(), "https://weibo.com" | "https://www.weibo.com")
                || !document.username().is_empty() || document.password().is_some()
                || document.fragment().is_some() || layers.next().is_some_and(|(_, id)| id != work.id)
                || layers.next().is_some()
                || target.origin() != document.origin()
                || (!work.supports_document(&target) && (target.path() != format!("/detail/{}", work.id) || target.query().is_some()))
                || work.id.len() != 16 || wire.work_id != work.id
                || !value["page_info"]["media_info"].is_object()
                || !value["retweeted_status"].is_null() || !value["mix_media_info"].is_null()
                || !value["mixed_media_info"].is_null()
            { return Err(invalid()); }
        } else if work.site == WorkSite::Xiaohongshu {
            let notes = value["note"]["noteDetailMap"].as_object().ok_or_else(invalid)?;
            let note = &notes.get(&work.id).ok_or_else(invalid)?["note"];
            if notes.len() != 1 || note["noteId"] != work.id || note["type"] != "video"
                || !note["video"].is_object() { return Err(invalid()); }
            if !explore && (WorkKey::parse(&wire.document_url).as_ref() != Some(&work)
                || wire.url != wire.document_url) { return Err(invalid()); }
        } else if WorkKey::from_url(&document).as_ref() != Some(&work) {
            if !work.matches_douyin_channel(&document) || wire.url != work.canonical(&wire.url) {
                return Err(invalid());
            }
            let video = &value["aweme_detail"]["video"];
            if !document.query_pairs().any(|(key, _)| key == "modal_id")
                && !video["duration"].as_f64().is_some_and(|d| d > 0.) { return Err(invalid()); }
        }
        if work.site == WorkSite::Douyin {
            let detail = &value["aweme_detail"];
            if !detail["video"].is_object() || detail["aweme_id"] != work.id { return Err(invalid()); }
            for field in ["awemeId", "itemId", "item_id", "id"] {
                if let Some(id) = detail.get(field) && id != &work.id { return Err(invalid()); }
            }
        }
        if work.site == WorkSite::Weibo {
            if value["page_info"]["media_info"]["video_download_strategy"]["abandon_download"] == 1
                || !value["retweeted_status"].is_null() || !value["mix_media_info"].is_null()
                || !value["mixed_media_info"].is_null() { return Err(invalid()); }
            if value["idstr"].is_null() && value["id"].is_null() { return Err(invalid()); }
            for key in ["idstr", "id", "mid", "mblogid", "bid"] {
                if let Some(raw) = value.get(key) {
                    let id = raw.as_str().map(str::to_owned).or_else(|| raw.as_u64().map(|v| v.to_string()));
                    if !id.is_some_and(|id| if weibo_home && matches!(key, "idstr" | "id" | "mid") {
                        id == work.id
                    } else { work.matches_id(&id) }) { return Err(invalid()); }
                }
            }
        }
        // Reopening Douyin's detail API loses the verified player context. Choose
        // the feed's snapshot path before any network attempt if the parser is ready.
        let mut source = wire.source(&work, &document);
        let mut component = None;
        if source == PageSource::Document && work.site == WorkSite::Douyin
            && let Some(parser) = runtime.and_then(|manager| manager.extractor().ok())
        {
            source = PageSource::Snapshot;
            component = Some(parser);
        }
        let canonical = if source == PageSource::Snapshot { work.canonical(&wire.url) } else {
            let mut public = if source == PageSource::Permalink { url::Url::parse(&wire.url).map_err(|_| invalid())? } else { document };
            public.set_query(None);
            public.to_string()
        };
        let split_streams=split_streams(&value);
        use sha2::Digest;
        let fingerprint=sha2::Sha256::digest(serde_json::to_vec(&wire).map_err(|_|invalid())?).into();
        let mut sizes=std::collections::HashMap::new();collect_sizes(&value,&mut sizes);
        Ok((
            canonical,
            Arc::new(Self {
                source, fingerprint, sizes, prepared:Mutex::new(None),
                work,
                split_streams,
                source_audio: SourceAudio::from_capture(&value),
                received: Instant::now(),
                capture: Mutex::new(Some(wire)),
                component: Mutex::new(component),
            }),
        ))
    }
    #[cfg(test)]
    pub(crate) fn expire_for_test(&mut self) {
        self.received = Instant::now() - Duration::from_secs(121);
    }
    pub(crate) fn uses_official(&self) -> bool {
        self.source != PageSource::Snapshot
    }
    pub(crate) fn official_input(&self) -> Result<SensitiveBytes, String> {
        let capture = super::lock(&self.capture);
        let wire = capture.as_ref().ok_or("E_PAGE_CONTEXT_REQUIRED")?;
        if !self.uses_official() || self.expired() { return Err("E_PAGE_CONTEXT_EXPIRED".into()); }
        let url = if self.source == PageSource::Permalink { &wire.url } else { &wire.document_url };
        Ok(SensitiveBytes(url.as_bytes().to_vec()))
    }
    pub fn expired(&self) -> bool {
        self.received.elapsed() >= Duration::from_secs(120)
    }
    pub(crate) fn fingerprint(&self)->&[u8;32]{&self.fingerprint}
    pub(crate) fn size_hint(&self,url:&str)->Option<super::quality::MediaSize>{use sha2::Digest;self.sizes.get(&<[u8;32]>::from(sha2::Sha256::digest(url.as_bytes()))).copied().flatten()}
    pub(crate) fn attach_prepared(&self, value:super::adapters::current_page::PreparedDiscovery){*super::lock(&self.prepared)=Some(value);}
    pub(crate) fn take_prepared(&self)->Option<super::adapters::current_page::Discovery>{super::lock(&self.prepared).take().filter(|value|value.until>Instant::now()).map(|value|value.discovery)}
    pub fn permits_stream(&self,url:&str)->bool {use sha2::Digest;!self.split_streams.contains(&<[u8;32]>::from(sha2::Sha256::digest(url.as_bytes())))}
    pub fn attach_component(&self, component: Arc<super::runtime::OptionalToolLease>) {
        *super::lock(&self.component) = Some(component);
    }
    pub fn component(&self) -> Result<Arc<super::runtime::OptionalToolLease>, String> {
        super::lock(&self.component)
            .clone()
            .ok_or_else(|| "E_EXTRACTOR_UNCONFIGURED".into())
    }
    pub fn clear(&self) {
        super::lock(&self.prepared).take();
        super::lock(&self.capture).take();
        super::lock(&self.component).take();
    }
    pub fn request(&self) -> Result<SensitiveBytes, String> {
        let wire = super::lock(&self.capture)
            .take()
            .ok_or("E_PAGE_CONTEXT_REQUIRED")?;
        if self.expired() {
            return Err("E_PAGE_CONTEXT_EXPIRED".into());
        }
        // v1 parses the projected single-work JSON by its work URL. The browser
        // document was verified separately and remains part of the cache fingerprint.
        let document = url::Url::parse(&wire.document_url).map_err(|_| invalid())?;
        let projected = matches!(document.path().trim_end_matches('/'), "/newlogin" | "/explore")
            || (self.work.site == WorkSite::Weibo && document.path() == "/")
            || (self.work.site == WorkSite::Douyin && !self.work.supports_document(&document));
        let snapshot = self.work.canonical(&wire.url);
        let (input, document_url) = if projected { (&snapshot, &snapshot) } else { (&wire.url, &wire.document_url) };
        let value = serde_json::json!({"version":1,"input":input,"current_page":{"document_url":document_url,"content_type":"application/json","body":wire.body},"select_item":null});
        let bytes = serde_json::to_vec(&value).map_err(|_| invalid())?;
        if bytes.len() > MAX_WIRE {
            return Err("E_PAGE_TOO_LARGE".into());
        }
        Ok(SensitiveBytes(bytes))
    }
}
fn collect_sizes(value:&serde_json::Value,out:&mut std::collections::HashMap<[u8;32],Option<super::quality::MediaSize>>){
    use serde_json::Value;use sha2::Digest;
    fn addresses(value:&Value,out:&mut Vec<[u8;32]>){
        match value {
            Value::String(url) if url::Url::parse(url).is_ok_and(|url|matches!(url.scheme(),"http"|"https"))=>out.push(sha2::Sha256::digest(url.as_bytes()).into()),
            Value::Array(rows)=>for row in rows{addresses(row,out)},
            Value::Object(map)=>for key in ["url","url_list","urlList","src"]{addresses(&map.get(key).unwrap_or(&Value::Null),out)},
            _=>{}
        }
    }
    match value {
        Value::Object(map)=>{
            let size=super::quality::media_size(value,None,None).or_else(||{
                (map.contains_key("masterUrl") || map.contains_key("backupUrls")).then(||value["size"].as_u64().filter(|n|*n>0)).flatten().map(|bytes|super::quality::MediaSize{bytes,estimated:false})
            });
            if let Some(size)=size{
                let mut urls=Vec::new();
                for key in ["url","url_list","urlList","play_addr","playAddr","masterUrl","backupUrls"]{addresses(&map.get(key).unwrap_or(&Value::Null),&mut urls);}
                for url in urls {out.entry(url).and_modify(|old|{if let Some(previous)=old {if previous.bytes!=size.bytes{*old=None;}else{previous.estimated &= size.estimated;}}}).or_insert(Some(size));}
            }
            for value in map.values(){collect_sizes(value,out);}
        },
        Value::Array(rows)=>for row in rows{collect_sizes(row,out)},
        _=>{}
    }
}
pub(crate) fn split_streams(value:&serde_json::Value)->std::collections::HashSet<[u8;32]>{
    use sha2::Digest;use serde_json::Value;
    fn urls(value:&Value,out:&mut std::collections::HashSet<[u8;32]>){
        match value{Value::String(url) if url::Url::parse(url).is_ok_and(|url|matches!(url.scheme(),"http"|"https"))=>{out.insert(sha2::Sha256::digest(url.as_bytes()).into());},Value::Array(rows)=>for row in rows{urls(row,out)},Value::Object(fields)=>for value in fields.values(){urls(value,out)},_=>{}}
    }
    let video=&value["aweme_detail"]["video"];let mut out=std::collections::HashSet::new();
    let rows=std::iter::once(video).chain(["bit_rate","bitRate","bitrateInfo","bitRateList"].into_iter().flat_map(|key|video[key].as_array().into_iter().flatten()));
    for row in rows {
        if row["format"].as_str().is_some_and(|format|format.eq_ignore_ascii_case("dash")) {
            for key in ["play_addr","playAddr","play_addr_h264","playAddrH264","play_addr_bytevc1","playAddrBytevc1","download_addr","downloadAddr"]{urls(&row[key],&mut out);}
        }
    }
    out
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageSubmission {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_short_edge: Option<u64>,
    pub capture: CaptureWire,
    pub quality: Option<Quality>,
}
#[cfg(test)]
mod tests {
    use super::*;
    fn wire() -> CaptureWire {
        CaptureWire {
            site: WorkSite::Douyin,
            work_id: "7000000000000000001".into(),
            tab_id: 1,
            document_id: "document-1".into(),
            page_epoch: 1,
            url: "https://www.douyin.com/video/7000000000000000001?secret=synthetic".into(),
            document_url: "https://www.douyin.com/video/7000000000000000001".into(),
            body: r#"{"aweme_detail":{"aweme_id":"7000000000000000001","video":{}}}"#.into(),
        }
    }
    #[test]
    fn context_is_one_shot_and_public_url_is_clean() {
        let (url, page) = CurrentPageContext::validate(wire()).unwrap();
        assert!(page.uses_official());
        assert_eq!(page.official_input().unwrap().0,wire().document_url.as_bytes());
        assert!(!url.contains('?'));
        assert!(!format!("{page:?}").contains("synthetic"));
        assert!(page.request().is_ok());
        assert!(page.request().is_err());
    }
    #[test]
    fn official_route_never_substitutes_a_projected_or_conflicting_document() {
        let mut w = wire();
        w.document_url=format!("https://www.douyin.com/jingxuan?modal_id={}",w.work_id);
        let (_,page)=CurrentPageContext::validate(w.clone()).unwrap();
        assert!(!page.uses_official());
        assert!(page.official_input().is_err());
        w.body=w.body.replace(&w.work_id,"7000000000000000002");
        assert!(CurrentPageContext::validate(w).is_err());
    }
    #[test]
    fn douyin_channel_uses_only_the_bound_work_not_the_pasted_document() {
        let mut w = wire();
        w.url = format!("https://www.douyin.com/video/{}", w.work_id);
        w.body = serde_json::json!({"aweme_detail":{"aweme_id":w.work_id,"video":{"duration":12000,
            "playAddr":[{"src":"https://example.com/owned.mp4"}]}}}).to_string();
        for path in ["/follow", "/", "/jingxuan", "/channel-name?tab=1"] {
            w.document_url = format!("https://www.douyin.com{path}");
            assert!(WorkKey::parse(&w.document_url).is_none());
            let (url,page) = CurrentPageContext::validate(w.clone()).unwrap();
            assert_eq!(url,w.url);
            assert!(!page.uses_official());
            let data:serde_json::Value=serde_json::from_slice(&page.request().unwrap().0).unwrap();
            assert_eq!(data["current_page"]["document_url"],url);
        }
        w.document_url = format!("https://www.douyin.com/follow?modal_id={}",w.work_id);
        assert!(CurrentPageContext::validate(w.clone()).is_ok());
        for doc in ["http://www.douyin.com/follow", "https://www.douyin.com.evil/follow", "https://user@www.douyin.com/follow",
            "https://www.douyin.com:444/follow", "https://www.douyin.com/follow#x", "https://www.douyin.com/live",
            "https://www.douyin.com/video/0", "https://www.douyin.com/follow?modal_id=1", "https://www.douyin.com/follow?modal_id=",
            "https://www.douyin.com/follow?modal_id=7000000000000000001&modal_id=7000000000000000001"] {
            w.document_url=doc.into();
            assert!(CurrentPageContext::validate(w.clone()).is_err(),"{doc}");
        }
        w.document_url="https://www.douyin.com/follow".into();
        w.body=w.body.replace(&w.work_id,"7000000000000000002");
        assert!(CurrentPageContext::validate(w).is_err());
    }
    #[test]
    fn douyin_rejects_rounded_and_conflicting_player_ids() {
        for alias in [serde_json::json!(7000000000000000000_u64), serde_json::json!("7000000000000000002")] {
            let mut w = wire();
            w.body = serde_json::json!({"aweme_detail": {
                "aweme_id": w.work_id, "awemeId": alias, "video": {}
            }}).to_string();
            assert!(CurrentPageContext::validate(w).is_err());
        }
    }
    #[test]
    fn layer_binding_requires_one_matching_body_and_actual_document() {
        let mut w = wire();
        w.site = WorkSite::Xiaohongshu;
        let note = "68614ad6000000000b01f1a4";
        w.work_id = note.into();
        w.url = format!("https://www.xiaohongshu.com/explore/{note}");
        w.document_url = "https://www.xiaohongshu.com/explore?synthetic=private".into();
        w.body = serde_json::json!({"note":{"noteDetailMap":{(note):{"note":{"noteId":note,"type":"video","video":{"media":{"stream":{}}}}}}}}).to_string();
        let (_, page) = CurrentPageContext::validate(w.clone()).unwrap();
        let request = String::from_utf8(page.request().unwrap().0.clone()).unwrap();
        assert!(request.contains(note) && !request.contains("private"));
        for document in ["https://example.com/explore", "https://www.xiaohongshu.com/", "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a5"] {
            let mut bad = w.clone(); bad.document_url = document.into();
            assert!(CurrentPageContext::validate(bad).is_err());
        }
        w.body = w.body.replace(note, "68614ad6000000000b01f1a5");
        assert!(CurrentPageContext::validate(w.clone()).is_err());
        w.site = WorkSite::Weibo;
        w.work_id = "5381083499861662".into();
        w.url = format!("https://weibo.com/detail/{}", w.work_id);
        w.document_url = format!("https://weibo.com/newlogin?layerid={}&url=private", w.work_id);
        w.body = serde_json::json!({"idstr":w.work_id}).to_string();
        let (canonical, page) = CurrentPageContext::validate(w.clone()).unwrap();
        assert_eq!(canonical, "https://m.weibo.cn/status/5381083499861662");
        assert!(!page.uses_official());
        assert!(!String::from_utf8(page.request().unwrap().0.clone()).unwrap().contains("private"));
        w.body = serde_json::json!({"idstr":w.work_id,"mid":"5381083499861663"}).to_string();
        assert!(CurrentPageContext::validate(w).is_err());
    }
    #[test]
    fn weibo_feed_keeps_document_identity_and_projects_only_the_matching_post() {
        let mut w = wire();
        w.site = WorkSite::Weibo;
        w.work_id = "5320626952996110".into();
        w.url = format!("https://weibo.com/detail/{}", w.work_id);
        w.document_url = "https://weibo.com/?feed=one".into();
        let body = serde_json::json!({"idstr":w.work_id,"mid":w.work_id,"bid":"R8EBhczqm","page_info":{"media_info":{}}});
        w.body = body.to_string();
        let (url, page) = CurrentPageContext::validate(w.clone()).unwrap();
        assert!(!page.uses_official());
        let mut post=w.clone();
        post.url="https://weibo.com/123456/R8EBhczqm?source=PRIVATE_FIXTURE".into();
        let (public,bound)=CurrentPageContext::validate(post.clone()).unwrap();
        assert!(!public.contains('?'));
        assert_eq!(bound.official_input().unwrap().0,post.url.as_bytes());
        post.url=post.url.replace("weibo.com", "www.weibo.com");
        assert!(CurrentPageContext::validate(post).is_err());
        let data: serde_json::Value = serde_json::from_slice(&page.request().unwrap().0).unwrap();
        assert_eq!(data["input"], url);
        assert_eq!(data["current_page"]["document_url"], url);
        w.document_url = "https://weibo.com/".into();
        let (_, other) = CurrentPageContext::validate(w.clone()).unwrap();
        assert_ne!(page.fingerprint(), other.fingerprint());
        let mut viewer = w.clone();
        viewer.document_url = format!("https://weibo.com/?layerid={}", w.work_id);
        assert!(CurrentPageContext::validate(viewer.clone()).is_ok());
        viewer.document_url.push_str(&format!("&layerid={}", w.work_id));
        assert!(CurrentPageContext::validate(viewer).is_err());
        for doc in ["http://weibo.com/", "https://user@weibo.com/", "https://weibo.com:444/", "https://weibo.com.evil/", "https://weibo.com/u/1", "https://weibo.com/#a", "https://weibo.com/?layerid=5320626952996111"] {
            let mut bad = w.clone(); bad.document_url = doc.into();
            assert!(CurrentPageContext::validate(bad).is_err());
        }
        for key in ["idstr", "id", "mid", "mblogid", "bid"] {
            let mut bad = w.clone(); let mut fields = body.clone();
            fields[key] = "5320626952996111".into(); bad.body = fields.to_string();
            assert!(CurrentPageContext::validate(bad).is_err());
        }
        for target in ["https://weibo.com/", "https://weibo.com/detail/5320626952996111"] {
            let mut bad = w.clone(); bad.url = target.into();
            assert!(CurrentPageContext::validate(bad).is_err());
        }
    }
    #[test]
    fn mismatch_and_credentials_are_rejected() {
        let mut w = wire();
        w.work_id = "7000000000000000002".into();
        assert!(CurrentPageContext::validate(w).is_err());
        let mut w = wire();
        w.body = r#"{"headers":{"Authorization":"synthetic"}}"#.into();
        assert!(CurrentPageContext::validate(w).is_err());
    }
    #[test]
    fn expiry_and_cancellation_discard_input() {
        let (_, mut page) = CurrentPageContext::validate(wire()).unwrap();
        Arc::get_mut(&mut page).unwrap().received = Instant::now() - Duration::from_secs(121);
        assert!(page.request().unwrap_err().contains("EXPIRED"));
        let (_, page) = CurrentPageContext::validate(wire()).unwrap();
        page.clear();
        assert!(page.request().is_err());
    }
}
