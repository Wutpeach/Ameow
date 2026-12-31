//! Fixed application identity and theme-aware tray resources from the approved exports.
use ameow_next::download::settings::TrayIconPreference;
#[cfg(target_os = "windows")]
use std::{cell::RefCell, collections::HashMap};
#[cfg(target_os = "windows")]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            WindowsAndMessaging::*,
        },
    },
};

pub fn tray_resource(preference: TrayIconPreference, night: bool) -> u16 {
    match preference {
        TrayIconPreference::FollowAppearance => {
            if night {
                102
            } else {
                101
            }
        }
        TrayIconPreference::AmeowBlue => 103,
        TrayIconPreference::Apricot => 104,
    }
}
pub fn cat_resource(appearance: ameow_next::cat_appearance::CatAppearance, night: bool) -> u16 {
    use ameow_next::cat_appearance::CatAppearance;
    match appearance {
        CatAppearance::Milk => 105, CatAppearance::Ginger => 106, CatAppearance::Soot => 107,
        CatAppearance::Huajuan => 108,
        CatAppearance::Waipi => 109,
        CatAppearance::Jojo => 110, CatAppearance::Huoguo => 111,
        classic => tray_resource(classic.tray_icon(), night),
    }
}

pub fn tray_size(requested: i32) -> i32 {
    [16, 20, 24, 32, 40, 48, 64]
        .into_iter()
        .min_by_key(|size| ((size - requested).abs(), -size))
        .unwrap()
}

#[cfg(target_os = "windows")]
struct OwnedIcon(HICON);
#[cfg(target_os = "windows")]
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}
#[cfg(target_os = "windows")]
thread_local! {
    // All windows/tray live on this UI thread; handles outlive every use until UI shutdown.
    static ICONS: RefCell<HashMap<(u16, i32), OwnedIcon>> = RefCell::new(HashMap::new());
}
#[cfg(target_os = "windows")]
pub fn load(resource: u16, size: i32) -> windows::core::Result<HICON> {
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some(icon) = icons.get(&(resource, size)) {
            return Ok(icon.0);
        }
        unsafe {
            if let Some(cat) = match resource {
                105 => Some(ameow_next::cat_appearance::CatAppearance::Milk),
                106 => Some(ameow_next::cat_appearance::CatAppearance::Ginger),
                107 => Some(ameow_next::cat_appearance::CatAppearance::Soot),
                108 => Some(ameow_next::cat_appearance::CatAppearance::Huajuan),
                109 => Some(ameow_next::cat_appearance::CatAppearance::Waipi),
                110 => Some(ameow_next::cat_appearance::CatAppearance::Jojo),
                111 => Some(ameow_next::cat_appearance::CatAppearance::Huoguo),
                _ => None,
            } {
                let icon = CreateIconFromResourceEx(cat.preview_png(false), true, 0x00030000, size, size, LR_DEFAULTCOLOR)?;
                icons.insert((resource, size), OwnedIcon(icon));
                return Ok(icon);
            }
            let module = HINSTANCE(GetModuleHandleW(None)?.0);
            // LR_SHARED caches only by resource name and can return the wrong DPI size.
            let handle = LoadImageW(
                Some(module),
                PCWSTR(resource as usize as *const u16),
                IMAGE_ICON,
                size,
                size,
                LR_DEFAULTCOLOR,
            )?;
            let icon = HICON(handle.0);
            icons.insert((resource, size), OwnedIcon(icon));
            Ok(icon)
        }
    })
}

#[cfg(target_os = "windows")]
pub fn set_window(hwnd: HWND) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            if let Ok(icon) = load(1, GetSystemMetricsForDpi(metric, dpi)) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(kind as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_os = "windows")]
    fn native_cache_keeps_requested_sizes_for_the_same_resource() {
        use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, HGDIOBJ};
        for resource in [1, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111] {
            for size in [16, 32, 20, 24, 40, 48, 64] {
                let handle = load(resource, size).expect("embedded brand icon");
                assert_eq!(handle, load(resource, size).unwrap());
                unsafe {
                    let mut info = ICONINFO::default();
                    GetIconInfo(handle, &mut info).unwrap();
                    let mut bitmap = BITMAP::default();
                    let read = GetObjectW(
                        HGDIOBJ(info.hbmColor.0),
                        std::mem::size_of::<BITMAP>() as i32,
                        Some((&mut bitmap as *mut BITMAP).cast()),
                    );
                    let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
                    let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
                    assert_ne!(read, 0);
                    assert_eq!((bitmap.bmWidth, bitmap.bmHeight), (size, size));
                }
            }
        }
    }
    #[test]
    fn theme_and_fixed_choices_resolve_independently() {
        assert_eq!(
            tray_resource(TrayIconPreference::FollowAppearance, false),
            101
        );
        assert_eq!(
            tray_resource(TrayIconPreference::FollowAppearance, true),
            102
        );
        for night in [false, true] {
            assert_eq!(tray_resource(TrayIconPreference::AmeowBlue, night), 103);
            assert_eq!(tray_resource(TrayIconPreference::Apricot, night), 104);
        }
    }
    #[test]
    fn tray_uses_exact_delivered_sizes_and_bounded_nearest_fallback() {
        for size in [16, 20, 24, 32, 40, 48, 64] {
            assert_eq!(tray_size(size), size);
        }
        assert_eq!(tray_size(18), 20);
        assert_eq!(tray_size(1), 16);
        assert_eq!(tray_size(96), 64);
    }
}
