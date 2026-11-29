//! The only production composition that chooses a concrete downloader.
use super::{
    adapter::DownloadServices,
    adapters::automatic::AutomaticAdapter,
    queue::DownloadCoordinator,
    runtime::{RuntimeManager, TrustedRuntimeRequirements},
    settings::Settings,
    verification::VerifierRegistry,
};
use std::{path::PathBuf, sync::Arc};

pub fn requirements() -> TrustedRuntimeRequirements {
    let mut probes: Vec<(&str, &[&str])> = vec![
            (
                "yt-dlp.exe",
                &["--ignore-config", "--no-plugin-dirs", "--version"],
            ),
            ("gallery-dl.exe", &["--ignore-config", "--version"]),
            ("deno.exe", &["--version"]),
            ("ffmpeg.exe", &["-version"]),
            ("ffprobe.exe", &["-version"]),
        ];
    if super::runtime::manifest().is_ok_and(|manifest| manifest.components.iter().any(|component| component.files.iter().any(|file| matches!(file.name.as_str(), "aria2c.exe" | "aria2c")))) {
        probes.push(("aria2c.exe", &["--version"]));
    }
    TrustedRuntimeRequirements::compiled(&probes,
        &[
            ("DENO_DIR", "deno-cache", true),
            ("DENO_NO_UPDATE_CHECK", "1", false),
            ("DENO_NO_PACKAGE_JSON", "1", false),
            ("PYTHONIOENCODING", "utf-8", false),
        ],
    )
}
pub(crate) fn preparation_groups(all: &TrustedRuntimeRequirements) -> Vec<TrustedRuntimeRequirements> {
    if all.names().is_empty() { return vec![all.clone()]; }
    let mut groups = vec![all.subset(&["yt-dlp.exe"]),
        all.subset(&["yt-dlp.exe", "ffmpeg.exe", "ffprobe.exe"]),
        all.subset(&["gallery-dl.exe", "ffmpeg.exe", "ffprobe.exe"]), all.subset(&["deno.exe"])];
    if all.contains("aria2c.exe") { groups.push(all.subset(&["aria2c.exe"])); }
    groups
}
pub fn services(root: PathBuf) -> DownloadServices {
    services_with_root_source(root, super::preparation::RuntimeRootSource::Unknown)
}
pub fn services_with_root_source(root: PathBuf, source: super::preparation::RuntimeRootSource) -> DownloadServices {
    DownloadServices {
        runtime: Arc::new(RuntimeManager::new(root).with_root_source(source)),
        adapter: Arc::new(AutomaticAdapter::new(requirements())),
        verifiers: Arc::new(VerifierRegistry::video_and_images("ffprobe.exe")),
    }
}
pub fn download_coordinator(
    root: PathBuf,
    settings: PathBuf,
    defaults: Settings,
) -> Result<DownloadCoordinator, String> {
    DownloadCoordinator::new(services(root), settings, defaults)
}
