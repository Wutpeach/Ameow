use std::{
    fs, io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, Prefix},
};
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{
                SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{PCWSTR, w},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
};

#[cfg(test)]
mod tests;

pub(super) fn open(path: &Path) -> io::Result<()> {
    dispatch(
        path,
        |info| unsafe { ShellExecuteExW(info).map_err(io::Error::other) },
        |path| super::command(path).spawn().map(|_| ()),
    )
}

// Only strip a verbatim drive prefix when ordinary Win32 parsing preserves every component.
fn plain_drive(path: &Path) -> Option<&str> {
    let raw = path.to_str()?;
    let s = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    if raw.encode_utf16().count() >= 260
        || !matches!(s.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..])
    {
        return None;
    }
    let tail = &s[3..];
    if !tail.is_empty() {
        for part in tail.strip_suffix('\\').unwrap_or(tail).split('\\') {
            let stem = part.split('.').next()?.trim_end().to_ascii_uppercase();
            if part.is_empty()
                || part.ends_with(['.', ' '])
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"/|?*".contains(c))
                || matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && matches!(
                        &stem[3..],
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    ))
            {
                return None;
            }
        }
    }
    Some(s)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn dispatch(
    path: &Path,
    shell: impl FnOnce(&mut SHELLEXECUTEINFOW) -> io::Result<()>,
    explorer: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    if !path.is_absolute()
        || path.as_os_str().as_encoded_bytes().starts_with(b"/")
        || !matches!(
            prefix.kind(),
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
        )
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !fs::metadata(path)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    let Some(dir) = plain_drive(path) else {
        return explorer(path);
    };
    let root = [dir.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return explorer(path);
    }

    // Hold the directory without delete sharing through the shell call.
    let guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = guard.metadata()?;
    if !meta.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return explorer(path);
    }

    // GPUI workers have no message pump and may already belong to an MTA.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    if hr == RPC_E_CHANGED_MODE {
        return explorer(path);
    }
    hr.ok().map_err(io::Error::other)?;
    let _apartment = Apartment;
    let wide: Vec<_> = dir.encode_utf16().chain([0]).collect();
    // Bind the Folder verb explicitly, even if the name changes after handoff.
    // Never retry a dispatched request: the shell may already be opening it.
    shell(&mut SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpClass: w!("Folder"),
        lpVerb: w!("open"),
        lpFile: PCWSTR(wide.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    })
}
