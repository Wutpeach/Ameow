//! Explicit debug fixture, also invoked from a test on Windows.
use super::{Assets, Options, Prototype, Native, download_ui, tokens};
use gpui::{AppContext, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size};
use std::{borrow::Cow, io::Write, time::{Duration, Instant}};
#[cfg(windows)]
#[path = "full_toolbar_fixture.rs"]
mod full_toolbar_fixture;

#[test]
#[ignore = "uses the desktop; requires explicit user agreement and a fresh task-owned directory"]
fn settings_and_tray() {
    run();
}

pub(super) fn run() {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("AMEOW_FULL_TOOLBAR_FIXTURE") {
        full_toolbar_fixture::run(std::path::PathBuf::from(root));
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("AMEOW_NATIVE_ACCEPTANCE_DIR").expect("task-owned directory"));
    let marker = root.join(".ameow-owned-native-acceptance");
    let reopen = std::env::var_os("AMEOW_NATIVE_ACCEPTANCE_REOPEN").is_some()
        && std::fs::read(&marker).is_ok_and(|bytes| bytes == b"Ameow private native fixture");
    assert!(root.is_absolute() && (!root.exists() || reopen), "use a fresh task-owned directory");
    std::fs::create_dir_all(&root).unwrap();
    if reopen {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let predecessor = root.join(format!("before-reopen-{stamp}"));
        std::fs::create_dir(&predecessor).unwrap();
        for name in ["commands.jsonl", "state.json", "states.jsonl", "application-returned.json"] {
            let previous = root.join(name);
            if previous.exists() { std::fs::copy(previous, predecessor.join(name)).unwrap(); }
        }
        if root.join("quit").exists() { std::fs::remove_file(root.join("quit")).unwrap(); }
    }
    std::fs::write(marker, b"Ameow private native fixture").unwrap();
    if std::env::var_os("AMEOW_NATIVE_REGISTRATION_ONLY").is_some() {
        gpui_platform::application().run(move |cx| {
            #[cfg(target_os = "macos")]
            cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
            registration_lifecycle(&root);
            cx.quit();
        });
        return;
    }
    if std::env::var("AMEOW_BROWSER_SESSION_ACCEPTANCE").as_deref() == Ok("1") {
        use ameow_next::browser_sessions::{Store, Operation, Cookie};
        Store::new(&root.join("runtime")).apply(Operation::Authorize {site:"bilibili.com".into(),source_id:"a".repeat(32),source_name:"Microsoft Edge · isolated profile".into(),grant_id:"b".repeat(32),replaces:None,
            cookies:vec![Cookie{domain:".bilibili.com".into(),path:"/".into(),name:"ameow_synthetic".into(),value:"SYNTHETIC_UI_ONLY".into(),secure:true,http_only:true,host_only:false,expires:None}],skipped_partitioned:0}).unwrap();
        if std::env::var("AMEOW_BROWSER_SESSION_ERROR").as_deref() == Ok("storage") {
            Store::new(&root.join("runtime")).apply(Operation::ReportFailure {site:"bilibili.com".into(),source_id:"a".repeat(32),grant_id:"b".repeat(32),sequence:1,error:ameow_next::browser_sessions::SyncError::Storage}).unwrap();
        }
    }
    let downloads = download_ui::DownloadUi::native_acceptance(root.clone());
    let mut options = Options::from_args();
    options.fixture = true;
    options.unknown_downloading = true; // Install the normal poll before injecting the real settings transport.
    options.tray_fixture = true;
    let settings_v34 = std::env::var_os("AMEOW_SETTINGS_V34_FIXTURE").is_some();
    let settings_latency = settings_v34 && std::env::var_os("AMEOW_SETTINGS_OPEN_LATENCY").is_some();
    options.exit_after_ms = Some(if settings_v34 {120_000} else {420_000});
    if settings_v34 && !root.join("screen-tools.json").exists() {
        let mut screen=ameow_next::screen_tools::Preferences::default();
        screen.screenshot_enabled=false;screen.recording_enabled=false;
        screen.screenshot_shortcut.chord=None;screen.stop_shortcut.chord=None;
        screen.persist(&root).unwrap();
    }
    let completion_root = root.clone();
    gpui_platform::application().with_assets(Assets).run(move |cx| {
        #[cfg(target_os = "macos")]
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        gpui_component::init(cx);
        cx.text_system().add_fonts(tokens::LATIN_FONT_BYTES.into_iter().map(Cow::Borrowed).collect()).unwrap();
        let fixture_root = root.clone();
        let handle = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(504.),px(304.)),size(px(80.),px(80.))))),
            titlebar: Some(TitlebarOptions { title: Some("Ameow".into()), ..Default::default() }),
            kind: WindowKind::PopUp, show: false, focus: false,
            window_background: WindowBackgroundAppearance::Transparent,
            is_resizable: false, is_minimizable: false, ..Default::default()
        }, move |window, cx| cx.new(|cx| {
            let mut view = Prototype::new(options,window,cx);
            view.downloads = Some(downloads);
            view.unknown_downloading = false;
            view.production_preferences = true;
            view.shortcut_allowed = std::env::var_os("AMEOW_NATIVE_SHORTCUT").is_some();
            if settings_v34 {
                if let Some(ui)=&mut view.downloads {ui.hidden=true;}
                match ameow_next::desktop_preferences::Preferences::load(&fixture_root) {
                    Ok(preferences)=>{view.desktop_preferences=preferences;view.desktop_preferences_root=Some(fixture_root.clone());view.desktop_preferences_error=None;},
                    Err(error)=>{view.desktop_preferences_error=Some(error);view.desktop_preferences_root=None;}
                }
                view.toolbar_actions=view.desktop_preferences.visible_tools().into_iter().map(crate::full_toolbar::ToolAction::from_tool).collect();
                view.toolbar=crate::full_toolbar::ToolbarPresentation::new(view.toolbar_actions.len());
                view.model.set_reduced(view.forced_reduced_motion || view.desktop_preferences.reduced_motion,view.now());
                let notes_store=ameow_next::notes::store::Store::new(&fixture_root);
                match notes_store.workspace() {Ok(workspace)=>view.notes_enabled=workspace.enabled,Err(error)=>{view.notes_enabled=false;view.notes_notice=Some(error);}}
                view.notes_store=Some(notes_store);
                view.screens=Some(crate::capture_host::ScreenTools::load(fixture_root));
            }
            view
        })).unwrap();
        cx.spawn(async move |cx| {
            let mut opened = false;
            let pointer_summon = std::env::var_os("AMEOW_NATIVE_POINTER_SUMMON").is_some();
            let mut pointer_step = 0;
            let mut settings_step = 0;
            let started = Instant::now();
            let mut previous = String::new();
            let mut history = std::fs::File::create(root.join("states.jsonl")).unwrap();
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                    if settings_v34 {
                        if let Ok(bytes)=std::fs::read(root.join("settings-command.json")) {
                            if let Ok(command)=serde_json::from_slice::<serde_json::Value>(&bytes) {
                                if let Some(step)=command["step"].as_u64().filter(|step|*step>settings_step) {
                                    settings_step=step;
                                    let open_command = command["action"].as_str() == Some("menu-open-settings");
                                    let result = if open_command {
                                        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
                                        { handle.update(cx,|view,_,cx| {
                                            super::settings_window::latency::begin(&root,step,command["label"].as_str().unwrap_or("open"))?;
                                            view.surface_menu_action(super::context_menu::Action::Settings,cx);
                                            Ok(serde_json::json!({"dispatched":true}))
                                        }).map_err(|e|e.to_string()).and_then(|r|r) }
                                        #[cfg(not(all(windows, feature="app-update-fixture", debug_assertions)))]
                                        { Err("Settings latency probe is Windows fixture-only".to_owned()) }
                                    } else if command["action"] == "fixture-main-position" {
                                        #[cfg(windows)]
                                        { handle.update(cx,|view,_,cx| {
                                            let x=i32::try_from(command["x"].as_i64().ok_or("Missing x")?).map_err(|e|e.to_string())?;
                                            let y=i32::try_from(command["y"].as_i64().ok_or("Missing y")?).map_err(|e|e.to_string())?;
                                            let native=view.native.as_ref().ok_or("Owned main is not ready")?;
                                            let target=native.hwnd;
                                            let gutter=view.model.geometry().gutter*native.scale();
                                            view.anchor=[x as f32+gutter,y as f32+gutter];
                                            cx.defer(move |_| unsafe {
                                                use windows::Win32::UI::WindowsAndMessaging::*;
                                                let _=SetWindowPos(target,None,x,y,0,0,SWP_NOSIZE|SWP_NOZORDER|SWP_NOACTIVATE);
                                            });
                                            cx.notify();
                                            Ok(serde_json::json!({"queued":true,"x":x,"y":y}))
                                        }).map_err(|e|e.to_string()).and_then(|r|r) }
                                        #[cfg(not(windows))]
                                        { Err("Owned main placement probe is Windows-only".to_owned()) }
                                    } else { handle.update(cx,|view,_,_|view.settings_window).map_err(|error|error.to_string())
                                        .and_then(|settings|settings.ok_or_else(||"Settings window is not ready".to_owned())).and_then(|handle| {
                                        handle.update(cx,|root_view,window,cx| {
                                            let settings=root_view.view().clone().downcast::<super::settings_window::SettingsWindow>().map_err(|_|"Unexpected settings root".to_owned())?;
                                            settings.update(cx,|settings,cx| settings.fixture_command(&command,&root,window,cx))
                                        }).map_err(|error|error.to_string()).and_then(|result|result)
                                    }) };
                                    let receipt=serde_json::json!({"step":step,"result":result});
                                    let _=std::fs::write(root.join("settings-receipt.json"),receipt.to_string());
                                }
                            }
                        }
                    }
                let stop = handle.update(cx, |view, window, cx| {
                    if !settings_latency && !pointer_summon && !opened && view.native.is_some() && view.downloads.as_ref().and_then(|ui|ui.settings()).is_some() {
                        view.open_or_focus_settings(cx); opened = true;
                    }
                    if pointer_summon && view.native.is_some() {
                        if let Ok(bytes) = std::fs::read(root.join("pointer-command.json")) {
                            if let Ok(command) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                                if let Some(step) = command["step"].as_u64().filter(|step| *step > pointer_step) {
                                    pointer_step = step;
                                    match command["action"].as_str() {
                                        Some("summon") => view.toggle_shortcut(window, cx),
                                        Some("summon-interleaved") => { view.toggle_shortcut(window, cx); view.advance(window, cx); },
                                        Some("hide") => view.hide_downloads(cx),
                                        Some("compact") => { view.model.request_compact(view.now()); cx.notify(); },
                                        Some("settings") => view.open_or_focus_settings(cx),
                                        Some("reduced") => { view.model.set_reduced(true, view.now()); cx.notify(); },
                                        Some("motion") => { view.model.set_reduced(false, view.now()); cx.notify(); },
                                        Some("full") => { view.model.keyboard(true, view.now()); cx.notify(); },
                                        Some("menu") => view.show_context_menu(cx),
                                        Some("menu-close") => view.close_menu(cx),
                                        Some("info") => { if let Some(ui) = &mut view.downloads { ui.preparation_hovered = command["open"].as_bool().unwrap_or(true); } cx.notify(); },
                                        _ => {},
                                    }
                                }
                            }
                        }
                    }
                    let ui = view.downloads.as_ref().unwrap();
                    let controls = view.settings_window.and_then(|handle| handle.update(cx, |root, window, cx| {
                        root.view().clone().downcast::<super::settings_window::SettingsWindow>()
                            .ok().map(|view| view.read(cx).acceptance_snapshot(window, cx))
                    }).ok()).flatten();
                    let state = serde_json::json!({
                        "controls": controls,
                        "full_ui": view.full_acceptance_snapshot(),
                        "settings":ui.settings(), "pending":ui.settings_pending,
                        "status":format!("{:?}",ui.settings_status),
                        "night":view.night, "language":format!("{:?}",view.language),
                        "motion_reduced":view.model.reduced,
                        "hidden":ui.hidden, "queue_open":ui.queue_open,
                        "keyboard_hold":view.model.keyboard_hold, "full":view.model.target_full,
                        "fullness":view.model.fullness, "anchor":view.anchor, "cursor":Native::cursor(),
                        "scale":view.native.as_ref().map(Native::scale), "pointer_step":pointer_step,
                        "positioning":view.shortcut_positioning,
                        "pointer_inside":view.model.pointer, "shortcut_registered":view.shortcut.is_active(),
                        "shortcut_error":view.shortcut.error,
                        "main_focused":view.native.as_ref().is_some_and(super::global_shortcut::focused),
                        "main_bounds":view.native.as_ref().map(super::native::Native::bounds),
                        "stopped":ui.snapshot.as_ref().is_some_and(|s|s.stopped),
                    });
                    let serialized = state.to_string();
                    if serialized != previous {
                        writeln!(history, "{}", serde_json::json!({"ms":started.elapsed().as_millis(),"state":state})).unwrap();
                        history.flush().unwrap();
                        previous = serialized;
                    }
                    let _ = std::fs::write(root.join("state.tmp"),state.to_string());
                    let _ = std::fs::rename(root.join("state.tmp"),root.join("state.json"));
                    if root.join("quit").exists() { cx.quit(); return true; }
                    false
                }).unwrap_or(true);
                if stop { break; }
            }
        }).detach();
    });
    std::fs::write(completion_root.join("application-returned.json"),
        serde_json::json!({"application_run_returned":true}).to_string()).unwrap();
}

