//! A bundled release is a read-only fallback, never a key or a managed selection.
use super::*;
use release::{MANIFEST, MAX_MANIFEST, NAME, SIGNATURE};

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|_| INVALID)?;
    if !crate::download::is_plain_file(&meta) || meta.len() > limit as u64 {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::new();
    open_identity_file(path)
        .map_err(|_| INVALID)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() > limit {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

// Hold each Windows directory without delete sharing while its executable is
// leased. On macOS the existing path/handle identity is rechecked before spawn.
#[cfg(windows)]
fn pin(dir: &Path) -> Result<fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)
        .map_err(|_| INVALID)?;
    let meta = file.metadata().map_err(|_| INVALID)?;
    if !meta.is_dir() || super::super::is_link(&meta) {
        return Err(INVALID.into());
    }
    Ok(file)
}

impl Store<'_> {
    pub(super) fn bundled(
        &self,
        root: &Path,
    ) -> Result<(Proof, Release, Arc<OptionalToolLease>), String> {
        let dir = root.join("extractor");
        let dirs = [root.parent().ok_or(INVALID)?, root, dir.as_path()];
        #[cfg(windows)]
        let mut guards = Vec::new();
        for path in dirs {
            typed_safe_existing_dir(path).map_err(|_| INVALID)?;
            #[cfg(windows)]
            guards.push(pin(path)?);
        }
        let mut names = vec![MANIFEST, SIGNATURE, NAME];
        for entry in fs::read_dir(&dir).map_err(|_| INVALID)? {
            let name = entry.map_err(|_| INVALID)?.file_name();
            let i = names.iter().position(|&n| name == n).ok_or(INVALID)?;
            names.swap_remove(i);
        }
        if !names.is_empty() {
            return Err(INVALID.into());
        }
        let proof = Proof {
            manifest: String::from_utf8(read(&dir.join(MANIFEST), MAX_MANIFEST)?)
                .map_err(|_| INVALID)?,
            signature: read(&dir.join(SIGNATURE), 64)?,
        };
        let release = self.verify(&proof)?;
        let path = dir.join(NAME);
        let meta = fs::symlink_metadata(&path).map_err(|_| INVALID)?;
        if !crate::download::is_plain_file(&meta) || meta.len() != release.size {
            return Err(INVALID.into());
        }
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                return Err(INVALID.into());
            }
        }
        let mut tool = lease(&path, &release.digest)?;
        let local = Arc::get_mut(&mut tool).ok_or(INVALID)?;
        local.pinterest = release.order >= [0, 1, 1];
        local.bundled_version = Some(release.version.clone());
        #[cfg(windows)]
        let tool = {
            let mut tool = tool;
            Arc::get_mut(&mut tool).ok_or(INVALID)?._offline_dirs = guards;
            tool
        };
        Ok((proof, release, tool))
    }
}
