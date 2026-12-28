#[path = "../build_support/notices.rs"]
mod notices;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn source() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for path in [
        notices::SOURCE,
        notices::INVENTORY,
        notices::MACOS_INVENTORY,
        notices::WINDOWS_INVENTORY,
    ]
    .into_iter()
    .chain(notices::TEXTS.iter().copied())
    .chain(notices::MACOS_TEXTS.iter().copied())
    .chain(notices::WINDOWS_TEXTS.iter().copied())
    {
        let dest = dir.path().join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(source().join(path), dest).unwrap();
    }
    dir
}

#[test]
fn macos_runtime_notices_are_checked_and_do_not_change_windows_output() {
    let root = fixture();
    let mac = notices::assemble_for_target(root.path(), "0.1.0", "macos").unwrap();
    let windows = notices::assemble_for_target(root.path(), "0.1.0", "windows").unwrap();
    assert!(mac.contains("Martin Riedl FFmpeg and ffprobe"));
    assert!(mac.contains("GNU GENERAL PUBLIC LICENSE"));
    assert!(mac.contains("aria2 1.37.0: GPL-2.0-or-later COPYING"));
    assert!(mac.contains("CPython 3.13.18 bundled pip"));
    assert!(!mac.contains("requests wheel:"));
    assert!(!windows.contains("Martin Riedl FFmpeg and ffprobe"));
    assert!(windows.contains("aria2 version 1.37.0 slim2"));
    assert!(windows.contains("GCC RUNTIME LIBRARY EXCEPTION"));
    assert!(!mac.contains("slim2 for Windows"));
    fs::write(root.path().join(notices::WINDOWS_TEXTS[0]), "changed").unwrap();
    assert!(notices::assemble_for_target(root.path(), "0.1.0", "windows").is_err());
    assert_eq!(notices::assemble_for_target(root.path(), "0.1.0", "macos").unwrap(), mac);
    for path in notices::MACOS_TEXTS {
        let modified = fixture();
        fs::write(modified.path().join(path), b"tampered").unwrap();
        assert!(notices::assemble_for_target(modified.path(), "0.1.0", "macos").is_err());
        if notices::WINDOWS_TEXTS.contains(path) { continue; }
        assert_eq!(
            notices::assemble_for_target(modified.path(), "0.1.0", "windows").unwrap(),
            windows
        );
    }
}
fn review(root: &Path, path: &str, text: &[u8]) {
    fs::write(root.join(path), text).unwrap();
    let mut inventory: Value =
        serde_json::from_slice(&fs::read(root.join(notices::INVENTORY)).unwrap()).unwrap();
    let record = inventory["materials"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["source"] == path)
        .unwrap();
    record["sha256"] = format!("{:x}", Sha256::digest(text)).into();
    fs::write(
        root.join(notices::INVENTORY),
        serde_json::to_vec(&inventory).unwrap(),
    )
    .unwrap();
}

#[test]
fn embedded_notices_preserve_full_materials_and_package_attribution() {
    let text = notices::assemble(&source(), ameow_next::app_update::BUILD_VERSION).unwrap();
    assert_eq!(text, ameow_next::third_party_notices::TEXT);
    for path in notices::TEXTS {
        assert!(
            text.contains(&fs::read_to_string(source().join(path)).unwrap()),
            "{path}"
        );
    }
    // AOM/AVIF bodies remain source audit material: this target graph excludes those codecs.
    // Completeness follows the selected package mappings and exact checked notice files above.
    assert!(!text.contains('\u{fffd}'));
    assert!(!text.contains("<details>"));
    let packages: Value = serde_json::from_slice(
        &fs::read(source().join("distribution/notices/rust-dependency-inventory.json")).unwrap(),
    )
    .unwrap();
    for package in packages["packages"].as_array().unwrap() {
        assert!(text.contains(&format!(
            "{}@{}",
            package["name"].as_str().unwrap(),
            package["version"].as_str().unwrap()
        )));
        for license in package["texts"].as_array().unwrap() {
            assert!(text.contains(license["sha256"].as_str().unwrap()));
        }
        if let Some(notice) = package["distributionNotice"].as_str() {
            assert!(text.contains(notice));
        }
    }
    assert!(text.contains("Cole Bemis"));
    assert!(packages["packageTextGaps"].as_array().unwrap().is_empty());
    assert!(!text.contains("Exact license-text source remains unresolved."));
    assert!(!text.contains("<!-- include:"));
}

