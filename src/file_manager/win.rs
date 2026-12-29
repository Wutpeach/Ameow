use std::{
    io,
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
};
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{SEE_MASK_CLASSNAME, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{PCWSTR, w},
};

#[cfg(test)]
mod tests;

pub(super) fn open(path: &Path) -> io::Result<()> {
    dispatch(path, |info| unsafe {
        ShellExecuteExW(info).map_err(io::Error::other)
    })
}

// Pure path handling: even a missing share goes straight to the folder verb.
fn folder_argument(path: &Path) -> io::Result<Vec<u16>> {
    let invalid = io::ErrorKind::InvalidInput;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(invalid.into());
    };
    let filesystem = match prefix.kind() {
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => path.is_absolute(),
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            !server.is_empty() && !share.is_empty()
        }
        _ => false,
    };
    if !filesystem || path.as_os_str().as_encoded_bytes().starts_with(b"/") {
        return Err(invalid.into());
    }
    let mut wide: Vec<u16> = match path.to_str() {
        Some(raw) => super::display_path(raw).encode_utf16().collect(),
        None => path.as_os_str().encode_wide().collect(),
    };
    if wide.contains(&0) {
        return Err(invalid.into());
    }
    // Keep directory syntax even if the saved name has since become a file.
    if !matches!(wide.last(), Some(92 | 47)) {
        wide.push(b'\\' as u16);
    }
    wide.push(0);
    Ok(wide)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn dispatch(
    path: &Path,
    shell: impl FnOnce(&mut SHELLEXECUTEINFOW) -> io::Result<()> + Send,
) -> io::Result<()> {
    let wide = folder_argument(path)?;
    let launch = || {
        // A worker has no message loop. Bind Folder explicitly instead of
        // resolving a file association, and leave error dialogs to Windows.
        shell(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC,
            lpClass: w!("Folder"),
            lpVerb: w!("open"),
            lpFile: PCWSTR(wide.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })
    };
    let init =
        || unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let hr = init();
    if hr == RPC_E_CHANGED_MODE {
        // An existing MTA cannot switch apartment. Dispatch once on a fresh STA.
        return std::thread::scope(|scope| {
            std::thread::Builder::new()
                .spawn_scoped(scope, || {
                    init().ok().map_err(io::Error::other)?;
                    let _apartment = Apartment;
                    launch()
                })?
                .join()
                .map_err(|_| io::Error::other("Folder worker failed"))?
        });
    }
    hr.ok().map_err(io::Error::other)?;
    let _apartment = Apartment;
    launch()
}
