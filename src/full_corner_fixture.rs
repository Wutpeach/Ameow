//! Bounded, off-screen native exercise. All state and images belong to the supplied root.
use crate::{Assets, Options, Prototype, download_ui, native, tokens};
use gpui::{AppContext, Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size};
use std::{borrow::Cow, io::Write, path::PathBuf, time::Duration};

pub(super) fn run(root: PathBuf) {
    assert!(root.is_absolute() && !root.exists(), "use a fresh absolute task directory");
    std::fs::create_dir_all(&root).unwrap();
    let mut options = Options::from_args();
    options.fixture = true;
    options.preview = false;
    options.preview_session = None;
    options.exit_after_ms = Some(180_000);
    let completion = root.clone();
    let appearance_fixture = std::env::var_os("AMEOW_CAT_APPEARANCE_FIXTURE").is_some();
    options.tray_fixture = appearance_fixture && std::env::var_os("AMEOW_CAT_APPEARANCE_TRAY").is_some();
    let preferences_root=std::env::var_os("AMEOW_CORNER_PREFS_ROOT").map(PathBuf::from).unwrap_or_else(||root.join("desktop-data"));
    gpui_platform::application().with_assets(Assets).run(move |cx| {
        gpui_component::init(cx);
        cx.text_system().add_fonts(tokens::LATIN_FONT_BYTES.into_iter().map(Cow::Borrowed).collect()).unwrap();
        let view_root=root.clone();
        let view_preferences_root=preferences_root.clone();
        #[cfg(all(feature="notes-fixture", debug_assertions))]
        let (control_ui, captured) = download_ui::DownloadUi::notes_test_transport();
        let opening = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(-3200.), px(200.)), size(px(228.), px(228.))))),
            kind: WindowKind::PopUp, show: false, focus: false,
            window_background: WindowBackgroundAppearance::Transparent,
            is_resizable: false, is_minimizable: false, ..Default::default()
        }, move |window, cx| cx.new(|cx| {
            let mut view = Prototype::new(options, window, cx);
            view.desktop_preferences=ameow_next::desktop_preferences::Preferences::load(&view_preferences_root).unwrap();
            if !appearance_fixture { view.fixture_appearance = Some(legacy_fixture_cat(view.desktop_preferences.cat)); }
            view.corner_actions=view.desktop_preferences.visible_tools();
            view.corner=crate::full_corner::CornerPresentation::new(view.corner_actions.len());
            view.desktop_preferences_root=Some(view_preferences_root.clone());
            view.production_preferences=appearance_fixture;
            view.model.set_reduced(view.desktop_preferences.reduced_motion, view.now());
            view.anchor = [-3200., 200.];
            view.native = Some(native::Native::attach(window, None));
            #[cfg(all(feature="notes-fixture", debug_assertions))]
            if std::env::var_os("AMEOW_SKIP_FIXTURE").is_some() {
                view.downloads = Some(control_ui);
            }
            if view.downloads.is_none() { view.downloads = Some(if appearance_fixture {
                download_ui::DownloadUi::native_acceptance(view_preferences_root.clone())
            } else {
                let mut ui = download_ui::DownloadUi::controlled_preview();
                ui.set_preview_scene(&crate::preview::find("full.idle").unwrap());
                ui
            }); }
            view.model.keyboard(true, view.now());
            view.clamped_target = true;
            view.screens = Some(crate::capture_host::ScreenTools::load(view_root.join("screen-data")));
            view.notes_store = Some(ameow_next::notes::store::Store::new(&view_root.join("notes-data")));
            view.notes_enabled = true;
            let scale=view.native.as_ref().unwrap().scale();
            native::fixture_pointer(Some([view.anchor[0]+10.*scale, view.anchor[1]+10.*scale]));
            view
        }));
        cx.spawn(async move |cx| {
            let handle = opening.await.unwrap();
            let mut step = 0_u64;
            let mut command_ms = 0_u64;
            let mut interval = Duration::from_millis(25);
            #[cfg(any(feature="notes-fixture",feature="screen-tools-fixture"))]
            let mut recording = None;
            let mut performance: Option<(String, u64)> = None;
            let mut states = std::fs::File::create(root.join("states.jsonl")).unwrap();
            loop {
                cx.background_executor().timer(interval).await;
                let stop = handle.update(cx, |view, window, cx| {
                    if appearance_fixture { view.poll_downloads(window, cx); }
                    if let Ok(bytes) = std::fs::read(root.join("command.json"))
                        && let Ok(command) = serde_json::from_slice::<serde_json::Value>(&bytes)
                        && let Some(next) = command["step"].as_u64().filter(|next| *next > step)
                    {
                        step = next;
                        let now = view.now();
                        command_ms = now;
                        match command["action"].as_str() {
                            Some("full") => { view.model.keyboard(true, now); view.clamped_target = true; }
                            Some("compact") => { view.model.request_compact(now); view.clamped_target = false; }
                            #[cfg(any(feature="notes-fixture",feature="screen-tools-fixture"))]
                            Some("record-collapse") => {
                                recording = Some((now, 0));
                                interval = Duration::from_millis(8);
                                native::fixture_pointer(Some([view.anchor[0] - 800., view.anchor[1] - 800.]));
                                if command["automatic"] != true {
                                    view.model.request_compact(now);
                                    view.clamped_target = false;
                                }
                            }
                            Some("appearance") if appearance_fixture => {
                                let appearance = serde_json::from_value(command["value"].clone()).unwrap();
                                let accepted = view.downloads.as_mut().unwrap().request_cat_appearance(appearance, now);
                                std::fs::write(root.join("appearance-result.json"), serde_json::to_vec(&accepted).unwrap()).unwrap();
                            }
                            Some("pose") => {
                                performance = None;
                                view.fixture_mascot_pose = command["state"].as_str().and_then(crate::mascot::preview_pose);
                            }
                            Some("performance") => {
                                performance = command["name"].as_str().map(|name| (name.to_owned(), now));
                            }
                            Some("pointer") => {
                                let x=command["x"].as_f64().unwrap_or(-800.) as f32;
                                let y=command["y"].as_f64().unwrap_or(-800.) as f32;
                                let scale=view.native.as_ref().unwrap().scale();
                                native::fixture_pointer(Some([view.anchor[0]+x*scale,view.anchor[1]+y*scale]));
                            }
                            Some("button") if !appearance_fixture => {
                                let position = point(px(command["x"].as_f64().unwrap() as f32), px(command["y"].as_f64().unwrap() as f32));
                                let operation = command["op"].as_str().unwrap().to_owned();
                                window.on_next_frame(move |window, cx| {
                                    use gpui::{PlatformInput, MouseMoveEvent, MouseDownEvent, MouseUpEvent, MouseButton};
                                    let event = match operation.as_str() {
                                        "move" => PlatformInput::MouseMove(MouseMoveEvent {position,pressed_button:None,modifiers:Default::default()}),
                                        "down" => PlatformInput::MouseDown(MouseDownEvent {position,button:MouseButton::Left,modifiers:Default::default(),click_count:1,first_mouse:false}),
                                        "up" => PlatformInput::MouseUp(MouseUpEvent {position,button:MouseButton::Left,modifiers:Default::default(),click_count:1}),
                                        _ => return,
                                    };
                                    window.dispatch_event(event,cx);
                                    window.refresh();
                                });
                            }
                            Some("window-drag") => {
                                view.model.locks.drag=command["active"].as_bool().unwrap();
                                view.model.locks_changed(now);
                            }
                            Some("toggle") => view.corner.toggle(now, view.model.reduced),
                            Some("blur") => {view.corner.blur(now);window.focus(&view.focus,cx);}
                            Some("focus") => {
                                if let Some(index)=command["index"].as_u64().map(|i|i as usize).filter(|i|*i<view.corner_actions.len()+1) {
                                    window.focus(&view.corner_focus[index],cx); view.corner_keyboard=true;
                                }
                            }
                            Some("key") => {
                                let stroke=gpui::Keystroke::parse_with_os(command["key"].as_str().unwrap_or("escape"),cx.platform_info().os).unwrap();
                                window.on_next_frame(move |window,cx| {
                                    window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {keystroke:stroke,is_held:false,prefer_character_input:false}),cx);
                                });
                            }
                            Some("preferences") => {
                                let production=view.production_preferences;
                                view.production_preferences=true;
                                view.desktop_preferences_root=Some(preferences_root.clone());
                                let result=serde_json::from_value(command["preferences"].clone()).map_err(|e|e.to_string())
                                    .and_then(|p|view.save_desktop_preferences(p,cx));
                                if result.is_ok() && !appearance_fixture { view.fixture_appearance = Some(legacy_fixture_cat(view.desktop_preferences.cat)); }
                                std::fs::write(root.join("preferences-result.json"),serde_json::to_vec(&result).unwrap()).unwrap();
                                view.production_preferences=production;
                            }
                            Some("download") if !appearance_fixture => {
                                interval = Duration::from_millis(10);
                                use ameow_next::download::{progress::TransferPhase, queue::JobPhase};
                                let name = command["phase"].as_str().unwrap();
                                let phase = match name {
                                    "validate" => JobPhase::Validating,
                                    "save" => JobPhase::Publishing,
                                    "held" => JobPhase::Held,
                                    "success" => JobPhase::Success,
                                    "failure" => JobPhase::Failure,
                                    "cancel" => JobPhase::Cancelled,
                                    _ => JobPhase::Downloading,
                                };
                                let id = command["job"].as_u64().unwrap_or(1);
                                let mut job = crate::queue_fixture::job(id, phase, Some(id),
                                    command["fraction"].as_f64().map(|v| v as f32));
                                if let Some(sample) = &mut job.transfer_progress {
                                    sample.merging = name == "merge";
                                    if name == "encode" {
                                        sample.skip_id = command["skip_id"].as_u64();
                                        sample.media_speed = command["rate"].as_f64();
                                    }
                                    sample.phase = match name {
                                        "audio" => TransferPhase::Audio,
                                        "process" => TransferPhase::Processing,
                                        "encode" => TransferPhase::Transcoding,
                                        "clip" => TransferPhase::Clip,
                                        _ => TransferPhase::Primary,
                                    };
                                }
                                view.language = if command["english"] == true { crate::ui_text::Language::English }
                                    else { crate::ui_text::Language::Chinese };
                                let ui = view.downloads.as_mut().unwrap();
                                ui.language = if command["english"] == true { crate::ui_text::Language::English }
                                    else { crate::ui_text::Language::Chinese };
                                ui.snapshot = Some(crate::queue_fixture::snapshot(vec![job]).into());
                                ui.present(&mut view.model, &mut view.indicator, now);
                            }
                            Some("scene") => {
                                let name=command["name"].as_str().unwrap_or("full.idle");
                                let scene=crate::preview::find(name).unwrap();
                                view.downloads.as_mut().unwrap().set_preview_scene(&scene);
                                view.model.state(match scene.state.as_str() {
                                    "resolving"=>crate::Stage::Resolving,"downloading"=>crate::Stage::Downloading,
                                    "transcoding"=>crate::Stage::Transcoding,"success"=>crate::Stage::Success,
                                    "failure"=>crate::Stage::Failure,_=>crate::Stage::Idle
                                },0.46,now);
                            }
                            Some("menu") => {if command["open"].as_bool().unwrap_or(true) {view.show_context_menu(cx);} else {view.close_menu(cx);}}
                            Some("info") => {view.full_info_pinned=command["open"].as_bool().unwrap_or(true);}
                            Some("theme") => {
                                let night = command["night"].as_bool().unwrap_or(false);
                                if appearance_fixture {
                                    use ameow_next::download::settings::{LanguagePreference, ThemePreference};
                                    view.downloads.as_mut().unwrap().request_preferences(
                                        if night { ThemePreference::Dark } else { ThemePreference::Light },
                                        LanguagePreference::Chinese, now);
                                } else { view.night = night; }
                            }
                            Some("reduced") => view.model.set_reduced(command["value"].as_bool().unwrap_or(false),now),
                            Some("visible") => {
                                let visible = command["value"].as_bool().unwrap();
                                if let Some(ui) = &mut view.downloads { ui.hidden = !visible; }
                                if let Some(native) = &view.native {
                                    if visible { crate::tray::Tray::restore_quiet(native.hwnd); }
                                    else { crate::tray::Tray::hide(native.hwnd); }
                                }
                            }
                            // Defer PNG compression to the replay script for short transitions.
                            #[cfg(any(feature="notes-fixture",feature="screen-tools-fixture"))]
                            Some("download-frame") if !appearance_fixture => {
                                let image = window.render_to_image().unwrap();
                                std::fs::write(root.join(format!("frame-{step}.rgba")), image.as_raw()).unwrap();
                            }
                            Some("capture") => {
                                #[cfg(any(feature="notes-fixture",feature="screen-tools-fixture"))]
                                window.render_to_image().unwrap().save(root.join(format!("frame-{step}.png"))).unwrap();
                            }
                            #[cfg(all(feature="app-update-fixture", any(feature="notes-fixture", feature="screen-tools-fixture"), debug_assertions))]
                            Some("settings") => {
                                let main=cx.entity();let night=view.night;let output=root.join("settings-corner.png");
                                cx.defer(move |cx| crate::settings_window::fixture_corner_raster(main,night,output,cx));
                            }
                            #[cfg(all(feature="app-update-fixture", any(feature="notes-fixture", feature="screen-tools-fixture"), debug_assertions))]
                            Some("appearance-settings") => {
                                let main = cx.entity(); let night = view.night;
                                let output = root.join(if night { "settings-appearance-dark.png" } else { "settings-appearance-light.png" });
                                cx.defer(move |cx| crate::settings_window::fixture_appearance_raster(main,night,output,cx));
                            }
                            Some("quit") => {cx.quit();return true;}
                            _=>{}
                        }
                        cx.notify();
                    }
                    if let Some((name, at)) = &performance {
                        view.fixture_mascot_pose = crate::mascot::preview_pose(&format!("mascot-{name}@{}", view.now().saturating_sub(*at)));
                        cx.notify();
                    }
                    #[cfg(all(feature="notes-fixture",debug_assertions))]
                    for cmd in captured.try_iter() {
                        use ameow_next::download::queue::QueueCommand;
                        let message = match cmd {
                            QueueCommand::SkipEncoding { job, attempt, skip_id } => format!("skip {job} {attempt} {skip_id}"),
                            QueueCommand::Cancel(job) => format!("cancel {job}"),
                            _ => continue,
                        };
                        std::fs::write(root.join(format!("action-{step}.txt")), message).unwrap();
                    }
                    #[cfg(any(feature="notes-fixture",feature="screen-tools-fixture"))]
                    if let Some((start, last)) = recording {
                        if view.now() >= start + 1200 {
                            recording = None;
                            interval = Duration::from_millis(25);
                        } else if last != view.last_frame_us {
                            let image = window.render_to_image().unwrap();
                            std::fs::write(root.join(format!("collapse-{}-{}x{}.rgba", view.last_frame_us, image.width(), image.height())), image.as_raw()).unwrap();
                            recording = Some((start, view.last_frame_us));
                        }
                    }
                    let state=serde_json::json!({"step":step,"pid":std::process::id(),"ms":view.now(),
                        "render_us":view.last_frame_us,"target_full":view.model.target_full,
                        "reveal":view.mascot_reveal.progress,"art_scale":view.mascot_reveal.presentation().art_scale,"art_alpha":view.mascot_reveal.alpha(),
                        "command_ms":command_ms, "download_label":view.live_label(), "stage":format!("{:?}",view.model.stage),
                        "settings":view.downloads.as_ref().and_then(|ui|ui.settings()),
                        "settings_pending":view.downloads.as_ref().is_some_and(|ui|ui.settings_pending),
                        "classic_when_collapsed":view.desktop_preferences.classic_when_collapsed,
                        "compact_appearance":view.desktop_preferences.compact_appearance(view.cat_appearance()),
                        "mascot_pose":format!("{:?}",view.mascot.pose),
                        "mascot_next_wake_ms":view.fixture_mascot_wake,
                        "visible":view.native.as_ref().is_some_and(native::Native::visible),
                        "window_focused":view.native.as_ref().is_some_and(crate::global_shortcut::focused),
                        "hwnd":view.native.as_ref().map(|native|native.hwnd.0 as usize),
                        "dpi_scale":view.native.as_ref().map(native::Native::scale),
                        "tray":view.tray.as_ref().map(crate::tray::Tray::appearance_fixture_snapshot),
                        "source_commit":option_env!("AMEOW_DEV_BUILD_COMMIT"),
                        "source_sha256":option_env!("AMEOW_DEV_BUILD_SOURCE_SHA256"),
                        "fullness":view.model.fullness,"anchor":view.anchor,"night":view.night,"reduced":view.model.reduced,
                        "viewport":[f32::from(window.viewport_size().width),f32::from(window.viewport_size().height)],
                        "focused":view.corner_focus.iter().map(|f|f.is_focused(window)).collect::<Vec<_>>(),
                        "next_corner_wake_ms":view.corner.next_wake_ms(view.now()),"full_ui":view.full_acceptance_snapshot()});
                    writeln!(states,"{state}").unwrap();states.flush().unwrap();
                    std::fs::write(root.join("state.json"),state.to_string()).unwrap();
                    false
                }).unwrap_or(true);
                if stop {break;}
            }
        }).detach();
    });
    native::fixture_pointer(None);
    std::fs::write(completion.join("application-returned.json"),serde_json::json!({"application_run_returned":true}).to_string()).unwrap();
}

fn legacy_fixture_cat(cat: ameow_next::desktop_preferences::Cat) -> ameow_next::cat_appearance::CatAppearance {
    use ameow_next::{cat_appearance::CatAppearance, desktop_preferences::Cat};
    match cat { Cat::Milk => CatAppearance::Milk, Cat::Ginger => CatAppearance::Ginger, Cat::Soot => CatAppearance::Soot }
}
