use super::*;
use std::path::Path;

#[cfg(windows)]
fn drop_list(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0, 0]).collect()
}

#[cfg(windows)]
pub(super) fn copy(path: &Path, window: &Window) -> Result<(), String> {
    use windows::Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_HDROP,
        },
        UI::Shell::DROPFILES,
    };
    struct Memory(HGLOBAL);
    impl Drop for Memory {
        fn drop(&mut self) {
            unsafe {
                let _ = GlobalFree(Some(self.0));
            }
        }
    }
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    let paths = drop_list(path);
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let hwnd = native_handle(window)?;
    unsafe {
        let block = Memory(
            GlobalAlloc(
                GMEM_MOVEABLE,
                std::mem::size_of::<DROPFILES>() + paths.len() * 2,
            )
            .map_err(|e| e.to_string())?,
        );
        let ptr = GlobalLock(block.0).cast::<DROPFILES>();
        if ptr.is_null() {
            return Err("File clipboard memory unavailable".into());
        }
        ptr.write(header);
        std::ptr::copy_nonoverlapping(paths.as_ptr(), ptr.add(1).cast::<u16>(), paths.len());
        let _ = GlobalUnlock(block.0);
        OpenClipboard(Some(hwnd)).map_err(|e| e.to_string())?;
        let _clipboard = Clipboard;
        EmptyClipboard().map_err(|e| e.to_string())?;
        SetClipboardData(u32::from(CF_HDROP.0), Some(HANDLE(block.0.0)))
            .map_err(|e| e.to_string())?;
        std::mem::forget(block);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(super) fn copy(path: &Path, _window: &Window) -> Result<(), String> {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::NSString;
    use std::fmt::Write;
    let mut url = String::from("file://");
    for byte in path.as_os_str().as_encoded_bytes().iter().copied() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(char::from(byte))
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    if board.setString_forType(
        &NSString::from_str(&url),
        &NSString::from_str("public.file-url"),
    ) {
        Ok(())
    } else {
        Err("Pasteboard rejected file URL".into())
    }
}

#[cfg(all(test, windows))]
#[::core::prelude::v1::test]
fn file_copy_uses_a_double_terminated_unicode_list() {
    let name = r"D:录制 01.mp4";
    let data = drop_list(Path::new(name));
    assert_eq!(&data[data.len() - 2..], &[0, 0]);
    assert_eq!(String::from_utf16(&data[..data.len() - 2]).unwrap(), name);
}
