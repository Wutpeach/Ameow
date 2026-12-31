use super::*;
use crate::download::work_identity::WorkSite;
use std::sync::atomic::AtomicUsize;

struct Server {
    address: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
    first_request: Arc<Mutex<Option<Instant>>>,
    peak: Arc<AtomicUsize>,
}
impl Server {
    fn start(bytes: usize) -> Self {
        Self::with_gate(bytes, None)
    }
    fn with_gate(bytes: usize, gate: Option<Arc<AtomicBool>>) -> Self {
        Self::with_payload(vec![0x5a; bytes], gate)
    }
    fn with_payload(payload: Vec<u8>, gate: Option<Arc<AtomicBool>>) -> Self {
        let bytes = payload.len();
        let payload = Arc::new(payload);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let first_request = Arc::new(Mutex::new(None));
        let first_observed = first_request.clone();
        let peak = Arc::new(AtomicUsize::new(0));
        let observed_peak = peak.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let owner = thread::spawn(move || {
            let mut owners = Vec::new();
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let first_observed = first_observed.clone();
                        let (gate, stopped) = (gate.clone(), stopped.clone());
                        let (payload, active, peak) =
                            (payload.clone(), active.clone(), observed_peak.clone());
                        owners.push(thread::spawn(move || {
                        struct Active(Arc<AtomicUsize>);
                        impl Drop for Active { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
                        let count = active.fetch_add(1, Ordering::AcqRel) + 1;
                        peak.fetch_max(count, Ordering::AcqRel);
                        let _active = Active(active);
                        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                        let mut head = Vec::new();
                        while !head.ends_with(b"\r\n\r\n") {
                            let mut byte = [0];
                            if stream.read(&mut byte).unwrap_or(0) == 0 { return; }
                            head.push(byte[0]);
                        }
                        let text = String::from_utf8_lossy(&head);
                        assert!(!text.to_ascii_lowercase().contains("proxy-authorization:"), "invocation credential must never reach the upstream");
                        lock(&first_observed).get_or_insert_with(Instant::now);
                        if text.starts_with("CONNECT ") {
                            if stream.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").is_err() { return; }
                        } else {
                            assert!(text.starts_with("GET /media") || text.starts_with("GET http://"));
                            let range = text.lines().filter_map(|line| line.split_once(':')).find(|(name, _)| name.eq_ignore_ascii_case("Range"))
                                .and_then(|(_, value)| value.trim().strip_prefix("bytes=")).and_then(|value| value.split_once('-'))
                                .and_then(|(start, end)| Some((start.parse::<usize>().ok()?, if end.is_empty() { bytes - 1 } else { end.parse::<usize>().ok()?.min(bytes - 1) })));
                            if let Some((start, end)) = range {
                                if start > end || end >= bytes { return; }
                                if write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{bytes}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", end-start+1).is_err() { return; }
                                let _ = stream.write_all(&payload[start..=end]);
                                return;
                            }
                            if write!(stream, "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {bytes}\r\nConnection: close\r\n\r\n").is_err() { return; }
                        }
                        if let Some(gate) = gate {
                            if stream.write_all(&payload[..32_000]).is_err() { return; }
                            while !gate.load(Ordering::Acquire) && !stopped.load(Ordering::Acquire) { thread::sleep(POLL); }
                            let _ = stream.write_all(&payload[32_000..]);
                        } else { let _ = stream.write_all(&payload); }
                    }));
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                    Err(error) => panic!("{error}"),
                }
            }
            for owner in owners {
                owner.join().unwrap();
            }
        });
        Self {
            address,
            stop,
            owner: Some(owner),
            first_request,
            peak,
        }
    }
}

#[cfg(windows)]
#[path = "bandwidth_native_tests.rs"]
mod native;

