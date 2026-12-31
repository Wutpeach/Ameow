//! Use the captured document only for the request. Never put it in argv or diagnostics.
use super::*;
use crate::download::{
    current_page::CurrentPageContext, sensitive::SensitiveBytes, work_identity::WorkKey,
};

// A scoped native failure must name the requested work. Never reinterpret a
// different extractor's or a redirect destination's failure as a format gap.
pub(super) fn resolve_error(accepted: &Accepted, error: String) -> String {
    let Some(target) = super::super::anonymous::Target::parse(&accepted.intent.url) else {
        return error;
    };
    if !gap(&diagnostics::classify(&Phase::Resolving, &error)) {
        return error;
    }
    let Some((_, cause)) = error.split_once(": ") else {
        return error;
    };
    let line = cause.trim();
    let valid = if let Some(url) = line.strip_prefix("ERROR: Unsupported URL: ") {
        url == accepted.intent.url
            || target
                .work
                .as_ref()
                .is_some_and(|work| WorkKey::parse(url).as_ref() == Some(work))
    } else if let Some(rest) = line.strip_prefix("ERROR: [") {
        rest.split_once("] ").is_some_and(|(site, text)| {
            site.eq_ignore_ascii_case(target.site.extractor())
                && target.work.as_ref().is_some_and(|work| {
                    text.split_once(": ")
                        .is_some_and(|(id, _)| work.matches_id(id))
                })
        })
    } else {
        line.starts_with("ERROR: Requested format is not available")
    };
    if valid && !line.contains(['\r', '\n']) {
        error
    } else {
        "E_IDENTITY: ambiguous native resolution failure".into()
    }
}

pub(crate) fn gap(failure: &Failure) -> bool {
    use crate::download::diagnostics::{EngineOutput, EngineReport, EngineStage};
    failure.stage == "resolve"
        && failure.engine.as_ref().is_some_and(|engine| {
            engine.stage == Some(EngineStage::Resolve)
                && engine.exit_code != 0
                && engine.output == EngineOutput::CompleteLines
                && matches!(
                    (failure.code.as_str(), &engine.report),
                    ("E_UNSUPPORTED_URL", EngineReport::UnsupportedUrl)
                        | ("E_DOUYIN_DETAIL", EngineReport::Unknown)
                        | (
                            "E_FORMAT_UNAVAILABLE" | "E_QUALITY_UNAVAILABLE",
                            EngineReport::FormatUnavailable
                        )
                )
        })
}

pub(super) fn resolve(
    args: &mut Vec<String>,
    accepted: &Accepted,
    page: Option<&CurrentPageContext>,
) -> Result<Option<SensitiveBytes>, String> {
    let Some(target) = super::super::anonymous::Target::parse(&accepted.intent.url) else {
        if page.is_some() {
            return Err("E_PAGE_TARGET".into());
        }
        resolve_args(args, accepted);
        return Ok(None);
    };
    let mut input = match page {
        Some(page) if Some(&page.work) == target.work.as_ref() => page.official_input()?,
        Some(_) => return Err("E_PAGE_TARGET".into()),
        None => SensitiveBytes(accepted.intent.url.as_bytes().to_vec()),
    };
    let actual = std::str::from_utf8(&input.0).map_err(|_| "E_PAGE_TARGET")?;
    let actual = url::Url::parse(actual).map_err(|_| "E_PAGE_TARGET")?;
    let public = url::Url::parse(&accepted.intent.url).map_err(|_| "E_PAGE_TARGET")?;
    if WorkKey::link_identity(&actual) != target.work
        || actual.origin() != public.origin()
        || input.0.iter().any(|b| b.is_ascii_control() || *b == b' ')
    {
        return Err("E_PAGE_TARGET".into());
    }
    input.0.push(b'\n');
    generic_args(args, accepted, true);
    args.retain(|arg| arg != "--verbose");
    args.extend([
        "--dump-single-json".into(),
        "--skip-download".into(),
        "--batch-file".into(),
        "-".into(),
    ]);
    Ok(Some(input))
}

pub(super) fn transfer(args: &mut Vec<String>, metadata: &Value) -> Result<SensitiveBytes, String> {
    // yt-dlp otherwise retries webpage_url after a transfer error. Reuse only this
    // admitted resolution, with the original quality selector and output policy.
    let mut input = metadata.clone();
    let object = input.as_object_mut().ok_or("E_METADATA_INVALID_JSON")?;
    object.remove("webpage_url");
    object.remove("original_url");
    args.retain(|arg| arg != "--verbose");
    args.extend([
        "--abort-on-error".into(),
        "--load-info-json".into(),
        "-".into(),
    ]);
    Ok(SensitiveBytes(
        serde_json::to_vec(&input).map_err(|_| "E_METADATA_INVALID_JSON")?,
    ))
}

