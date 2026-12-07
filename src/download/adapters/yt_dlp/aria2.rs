//! Optional whole-file HTTP acceleration; yt-dlp keeps selection and transfer ownership.
use std::path::PathBuf;

pub(super) const SOURCE: &[u8] = include_bytes!("aria2.py");
const OPTIONS: &str = "aria2c:-x4 -s4 -j1 -k1M --no-netrc=true --summary-interval=1 --show-console-readout=false --human-readable=false --enable-color=false --max-tries=5 --connect-timeout=20 --timeout=20";

pub(crate) fn append_args(args: &mut Vec<String>, tool: Result<Option<PathBuf>, String>, section: bool, connections: u8) {
    args.extend(["--concurrent-fragments".into(), connections.to_string()]);
    if !section && let Ok(Some(tool)) = tool && tool.is_absolute() {
        args.extend([
            "--downloader".into(), format!("http:{}", tool.display()),
            "--downloader-args".into(), OPTIONS.replacen("-x4 -s4", &format!("-x{connections} -s{connections}"), 1),
        ]);
    }
}

pub(super) fn configured(args: &[String]) -> bool {
    args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1].starts_with("http:"))
}

#[cfg(all(test, any(windows, target_os = "macos")))]
#[path = "aria2_native_tests.rs"]
mod native_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_invalid_accelerator_and_sections_keep_native_transfer_and_four_fragments() {
        let root = tempfile::tempdir().unwrap();
        let executable = root.path().join("aria2c.exe");
        for (tool, section, enabled) in [
            (Ok(None), false, false),
            (Err("optional lease identity changed".into()), false, false),
            (Ok(Some(executable.clone())), true, false),
            (Ok(Some(PathBuf::from("aria2c.exe"))), false, false),
            (Ok(Some(executable.clone())), false, true),
        ] {
            let mut args = Vec::new();
            append_args(&mut args, tool, section, 4);
            assert!(args.windows(2).any(|pair| pair == ["--concurrent-fragments", "4"]));
            assert_eq!(configured(&args), enabled);
            if enabled {
                let expected = format!("http:{}", executable.display());
                assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1] == expected));
                assert!(args.iter().any(|arg| arg.contains("-x4 -s4 -j1 -k1M")));
            }
        }
    }

    #[test]
    fn configured_native_connections_are_mapped_without_multiplying_file_jobs() {
        for connections in [1, 2, 4, 8, 16] {
            let mut args = Vec::new();
            append_args(&mut args, Ok(Some(std::env::temp_dir().join("aria2c.exe"))), false, connections);
            assert!(args.windows(2).any(|pair| pair[0] == "--concurrent-fragments" && pair[1] == connections.to_string()));
            assert!(args.iter().any(|arg| arg.contains(&format!("-x{connections} -s{connections} -j1"))));
            assert!(args.windows(2).any(|pair| pair[0] == "--downloader" && pair[1].starts_with("http:")), "only ordinary HTTP files use aria2; native fragment protocols keep their own concurrency");
        }
    }

    #[test]
    fn managed_bridge_is_exclusive_and_loaded_only_with_the_optional_accelerator() {
        for section in [false, true] {
            let workspace = tempfile::tempdir().unwrap();
            let executable = workspace.path().join("aria2c.exe");
            let mut args = vec!["--no-plugin-dirs".into()];
            append_args(&mut args, Ok(Some(executable)), section, 4);
            let range = section.then_some(crate::download::request::ClipRange {
                start_ms: 0, end_ms: 3000, precise: false,
            });
            let guards = super::super::bounded_http::prepare(
                &mut args, workspace.path(), range, &serde_json::json!({"extractor_key":"Generic"}),
            ).unwrap();
            let source = workspace.path().join("managed-plugins/ameow/yt_dlp_plugins/postprocessor/ameow_aria2.py");
            assert_eq!(source.is_file(), !section);
            assert_eq!(guards.len(), if section { 1 } else { 2 });
            assert_eq!(args.iter().any(|arg| arg == "AmeowAria2:when=before_dl"), !section);
            if !section {
                assert_eq!(std::fs::read(&source).unwrap(), SOURCE);
                #[cfg(windows)]
                assert!(std::fs::OpenOptions::new().write(true).open(&source).is_err());
            }
        }
    }
}
