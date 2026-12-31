//! Browser-owned stdio bridge; explicit page submits use the desktop control owner.
use super::{MAX_MESSAGE, Operation, Result, Store, storage};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
pub const HOST_NAME: &str = "org.ameow.browser_sessions";
pub const EXTENSION_ID: &str = "icedkidcbbbijndplfofcbhikohlcool";
pub const ORIGIN: &str = "chrome-extension://icedkidcbbbijndplfofcbhikohlcool/";
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub version: u32,
    pub request_id: String,
    pub operation: Operation,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageMessage { version: u32, request_id: String, operation: PageOperation }
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum PageOperation {
    SubtitleOptions { url: String },
    SaveSubtitle { url: String, language: String, automatic: bool },
    QualityOptions {url:String,capture:Option<crate::download::current_page::CaptureWire>,cache_context:Option<String>},
    CurrentPageReady {},
    PinterestCandidates { url: String },
    SubmitPinterest { url: String, item: String, quality: Option<crate::download::request::Quality>, exact_short_edge: Option<u64> },
    SubmitCurrentPage { submission: crate::download::current_page::PageSubmission },
    Submit { url: String, clip: Option<crate::download::request::ClipRange>, quality: Option<crate::download::request::Quality>, exact_short_edge: Option<u64>, work_binding: Option<String> },
    Appearance {},
    SubmitAudio { url: String },
    SubmitCover { url: String },
    TaskStatus { task_id: String },
}
#[cfg(test)]
mod page_protocol_tests {
    use super::*;
    use crate::download::request::Quality;
    #[test]
    fn pinterest_wire_requires_canonical_parent_and_opaque_decimal_pair() {
        let url = "https://www.pinterest.com/pin/9007199254740993/";
        let item = "9007199254740993001:9007199254740993991";
        let mut op = serde_json::json!({"operation":"submit_pinterest","url":url,"item":item,"exact_short_edge":720});
        assert!(matches!(serde_json::from_value::<PageOperation>(op.clone()), Ok(PageOperation::SubmitPinterest { item: id, .. }) if id == item));
        for forbidden in ["clip", "src", "capture", "headers", "cookies"] {
            let mut bad = op.clone(); bad[forbidden] = serde_json::Value::Null;
            assert!(serde_json::from_value::<PageOperation>(bad).is_err());
        }
        op["item"] = serde_json::json!(9007199254740993u64);
        assert!(serde_json::from_value::<PageOperation>(op).is_err());
        let valid = crate::download::request::validate_pinterest;
        assert!(valid(url,item).is_ok());
        for bad in ["", "2", "0:1", "01:1", "1:1:1", "1:+2", "1:2 ", "1:１２", "1:111111111111111111111111111111111"] {
            assert!(valid(url,bad).is_err());
        }
        for bad in ["https://pinterest.com/pin/1/", "https://www.pinterest.com/pin/1/?x", "https://www.pinterest.com/pin/1/#x", "https://www.pinterest.com/pin/1/video/2/", "https://www.pinterest.com@evil.invalid/pin/1/"] {
            assert!(valid(bad,item).is_err());
        }
    }
    fn exchange(root: &Path, id: &str, operation: serde_json::Value) -> serde_json::Value {
        let payload = serde_json::to_vec(&serde_json::json!({"version":1,"request_id":id,"operation":operation})).unwrap();
        let mut frame = (payload.len() as u32).to_le_bytes().to_vec();
        frame.extend(payload);
        let mut output = Vec::new();
        serve_with_instance(&mut frame.as_slice(), &mut output, root, Some(root.into())).unwrap();
        serde_json::from_slice(&output[4..]).unwrap()
    }
    #[test]
    #[ignore = "Requires AMEOW_FEED_EVIDENCE with synthetic default and exact frames and an isolated companion Host"]
    fn offline_feed_frames_reach_one_queue_job_each() {
        use crate::{control::Server, download::queue::DownloadCoordinator};
        use std::{process::{Command, Stdio}, time::{Duration, Instant}};
        let inputs = PathBuf::from(std::env::var_os("AMEOW_FEED_EVIDENCE").unwrap());
        let host = std::env::current_exe().unwrap().with_file_name("ameow-browser-host.exe");
        assert!(!host.with_file_name("ameow.exe").exists());
        for (name, edge) in [("default", None), ("exact", Some(720))] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().canonicalize().unwrap();
            let queue = DownloadCoordinator::update_test_queue(&path);
            let default = queue.snapshot().settings.quality;
            let mut server = Server::start(&path).unwrap();
            let payload = fs::read(inputs.join(format!("{name}.json"))).unwrap();
            let frame: serde_json::Value = serde_json::from_slice(&payload).unwrap();
            let capture = &frame["operation"]["submission"]["capture"];
            assert_eq!(capture["document_url"], "https://www.douyin.com/follow");
            let mut child = Command::new(&host).arg(ORIGIN).arg("--instance-root").arg(&path)
                .env_remove("AMEOW_BROWSER_TEST_INSTANCE").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(&(payload.len() as u32).to_le_bytes()).unwrap();
            stdin.write_all(&payload).unwrap();
            drop(stdin);
            let deadline = Instant::now() + Duration::from_secs(12);
            while child.try_wait().unwrap().is_none() {
                if Instant::now() > deadline { let _ = child.kill(); let _ = child.wait(); panic!("Host timed out"); }
                server.poll(&queue, true, false);
                std::thread::sleep(Duration::from_millis(5));
            }
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success() && out.stdout.len()>4);
            let reply: serde_json::Value = serde_json::from_slice(&out.stdout[4..]).unwrap();
            assert_eq!(reply["ok"],true,"{reply}");
            let snapshot = queue.snapshot();
            assert_eq!(snapshot.jobs.len(),1);
            let job = &snapshot.jobs[0].accepted;
            assert_eq!(job.intent.url,capture["url"]);
            assert_eq!(job.exact_short_edge,edge);
            assert_eq!(snapshot.settings.quality,default);
            println!("{name} {} {edge:?} one job",job.intent.url);
        }
    }
    #[test]
    fn framed_browser_operations_share_the_real_control_owner_and_saved_defaults() {
        use crate::{cat_appearance::CatAppearance, control::Server, download::{queue::DownloadCoordinator, settings::ThemePreference}};
        use std::time::{Duration, Instant};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let queue = DownloadCoordinator::update_test_queue(&path);
        let mut settings = queue.snapshot().settings;
        settings.select_appearance(CatAppearance::Soot);
        settings.theme = ThemePreference::Dark;
        settings.quality = Quality::Highest;
        queue.save_settings(settings).unwrap();
        let mut server = Server::start(&path).unwrap();
        let client_root = path.clone();
        let client = std::thread::spawn(move || {
            let appearance = exchange(&client_root, "appearance-wire-01", serde_json::json!({"operation":"appearance"}));
            assert_eq!(appearance["ok"], true);
            assert_eq!(appearance["appearance"], serde_json::json!({"cat_appearance":"soot","theme":"dark"}));
            assert_eq!(appearance["available_quality"], serde_json::json!(["Highest","Balanced","Saver"]));
            let readiness = exchange(&client_root, "page-ready-wire-01", serde_json::json!({"operation":"current_page_ready"}));
            assert_eq!(readiness["ok"],true);
            assert_eq!(readiness["current_page"]["ready"],false);
            let options=exchange(&client_root,"phase5-options-wire",serde_json::json!({"operation":"quality_options","url":"https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4?xsec_token=SYNTHETIC","cache_context":"a".repeat(64)}));
            assert_eq!(options["ok"],true);assert_eq!(options["quality_options"]["reason"],"policy");
            let legacy = exchange(&client_root, "submit-legacy-01", serde_json::json!({"operation":"submit","url":"https://youtu.be/00000000001"}));
            assert_eq!(legacy["ok"], true, "{legacy}");
            let explicit = exchange(&client_root, "submit-quality-01", serde_json::json!({"operation":"submit","url":"https://youtu.be/00000000002","quality":"Saver"}));
            assert_eq!(explicit["ok"], true, "{explicit}");
            for (accepted, expected) in [(&legacy, "Highest"), (&explicit, "Saver")] {
                let task = exchange(&client_root, &format!("task-quality-{expected}"), serde_json::json!({"operation":"task_status","task_id":accepted["accepted"]["task_id"]}));
                assert_eq!(task["ok"], true, "{task}");
                assert_eq!(task["task"]["quality"], expected);
                assert!(task["task"]["phase"].is_string());
                assert!(task["task"]["files"].is_array());
            }
            let audio = exchange(&client_root, "submit-audio-01", serde_json::json!({"operation":"submit_audio","url":"https://youtu.be/00000000003"}));
            assert_eq!(audio["ok"], true, "{audio}");
            assert_eq!(audio["accepted"]["artifact"], "audio");
            let audio_task = exchange(&client_root, "task-audio-01", serde_json::json!({"operation":"task_status","task_id":audio["accepted"]["task_id"]}));
            assert_eq!(audio_task["task"]["accepted"]["artifact"], "audio");
            let cover = exchange(&client_root, "submit-cover-01", serde_json::json!({"operation":"submit_cover","url":"https://youtu.be/00000000003"}));
            assert_eq!(cover["ok"], true, "{cover}");
            assert_eq!(cover["accepted"]["artifact"], "cover");
            let task = exchange(&client_root, "task-cover-01", serde_json::json!({"operation":"task_status","task_id":cover["accepted"]["task_id"]}));
            assert_eq!(task["ok"], true, "{task}");
            assert_eq!(task["task"]["accepted"]["artifact"], "cover");
            cover["accepted"]["task_id"].as_str().unwrap().to_owned()
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while !client.is_finished() && Instant::now() < deadline { server.poll(&queue, true, false); std::thread::sleep(Duration::from_millis(5)); }
        assert!(client.is_finished(), "browser control exchange timed out");
        let task_id = client.join().unwrap();
        assert_eq!(queue.snapshot().settings.quality, Quality::Highest);
        drop(server);
        let readiness = exchange(&path, "page-ready-absent-01", serde_json::json!({"operation":"current_page_ready"}));
        assert_eq!(readiness["ok"],true);
        assert_eq!(readiness["current_page"]["ready"],false);
        for operation in [serde_json::json!({"operation":"appearance"}), serde_json::json!({"operation":"task_status","task_id":task_id})] {
            let result = exchange(&path, "query-disconnected-01", operation);
            assert_eq!(result["ok"], false);
            assert_eq!(result["error"], "E_NOT_RUNNING");
        }
    }
    #[test]
    fn legacy_submit_and_real_optional_quality_share_the_existing_schema() {
        for quality in [None, Some("Highest"), Some("Balanced"), Some("Saver")] {
            let mut value = serde_json::json!({"version":1,"request_id":"submit-legacy-01","operation":{"operation":"submit","url":"https://example.com/video"}});
            if let Some(quality) = quality { value["operation"]["quality"] = serde_json::json!(quality); }
            let parsed: PageMessage = serde_json::from_value(value).unwrap();
            let PageOperation::Submit { url, clip, quality: actual, .. } = parsed.operation else { panic!("expected submit") };
            assert_eq!(url, "https://example.com/video");
            assert!(clip.is_none());
            assert_eq!(actual, quality.map(|quality| match quality { "Highest" => Quality::Highest, "Balanced" => Quality::Balanced, _ => Quality::Saver }));
        }
        let bound = serde_json::json!({"operation":"submit","url":"https://b23.tv/short","exact_short_edge":720,"work_binding":"bilibili:BV17x411w7KC:2"});
        assert!(matches!(serde_json::from_value::<PageOperation>(bound), Ok(PageOperation::Submit { work_binding: Some(key), .. }) if key == "bilibili:BV17x411w7KC:2"));
        for extra in [serde_json::json!({"quality":"1080p"}), serde_json::json!({"format_id":"137"}), serde_json::json!({"output_path":"private"})] {
            let mut operation = serde_json::json!({"operation":"submit","url":"https://example.com/video"});
            operation.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            assert!(serde_json::from_value::<PageOperation>(operation).is_err());
        }
    }
    #[test]
    fn appearance_and_cover_operations_cannot_accept_arbitrary_paths_or_arguments() {
        assert!(matches!(serde_json::from_value::<PageOperation>(serde_json::json!({"operation":"appearance"})).unwrap(), PageOperation::Appearance {}));
        assert!(matches!(serde_json::from_value::<PageOperation>(serde_json::json!({"operation":"submit_cover","url":"https://example.com/video"})).unwrap(), PageOperation::SubmitCover { .. }));
        assert!(matches!(serde_json::from_value::<PageOperation>(serde_json::json!({"operation":"task_status","task_id":"instance:1"})).unwrap(), PageOperation::TaskStatus { .. }));
        for operation in [serde_json::json!({"operation":"appearance","url":"https://example.com"}),
            serde_json::json!({"operation":"submit_audio","url":"https://example.com/video","quality":"Highest"}),
            serde_json::json!({"operation":"submit_cover","url":"https://example.com/video","args":["--write-all-thumbnails"]}),
            serde_json::json!({"operation":"submit_cover","url":"https://example.com/video","output_dir":"private"}),
            serde_json::json!({"operation":"task_status","task_id":"instance:1","output_dir":"private"})] {
            assert!(serde_json::from_value::<PageOperation>(operation).is_err());
        }
    }
    #[test]
    fn subtitle_operations_reject_untrusted_inputs_before_extraction() {
        let root = tempfile::tempdir().unwrap();
        let id = "subtitle-wire-01";
        let query = exchange(root.path(), id, serde_json::json!({"operation":"subtitle_options","url":"file:///private"}));
        assert_eq!(query, serde_json::json!({"version":1,"request_id":id,"ok":false,"error":"E_SUBTITLE_UNAVAILABLE"}));
        let mut save = serde_json::json!({"operation":"save_subtitle","url":"https://youtu.be/00000000001","language":"../en","automatic":false});
        let reply = exchange(root.path(), id, save.clone());
        assert_eq!(reply, serde_json::json!({"version":1,"request_id":id,"ok":false,"error":"E_SUBTITLE_MISSING"}));
        save["language"] = serde_json::json!("en");
        for key in ["output_dir", "args", "format", "subtitle_url"] {
            let mut extra = save.clone();
            extra[key] = serde_json::json!("untrusted");
            assert_eq!(exchange(root.path(), id, extra)["error"], "E_SESSION_PROTOCOL");
        }
    }
    #[test]
    fn appearance_request_keeps_existing_request_identity_checks() {
        let root = tempfile::tempdir().unwrap();
        for request_id in ["short", "invalid_id_0001", ""] {
            let request = serde_json::to_vec(&serde_json::json!({"version":1,"request_id":request_id,"operation":{"operation":"appearance"}})).unwrap();
            let mut frame = (request.len() as u32).to_le_bytes().to_vec();
            frame.extend(request);
            let mut output = Vec::new();
            serve_with_instance(&mut frame.as_slice(), &mut output, root.path(), Some(root.path().into())).unwrap();
            let response: serde_json::Value = serde_json::from_slice(&output[4..]).unwrap();
            assert_eq!(response["error"], "E_SESSION_PROTOCOL");
        }
    }
}
#[cfg(windows)]
#[path = "reload.rs"]
mod reload;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdentityMessage { version: u32, request_id: String, operation: IdentityOperation }
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum IdentityOperation {
    #[cfg(windows)]
    CheckExtensionReload { check: reload::Request },
    ReportExtensionIdentity { source_id: String, identity: super::extension::Identity },
}
fn identity_response(message: IdentityMessage, root: &Path, directory: impl FnOnce() -> Result<PathBuf>, #[cfg(windows)] probe: &mut reload::Probe) -> serde_json::Value {
    if message.version != 1 || message.request_id.is_empty() || message.request_id.len() > 80
        || !message.request_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return serde_json::json!({"version":1,"ok":false,"error":"E_SESSION_PROTOCOL"});
    }
    let (source_id, identity) = match message.operation {
        IdentityOperation::ReportExtensionIdentity { source_id, identity } => (source_id, identity),
        #[cfg(windows)]
        IdentityOperation::CheckExtensionReload { check } => {
            let result = directory().and_then(|path| probe.handle(check, &path));
            return serde_json::json!({"version":1,"request_id":message.request_id,"ok":result.is_ok(),"sites":[],"reload":result.ok()});
        }
    };
    match directory().and_then(|directory| super::extension::report_loaded(root, &directory, &source_id, identity)) {
        Ok(()) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"sites":[]}),
        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
    }
}
pub fn serve(input: &mut impl Read, output: &mut impl Write, root: &Path) -> Result<()> {
    serve_with_instance(input, output, root, None)
}
pub fn serve_with_instance(input: &mut impl Read, output: &mut impl Write, root: &Path, instance: Option<PathBuf>) -> Result<()> {
    serve_with_identity_directory(input, output, root, instance, extension_directory)
}
fn serve_with_identity_directory(input: &mut impl Read, output: &mut impl Write, root: &Path, instance: Option<PathBuf>, directory: impl Fn() -> Result<PathBuf>) -> Result<()> {
    #[cfg(windows)]
    let mut probe = reload::Probe::default();
    let catalogue=std::cell::LazyCell::new(||crate::download::queue::BrowserCatalogue::new(root,instance.as_deref()));
    loop {
        let mut length = [0u8; 4];
        match input.read(&mut length[..1]) {
            Ok(0) => return Ok(()),
            Ok(_) => input
                .read_exact(&mut length[1..])
                .map_err(|_| "E_SESSION_FRAME")?,
            Err(_) => return Err("E_SESSION_FRAME".into()),
        }
        let length = u32::from_le_bytes(length) as usize;
        if length == 0 || length > MAX_MESSAGE {
            return Err("E_SESSION_FRAME".into());
        }
        let mut bytes = vec![0; length];
        input
            .read_exact(&mut bytes)
            .map_err(|_| "E_SESSION_FRAME")?;
        let response = if let Ok(message) = serde_json::from_slice::<IdentityMessage>(&bytes) {
            identity_response(message, root, &directory, #[cfg(windows)] &mut probe)
        } else if let Ok(message) = serde_json::from_slice::<PageMessage>(&bytes) {
            if message.version != 1 || message.request_id.len() < 8 || message.request_id.len() > 80
                || !message.request_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                serde_json::json!({"version":1,"ok":false,"error":"E_SESSION_PROTOCOL"})
            } else {
                match message.operation {
                    PageOperation::SubtitleOptions { url } => match crate::download::subtitles::options(&catalogue, url) {
                        Ok(items) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"subtitles":items}),
                        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    PageOperation::SaveSubtitle { url, language, automatic } => match crate::download::subtitles::save(&catalogue, instance.as_deref(), url, language, automatic) {
                        Ok(format) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"saved_format":format}),
                        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    PageOperation::PinterestCandidates {url} => match crate::control::cli::browser_pinterest_candidates(&catalogue,instance.clone(),url) {
                        Ok(value)=>serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"pinterest_candidates":value}),
                        Err(_)=>serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":"E_PAGE_UNAVAILABLE"}),
                    },
                    PageOperation::QualityOptions {url,capture,cache_context} => match crate::control::cli::browser_quality_options(&catalogue,instance.clone(),url,capture,cache_context) {
                        Ok(options)=>serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"quality_options":options}),
                        Err(code)=>serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    PageOperation::CurrentPageReady {} => match crate::control::cli::browser_current_page_ready(&catalogue,instance.clone()) {
                        Ok(state) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"current_page":state}),
                        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    PageOperation::Appearance {} => match crate::control::cli::browser_appearance(instance.clone()) {
                        Ok(appearance) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"appearance":appearance,"available_quality":["Highest","Balanced","Saver"]}),
                        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    PageOperation::TaskStatus { task_id } => match crate::control::cli::browser_task_status(instance.clone(), task_id) {
                        Ok(task) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"task":task}),
                        Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                    },
                    operation => {
                        let result = match operation {
                            PageOperation::SubmitPinterest { url, item, quality, exact_short_edge } =>
                                crate::download::request::validate_pinterest(&url, &item)
                                    .and_then(|_| crate::download::quality::validate(quality, exact_short_edge, false))
                                    .and_then(|_| crate::control::cli::browser_artifact(instance.clone(), crate::control::Command::SubmitPinterest {url,item,quality,exact_short_edge},message.request_id.clone())),
                            PageOperation::Submit { url, clip, quality,exact_short_edge,work_binding } => crate::control::cli::browser_submit_exact(instance.clone(), url, clip, quality,exact_short_edge, work_binding, message.request_id.clone()),
                            PageOperation::SubmitCurrentPage { submission } => if bytes.len()>crate::download::current_page::MAX_WIRE {Err("E_PAGE_TOO_LARGE".into())}else{crate::control::cli::browser_submit_current_page(instance.clone(),submission,message.request_id.clone())},
                            PageOperation::SubmitCover { url } => crate::control::cli::browser_artifact(instance.clone(), crate::control::Command::SubmitCover { url }, message.request_id.clone()),
                            PageOperation::SubmitAudio { url } => crate::control::cli::browser_artifact(instance.clone(), crate::control::Command::SubmitAudio { url }, message.request_id.clone()),
                            PageOperation::Appearance {} => unreachable!(),
                            PageOperation::TaskStatus { .. } => unreachable!(),
                            PageOperation::CurrentPageReady {} => unreachable!(),
                            PageOperation::QualityOptions {..} | PageOperation::PinterestCandidates {..} => unreachable!(),
                            PageOperation::SubtitleOptions {..} | PageOperation::SaveSubtitle {..} => unreachable!(),
                        };
                        match result {
                            Ok(accepted) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":true,"accepted":accepted}),
                            Err(code) => serde_json::json!({"version":1,"request_id":message.request_id,"ok":false,"error":code}),
                        }
                    }
                }
            }
        } else { match serde_json::from_slice::<Message>(&bytes) {
            Ok(message)
                if message.version == 1
                    && message.request_id.len() <= 80
                    && !message.request_id.is_empty()
                    && message
                        .request_id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
            {
                let ping = matches!(&message.operation, Operation::Ping);
                match Store::new(root).apply(message.operation) {
                    Ok(sites) => {
                        let mut response = serde_json::json!({"version":1, "request_id":message.request_id, "ok":true, "sites":sites});
                        if ping {
                            let sha256 = std::env::current_exe()
                                .ok()
                                .and_then(|p| fs::File::open(p).ok())
                                .and_then(|f| crate::download::runtime::hash(f).ok());
                            response["bridge"] = serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"sha256":sha256,"capabilities":["ping","report_failure","page_submit_v1","clip_v1","precise_clip_v1","cat_appearance_v1","quality_submit_v1","audio_submit_v1","cover_submit_v1","task_status_v1","current_page_video_v1","current_page_ready_v1","xhs_official_v1","official_page_v1","indexed_x_video_v1","pinterest_carousel_v1","quality_options_v1","quality_context_v1","exact_quality_v1","quality_port_v1","subtitles_v1"]});
                        }
                        response
                    }
                    Err(code) => {
                        serde_json::json!({"version":1, "request_id":message.request_id, "ok":false, "error":code})
                    }
                }
            }
            _ => serde_json::json!({"version":1, "ok":false, "error":"E_SESSION_PROTOCOL"}),
        } };
        let bytes = serde_json::to_vec(&response).map_err(|_| storage())?;
        output
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .and_then(|_| output.write_all(&bytes))
            .and_then(|_| output.flush())
            .map_err(|_| "E_SESSION_FRAME")?;
    }
}
pub fn companion() -> Result<PathBuf> {
    let directory = std::env::current_exe()
        .map_err(|_| storage())?
        .parent()
        .ok_or_else(storage)?
        .to_path_buf();
    let name = if cfg!(windows) {
        "ameow-browser-host.exe"
    } else {
        "ameow-browser-host"
    };
    // Windows application updates keep the bridge beside the stable launcher/CLI.
    if directory
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "versions")
    {
        return Ok(directory
            .parent()
            .and_then(Path::parent)
            .ok_or_else(storage)?
            .join(name));
    }
    Ok(directory.join(name))
}
pub fn install(host: &Path) -> Result<PathBuf> {
    let contents = installation_manifest(host)?;
    let directory =
        crate::download::runtime::RuntimeManager::default_root()?.join("browser-bridge");
    super::protection::directory(&directory).map_err(|_| "E_SESSION_REGISTRATION")?;
    let manifest = directory.join(format!("{HOST_NAME}.json"));
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&contents).map_err(|_| "E_SESSION_REGISTRATION")?,
    )
    .map_err(|_| "E_SESSION_REGISTRATION")?;
    register(&manifest).map_err(|_| "E_SESSION_REGISTRATION")?;
    Ok(manifest)
}
pub fn installation_manifest(host: &Path) -> Result<serde_json::Value> {
    let host = host.canonicalize().map_err(|_| "E_SESSION_HOST_MISSING")?;
    let normal = messaging_path(&host)?;
    if !normal.is_file() || normal.canonicalize().map_err(|_| "E_SESSION_HOST_PATH")? != host {
        return Err("E_SESSION_HOST_PATH".into());
    }
    let host = normal;
    probe_host(&host)?;
    Ok(serde_json::json!({
        "name":HOST_NAME, "description":"Ameow site sessions", "path":host,
        "type":"stdio", "allowed_origins":[ORIGIN]
    }))
}
pub fn messaging_path(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let text = path.to_str().ok_or("E_SESSION_HOST_PATH")?;
        // Chromium may launch through cmd.exe, which cannot execute verbatim device paths.
        let normal = if text
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\"))
        {
            PathBuf::from(format!(r"\\{}", &text[8..]))
        } else if let Some(drive) = text.strip_prefix(r"\\?\") {
            if !drive
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
                || drive.as_bytes().get(1..3) != Some(b":\\")
            {
                return Err("E_SESSION_HOST_PATH".into());
            }
            PathBuf::from(drive)
        } else {
            path.to_path_buf()
        };
        if !normal.is_absolute()
            || normal.as_os_str().encode_wide().count() >= 260
            || normal.to_string_lossy().starts_with(r"\\.\")
        {
            return Err("E_SESSION_HOST_PATH".into());
        }
        return Ok(normal);
    }
    #[cfg(not(windows))]
    Ok(path.to_path_buf())
}
fn probe_host(host: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(host);
    command
        .arg(ORIGIN)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|_| "E_SESSION_HOST_START")?;
    let data = serde_json::to_vec(&Message {
        version: 1,
        request_id: "installation-probe".into(),
        operation: Operation::Ping,
    })
    .map_err(|_| storage())?;
    let mut input = child.stdin.take().ok_or("E_SESSION_HOST_PROTOCOL")?;
    input
        .write_all(&(data.len() as u32).to_le_bytes())
        .and_then(|_| input.write_all(&data))
        .map_err(|_| "E_SESSION_HOST_PROTOCOL")?;
    drop(input);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if child
            .try_wait()
            .map_err(|_| "E_SESSION_HOST_PROTOCOL")?
            .is_some()
        {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("E_SESSION_HOST_TIMEOUT".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let output = child
        .wait_with_output()
        .map_err(|_| "E_SESSION_HOST_PROTOCOL")?;
    if !output.status.success() || output.stdout.len() < 4 || output.stdout.len() > MAX_MESSAGE {
        return Err("E_SESSION_HOST_PROTOCOL".into());
    }
    let length = u32::from_le_bytes(output.stdout[..4].try_into().unwrap()) as usize;
    let reply: serde_json::Value =
        serde_json::from_slice(&output.stdout[4..]).map_err(|_| "E_SESSION_HOST_PROTOCOL")?;
    let capabilities = reply["bridge"]["capabilities"].as_array();
    if length != output.stdout.len() - 4
        || reply["version"] != 1
        || reply["ok"] != true
        || reply["request_id"] != "installation-probe"
        || !reply["sites"].is_array()
        || !capabilities.is_some_and(|v| {
            v.iter().any(|s| s == "ping") && v.iter().any(|s| s == "report_failure")
        })
    {
        return Err("E_SESSION_HOST_PROTOCOL".into());
    }
    Ok(())
}
pub fn extension_directory() -> Result<PathBuf> {
    let host = companion()?;
    let parent = host.parent().ok_or_else(storage)?;
    let sibling = parent.join("browser-extension");
    if sibling.join("manifest.json").is_file() {
        return Ok(sibling);
    }
    #[cfg(target_os = "macos")]
    {
        let resources = parent
            .parent()
            .ok_or_else(storage)?
            .join("Resources/browser-extension");
        if resources.join("manifest.json").is_file() {
            return Ok(resources);
        }
    }
    #[cfg(debug_assertions)]
    {
        let development = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("browser-extension/dist");
        if development.join("manifest.json").is_file() {
            return Ok(development);
        }
    }
    Err("E_SESSION_HOST_MISSING".into())
}
pub fn refresh_registration(data_root: &Path) -> Result<()> {
    let default = crate::download::runtime::RuntimeManager::default_root()?;
    if data_root == default
        && default
            .join("browser-bridge")
            .join(format!("{HOST_NAME}.json"))
            .is_file()
    {
        install(&companion()?)?;
    }
    Ok(())
}
#[cfg(windows)]
fn register(manifest: &Path) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::System::Registry::*;
    let value: Vec<_> = manifest.as_os_str().encode_wide().chain(Some(0)).collect();
    for browser in [r"Microsoft\Edge", r"Google\Chrome", "Chromium"] {
        let name: Vec<_> = format!(r"Software\{browser}\NativeMessagingHosts\{HOST_NAME}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut key = ptr::null_mut();
        unsafe {
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                name.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_SET_VALUE,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
            ) != 0
            {
                return Err(storage());
            }
            let result = RegSetValueExW(
                key,
                ptr::null(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            );
            RegCloseKey(key);
            if result != 0 {
                return Err(storage());
            }
        }
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn register(manifest: &Path) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or_else(storage)?);
    for browser in ["Microsoft Edge", "Google/Chrome", "Chromium"] {
        let directory = home
            .join("Library/Application Support")
            .join(browser)
            .join("NativeMessagingHosts");
        fs::create_dir_all(&directory).map_err(|_| storage())?;
        fs::copy(manifest, directory.join(format!("{HOST_NAME}.json"))).map_err(|_| storage())?;
    }
    Ok(())
}

#[cfg(test)]
mod extension_identity_tests {
    use super::*;
    fn exchange(root: &Path, files: &Path, identity: serde_json::Value) -> serde_json::Value {
        let value = serde_json::json!({"version":1,"request_id":"loaded-code-check","operation":{
            "operation":"report_extension_identity","source_id":"1".repeat(32),"identity":identity}});
        let bytes = serde_json::to_vec(&value).unwrap();
        let mut frame = (bytes.len() as u32).to_le_bytes().to_vec(); frame.extend(bytes);
        let mut output = Vec::new();
        serve_with_identity_directory(&mut frame.as_slice(), &mut output, root, None, || Ok(files.to_path_buf())).unwrap();
        assert_eq!(u32::from_le_bytes(output[..4].try_into().unwrap()) as usize, output.len()-4);
        serde_json::from_slice(&output[4..]).unwrap()
    }
    #[test]
    fn framed_loaded_identity_is_separate_from_available_files_and_sessions() {
        let root = tempfile::tempdir().unwrap();
        let files = root.path().join("files"); fs::create_dir(&files).unwrap();
        let available = serde_json::json!({"version":"0.5.2","extensionId":EXTENSION_ID,"sourceSha256":"b".repeat(64),"capabilities":["session_sync_v1"]});
        fs::write(files.join("build.json"), serde_json::to_vec(&available).unwrap()).unwrap();
        fs::write(files.join("manifest.json"), br#"{"manifest_version":3,"version":"0.5.2","background":{"service_worker":"background.js"}}"#).unwrap();
        fs::write(files.join("background.js"), b"// actual fixture code").unwrap();
        let mut loaded = available.clone(); loaded["sourceSha256"] = "a".repeat(64).into();
        assert_eq!(exchange(root.path(), &files, loaded)["ok"], true);
        assert!(super::super::extension::snapshot(root.path(), &files).unwrap().pending);
        assert!(Store::new(root.path()).list().unwrap().is_empty());
        assert_eq!(exchange(root.path(), &files, available)["ok"], true);
        assert!(!super::super::extension::snapshot(root.path(), &files).unwrap().pending);
    }
    #[test]
    fn identity_payload_cannot_smuggle_private_fields_or_invent_a_connection() {
        let root = tempfile::tempdir().unwrap();
        let identity = serde_json::json!({"version":"0.5.2","extensionId":EXTENSION_ID,"sourceSha256":"a".repeat(64),"url":"https://private.invalid/secret"});
        let reply = exchange(root.path(), root.path(), identity);
        assert_eq!(reply["ok"], false);
        assert!(!reply.to_string().contains("private"));
        assert!(!root.path().join("extension-update").exists());
    }
}
