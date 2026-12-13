use super::{Result, model::*, store::Store};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub const EXPORT_FOLDER_REQUIRED: &str = "请选择导出目录 / Choose an export directory";

#[derive(Clone, Copy)]
pub enum Format {
    Text,
    Markdown,
}
pub fn text(doc: &Document) -> String {
    let mut number = 0;
    doc.blocks
        .iter()
        .map(|b| {
            if !matches!(
                b.kind,
                BlockKind::ListItem {
                    style: ListStyle::Ordered
                }
            ) {
                number = 0;
            }
            let prefix = match b.kind {
                BlockKind::ListItem {
                    style: ListStyle::Unordered,
                } => "• ",
                BlockKind::ListItem {
                    style: ListStyle::Ordered,
                } => {
                    number += 1;
                    ""
                }
                BlockKind::ListItem {
                    style: ListStyle::Task { checked: true },
                } => "[x] ",
                BlockKind::ListItem {
                    style: ListStyle::Task { checked: false },
                } => "[ ] ",
                _ => "",
            };
            let prefix = if matches!(
                b.kind,
                BlockKind::ListItem {
                    style: ListStyle::Ordered
                }
            ) {
                format!("{number}. ")
            } else {
                prefix.into()
            };
            format!(
                "{prefix}{}",
                b.content
                    .iter()
                    .map(|i| match i {
                        Inline::Text { text, .. } => text.clone(),
                        Inline::Image { alt, .. } =>
                            format!("[{}]", if alt.is_empty() { "图片" } else { alt }),
                    })
                    .collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn escape(s: &str) -> String {
    s.chars().fold(String::new(), |mut out, c| {
        if "\\`*_{}[]<>#!|~".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}
pub fn markdown(doc: &Document) -> String {
    let mut number = 0;
    doc.blocks
        .iter()
        .map(|b| {
            if !matches!(
                b.kind,
                BlockKind::ListItem {
                    style: ListStyle::Ordered
                }
            ) {
                number = 0;
            }
            let prefix = match b.kind {
                BlockKind::Heading { level } => format!("{} ", "#".repeat(level as usize)),
                BlockKind::ListItem {
                    style: ListStyle::Unordered,
                } => "- ".into(),
                BlockKind::ListItem {
                    style: ListStyle::Ordered,
                } => {
                    number += 1;
                    format!("{number}. ")
                }
                BlockKind::ListItem {
                    style: ListStyle::Task { checked },
                } => format!("- [{}] ", if checked { "x" } else { " " }),
                _ => {
                    number = 0;
                    String::new()
                }
            };
            let content = b
                .content
                .iter()
                .map(|i| match i {
                    Inline::Text { text, marks } => {
                        let core = text.trim();
                        let leading = text.len() - text.trim_start().len();
                        let trailing = text.trim_end().len();
                        if core.is_empty() {
                            return text.clone();
                        }
                        let mut s = escape(core);
                        if marks.bold {
                            s = format!("**{s}**");
                        }
                        if marks.italic {
                            s = format!("*{s}*");
                        }
                        if let Some(link) = &marks.link {
                            s = format!(
                                "[{s}](<{}>)",
                                link.replace('>', "%3E").replace('<', "%3C")
                            );
                        }
                        format!("{}{s}{}", &text[..leading], &text[trailing..])
                    }
                    Inline::Image { asset, alt } => format!("![{}](assets/{asset})", escape(alt)),
                })
                .collect::<String>();
            format!("{prefix}{content}")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n"
}
/// A new directory is the no-overwrite delivery boundary. Nothing references private paths.
pub fn export(store: &Store, note: &Envelope, parent: &Path, format: Format) -> Result<PathBuf> {
    note.validate()?;
    if !parent.is_dir() {
        return Err(EXPORT_FOLDER_REQUIRED.into());
    }
    let staging = tempfile::Builder::new()
        .prefix(".ameow-notes-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let (name, content) = match format {
        Format::Text => ("note.txt", text(&note.snapshot.doc)),
        Format::Markdown => ("note.md", markdown(&note.snapshot.doc)),
    };
    if matches!(format, Format::Markdown) {
        for asset in note.snapshot.doc.assets() {
            let source = store.asset_path(&note.note_id, &asset)?;
            let bytes = fs::read(source)
                .map_err(|e| format!("图片副本缺失，未导出 / Missing image; export failed: {e}"))?;
            use sha2::{Digest, Sha256};
            if format!("{:x}", Sha256::digest(&bytes)) != asset.split('.').next().unwrap() {
                return Err("图片副本损坏，未导出 / Damaged image; export failed".into());
            }
            super::store::atomic_write(&staging.path().join("assets").join(asset), &bytes)?;
        }
    }
    let mut f = fs::File::create(staging.path().join(name)).map_err(|e| e.to_string())?;
    f.write_all(content.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())?;
    drop(f);
    let destination = parent.join(format!("Ameow-Note-{}", new_id()));
    if destination.exists() {
        return Err("导出目标已存在 / Export destination exists".into());
    }
    fs::rename(staging.path(), &destination)
        .map_err(|e| format!("导出失败 / Export failed: {e}"))?;
    Ok(destination)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_lists_restart_numbering_in_both_exports() {
        let mut e = Editor::new(&Envelope::blank()).unwrap();
        e.replace("one\ntwo\nbullet\nrestart").unwrap();
        e.select(0, 7).unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Ordered,
        })
        .unwrap();
        e.select(8, 14).unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Unordered,
        })
        .unwrap();
        e.select(15, 22).unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Ordered,
        })
        .unwrap();
        let plain = text(&e.state.doc);
        assert!(plain.contains("1. one\n2. two"));
        assert!(plain.ends_with("1. restart"));
        assert!(markdown(&e.state.doc).ends_with("1. restart\n"));
    }
    #[test]
    fn moved_markdown_bundle_uses_own_relative_image_and_missing_assets_do_not_succeed() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut note = Envelope::blank();
        let asset = store
            .import_bytes(
                &note.note_id,
                include_bytes!("../../tests/fixtures/notes/image.png"),
            )
            .unwrap();
        let mut e = Editor::new(&note).unwrap();
        e.replace("带图记录").unwrap();
        e.insert_image(asset.clone(), "截图".into()).unwrap();
        note.snapshot = e.state;
        let bundle = export(&store, &note, tmp.path(), Format::Markdown).unwrap();
        let moved = tmp.path().join("moved");
        fs::rename(bundle, &moved).unwrap();
        assert!(
            fs::read_to_string(moved.join("note.md"))
                .unwrap()
                .contains(&format!("assets/{asset}"))
        );
        assert!(moved.join("assets").join(&asset).is_file());
        fs::remove_file(store.asset_path(&note.note_id, &asset).unwrap()).unwrap();
        assert!(export(&store, &note, tmp.path(), Format::Markdown).is_err());
    }
    #[test]
    fn markdown_contains_formats_and_relative_images_and_export_never_overwrites() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path());
        let mut n = Envelope::blank();
        let mut e = Editor::new(&n).unwrap();
        e.replace("中文").unwrap();
        e.select(0, 6).unwrap();
        e.toggle(Mark::Bold).unwrap();
        e.link(Some("https://example.com".into())).unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Task { checked: true },
        })
        .unwrap();
        n.snapshot = e.state;
        let a = export(&store, &n, tmp.path(), Format::Markdown).unwrap();
        let b = export(&store, &n, tmp.path(), Format::Markdown).unwrap();
        assert_ne!(a, b);
        let content = fs::read_to_string(a.join("note.md")).unwrap();
        assert!(content.contains("- [x]"));
        assert!(content.contains("**中文**"));
        assert!(content.contains("https://example.com"));
    }
}