const TEST_CERT: &[u8] = include_bytes!("test-assets/proxy-test-cert.der");
const TEST_KEY: &[u8] = include_bytes!("test-assets/proxy-test-key.der");
struct TlsServer {
    address: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    owner: Option<JoinHandle<()>>,
    application_data: Arc<AtomicBool>,
}
impl TlsServer {
    fn start() -> Self {
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(TEST_CERT.to_vec())],
            rustls::pki_types::PrivatePkcs8KeyDer::from(TEST_KEY.to_vec()).into(),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let application_data = Arc::new(AtomicBool::new(false));
        let observed = application_data.clone();
        let owner = thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        socket.set_nonblocking(false).unwrap();
                        socket
                            .set_read_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        socket
                            .set_write_timeout(Some(Duration::from_secs(3)))
                            .unwrap();
                        let mut tls = rustls::StreamOwned::new(
                            rustls::ServerConnection::new(Arc::new(config)).unwrap(),
                            socket,
                        );
                        let mut head = Vec::new();
                        while !head.ends_with(b"\r\n\r\n") {
                            let mut byte = [0];
                            match tls.read(&mut byte) {
                                Ok(0) => return,
                                Ok(_) => {}
                                Err(error) => {
                                    eprintln!("test TLS peer rejected: {error}");
                                    return;
                                }
                            }
                            head.push(byte[0]);
                        }
                        observed.store(true, Ordering::Release);
                        assert!(
                            !String::from_utf8_lossy(&head)
                                .to_ascii_lowercase()
                                .contains("proxy-authorization:")
                        );
                        let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nowned");
                        let _ = tls.flush();
                        return;
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                    Err(error) => panic!("{error}"),
                }
            }
        });
        Self {
            address,
            stop,
            owner: Some(owner),
            application_data,
        }
    }
}
impl Drop for TlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.owner.take().unwrap().join().unwrap();
    }
}

#[test]
fn origin_tls_remains_verified_end_to_end_through_connect() {
    for (host, valid) in [("localhost", true), ("127.0.0.1", false)] {
        let server = TlsServer::start();
        let proxy = Proxy::start(
            Bandwidth::new(Some(100_000)),
            1,
            Route::Direct,
            Control::default(),
        )
        .unwrap();
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all(proxy.url()).unwrap())
            .add_root_certificate(reqwest::Certificate::from_der(TEST_CERT).unwrap())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let response = client
            .get(format!("https://{host}:{}/media", server.address.port()))
            .send();
        if valid {
            assert_eq!(response.unwrap().text().unwrap(), "owned");
        } else {
            assert!(
                response.is_err(),
                "the trusted certificate does not match an IP origin"
            );
        }
        assert_eq!(server.application_data.load(Ordering::Acquire), valid);
    }
}

#[test]
fn untrusted_https_upstream_proxy_is_rejected_without_plaintext_or_direct_fallback() {
    let server = TlsServer::start();
    let proxy = Proxy::start(
        Bandwidth::new(None),
        1,
        Route::Proxy(format!("https://localhost:{}", server.address.port())),
        Control::default(),
    )
    .unwrap();
    let parsed = url::Url::parse(proxy.url()).unwrap();
    let mut client =
        TcpStream::connect((parsed.host_str().unwrap(), parsed.port().unwrap())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let authorization =
        base64(format!("{}:{}", parsed.username(), parsed.password().unwrap()).as_bytes());
    write!(client,"GET http://unresolvable-target.invalid/media HTTP/1.1\r\nHost: unresolvable-target.invalid\r\nProxy-Authorization: Basic {authorization}\r\n\r\n").unwrap();
    let mut response = Vec::new();
    let _ = client.read_to_end(&mut response);
    assert!(response.is_empty());
    assert!(
        !server.application_data.load(Ordering::Acquire),
        "never send HTTP before proxy TLS is authenticated"
    );
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.owner.take().unwrap().join().unwrap();
    }
}
fn receive(
    proxy: &Proxy,
    server: &Server,
    tunnel: bool,
    counted: Arc<AtomicUsize>,
) -> JoinHandle<Vec<u8>> {
    let proxy = url::Url::parse(proxy.url()).unwrap();
    let mut stream =
        TcpStream::connect((proxy.host_str().unwrap(), proxy.port().unwrap())).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let request = if tunnel {
        format!(
            "CONNECT {} HTTP/1.1\r\nHost: {}\r\n\r\n",
            server.address, server.address
        )
    } else {
        format!(
            "GET http://{}/media HTTP/1.1\r\nHost: {}\r\n\r\n",
            server.address, server.address
        )
    };
    let authorization =
        base64(format!("{}:{}", proxy.username(), proxy.password().unwrap()).as_bytes());
    let request = request.replace(
        "\r\n\r\n",
        &format!("\r\nProxy-Authorization: Basic {authorization}\r\n\r\n"),
    );
    stream.write_all(request.as_bytes()).unwrap();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                return bytes;
            }
            head.push(byte[0]);
        }
        let mut chunk = [0; 8192];
        while let Ok(n) = stream.read(&mut chunk) {
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
            counted.fetch_add(n, Ordering::Release);
        }
        bytes
    })
}