// Real OS registrations, with no windows, input injection or clipboard access.
fn registration_lifecycle(root: &std::path::Path) {
    use ameow_next::shortcut::{ShortcutChord, ShortcutPlatform, ShortcutPreference};
    use super::global_shortcut::Controller;
    let chord = |key: &str, windows, macos| ShortcutPreference { chord: Some(ShortcutChord {
        platform: ShortcutPlatform::current(), key: key.into(),
        key_code: if cfg!(target_os = "macos") { macos } else { windows },
        control: true, alt: true, shift: true, command: false,
    }) };
    let old = chord("f9", 0x78, 101);
    let new = chord("f10", 0x79, 109);
    let empty = ShortcutPreference { chord: None };
    if std::env::var_os("AMEOW_NATIVE_RESTORE_FAILURE_ONLY").is_some() {
        registration_restore_failures(root, old, new);
        return;
    }
    let mut evidence = std::fs::File::create(root.join("registration-checks.jsonl")).unwrap();
    let mut passed = |name| { writeln!(evidence, "{}", serde_json::json!({"check":name,"passed":true})).unwrap(); evidence.flush().unwrap(); };
    let check_available = |preference: &ShortcutPreference, available: bool| {
        let mut probe = Controller::default(); probe.observe(preference);
        assert_eq!(probe.is_active(), available, "native registration availability: {:?}", probe.error);
        if !available { assert_eq!(probe.error.as_deref(), Some("taken")); }
        probe.stop();
    };
    let mut owner = Controller::default();
    owner.observe(&old); assert!(owner.is_active(), "{:?}", owner.error);
    check_available(&old, false); passed("exclusive registration reports actual conflict");
    owner.suspend(); check_available(&old, true);
    owner.resume(); check_available(&old, false); passed("recording suspend releases and resume restores");
    owner.prepare(new.clone()).unwrap(); check_available(&new, false);
    owner.complete(false); check_available(&old, false); check_available(&new, true);
    passed("failed save retains old and releases candidate");
    owner.prepare(new.clone()).unwrap(); owner.complete(true);
    check_available(&old, true); check_available(&new, false); passed("successful rebind releases old");
    owner.prepare(empty.clone()).unwrap(); owner.complete(false); check_available(&new, false);
    owner.prepare(empty.clone()).unwrap(); owner.complete(true);
    assert!(!owner.is_active()); check_available(&new, true); passed("clear unregisters only after successful save");
    owner.observe(&old); owner.stop(); check_available(&old, true); passed("explicit stop releases");
    { let mut ending = Controller::default(); ending.observe(&new); assert!(ending.is_active()); }
    check_available(&new, true); passed("instance drop releases");
}

