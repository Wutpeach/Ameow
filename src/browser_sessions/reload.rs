//! A short-lived Native port proves the unpacked resource root. A copied build
//! (even byte-identical) cannot see the fresh random file in the active mirror.
use super::super::{Result, extension::available_identity, storage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
pub(super) struct Probe {
    marker: Option<tempfile::NamedTempFile>,
    guards: Vec<std::fs::File>,
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    ProbeExtensionReload {},
    FinishExtensionReload {},
}

impl Probe {
    pub(super) fn handle(&mut self, request: Request, directory: &Path) -> Result<Value> {
        match request {
            Request::ProbeExtensionReload {} => {
                *self = Self::default();
                self.guards = crate::app_update::Install::extension_guards(directory)
                    .map_err(|_| storage())?;
                let marker = tempfile::Builder::new()
                    .prefix("ameow-check-")
                    .rand_bytes(24)
                    .tempfile_in(directory)
                    .map_err(|_| storage())?;
                let name = marker
                    .path()
                    .file_name()
                    .ok_or_else(storage)?
                    .to_string_lossy()
                    .into_owned();
                self.marker = Some(marker);
                Ok(json!({"marker":name}))
            }
            Request::FinishExtensionReload {} => {
                let marker = self.marker.take().ok_or_else(storage)?;
                marker.close().map_err(|_| storage())?;
                // Recheck after the browser's asynchronous fetch. Keep the verified
                // files read-only until this one port disconnects on reload/abort.
                self.guards = crate::app_update::Install::extension_guards(directory)
                    .map_err(|_| storage())?;
                let target = available_identity(directory)?.ok_or_else(storage)?;
                let manifest: Value = serde_json::from_slice(
                    &std::fs::read(directory.join("manifest.json")).map_err(|_| storage())?,
                )
                .map_err(|_| storage())?;
                Ok(json!({"target":target,"manifest":manifest}))
            }
        }
    }
}