#[test]
fn actual_http_and_connect_transfers_share_one_aggregate_limit() {
    let server = Server::start(150_000);
    let bandwidth = Bandwidth::new(Some(100_000));
    let first = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    let second = Proxy::start(
        bandwidth,
        2,
        Route::Proxy(format!("http://{}", server.address)),
        Control::default(),
    )
    .unwrap();
    let a = Arc::new(AtomicUsize::new(0));
    let b = Arc::new(AtomicUsize::new(0));
    let start = Instant::now();
    let one = receive(&first, &server, false, a.clone());
    let two = receive(&second, &server, true, b.clone());
    thread::sleep(Duration::from_millis(700));
    assert!(
        a.load(Ordering::Acquire) > 10_000 && b.load(Ordering::Acquire) > 10_000,
        "both tasks make progress"
    );
    for owner in [one, two] {
        assert_eq!(owner.join().unwrap(), vec![0x5a; 150_000]);
    }
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(2800),
        "two 150k transfers must consume one 100k/s budget, got {elapsed:?}"
    );
    eprintln!("aggregate actual HTTP/CONNECT proof: bytes=300000 limit=100000 elapsed={elapsed:?}");
}

#[test]
fn loopback_proxy_requires_its_own_invocation_credential() {
    let server = Server::start(1);
    let bandwidth = Bandwidth::new(None);
    let first = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    let other = Proxy::start(bandwidth, 2, Route::Direct, Control::default()).unwrap();
    let first_url = url::Url::parse(first.url()).unwrap();
    let other_url = url::Url::parse(other.url()).unwrap();
    assert_ne!(first_url.password(), other_url.password());
    for credentials in [
        String::new(),
        format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64(
                format!("{}:{}", other_url.username(), other_url.password().unwrap()).as_bytes()
            )
        ),
    ] {
        let mut client =
            TcpStream::connect((first_url.host_str().unwrap(), first_url.port().unwrap())).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            client,
            "GET http://{}/media HTTP/1.1\r\nHost: {}\r\n{credentials}\r\n",
            server.address, server.address
        )
        .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 407"));
    }
}

