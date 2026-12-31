use super::*;
use serde_json::{Value, json};

#[cfg(any(feature="screen-tools-fixture",feature="notes-fixture"))]
pub(crate) fn corner_raster(main:Entity<Prototype>,night:bool,output:PathBuf,cx:&mut App) {
    settings_raster(main, night, output, Page::Features, false, cx);
}
#[cfg(any(feature="screen-tools-fixture",feature="notes-fixture"))]
pub(crate) fn appearance_raster(main:Entity<Prototype>,night:bool,output:PathBuf,cx:&mut App) {
    let menu = output.with_file_name(if night { "cat-menu-dark.png" } else { "cat-menu-light.png" });
    settings_raster(main.clone(), night, output, Page::General, false, cx);
    settings_raster(main, night, menu, Page::General, true, cx);
}
#[cfg(any(feature="screen-tools-fixture",feature="notes-fixture"))]
fn settings_raster(main:Entity<Prototype>,night:bool,output:PathBuf,page:Page,cat_menu:bool,cx:&mut App) {
    let mut projection=Projection::from_main(main.read(cx));
    projection.preview=true;
    projection.night=night;
    projection.desktop_writable=true;
    let narrow = page == Page::General && night;
    if page == Page::General {
        projection.language = if narrow { Language::English } else { Language::Chinese };
        projection.reduced = narrow;
    }
    let dimensions = size(px(if narrow { 520. } else { 580. }), px(440.));
    let settings = Rc::new(Cell::new(None));
    let opened = settings.clone();
    let opening=cx.open_window(WindowOptions {
        window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-3200.),px(100.)),dimensions))),
        titlebar:None,show:false,focus:false,is_resizable:false,
        window_background:WindowBackgroundAppearance::Transparent,..Default::default()
    },move |window,cx| {
        window.resize(dimensions);
        let view=cx.new(|cx| {
            let mut view=SettingsWindow::new(main,projection,window,cx);
            view.page=page;
            view
        });
        opened.set(Some(view.clone()));
        cx.new(|cx|Root::new(view,window,cx).bg(transparent_black()))
    });
    cx.spawn(async move |cx| {
        let handle=opening.await.unwrap();
        cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
        let view = settings.take().unwrap();
        let temp = output.with_extension("partial.png");
        cx.update_window(handle.into(), |_, window, cx| {
            window.bounds_changed(cx);
            let _ = window.draw(cx);
            if cat_menu {
                let trigger = view.read(cx).acceptance_bounds.borrow()["tray-icon-menu"].center();
                click_at(trigger, window, cx);
                let _ = window.draw(cx);
                let first = view.read(cx).acceptance_snapshot(window, cx);
                std::fs::write(output.with_extension("first.json"), serde_json::to_vec_pretty(&first).unwrap()).unwrap();
            }
        }).unwrap();
        if cat_menu { cx.background_executor().timer(std::time::Duration::from_millis(220)).await; }
        cx.update_window(handle.into(), |_, window, cx| {
            let _ = window.draw(cx);
            if cat_menu {
                let state = view.read(cx).acceptance_snapshot(window, cx);
                std::fs::write(output.with_extension("json"), serde_json::to_vec_pretty(&state).unwrap()).unwrap();
            }
            window.render_to_image().unwrap().save(&temp).unwrap();
        }).unwrap();
        if cat_menu {
            let mut trace = Vec::new();
            for action in ["down", "escape", "trigger", "outside", "trigger", "down", "enter", "enter",
                           "wheel-top", "pixels", "wheel-end", "wheel-end", "escape", "trigger", "wheel-end", "last"] {
                cx.update_window(handle.into(), |_, window, cx| {
                    let _ = window.draw(cx);
                    let center = |id: &str| view.read(cx).acceptance_bounds.borrow()[id].center();
                    match action {
                        "trigger" => click_at(center("tray-icon-menu"), window, cx),
                        "outside" => click_at(point(px(170.), px(185.)), window, cx),
                        "wheel-top" | "pixels" | "wheel-end" => {
                            let position = center("tray-icon-menu") - point(px(0.), px(65.));
                            let delta = match action {
                                "pixels" => ScrollDelta::Pixels(point(px(0.), px(-13.))),
                                "wheel-top" => ScrollDelta::Lines(point(0., 10.)),
                                _ => ScrollDelta::Lines(point(0., -10.)),
                            };
                            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                                position, delta, modifiers: Modifiers::default(),
                                source: ScrollSource::Pointer, touch_phase: TouchPhase::Moved,
                            }), cx);
                        }
                        "last" => click_at(center(&format!("tray-icon-menu-option-{}", ameow_next::cat_appearance::CatAppearance::ALL.len() - 1)), window, cx),
                        key => {
                            let keystroke = Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
                            window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                                keystroke, is_held: false, prefer_character_input: false,
                            }), cx);
                        }
                    }
                }).unwrap();
                cx.background_executor().timer(std::time::Duration::from_millis(if night { 40 } else { 180 })).await;
                cx.update_window(handle.into(), |_, window, cx| {
                    let _ = window.draw(cx);
                    let state = view.read(cx).acceptance_snapshot(window, cx);
                    trace.push(json!({"action":action, "menu":state["selects"][2],
                        "page_y": f32::from(view.read(cx).scroll.offset().y),
                        "menu_y": f32::from(view.read(cx).companion_scroll.offset().y)}));
                }).unwrap();
            }
            std::fs::write(output.with_extension("trace.json"), serde_json::to_vec_pretty(&trace).unwrap()).unwrap();
        }
        cx.update_window(handle.into(), |_,window,_| window.remove_window()).unwrap();
        std::fs::rename(temp, output).unwrap();
    }).detach();
}

