use super::*;
use crate::download::{
    bandwidth::Bandwidth,
    media_observation::Observations,
    runtime::{RuntimeLease, RuntimeManager, TrustedRuntimeRequirements},
};
use std::io::Write;
use std::{
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
};

const MEDIA: &[u8] = b"\0\0\0\x18ftypisomowned-progressive-fixture";
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
fn head(stream: &mut impl Read) -> Vec<u8> {
    let mut out = Vec::new();
    while !out.ends_with(b"\r\n\r\n") && out.len() < 8192 {
        let mut b = [0];
        if stream.read(&mut b).unwrap_or(0) == 0 {
            break;
        }
        out.push(b[0]);
    }
    out
}
fn server<T: Send + 'static>(
    serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (SocketAddr, thread::JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let owner = thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    socket.set_nonblocking(false).unwrap();
                    socket
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    socket
                        .set_write_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    return serve(socket);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < until => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("fixture accept: {e}"),
            }
        }
    });
    (address, owner)
}
fn response(body: &[u8]) -> Vec<u8> {
    let mut bytes=format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).into_bytes();
    bytes.extend(body);
    bytes
}
struct Env {
    root: tempfile::TempDir,
    control: Control,
    requirements: TrustedRuntimeRequirements,
    lease: Arc<RuntimeLease>,
    observations: Observations,
    bandwidth: Option<Arc<Bandwidth>>,
}
impl Env {
    fn new(limit: Option<u64>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let control = Control::default();
        let requirements = TrustedRuntimeRequirements::empty();
        let lease = RuntimeManager::new(root.path().join("runtime"))
            .prepare(&requirements, &control, Arc::new(|_| {}), |_| {})
            .unwrap();
        Self {
            root,
            control,
            requirements,
            lease,
            observations: Observations::default(),
            bandwidth: limit.map(|n| Bandwidth::new(Some(n))),
        }
    }
    fn context(&self) -> ExecutionContext<'_> {
        ExecutionContext {
            extractor: None,
            current_page: None,
            bandwidth: self.bandwidth.as_ref().map(|b| (b, 1)),
            connections_per_task: 4,
            media_observations: &self.observations,
            authentication: None,
            workspace: self.root.path(),
            lease: &self.lease,
            requirements: &self.requirements,
            control: &self.control,
            observer: Arc::new(|_| {}),
            admission: Arc::new(|_| Ok(())),
            events: Arc::new(|_| {}),
        }
    }
}
#[test]
fn current_page_public_url_and_platform_proxy_suffix_boundaries() {
    for text in [
        "http://127.0.0.1/media",
        "http://10.0.0.1/media",
        "http://host.local/media",
        "http://host.internal/media",
        "https://media.example.com/x#fragment",
        "https://user:pass@media.example.com/x",
    ] {
        assert!(public_url(text).is_err());
    }
    for (host, site, valid) in [
        ("v1.douyinvod.com", WorkSite::Douyin, true),
        ("v1.douyinvod.com.evil.invalid", WorkSite::Douyin, false),
        ("evildouyinvod.com", WorkSite::Douyin, false),
        ("sns-video.xhscdn.com", WorkSite::Xiaohongshu, true),
        ("f.video.weibocdn.com", WorkSite::Weibo, true),
        ("video.sinaimg.cn", WorkSite::Weibo, true),
        ("media.example.com", WorkSite::Douyin, false),
    ] {
        assert_eq!(
            proxy_media_host(&Url::parse(&format!("https://{host}/media")).unwrap(), site),
            valid
        );
    }
    for bad in [
        "127.0.0.1",
        "10.0.0.1",
        "100.64.0.1",
        "::1",
        "::ffff:192.168.1.1",
        "2001:db8::1",
    ] {
        assert!(validate_addresses(&["8.8.8.8".parse().unwrap(), bad.parse().unwrap()]).is_err());
    }
}
#[test]
fn current_page_direct_connector_uses_explicit_pin_and_original_host() {
    let (address, owner) = server(|mut socket| {
        let request = head(&mut socket);
        socket.write_all(&response(MEDIA)).unwrap();
        request
    });
    assert!(validate_addresses(&[address.ip()]).is_err());
    let url = Url::parse(&format!(
        "http://never-resolves.invalid:{}/media",
        address.port()
    ))
    .unwrap();
    runtime().block_on(async {
        let client = client_builder(&url, &Route::Direct, &[address])
            .unwrap()
            .build()
            .unwrap();
        let response = client.get(url).send().await.unwrap();
        assert_eq!(response.bytes().await.unwrap().as_ref(), MEDIA);
    });
    assert!(
        String::from_utf8(owner.join().unwrap())
            .unwrap()
            .to_ascii_lowercase()
            .contains("host: never-resolves.invalid:")
    );
}
#[test]
fn current_page_standard_connect_tls_keeps_original_hostname_verification() {
    let cert = include_bytes!("../test-assets/proxy-test-cert.der");
    let key = include_bytes!("../test-assets/proxy-test-key.der");
    for (name, valid) in [("localhost", true), ("wrong.invalid", false)] {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(cert.to_vec())],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.to_vec()).into(),
        )
        .unwrap();
        let (address, owner) = server(move |mut socket| {
            let connect = head(&mut socket);
            socket
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .unwrap();
            let mut tls = rustls::StreamOwned::new(
                rustls::ServerConnection::new(Arc::new(config)).unwrap(),
                socket,
            );
            let request = head(&mut tls);
            let sni = tls.conn.server_name().map(str::to_owned);
            if !request.is_empty() {
                let _ = tls.write_all(&response(MEDIA));
                let _ = tls.flush();
            }
            (connect, request, sni)
        });
        let url = Url::parse(&format!("https://{name}/media")).unwrap();
        let result = runtime().block_on(async {
            let client = client_builder(&url, &Route::Proxy(format!("http://{address}")), &[])
                .unwrap()
                .add_root_certificate(reqwest::Certificate::from_der(cert).unwrap())
                .build()
                .unwrap();
            waiting(
                client.get(url).send(),
                &Control::default(),
                Duration::from_secs(3),
            )
            .await
        });
        let (connect, request, sni) = owner.join().unwrap();
        assert_eq!(result.is_ok(), valid);
        let connect = String::from_utf8(connect).unwrap().to_ascii_lowercase();
        assert!(connect.starts_with(&format!("connect {name}:443")));
        assert!(!connect.contains("authorization:"));
        if valid {
            assert_eq!(sni.as_deref(), Some(name));
            assert!(
                String::from_utf8(request)
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains("host: localhost")
            );
        } else {
            assert!(request.is_empty());
        }
    }
}
#[test]
fn current_page_local_mp4_external_references_are_rejected() {
    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = ((data.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(data);
        out
    }
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("media.mp4");
    for (flags, valid) in [(1u32, true), (0u32, false)] {
        let mut dref = vec![0; 4];
        dref.extend(1u32.to_be_bytes());
        dref.extend(atom(b"url ", &flags.to_be_bytes()));
        let mut data = atom(b"ftyp", b"isom");
        data.extend(atom(
            b"moov",
            &atom(
                b"trak",
                &atom(
                    b"mdia",
                    &atom(b"minf", &atom(b"dinf", &atom(b"dref", &dref))),
                ),
            ),
        ));
        data.extend(atom(b"mdat", b"owned"));
        std::fs::write(&path, data).unwrap();
        assert_eq!(validate_local_mp4(&path).is_ok(), valid);
    }
}
#[test]
fn slow_document_dns_joins_without_cancelling_or_suppressing_backup() {
    use crate::download::adapters::current_page::try_candidates;
    use std::sync::atomic::{AtomicBool, Ordering};
    let env = Env::new(None);
    let settled = Arc::new(AtomicBool::new(false));
    let done = settled.clone();
    let values = [
        serde_json::json!({"url":"http://slow.example.com/first"}),
        serde_json::json!({"url":"http://v1.douyinvod.com/backup"}),
    ];
    let mut cause = None;
    let mut attempts = 0;
    let result = try_candidates(&[&values[0], &values[1]], &mut cause, |index, value| {
        attempts += 1;
        if index == 0 {
            let done = done.clone();
            let result = resolve_owned(&env.context(), Duration::from_millis(5), move || {
                thread::sleep(Duration::from_millis(40));
                done.store(true, Ordering::Release);
                Ok(vec!["8.8.8.8:80".parse().unwrap()])
            });
            assert!(settled.load(Ordering::Acquire));
            assert!(!env.control.is_cancelled());
            result.map(|_| 0)
        } else {
            public_url(value["url"].as_str().unwrap()).map(|_| 1)
        }
    })
    .unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(result, 1);
    assert!(!env.control.is_cancelled());
}
#[test]
fn current_page_real_cancel_or_stop_waits_for_dns_owner_and_never_runs_backup() {
    use crate::download::adapters::current_page::try_candidates;
    use std::sync::atomic::{AtomicBool, Ordering};
    for _origin in ["cancel", "stop"] {
        let env = Env::new(None);
        let settled = Arc::new(AtomicBool::new(false));
        let done = settled.clone();
        let held = Arc::new(AtomicBool::new(false));
        let observed = held.clone();
        let settling = settled.clone();
        let mut context = env.context();
        context.observer = Arc::new(move |event| {
            if matches!(event, ProcessObservation::Held(_)) && !settling.load(Ordering::Acquire) {
                observed.store(true, Ordering::Release);
            }
        });
        let control = env.control.clone();
        let cancel = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            control.cancel();
        });
        let value = serde_json::json!({"id":"only"});
        let mut cause = None;
        let mut attempts = 0;
        let result = try_candidates(&[&value, &value], &mut cause, |_, _| {
            attempts += 1;
            let done = done.clone();
            resolve_owned(&context, Duration::from_millis(5), move || {
                thread::sleep(Duration::from_millis(50));
                done.store(true, Ordering::Release);
                Ok(vec!["8.8.8.8:80".parse().unwrap()])
            })
        });
        cancel.join().unwrap();
        assert_eq!(result.unwrap_err(), "E_CANCELLED");
        assert_eq!(attempts, 1);
        assert!(settled.load(Ordering::Acquire));
        assert!(held.load(Ordering::Acquire));
    }
}
