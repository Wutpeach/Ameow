use super::*;
use crate::download::{
    diagnostics::EngineStage,
    encoding::EncodingPreference,
    network::{Route, test_support},
    request::{DownloadIntent, Quality},
    runtime::{RuntimeLease, RuntimeManager},
};
use std::net::IpAddr;

const URL: &str = "https://route-dns.invalid/video";
const PROXY: &str = "http://127.0.0.1:7897";

#[derive(Clone, Copy)]
enum Adapter { Video, Inspect }
struct Run {
    result: Result<(), Failure>,
    resolve: Vec<String>,
    transfer: Vec<String>,
    invocations: Vec<String>,
    policy: test_support::Policy,
}
struct Harness {
    root: tempfile::TempDir,
    lease: Arc<RuntimeLease>,
    requirements: TrustedRuntimeRequirements,
}
pub(in crate::download) fn dispatch_fixture() -> Result<(tempfile::TempDir, Arc<RuntimeLease>), String> {
    let fixture = Harness::new()?;
    Ok((fixture.root, fixture.lease))
}
#[test]
fn official_capsules_share_query_and_transfer_without_extractor() -> Result<(), String> {
    use crate::download::{current_page::{CurrentPageContext, CaptureWire, WorkSite}, adapters::automatic::AutomaticAdapter};
    use serde_json::json;
    let h=Harness::new()?;
    let note="68614ad6000000000b01f1a4";
    for (site,id,path,body) in [
        (WorkSite::Xiaohongshu,note,"www.xiaohongshu.com/explore/68614ad6000000000b01f1a4",json!({"note":{"noteDetailMap":{(note):{"note":{"noteId":note,"type":"video","video":{}}}}}})),
        (WorkSite::Weibo,"5320626952996110","weibo.com/123456/R8EBhczqm",json!({"idstr":"5320626952996110","page_info":{"media_info":{}}})),
        (WorkSite::Douyin,"7000000000000000001","www.douyin.com/video/7000000000000000001",json!({"aweme_detail":{"aweme_id":"7000000000000000001","video":{}}})),
    ] {
    let url=format!("https://{path}?source=PRIVATE_FIXTURE");
    let (canonical,page)=CurrentPageContext::validate(CaptureWire { site,work_id:id.into(),tab_id:1,
        document_id:"doc".into(),page_epoch:1,url:url.clone(),document_url:url,body:body.to_string() })?;
    let _route=test_support::managed_fixture(vec![canonical.clone()],PROXY.into());
    let work=tempfile::tempdir_in(h.root.path()).unwrap();
    let metadata=serde_json::json!({"id":id,"extractor_key":site.extractor(),"ext":"mp4","protocol":"https","filesize":999,
        "width":1280,"height":720,"vcodec":"avc1","acodec":"aac","_ameow_output":{"compatible_mp4":true,"video_codec":"h264","width":1280,"height":720,"audio_channels":[2]}});
    fs::write(work.path().join("owned-note.json"),metadata.to_string()).unwrap();
    let context=ExecutionContext { extractor:None,current_page:Some(&page),bandwidth:None,connections_per_task:4,
        media_observations:&Default::default(),authentication:None,workspace:work.path(),lease:&h.lease,requirements:&h.requirements,
        control:&Default::default(),observer:Arc::new(|_|{}),admission:Arc::new(|_|Ok(())),events:Arc::new(|_|{}) };
    let request=ExecutionRequest {accepted:Accepted::new(DownloadIntent {encoding:EncodingPreference::Cpu,clip:None,url:canonical,
        quality:Quality::Balanced,output_dir:work.path().into()})?,resume:None};
    let (summary,_) = quality_options(&request.accepted,&context)?;
    assert_eq!(summary.levels[0].short_edge,720);
    AutomaticAdapter::new(h.requirements.clone()).execute(&request,&context).map_err(|f|format!("{} {}",f.stage,f.code))?;
    for phase in ["resolve","transfer"] {
        for suffix in ["argv.json","stdout.log","stderr.log"] {
            assert!(!fs::read_to_string(work.path().join(format!("{phase}-{suffix}"))).unwrap().contains("PRIVATE_FIXTURE"));
        }
    }
    assert!(!work.path().join(RESOLVED_FILE).exists());
    assert!(page.official_input().is_err());
    assert_eq!(fs::read_to_string(work.path().join("calls.txt")).unwrap(),"resolve\nresolve\ntransfer\n");
    }
    Ok(())
}
#[test]
fn settled_douyin_gap_reports_the_component_failure_in_the_original_attempt() -> Result<(), String> {
    use crate::download::adapters::automatic::AutomaticAdapter;
    let h = Harness::new()?;
    let root = tempfile::tempdir().unwrap();
    let manager = RuntimeManager::new(root.path().into());
    let work = tempfile::tempdir_in(h.root.path()).unwrap();
    let request = ExecutionRequest { accepted: Accepted::new(DownloadIntent {
        encoding: EncodingPreference::Cpu, clip: None, quality: Quality::Balanced,
        url: "https://www.douyin.com/jingxuan?modal_id=7722326767524023579".into(),
        output_dir: work.path().into(),
    })?, resume: None };
    let _route = test_support::managed_fixture(vec![request.accepted.intent.url.clone()], PROXY.into());
    fs::create_dir(root.path().join("extractor-v1")).unwrap();
    fs::write(root.path().join("extractor-v1/selection.json"), b"invalid").unwrap();
    let context = ExecutionContext { extractor: Some(&manager), current_page: None, bandwidth: None,
        connections_per_task: 1, media_observations: &Default::default(), authentication: None,
        workspace: work.path(), lease: &h.lease, requirements: &h.requirements,
        control: &Default::default(), observer: Arc::new(|_| {}),
        admission: Arc::new(|_| panic!("no work was admitted")), events: Arc::new(|_| {}) };
    let failure = AutomaticAdapter::new(h.requirements.clone()).execute(&request, &context).err().unwrap();
    assert_eq!(failure.code, "E_EXTRACTOR_IDENTITY");
    assert_eq!(failure.stage, "runtime");
    assert!(failure.suggestion.contains("Components"));
    Ok(())
}

