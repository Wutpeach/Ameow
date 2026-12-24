use super::*;

const WIDTH: f32 = 280.;
const HEIGHT: f32 = 228.;

#[derive(Clone, Copy)]
struct Placement {
    bounds: Bounds<Pixels>,
    scale: f32,
}

fn placement(at: Point<Pixels>, work: Bounds<Pixels>, scale: f32, height: f32) -> Placement {
    let margin = px(4.);
    let width = px(WIDTH).min((work.size.width - margin * 2.).max(px(1.)));
    let height = px(height).min((work.size.height - margin * 2.).max(px(1.)));
    let left = work.left() + margin;
    let top = work.top() + margin;
    let x = (at.x + px(2.)).clamp(left, (work.right() - margin - width).max(left));
    let y = (at.y + px(2.)).clamp(top, (work.bottom() - margin - height).max(top));
    Placement {
        bounds: Bounds::new(point(x, y), size(width, height)),
        scale,
    }
}

fn action(index: usize, retry: bool) -> Action {
    match index {
        0 => Action::CopyKeep,
        1 => Action::Save,
        2 => Action::SaveAs,
        3 => Action::Tools,
        4 => Action::PinOriginal,
        5 if retry => Action::PinRetry,
        _ => Action::Close,
    }
}

struct PinMenu {
    editor: WeakEntity<CaptureEditor>,
    parent: AnyWindowHandle,
    handle: AnyWindowHandle,
    focus: FocusHandle,
    language: Language,
    night: bool,
    editing: bool,
    retry: bool,
    selected: Option<usize>,
    keyboard: bool,
    closing: bool,
    armed: bool,
    _subscriptions: Vec<Subscription>,
}

