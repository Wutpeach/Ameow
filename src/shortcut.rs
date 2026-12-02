//! Desktop summon preferences; native registration belongs to the GUI instance.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShortcutPreference {
    pub chord: Option<ShortcutChord>,
}
impl Default for ShortcutPreference {
    fn default() -> Self {
        Self { chord: Some(ShortcutChord { platform: ShortcutPlatform::current(), key: "f".into(),
            key_code: if cfg!(target_os = "macos") { 3 } else { 0x46 },
            control: true, alt: false, shift: true, command: false }) }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutPlatform { Windows, Macos }

impl ShortcutPlatform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") { Self::Macos } else { Self::Windows }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShortcutChord {
    pub platform: ShortcutPlatform,
    pub key: String,
    pub key_code: u16,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub command: bool,
}

impl ShortcutChord {
    pub fn supported_key(key: &str) -> bool {
        (key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric())
            || key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=11).contains(&n))
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        if !Self::supported_key(&self.key) { return Err("unsupported"); }
        let valid = match self.platform {
            ShortcutPlatform::Windows => !self.command && (self.control || self.alt)
                && Self::windows_key(&self.key) == Some(self.key_code),
            ShortcutPlatform::Macos => (self.control || self.command) && self.key_code < 128
                && ![36, 48, 51, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 111].contains(&self.key_code),
        };
        if !valid { return Err("unsupported"); }
        if !self.alt && !self.shift && matches!(self.key.as_str(), "c" | "v" | "x" | "z" | "q" | "w" | "h" | "m") {
            return Err("reserved");
        }
        Ok(())
    }
    pub fn windows_key(key: &str) -> Option<u16> {
        if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            Some(key.as_bytes()[0].to_ascii_uppercase() as u16)
        } else {
            key.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
                .filter(|n| (1..=11).contains(n)).map(|n| 0x6f + n)
        }
    }
    pub fn label(&self) -> String {
        if self.platform == ShortcutPlatform::Macos {
            let mut label = String::new();
            if self.control { label.push('⌃'); }
            if self.alt { label.push('⌥'); }
            if self.shift { label.push('⇧'); }
            if self.command { label.push('⌘'); }
            label.push_str(&self.key.to_ascii_uppercase());
            return label;
        }
        self.accessible_label().replace("Control", "Ctrl")
    }
    pub fn accessible_label(&self) -> String {
        let mut parts = Vec::new();
        if self.control { parts.push("Control".to_owned()); }
        if self.alt { parts.push(if self.platform == ShortcutPlatform::Macos { "Option" } else { "Alt" }.to_owned()); }
        if self.shift { parts.push("Shift".to_owned()); }
        if self.command { parts.push("Command".to_owned()); }
        parts.push(self.key.to_ascii_uppercase());
        parts.join("+")
    }
}

impl ShortcutPreference {
    pub fn notes_default() -> Self {
        Self { chord: Some(ShortcutChord { platform: ShortcutPlatform::current(), key: "n".into(),
            key_code: if cfg!(target_os = "macos") { 45 } else { 0x4e },
            control: true, alt: !cfg!(target_os = "macos"), shift: true, command: false }) }
    }

    pub fn conflicts_with(&self, other: &Self) -> bool {
        self.chord.as_ref().zip(other.chord.as_ref()).is_some_and(|(a, b)| {
            a.platform == b.platform && a.key_code == b.key_code
                && a.control == b.control && a.alt == b.alt
                && a.shift == b.shift && a.command == b.command
        })
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if let Some(chord) = &self.chord { chord.validate()?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chord() -> ShortcutChord {
        ShortcutChord { platform: ShortcutPlatform::Windows, key: "f9".into(), key_code: 0x78,
            control: true, alt: true, shift: false, command: false }
    }
    #[test]
    fn default_is_control_shift_f_and_an_explicit_empty_choice_stays_disabled() {
        let preference = ShortcutPreference::default();
        let default = preference.chord.as_ref().unwrap();
        assert_eq!(default.label(), if cfg!(target_os = "macos") { "⌃⇧F" } else { "Ctrl+Shift+F" });
        assert_eq!(default.accessible_label(), "Control+Shift+F");
        assert_eq!(default.platform, ShortcutPlatform::current());
        assert!(preference.validate().is_ok());
        let cleared = ShortcutPreference { chord: None };
        assert!(cleared.validate().is_ok());
        assert_eq!(serde_json::from_str::<ShortcutPreference>(&serde_json::to_string(&cleared).unwrap()).unwrap(), cleared);
        let chosen = ShortcutPreference { chord: Some(chord()) };
        assert!(chosen.validate().is_ok());
        assert_eq!(serde_json::from_str::<ShortcutPreference>(&serde_json::to_string(&chosen).unwrap()).unwrap(), chosen);
    }
    #[test]
    fn rejects_reserved_unmodified_and_mislabelled_keys() {
        for key in ["f12", "space", "tab", "escape", "é", "fn"] {
            assert!(!ShortcutChord::supported_key(key));
        }
        let mut c = chord(); c.control = false; c.alt = false;
        assert!(c.validate().is_err());
        c.control = true; c.key = "v".into(); c.key_code = 0x56;
        assert_eq!(c.validate(), Err("reserved"));
        c.alt = true; c.key_code = 0x57;
        assert!(c.validate().is_err());
    }
    #[test]
    fn notes_default_is_independent_and_uses_the_native_n_key() {
        let notes = ShortcutPreference::notes_default();
        let chord = notes.chord.as_ref().unwrap();
        assert_eq!(chord.platform, ShortcutPlatform::current());
        assert_eq!(chord.key, "n");
        assert_eq!(chord.key_code, if cfg!(target_os = "macos") { 45 } else { 0x4e });
        assert_eq!(chord.accessible_label(), if cfg!(target_os = "macos") {
            "Control+Shift+N"
        } else { "Control+Alt+Shift+N" });
        assert!(notes.validate().is_ok());
        assert!(!notes.conflicts_with(&ShortcutPreference::default()));
    }
    #[test]
    fn shortcut_conflicts_use_native_bindings_and_ignore_disabled_choices() {
        let notes = ShortcutPreference::notes_default();
        let mut same = notes.clone();
        same.chord.as_mut().unwrap().key = "N".into();
        assert!(same.validate().is_ok());
        assert!(notes.conflicts_with(&same));
        let chord = same.chord.as_mut().unwrap();
        chord.alt = !chord.alt;
        assert!(!notes.conflicts_with(&same));
        let disabled = ShortcutPreference { chord: None };
        assert!(!notes.conflicts_with(&disabled));
        assert!(!disabled.conflicts_with(&notes));
        assert!(!disabled.conflicts_with(&disabled));
    }
    #[test]
    fn platform_display_keeps_modifier_meanings_and_readable_accessibility_names() {
        let mut c = chord(); c.shift = true;
        assert_eq!(c.label(), "Ctrl+Alt+Shift+F9");
        c.platform = ShortcutPlatform::Macos; c.key_code = 101;
        assert_eq!(c.label(), "⌃⌥⇧F9");
        c.command = true;
        assert_eq!(c.label(), "⌃⌥⇧⌘F9");
        assert_eq!(c.accessible_label(), "Control+Option+Shift+Command+F9");
        assert!(c.control && c.alt && c.shift && c.command);
    }
}
