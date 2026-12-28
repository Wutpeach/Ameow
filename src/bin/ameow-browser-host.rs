#![cfg_attr(target_os = "windows", windows_subsystem = "console")]
use ameow_next::{browser_sessions::native, download::runtime::RuntimeManager};
fn main() {
    #[cfg(windows)]
    match ameow_next::app_update::forward_component("ameow-browser-host.exe") {
        Ok(Some(code)) => std::process::exit(code),
        Err(_) => std::process::exit(1),
        Ok(None) => {}
    }
    let mut args: Vec<_> = std::env::args().collect();
    // Edge can reuse a running profile without inheriting the launcher's environment.
    // The dedicated development host never routes to a default or inherited instance.
    #[cfg(all(windows, feature = "dev-tools", debug_assertions))]
    if let Ok(exe) = std::env::current_exe() {
        if exe.file_name().is_some_and(|n| n == "ameow-trial-host.exe") {
            if args.get(1).is_none_or(|a| a != native::ORIGIN) { std::process::exit(1); }
            let owner = exe.with_file_name("owner");
            if !owner.is_dir() { std::process::exit(1); }
            args.truncate(2);
            args.extend(["--instance-root".into(), owner.to_string_lossy().into_owned()]);
        }
    }
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("AMEOW_BROWSER_TEST_INSTANCE") {
        args.extend([
            "--instance-root".into(),
            root.to_string_lossy().into_owned(),
        ]);
    }
    let result = if args.get(1).is_some_and(|a| a == "register") {
        native::companion()
            .and_then(|host| native::install(&host))
            .map(|_| ())
    } else if args.get(1).is_some_and(|a| a == native::ORIGIN) {
        let root = if args.iter().any(|a| a == "--instance-root") {
            ameow_next::control::isolated_root(&args)
                .map_err(|e| e.to_string())
                .and_then(|r| r.ok_or_else(|| "E_INSTANCE_ROOT".to_string()))
                .map(|r| (r.join("runtime"), Some(r)))
        } else {
            RuntimeManager::default_root().map(|r| (r, None))
        };
        root.and_then(|(root, instance)| {
            native::serve_with_instance(
                &mut std::io::stdin().lock(),
                &mut std::io::stdout().lock(),
                &root,
                instance,
            )
        })
    } else {
        Err("E_SESSION_ORIGIN".into())
    };
    if result.is_err() {
        std::process::exit(1);
    }
}
