use super::{lock, network::Route, process_supervisor::Control};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const CHUNK: usize = 16 * 1024;
const POLL: Duration = Duration::from_millis(5);

pub(crate) struct Bandwidth {
    state: Mutex<Budget>,
    next_connection: AtomicU64,
}
struct Budget {
    limit: Option<u64>,
    tokens: f64,
    updated: Instant,
    tasks: VecDeque<u64>,
    waiting: BTreeMap<u64, VecDeque<u64>>,
}
impl Bandwidth {
    pub(crate) fn new(limit: Option<u64>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Budget {
                limit,
                tokens: 0.0,
                updated: Instant::now(),
                tasks: VecDeque::new(),
                waiting: BTreeMap::new(),
            }),
            next_connection: AtomicU64::new(1),
        })
    }
    pub(crate) fn set_limit(&self, limit: Option<u64>) {
        let mut state = lock(&self.state);
        if state.limit != limit {
            state.limit = limit;
            state.tokens = 0.0;
            state.updated = Instant::now();
            if limit.is_none() {
                state.tasks.clear();
                state.waiting.clear();
            }
        }
    }
    fn grant(&self, task: u64, connection: u64, bytes: usize) -> usize {
        let mut state = lock(&self.state);
        let Some(limit) = state.limit else {
            return bytes;
        };
        let now = Instant::now();
        let capacity = (limit as f64 * 0.05).min(CHUNK as f64);
        state.tokens = (state.tokens
            + now.duration_since(state.updated).as_secs_f64() * limit as f64)
            .min(capacity);
        state.updated = now;
        if !state.waiting.contains_key(&task) {
            state.tasks.push_back(task);
        }
        let waiting = state.waiting.entry(task).or_default();
        if !waiting.contains(&connection) {
            waiting.push_back(connection);
        }
        if state.tasks.front() != Some(&task) || waiting_front(&state, task) != Some(connection) {
            return 0;
        }
        let available = state.tokens.floor() as usize;
        let amount = bytes.min(available).min((capacity as usize).max(1));
        if amount == 0 {
            return 0;
        }
        state.tokens -= amount as f64;
        state.waiting.get_mut(&task).unwrap().pop_front();
        state.tasks.pop_front();
        if state.waiting[&task].is_empty() {
            state.waiting.remove(&task);
        } else {
            state.tasks.push_back(task);
        }
        amount
    }
    fn remove(&self, task: u64, connection: u64) {
        let mut state = lock(&self.state);
        if let Some(waiting) = state.waiting.get_mut(&task) {
            waiting.retain(|id| *id != connection);
            if waiting.is_empty() {
                state.waiting.remove(&task);
                state.tasks.retain(|id| *id != task);
            }
        }
    }
}
fn waiting_front(state: &Budget, task: u64) -> Option<u64> {
    state.waiting.get(&task)?.front().copied()
}
struct ConnectionCleanup<'a> {
    bandwidth: &'a Bandwidth,
    task: u64,
    connection: u64,
    sockets: &'a Mutex<BTreeMap<u64, Vec<TcpStream>>>,
}
impl Drop for ConnectionCleanup<'_> {
    fn drop(&mut self) {
        self.bandwidth.remove(self.task, self.connection);
        lock(self.sockets).remove(&self.connection);
    }
}