impl PinMenu {
    fn new(
        editor: WeakEntity<CaptureEditor>,
        parent: AnyWindowHandle,
        language: Language,
        night: bool,
        editing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        // GPUI focus only; the native window remains hidden until the visible-owner branch.
        w.focus(&focus, cx);
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            let _ = weak.update(cx, |menu, cx| menu.finish(None, w, cx));
            false
        });
        let subscriptions = vec![
            cx.observe_window_activation(w, |menu, w, cx| {
                if w.is_window_active() {
                    menu.armed = true;
                } else if menu.armed {
                    menu.finish(None, w, cx);
                }
            }),
            cx.on_release(|menu, cx| {
                if menu.closing {
                    return;
                }
                let editor = menu.editor.clone();
                let handle = menu.handle;
                cx.defer(move |cx| {
                    let _ = editor.update(cx, |v, cx| {
                        if v.pin_menu == Some(handle) {
                            v.pin_menu = None;
                            cx.notify();
                        }
                    });
                });
            }),
        ];
        Self {
            editor,
            parent,
            handle: w.window_handle(),
            focus,
            language,
            night,
            editing,
            retry: false,
            selected: None,
            keyboard: false,
            closing: false,
            armed: false,
            _subscriptions: subscriptions,
        }
    }

    fn finish(&mut self, selected: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.armed = false;
        w.remove_window();
        let editor = self.editor.clone();
        let parent = self.parent;
        let handle = self.handle;
        cx.defer(move |cx| {
            let current = editor
                .update(cx, |v, cx| {
                    if v.pin_menu != Some(handle) {
                        return false;
                    }
                    v.pin_menu = None;
                    cx.notify();
                    !v.closed && v.pin.is_some()
                })
                .unwrap_or(false);
            if current && let Some(selected) = selected {
                let _ = parent.update(cx, |_, w, cx| {
                    let _ = editor.update(cx, |v, cx| {
                        if !v.closed && v.pin.is_some() && v.pin_menu.is_none() {
                            w.focus(&v.focus, cx);
                            v.action(selected, w, cx);
                        }
                    });
                });
            }
        });
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            cx.stop_propagation();
            return;
        }
        let rows = 6 + usize::from(self.retry);
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if key == "escape" {
            self.finish(None, w, cx);
        } else if !primary && !mods.alt && matches!(key, "up" | "down" | "home" | "end" | "tab") {
            self.selected = Some(match key {
                "home" => 0,
                "end" => rows - 1,
                "up" => self.selected.map_or(rows - 1, |i| (i + rows - 1) % rows),
                "tab" if mods.shift => self.selected.map_or(rows - 1, |i| (i + rows - 1) % rows),
                _ => self.selected.map_or(0, |i| (i + 1) % rows),
            });
            self.keyboard = true;
            cx.notify();
        } else if !e.is_held && !mods.alt {
            let selected = match (key, primary, mods.shift) {
                ("c", true, false) => Some(Action::CopyKeep),
                ("s", true, false) => Some(Action::Save),
                ("s", true, true) => Some(Action::SaveAs),
                ("0", true, false) => Some(Action::PinOriginal),
                ("w", true, false) => Some(Action::Close),
                ("space", false, false) => Some(Action::Tools),
                ("enter", false, false) => self.selected.map(|i| action(i, self.retry)),
                _ => None,
            };
            if let Some(selected) = selected {
                self.finish(Some(selected), w, cx);
            }
        }
        cx.stop_propagation();
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let lang = self.language;
        let label = match index {
            0 => lang.text("复制", "Copy"),
            1 => lang.text("保存", "Save"),
            2 => lang.text("另存为…", "Save as…"),
            3 if self.editing => lang.text("完成标注", "Finish annotating"),
            3 => lang.text("标注", "Annotate"),
            4 => lang.text("恢复原始大小", "Original size"),
            5 if self.retry => lang.text("重试保存贴图", "Retry saving pin"),
            _ => lang.text("关闭", "Close"),
        };
        let primary = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let shortcut = match index {
            0 => format!("{primary}+C"),
            1 => format!("{primary}+S"),
            2 => format!("{primary}+Shift+S"),
            3 => "Space".to_owned(),
            4 => format!("{primary}+0"),
            5 if self.retry => String::new(),
            _ => format!("{primary}+W"),
        };
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        div()
            .id(("pin-menu-row", index))
            .w_full()
            .h(px(32.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .rounded(px(tokens::MENU_ITEM_RADIUS))
            .border_1()
            .border_color(if self.keyboard && self.selected == Some(index) {
                p.neutral.opacity(0.65)
            } else {
                transparent_black()
            })
            .when(self.selected == Some(index), |row| row.bg(m.well()))
            .active(move |row| row.bg(m.selected_segment()))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(p.primary_text())
            .cursor_pointer()
            .role(Role::MenuItem)
            .aria_label(format!("{label}, {shortcut}"))
            .on_hover(cx.listener(move |menu, inside: &bool, _, cx| {
                if *inside {
                    menu.keyboard = false;
                    menu.selected = Some(index);
                    cx.notify();
                } else if !menu.keyboard && menu.selected == Some(index) {
                    menu.selected = None;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |menu, _, w, cx| {
                menu.finish(Some(action(index, menu.retry)), w, cx)
            }))
            .child(div().min_w(px(0.)).truncate().child(label))
            .child(div().flex_none().text_color(p.neutral).child(shortcut))
            .into_any_element()
    }
}

impl Render for PinMenu {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.editor.upgrade().is_none() && !self.closing {
            self.finish(None, w, cx);
        }
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let mut panel = div()
            .id("pin-menu-panel")
            .size_full()
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(tokens::MENU_RADIUS))
            .bg(m.menu_fill())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .overflow_y_scroll()
            .role(Role::Menu)
            .aria_label(self.language.text("贴图操作", "Pinned image actions"))
            .on_mouse_down_out(cx.listener(|menu, _, w, cx| menu.finish(None, w, cx)));
        for index in 0..(6 + usize::from(self.retry)) {
            if index == 3 || index == 5 {
                panel = panel.child(
                    div()
                        .h(px(1.))
                        .flex_none()
                        .mx(px(6.))
                        .my(px(4.))
                        .bg(m.control_edge()),
                );
            }
            panel = panel.child(self.row(index, cx));
        }
        div()
            .id("pin-menu-root")
            .size_full()
            .p(px(4.))
            .font(tokens::desktop_ui_font())
            .text_color(p.primary_text())
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|menu, _, w, cx| menu.finish(None, w, cx)),
            )
            .child(panel)
    }
}

