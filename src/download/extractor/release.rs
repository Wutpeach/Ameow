//! Only a verified manifest can select the versioned GitHub asset. No URL, path,
//! public key or executable name is accepted from the wire or the local selection.
use super::*;
use crate::download::network::{self, Route};
use ring::signature;
use serde::Deserialize;

const BASE: &str = "https://github.com/Wutpeach/ameow-extractor-releases/releases";
pub(super) const SIGNATURE: &str = "extractor-v1.json.sig";
pub(super) const MANIFEST: &str = "extractor-v1.json";
#[cfg(windows)]
pub(super) const NAME: &str = "ameow-extractor-windows-x86_64.exe";
#[cfg(target_os = "macos")]
pub(super) const NAME: &str = "ameow-extractor-macos-aarch64";
pub(super) const MAX_MANIFEST: usize = 8192;
const MAX_ASSET: usize = 32 * 1024 * 1024;

// Independent of app updates. Neither the network nor the offline bundle supplies this key.
// SHA-256 of the raw public key: 50458cbf06c8794e0b37e0a246d5d9bfae2a575b94789a6e0ecd7fd9e6ac49d4
pub(super) const PRODUCTION: Option<Anchor> = Some(Anchor {
    key: [
        43, 189, 147, 160, 184, 227, 201, 81, 235, 86, 76, 244, 184, 35, 87, 149, 54, 184, 199,
        106, 4, 232, 138, 54, 226, 235, 147, 46, 228, 251, 132, 83,
    ],
    minimum_sequence: 1,
    minimum_version: [0, 1, 0],
});
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    pub key: [u8; 32],
    pub minimum_sequence: u64,
    pub minimum_version: [u32; 3],
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Proof {
    pub manifest: String,
    pub signature: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    component: String,
    sequence: u64,
    version: String,
    protocol: u32,
    min_ameow: String,
    windows: Asset,
    macos: Asset,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    size: u64,
    sha256: String,
}
impl Asset {
    fn valid(&self) -> bool {
        (1..=MAX_ASSET as u64).contains(&self.size)
            && self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }
}
pub(super) fn triplet(s: &str) -> Result<[u32; 3], String> {
    let mut parts = s.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let part = parts.next().ok_or(INVALID)?;
        *n = part.parse().map_err(|_| INVALID)?;
        if n.to_string() != part {
            return Err(INVALID.into());
        }
    }
    if parts.next().is_some() {
        return Err(INVALID.into());
    }
    Ok(out)
}
impl Anchor {
    pub(super) fn verify(&self, proof: &Proof) -> Result<Release, String> {
        if self.key == [0; 32] || proof.manifest.len() > MAX_MANIFEST || proof.signature.len() != 64
        {
            return Err(INVALID.into());
        }
        signature::UnparsedPublicKey::new(&signature::ED25519, self.key)
            .verify(proof.manifest.as_bytes(), &proof.signature)
            .map_err(|_| "E_EXTRACTOR_SIGNATURE")?;
        self.decode(proof)
    }
    pub(super) fn decode(&self, proof: &Proof) -> Result<Release, String> {
        let m: Manifest = serde_json::from_str(&proof.manifest).map_err(|_| INVALID)?;
        let version = triplet(&m.version)?;
        if m.schema != 1
            || m.component != "ameow-extractor"
            || m.protocol != 1
            || m.sequence == 0
            || m.sequence < self.minimum_sequence
            || version < self.minimum_version
            || triplet(&m.min_ameow)? > triplet(env!("CARGO_PKG_VERSION"))?
            || !m.windows.valid()
            || !m.macos.valid()
        {
            return Err("E_EXTRACTOR_INCOMPATIBLE".into());
        }
        let asset = if cfg!(windows) { m.windows } else { m.macos };
        Ok(Release {
            version: m.version,
            order: version,
            sequence: m.sequence,
            size: asset.size,
            digest: asset.sha256.to_ascii_uppercase(),
        })
    }
}

pub(super) trait Source {
    fn get(&self, url: &str, limit: usize, control: &Control) -> Result<Vec<u8>, String>;
}
pub(super) fn latest(source: &dyn Source, control: &Control) -> Result<Proof, String> {
    let url = format!("{BASE}/latest/download/{MANIFEST}");
    let manifest =
        String::from_utf8(source.get(&url, MAX_MANIFEST, control)?).map_err(|_| INVALID)?;
    let signature = source.get(&format!("{url}.sig"), 64, control)?;
    Ok(Proof {
        manifest,
        signature,
    })
}
pub(super) fn binary(
    source: &dyn Source,
    release: &Release,
    control: &Control,
) -> Result<Vec<u8>, String> {
    source.get(
        &format!("{BASE}/download/v{}/{NAME}", release.version),
        release.size as usize,
        control,
    )
}
fn allowed(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.port().is_none()
        && match url.host_str() {
            Some("github.com") => url
                .path()
                .starts_with("/Wutpeach/ameow-extractor-releases/releases/"),
            Some("release-assets.githubusercontent.com") => true,
            _ => false,
        }
}
const NETWORK: &str = "E_EXTRACTOR_NETWORK";
pub(super) struct Github;
impl Source for Github {
    fn get(&self, url: &str, limit: usize, control: &Control) -> Result<Vec<u8>, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| NETWORK)?;
        runtime.block_on(async {
            let mut request = Box::pin(fetch(url, limit, control));
            loop {
                check(control)?;
                // Dropping the future also cancels a stalled header/body read.
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(100), &mut request).await
                {
                    return result;
                }
            }
        })
    }
}
async fn fetch(url: &str, limit: usize, control: &Control) -> Result<Vec<u8>, String> {
    let mut url = url::Url::parse(url).map_err(|_| NETWORK)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(45);
    for _ in 0..8 {
        check(control)?;
        if !allowed(&url) {
            return Err(NETWORK.into());
        }
        let route = network::resolve(url.as_str()).map_err(|_| NETWORK)?;
        let mut client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(
                deadline
                    .checked_duration_since(std::time::Instant::now())
                    .ok_or(NETWORK)?,
            );
        if let Route::Proxy(proxy) = route {
            client = client.proxy(reqwest::Proxy::all(proxy).map_err(|_| NETWORK)?);
        }
        let mut response = client
            .build()
            .map_err(|_| NETWORK)?
            .get(url.clone())
            .header(reqwest::header::USER_AGENT, "Ameow")
            .send()
            .await
            .map_err(|_| NETWORK)?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or(NETWORK)?;
            url = url.join(location).map_err(|_| NETWORK)?;
            continue;
        }
        if response.status() != reqwest::StatusCode::OK
            || response.content_length().is_some_and(|s| s > limit as u64)
        {
            return Err(NETWORK.into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
            check(control)?;
            if chunk.len() > limit - bytes.len() {
                return Err(INVALID.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err(NETWORK.into())
}

#[test]
fn extractor_redirects_stay_on_the_public_release_service() {
    for (input, expected) in [
        (format!("{BASE}/latest/download/{MANIFEST}"), true),
        (
            "https://release-assets.githubusercontent.com/item?sig=example".into(),
            true,
        ),
        (
            "http://release-assets.githubusercontent.com/item".into(),
            false,
        ),
        (
            "https://github.com/other/project/releases/download/v1/file".into(),
            false,
        ),
        ("https://github.com@localhost/path".into(), false),
        ("https://example.org/".into(), false),
        (
            "https://release-assets.githubusercontent.com:1443/item".into(),
            false,
        ),
    ] {
        assert_eq!(allowed(&url::Url::parse(&input).unwrap()), expected);
    }
}
