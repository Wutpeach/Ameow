use super::output_names::collision_suffix;
pub use super::output_names::{collection_directory, media_basename, safe_filename};
use super::{
    contract::{MediaKind, VerifiedFacts},
    runtime::hash,
};
#[path = "output/verified.rs"]
mod verified;
use std::{
    fs::{self, OpenOptions},
    io::Seek,
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::Arc,
};
pub use verified::{VerifiedMedia, VerifiedSource};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_INFO, FILE_RENAME_INFO, FILE_RENAME_INFO_0, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileDispositionInfo, FileIdInfo, FileRenameInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx, MoveFileW, SetFileInformationByHandle,
};

pub fn move_no_replace(source: &Path, destination: &Path) -> Result<(), std::io::Error> {
    let a: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe { MoveFileW(a.as_ptr(), b.as_ptr()) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
pub fn verify_data(path: &Path, workspace: &Path) -> Result<VerifiedMedia, String> {
    let path_metadata =
        fs::symlink_metadata(path).map_err(|e| format!("Final media identity: {e}"))?;
    if !path_metadata.is_file() || path_metadata.file_attributes() & 0x400 != 0 {
        return Err("Final media is not a regular non-reparse file".into());
    }
    let mut identity_guard = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| format!("Final media identity lease: {e}"))?;
    let metadata = identity_guard
        .metadata()
        .map_err(|e| format!("Final media missing: {e}"))?;
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    if !metadata.is_file()
        || metadata.file_attributes() & 0x400 != 0
        || metadata.len() == 0
        || !canonical.starts_with(workspace.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("Final media is not one owned, nonempty regular file".into());
    }
    let sha256 = hash(&mut identity_guard)?;
    Ok(VerifiedMedia::guarded(
        canonical,
        metadata,
        sha256,
        identity_guard,
    ))
}

// External producers close their output without promising a durable flush.
// Windows requires write access for FlushFileBuffers, so do this before the
// read-only verification lease. Resume and already-synced transfers use verify_data.
pub(super) fn verify_workspace_data(
    path: &Path,
    workspace: &Path,
) -> Result<VerifiedMedia, String> {
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(workspace.canonicalize().map_err(|e| e.to_string())?) {
        return Err("Final media escaped workspace".into());
    }
    let Ok(output) = OpenOptions::new()
        .write(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    else {
        // Read-only inputs can still be delivered through a synced copy.
        let mut media = verify_data(path, workspace)?;
        if let Some(guard) = media.identity_guard.as_mut().and_then(Arc::get_mut) {
            guard.copy_only = true;
        }
        return Ok(media);
    };
    if !super::is_plain_file(&output.metadata().map_err(|e| e.to_string())?) {
        return Err("Workspace output is not regular media".into());
    }
    output
        .sync_all()
        .map_err(|e| format!("Workspace output sync: {e}"))?;
    let synced = file_id(&output).ok();
    drop(output);
    let media = verify_data(path, workspace)?;
    if let Some(id) = synced
        && id
            != file_id(
                media
                    .identity_guard
                    .as_deref()
                    .ok_or("Missing verification lease")?,
            )?
    {
        return Err("Workspace output changed after sync".into());
    }
    Ok(media)
}

#[derive(PartialEq)]
pub(super) struct FileId(u64, [u8; 16]);

pub(super) fn file_id(file: &fs::File) -> Result<FileId, String> {
    let mut info: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(FileId(info.VolumeSerialNumber, info.FileId.Identifier))
}

fn single_link(file: &fs::File) -> bool {
    let mut info = unsafe { std::mem::zeroed() };
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0 && info.nNumberOfLinks == 1
    }
}

fn directory_guard(destination: &Path) -> Result<fs::File, String> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(destination)
        .map_err(|e| format!("Destination directory lease: {e}"))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
        return Err("Destination directory identity changed".into());
    }
    Ok(file)
}

struct Handoff {
    directory: fs::File,
    source: Arc<VerifiedSource>,
}

impl Handoff {
    fn prepare(media: &mut VerifiedMedia, destination: &Path) -> Result<Option<Self>, String> {
        let Some(source) = &mut media.identity_guard else {
            return Ok(None);
        };
        let Some(guard) = Arc::get_mut(source) else {
            return Ok(None);
        };
        if guard.copy_only {
            return Ok(None);
        }
        let Ok(directory) = directory_guard(destination) else {
            return Ok(None);
        };
        let (Ok(id), Ok(target)) = (file_id(guard), file_id(&directory)) else {
            return Ok(None);
        };
        if id.0 != target.0 || !single_link(guard) {
            return Ok(None);
        }

        // Never close the last deny-write handle. The intermediate handle allows
        // DELETE so that the final handle can acquire rename rights. Pin the file
        // ID on both sides of this transition, including the replaceable path.
        let bridge = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&guard.path)
            .map_err(|e| e.to_string())?;
        if file_id(&bridge)? != id {
            return Err("Verified source identity changed".into());
        }
        guard.file = bridge;
        let Ok(rename) = OpenOptions::new()
            .access_mode(0x80000000 | DELETE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&guard.path)
        else {
            let read = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&guard.path)
                .map_err(|e| e.to_string())?;
            if file_id(&read)? != id {
                return Err("Verified source identity changed".into());
            }
            guard.file = read;
            return Ok(None);
        };
        if file_id(&rename)? != id || !single_link(&rename) {
            return Err("Verified source changed during lease transfer".into());
        }
        guard.file = rename;
        Ok(Some(Self {
            directory,
            source: Arc::clone(source),
        }))
    }
}
#[must_use = "Owned stages require explicit cleanup or successful publication"]
pub struct DestinationStage {
    pub path: PathBuf,
    pub extension: String,
    owned: bool,
    file: Option<fs::File>,
    validated: bool,
    delete_requested: bool,
    handoff: Option<Handoff>,
}
impl DestinationStage {
    pub(crate) fn create_owned(
        media: &mut VerifiedMedia,
        destination: &Path,
        job: u64,
    ) -> Result<Self, String> {
        if let Some(guard) = &media.identity_guard {
            guard.check(media)?;
        }
        let Some(handoff) = Handoff::prepare(media, destination)? else {
            return Self::create(media, destination, job);
        };
        Ok(Self {
            path: media.path.clone(),
            extension: media.extension(),
            owned: true,
            file: Some(handoff.source.try_clone().map_err(|e| e.to_string())?),
            handoff: Some(handoff),
            validated: false,
            delete_requested: false,
        })
    }