fn media_client(proxy: &Proxy, line: &str, host: &str, extra: &str) -> TcpStream {
    let address = url::Url::parse(proxy.url()).unwrap();
    let mut client =
        TcpStream::connect((address.host_str().unwrap(), address.port().unwrap())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let auth = base64(format!("{}:{}", address.username(), address.password().unwrap()).as_bytes());
    write!(
        client,
        "{line} HTTP/1.1\r\nHost: {host}\r\nProxy-Authorization: Basic {auth}\r\n{extra}\r\n"
    )
    .unwrap();
    client
}

#[test]
fn media_proxy_routes_each_target_and_rejects_credentials_foreign_hosts_and_downgrades() {
    let first = Server::with_payload(b"first".to_vec(), None);
    let second = Server::with_payload(b"second".to_vec(), None);
    let blocked = Server::start(1);
    let denied = format!("http://{}", blocked.address);
    let _fixture = network::test_support::managed_routes(vec![
        (
            "http://a.douyinvod.com/file".into(),
            format!("http://{}", first.address),
        ),
        (
            "https://b.douyinvod.com/".into(),
            format!("http://{}", second.address),
        ),
        ("http://a.douyinvod.com/denied".into(), denied.clone()),
        ("http://a.xhscdn.com/file".into(), denied.clone()),
        ("https://a.xhscdn.com/".into(), denied),
    ]);
    let proxy = Proxy::start_media(
        Bandwidth::new(None),
        1,
        WorkSite::Douyin,
        false,
        Control::default(),
    )
    .unwrap();
    let receive = |line, host, extra| {
        let mut response = String::new();
        let result = media_client(&proxy, line, host, extra).read_to_string(&mut response);
        if let Err(error) = result {
            assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
        }
        response
    };
    let denied = "GET http://a.douyinvod.com/denied";
    let secure = Proxy::start_media(
        Bandwidth::new(None),
        2,
        WorkSite::Douyin,
        true,
        Control::default(),
    )
    .unwrap();
    let mut downgrade = media_client(&secure, denied, "a.douyinvod.com", "");
    assert_eq!(
        downgrade.read(&mut [0u8; 1]).unwrap_or_else(|e| {
            assert_eq!(e.kind(), io::ErrorKind::ConnectionReset);
            0
        }),
        0
    );
    for extra in [
        "cOokIe: private\r\n",
        "Authorization: bearer private\r\n",
        "Host: alias.com\r\n",
        "Transfer-Encoding: chunked\r\n",
    ] {
        assert!(receive(denied, "a.douyinvod.com", extra).is_empty());
    }
    assert!(receive("GET http://a.xhscdn.com/file", "a.xhscdn.com", "").is_empty());
    assert!(
        receive(
            "CONNECT a.xhscdn.com:443",
            "a.xhscdn.com",
            "Authorization: private\r\n"
        )
        .is_empty()
    );
    assert!(receive("GET http://a.douyinvod.com/file", "a.douyinvod.com", "").ends_with("first"));
    assert!(receive("CONNECT b.douyinvod.com:443", "b.douyinvod.com:443", "").ends_with("second"));
    assert!(receive("CONNECT a.xhscdn.com:443", "a.xhscdn.com", "").is_empty());
    assert!(receive(denied, "a.douyinvod.com", "").is_empty());
    assert!(lock(&blocked.first_request).is_none());
}

#[test]
fn pinterest_rejects_foreign_or_cleartext_hops_before_contacting_upstream() {
    let blocked = Server::start(1);
    let origins = ["https://v.pinimg.com.example.org/", "http://v.pinimg.com/file"];
    let _fixture = network::test_support::managed_fixture(
        origins.iter().map(|s| s.to_string()).collect(),
        format!("http://{}", blocked.address),
    );
    let proxy = Proxy::start_media(
        Bandwidth::new(None), 1, MediaSite::Pinterest, false, Control::default(),
    ).unwrap();
    for (line, host) in [
        ("GET http://v.pinimg.com/file", "v.pinimg.com"),
        ("CONNECT v.pinimg.com.example.org:443", "v.pinimg.com.example.org:443"),
    ] {
        let mut client = media_client(&proxy, line, host, "");
        assert_eq!(client.read(&mut [0; 1]).unwrap_or_else(|err| {
            assert_eq!(err.kind(), io::ErrorKind::ConnectionReset);
            0
        }), 0);
    }
    assert_eq!(proxy.media_receipt().unwrap_err(), "E_MEDIA_PROXY_HOST");
    assert!(lock(&blocked.first_request).is_none());
}

#[test]
fn media_proxy_does_not_relay_pipelined_http_or_invocation_credentials() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let _fixture = network::test_support::managed_fixture(
        vec!["http://a.douyinvod.com/file".into()],
        format!("http://{}", listener.local_addr().unwrap()),
    );
    let proxy = Proxy::start_media(
        Bandwidth::new(None),
        1,
        WorkSite::Douyin,
        false,
        Control::default(),
    )
    .unwrap();
    let _client = media_client(
        &proxy,
        "GET http://a.douyinvod.com/file",
        "a.douyinvod.com",
        "Range: bytes=1-3\r\n\r\nGET http://example.com/other HTTP/1.1\r\nHost: example.com\r\n",
    );
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut remote = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(POLL)
            }
            Err(e) => panic!("missing upstream request: {e}"),
        }
    };
    remote.set_nonblocking(false).unwrap();
    remote
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let head = read_head(&mut remote, &AtomicBool::new(false), &Control::default()).unwrap();
    let head = std::str::from_utf8(&head).unwrap();
    assert!(head.contains("Range: bytes=1-3\r\n"));
    assert!(!head.to_ascii_lowercase().contains("proxy-authorization"));
    remote
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    remote.shutdown(Shutdown::Write).unwrap();
    let mut extra = Vec::new();
    remote.read_to_end(&mut extra).unwrap();
    assert!(extra.is_empty());
}

