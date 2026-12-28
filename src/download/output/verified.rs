use super::{MediaKind, VerifiedFacts};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VerifiedMedia {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub kind: MediaKind,
    pub facts: VerifiedFacts,
    #[serde(skip)]
    pub identity_guard: Option<Arc<VerifiedSource>>,
}

// Only a live verifier can issue this lease. Deserialized history and callers
// supplying their own digest must always pass through the checked copy.
#[derive(Debug)]
pub struct VerifiedSource {
    pub(super) file: fs::File,
    pub(super) metadata: fs::Metadata,
    pub(super) path: PathBuf,
    pub(super) digest: String,
    #[cfg(windows)]
    pub(super) copy_only: bool,
}

impl std::ops::Deref for VerifiedSource {
    type Target = fs::File;
    fn deref(&self) -> &Self::Target {
        &self.file
    }
}

impl VerifiedMedia {
    pub(super) fn guarded(
        path: PathBuf,
        metadata: fs::Metadata,
        sha256: String,
        file: fs::File,
    ) -> Self {
        Self {
            bytes: metadata.len(),
            identity_guard: Some(Arc::new(VerifiedSource {
                file,
                metadata,
                path: path.clone(),
                digest: sha256.clone(),
                #[cfg(windows)]
                copy_only: false,
            })),
            path,
            sha256,
            kind: MediaKind::Data,
            facts: VerifiedFacts::default(),
        }
    }

    pub(super) fn extension(&self) -> String {
        self.facts
            .extension
            .as_deref()
            .or_else(|| self.path.extension().and_then(|value| value.to_str()))
            .filter(|value| {
                !value.is_empty()
                    && value.len() < 12
                    && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            .unwrap_or(if self.kind == MediaKind::Video {
                "video"
            } else {
                "image"
            })
            .to_owned()
    }
}

impl VerifiedSource {
    pub(super) fn check(&self, media: &VerifiedMedia) -> Result<(), String> {
        if self.path != media.path
            || self.metadata.len() != media.bytes
            || self.digest != media.sha256
        {
            return Err("Verified media no longer matches its identity lease".into());
        }
        Ok(())
    }
}

pub(super) fn copy_checked(
    input: &mut fs::File,
    output: &mut fs::File,
    bytes: u64,
    digest: &str,
) -> Result<(), String> {
    use ring::digest::{Context, SHA256};
    let mut hash = Context::new(&SHA256);
    let mut copied = 0;
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let count = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Destination copy read: {e}")),
        };
        copied += count as u64;
        if copied > bytes {
            return Err("Destination copy exceeds verified length".into());
        }
        output
            .write_all(&buffer[..count])
            .map_err(|e| format!("Destination copy write: {e}"))?;
        hash.update(&buffer[..count]);
    }
    let actual: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    if copied != bytes
        || actual != digest
        || output.metadata().map_err(|e| e.to_string())?.len() != bytes
    {
        return Err("Destination staged integrity mismatch".into());
    }
    Ok(())
}
