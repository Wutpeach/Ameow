//! Embed one pinned archive. A source checkout can run without the optional accelerator.
use sha2::{Digest, Sha256};
use std::{env, fs, path::Path};

pub fn embed(root: &Path, out: &Path) {
    println!("cargo:rerun-if-env-changed=AMEOW_WINDOWS_ARIA2_ZIP");
    println!("cargo:rerun-if-changed=assets/runtime-manifest.json");
    let bytes = match env::var_os("AMEOW_WINDOWS_ARIA2_ZIP") {
        None => Vec::new(),
        Some(path) => {
            let path = Path::new(&path);
            assert!(path.is_absolute(), "Expected an absolute aria2 archive path");
            println!("cargo:rerun-if-changed={}", path.display());
            let manifest: serde_json::Value = serde_json::from_slice(
                &fs::read(root.join("assets/runtime-manifest.json")).unwrap(),
            ).unwrap();
            let aria = manifest["components"].as_array().unwrap().iter()
                .find(|it| it["name"] == "aria2").expect("Windows aria2 component");
            assert_eq!(env::var("CARGO_CFG_TARGET_ARCH").unwrap(), "x86_64");
            assert_eq!(manifest["platform"], "windows-x86_64");
            assert_eq!(aria["url"], "bundle://aria2c.zip");
            assert_eq!(aria["bytes"], fs::metadata(path).expect("Open aria2 ZIP").len());
            let data = fs::read(path).expect("Read aria2 ZIP");
            assert_eq!(aria["sha256"], format!("{:X}", Sha256::digest(&data)), "Untrusted aria2 ZIP");
            data
        }
    };
    fs::write(out.join("aria2c.zip"), bytes).expect("Stage Windows aria2 ZIP");
}