use super::*;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Overlay {
    Extension,
    Diagnostics,
    RateLimit,
}

pub(super) struct ExtensionTutorial {
    elapsed: Duration,
    tick: Option<Instant>,
    manual: Option<u8>,
    path: Result<PathBuf, String>,
    copied: Option<bool>,
    anchors: Rc<RefCell<[Option<Bounds<Pixels>>; 4]>>,
    origin: Rc<Cell<Option<Point<Pixels>>>>,
}
impl Default for ExtensionTutorial {
    fn default() -> Self {
        Self {
            elapsed: Duration::ZERO,
            tick: None,
            manual: None,
            path: Err("E_SESSION_HOST_MISSING".into()),
            copied: None,
            anchors: Rc::new(RefCell::new([None; 4])),
            origin: Rc::new(Cell::new(None)),
        }
    }
}
impl ExtensionTutorial {
    fn step(&self) -> u8 {
        self.manual.unwrap_or_else(|| {
            [980, 2380, 3780, 5180]
                .into_iter()
                .filter(|at| self.elapsed.as_millis() >= *at)
                .count() as u8
        })
    }
    fn revealed(&self) -> u8 {
        self.manual.map_or_else(
            || (self.elapsed.as_millis() / 1400 + 1).min(4) as u8,
            |step| (step + 1).min(4),
        )
    }
    fn replay(&mut self) {
        self.elapsed = Duration::ZERO;
        self.tick = None;
        self.manual = None;
        self.copied = None;
    }
    fn advance(&mut self, now: Instant, visible: bool, reduced: bool) -> bool {
        if !visible || self.manual.is_some() {
            self.tick = None;
            return false;
        }
        if reduced {
            self.elapsed = Duration::from_millis(6400);
            self.tick = None;
            return false;
        }
        if let Some(previous) = self.tick {
            self.elapsed = (self.elapsed + now.saturating_duration_since(previous))
                .min(Duration::from_millis(6400));
        }
        self.tick = (self.elapsed.as_millis() < 6400).then_some(now);
        self.tick.is_some()
    }
}