impl Harness {
    fn new() -> Result<Self, String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = root.path().join("fixture.rs");
        let fixture = root.path().join("fixture.exe");
        fs::write(&source, r##"
            use std::io::Write;
            fn main() {
                let args: Vec<String> = std::env::args().skip(1).collect();
                if args.iter().any(|arg| arg=="--enable-file-urls" || arg=="--load-info-json") && std::env::current_exe().unwrap().with_file_name("managed-real-ytdlp.txt").is_file() {
                    let file=std::env::current_exe().unwrap().with_file_name("managed-real-ytdlp.txt");
                    let path=std::fs::read_to_string(file).unwrap();
                    let status=std::process::Command::new(path.trim()).args(&args).status().unwrap();
                    std::process::exit(status.code().unwrap_or(1));
                }
                if std::path::Path::new("owned-note.json").is_file() && args.windows(2).any(|a| a == ["--batch-file", "-"] || a == ["--load-info-json", "-"]) {
                    let input=std::io::read_to_string(std::io::stdin()).unwrap();
                    if args.iter().any(|a| a == "--batch-file") {
                        assert!(input.ends_with("?source=PRIVATE_FIXTURE\n"));
                        writeln!(std::fs::OpenOptions::new().create(true).append(true).open("calls.txt").unwrap(),"resolve").unwrap();
                        println!("{}",std::fs::read_to_string("owned-note.json").unwrap());
                    } else {
                        assert!(input.contains("extractor_key") && !input.contains("PRIVATE_FIXTURE"));
                        writeln!(std::fs::OpenOptions::new().create(true).append(true).open("calls.txt").unwrap(),"transfer").unwrap();
                        assert!(!args.iter().any(|a|a=="--downloader"));
                        std::fs::write("selection.txt",format!("AMEOW_SELECTION={input}\n")).unwrap();
                        std::fs::write("media.info.json",input).unwrap();
                        std::fs::write("media.mp4",b"fixture").unwrap();
                        std::fs::write("final-object.txt",format!("AMEOW_FINAL={:?}",std::env::current_dir().unwrap().join("media.mp4"))).unwrap();
                    }
                    return;
                }
                // Synthetic resolve only. Transfer always invokes the pinned yt-dlp above.
                let batch;
                let target=if args.windows(2).any(|a| a == ["--batch-file", "-"]) {
                    batch=std::io::read_to_string(std::io::stdin()).unwrap(); Some(batch.trim())
                } else { args.last().map(String::as_str) };
                if target == Some("https://www.douyin.com/video/7722326767524023579") {
                    eprintln!("ERROR: [Douyin] 7722326767524023579: Fresh cookies (not necessarily logged in) are needed");
                    std::process::exit(1);
                }
                if target.is_some_and(|url|matches!(url,
                    "http://comparison.example.org/video" |
                    "https://www.douyin.com/video/7000000000000000001" |
                    "https://m.weibo.cn/status/5381083499861662" |
                    "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4"))
                    && std::env::current_exe().unwrap().with_file_name("managed-map.json").is_file() {
                    print!("{}",std::fs::read_to_string(std::env::current_exe().unwrap().with_file_name("managed-map.json")).unwrap());
                    return;
                }
                if let Some(url)=target.filter(|url|url.starts_with("http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4")) {
                    let code=if url.ends_with("unknown"){ "unknown" }else{ "unsupported" };
                    let log=std::env::current_exe().unwrap().with_file_name("managed-resolve.txt");
                    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap(),"{code}").unwrap();
                    if code=="unsupported"{eprintln!("ERROR: Unsupported URL: {url}");}else{eprintln!("ERROR: unresolved generic extraction failure");}
                    std::process::exit(1);
                }

                if let Some(url) = target.filter(|url| url.starts_with("https://weibo.com/1234567890/")) {
                    let log = std::env::current_exe().unwrap().with_file_name("dispatch.txt");
                    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap(),"yt-dlp").unwrap();
                    eprintln!("ERROR: Unsupported URL: {url}");
                    std::process::exit(1);
                }
                let resolving = args.iter().any(|arg| arg == "--dump-single-json");
                let phase = if resolving { "resolve" } else { "transfer" };
                std::fs::write(format!("{phase}-args.txt"), args.join("\n")).unwrap();
                writeln!(std::fs::OpenOptions::new().create(true).append(true).open("invocations.txt").unwrap(), "{phase}").unwrap();
                if !resolving || std::path::Path::new("resolve-failure").exists() {
                    eprintln!("ERROR: HTTP Error 502: Bad Gateway");
                    std::process::exit(1);
                }
                println!("{}",r#"{"id":"one","extractor_key":"Generic","title":"Synthetic"}"#);

            }
        "##).map_err(|e| e.to_string())?;
        let compiler = std::env::var_os("RUSTC").map(PathBuf::from).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(".cargo/bin/rustc.exe")
        });
        let output = std::process::Command::new(compiler).args(["--edition=2024", "-o"])
            .arg(&fixture).arg(&source).output().map_err(|e| e.to_string())?;
        if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).into_owned()); }
        let control = process_supervisor::Control::default();
        let mut lease = RuntimeManager::new(root.path().join("runtime")).prepare(
            &TrustedRuntimeRequirements::empty(), &control, Arc::new(|_| {}), |_| {},
        )?;
        for name in ["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe", "aria2c.exe"] {
            Arc::get_mut(&mut lease).unwrap().files.insert(name.into(), fixture.clone());
        }
        let requirements = TrustedRuntimeRequirements::compiled(&[
            ("yt-dlp.exe", &["--version"]),
            ("ffmpeg.exe", &["-version"]), ("ffprobe.exe", &["-version"]),
        ], &[]);
        Ok(Self { root, lease, requirements })
    }
    fn run(&self, adapter: Adapter, routes: Vec<Result<Route, String>>, addresses: Result<Vec<IpAddr>, String>, fail_resolve: bool) -> Run {
        let work = tempfile::tempdir_in(self.root.path()).unwrap();
        if fail_resolve { fs::write(work.path().join("resolve-failure"), b"").unwrap(); }
        let control = process_supervisor::Control::default();
        let context = ExecutionContext { extractor: None, current_page: None, bandwidth: None, connections_per_task: 4, media_observations: &Default::default(), authentication: None,
            workspace: work.path(), lease: &self.lease, requirements: &self.requirements, control: &control,
            observer: Arc::new(|_| {}), admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}) };
        let request = ExecutionRequest { accepted: Accepted::new(DownloadIntent {
            encoding: EncodingPreference::Cpu, clip: None, url: URL.into(), quality: Quality::Balanced,
            output_dir: work.path().into(),
        }).unwrap(), resume: None };
        let (result, policy) = test_support::with_policy(routes, addresses, || match adapter {
            Adapter::Video => YtDlpAdapter::new(self.requirements.clone()).execute(&request, &context).map(|_| ()),
            Adapter::Inspect => YtDlpAdapter::new(self.requirements.clone()).inspect(&request, &context).map(|_| ()),

        });
        let lines = |name| fs::read_to_string(work.path().join(name)).unwrap_or_default().lines().map(str::to_owned).collect();
        Run { result, policy, resolve: lines("resolve-args.txt"), transfer: lines("transfer-args.txt"), invocations: lines("invocations.txt") }
    }
}
fn lookup_failure() -> Result<Vec<IpAddr>, String> { Err("E_NETWORK_TEMPORARY: destination lookup failed".into()) }
fn proxy() -> Result<Route, String> { Ok(Route::Proxy(PROXY.into())) }
fn assert_proxy(args: &[String], expected: &str) {
    assert!(args.windows(2).any(|pair| pair[0] == "--proxy" && pair[1] == expected), "{args:?}");
}
fn assert_transfer(run: &Run, adapter: Adapter, resolve_proxy: &str, transfer_proxy: &str) {
    assert_eq!(run.invocations, ["resolve", "transfer"]);
    assert_proxy(&run.resolve, resolve_proxy);
    assert_proxy(&run.transfer, transfer_proxy);
    let failure = run.result.as_ref().unwrap_err();
    assert_eq!(failure.engine.as_ref().unwrap().stage, Some(EngineStage::Transfer));
    if matches!(adapter, Adapter::Video) {
        assert!(aria2::configured(&run.transfer));
        assert!(run.transfer.iter().any(|arg| arg == "AmeowAria2:when=before_dl"));
    }
}