#[cfg(windows)]
pub(super) fn small(metadata: &Value) -> bool {
    let rows = selection::chosen(metadata);
    let [row] = rows.as_slice() else {
        return false;
    };
    row["ext"] == "mp4"
        && row["vcodec"] != "none"
        && row["fragments"].is_null()
        && matches!(row["protocol"].as_str(), Some("http" | "https"))
        && super::super::current_page::small_browser_mp4("browser_current_page", row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{
        current_page::{CaptureWire, WorkSite},
        request::{DownloadIntent, Quality},
    };
    use serde_json::json;

    #[test]
    fn official_signed_input_without_component_or_stream_table() {
        let id = "68614ad6000000000b01f1a4";
        let url = format!("https://www.xiaohongshu.com/explore/{id}?source=PRIVATE_FIXTURE");
        let mut wire = CaptureWire { site: WorkSite::Xiaohongshu, work_id:id.into(), tab_id:1,
            document_id:"doc".into(), page_epoch:1, url:url.clone(), document_url:url.clone(),
            body:json!({"note":{"noteDetailMap":{(id):{"note":{"noteId":id,"type":"video","video":{}}}}}}).to_string() };
        let (canonical, page) = CurrentPageContext::validate(wire.clone()).unwrap();
        assert!(!canonical.contains('?'));
        let accepted = Accepted::new(DownloadIntent {
            url: canonical,
            quality: Quality::Balanced,
            clip: None,
            output_dir: std::env::temp_dir(),
            encoding: Default::default(),
        })
        .unwrap();
        let mut args = vec![];
        let format_error = format!(
            "resolve engine exit 1: ERROR: [XiaoHongShu] {id}: Requested format is not available"
        );
        assert_eq!(resolve_error(&accepted, format_error.clone()), format_error);
        assert!(
            resolve_error(&accepted, format_error.replace(id, "other")).starts_with("E_IDENTITY")
        );
        assert!(
            resolve_error(&accepted, format!("{format_error}\nWARNING: access denied"))
                .starts_with("E_IDENTITY")
        );
        let input = resolve(&mut args, &accepted, Some(&page)).unwrap().unwrap();
        assert_eq!(input.0, format!("{url}\n").as_bytes());
        assert!(!args.join(" ").contains("PRIVATE_FIXTURE"));
        assert!(args.ends_with(&["--batch-file".into(), "-".into()]));
        let metadata =
            json!({"id":id,"extractor_key":"XiaoHongShu","webpage_url":url,"original_url":url});
        assert!(identity::proof(&accepted, &metadata).is_ok());
        assert!(identity::proof(&accepted, &json!({"id":id,"extractor_key":"Generic"})).is_err());
        let data = transfer(&mut vec![], &metadata).unwrap();
        assert!(!String::from_utf8_lossy(&data.0).contains("PRIVATE_FIXTURE"));
        wire.body = wire.body.replace(id, "68614ad6000000000b01f1a5");
        assert!(CurrentPageContext::validate(wire).is_err());
        page.clear();
        assert!(resolve(&mut vec![], &accepted, Some(&page)).is_err());
    }

    #[test]
    fn douyin_detail_gap_is_scoped_to_one_settled_work() {
        let id = "7722326767524023579";
        for url in [format!("https://www.douyin.com/video/{id}"), format!("https://www.douyin.com/jingxuan?modal_id={id}")] {
            let accepted = Accepted::new(DownloadIntent { url, quality: Quality::Highest, clip: None,
                output_dir: std::env::temp_dir(), encoding: Default::default() }).unwrap();
            let error = format!("resolve engine exit 1: ERROR: [Douyin] {id}: Fresh cookies (not necessarily logged in) are needed");
            let check = |error| gap(&diagnostics::classify(&Phase::Resolving, &resolve_error(&accepted, error)));
            assert!(check(error.clone()));
            assert!(!check(error.replace(id, "7721376887217360137")));
            assert!(!check(error.replace("resolve", "transfer")));
            for extra in [" login required", " CAPTCHA", " HTTP Error 403: Forbidden", "\nWARNING: access denied", "\nERROR: unknown", " [truncated stderr]"] {
                assert!(!check(format!("{error}{extra}")), "{extra}");
            }
        }
    }

    #[test]
    fn official_only_native_resolution_gaps() {
        let classify = |error: &str| {
            diagnostics::classify(
                &Phase::Resolving,
                &format!("resolve engine exit 1: ERROR: {error}"),
            )
        };
        assert!(gap(&classify(
            "Unsupported URL: https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4"
        )));
        assert!(gap(&classify("Requested format is not available")));
        for error in [
            "HTTP Error 403: Forbidden",
            "HTTP Error 429: Too many requests",
            "login required",
            "Permission denied",
            "ProxyError",
            "No space left on device",
            "E_IDENTITY",
            "E_URL_UNSAFE",
            "E_CANCELLED",
        ] {
            assert!(!gap(&classify(error)));
        }
        assert!(!gap(&diagnostics::classify(
            &Phase::Downloading,
            "transfer engine exit 1: ERROR: Requested format is not available"
        )));
    }

    #[cfg(windows)]
    #[test]
    fn official_selected_mp4_boundary() {
        let mut row = json!({"ext":"mp4","protocol":"https","filesize_approx":999});
        assert!(!small(&row));
        for n in [0, 1, 2097151, 2097152] {
            row["filesize"] = json!(n);
            assert_eq!(
                small(&json!({"requested_downloads":[row]})),
                n > 0 && n < 2097152
            );
        }
        row["filesize"] = json!(1);
        assert!(!small(&json!({"requested_formats":[row,row]})));
    }
}
