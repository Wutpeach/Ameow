//! Local operation, without a desktop connection or download queue.
use super::{ControlError, Options, invalid, print_error};
use crate::download::{
    process_supervisor::Control,
    runtime::{self, ExtractorAction, ExtractorStatus, RuntimeManager},
};
use std::path::Path;

pub(super) const HELP: &str = "Usage: ameow-cli [--json] [--instance-root PATH] extractor status|update|rollback|uninstall\nRuns without starting the app. Status is read-only. Update installs or restores the configured extractor. Rollback selects the previous version. Uninstall disables automatic installation.\n";

#[derive(Debug)]
pub(super) enum Operation {
    Manage(ExtractorAction),
    #[cfg(debug_assertions)]
    StageLocal(std::path::PathBuf),
}

pub(super) fn parse(args: &[String]) -> Result<Operation, ControlError> {
    #[cfg(debug_assertions)]
    if let [name, binary] = args
        && name == "stage-local"
    {
        if !Path::new(binary).is_absolute() {
            return Err(invalid("stage-local requires an absolute binary path"));
        }
        return Ok(Operation::StageLocal(binary.into()));
    }
    let [name] = args else {
        return Err(invalid(HELP));
    };
    Ok(Operation::Manage(match name.as_str() {
        "status" => ExtractorAction::Status,
        "update" => ExtractorAction::Update,
        "rollback" => ExtractorAction::Rollback,
        "uninstall" => ExtractorAction::Uninstall,
        _ => return Err(invalid(HELP)),
    }))
}

fn execute(
    operation: &Operation,
    instance: Option<&Path>,
) -> Result<ExtractorStatus, ControlError> {
    let root_error = |message| ControlError::new("E_INSTANCE_ROOT", message);
    let root = if let Some(path) = instance {
        let selected = path
            .to_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid("invalid instance root"))?;
        crate::control::isolated_path(&["--instance-root".into(), selected.into()])?
            .ok_or_else(|| invalid("missing instance root"))?
            .join("runtime")
    } else {
        RuntimeManager::default_root().map_err(root_error)?
    };
    runtime::check_data_location(&root).map_err(root_error)?;
    let control = Control::default();
    match operation {
        Operation::Manage(action) => runtime::manage_extractor(&root, *action, &control),
        #[cfg(debug_assertions)]
        Operation::StageLocal(binary) => runtime::stage_local_extractor(&root, binary, &control),
    }
    .map_err(|message| {
        let code = if message == "E_CANCELLED" {
            "E_CANCELLED"
        } else {
            "E_EXTRACTOR"
        };
        ControlError::new(code, message)
    })
}

pub(super) fn run(operation: &Operation, options: &Options) -> i32 {
    let result = match execute(operation, options.instance_root.as_deref()) {
        Ok(status) => status,
        Err(error) => return print_error(options.json, error.into()),
    };
    if options.json {
        println!(
            "{}",
            serde_json::json!({"protocol_version": super::PROTOCOL_VERSION, "ok":true, "result":result})
        );
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).expect("serializable status")
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extractor_commands_are_local_and_strict() {
        let command = |args: &[&str]| {
            super::super::parse(
                std::iter::once("extractor")
                    .chain(args.iter().copied())
                    .map(String::from)
                    .collect(),
            )
        };
        for name in ["status", "update", "rollback", "uninstall"] {
            assert!(matches!(
                command(&[name]).unwrap().action,
                super::super::Action::Extractor(_)
            ));
            assert!(command(&[name, "extra"]).is_err());
        }
        assert!(command(&[]).is_err());
        assert!(command(&["status", "--app", "app"]).is_err());
        assert!(command(&["stage-local", "relative"]).is_err());
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("binary");
        let path = binary.to_str().unwrap();
        assert_eq!(
            command(&["stage-local", path]).is_ok(),
            cfg!(debug_assertions)
        );
        assert!(command(&["stage-local", path, "extra"]).is_err());
    }

    #[test]
    fn extractor_status_does_not_create_an_instance() {
        let dir = tempfile::tempdir().unwrap();
        let instance = dir.path().join("absent");
        let status = execute(&Operation::Manage(ExtractorAction::Status), Some(&instance)).unwrap();
        assert!(status.version.is_none());
        assert!(!instance.exists());
    }
}
