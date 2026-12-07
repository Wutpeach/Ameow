use crate::{Assets, Options, Prototype, download_ui, full_toolbar, native, tokens};
use gpui::{AppContext, Bounds, WindowBounds, WindowKind, WindowOptions, WindowBackgroundAppearance, point, px, size};
use std::{borrow::Cow, io::Write, path::PathBuf, time::Duration};

pub(super) fn run(root: PathBuf) {
    assert!(root.is_absolute() && !root.exists(), "use a fresh absolute task directory");
    std::fs::create_dir_all(&root).unwrap();
    let mut options = Options::from_args();
    options.fixture = true;
    options.preview = false;
    options.preview_session = None;
    options.exit_after_ms = Some(120_000);
    options.measure = Some(std::io::BufWriter::new(std::fs::File::create(root.join("render.jsonl")).unwrap()));
    options.native_metrics = Some(root.join("native.jsonl").to_string_lossy().into());
    let completion = root.clone();
    gpui_platform::application().with_assets(Assets).run(move |cx| {
        gpui_component::init(cx);
        cx.text_system().add_fonts(tokens::LATIN_FONT_BYTES.into_iter().map(Cow::Borrowed).collect()).unwrap();
        let handle = cx.open_window(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(-3200.), px(200.)), size(px(80.), px(80.))))),
            kind: WindowKind::PopUp, show: false, focus: false,
            window_background: WindowBackgroundAppearance::Transparent,
            is_resizable: false, is_minimizable: false, ..Default::default()
        }, move |window, cx| cx.new(|cx| {
            let mut view = Prototype::new(options, window, cx);
            view.anchor = [-3200., 200.];
            view.native = Some(native::Native::attach(window, view.native_metrics.take()));
            view.downloads = Some(download_ui::DownloadUi::controlled_preview());
            view.downloads.as_mut().unwrap().set_preview_scene(&crate::preview::find("full.idle").unwrap());
            native::fixture_pointer(Some([-4000., -4000.]));
            view
        })).unwrap();
        cx.spawn(async move |cx| {
            let mut step = 0_u64;
            let mut frames = std::fs::File::create(root.join("states.jsonl")).unwrap();
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let stop = handle.update(cx, |view, window, cx| {
                    if let Ok(bytes) = std::fs::read(root.join("command.json")) {
                        if let Ok(command) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                            if let Some(next) = command["step"].as_u64().filter(|next| *next > step) {
                                step = next;
                                let now = view.now();
                                match command["action"].as_str() {
                                    Some("full") => {
                                        native::fixture_pointer(Some([view.anchor[0] + 100., view.anchor[1] + 100.]));
                                        view.model.keyboard(true, now); view.clamped_target = true;
                                    }
                                    Some("compact") => {
                                        native::fixture_pointer(Some([-4000., -4000.]));
                                        view.model.request_compact(now); view.clamped_target = false;
                                    }
                                    Some("hover") => view.toolbar.hover(command["index"].as_u64().map(|i| i as usize), now, view.model.reduced),
                                    Some("toolbar-replay") => view.toolbar = full_toolbar::ToolbarPresentation::new(view.toolbar_actions.len()),
                                    Some("preferences") => {
                                        let previous = view.production_preferences;
                                        view.production_preferences = true;
                                        view.desktop_preferences_root = Some(root.join("desktop-data"));
                                        let result = serde_json::from_value(command["preferences"].clone())
                                            .map_err(|error| error.to_string())
                                            .and_then(|preferences| view.save_desktop_preferences(preferences, cx));
                                        view.production_preferences = previous;
                                        std::fs::write(root.join("preferences-result.json"), serde_json::to_vec(&result).unwrap()).unwrap();
                                    }
                                    Some("wheel") => view.toolbar.wheel(command["delta"].as_f64().unwrap_or(44.) as f32, now, view.model.reduced),
                                    Some("press") => view.toolbar.press(command["y"].as_f64().unwrap_or(100.) as f32),
                                    Some("drag") => view.toolbar.drag(command["y"].as_f64().unwrap_or(50.) as f32, now, view.model.reduced),
                                    Some("release") => view.toolbar.release(command["y"].as_f64().unwrap_or(50.) as f32, now, view.model.reduced),
                                    Some("key") => { view.toolbar.keyboard(command["key"].as_str().unwrap_or("home"), now, view.model.reduced); }
                                    Some("focus") => {
                                        if let Some(index) = command["index"].as_u64().map(|i|i as usize).filter(|i|*i < view.toolbar_focus.len()) {
                                            window.focus(&view.toolbar_focus[index], cx);
                                        }
                                    }
                                    Some("theme") => view.night = command["night"].as_bool().unwrap_or(false),
                                    Some("language") => view.language = if command["english"].as_bool().unwrap_or(false) { crate::ui_text::Language::English } else { crate::ui_text::Language::Chinese },
                                    Some("reduced") => view.model.set_reduced(command["value"].as_bool().unwrap_or(false), now),
                                    Some("pointer") => {
                                        let x = command["x"].as_f64().unwrap_or(-800.) as f32;
                                        let y = command["y"].as_f64().unwrap_or(-800.) as f32;
                                        let scale = view.native.as_ref().map_or(1., native::Native::scale);
                                        native::fixture_pointer(Some([view.anchor[0] + x * scale, view.anchor[1] + y * scale]));
                                    }
                                    Some("scene") => {
                                        let scene = crate::preview::find(command["name"].as_str().unwrap_or("full.idle")).unwrap();
                                        view.downloads.as_mut().unwrap().set_preview_scene(&scene);
                                    }
                                    Some("quit") => { cx.quit(); return true; }
                                    _ => {}
                                }
                                cx.notify();
                            }
                        }
                    }
                    let now = view.now();
                    let state = serde_json::json!({
                        "ms":now,"unix_us":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros(),
                        "step":step,"pid":std::process::id(),"fullness":view.model.fullness,"target_full":view.model.target_full,
                        "queue_open":view.downloads.as_ref().is_some_and(|ui|ui.queue_open),
                        "focused_tools":view.toolbar_focus.iter().map(|focus|focus.is_focused(window)).collect::<Vec<_>>(),
                        "geometry":{"surface":view.model.geometry().surface,"native":view.model.geometry().native,"gutter":view.model.geometry().gutter,"radius":view.model.geometry().radius},
                        "visual_offset":view.visual_offset,"scales":(0..view.toolbar_actions.len()).map(|i|view.toolbar.scale(i,now)).collect::<Vec<_>>(),
                        "viewport":[f32::from(window.viewport_size().width),f32::from(window.viewport_size().height)],
                        "full_ui":view.full_acceptance_snapshot()
                    });
                    writeln!(frames,"{state}").unwrap(); frames.flush().unwrap();
                    std::fs::write(root.join("state.tmp"),state.to_string()).unwrap();
                    let _ = std::fs::rename(root.join("state.tmp"),root.join("state.json"));
                    false
                }).unwrap_or(true);
                if stop { break; }
            }
        }).detach();
    });
    native::fixture_pointer(None);
    std::fs::write(completion.join("returned.json"), r#"{"application_run_returned":true}"#).unwrap();
}