pub(crate) struct Proxy {
    url: String,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<BTreeMap<u64, Vec<TcpStream>>>>,
    owner: Option<JoinHandle<()>>,
}
impl Proxy {
    pub(crate) fn start(
        bandwidth: Arc<Bandwidth>,
        task: u64,
        route: Route,
        control: Control,
    ) -> Result<Self, String> {
        if let Route::Proxy(proxy) = &route {
            let parsed =
                url::Url::parse(proxy).map_err(|_| "E_BANDWIDTH: Invalid upstream proxy")?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.host_str().is_none()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.path() != "/"
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err("E_BANDWIDTH: Unsupported upstream proxy; no direct fallback".into());
            }
        }
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(|e| format!("E_BANDWIDTH: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("E_BANDWIDTH: {e}"))?;
        use ring::rand::SecureRandom;
        let mut random = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "E_BANDWIDTH: Cannot create invocation credential")?;
        let password = random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let authorization = format!("Basic {}", base64(format!("ameow:{password}").as_bytes()));
        let url = format!(
            "http://ameow:{password}@{}",
            listener
                .local_addr()
                .map_err(|e| format!("E_BANDWIDTH: {e}"))?
        );
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let sockets = Arc::new(Mutex::new(BTreeMap::<u64, Vec<TcpStream>>::new()));
        let active_sockets = sockets.clone();
        let owner = thread::Builder::new()
            .name("download-bandwidth-proxy".into())
            .spawn(move || {
                let mut owners = Vec::<JoinHandle<()>>::new();
                while !cancelled(&stop, &control) {
                    match listener.accept() {
                        Ok((client, _)) => {
                            if owners.len() >= 128 {
                                continue;
                            }
                            let (bandwidth, route, stop, control) = (
                                bandwidth.clone(),
                                route.clone(),
                                stop.clone(),
                                control.clone(),
                            );
                            let connection =
                                bandwidth.next_connection.fetch_add(1, Ordering::Relaxed);
                            let sockets = active_sockets.clone();
                            let authorization = authorization.clone();
                            let Ok(tracked) = client.try_clone() else {
                                continue;
                            };
                            lock(&sockets).insert(connection, vec![tracked]);
                            if let Ok(owner) = thread::Builder::new()
                                .name("download-bandwidth-stream".into())
                                .spawn(move || {
                                    let _cleanup = ConnectionCleanup {
                                        bandwidth: &bandwidth,
                                        task,
                                        connection,
                                        sockets: &sockets,
                                    };
                                    let result = forward(
                                        client,
                                        &bandwidth,
                                        task,
                                        connection,
                                        &route,
                                        &stop,
                                        &control,
                                        &authorization,
                                        &sockets,
                                    );
                                    #[cfg(test)]
                                    if let Err(error) = &result {
                                        eprintln!("bandwidth forwarding ended: {error}");
                                    }
                                    let _ = result;
                                })
                            {
                                owners.push(owner);
                            } else {
                                lock(&active_sockets).remove(&connection);
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(POLL)
                        }
                        Err(_) => break,
                    }
                    let mut index = 0;
                    while index < owners.len() {
                        if owners[index].is_finished() {
                            let _ = owners.swap_remove(index).join();
                        } else {
                            index += 1;
                        }
                    }
                }
                stop.store(true, Ordering::Release);
                close_sockets(&active_sockets);
                for owner in owners {
                    let _ = owner.join();
                }
            })
            .map_err(|e| format!("E_BANDWIDTH: {e}"))?;
        Ok(Self {
            url,
            stopped,
            sockets,
            owner: Some(owner),
        })
    }
    pub(crate) fn url(&self) -> &str {
        &self.url
    }
}
impl Drop for Proxy {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        close_sockets(&self.sockets);
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}
fn close_sockets(sockets: &Mutex<BTreeMap<u64, Vec<TcpStream>>>) {
    for socket in lock(sockets).values().flatten() {
        let _ = socket.shutdown(Shutdown::Both);
    }
}
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for chunk in bytes.chunks(3) {
        let bits = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for (index, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            encoded.push(if index > chunk.len() {
                '='
            } else {
                ALPHABET[((bits >> shift) & 63) as usize] as char
            });
        }
    }
    encoded
}
fn cancelled(stop: &AtomicBool, control: &Control) -> bool {
    stop.load(Ordering::Acquire) || control.is_cancelled()
}
fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "download cancelled")
}
fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

enum Upstream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}
impl Read for Upstream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(bytes),
            Self::Tls(s) => s.read(bytes),
        }
    }
}
impl Write for Upstream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(bytes),
            Self::Tls(s) => s.write(bytes),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}