#[test]
fn missing_or_modified_notice_sources_fail_closed() {
    for path in [notices::SOURCE]
        .into_iter()
        .chain(notices::TEXTS.iter().copied())
    {
        let dir = fixture();
        fs::remove_file(dir.path().join(path)).unwrap();
        assert!(
            notices::assemble(dir.path(), "0.1.0").is_err(),
            "missing {path}"
        );
        fs::write(dir.path().join(path), "damaged or stale material").unwrap();
        assert!(
            notices::assemble(dir.path(), "0.1.0").is_err(),
            "damaged {path}"
        );
    }
}

#[test]
fn empty_invalid_utf8_and_incomplete_rehashed_materials_are_rejected() {
    for bytes in [b"  \n".as_slice(), b"\xff", b"text\0hidden"] {
        let dir = fixture();
        review(dir.path(), notices::TEXTS[1], bytes);
        assert!(notices::assemble(dir.path(), "0.1.0").is_err());
    }
    let original = fs::read_to_string(source().join(notices::SOURCE)).unwrap();
    for altered in [
        original.replace("<!-- include: LICENSE -->", ""),
        original.replace("<!-- include: LICENSE -->", "<!-- include: ../LICENSE -->"),
        original.replace(
            "<!-- include: LICENSE -->",
            "<!-- include: LICENSE -->\n<!-- include: LICENSE -->",
        ),
        original.replace(
            "<!-- include: distribution/notices/rust-notices.txt -->",
            "",
        ),
        original.replace(
            "<!-- include: distribution/notices/rust-notices.txt -->",
            "<!-- unknown -->",
        ),
    ] {
        let dir = fixture();
        review(dir.path(), notices::SOURCE, altered.as_bytes());
        assert!(notices::assemble(dir.path(), "0.1.0").is_err());
    }
}

#[test]
fn each_version_keeps_its_own_notice_bytes() {
    let dir = fixture();
    let original = fs::read_to_string(dir.path().join(notices::SOURCE)).unwrap();
    review(
        dir.path(),
        notices::SOURCE,
        original
            .replace(
                "Ameow {{VERSION}}\n",
                "Ameow {{VERSION}}\nFixture A notice.\n",
            )
            .as_bytes(),
    );
    let first = notices::assemble(dir.path(), "0.2.0").unwrap();
    review(
        dir.path(),
        notices::SOURCE,
        original
            .replace(
                "Ameow {{VERSION}}\n",
                "Ameow {{VERSION}}\nFixture B notice.\n",
            )
            .as_bytes(),
    );
    let second = notices::assemble(dir.path(), "0.2.1").unwrap();
    assert!(first.contains("Ameow 0.2.0\nFixture A notice."));
    assert!(!first.contains("Fixture B notice."));
    assert!(second.contains("Ameow 0.2.1\nFixture B notice."));
    assert!(!second.contains("Fixture A notice."));
    assert!(first.ends_with("End of third-party notices for Ameow 0.2.0.\n"));
    assert!(second.ends_with("End of third-party notices for Ameow 0.2.1.\n"));
}

#[test]
fn compact_rust_material_keeps_offline_texts_and_component_source_mappings() {
    let text = fs::read_to_string(source().join(notices::TEXTS[3])).unwrap();
    assert!(text.contains("Rust 1.100.1 standard library:"));
    assert!(text.contains("Complete license texts (shared only when all wording matches):"));
    assert!(text.contains("Copyright"));
    assert!(text.contains("License text: T"));
    assert!(text.contains("https://thanks.rust-lang.org"));
    assert!(!text.contains("<pre>"));
}