impl CaptureEditor {
    pub(super) fn dismiss_pin_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(handle) = self.pin_menu.take() else {
            return false;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, popup, _| popup.remove_window());
        });
        cx.notify();
        true
    }

    pub(super) fn open_pin_menu(
        &mut self,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_pin_menu(cx);
        if self.closed || self.pin.is_none() {
            return;
        }
        let show = w.is_visible();
        let retry = self.pin_save_failed;
        let height = if retry { HEIGHT + 32. } else { HEIGHT };
        let place = if show {
            match popup_space(w, at) {
                Ok((at, work, scale)) => placement(at, work, scale, height),
                Err(error) => {
                    self.message = Some(error);
                    cx.notify();
                    return;
                }
            }
        } else {
            Placement {
                bounds: Bounds::new(point(px(-30000.), px(-30000.)), size(px(WIDTH), px(height))),
                scale: 1.,
            }
        };
        let editor = cx.weak_entity();
        let parent = self.handle;
        let (language, night, editing) = (self.language, self.night, self.pin_return.is_some());
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(place.bounds)),
                kind: WindowKind::PopUp,
                titlebar: None,
                show: false,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |popup, cx| {
                cx.new(|cx| {
                    let mut menu =
                        PinMenu::new(editor.clone(), parent, language, night, editing, popup, cx);
                    menu.retry = retry;
                    menu
                })
            },
        );
        match opened {
            Ok(handle) => {
                let popup: AnyWindowHandle = handle.into();
                self.pin_menu = Some(popup);
                cx.spawn(async move |_, cx| {
                    let live = editor
                        .update(cx, |v, _| {
                            !v.closed && v.pin.is_some() && v.pin_menu == Some(popup)
                        })
                        .unwrap_or(false);
                    if !live {
                        let _ = handle.update(cx, |_, w, _| w.remove_window());
                        return;
                    }
                    #[cfg(windows)]
                    let result = {
                        let owner = parent
                            .update(cx, |_, w, _| native::hwnd(w))
                            .ok()
                            .and_then(Result::ok);
                        let menu = handle
                            .update(cx, |menu, w, _| {
                                menu.armed = show;
                                native::hwnd(w)
                            })
                            .ok()
                            .and_then(Result::ok);
                        // SetWindowPos can call display_changed synchronously.
                        let placed = owner.zip(menu).is_some_and(|(owner, menu)| {
                            place_popup(owner, menu, place, show).is_ok()
                        });
                        if placed {
                            let _ = handle.update(cx, |_, w, cx| {
                                w.bounds_changed(cx);
                                w.refresh();
                            });
                        }
                        placed
                    };
                    #[cfg(target_os = "macos")]
                    let result = matches!(
                        handle.update(cx, |menu, w, cx| {
                            menu.armed = show;
                            parent.update(cx, |_, owner, _| place_popup(owner, w, place, show))
                        }),
                        Ok(Ok(Ok(())))
                    );
                    if !result {
                        let _ = handle.update(cx, |menu, w, cx| menu.finish(None, w, cx));
                    }
                })
                .detach();
                cx.notify();
            }
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
            }
        }
    }
}

