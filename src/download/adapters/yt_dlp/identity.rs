use crate::download::{request::{Accepted, Identity, Site, Object, valid_bv}, contract::IdentityAttestation};
use serde_json::Value;
use sha2::{Digest, Sha256};
pub fn attest(accepted: &Accepted, metadata: &Value) -> Result<Identity, String> {
        if let Object::Generic { url } = &accepted.object {
            if let Some(expected) = crate::download::request::xiaohongshu_note_id(url)
                && (metadata["id"].as_str() != Some(expected.as_str())
                    || metadata["extractor_key"].as_str() != Some("XiaoHongShu"))
            { return Err("E_PAGE_TARGET: native Xiaohongshu note identity does not match the request".into()); }
            if let Some(expected) = crate::download::request::douyin_video_id(url)
                && (metadata["id"].as_str() != Some(expected.as_str())
                    || metadata["extractor_key"].as_str() != Some("Douyin"))
            { return Err("E_PAGE_TARGET: native Douyin work identity does not match the request".into()); }
            if is_collection(metadata)
            { return Err("Metadata is a playlist/multiple/indirect object".into()); }
            let frozen = format!("{:x}", Sha256::digest(url.as_bytes()));
            let id = metadata["id"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(&frozen);
            let title = metadata["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id).to_owned();
            return Ok(Identity {
                id: frozen,
                title,
                site: Site::Generic, part: None,
            });
        }
        if is_collection(metadata)
        {
            return Err("Metadata is a playlist/multiple/indirect object".into());
        }
        let id = metadata["id"]
            .as_str()
            .ok_or("Metadata has no object identity")?;
        let extractor = metadata["extractor_key"]
            .as_str()
            .ok_or("Metadata has no extractor identity")?;
        let matches = match &accepted.object {
            Object::Youtube(expected) => extractor == "Youtube" && id == expected,
            Object::Bilibili { id: expected, part } => {
                let (base, selected) = id
                    .rsplit_once("_p")
                    .map_or((id, None), |(a, b)| (a, b.parse::<u64>().ok()));
                extractor == "BiliBili"
                    && valid_bv(base)
                    && (!id.contains("_p") || selected.is_some())
                    && (base == expected
                        || (expected.starts_with("av")
                            && metadata["_old_archive_ids"].as_array().is_some_and(|ids| {
                                let aid = &expected[2..];
                                ids.iter().any(|v| {
                                    v.as_str()
                                        == Some(&format!(
                                            "bilibili {aid}_part{}",
                                            part.unwrap_or(1)
                                        ))
                                })
                            })))
                    && match part {
                        Some(p) => selected == Some(*p),
                        None => selected.is_none(),
                    }
            }
            Object::BilibiliShort { part, .. } => {
                let (base, selected) = id
                    .rsplit_once("_p")
                    .map_or((id, None), |(base, part)| (base, part.parse::<u64>().ok()));
                extractor == "BiliBili"
                    && valid_bv(base)
                    && (!id.contains("_p") || selected.is_some())
                    && match part {
                        Some(p) => selected == Some(*p),
                        None => selected.is_none(),
                    }
            }
            Object::Gallery { .. } => false,
            Object::Generic { .. } => unreachable!(),
        };
        if !matches {
            return Err(format!(
                "Resolved object mismatch: accepted {:?}, got {extractor}/{id}",
                accepted.object
            ));
        }
        Ok(Identity {
            id: if extractor == "BiliBili" {
                id.rsplit_once("_p").map_or(id, |(base, _)| base)
            } else {
                id
            }.into(),
            part: if extractor == "BiliBili" { Some(id.rsplit_once("_p").and_then(|(_, p)| p.parse().ok()).unwrap_or(1)) } else { None },
            title: metadata["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id).to_owned(),
            site: if extractor == "Youtube" { Site::Youtube } else { Site::Bilibili },
        })
    }
pub fn proof(accepted: &Accepted, metadata: &Value) -> Result<IdentityAttestation, String> {
    let identity = attest(accepted, metadata)?;
    let mut aliases = vec![identity.canonical_key()];
    if identity.site == Site::Generic {
        aliases.push(accepted.object.provisional_key());
        if let (Some(extractor), Some(id)) = (metadata["extractor_key"].as_str().filter(|s| !s.is_empty()), metadata["id"].as_str().filter(|s| !s.is_empty())) {
            let tuple = serde_json::to_vec(&(extractor, id)).map_err(|_| "Native identity serialization failed")?;
            aliases.push(format!("generic-native:{:x}", Sha256::digest(tuple)));
        }
    }
    if identity.site == Site::Bilibili {
        if !metadata["id"].as_str().unwrap_or("").contains("_p") {
            aliases.push(format!("bilibili:{}:single", identity.id));
        }
        if let Some(ids) = metadata["_old_archive_ids"].as_array() {
            for old in ids.iter().take(16).filter_map(Value::as_str) {
                if let Some((aid, part)) = old
                    .strip_prefix("bilibili ")
                    .and_then(|old| old.split_once("_part"))
                    && let (Ok(aid), Ok(part)) = (aid.parse::<u64>(), part.parse::<u64>())
                    && part == identity.part.unwrap_or(1)
                {
                    aliases.push(format!("bilibili:av{aid}:{part}"));
                    if !metadata["id"].as_str().unwrap_or("").contains("_p") {
                        aliases.push(format!("bilibili:av{aid}:single"));
                    }
                }
            }
        }
    }
    aliases.truncate(16);
    Ok(IdentityAttestation { identity, aliases })
}
pub fn consistent(left: &Value, right: &Value) -> bool {
    ["extractor_key", "id"].iter().all(|key| {
        left[*key].as_str().filter(|s| !s.is_empty())
            .zip(right[*key].as_str().filter(|s| !s.is_empty()))
            .is_none_or(|(a, b)| a == b)
    })
}
pub(super) fn is_collection(metadata: &Value) -> bool {
    metadata["entries"].is_array() || matches!(metadata["_type"].as_str(), Some("playlist" | "multi_video"))
}
pub fn canonical_url(accepted: &Accepted, identity: &Identity) -> String {
    match identity.site {
        Site::Youtube => format!("https://www.youtube.com/watch?v={}", identity.id),
        Site::Bilibili => match &accepted.object {
            Object::Bilibili { part: None, .. } | Object::BilibiliShort { part: None, .. } => format!("https://www.bilibili.com/video/{}/", identity.id),
            _ => format!("https://www.bilibili.com/video/{}/?p={}", identity.id, identity.part.unwrap_or(1)),
        },
        Site::Imgur | Site::Bluesky => String::new(),
        Site::Generic => match &accepted.object { Object::Generic { url } => url.clone(), _ => String::new() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::request::{DownloadIntent, Quality};
    use serde_json::json;

    fn generic(url: &str) -> Accepted {
        Accepted::new(DownloadIntent { encoding: Default::default(), clip: None, url: url.into(), quality: Quality::Balanced, output_dir: std::env::temp_dir() }).unwrap()
    }
    #[test]
    fn douyin_identity_requires_the_requested_native_work() {
        let accepted = generic("https://www.douyin.com/jingxuan?modal_id=7702352846469090602");
        let matching = json!({"id":"7702352846469090602", "extractor_key":"Douyin", "title":"Synthetic identity fixture"});
        let proof = proof(&accepted, &matching).unwrap();
        assert_eq!(canonical_url(&accepted, &proof.identity), "https://www.douyin.com/video/7702352846469090602");
        for metadata in [json!({}), json!({"id":"7702352846469090603", "extractor_key":"Douyin"}),
            json!({"id":"7702352846469090602", "extractor_key":"Other"})]
        { assert!(attest(&accepted, &metadata).unwrap_err().contains("E_PAGE_TARGET")); }
    }
    #[test]
    fn xiaohongshu_identity_preserves_share_parameters_and_rejects_another_note() {
        let url = "https://www.xiaohongshu.com/explore/6b08a8be000000002903d864?xsec_token=synthetic&xsec_source=pc_feed";
        let accepted = generic(url);
        let metadata = json!({"id":"6b08a8be000000002903d864","extractor_key":"XiaoHongShu","title":"Synthetic note"});
        let proof = proof(&accepted, &metadata).unwrap();
        assert_eq!(canonical_url(&accepted, &proof.identity), url);
        for invalid in [json!({}), json!({"id":"6b08a8be000000002903d865","extractor_key":"XiaoHongShu"}),
            json!({"id":"6b08a8be000000002903d864","extractor_key":"Generic"})]
        { assert!(attest(&accepted, &invalid).unwrap_err().contains("E_PAGE_TARGET")); }
        assert_eq!(crate::download::request::xiaohongshu_note_id("https://www.xiaohongshu.com.evil.test/explore/6b08a8be000000002903d864"), None);
        assert_eq!(crate::download::request::xiaohongshu_note_id("https://www.xiaohongshu.com:444/explore/6b08a8be000000002903d864"), None);
    }
    #[test]
    fn generic_identity_allows_native_normalization_and_optional_labels() {
        let a = generic("https://example.com/media?x=1#fragment");
        let base = json!({"id":"标识 123","extractor_key":"Example","webpage_url":"https://other.example/canonical"});
        let p = proof(&a, &base).unwrap();
        assert_eq!(canonical_url(&a, &p.identity), "https://example.com/media?x=1");
        assert_eq!(p.identity.title, "标识 123");
        assert!(p.aliases.contains(&a.object.provisional_key()));
        assert_eq!(p.identity.id, attest(&a, &json!({})).unwrap().id);
        for m in [json!({"entries":[]}), json!({"_type":"playlist"}), json!({"_type":"multi_video"})] { assert!(attest(&a, &m).is_err()); }
        let mut other = base.clone(); other["id"] = json!("different");
        assert!(!consistent(&base, &other));
        assert!(consistent(&base, &json!({})));
        let same = generic("https://example.com/short");
        let alias = proof(&same, &base).unwrap();
        assert!(p.aliases.iter().any(|key| key.starts_with("generic-native:") && alias.aliases.contains(key)));
    }

    #[test]
    fn youtube_id_containing_part_like_text_is_preserved_through_canonical_transfer() {
        let output = tempfile::tempdir().unwrap();
        let accepted = Accepted::new(DownloadIntent { encoding: Default::default(), clip: None,
            url: "https://www.youtube.com/watch?v=abc_p123456".into(),
            quality: Quality::Balanced,
            output_dir: output.path().into(),
        })
        .unwrap();
        let proof = proof(
            &accepted,
            &json!({
                "id": "abc_p123456",
                "extractor_key": "Youtube",
                "title": "Synthetic identity fixture"
            }),
        )
        .unwrap();
        assert_eq!(proof.identity.id, "abc_p123456");
        assert_eq!(proof.identity.part, None);
        assert_eq!(proof.identity.canonical_key(), "youtube:abc_p123456");
        assert_eq!(
            canonical_url(&accepted, &proof.identity),
            accepted.intent.url
        );
    }
}