impl Upstream {
    fn socket(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::Tls(s) => &s.sock,
        }
    }
}
fn connect(host: &str, port: u16, stop: &AtomicBool, control: &Control) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::AddrNotAvailable, "no destination address");
    for address in (host, port).to_socket_addrs()? {
        if cancelled(stop, control) {
            return Err(interrupted());
        }
        match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
            Ok(stream) => {
                stream.set_nonblocking(true)?;
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}
fn upstream(
    route: &Route,
    destination: &url::Url,
    stop: &AtomicBool,
    control: &Control,
) -> io::Result<Upstream> {
    let target = match route {
        Route::Direct => destination.clone(),
        Route::Proxy(proxy) => url::Url::parse(proxy).map_err(io::Error::other)?,
    };
    let host = target
        .host_str()
        .ok_or_else(|| io::Error::other("missing host"))?
        .trim_matches(&['[', ']'][..]);
    let stream = connect(
        host,
        target
            .port_or_known_default()
            .ok_or_else(|| io::Error::other("missing port"))?,
        stop,
        control,
    )?;
    if matches!(route, Route::Proxy(_)) && target.scheme() == "https" {
        let mut roots = rustls::RootCertStore::empty();
        for certificate in rustls_native_certs::load_native_certs().certs {
            roots.add(certificate).map_err(io::Error::other)?;
        }
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let server =
            rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
        let mut tls = rustls::StreamOwned::new(
            rustls::ClientConnection::new(Arc::new(config), server).map_err(io::Error::other)?,
            stream,
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        while tls.conn.is_handshaking() {
            if cancelled(stop, control) {
                return Err(interrupted());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "upstream proxy TLS handshake timed out",
                ));
            }
            match tls.conn.complete_io(&mut tls.sock) {
                Ok(_) => {}
                Err(error) if retryable(&error) => thread::sleep(POLL),
                Err(error) => return Err(error),
            }
        }
        Ok(Upstream::Tls(Box::new(tls)))
    } else {
        Ok(Upstream::Plain(stream))
    }
}
fn read_head(stream: &mut impl Read, stop: &AtomicBool, control: &Control) -> io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while head.len() < 32 * 1024 {
        if cancelled(stop, control) {
            return Err(interrupted());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "proxy headers timed out",
            ));
        }
        let mut byte = [0];
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "proxy headers ended",
                ));
            }
            Ok(_) => {
                head.push(byte[0]);
                if head.ends_with(b"\r\n\r\n") {
                    return Ok(head);
                }
            }
            Err(error) if retryable(&error) => thread::sleep(POLL),
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("proxy headers exceed limit"))
}
fn write_all(
    stream: &mut impl Write,
    mut bytes: &[u8],
    stop: &AtomicBool,
    control: &Control,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !bytes.is_empty() {
        if cancelled(stop, control) {
            return Err(interrupted());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "proxy headers write timed out",
            ));
        }
        match stream.write(bytes) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "proxy closed")),
            Ok(written) => bytes = &bytes[written..],
            Err(error) if retryable(&error) => thread::sleep(POLL),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
