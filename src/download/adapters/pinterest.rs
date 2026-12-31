//! PinResource is fetched by the host. The browser gets digests, never transport URLs.
use super::{
    anonymous,
    current_page::{self, Binding, Discovery},
};
use crate::download::{
    adapter::ExecutionContext,
    contract::{AdapterEvent, AdapterResult, Downloader, ExecutionRequest},
    diagnostics,
    network::{self, Route},
    process_supervisor,
    public_transfer::{self as http, MediaSite},
    request::{Quality, RequestedArtifact, pinterest_pin, validate_pinterest},
    runtime::OptionalToolLease,
    sensitive::SensitiveBytes,
};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc, time::Instant};
use url::Url;

fn endpoint(pin: &str) -> Result<(Url, Route), String> {
    #[cfg(all(feature = "dev-tools", debug_assertions))]
    if let Some(route) =
        network::current_page_fixture_route("http://example.com/ameow-quality-1.mp4")
    {
        let url = http::public_url(&format!("http://example.com/ameow-pinterest-{pin}.json"))?;
        return Ok((url, route?));
    }
    let mut url = http::public_url("https://www.pinterest.com/resource/PinResource/get/")?;
    let data = json!({"options":{"field_set_key":"unauth_react_main_pin","id":pin}});
    url.query_pairs_mut().append_pair("data", &data.to_string());
    let route = network::resolve(url.as_str()).map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED")?;
    Ok((url, route))
}

async fn fetch(pin: &str, context: &ExecutionContext<'_>) -> Result<String, String> {
    let deadline = Instant::now() + anonymous::DOCUMENT_BUDGET;
    let (url, route) = endpoint(pin)?;
    let addresses = if route == Route::Direct {
        let addresses = http::resolve(&url, context)?;
        http::validate_addresses(&addresses.iter().map(|a| a.ip()).collect::<Vec<_>>())?;
        addresses
    } else {
        Vec::new()
    };
    let request = http::client_builder(&url, &route, &addresses)?
        .build()
        .map_err(|_| "E_DOCUMENT_NETWORK")?
        .get(url)
        .header("X-Pinterest-PWS-Handler", "www/[username].js")
        .header("Accept", "application/json")
        .header("Accept-Encoding", "identity")
        .header("User-Agent", "Ameow/0.6 work-document");
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let response = http::waiting(
        request.send(),
        context.control,
        anonymous::remaining(deadline)?,
    )
    .await
    .map_err(|code| {
        if code == "E_CANCELLED" {
            code
        } else {
            "E_DOCUMENT_NETWORK".into()
        }
    })?;
    let (kind, body) = anonymous::read_document(response, context, deadline, true).await?;
    if kind != "application/json" {
        return Err("E_DOCUMENT_INVALID".into());
    }
    Ok(body)
}

fn payload(url: &str, selected: Option<&str>, body: &str) -> Result<SensitiveBytes, String> {
    // Derived fields reject repeated envelope keys. Preserve the inner bytes for
    // the component's duplicate-key checks, including escaped JSON field names.
    #[derive(Deserialize)]
    struct Envelope<'a> {
        #[serde(borrow)]
        resource_response: Resource<'a>,
    }
    #[derive(Deserialize)]
    struct Resource<'a> {
        status: String,
        #[serde(borrow)]
        data: &'a RawValue,
    }
    let response = serde_json::from_str::<Envelope>(body)
        .map_err(|_| "E_DOCUMENT_INVALID")?
        .resource_response;
    if response.status != "success" || !response.data.get().starts_with('{') {
        return Err("E_DOCUMENT_INVALID".into());
    }
    #[derive(Deserialize)]
    struct Parent {
        id: String,
    }
    let parent: Parent =
        serde_json::from_str(response.data.get()).map_err(|_| "E_DOCUMENT_INVALID")?;
    if Some(parent.id.as_str()) != pinterest_pin(url) {
        return Err("E_IDENTITY".into());
    }
    let request = json!({"version":1,"input":url,"select_item":selected,
        "current_page":{"document_url":url,"content_type":"application/json","body":response.data.get()}});
    Ok(SensitiveBytes(
        serde_json::to_vec(&request).map_err(|_| "E_DOCUMENT_INVALID")?,
    ))
}