#[test]
fn f9_real_adapter_routes_drive_guards_and_engine_arguments() -> Result<(), String> {
    let harness = Harness::new()?;
    for adapter in [Adapter::Video] {
        let run = harness.run(adapter, vec![proxy(), proxy()], lookup_failure(), false);
        assert_transfer(&run, adapter, PROXY, PROXY);
        assert!(run.policy.lookups.is_empty());
        assert_eq!(run.policy.origins, [URL, URL]);

        let run = harness.run(adapter, vec![proxy(), proxy()], Ok(vec!["127.0.0.1".parse().unwrap()]), false);
        assert_transfer(&run, adapter, PROXY, PROXY);
        assert!(run.policy.lookups.is_empty());

        let run = harness.run(adapter, vec![Ok(Route::Direct), Ok(Route::Direct)], Ok(vec!["8.8.8.8".parse().unwrap()]), false);
        assert_transfer(&run, adapter, "", "");
        assert_eq!(run.policy.lookups, ["route-dns.invalid", "route-dns.invalid"]);
    }
    let run = harness.run(Adapter::Inspect, vec![proxy()], lookup_failure(), false);
    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.invocations, ["resolve"]);
    assert_proxy(&run.resolve, PROXY);
    assert!(run.policy.lookups.is_empty());

    for adapter in [Adapter::Video, Adapter::Inspect] {
        for addresses in [lookup_failure(), Ok(vec![]), Ok(vec!["127.0.0.1".parse().unwrap()]),
            Ok(vec!["8.8.8.8".parse().unwrap(), "192.168.1.1".parse().unwrap()])] {
            let expected = if addresses.is_err() { "E_NETWORK_TEMPORARY" } else { "E_URL_UNSAFE" };
            let run = harness.run(adapter, vec![Ok(Route::Direct)], addresses, false);
            assert_eq!(run.result.unwrap_err().code, expected);
            assert!(run.invocations.is_empty());
            assert_eq!(run.policy.lookups, ["route-dns.invalid"]);
        }
        let run = harness.run(adapter, vec![proxy()], lookup_failure(), true);
        assert_eq!(run.invocations, ["resolve"]);
        assert!(run.transfer.is_empty());
        assert_proxy(&run.resolve, PROXY);
        assert_eq!(run.result.unwrap_err().engine.unwrap().stage, Some(EngineStage::Resolve));
        assert!(run.policy.lookups.is_empty());
        assert_eq!(run.policy.origins, [URL]);

        let run = harness.run(adapter, vec![Err("Automatic/PAC route unsupported; no fallback".into())], lookup_failure(), false);
        let failure = run.result.unwrap_err();
        assert_eq!(failure.code, "E_ROUTE_UNSUPPORTED");
        assert_eq!(failure.stage, "resolve");
        assert!(failure.engine.is_none());
        assert!(run.invocations.is_empty());
        assert!(run.policy.lookups.is_empty());
    }
    let run = harness.run(Adapter::Inspect, vec![Ok(Route::Direct)], Ok(vec!["8.8.8.8".parse().unwrap()]), false);
    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(run.invocations, ["resolve"]);
    assert_proxy(&run.resolve, "");
    assert_eq!(run.policy.lookups, ["route-dns.invalid"]);
    let run = harness.run(Adapter::Video, vec![proxy(), Ok(Route::Direct)], lookup_failure(), false);
    let failure = run.result.unwrap_err();
    assert_eq!(failure.code, "E_ROUTE_UNSUPPORTED");
    assert_eq!(failure.stage, "resolve");
    assert_eq!(failure.engine.unwrap().stage, Some(EngineStage::Resolve));
    assert_eq!(run.invocations, ["resolve"]);
    assert!(run.policy.lookups.is_empty());

    Ok(())
}