fn popup_space(
    parent: &Window,
    at: Point<Pixels>,
) -> Result<(Point<Pixels>, Bounds<Pixels>, f32), String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{Foundation::POINT, Graphics::Gdi::*, UI::HiDpi::*};
        let hwnd = native::hwnd(parent)?;
        let mut origin = POINT::default();
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return Err("Could not locate pinned image".into());
        }
        let parent_scale = (GetDpiForWindow(hwnd) as f32 / 96.).max(0.01);
        let physical = POINT {
            x: origin.x + (at.x.as_f32() * parent_scale).round() as i32,
            y: origin.y + (at.y.as_f32() * parent_scale).round() as i32,
        };
        let monitor = MonitorFromPoint(physical, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return Err("Could not locate popup display".into());
        }
        let (mut dx, mut dy) = (96, 96);
        let scale =
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
                dx as f32 / 96.
            } else {
                parent_scale
            };
        let r = info.rcWork;
        return Ok((
            point(px(physical.x as f32 / scale), px(physical.y as f32 / scale)),
            Bounds::new(
                point(px(r.left as f32 / scale), px(r.top as f32 / scale)),
                size(
                    px((r.right - r.left) as f32 / scale),
                    px((r.bottom - r.top) as f32 / scale),
                ),
            ),
            scale,
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let native = crate::native::handle(parent)
            .window()
            .ok_or("Pinned image window unavailable")?;
        let point = native.convertPointToScreen(objc2_foundation::NSPoint::new(
            at.x.as_f32() as f64,
            (parent.viewport_size().height - at.y).as_f32() as f64,
        ));
        let at = [
            point.x as f32,
            (crate::native::desktop_top() - point.y) as f32,
        ];
        let work = crate::native::rect_edges(crate::native::screen_at(at).visibleFrame());
        Ok((
            gpui::point(px(at[0]), px(at[1])),
            Bounds::new(
                gpui::point(px(work[0]), px(work[1])),
                size(px(work[2] - work[0]), px(work[3] - work[1])),
            ),
            1.,
        ))
    }
}

fn place_popup(
    #[cfg(windows)] owner: windows::Win32::Foundation::HWND,
    #[cfg(windows)] hwnd: windows::Win32::Foundation::HWND,
    #[cfg(target_os = "macos")] parent: &Window,
    #[cfg(target_os = "macos")] popup: &Window,
    place: Placement,
    show: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::{Graphics::Dwm::*, UI::WindowsAndMessaging::*};
        if show && !IsWindowVisible(owner).as_bool() {
            return Err("Hidden PIN window".into());
        }
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner.0 as isize);
        let policy = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&policy as *const DWMNCRENDERINGPOLICY).cast(),
            std::mem::size_of_val(&policy) as u32,
        );
        native::place_client(hwnd, place.bounds, place.scale)?;
        if !show {
            return Ok(());
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
    }
    #[cfg(target_os = "macos")]
    {
        let window = crate::native::handle(popup)
            .window()
            .ok_or("Pinned image menu unavailable")?;
        crate::native::configure_overlay(&window);
        window.setHasShadow(true);
        if let Ok(panel) = window.clone().downcast::<objc2_app_kit::NSPanel>() {
            panel.setBecomesKeyOnlyIfNeeded(false);
        }
        if let Some(parent) = crate::native::handle(parent).window() {
            unsafe {
                parent.addChildWindow_ordered(&window, objc2_app_kit::NSWindowOrderingMode::Above);
            }
        }
        let b = place.bounds;
        crate::native::set_bounds(
            &window,
            [
                b.origin.x.as_f32().round() as i32,
                b.origin.y.as_f32().round() as i32,
                b.size.width.as_f32().round() as i32,
                b.size.height.as_f32().round() as i32,
            ],
        );
        if show {
            window.makeKeyAndOrderFront(None);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Bounds, HEIGHT, WIDTH, placement, point, px, size};

    #[test]
    fn popup_can_extend_beyond_a_small_image_and_stays_inside_work_area() {
        let work = Bounds::new(point(px(-1920.), px(-100.)), size(px(1920.), px(1080.)));
        let placed = placement(point(px(-50.), px(950.)), work, 1.5, HEIGHT);
        assert_eq!(placed.bounds.size, size(px(WIDTH), px(HEIGHT)));
        assert_eq!(placed.scale, 1.5);
        assert!(placed.bounds.left() >= work.left());
        assert!(placed.bounds.top() >= work.top());
        assert!(placed.bounds.right() <= work.right());
        assert!(placed.bounds.bottom() <= work.bottom());
        let near = placement(point(px(-1000.), px(100.)), work, 1., HEIGHT);
        assert_eq!(near.bounds.origin, point(px(-998.), px(102.)));
    }

    #[test]
    fn popup_size_clamps_to_small_work_areas() {
        let work = Bounds::new(point(px(10.), px(20.)), size(px(180.), px(160.)));
        let placed = placement(point(px(179.), px(159.)), work, 1., HEIGHT);
        assert_eq!(placed.bounds.origin, point(px(14.), px(24.)));
        assert_eq!(placed.bounds.size, size(px(172.), px(152.)));
    }
}