fn discover(
    url: &str,
    selected: Option<&str>,
    context: &ExecutionContext<'_>,
) -> Result<(Arc<OptionalToolLease>, Vec<Discovery>), String> {
    let pin = pinterest_pin(url).ok_or("E_INVALID_REQUEST")?;
    if let Some(item) = selected {
        validate_pinterest(url, item)?;
    }
    if context.authentication.is_some() || context.current_page.is_some() {
        return Err("E_IDENTITY".into());
    }
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let manager = context.extractor.ok_or("E_CURRENT_PAGE_UNAVAILABLE")?;
    let component = manager.pinterest_extractor()?;
    component.verify_bundle_version(context.control)?;
    let (exe, _guard) = component.file()?;
    let body = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "E_DOCUMENT_NETWORK")?
        .block_on(fetch(pin, context))?;
    let input = payload(url, selected, &body)?;
    let (_offline, spec) = anonymous::offline_spec(context, exe)?;
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let outcome =
        process_supervisor::run_sensitive(spec, input, context.control, context.observer.clone());
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let outcome = outcome.map_err(|_| "E_PAGE_DISCOVERY")?;
    if !outcome.facts.resources_releasable()
        || outcome.facts.stdout_truncated
        || outcome.facts.stderr_truncated
        || !outcome.stderr.is_empty()
    {
        return Err("E_PAGE_RESPONSE".into());
    }
    if outcome.exit_code != 0 {
        return Err("E_PAGE_SELECTION".into());
    }
    let value = serde_json::from_slice(&outcome.stdout).map_err(|_| "E_PAGE_RESPONSE")?;
    let items = parse(url, selected, value)?;
    if manager.pinterest_extractor()?.sha256() != component.sha256() {
        return Err("E_CURRENT_PAGE_UNAVAILABLE".into());
    }
    Ok((component, items))
}

// The player requires HTTPS. Only the isolated dev proxy may replay its eight
// fixed example.com files over HTTP. Keep the original URL for the digest.
#[cfg(all(feature = "dev-tools", debug_assertions))]
pub(super) fn fixture_media(raw: &str) -> Option<Result<String, String>> {
    let local = raw.replacen("https://example.com/", "http://example.com/", 1);
    network::current_page_fixture_route(&local).map(|route| route.map(|_| local))
}

fn mp4(stream: &Value) -> Result<bool, String> {
    if !matches!(stream["protocol"].as_str(), Some("http" | "https")) {
        return Ok(false);
    }
    let raw = stream["url"]
        .as_str()
        .filter(|s| s.len() <= 16384)
        .ok_or("E_PAGE_RESPONSE")?;
    let url = http::public_url(raw)?;
    if raw != url.as_str() || stream["protocol"] != url.scheme() {
        return Err("E_URL_UNSAFE".into());
    }
    if !url.path().to_ascii_lowercase().ends_with(".mp4") {
        return Ok(false);
    }
    #[cfg(all(feature = "dev-tools", debug_assertions))]
    if let Some(fixture) = fixture_media(raw) {
        return fixture.map(|_| true);
    }
    if !MediaSite::Pinterest.permits(&url) {
        return Err("E_URL_UNSAFE".into());
    }
    Ok(true)
}

