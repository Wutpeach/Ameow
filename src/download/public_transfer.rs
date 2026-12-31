use super::{
    adapter::ExecutionContext,
    network::{self, Route},
    process_supervisor::{Control, ProcessObservation},
    work_identity::WorkSite,
};
use reqwest::Client;
use std::{
    fs::File,
    future::Future,
    io::Read,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    path::Path,
    time::{Duration, Instant},
};
use url::Url;

pub(crate) fn public_url(value: &str) -> Result<Url, String> {
    // validate_public_url removes fragments; reject them before normalization.
    if value.contains('#') {
        return Err("E_URL_UNSAFE".into());
    }
    let url = super::request::validate_public_url(value).map_err(|_| "E_URL_UNSAFE")?;
    if url.port().is_some() {
        return Err("E_URL_UNSAFE".into());
    }
    Ok(url)
}
pub(crate) fn validate_addresses(values: &[IpAddr]) -> Result<(), String> {
    if values.is_empty()
        || values.len() > 64
        || values.iter().any(|ip| !super::request::is_public_ip(*ip))
    {
        return Err("E_URL_UNSAFE".into());
    }
    Ok(())
}
// A CDN policy grants no permission to capture a page or use a browser session.
#[derive(Clone, Copy)]
pub(crate) enum MediaSite {
    Work(WorkSite),
    Pinterest,
}
impl From<WorkSite> for MediaSite {
    fn from(site: WorkSite) -> Self {
        Self::Work(site)
    }
}
impl MediaSite {
    pub(crate) fn permits(self, url: &Url) -> bool {
        match self {
            Self::Work(site) => proxy_media_host(url, site),
            Self::Pinterest => url.scheme() == "https" && url.host_str()
                .is_some_and(|host| crate::browser_sessions::within(host, "pinimg.com")),
        }
    }
}
pub(crate) fn proxy_media_host(url: &Url, site: WorkSite) -> bool {
    let roots: &[&str] = match site {
        WorkSite::Douyin => &["douyinvod.com"],
        WorkSite::Xiaohongshu => &["xhscdn.com"],
        WorkSite::Weibo => &["weibocdn.com", "sinaimg.cn"],
    };
    url.host_str().is_some_and(|host| {
        roots
            .iter()
            .any(|root| crate::browser_sessions::within(host, root))
    })
}
pub(crate) fn resolve(
    url: &Url,
    context: &ExecutionContext<'_>,
) -> Result<Vec<SocketAddr>, String> {
    let host = url.host_str().ok_or("E_URL_UNSAFE")?.to_owned();
    let port = url.port_or_known_default().ok_or("E_URL_UNSAFE")?;
    resolve_owned(context, Duration::from_secs(5), move || {
        (host.as_str(), port).to_socket_addrs().map(|v| v.collect())
    })
}
pub(in crate::download) fn resolve_owned(
    context: &ExecutionContext<'_>,
    timeout: Duration,
    lookup: impl FnOnce() -> std::io::Result<Vec<SocketAddr>> + Send + 'static,
) -> Result<Vec<SocketAddr>, String> {
    let worker = std::thread::Builder::new()
        .name("media-dns".into())
        .spawn(lookup)
        .map_err(|_| "E_MEDIA_DNS")?;
    let began = Instant::now();
    let mut held = false;
    let mut timed_out = false;
    while !worker.is_finished() {
        timed_out |= began.elapsed() >= timeout;
        if (context.cancelled() || timed_out) && !held {
            held = true;
            (context.observer)(ProcessObservation::Held(
                "Waiting for owned DNS resolver settlement".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let answers = worker.join();
    if context.cancelled() {
        return Err("E_CANCELLED".into());
    }
    if timed_out || began.elapsed() >= timeout {
        return Err("E_MEDIA_DNS".into());
    }
    answers
        .map_err(|_| "E_MEDIA_DNS")?
        .map_err(|_| "E_MEDIA_DNS".into())
}
pub(crate) fn client_builder(
    url: &Url,
    route: &Route,
    addresses: &[SocketAddr],
) -> Result<reqwest::ClientBuilder, String> {
    let mut builder = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15));
    match route {
        Route::Direct => {
            builder = builder.resolve_to_addrs(url.host_str().ok_or("E_URL_UNSAFE")?, addresses);
        }
        Route::Proxy(value) => {
            network::parse_proxy(value, url.scheme()).map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED")?;
            if Url::parse(value)
                .map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED")?
                .fragment()
                .is_some()
            {
                return Err("E_MEDIA_PROXY_UNSUPPORTED".into());
            }
            builder =
                builder.proxy(reqwest::Proxy::all(value).map_err(|_| "E_MEDIA_PROXY_UNSUPPORTED")?);
        }
    }
    Ok(builder)
}
pub(crate) async fn waiting<T>(
    future: impl Future<Output = Result<T, reqwest::Error>>,
    control: &Control,
    idle: Duration,
) -> Result<T, String> {
    let cancelled = async {
        while !control.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    match futures::future::select(
        Box::pin(tokio::time::timeout(idle, future)),
        Box::pin(cancelled),
    )
    .await
    {
        futures::future::Either::Left((Ok(Ok(value)), _)) => Ok(value),
        futures::future::Either::Left((Ok(Err(error)), _)) => Err(if control.is_cancelled() {
            "E_CANCELLED"
        } else if error.is_timeout() {
            "E_MEDIA_TIMEOUT"
        } else {
            "E_MEDIA_HTTP"
        }
        .into()),
        futures::future::Either::Left((Err(_), _)) => Err("E_MEDIA_TIMEOUT".into()),
        futures::future::Either::Right(_) => Err("E_CANCELLED".into()),
    }
}
pub(crate) fn validate_local_mp4(path: &Path) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    fn boxes(
        file: &mut File,
        start: u64,
        end: u64,
        depth: u8,
        count: &mut usize,
        seen: &mut u8,
    ) -> Result<(), String> {
        if depth > 16 {
            return Err("E_MEDIA_CONTAINER".into());
        }
        let mut offset = start;
        while offset < end {
            *count += 1;
            if *count > 8192 || end - offset < 8 {
                return Err("E_MEDIA_CONTAINER".into());
            }
            file.seek(SeekFrom::Start(offset))
                .map_err(|_| "E_STORAGE")?;
            let mut h = [0u8; 8];
            file.read_exact(&mut h).map_err(|_| "E_MEDIA_CONTAINER")?;
            let n = u32::from_be_bytes(h[..4].try_into().unwrap());
            let kind = &h[4..8];
            let (mut size, mut header) = (n as u64, 8u64);
            if n == 1 {
                let mut large = [0u8; 8];
                file.read_exact(&mut large)
                    .map_err(|_| "E_MEDIA_CONTAINER")?;
                size = u64::from_be_bytes(large);
                header = 16;
            }
            if n == 0 {
                size = end - offset;
            }
            if size < header || size > end - offset {
                return Err("E_MEDIA_CONTAINER".into());
            }
            if matches!(kind, b"rmra" | b"rmda" | b"rdrf" | b"cmov") {
                return Err("E_MEDIA_EXTERNAL_REFERENCE".into());
            }
            if depth == 0 {
                match kind {
                    b"ftyp" => *seen |= 1,
                    b"moov" => *seen |= 2,
                    b"mdat" => *seen |= 4,
                    _ => {}
                }
            }
            if kind == b"dref" {
                if size < header + 8 {
                    return Err("E_MEDIA_EXTERNAL_REFERENCE".into());
                }
                let mut full = [0u8; 8];
                file.read_exact(&mut full)
                    .map_err(|_| "E_MEDIA_CONTAINER")?;
                let entries = u32::from_be_bytes(full[4..].try_into().unwrap());
                if entries != 1 || size != header + 20 {
                    return Err("E_MEDIA_EXTERNAL_REFERENCE".into());
                }
                let mut entry = [0u8; 12];
                file.read_exact(&mut entry)
                    .map_err(|_| "E_MEDIA_CONTAINER")?;
                if u32::from_be_bytes(entry[..4].try_into().unwrap()) != 12
                    || &entry[4..8] != b"url "
                    || &entry[8..] != [0, 0, 0, 1]
                {
                    return Err("E_MEDIA_EXTERNAL_REFERENCE".into());
                }
            } else if matches!(
                kind,
                b"moov" | b"trak" | b"mdia" | b"minf" | b"dinf" | b"edts" | b"mvex"
            ) {
                boxes(file, offset + header, offset + size, depth + 1, count, seen)?;
            }
            offset += size;
        }
        Ok(())
    }
    let metadata = std::fs::symlink_metadata(path).map_err(|_| "E_STORAGE")?;
    if !super::is_plain_file(&metadata) {
        return Err("E_MEDIA_CONTAINER".into());
    }
    let mut file = super::runtime::open_identity_file(path).map_err(|_| "E_STORAGE")?;
    let mut seen = 0;
    boxes(&mut file, 0, metadata.len(), 0, &mut 0, &mut seen)?;
    if seen != 7 {
        return Err("E_MEDIA_CONTAINER".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "public_transfer/tests.rs"]
mod tests;
