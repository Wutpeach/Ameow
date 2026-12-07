use super::*;
use crate::download::{
    adapters::gallery_dl::GalleryDlAdapter,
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
enum Adapter { Video, Inspect, Gallery }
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
impl Harness {
    fn new() -> Result<Self, String> {
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = root.path().join("fixture.rs");
        let fixture = root.path().join("fixture.exe");
        fs::write(&source, r##"
            use std::io::Write;
            fn main() {
                let args: Vec<String> = std::env::args().skip(1).collect();
                let gallery = args.iter().any(|arg| arg == "--resolve-json");
                let resolving = gallery || args.iter().any(|arg| arg == "--dump-single-json");
                let phase = if resolving { "resolve" } else { "transfer" };
                std::fs::write(format!("{phase}-args.txt"), args.join("\n")).unwrap();
                writeln!(std::fs::OpenOptions::new().create(true).append(true).open("invocations.txt").unwrap(), "{phase}").unwrap();
                if !resolving || std::path::Path::new("resolve-failure").exists() {
                    eprintln!("ERROR: HTTP Error 502: Bad Gateway");
                    std::process::exit(1);
                }
                println!("{}", if gallery {
                    r#"[[3,"opaque:media",{"filename":"one"}]]"#
                } else {
                    r#"{"id":"one","extractor_key":"Generic","title":"Synthetic"}"#
                });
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
        for name in ["yt-dlp.exe", "gallery-dl.exe", "ffmpeg.exe", "ffprobe.exe", "aria2c.exe"] {
            Arc::get_mut(&mut lease).unwrap().files.insert(name.into(), fixture.clone());
        }
        let requirements = TrustedRuntimeRequirements::compiled(&[
            ("yt-dlp.exe", &["--version"]), ("gallery-dl.exe", &["--version"]),
            ("ffmpeg.exe", &["-version"]), ("ffprobe.exe", &["-version"]),
        ], &[]);
        Ok(Self { root, lease, requirements })
    }
    fn run(&self, adapter: Adapter, routes: Vec<Result<Route, String>>, addresses: Result<Vec<IpAddr>, String>, fail_resolve: bool) -> Run {
        let work = tempfile::tempdir_in(self.root.path()).unwrap();
        if fail_resolve { fs::write(work.path().join("resolve-failure"), b"").unwrap(); }
        let control = process_supervisor::Control::default();
        let context = ExecutionContext { bandwidth: None, connections_per_task: 4, media_observations: &Default::default(), authentication: None,
            workspace: work.path(), lease: &self.lease, requirements: &self.requirements, control: &control,
            observer: Arc::new(|_| {}), admission: Arc::new(|_| Ok(())), events: Arc::new(|_| {}) };
        let request = ExecutionRequest { accepted: Accepted::new(DownloadIntent {
            encoding: EncodingPreference::Cpu, clip: None, url: URL.into(), quality: Quality::Balanced,
            output_dir: work.path().into(),
        }).unwrap(), resume: None };
        let (result, policy) = test_support::with_policy(routes, addresses, || match adapter {
            Adapter::Video => YtDlpAdapter::new(self.requirements.clone()).execute(&request, &context).map(|_| ()),
            Adapter::Inspect => YtDlpAdapter::new(self.requirements.clone()).inspect(&request, &context).map(|_| ()),
            Adapter::Gallery => GalleryDlAdapter::new(self.requirements.clone()).execute(&request, &context).map(|_| ()),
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
    for adapter in [Adapter::Video, Adapter::Gallery] {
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

    for adapter in [Adapter::Video, Adapter::Inspect, Adapter::Gallery] {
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

    let second_proxy = "http://127.0.0.1:7898";
    let run = harness.run(Adapter::Gallery, vec![proxy(), Ok(Route::Proxy(second_proxy.into()))], lookup_failure(), false);
    assert_transfer(&run, Adapter::Gallery, PROXY, second_proxy);
    assert!(run.policy.lookups.is_empty());
    let run = harness.run(Adapter::Gallery, vec![proxy(), Ok(Route::Direct)], Ok(vec!["127.0.0.1".parse().unwrap()]), false);
    assert_eq!(run.result.unwrap_err().code, "E_URL_UNSAFE");
    assert_eq!(run.invocations, ["resolve"]);
    assert_eq!(run.policy.lookups, ["route-dns.invalid"]);
    Ok(())
}