fn parse(url: &str, selected: Option<&str>, mut response: Value) -> Result<Vec<Discovery>, String> {
    let pin = pinterest_pin(url).ok_or("E_INVALID_REQUEST")?;
    if response["version"] != 1 || response["ok"] != true || !response["error"].is_null() {
        return Err("E_PAGE_RESPONSE".into());
    }
    let result = response.get_mut("result").ok_or("E_PAGE_RESPONSE")?;
    let source = &result["source_context"];
    if result["target"]["site"] != "pinterest"
        || result["work"]["site"] != "pinterest"
        || result["target"]["id"] != pin
        || result["work"]["id"] != pin
        || result["target"]["canonical_url"] != url
        || source["document_url"] != url
        || source["request_count"] != 0
        || source["cookie_used"] != false
    {
        return Err("E_IDENTITY".into());
    }
    let selection = &result["selection"];
    if result["status"]
        != (if selected.is_some() {
            "media_found"
        } else {
            "selection_required"
        })
        || selection["required"] != selected.is_none()
        || selection.get("selected_item_id") != Some(&json!(selected))
    {
        return Err("E_PAGE_SELECTION".into());
    }
    let items = result
        .pointer_mut("/work/items")
        .and_then(Value::as_array_mut)
        .filter(|v| v.len() <= 256)
        .ok_or("E_PAGE_RESPONSE")?;
    let mut slots = HashSet::new();
    let mut videos = HashSet::new();
    let mut sources = HashSet::new();
    let mut found = Vec::new();
    for item in items {
        let id = item["id"].as_str().ok_or("E_IDENTITY")?.to_owned();
        validate_pinterest(url, &id).map_err(|_| "E_IDENTITY")?;
        let (slot, video) = id.split_once(':').ok_or("E_IDENTITY")?;
        if item["kind"] != "video"
            || !slots.insert(slot.to_owned())
            || !videos.insert(video.to_owned())
        {
            return Err("E_IDENTITY".into());
        }
        let mut streams = Vec::new();
        for stream in item
            .get_mut("streams")
            .and_then(Value::as_array_mut)
            .ok_or("E_PAGE_RESPONSE")?
        {
            if !mp4(stream)? {
                continue;
            }
            let raw = stream["url"].as_str().ok_or("E_PAGE_RESPONSE")?;
            if !sources.insert(Sha256::digest(raw.as_bytes())) {
                return Err("E_IDENTITY".into());
            }
            if stream["id"].as_str().is_none_or(str::is_empty) {
                return Err("E_PAGE_RESPONSE".into());
            }
            streams.push(stream.take());
        }
        if !streams.is_empty() && selected.is_none_or(|wanted| wanted == id) {
            found.push(Discovery::progressive(
                id,
                streams,
                item["duration_seconds"].as_f64(),
            ));
        }
    }
    if found.is_empty() {
        return Err("E_PAGE_SELECTION".into());
    }
    Ok(found)
}

fn catalogue(pin: &str, default: Quality, items: &[Discovery]) -> Value {
    let items: Vec<_> = items
        .iter()
        .map(|item| {
            let hashes: Vec<_> = item
                .streams()
                .iter()
                .filter_map(|stream| stream["url"].as_str())
                .map(|url| format!("{:x}", Sha256::digest(url.as_bytes())))
                .collect();
            json!({
                "item": item.item_id(),
                "sha256": hashes,
                "quality_options": item.quality_options(default)
            })
        })
        .collect();
    json!({"pin":pin,"items":items})
}

pub(crate) fn candidates(
    url: &str,
    default: Quality,
    context: &ExecutionContext<'_>,
) -> Result<Value, String> {
    let pin = pinterest_pin(url).ok_or("E_INVALID_REQUEST")?;
    let (_, items) = discover(url, None, context)?;
    Ok(catalogue(pin, default, &items))
}

