//! One progressive candidate, never a page URL, cookie jar or page-supplied header map.
use super::*;
use crate::download::{
    bandwidth::{Bandwidth, Proxy},
    public_transfer::{MediaSite, public_url},
    work_identity::WorkSite,
};

pub(in crate::download) fn download(
    value: &str,
    site: MediaSite,
    #[cfg(windows)] native_http: bool,
    context: &ExecutionContext<'_>,
) -> Result<(PathBuf, &'static str), String> {
    #[cfg(all(feature = "dev-tools", debug_assertions))]
    let fixture = if matches!(site, MediaSite::Pinterest) {
        super::super::pinterest::fixture_media(value).transpose()?
    } else {
        None
    };
    #[cfg(all(feature = "dev-tools", debug_assertions))]
    let value = fixture.as_deref().unwrap_or(value);
    let url = public_url(value)?;
    let working = context.workspace().join("transfer");
    fs::create_dir(&working).map_err(|_| "E_STORAGE")?;
    let mut media = context.with_workspace(&working);
    let (budget, task) = context
        .bandwidth
        .map(|(b, t)| (b.clone(), t))
        .unwrap_or_else(|| (Bandwidth::new(None), 0));
    let proxy = Proxy::start_media(
        budget,
        task,
        site,
        url.scheme() == "https",
        context.control.clone(),
    )
    .map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED")?;
    // The existing limiter already owns this invocation. Never wrap it in a second proxy.
    media.bandwidth = None;
    let referer = match site {
        MediaSite::Pinterest => "https://www.pinterest.com/",
        MediaSite::Work(site) => match site {
            WorkSite::Douyin => "https://www.douyin.com/",
            WorkSite::Xiaohongshu => "https://www.xiaohongshu.com/",
            WorkSite::Weibo => "https://weibo.com/",
        },
    };
    let record = serde_json::json!({
        "id":"page", "title":"page", "extractor":"generic", "extractor_key":"Generic",
        "url":url.as_str(), "protocol":url.scheme(), "format_id":"page", "ext":"mp4",
        "http_headers":{"Referer":referer,"Accept-Encoding":"identity"}
    });
    let input = working.join(RESOLVED_FILE);
    let bytes = serde_json::to_vec(&record).map_err(|_| "E_PAGE_RESPONSE")?;
    fs::write(&input, &bytes).map_err(|_| "E_STORAGE")?;
    let locked =
        attempt_resolution::AttemptResolution::open(&input, &bytes).map_err(|_| "E_IDENTITY")?;
    for name in [SELECTION_FILE, "final-object.txt"] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(working.join(name))
            .map_err(|_| "E_STORAGE")?;
    }
    // No engine_args here: the original request can carry an authorized page session.
    let mut args: Vec<String> = [
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-js-runtimes",
        "--no-cache-dir",
        "--no-cookies",
        "--no-playlist",
        "--no-simulate",
        "--no-write-info-json",
        "--no-overwrites",
        "--fixup",
        "never",
        "--retries",
        "0",
        "--socket-timeout",
        "30",
        "--newline",
        "--progress",
        "--progress-delta",
        "0.2",
        "--output-na-placeholder",
        "null",
        "--progress-template",
        progress::DOWNLOAD_TEMPLATE,
        "--proxy",
        proxy.url(),
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let accelerator = media.optional_tool("aria2c.exe");
    #[cfg(windows)]
    let accelerator = if native_http { Ok(None) } else { accelerator };
    aria2::append_args(&mut args, accelerator, false, media.connections_per_task);
    let _plugins = bounded_http::prepare_page(&mut args, &working).map_err(|_| "E_STORAGE")?;
    let output = working.join("source.mp4");
    args.extend([
        "--output".into(),
        output.display().to_string(),
        "--print-to-file".into(),
        format!("before_dl:{SELECTION_PREFIX}{SAFE_SELECTION}"),
        working.join(SELECTION_FILE).display().to_string(),
        "--print-to-file".into(),
        "after_move:AMEOW_FINAL=%(filepath)j".into(),
        working.join("final-object.txt").display().to_string(),
        "--print-to-file".into(),
        format!("after_move:{SAFE_METADATA}"),
        working.join(TRANSFER_INFO_FILE).display().to_string(),
    ]);
    locked.append_to(&mut args);
    let feed = Mutex::new(progress::ProgressFeed::selected(&record));
    let events = media.events.clone();
    let observe = Arc::new(move |event| {
        if let ProcessObservation::Output {
            stderr,
            sequence,
            text,
        } = event
            && let Some(sample) = crate::download::lock(&feed).push(
                stderr,
                sequence,
                &text,
                crate::download::progress::now_ms(),
            )
        {
            events(AdapterEvent::Progress(sample));
        }
    });
    let command = ManagedCommand {
        tool: "yt-dlp.exe",
        args,
        stdout_limit: 65536,
        stderr_limit: 65536,
        timeout: None,
    };
    #[cfg(target_os = "macos")]
    let outcome = media.run_ytdlp(
        command,
        InvocationPhase::Transfer,
        Some(&record),
        Some(observe),
    );
    #[cfg(not(target_os = "macos"))]
    let outcome = media.run(command, Some(observe));
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    let outcome = outcome.map_err(|_| "E_RUNTIME")?;
    if !outcome.facts.resources_releasable() {
        return Err("E_RUNTIME".into());
    }
    let routing = proxy.media_receipt()?;
    if outcome.exit_code != 0 {
        return Err("E_MEDIA_HTTP".into());
    }
    locked.validate().map_err(|_| "E_IDENTITY")?;
    let final_record = fs::read(working.join("final-object.txt")).map_err(|_| "E_MEDIA_HTTP")?;
    if parse_final_record(&final_record).map_err(|_| "E_MEDIA_HTTP")? != output {
        return Err("E_IDENTITY".into());
    }
    // The unchanged-output path takes a read lease after this producer exits.
    fs::OpenOptions::new()
        .write(true)
        .open(&output)
        .and_then(|file| file.sync_all())
        .map_err(|_| "E_STORAGE")?;
    #[cfg(all(feature = "dev-tools", debug_assertions))]
    if network::current_page_fixture_route(url.as_str()).is_some() {
        return Ok((output, "controlled_fixture"));
    }
    Ok((output, routing))
}