fn registration_restore_failures(root: &std::path::Path, old: ameow_next::shortcut::ShortcutPreference, new: ameow_next::shortcut::ShortcutPreference) {
    use super::global_shortcut::Controller;
    use ameow_next::shortcut::ShortcutPreference;
    let mut evidence = std::fs::File::create(root.join("registration-restore-checks.jsonl")).unwrap();
    let mut passed = |name| { writeln!(evidence, "{}", serde_json::json!({"check":name,"passed":true})).unwrap(); evidence.flush().unwrap(); };
    let empty = ShortcutPreference { chord: None };
    let mut owner = Controller::default(); owner.observe(&old); assert!(owner.is_active());
    owner.suspend();
    let mut occupied_old = Controller::default(); occupied_old.observe(&old); assert!(occupied_old.is_active());
    let mut occupied_new = Controller::default(); occupied_new.observe(&new); assert!(occupied_new.is_active());
    assert_eq!(owner.prepare(new.clone()), Err("taken-restore".into()));
    assert!(!owner.is_active());
    passed("candidate conflict reports that old registration also failed");
    occupied_new.stop();
    owner.prepare(new.clone()).unwrap(); owner.complete(false);
    assert_eq!(owner.error.as_deref(), Some("save-restore")); assert!(!owner.is_active());
    passed("failed save reports old registration unavailable");
    owner.prepare(empty.clone()).unwrap(); owner.complete(false);
    assert_eq!(owner.error.as_deref(), Some("save-restore")); assert!(!owner.is_active());
    owner.complete(true); // An unrelated preferences ACK must not erase registration failure.
    assert_eq!(owner.error.as_deref(), Some("taken"));
    passed("failed clear and unrelated ACK retain actual registration failure");
    occupied_old.stop();
    owner.prepare(new.clone()).unwrap(); owner.complete(false);
    assert!(owner.is_active()); assert_eq!(owner.error.as_deref(), Some("save"));
    let mut probe = Controller::default(); probe.observe(&new); assert!(probe.is_active()); probe.stop();
    owner.stop();
    passed("rollback retries old registration when it becomes available and frees candidate");
    let mut occupied = Controller::default(); occupied.observe(&old); assert!(occupied.is_active());
    let mut retry = Controller::default(); retry.observe(&old); assert!(!retry.is_active());
    occupied.stop();
    retry.prepare(old.clone()).unwrap(); retry.complete(false);
    assert!(retry.is_active()); assert_eq!(retry.error.as_deref(), Some("save")); retry.stop();
    passed("rollback releases same-chord candidate before restoring old registration");
    let mut owner = Controller::default(); owner.observe(&old); assert!(owner.is_active()); owner.suspend();
    let mut occupied = Controller::default(); occupied.observe(&old); assert!(occupied.is_active());
    owner.prepare(empty).unwrap(); owner.complete(true);
    assert!(!owner.is_active()); assert!(owner.error.is_none());
    owner.stop(); occupied.stop();
    passed("successful clear remains possible while old chord is occupied");
    for preference in [old, new] {
        let mut probe = Controller::default(); probe.observe(&preference); assert!(probe.is_active()); probe.stop();
    }
    passed("all task-owned registrations released");
}