pub(super) fn execute(request: &ExecutionRequest, context: &ExecutionContext<'_>) -> AdapterResult {
    let accepted = &request.accepted;
    let Some(item) = accepted.pinterest_item.as_deref() else {
        return Err(diagnostics::known("E_IDENTITY", "admission"));
    };
    if request.resume.is_some()
        || accepted.intent.clip.is_some()
        || accepted.artifact != RequestedArtifact::Media
    {
        return Err(diagnostics::known("E_PAGE_SELECTION", "admission"));
    }
    context.emit(AdapterEvent::Engine(Downloader::YtDlp));
    context.emit(AdapterEvent::Resolving);
    let (component, items) = discover(&accepted.intent.url, Some(item), context)
        .map_err(|code| diagnostics::known(&code, "resolve"))?;
    let [discovery]: [Discovery; 1] = items
        .try_into()
        .map_err(|_| diagnostics::known("E_IDENTITY", "admission"))?;
    let mut last = None;
    current_page::transfer_discovery(
        request,
        Binding::Pinterest,
        discovery,
        component.sha256(),
        "pinterest_pin_resource",
        context,
        &mut last,
    )
    .map_err(|code| {
        let mut failure = current_page::failure(&code);
        if code == "E_PAGE_CANDIDATES_EXHAUSTED" {
            failure.candidate_failure = last;
        }
        failure
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://www.pinterest.com/pin/123/";
    const RED: &str = "https://v1.pinimg.com/owned.mp4?color=red";
    const BLUE: &str = "https://v1.pinimg.com/owned.mp4?color=blue";
    fn result(selected: Option<&str>) -> Value {
        let item = |id: &str, url: &str, width: u64| {
            json!({"kind":"video","id":id,"duration_seconds":1,
          "streams":[{"id":"s","url":url,"protocol":"https","width":width,"height":120},
                     {"id":"hls","url":"https://v1.pinimg.com/list.m3u8","protocol":"hls"}]})
        };
        json!({"version":1,"ok":true,"error":null,"result":{
          "status":if selected.is_some(){"media_found"}else{"selection_required"},
          "target":{"site":"pinterest","id":"123","canonical_url":URL},
          "work":{"site":"pinterest","id":"123","items":[item("1:11",RED,96),item("2:22",BLUE,108)]},
          "selection":{"required":selected.is_none(),"selected_item_id":selected},
          "source_context":{"document_url":URL,"request_count":0,"cookie_used":false}}})
    }
    #[test]
    fn pinterest_catalogue_exposes_only_full_mp4_digests_and_own_levels() {
        let items = parse(URL, None, result(None)).unwrap();
        let projected = catalogue("123", Quality::Highest, &items);
        assert!(!projected.to_string().contains("pinimg"));
        for (i, (id, url, width)) in [("1:11", RED, 96), ("2:22", BLUE, 108)]
            .into_iter()
            .enumerate()
        {
            let item = &projected["items"][i];
            assert_eq!(item["item"], id);
            assert_eq!(
                item["sha256"],
                json!([format!("{:x}", Sha256::digest(url.as_bytes()))])
            );
            assert_eq!(item["quality_options"]["levels"][0]["short_edge"], width);
        }
    }
    #[test]
    fn pinterest_selection_requires_fresh_exact_pair_and_unique_source() {
        let chosen = Some("2:22");
        let mut fresh = result(chosen);
        let changed = "https://v2.pinimg.com/refreshed.mp4";
        fresh["result"]["work"]["items"][1]["streams"][0]["url"] = json!(changed);
        fresh["result"]["work"]["items"]
            .as_array_mut()
            .unwrap()
            .reverse();
        let items = parse(URL, chosen, fresh.clone()).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item_id(), "2:22");
        assert_eq!(items[0].streams().len(), 1);
        assert_eq!(items[0].streams()[0]["url"], changed);
        assert!(parse(URL, None, fresh.clone()).is_err());
        assert!(parse(URL, Some("1:11"), fresh.clone()).is_err());
        for (field, value) in [
            ("/target/id", json!("321")),
            ("/work/id", json!(123)),
            ("/work/site", json!("weibo")),
            ("/work/items/0/id", json!("2:23")),
            ("/work/items/1/id", json!("1:22")),
            ("/work/items/1/id", json!("2:11")),
            ("/work/items/0/streams", json!([])),
            ("/work/items/0/streams/0/url", json!(RED)),
            (
                "/work/items/0/streams/0/url",
                json!("https://v.pinimg.com.example.org/a.mp4"),
            ),
            (
                "/work/items/0/streams/0/url",
                json!("https://v.pinimg.com/a.m3u8"),
            ),
            ("/selection/required", json!(true)),
            ("/source_context/cookie_used", json!(true)),
        ] {
            let mut bad = fresh.clone();
            *bad["result"].pointer_mut(field).unwrap() = value;
            assert!(parse(URL, chosen, bad).is_err(), "{field}");
        }
    }
    #[test]
    fn pinterest_body_preserves_duplicate_keys_for_offline_rejection() {
        let body = r#"{"resource_response":{"status":"success","data":{"id":"123","videos":{},"videos":{}}},"other":"discard"}"#;
        for bad in [r#""456""#, "123", r#""123","id":"123""#] {
            assert!(payload(URL, None, &body.replace(r#""123""#, bad)).is_err());
        }
        let bytes = payload(URL, Some("2:22"), body).unwrap();
        let request: Value = serde_json::from_slice(&bytes.0).unwrap();
        assert_eq!(request["input"], URL);
        assert_eq!(request["current_page"]["document_url"], URL);
        assert_eq!(
            request["current_page"]["body"],
            r#"{"id":"123","videos":{},"videos":{}}"#
        );
        assert_eq!(request["select_item"], "2:22");
        assert!(payload(URL, None, &body.replace("success", "fail")).is_err());
        assert!(
            payload(
                URL,
                None,
                &body.replace(r#""data":"#, r#""data":{},"data":"#)
            )
            .is_err()
        );
    }
}