    pub fn create(media: &VerifiedMedia, destination: &Path, job: u64) -> Result<Self, String> {
        let extension = media.extension();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let path = destination.join(format!(".ameow-{job}-{nonce}.partial"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .access_mode(0x80000000 | 0x40000000 | DELETE)
            .share_mode(1)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("Destination exclusive staging: {e}"))?;
        Ok(Self {
            path,
            extension,
            owned: true,
            file: Some(file),
            validated: false,
            delete_requested: false,
            handoff: None,
        })
    }
    pub fn fill(&mut self, media: &VerifiedMedia) -> Result<(), String> {
        self.validated = false;
        if let Some(guard) = &media.identity_guard {
            guard.check(media)?;
        }
        if let Some(handoff) = &self.handoff {
            handoff.source.check(media)?;
            self.validated = true;
            return Ok(());
        }
        let out = self
            .file
            .as_mut()
            .ok_or("Destination staging handle unavailable")?;
        let mut input = match &media.identity_guard {
            Some(guard) => guard.try_clone(),
            None => fs::File::open(&media.path),
        }
        .map_err(|e| format!("Settled source read: {e}"))?;
        input.rewind().map_err(|e| e.to_string())?;
        out.set_len(0).map_err(|e| e.to_string())?;
        out.rewind().map_err(|e| e.to_string())?;
        verified::copy_checked(&mut input, out, media.bytes, &media.sha256)?;
        out.sync_all()
            .map_err(|e| format!("Destination flush: {e}"))?;
        self.validated = true;
        Ok(())
    }
    pub fn owned_path(&self) -> Option<&Path> {
        (self.owned && self.handoff.is_none()).then_some(self.path.as_path())
    }
    pub fn cleanup(&mut self) -> Result<(), String> {
        if !self.owned {
            return Ok(());
        }
        if self.handoff.take().is_some() {
            // Until the final rename the source still belongs to the workspace.
            self.file.take();
            self.owned = false;
            return Ok(());
        }
        if self.delete_requested {
            return self.confirm_deleted();
        }
        let file = self
            .file
            .as_ref()
            .ok_or("Owned destination stage identity handle missing")?;
        let delete = FILE_DISPOSITION_INFO { DeleteFile: true };
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&delete as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        } == 0
        {
            return Err(format!(
                "Destination owned partial cleanup retained {}: {}",
                self.path.display(),
                std::io::Error::last_os_error()
            ));
        }
        self.file.take();
        self.delete_requested = true;
        self.confirm_deleted()
    }
    fn confirm_deleted(&mut self) -> Result<(), String> {
        match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.owned = false;
                Ok(())
            }
            Ok(_) => Err(format!(
                "Destination deletion remains pending; exact path retained {}",
                self.path.display()
            )),
            Err(error) => Err(format!(
                "Destination deletion absence not established {}: {error}",
                self.path.display()
            )),
        }
    }
    // Caller holds the single coordinator lock across cancellation check, this move, and Success.
    pub fn publish(&mut self, destination: &Path, base: &str) -> Result<PathBuf, String> {
        if !self.owned || !self.validated {
            return Err("Destination stage is not owned and verified".into());
        }
        if let Some(handoff) = &self.handoff {
            if file_id(&directory_guard(destination)?)? != file_id(&handoff.directory)?
                || !single_link(&handoff.source)
            {
                return Err("Destination or verified source identity changed".into());
            }
        }
        let safe = safe_filename(base);
        if safe.is_empty() {
            return Err("Final filename identity empty".into());
        }
        for collision in 0..10000 {
            let suffix = collision_suffix(collision);
            let final_path = destination.join(format!("{safe}{suffix}.{}", self.extension));
            match rename_owned(
                self.file
                    .as_ref()
                    .ok_or("Owned destination identity missing")?,
                &final_path,
            ) {
                Ok(()) => {
                    self.owned = false;
                    self.handoff.take();
                    self.path = final_path.clone();
                    self.file.take();
                    return Ok(final_path);
                }
                Err(e) if matches!(e.raw_os_error(), Some(80) | Some(183)) => continue,
                Err(e) => return Err(format!("Destination atomic no-replace publish: {e}")),
            }
        }
        Err("Destination collision bound exceeded".into())
    }
}
fn rename_owned(file: &fs::File, destination: &Path) -> Result<(), std::io::Error> {
    // FileName is NUL-terminated; FileNameLength excludes that terminator. Include it in the
    // API buffer even when the counted filename exactly fills the aligned allocation.
    let name: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let size = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + name.len() * 2;
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    unsafe {
        (*info).Anonymous = FILE_RENAME_INFO_0 {
            ReplaceIfExists: false,
        };
        (*info).RootDirectory = std::ptr::null_mut();
        (*info).FileNameLength = ((name.len() - 1) * 2) as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
            name.len(),
        );
        if SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            info.cast(),
            size as u32,
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "output/handoff_tests.rs"]
mod handoff_tests;
