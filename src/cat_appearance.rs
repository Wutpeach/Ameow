//! One cat identity across native surfaces and additive browser settings.
use crate::{desktop_preferences::Cat, download::settings::TrayIconPreference};
use serde::{Deserialize, Serialize};

pub fn system_theme_is_dark() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let key: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize".encode_utf16().chain(Some(0)).collect();
        let name: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain(Some(0)).collect();
        let mut light: u32 = 1;
        let mut length = std::mem::size_of_val(&light) as u32;
        let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD,
            std::ptr::null_mut(), (&mut light as *mut u32).cast(), &mut length) };
        return result == 0 && light == 0;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSString, NSUserDefaults};
        NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str("AppleInterfaceStyle"))
            .is_some_and(|style| style.to_string() == "Dark")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    false
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatAppearance {
    #[default]
    Classic,
    AmeowBlue,
    Apricot,
    Milk,
    Ginger,
    Soot,
    Huajuan,
    Waipi,
    Jojo,
    Huoguo,
}

impl CatAppearance {
    pub const fn preview_png(self, night: bool) -> &'static [u8] {
        match self {
            Self::Classic if night => include_bytes!("../assets/cat-appearance/classic-dark.png"),
            Self::Classic => include_bytes!("../assets/cat-appearance/classic-light.png"),
            Self::AmeowBlue => include_bytes!("../assets/cat-appearance/ameow-blue.png"),
            Self::Apricot => include_bytes!("../assets/cat-appearance/apricot.png"),
            Self::Milk => include_bytes!("../assets/cat-appearance/milk.png"),
            Self::Ginger => include_bytes!("../assets/cat-appearance/ginger.png"),
            Self::Soot => include_bytes!("../assets/cat-appearance/soot.png"),
            Self::Huajuan => include_bytes!("../assets/cat-appearance/huajuan.png"),
            Self::Waipi => include_bytes!("../assets/cat-appearance/waipi.png"),
            Self::Jojo => include_bytes!("../assets/cat-appearance/jojo.png"),
            Self::Huoguo => include_bytes!("../assets/cat-appearance/huoguo.png"),
        }
    }
    pub const ALL: [Self; 10] = [Self::Classic, Self::AmeowBlue, Self::Apricot, Self::Milk, Self::Ginger, Self::Soot, Self::Huajuan, Self::Waipi, Self::Jojo, Self::Huoguo];
    pub const fn index(self) -> usize { self as usize }
    pub const fn is_classic(self) -> bool { matches!(self, Self::Classic | Self::AmeowBlue | Self::Apricot) }
    pub const fn dark_coat(self) -> bool { matches!(self, Self::Soot | Self::Huajuan | Self::Waipi | Self::Jojo) }
    pub const fn tray_icon(self) -> TrayIconPreference {
        match self {
            Self::AmeowBlue => TrayIconPreference::AmeowBlue,
            Self::Apricot => TrayIconPreference::Apricot,
            _ => TrayIconPreference::FollowAppearance,
        }
    }
    pub const fn from_tray(tray: TrayIconPreference) -> Self {
        match tray {
            TrayIconPreference::FollowAppearance => Self::Classic,
            TrayIconPreference::AmeowBlue => Self::AmeowBlue,
            TrayIconPreference::Apricot => Self::Apricot,
        }
    }
    pub const fn legacy_cat(self) -> Cat {
        match self { Self::Milk => Cat::Milk, Self::Ginger => Cat::Ginger, _ => Cat::Soot }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_wire_choices_are_stable_and_legacy_cat_encoding_stays_numeric() {
        for (index, (appearance, wire)) in CatAppearance::ALL.into_iter().zip(["classic", "ameow_blue", "apricot", "milk", "ginger", "soot", "huajuan", "waipi", "jojo", "huoguo"]).enumerate() {
            assert_eq!(appearance.index(), index);
            assert_eq!(serde_json::to_value(appearance).unwrap(), wire);
            assert_eq!(serde_json::from_value::<CatAppearance>(serde_json::json!(wire)).unwrap(), appearance);
            assert!(serde_json::from_value::<TrayIconPreference>(serde_json::to_value(appearance.tray_icon()).unwrap()).is_ok());
        }
        assert!(serde_json::from_value::<CatAppearance>(serde_json::json!("future_cat")).is_err());
        assert_eq!(serde_json::to_value(Cat::Soot).unwrap(), 2);
    }
    #[test]
    fn actual_previews_are_visible_and_only_classic_changes_with_theme() {
        for appearance in CatAppearance::ALL {
            let bytes = appearance.preview_png(false);
            let image = image::load_from_memory(bytes).unwrap().into_rgba8();
            assert_eq!(image.dimensions(), (60, 60));
            assert!(image.pixels().filter(|p| p[3] > 0).count() > 300);
            if appearance == CatAppearance::Classic { assert_ne!(bytes, appearance.preview_png(true)); }
            else { assert_eq!(bytes, appearance.preview_png(true)); }
        }
    }
}