#[test]
fn media_direct_rejects_nonpublic_answers_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let error = connect(
        "127.0.0.1",
        listener.local_addr().unwrap().port(),
        true,
        &AtomicBool::new(false),
        &Control::default(),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "E_URL_UNSAFE");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn unsupported_upstream_proxy_routes_are_rejected_without_direct_fallback() {
    for proxy in [
        "socks5://127.0.0.1:9",
        "http://user:password@127.0.0.1:9",
        "https://proxy.invalid/path",
        "https://proxy.invalid/?secret=1",
        "http://proxy.invalid/#fragment",
    ] {
        assert!(
            Proxy::start(
                Bandwidth::new(None),
                1,
                Route::Proxy(proxy.into()),
                Control::default()
            )
            .is_err()
        );
    }
}

#[test]
fn cancellation_closes_idle_sockets_without_waiting_for_header_deadline() {
    let control = Control::default();
    let proxy = Proxy::start(Bandwidth::new(None), 1, Route::Direct, control.clone()).unwrap();
    let address = url::Url::parse(proxy.url()).unwrap();
    let mut client =
        TcpStream::connect((address.host_str().unwrap(), address.port().unwrap())).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    thread::sleep(Duration::from_millis(20));
    let start = Instant::now();
    control.cancel();
    drop(proxy);
    assert_eq!(client.read(&mut [0]).unwrap_or(0), 0);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn idle_connect_tunnel_does_not_block_peers_after_unlimited_then_limited() {
    let idle_gate = Arc::new(AtomicBool::new(false));
    let active_gate = Arc::new(AtomicBool::new(false));
    let idle_server = Server::with_gate(64_000, Some(idle_gate));
    let active_server = Server::with_gate(64_000, Some(active_gate.clone()));
    let bandwidth = Bandwidth::new(Some(1));
    let idle_proxy = Proxy::start(
        bandwidth.clone(),
        1,
        Route::Proxy(format!("http://{}", idle_server.address)),
        Control::default(),
    )
    .unwrap();
    let active_proxy = Proxy::start(
        bandwidth.clone(),
        2,
        Route::Proxy(format!("http://{}", active_server.address)),
        Control::default(),
    )
    .unwrap();
    let idle_count = Arc::new(AtomicUsize::new(0));
    let active_count = Arc::new(AtomicUsize::new(0));
    let idle = receive(&idle_proxy, &idle_server, true, idle_count.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while !lock(&bandwidth.state).waiting.contains_key(&1) && Instant::now() < deadline {
        thread::sleep(POLL);
    }
    assert!(lock(&bandwidth.state).waiting.contains_key(&1));
    let active = receive(&active_proxy, &active_server, true, active_count.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while !lock(&bandwidth.state).waiting.contains_key(&2) && Instant::now() < deadline {
        thread::sleep(POLL);
    }
    assert!(lock(&bandwidth.state).waiting.contains_key(&2));

    bandwidth.set_limit(None);
    let deadline = Instant::now() + Duration::from_secs(3);
    while (idle_count.load(Ordering::Acquire) != 32_000
        || active_count.load(Ordering::Acquire) != 32_000)
        && Instant::now() < deadline
    {
        thread::sleep(POLL);
    }
    assert_eq!(idle_count.load(Ordering::Acquire), 32_000);
    assert_eq!(active_count.load(Ordering::Acquire), 32_000);
    assert!(
        !idle.is_finished(),
        "the old head remains open without more incoming bytes"
    );

    bandwidth.set_limit(Some(100_000));
    active_gate.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !active.is_finished() && Instant::now() < deadline {
        thread::sleep(POLL);
    }
    let completed_before_idle_closed = active.is_finished();
    let idle_still_open = !idle.is_finished();
    drop(active_proxy);
    drop(idle_proxy);
    let active_bytes = active.join().unwrap();
    let idle_bytes = idle.join().unwrap();
    assert!(
        completed_before_idle_closed,
        "a stale capped waiter must not block its peer after the cap returns"
    );
    assert!(idle_still_open);
    assert_eq!(active_bytes, vec![0x5a; 64_000]);
    assert_eq!(idle_bytes, vec![0x5a; 32_000]);
}

#[test]
fn changing_limit_to_unlimited_affects_an_already_running_transfer() {
    let server = Server::start(600_000);
    let bandwidth = Bandwidth::new(Some(100_000));
    let proxy = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let transfer = receive(&proxy, &server, false, count.clone());
    thread::sleep(Duration::from_millis(300));
    assert!(count.load(Ordering::Acquire) < 100_000);
    bandwidth.set_limit(None);
    let changed = Instant::now();
    assert_eq!(transfer.join().unwrap(), vec![0x5a; 600_000]);
    assert!(
        changed.elapsed() < Duration::from_secs(3),
        "unlimited must release the old budget wait"
    );
}

#[test]
fn changing_unlimited_to_a_limit_throttles_the_existing_open_connection() {
    let gate = Arc::new(AtomicBool::new(false));
    let server = Server::with_gate(332_000, Some(gate.clone()));
    let bandwidth = Bandwidth::new(None);
    let proxy = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let transfer = receive(&proxy, &server, false, count.clone());
    let deadline = Instant::now() + Duration::from_secs(3);
    while count.load(Ordering::Acquire) < 32_000 && Instant::now() < deadline {
        thread::sleep(POLL);
    }
    assert_eq!(
        count.load(Ordering::Acquire),
        32_000,
        "the unlimited connection is already open and streaming"
    );
    bandwidth.set_limit(Some(100_000));
    let changed = Instant::now();
    gate.store(true, Ordering::Release);
    assert_eq!(transfer.join().unwrap(), vec![0x5a; 332_000]);
    assert!(
        changed.elapsed() >= Duration::from_millis(2800),
        "the remaining 300k uses the new budget on the same socket"
    );
}

#[test]
fn cancellation_releases_budget_waiters_and_a_retry_can_transfer() {
    let server = Server::start(120_000);
    let bandwidth = Bandwidth::new(Some(100_000));
    let control = Control::default();
    let proxy = Proxy::start(bandwidth.clone(), 1, Route::Direct, control.clone()).unwrap();
    let first = receive(&proxy, &server, false, Arc::new(AtomicUsize::new(0)));
    thread::sleep(Duration::from_millis(100));
    control.cancel();
    let cancelled_at = Instant::now();
    drop(proxy);
    assert!(first.join().unwrap().len() < 120_000);
    assert!(cancelled_at.elapsed() < Duration::from_secs(3));
    let retry = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    assert_eq!(
        receive(&retry, &server, false, Arc::new(AtomicUsize::new(0)))
            .join()
            .unwrap(),
        vec![0x5a; 120_000]
    );
    drop(retry);
    assert!(lock(&bandwidth.state).tasks.is_empty());
}

#[test]
fn a_task_with_many_connections_does_not_starve_another_task() {
    let server = Server::start(150_000);
    let bandwidth = Bandwidth::new(Some(200_000));
    let first = Proxy::start(bandwidth.clone(), 1, Route::Direct, Control::default()).unwrap();
    let second = Proxy::start(bandwidth, 2, Route::Direct, Control::default()).unwrap();
    let a = Arc::new(AtomicUsize::new(0));
    let b = Arc::new(AtomicUsize::new(0));
    let mut transfers = (0..4)
        .map(|_| receive(&first, &server, false, a.clone()))
        .collect::<Vec<_>>();
    transfers.push(receive(&second, &server, false, b.clone()));
    thread::sleep(Duration::from_millis(650));
    let (many, single) = (a.load(Ordering::Acquire), b.load(Ordering::Acquire));
    assert!(many > 10_000 && single > 10_000);
    assert!(
        many < single * 3,
        "fairness is per task, not socket count: {many} vs {single}"
    );
    drop(first);
    drop(second);
    for owner in transfers {
        let _ = owner.join().unwrap();
    }
}

#[cfg(windows)]
static DNS_ENTERED: std::sync::OnceLock<std::sync::mpsc::Sender<std::sync::mpsc::Sender<()>>> =
    std::sync::OnceLock::new();

#[cfg(windows)]
pub(super) fn resolve(host: &str, port: u16) -> io::Result<Vec<std::net::SocketAddr>> {
    match host {
        "pending.aria2.invalid" => {
            let (release, wait) = std::sync::mpsc::channel();
            DNS_ENTERED.get().unwrap().send(release).unwrap();
            wait.recv_timeout(Duration::from_secs(10)).map_err(io::Error::other)?;
        }
        "timeout.aria2.invalid" => thread::sleep(Duration::from_millis(5100)),
        "absent.aria2.invalid" => return Err(io::ErrorKind::NotFound.into()),
        "upstream.aria2.invalid" => (),
        _ => return (host, port).to_socket_addrs().map(Iterator::collect),
    }
    Ok(vec![([127, 0, 0, 1], port).into()])
}

#[cfg(windows)]
#[test]
fn proxy_resolution_cancel_join_other_task_and_media_deadline() {
    let server = Server::start(8);
    let port = server.address.port();
    let (tx, rx) = std::sync::mpsc::channel();
    DNS_ENTERED.set(tx).unwrap();
    let budget = Bandwidth::new(None);
    let control = Control::default();
    let proxy = Proxy::start(budget.clone(), 1, Route::Direct, control.clone()).unwrap();
    let host = format!("pending.aria2.invalid:{port}");
    let _client = media_client(&proxy, &format!("GET http://{host}/media"), &host, "");
    let release = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    control.cancel();
    let cleanup = thread::spawn(move || drop(proxy));
    // A named upstream is resolved instead of the target. Its request can finish while
    // cancellation waits for the first invocation's synchronous resolver to return.
    let other = Proxy::start(budget, 2, Route::Proxy(format!("http://upstream.aria2.invalid:{port}")), Control::default()).unwrap();
    let mut client = media_client(&other, "GET http://absent.aria2.invalid/data", "absent.aria2.invalid", "");
    let mut response = Vec::new();
    client.read_to_end(&mut response).unwrap();
    assert!(response.starts_with(b"HTTP/1.1 200"));
    assert!(!cleanup.is_finished());
    release.send(()).unwrap();
    cleanup.join().unwrap();
    let stop = AtomicBool::new(false);
    let control = Control::default();
    for (host, kind) in [("absent.aria2.invalid", io::ErrorKind::NotFound), ("timeout.aria2.invalid", io::ErrorKind::TimedOut)] {
        let error = connect(host, port, true, &stop, &control).unwrap_err();
        assert_eq!(error.kind(), kind);
    }
}
