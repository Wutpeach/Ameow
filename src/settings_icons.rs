use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

gpui_kit_assets::icon_assets!(
    KitSettingsAssets,
    [
        Keyboard,
        LayoutGrid,
        GripVertical,
        MousePointer2,
        MoveUpRight,
        SquareDashed,
        PenTool,
        ListOrdered,
        Pin,
        Trash
    ]
);

const CAPTURE: &[u8] = br##"<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M8 3H4a1 1 0 0 0-1 1v4m13-5h4a1 1 0 0 1 1 1v4M3 16v4a1 1 0 0 0 1 1h4m8 0h4a1 1 0 0 0 1-1v-4M8 8h8v8H8z"/></svg>"##;
const NOTES: &[u8] = br##"<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-9M8 9h3M8 13h6M8 17h8m0-14 5 5m-5-5v5h5"/></svg>"##;

pub(crate) struct SettingsAssets;
impl AssetSource for SettingsAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        match path {
            "icons/tool-screenshot.svg" => Ok(Some(Cow::Borrowed(CAPTURE))),
            "icons/tool-notes.svg" => Ok(Some(Cow::Borrowed(NOTES))),
            _ => KitSettingsAssets.load(path),
        }
    }
    fn list(&self, prefix: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut paths = KitSettingsAssets.list(prefix)?;
        paths.extend(
            ["icons/tool-screenshot.svg", "icons/tool-notes.svg"]
                .into_iter()
                .filter(|path| path.starts_with(prefix))
                .map(Into::into),
        );
        Ok(paths)
    }
}
