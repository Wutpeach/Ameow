use crate::capture_annotation::{Style, Tool};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Defaults {
    pub styles: [Style; 8],
    pub region: Tool,
    pub pen: Tool,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Defaults {
    fn default() -> Self {
        Self {
            styles: std::array::from_fn(|index| {
                let mut style = Style::default();
                if index == Tool::Highlight as usize {
                    style.width = 16.;
                    style.color = [255, 218, 56, 255];
                }
                style
            }),
            region: Tool::RegionOutline,
            pen: Tool::Pen,
            extra: BTreeMap::new(),
        }
    }
}
pub(super) struct DefaultsStore {
    pub value: Defaults,
    path: PathBuf,
}
impl DefaultsStore {
    pub fn open(root: &std::path::Path) -> Result<Self, String> {
        let path = root.join("capture-properties.json");
        let value: Defaults = match std::fs::read(&path) {
            Ok(bytes) if bytes.len() <= 65536 => serde_json::from_slice(&bytes)
                .map_err(|e| format!("E_CAPTURE_PROPERTIES_READ: {e}"))?,
            Ok(_) => return Err("E_CAPTURE_PROPERTIES_READ: properties exceed 64 KiB".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Defaults::default(),
            Err(e) => return Err(format!("E_CAPTURE_PROPERTIES_READ: {e}")),
        };
        if !matches!(
            value.region,
            Tool::RegionOutline | Tool::RegionFill | Tool::Mosaic
        ) || !matches!(value.pen, Tool::Pen | Tool::Highlight)
            || value.styles.iter().any(|s| {
                !s.width.is_finite()
                    || !(1. ..=256.).contains(&s.width)
                    || !s.font_size.is_finite()
                    || !(4. ..=512.).contains(&s.font_size)
                    || !(2..=256).contains(&s.mosaic_size)
                    || s.font_family.len() > 1024
            })
        {
            return Err("E_CAPTURE_PROPERTIES_READ: invalid properties".into());
        }
        Ok(Self { value, path })
    }
    pub fn save(&mut self, value: Defaults) -> Result<(), String> {
        let parent = self.path.parent().ok_or("Missing properties directory")?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?)
            .and_then(|()| file.as_file().sync_all())
            .map_err(|e| format!("E_CAPTURE_PROPERTIES_SAVE: {e}"))?;
        file.persist(&self.path)
            .map_err(|e| format!("E_CAPTURE_PROPERTIES_SAVE: {e}"))?;
        self.value = value;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn properties_survive_reopen_without_changing_existing_annotations() {
        let root = tempfile::tempdir().unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        let old = crate::capture_annotation::Annotation::new(
            Tool::Arrow,
            Default::default(),
            store.value.styles[0].clone(),
        );
        let mut next = store.value.clone();
        next.styles[0].width = 9.;
        next.region = Tool::Mosaic;
        store.save(next).unwrap();
        let restored = DefaultsStore::open(root.path()).unwrap();
        assert_eq!(restored.value.styles[0].width, 9.);
        assert_eq!(restored.value.region, Tool::Mosaic);
        assert_eq!(old.style.width, 3.);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[test]
    fn corrupt_defaults_are_preserved() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        std::fs::write(&path, b"broken").unwrap();
        assert!(DefaultsStore::open(root.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    }
    #[test]
    fn failed_save_does_not_publish_defaults_and_unknown_fields_survive() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("capture-properties.json");
        std::fs::write(&path, br#"{"future":{"value":7}}"#).unwrap();
        let mut store = DefaultsStore::open(root.path()).unwrap();
        let mut next = store.value.clone();
        next.styles[0].width = 11.;
        store.save(next.clone()).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"]["value"], 7);
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        next.styles[0].width = 21.;
        assert!(store.save(next).is_err());
        assert_eq!(store.value.styles[0].width, 11.);
    }
}