impl SettingsWindow {
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn fixture_extension_step(&mut self, step: u8) {
        self.extension_take_over();
        self.extension_tutorial.manual = Some(step);
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn fixture_extension_replay(&mut self) {
        self.extension_tutorial.replay();
    }
    pub(super) fn preview_extension_popup(&mut self, state: &str) {
        self.overlay = Some(Overlay::Extension);
        self.extension_tutorial = ExtensionTutorial::default();
        self.extension_tutorial.path = Ok(PathBuf::from("C:/Apps/Ameow/browser-extension"));
        if state == "browser-connect-copy-failed" {
            self.extension_tutorial.copied = Some(false);
        }
        if state == "browser-connect-failed" {
            self.extension_tutorial.path = Err("E_SESSION_REGISTRATION".into());
        }
    }
    pub(super) fn maintenance_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        div()
            .flex()
            .flex_col()
            .child(self.group_heading(l.text("应用更新", "App updates")))
            .child(self.update_switch(0, cx))
            .child(self.update_switch(1, cx))
            .child(self.group_separator())
            .child(self.components_page(cx))
            .child(self.group_separator())
            .child(self.group_heading(l.text("诊断", "Diagnostics")))
            .child(
                self.settings_row(
                    l.text("状态与版本", "Status & versions"),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.button(
                            "view-component-diagnostics",
                            l.text("查看…", "View…"),
                            true,
                            ButtonStyle::Standard,
                            cx,
                            |this, window, cx| {
                                this.overlay = Some(Overlay::Diagnostics);
                                this.focus_overlay("close-settings-overlay", window, cx);
                            },
                        ))
                        .child(self.icon_button(
                            "copy-maintenance-diagnostics",
                            "icons/copy.svg",
                            l.text("复制诊断", "Copy diagnostics"),
                            self.projection.queue.is_some(),
                            cx,
                            |this, _, cx| {
                                let _ = this.main.update(cx, |main, cx| {
                                    let now = main.now();
                                    if let Some(ui) = &mut main.downloads {
                                        ui.copy_preparation_diagnostic(now);
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                        .into_any_element(),
                ),
            )
            .child(self.group_separator())
            .child(self.group_heading(l.text("关于", "About")))
            .child(self.app_update_section(cx))
            .child(
                self.settings_row(
                    l.text("项目与许可", "Project & licenses"),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(self.icon_button(
                            "project-link",
                            "icons/github.svg",
                            "GitHub · Wutpeach/Ameow",
                            true,
                            cx,
                            |this, _, cx| {
                                if !this.projection.preview {
                                    cx.open_url("https://github.com/Wutpeach/Ameow");
                                }
                            },
                        ))
                        .child(self.icon_button(
                            "third-party-licenses",
                            "icons/file-text.svg",
                            l.text("第三方许可", "Third-party licenses"),
                            true,
                            cx,
                            |this, window, cx| this.open_notices(window, cx),
                        ))
                        .into_any_element(),
                ),
            )
            .into_any_element()
    }
    fn focus_overlay(&self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_scroll.set_offset(point(px(0.),px(0.)));
        let focus = self
            .control_focus
            .borrow_mut()
            .entry(id.into())
            .or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true))
            .clone();
        window.focus(&focus, cx);
        cx.notify();
    }
    pub(super) fn open_extension_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_shortcut(cx);
        self.help_open = None;
        self.component_menu_open = false;
        self.overlay = Some(Overlay::Extension);
        self.extension_tutorial = ExtensionTutorial::default();
        self.extension_tutorial.path = self
            .projection
            .extension_location
            .as_ref()
            .map(|(_, directory)| Ok(directory.clone()))
            .unwrap_or_else(ameow_next::browser_sessions::native::extension_directory);
        if !self.projection.preview && !self.projection.bridge_config_pending {
            self.session_command(
                ameow_next::download::queue::QueueCommand::InstallBrowserBridge,
                cx,
            );
        }
        self.focus_overlay("close-settings-overlay", window, cx);
    }
    pub(super) fn close_settings_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.overlay.take();
        self.extension_tutorial.tick = None;
        let id = match was {
            Some(Overlay::Extension) => "component-extension-setup",
            Some(Overlay::RateLimit) => "download-rate-limit-menu",
            _ => "view-component-diagnostics",
        };
        if let Some(focus) = self.control_focus.borrow().get(id) {
            window.focus(focus, cx);
        }
        cx.notify();
    }
    pub(super) fn extension_take_over(&mut self) {
        if self.overlay == Some(Overlay::Extension) && self.extension_tutorial.manual.is_none() {
            self.extension_tutorial.manual = Some(self.extension_tutorial.step());
            self.extension_tutorial.tick = None;
        }
    }
    pub(super) fn extension_tick(&mut self, window: &mut Window) {
        let previous_elapsed = self.extension_tutorial.elapsed;
        let visible = self.overlay == Some(Overlay::Extension)
            && self.components_visible
            && window.is_visible()
            && window.is_window_active();
        if self
            .extension_tutorial
            .advance(Instant::now(), visible, self.projection.reduced)
        {
            window.request_animation_frame();
        } else if previous_elapsed != self.extension_tutorial.elapsed {
            window.request_animation_frame();
        }
    }
    pub(super) fn move_overlay_focus(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut ids = vec!["close-settings-overlay"];
        if self.overlay == Some(Overlay::Extension) {
            if self.extension_tutorial.path.is_ok() {
                ids.push("extension-copy-path");
            }
            ids.push("extension-replay");
            ids.push("extension-step-1");
            for (step, id) in [
                (1, "extension-step-2"),
                (2, "extension-step-3"),
                (3, "extension-step-4"),
            ] {
                if self.extension_tutorial.step() >= step {
                    ids.push(id);
                }
            }
            if !self.projection.bridge_config_pending
                && self
                    .projection
                    .bridge_config_result
                    .as_ref()
                    .is_some_and(Result::is_err)
            {
                ids.push("extension-setup-retry");
            }
        } else if self.overlay == Some(Overlay::RateLimit) {
            ids.push("rate-limit-input");
            ids.push("save-rate-limit");
        } else {
            ids.push("copy-component-diagnostic");
            if self.projection.preparation_retry_available {
                ids.push("retry-component-preparation");
            }
        }
        let controls = self.control_focus.borrow();
        let current = ids
            .iter()
            .position(|id| controls.get(*id).is_some_and(|f| f.is_focused(window)))
            .unwrap_or(0);
        let next = if backwards {
            (current + ids.len() - 1) % ids.len()
        } else {
            (current + 1) % ids.len()
        };
        if let Some(focus) = controls.get(ids[next]) {
            self.reveal_focus.set(true);
            window.focus(focus, cx);
        }
        cx.notify();
    }
    pub(super) fn settings_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let title = match self.overlay {
            Some(Overlay::Extension) => l.text("配置扩展", "Set up extension"),
            Some(Overlay::RateLimit) => l.text("下载限速", "Download speed limit"),
            _ => l.text("诊断", "Diagnostics"),
        };
        let body = match self.overlay {
            Some(Overlay::Extension) => self.extension_popup_body(cx),
            Some(Overlay::RateLimit) => self.rate_limit_body(cx),
            _ => self.component_diagnostics(cx),
        };
        div()
            .id("settings-modal-layer")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(p.primary_text().opacity(0.12))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_settings_overlay(window, cx)),
            )
            .child(
                div()
                    .id("settings-modal")
                    .role(Role::Dialog)
                    .aria_label(title)
                    .w(px(428.))
                    .max_h(px(408.))
                    .min_h(px(0.))
                    .p(px(16.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(material.rim())
                    .bg(material.settings_film())
                    .flex()
                    .flex_col()
                    .capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                        this.extension_take_over();
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_between()
                            .mb(px(8.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(self.icon_button(
                                "close-settings-overlay",
                                "icons/x.svg",
                                l.text("关闭", "Close"),
                                true,
                                cx,
                                |this, window, cx| this.close_settings_overlay(window, cx),
                            )),
                    )
                    .child(
                        div()
                            .id("settings-modal-scroll")
                            .track_scroll(&self.overlay_scroll)
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .child(body),
                    ),
            )
            .into_any_element()
    }
    fn tutorial_control(&self, index: usize, child: AnyElement) -> Div {
        let anchors = self.extension_tutorial.anchors.clone();
        div()
            .on_children_prepainted(move |children, window, _| {
                if let Some(bounds) = children.first() {
                    let mut anchors = anchors.borrow_mut();
                    if anchors[index] != Some(*bounds) {
                        anchors[index] = Some(*bounds);
                        window.request_animation_frame();
                    }
                }
            })
            .child(child)
    }
    fn extension_popup_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let tutorial = &self.extension_tutorial;
        let step = tutorial.step();
        let revealed = tutorial.revealed();
        let path = tutorial
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| {
                l.text("扩展路径不可用", "Extension path unavailable")
                    .into()
            });
        let mut body = div().flex().flex_col().child(
            div()
                .h(px(44.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(10.))
                .bg(material.well())
                .child(
                    div()
                        .id("extension-path-value")
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(12.))
                        .truncate()
                        .child(path.clone())
                        .tooltip_above(&self.tooltips, {
                            let path = path.clone();
                            move |_, cx| {
                                cx.new(|_| ValueTooltip {
                                    path: path.clone(),
                                    night: p.night,
                                })
                                .into()
                            }
                        }),
                )
                .child(self.icon_button(
                    "extension-copy-path",
                    if tutorial.copied == Some(true) {
                        "icons/check.svg"
                    } else {
                        "icons/copy.svg"
                    },
                    l.text("复制路径", "Copy path"),
                    tutorial.path.is_ok(),
                    cx,
                    |this, window, cx| {
                        this.extension_take_over();
                        if let Ok(path) = &this.extension_tutorial.path {
                            this.extension_tutorial.copied = Some(
                                !this.projection.preview
                                    && crate::tray::copy_text(
                                        hwnd(window),
                                        &path.to_string_lossy(),
                                    )
                                    .is_ok(),
                            );
                        }
                        cx.notify();
                    },
                )),
        );
        if tutorial.copied == Some(false) {
            body = body.child(inline_notice(
                p,
                l.text("无法复制路径，请重试。", "Cannot copy path. Try again."),
                true,
            ));
        }
        if tutorial.path.is_err() {
            body = body.child(inline_notice(
                p,
                l.text(
                    "找不到配套扩展，请使用完整 Ameow 产品包。",
                    "Matching extension is missing. Use the complete Ameow package.",
                ),
                true,
            ));
        }
        let pin = |number: u8| {
            div()
                .size(px(20.))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .bg(p.primary_text())
                .text_color(p.surface)
                .opacity(if number <= revealed { 1. } else { 0. })
                .child(number.to_string())
        };
        let action = |id: &'static str, label: &'static str, next: u8, cx: &mut Context<Self>| {
            self.tutorial_control(
                usize::from(next - 1),
                self.button(
                    id,
                    label,
                    next <= step + 1,
                    ButtonStyle::Standard,
                    cx,
                    move |this, _, cx| {
                        this.extension_take_over();
                        this.extension_tutorial.manual = Some(next);
                        this.extension_tutorial.copied = None;
                        cx.notify();
                    },
                ),
            )
        };
        let developer = self.settings_switch(
            "extension-step-1",
            l.text("开发者模式", "Developer mode"),
            step >= 1,
            true,
            cx,
            |this, cx| {
                this.extension_take_over();
                this.extension_tutorial.manual = Some(if this.extension_tutorial.step() >= 1 {
                    0
                } else {
                    1
                });
                cx.notify();
            },
        );
        let origin = tutorial.origin.clone();
        let scene = div()
            .on_children_prepainted(move |children, window, _| {
                if let Some(bounds) = children.first() {
                    if origin.replace(Some(bounds.origin)) != Some(bounds.origin) {
                        window.request_animation_frame();
                    }
                }
            })
            .relative()
            .w_full()
            .h(px(220.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .overflow_hidden()
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(6.))
                            .border_b_1()
                            .border_color(p.border)
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child(l.text("浏览器扩展", "Browser extensions")),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(6.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(l.text("扩展", "Extensions")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(pin(1))
                                    .child(l.text("开发者模式", "Developer mode"))
                                    .child(self.tutorial_control(0, developer)),
                            ),
                    )
                    .child(
                        div()
                            .px(px(10.))
                            .pb(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(pin(2))
                            .child(action(
                                "extension-step-2",
                                l.text("加载已解压的扩展", "Load unpacked"),
                                2,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .p(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(pin(3))
                            .child(action(
                                "extension-step-3",
                                if step >= 3 {
                                    l.text("扩展路径已粘贴", "Extension path pasted")
                                } else {
                                    l.text("粘贴扩展路径", "Paste extension path")
                                },
                                3,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.))
                            .child(pin(4))
                            .child(action(
                                "extension-step-4",
                                l.text("选择文件夹", "Select folder"),
                                4,
                                cx,
                            )),
                    ),
            );
        let mut scene = scene;
        if !self.projection.reduced
            && tutorial.manual.is_none()
            && tutorial.elapsed.as_millis() < 6000
            && tutorial.origin.get().is_some()
            && tutorial.anchors.borrow().iter().all(Option::is_some)
        {
            let at = tutorial.elapsed.as_millis() as f32;
            let origin = tutorial.origin.get().unwrap();
            let anchors = tutorial.anchors.borrow();
            let points: Option<Vec<Point<Pixels>>> = anchors
                .iter()
                .map(|bounds| bounds.map(|bounds| bounds.center() - origin))
                .collect();
            let points = points.unwrap();
            let target = ((at / 1400.) as usize).min(3);
            let from = if target == 0 {
                point(px(12.), px(35.))
            } else {
                points[target - 1]
            };
            let to = points[target];
            let progress = ((at - target as f32 * 1400. - 150.) / 450.).clamp(0., 1.);
            let q = 1. - (1. - progress).powi(3);
            let pointer = from + (to - from) * q;
            let (x, y) = (f32::from(pointer.x), f32::from(pointer.y));
            scene = scene.child(
                div().absolute().left(px(x)).top(px(y)).child(
                    svg()
                        .path("icons/mouse-pointer-2.svg")
                        .w(px(20.))
                        .h(px(24.))
                        .text_color(p.primary_text()),
                ),
            );
            let click = ((at - target as f32 * 1400. - 900.) / 180.).clamp(0., 1.);
            if click > 0. && click < 1. {
                scene = scene.child(
                    div()
                        .absolute()
                        .left(px(x - 5.))
                        .top(px(y - 5.))
                        .size(px(14. + click * 12.))
                        .rounded_full()
                        .border_2()
                        .border_color(p.blue.opacity(1. - click)),
                );
            }
        }
        body = body.child(
            div()
                .mt(px(12.))
                .p(px(12.))
                .rounded(px(12.))
                .bg(material.well())
                .child(
                    div()
                        .mb(px(8.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(l.text("操作演示", "Demo")),
                        )
                        .child(self.icon_button(
                            "extension-replay",
                            "icons/rotate-ccw.svg",
                            l.text("重新演示", "Replay demo"),
                            true,
                            cx,
                            |this, _, cx| {
                                this.extension_tutorial.replay();
                                cx.notify();
                            },
                        )),
                )
                .child(scene)
                .when(step >= 4, |s| {
                    s.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.neutral)
                            .child(l.text("演示完成", "Demo complete")),
                    )
                }),
        );
        if let Some(Err(_)) = &self.projection.bridge_config_result {
            body = body.child(
                div()
                    .mt(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(error_text(p))
                            .child(l.text(
                                "浏览器连接配置未完成。",
                                "Browser connection setup is incomplete.",
                            )),
                    )
                    .child(self.button(
                        "extension-setup-retry",
                        l.text("重试", "Retry"),
                        !self.projection.bridge_config_pending,
                        ButtonStyle::Standard,
                        cx,
                        |this, _, cx| {
                            this.session_command(
                                ameow_next::download::queue::QueueCommand::InstallBrowserBridge,
                                cx,
                            )
                        },
                    )),
            );
        }
        body.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use super::*;
    #[test]
    fn tutorial_has_four_ordered_steps_and_stops_at_completion() {
        let mut t = ExtensionTutorial::default();
        let start = Instant::now();
        assert!(t.advance(start, true, false));
        for (ms, step) in [
            (979, 0),
            (980, 1),
            (2380, 2),
            (3780, 3),
            (5180, 4),
            (6400, 4),
        ] {
            t.elapsed = Duration::from_millis(ms);
            assert_eq!(t.step(), step);
        }
        assert!(!t.advance(start + Duration::from_millis(6400), true, false));
        t.replay();
        assert_eq!(t.step(), 0);
        assert!(t.manual.is_none());
    }
    #[test]
    fn hidden_time_manual_takeover_and_reduced_motion_do_not_advance_pointer() {
        let mut t = ExtensionTutorial::default();
        let start = Instant::now();
        t.advance(start, true, false);
        t.advance(start + Duration::from_secs(1), true, false);
        t.advance(start + Duration::from_secs(2), false, false);
        t.advance(start + Duration::from_secs(60), true, false);
        assert_eq!(t.elapsed, Duration::from_secs(1));
        t.manual = Some(2);
        assert!(!t.advance(start + Duration::from_secs(61), true, false));
        assert_eq!(t.step(), 2);
        t.replay();
        assert!(!t.advance(start, true, true));
        assert_eq!(t.step(), 4);
        assert_eq!(t.revealed(), 4);
    }
}