#[cfg(any(feature="screen-tools-fixture",feature="notes-fixture"))]
fn click_at(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers: Modifiers::default() }), cx);
    window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { position, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { position, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: 1 }), cx);
}

pub(super) fn close_trace(event: &str, window: &Window) {
    use std::io::Write;
    let Some(root) = std::env::var_os("AMEOW_SETTINGS_CLOSE_TRACE") else { return; };
    let row = json!({"event":event,"time_us":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros(),"visible":window.is_visible(),"active":window.is_window_active()});
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(PathBuf::from(root).join("close-events.jsonl")) { let _=writeln!(file,"{row}"); }
}

impl SettingsWindow {
    pub(crate) fn fixture_command(
        &mut self,
        command: &Value,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        match command["action"].as_str().ok_or("Missing action")? {
            "page" => {
                let page = match command["page"].as_str() {
                    Some("general") => Page::General,
                    Some("shortcuts") => Page::Shortcuts,
                    Some("features") => Page::Features,
                    Some("download") => Page::Download,
                    Some("capture") => Page::Capture,
                    Some("notes") => Page::Notes,
                    Some("maintenance") => Page::UpdatesMaintenance,
                    _ => return Err("Unknown page".into()),
                };
                self.finish_shortcut(cx);
                self.wheel.clear();
                self.page = page;
                self.overlay = None;
                self.help_open = None;
                self.component_menu_open = false;
                for select in &mut self.selects {
                    select.open = false;
                }
                if page == Page::Notes {
                    self.reload_notes_preferences();
                }
                self.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
            "wheel" => self.fixture_wheel(command, window, cx)?,
            "scroll" => {
                self.wheel.clear();
                let y = command["y"].as_f64().ok_or("Missing y")? as f32;
                self.scroll.set_offset(point(px(0.), px(-y.max(0.))));
                cx.notify();
            }
            "select" => {
                let id = command["id"].as_str().ok_or("Missing preference id")?;
                let kind = PreferenceKind::ALL
                    .into_iter()
                    .find(|kind| kind.id() == id)
                    .ok_or("Unknown preference id")?;
                let index = command["index"].as_u64().ok_or("Missing option index")? as usize;
                if index >= kind.labels(self.projection.language).len() {
                    return Err("Invalid option index".into());
                }
                self.select_option(kind, index, cx);
            }
            "reduced" => {
                let mut next = self.projection.desktop.clone();
                next.reduced_motion = command["value"].as_bool().ok_or("Missing value")?;
                self.save_desktop(next, cx);
            }
            "corner_tools" => {
                let mut next = self.projection.desktop.clone();
                next.corner_tools = serde_json::from_value(command["value"].clone())
                    .map_err(|error| error.to_string())?;
                next.validate()?;
                self.save_desktop(next, cx);
            }
            "cat" => {
                let cat: ameow_next::desktop_preferences::Cat = serde_json::from_value(command["value"].clone()).map_err(|e| e.to_string())?;
                let index = match cat { ameow_next::desktop_preferences::Cat::Milk => 3, ameow_next::desktop_preferences::Cat::Ginger => 4, ameow_next::desktop_preferences::Cat::Soot => 5 };
                self.select_option(PreferenceKind::TrayIcon, index, cx);
            }
            "appearance" => {
                let appearance: ameow_next::cat_appearance::CatAppearance = serde_json::from_value(command["value"].clone()).map_err(|e| e.to_string())?;
                self.select_option(PreferenceKind::TrayIcon, appearance.index(), cx);
            }
            "download" => {
                let next =
                    serde_json::from_value(command["value"].clone()).map_err(|e| e.to_string())?;
                self.save_download_preferences(next, cx);
            }
            "notes" => {
                let next: ameow_next::notes::preferences::Preferences =
                    serde_json::from_value(command["value"].clone()).map_err(|e| e.to_string())?;
                self.save_note_change(
                    |current| {
                        let extra = current.extra.clone();
                        *current = next;
                        current.extra.extend(extra);
                    },
                    cx,
                );
            }
            "notes-backup" => {
                let parent = root.join("backups");
                std::fs::create_dir_all(&parent).map_err(|error| error.to_string())?;
                self.start_notes_archive(parent, false, cx);
            }
            "notes-restore" => {
                let name = command["archive"]
                    .as_str()
                    .ok_or("Missing archive filename")?;
                if name.contains(['/', '\\', ':']) || !name.ends_with(".zip") {
                    return Err("Use one task-owned backup filename".into());
                }
                self.start_notes_archive(root.join("backups").join(name), true, cx);
            }
            "placement-state" => {
                #[cfg(windows)]
                {
                    let a=self.main.update(cx,|main,_|main.native.as_ref().map(|native|anchor(native.hwnd))).map_err(|e|e.to_string())?.ok_or("Owned main is unavailable")?;
                    let mut r=RECT::default();
                    unsafe {GetWindowRect(hwnd(window),&mut r)}.map_err(|e|e.to_string())?;
                    return Ok(json!({"main":a.main,"work":a.work,"scale":a.scale,"settings":[r.left,r.top,r.right-r.left,r.bottom-r.top],"hwnd":hwnd(window).0 as isize,"visible":window.is_visible()}));
                }
                #[cfg(not(windows))]
                return Err("Placement probe is Windows-only".into());
            }
            "pointer-control" => {
                let id = command["id"].as_str().ok_or("Missing control id")?;
                let bounds = *self.acceptance_bounds.borrow().get(id).ok_or("Control has not rendered")?;
                let position = match (command["dx"].as_f64(),command["dy"].as_f64()) {
                    (Some(x),Some(y)) if x>=0. && y>=0. && x<f32::from(bounds.size.width) as f64 && y<f32::from(bounds.size.height) as f64 => bounds.origin+point(px(x as f32),px(y as f32)),
                    (None,None) => bounds.center(),
                    _ => return Err("Pointer position must be inside its owned control".into()),
                };
                let operation = command["operation"].as_str().ok_or("Missing pointer operation")?.to_owned();
                if !matches!(operation.as_str(),"move"|"down"|"up") { return Err("Unknown pointer operation".into()); }
                window.on_next_frame(move |window,cx| {
                    close_trace(&format!("dispatch-{operation}"),window);
                    let event = match operation.as_str() {
                        "move" => PlatformInput::MouseMove(MouseMoveEvent {position,pressed_button:None,modifiers:Modifiers::default()}),
                        "down" => PlatformInput::MouseDown(MouseDownEvent {position,button:MouseButton::Left,modifiers:Modifiers::default(),click_count:1,first_mouse:false}),
                        "up" => PlatformInput::MouseUp(MouseUpEvent {position,button:MouseButton::Left,modifiers:Modifiers::default(),click_count:1}),
                        _ => return,
                    };
                    window.dispatch_event(event,cx);
                    close_trace(&format!("dispatch-{operation}-return"),window);
                    window.refresh();
                });
                cx.notify();
            }
            "focus-control" => {
                let id = command["id"].as_str().ok_or("Missing control id")?;
                let focus = self.control_focus.borrow().get(id).cloned().ok_or("Unknown control")?;
                self.keyboard_focus = true;
                window.focus(&focus, cx);
                cx.notify();
            }
            "hover-control" | "click-control" => {
                let id = command["id"].as_str().ok_or("Missing control id")?;
                let position = self.acceptance_bounds.borrow().get(id).ok_or("Control has not rendered")?.center();
                let click = command["action"] == "click-control";
                self.keyboard_focus = false;
                window.on_next_frame(move |window,cx| {
                    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button:None, modifiers:Modifiers::default() }),cx);
                    if click {
                        window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { position, button:MouseButton::Left, modifiers:Modifiers::default(),click_count:1,first_mouse:false }),cx);
                        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { position, button:MouseButton::Left, modifiers:Modifiers::default(),click_count:1 }),cx);
                    }
                    window.refresh();
                });
                cx.notify();
            }
            "window-key" => {
                let stroke = Keystroke::parse_with_os(command["keystroke"].as_str().ok_or("Missing keystroke")?,cx.platform_info().os).map_err(|e|e.to_string())?;
                window.on_next_frame(move |window,cx| {
                    window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {keystroke:stroke,is_held:false,prefer_character_input:false}),cx);
                });
            }
            "native-close" => {
                #[cfg(windows)]
                unsafe { PostMessageW(Some(hwnd(window)),WM_CLOSE,windows::Win32::Foundation::WPARAM(0),windows::Win32::Foundation::LPARAM(0)).map_err(|e|e.to_string())?; }
                #[cfg(not(windows))]
                return Err("Native close probe is Windows-only".into());
            }
            "hide-settings" => {
                #[cfg(windows)]
                unsafe { let _=ShowWindow(hwnd(window),SW_HIDE); }
                #[cfg(not(windows))]
                return Err("Settings hide probe is Windows-only".into());
            }
            "close-settings" => self.close_settings(window, cx),
            "reload-capture" => self.reload_capture_settings(cx),
            "extension" => self.open_extension_popup(window, cx),
            "extension-step" => {
                let step = command["step_value"]
                    .as_u64()
                    .filter(|n| *n <= 4)
                    .ok_or("Invalid tutorial step")?;
                self.fixture_extension_step(step as u8);
                cx.notify();
            }
            "extension-replay" => {
                self.fixture_extension_replay();
                cx.notify();
            }
            "close-overlay" => self.close_settings_overlay(window, cx),
            "diagnostics" => {
                self.overlay = Some(maintenance::Overlay::Diagnostics);
                cx.notify();
            }
            "rate" => {
                let rate = command["bytes_per_second"]
                    .as_u64()
                    .ok_or("Missing limit")?;
                let mut next = self
                    .projection
                    .download
                    .ok_or("Download settings unavailable")?;
                next.bandwidth_limit_bytes_per_second = Some(rate);
                self.save_download_preferences(next, cx);
            }
            "shortcut" => {
                let target = match command["target"].as_str() {
                    Some("summon") => ShortcutTarget::Summon,
                    Some("capture") => ShortcutTarget::Capture,
                    Some("stop") => ShortcutTarget::StopRecording,
                    Some("notes") => ShortcutTarget::Notes,
                    _ => return Err("Unknown shortcut target".into()),
                };
                match command["operation"].as_str() {
                    Some("begin") => self.begin_shortcut(target, window, cx),
                    Some("clear") => self.clear_shortcut(target, cx),
                    Some("cancel") => self.cancel_shortcut(cx),
                    Some("finish") => self.finish_shortcut(cx),
                    Some("key") => {
                        let stroke = Keystroke::parse_with_os(
                            command["keystroke"].as_str().ok_or("Missing keystroke")?,
                            cx.platform_info().os,
                        )
                        .map_err(|e| e.to_string())?;
                        let event = KeyDownEvent {
                            keystroke: stroke,
                            is_held: false,
                            prefer_character_input: false,
                        };
                        self.shortcut_key(&event, window, cx);
                    }
                    _ => return Err("Unknown shortcut operation".into()),
                }
            }
            "shortcut-clear-regression" => {
                #[cfg(all(feature = "notes-fixture", windows))]
                {
                    return Ok(super::notes_fixture_clear_shortcuts(window, cx));
                }
                #[cfg(not(all(feature = "notes-fixture", windows)))]
                {
                    return Err(
                        "Shortcut clear fixture requires the Windows notes-fixture build".into(),
                    );
                }
            }
            "capture" => {
                #[cfg(windows)]
                {
                    let step = command["step"].as_u64().ok_or("Missing step")?;
                    let path = root.join(format!("settings-{step}.png"));
                    let receipt = root.join(format!("settings-{step}.capture.json"));
                    if path.exists() || receipt.exists() {
                        return Err("Capture output already exists".into());
                    }
                    let target = hwnd(window).0 as isize;
                    cx.background_executor().spawn(async move{
                        let result=ameow_next::screen_capture::capture_window(target).and_then(|image|{
                            image::save_buffer(&path,&image.rgba,image.width,image.height,image::ColorType::Rgba8).map_err(|e|e.to_string())?;
                            Ok(json!({"path":path,"width":image.width,"height":image.height,"method":"owned HWND Windows Graphics Capture"}))
                        });
                        let _=std::fs::write(receipt,serde_json::to_vec_pretty(&result).unwrap());
                    }).detach();
                    return Ok(json!({"capture_queued":true,"step":step}));
                }
                #[cfg(not(windows))]
                return Err("Window capture fixture is Windows-only".into());
            }
            _ => return Err("Unknown settings action".into()),
        }
        Ok(json!({"accepted":true,"state":self.acceptance_snapshot(window,cx)}))
    }
}
