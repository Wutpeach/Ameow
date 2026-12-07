use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Folder,
    Screenshot,
    Recording,
    Notes,
    Settings,
}
impl Tool {
    pub const ALL: [Self; 5] = [
        Self::Folder,
        Self::Screenshot,
        Self::Recording,
        Self::Notes,
        Self::Settings,
    ];
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolbarEntry {
    pub tool: Tool,
    pub visible: bool,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl ToolbarEntry {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            visible: true,
            extra: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub reduced_motion: bool,
    pub toolbar: Vec<ToolbarEntry>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            reduced_motion: false,
            toolbar: Tool::ALL.into_iter().map(ToolbarEntry::new).collect(),
            extra: BTreeMap::new(),
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        if self.toolbar.len() != Tool::ALL.len()
            || Tool::ALL.iter().any(|tool| {
                self.toolbar
                    .iter()
                    .filter(|entry| entry.tool == *tool)
                    .count()
                    != 1
            })
        {
            return Err(
                "E_DESKTOP_SETTINGS: toolbar must contain each of the five tools once".into(),
            );
        }
        Ok(())
    }
    pub fn visible_tools(&self) -> Vec<Tool> {
        self.toolbar
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.tool)
            .collect()
    }
    pub fn reset_toolbar(&mut self) {
        self.toolbar = Tool::ALL
            .into_iter()
            .map(|tool| {
                let mut entry = self
                    .toolbar
                    .iter()
                    .find(|entry| entry.tool == tool)
                    .cloned()
                    .unwrap_or_else(|| ToolbarEntry::new(tool));
                entry.visible = true;
                entry
            })
            .collect();
    }
    pub fn load(root: &Path) -> Result<Self, String> {
        match std::fs::read(root.join("desktop-preferences.json")) {
            Ok(bytes) if bytes.len() <= 64 * 1024 => {
                let result: Self = serde_json::from_slice(&bytes)
                    .map_err(|error| format!("E_DESKTOP_SETTINGS_READ: {error}"))?;
                result.validate()?;
                Ok(result)
            }
            Ok(_) => Err("E_DESKTOP_SETTINGS_READ: preferences exceed 64 KiB".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("E_DESKTOP_SETTINGS_READ: {error}")),
        }
    }
    pub fn persist(&self, root: &Path) -> Result<(), String> {
        self.validate()?;
        std::fs::create_dir_all(root)
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        let mut file = tempfile::NamedTempFile::new_in(root)
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        if bytes.len() > 64 * 1024 {
            return Err("E_DESKTOP_SETTINGS_SAVE: preferences exceed 64 KiB".into());
        }
        file.write_all(&bytes)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        file.persist(root.join("desktop-preferences.json"))
            .map_err(|error| format!("E_DESKTOP_SETTINGS_SAVE: {error}"))?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pretty_print_expansion_cannot_make_saved_preferences_unreadable() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs
            .extra
            .insert("future".into(), serde_json::json!(vec![0; 10_000]));
        let compact = serde_json::to_vec(&prefs).unwrap();
        assert!(compact.len() < 64 * 1024);
        let path = root.path().join("desktop-preferences.json");
        std::fs::write(&path, &compact).unwrap();
        let mut next = Preferences::load(root.path()).unwrap();
        next.reduced_motion = true;
        assert!(next.persist(root.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), compact);
        assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
    }
    #[test]
    fn reordered_hidden_tools_and_unknown_fields_survive_restart() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs.toolbar.reverse();
        prefs.toolbar[0].visible = false;
        prefs.reduced_motion = true;
        prefs
            .extra
            .insert("future".into(), serde_json::json!({"keep":true}));
        prefs.toolbar[0]
            .extra
            .insert("future_tool".into(), serde_json::json!({"keep":true}));
        prefs.persist(root.path()).unwrap();
        assert_eq!(Preferences::load(root.path()).unwrap(), prefs);
        assert_eq!(
            prefs.visible_tools(),
            vec![Tool::Notes, Tool::Recording, Tool::Screenshot, Tool::Folder]
        );
        prefs
            .toolbar
            .iter_mut()
            .for_each(|entry| entry.visible = false);
        prefs.persist(root.path()).unwrap();
        assert!(
            Preferences::load(root.path())
                .unwrap()
                .visible_tools()
                .is_empty()
        );
    }
    #[test]
    fn invalid_layout_does_not_replace_saved_preferences() {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs.persist(root.path()).unwrap();
        prefs.toolbar[1].tool = Tool::Folder;
        assert!(prefs.persist(root.path()).is_err());
        assert_eq!(
            Preferences::load(root.path()).unwrap(),
            Preferences::default()
        );
    }
}