fn forward(
    mut client: TcpStream,
    bandwidth: &Bandwidth,
    task: u64,
    connection: u64,
    route: &Route,
    stop: &AtomicBool,
    control: &Control,
    authorization: &str,
    sockets: &Mutex<BTreeMap<u64, Vec<TcpStream>>>,
) -> io::Result<()> {
    client.set_nonblocking(true)?;
    let head = read_head(&mut client, stop, control)?;
    let text = std::str::from_utf8(&head).map_err(io::Error::other)?;
    let mut lines = text.split("\r\n");
    let first = lines
        .next()
        .ok_or_else(|| io::Error::other("missing proxy request"))?;
    let fields: Vec<_> = first.split_whitespace().collect();
    if fields.len() != 3 || fields[2] != "HTTP/1.1" && fields[2] != "HTTP/1.0" {
        return Err(io::Error::other("invalid proxy request"));
    }
    let headers = lines.filter(|line| !line.is_empty()).collect::<Vec<_>>();
    let credentials = headers
        .iter()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("Proxy-Authorization"))
        .map(|(_, value)| value.trim())
        .collect::<Vec<_>>();
    if credentials.as_slice() != [authorization] {
        write_all(&mut client, b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Ameow invocation\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", stop, control)?;
        return Ok(());
    }
    let tunnel = fields[0] == "CONNECT";
    let destination = url::Url::parse(&if tunnel {
        format!("https://{}/", fields[1])
    } else {
        fields[1].to_owned()
    })
    .map_err(io::Error::other)?;
    if !matches!(destination.scheme(), "http" | "https")
        || destination.host_str().is_none()
        || !destination.username().is_empty()
        || destination.password().is_some()
    {
        return Err(io::Error::other("invalid proxy destination"));
    }
    if !tunnel && destination.scheme() != "http" {
        return Err(io::Error::other("HTTPS requires CONNECT"));
    }
    if let Some(host) = headers
        .iter()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("Host"))
        .map(|(_, host)| host.trim())
    {
        let advertised = url::Url::parse(&format!("{}://{host}/", destination.scheme()))
            .map_err(io::Error::other)?;
        if advertised.host_str() != destination.host_str()
            || advertised.port_or_known_default() != destination.port_or_known_default()
        {
            return Err(io::Error::other("proxy target and Host differ"));
        }
    }
    let mut remote = upstream(route, &destination, stop, control)?;
    lock(sockets)
        .entry(connection)
        .or_default()
        .push(remote.socket().try_clone()?);
    if tunnel {
        if matches!(route, Route::Proxy(_)) {
            let mut request = format!("{first}\r\n");
            for line in &headers {
                if !line
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case("Proxy-Authorization")
                {
                    request.push_str(line);
                    request.push_str("\r\n");
                }
            }
            request.push_str("\r\n");
            write_all(&mut remote, request.as_bytes(), stop, control)?;
            let response = read_head(&mut remote, stop, control)?;
            write_all(&mut client, &response, stop, control)?;
            if !response
                .split(|b| *b == b' ')
                .nth(1)
                .is_some_and(|s| s == b"200")
            {
                return Ok(());
            }
        } else {
            write_all(
                &mut client,
                b"HTTP/1.1 200 Connection established\r\n\r\n",
                stop,
                control,
            )?;
        }
    } else {
        let target = if matches!(route, Route::Direct) {
            format!(
                "{}{}",
                destination.path(),
                destination
                    .query()
                    .map(|q| format!("?{q}"))
                    .unwrap_or_default()
            )
        } else {
            fields[1].to_owned()
        };
        let mut request = format!("{} {} {}\r\n", fields[0], target, fields[2]);
        for line in headers {
            let name = line.split(':').next().unwrap_or_default();
            if !name.eq_ignore_ascii_case("Connection")
                && !name.eq_ignore_ascii_case("Proxy-Connection")
                && !name.eq_ignore_ascii_case("Proxy-Authorization")
            {
                request.push_str(line);
                request.push_str("\r\n");
            }
        }
        request.push_str("Connection: close\r\n\r\n");
        write_all(&mut remote, request.as_bytes(), stop, control)?;
    }
    relay(
        &mut client,
        &mut remote,
        bandwidth,
        task,
        connection,
        stop,
        control,
    )?;
    let _ = remote.socket().shutdown(Shutdown::Both);
    let _ = client.shutdown(Shutdown::Both);
    Ok(())
}
fn relay(
    client: &mut TcpStream,
    remote: &mut Upstream,
    bandwidth: &Bandwidth,
    task: u64,
    connection: u64,
    stop: &AtomicBool,
    control: &Control,
) -> io::Result<()> {
    let (mut upload, mut download) = ([0u8; CHUNK], [0u8; CHUNK]);
    let (mut up_len, mut up_pos, mut down_len, mut down_pos, mut granted) = (0, 0, 0, 0, 0);
    let (mut client_closed, mut remote_closed) = (false, false);
    let mut upload_closed = false;
    loop {
        if cancelled(stop, control) {
            return Err(interrupted());
        }
        let mut changed = false;
        if !client_closed && up_len == up_pos {
            match client.read(&mut upload) {
                Ok(0) => client_closed = true,
                Ok(n) => {
                    up_len = n;
                    up_pos = 0;
                    changed = true;
                }
                Err(error) if retryable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        if up_pos < up_len {
            match remote.write(&upload[up_pos..up_len]) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    up_pos += n;
                    changed = true;
                }
                Err(error) if retryable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        match remote.flush() {
            Ok(()) => {
                if client_closed && up_pos == up_len && !upload_closed {
                    let _ = remote.socket().shutdown(Shutdown::Write);
                    upload_closed = true;
                }
            }
            Err(error) if retryable(&error) => {}
            Err(error) => return Err(error),
        }
        if !remote_closed && down_len == down_pos {
            match remote.read(&mut download) {
                Ok(0) => remote_closed = true,
                Ok(n) => {
                    down_len = n;
                    down_pos = 0;
                    granted = 0;
                    changed = true;
                }
                Err(error) if retryable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        if down_pos < down_len {
            if granted == 0 {
                granted = bandwidth.grant(task, connection, down_len - down_pos);
            }
            if granted > 0 {
                match client.write(&download[down_pos..down_pos + granted]) {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        down_pos += n;
                        granted -= n;
                        changed = true;
                    }
                    Err(error) if retryable(&error) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        if remote_closed && down_pos == down_len {
            return Ok(());
        }
        if !changed {
            thread::sleep(POLL);
        }
    }
}

#[cfg(test)]
#[path = "bandwidth_tests.rs"]
mod tests;
