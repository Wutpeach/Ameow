use super::*;

const BAR_H: f32 = 38.;
const HELP_ROW: f32 = 24.;
const HELP_TOGGLE: f32 = 30.;
const GAP: f32 = 8.;

fn candidate_notice(snapshot: &CandidateSnapshot, lang: Language) -> Option<&'static str> {
    // A provider may return no children while window snapping still works.
    if snapshot.warnings.iter().any(|w| {
        w.starts_with("E_CAPTURE_AX_PERMISSION:")
            || w.starts_with("E_CAPTURE_ACCESSIBILITY_PERMISSION:")
    }) {
        return Some(lang.text(
            "可手动框选。要吸附控件，请允许辅助功能访问",
            "Drag to select. Allow Accessibility access to snap to controls.",
        ));
    }
    if snapshot.candidates.is_empty()
        && snapshot.warnings.iter().any(|w| {
            matches!(
                w.split(':').next(),
                Some(
                    "E_CAPTURE_WINDOWS"
                        | "E_CAPTURE_ACCESSIBILITY"
                        | "E_CAPTURE_ACCESSIBILITY_COM"
                        | "E_CAPTURE_ACCESSIBILITY_THREAD"
                        | "E_CAPTURE_ACCESSIBILITY_TIMEOUT"
                )
            )
        })
    {
        return Some(lang.text(
            "暂时无法吸附，请手动框选",
            "Snapping unavailable. Drag to select.",
        ));
    }
    None
}

fn operation_notice(raw: &str, lang: Language) -> &str {
    if raw.starts_with("E_CAPTURE_CLIPBOARD") {
        lang.text(
            "复制失败，请重试或保存图片",
            "Copy failed. Retry or save the image.",
        )
    } else if raw.starts_with("Save failed") {
        lang.text(
            "保存失败，请重试或选择另存为",
            "Save failed. Retry or choose Save as.",
        )
    } else if raw.starts_with("E_SCREEN_SETTINGS") || raw.starts_with("E_CAPTURE_PROPERTIES") {
        lang.text("设置未保存，请重试", "Settings not saved. Try again.")
    } else if raw.starts_with("E_CAPTURE_POINTER") {
        lang.text(
            "无法读取指针，可关闭包含指针后继续",
            "Pointer unavailable. Turn off Include pointer to continue.",
        )
    } else if raw
        .split(':')
        .next()
        .is_some_and(|code| code.contains("PERMISSION"))
    {
        lang.text(
            "请检查系统录屏权限后重试",
            "Check screen recording permissions and retry.",
        )
    } else if raw.starts_with("E_SCREEN_RECORD") {
        lang.text(
            "无法切换到录屏，请检查录屏状态后重试",
            "Check the recorder and try switching again.",
        )
    } else if raw.contains("E_") {
        lang.text("操作未完成，请重试", "Action failed. Try again.")
    } else {
        raw
    }
}

// The toolbar owns its hit targets even when a full-screen selection leaves no free margin.
fn bar_anchor(
    [vw, vh]: [f32; 2],
    width: f32,
    selection: Option<[f32; 4]>,
    toolbar: Option<[f32; 4]>,
) -> [f32; 2] {
    let left = 16_f32.min((vw - width - GAP).max(0.));
    let bottom = (vh - 16.).max(0.);
    let clear = |x: f32, y: f32, rect: Option<[f32; 4]>| {
        rect.is_none_or(|[ox, oy, ow, oh]| {
            x + width + GAP <= ox
                || x >= ox + ow + GAP
                || y <= oy - GAP
                || y - BAR_H >= oy + oh + GAP
        })
    };
    let right = |r: Option<[f32; 4]>| r.map_or(left, |[x, _, w, _]| x + w + GAP);
    let above = |r: Option<[f32; 4]>| r.map_or(bottom, |[_, y, _, _]| y - GAP);
    for avoid in [selection, None] {
        for y in [bottom, above(selection), above(toolbar)] {
            for x in [left, right(selection), right(toolbar)] {
                if x >= GAP
                    && x + width <= vw - GAP
                    && y <= bottom
                    && y >= BAR_H + GAP
                    && clear(x, y, toolbar)
                    && clear(x, y, avoid)
                {
                    return [x, y];
                }
            }
        }
    }
    [left, bottom]
}

impl CaptureEditor {
    pub(super) fn success(&mut self, message: &'static str, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.success_at = Some(now);
        self.message = Some(message.into());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.success_at == Some(now) && v.message.as_deref() == Some(message) {
                    v.message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn surface(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let m = NeutralMaterial::new(self.night);
        div()
            .id(id)
            .occlude()
            .on_mouse_move(cx.listener(|v, _, _, cx| {
                if v.compact.clear_hover() {
                    cx.notify();
                }
            }))
            .rounded(px(10.))
            .bg(m.settings_film())
            .border_1()
            .border_color(m.control_edge())
            .text_size(px(12.))
            .line_height(px(18.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.double_click_selection = None;
                    cx.stop_propagation()
                }),
            )
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .when(self.pin.is_some(), |s| {
                s.on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, w, cx| {
                    if v.help_open {
                        v.dismiss_layer(w, cx);
                    }
                    cx.stop_propagation()
                }),
            )
    }

    fn help_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let lang = self.language;
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let region = self.selection_complete.is_some();
        let mut panel = self
            .surface("capture-options-panel", cx)
            .bg(m.menu_fill())
            .p(px(6.))
            .shadow(m.menu_shadow());
        if self.selection_handler.is_some() {
            for (id, label, key, active, action) in [
                (
                    "capture-pointer",
                    lang.text("包含指针", "Include pointer"),
                    "I",
                    self.selection_controls.pointer,
                    Action::Pointer,
                ),
                (
                    "capture-assist",
                    lang.text("定位辅助", "Magnifier"),
                    "F",
                    self.selection_controls.assist,
                    Action::Assist,
                ),
            ] {
                if region && matches!(action, Action::Pointer) {
                    continue;
                }
                let state = if active {
                    lang.text("开", "On")
                } else {
                    lang.text("关", "Off")
                };
                panel = panel.child(
                    div()
                        .id(id)
                        .role(Role::Button)
                        .aria_label(format!("{label} {state}"))
                        .h(px(HELP_TOGGLE))
                        .px(px(8.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(m.well()))
                        .opacity(if self.selection_saving { 0.6 } else { 1. })
                        .child(label)
                        .child(div().text_color(p.neutral).child(key))
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_color(if active { p.blue } else { p.neutral })
                                .child(state),
                        )
                        .on_click(cx.listener(move |v, _, w, cx| v.action(action, w, cx))),
                );
            }
            panel = panel.child(div().my(px(4.)).h(px(1.)).bg(m.control_edge()));
        }
        let hint = |label: &'static str, key: &'static str| {
            div()
                .min_h(px(HELP_ROW))
                .px(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .child(label)
                .child(div().text_color(p.neutral).child(key))
        };
        panel = panel
            .child(hint(
                if self.selected_area {
                    lang.text("拖动时微调", "Nudge on drag")
                } else {
                    lang.text("移动指针", "Move pointer")
                },
                "WASD / ←↑↓→",
            ))
            .child(hint(
                lang.text("移动 10 像素", "Move 10 px"),
                "Shift + ←↑↓→",
            ));
        if !self.selected_area {
            panel = panel.child(hint(lang.text("切换吸附目标", "Cycle targets"), "Tab"));
        } else if region {
            panel = panel.child(hint(lang.text("使用选区", "Use region"), "Enter"));
        } else {
            if self.radial {
                panel = panel
                    .child(hint(lang.text("打开圆盘", "Open radial menu"), "Ctrl+Tab"))
                    .child(hint(
                        lang.text("按方向选工具", "Choose by direction"),
                        "1–8",
                    ));
            } else {
                panel = panel
                    .child(hint(lang.text("选择工具", "Choose tool"), "Q W E R A S"))
                    .child(hint(
                        lang.text("展开属性", "Tool style"),
                        lang.text("再按一次 / P", "Repeat / P"),
                    ));
            }
            if self.radial {
                panel = panel
                    .child(hint(lang.text("马赛克", "Mosaic"), "R"))
                    .child(hint(lang.text("标注属性", "Tool style"), "P"));
            }
            panel = panel
                .child(hint(
                    lang.text("粗细 / 字号 / 粒度", "Width / size / block"),
                    lang.text("滚轮", "Wheel"),
                ))
                .child(hint(
                    lang.text("透明度", "Opacity"),
                    if cfg!(windows) {
                        lang.text("Ctrl + 滚轮", "Ctrl + Wheel")
                    } else {
                        lang.text("⌘ + 滚轮", "⌘ + Wheel")
                    },
                ))
                .child(hint(lang.text("复制并退出", "Copy and exit"), "Enter"))
                .child(hint(
                    lang.text("贴图", "Pin"),
                    lang.text("中键", "Middle click"),
                ));
        }
        if self.selection_controls.assist && (!self.selected_area || region) {
            panel = panel
                .child(hint(lang.text("切换颜色格式", "HEX / RGB"), "Shift"))
                .child(hint(lang.text("复制色值", "Copy color"), "C"))
                .child(hint(lang.text("切换坐标原点", "Coordinate origin"), "P"));
        }
        panel.child(hint(lang.text("返回", "Back"), "Esc"))
    }

    fn obstacles(&self, w: &Window) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
        if !self.selected_area || self.pin.is_some() {
            return (None, None);
        }
        let rect = self.screen_rect(self.doc.selection, w);
        let viewport = self.viewport(w);
        let [x, y, width, height] = rect;
        if self.selection_complete.is_some() {
            let [_, badge] = selection::badge_anchor(rect, viewport[1]);
            let top = y.min(badge);
            return (
                Some([
                    x,
                    top,
                    width.max(116.),
                    (y + height).max(badge + selection::BADGE_HEIGHT) - top,
                ]),
                None,
            );
        }
        let (below, anchor, h) = self.overlay_toolbar_position(rect, viewport);
        let bw = self.overlay_size(viewport[0])[0];
        let left = (x + width - bw).clamp(8., (viewport[0] - bw - 8.).max(8.));
        (
            Some(rect),
            Some([left, if below { anchor } else { anchor - h }, bw, h]),
        )
    }

    fn bar_items(
        &self,
        width: f32,
    ) -> impl Iterator<Item = (&'static str, &'static str, Action, &'static str, f32)> {
        let lang = self.language;
        let chinese = lang == Language::Chinese;
        let region = self.selection_complete.is_some();
        let first = if region {
            self.selected_area.then_some((
                "capture-confirm",
                lang.text("使用选区", "Use region"),
                Action::Confirm,
                "",
                80.,
            ))
        } else {
            (self.can_record() && !self.uses_compact()).then_some((
                "capture-record",
                lang.text("录屏", "Record"),
                Action::Record,
                "",
                if chinese { 44. } else { 58. },
            ))
        };
        let second = if region {
            Some((
                "capture-cancel",
                lang.text("取消", "Cancel"),
                Action::Close,
                "",
                54.,
            ))
        } else if self.selected_area && self.radial && width >= 320. {
            if self.tool.is_some() || self.selected.is_some() {
                Some((
                    "capture-tool-style",
                    self.group().label(chinese),
                    Action::Parameters,
                    "P",
                    78.,
                ))
            } else {
                Some((
                    "capture-radial",
                    lang.text("圆盘", "Radial"),
                    Action::Radial,
                    "Ctrl+Tab",
                    102.,
                ))
            }
        } else {
            None
        };
        let help = (
            "capture-help",
            lang.text("选项与帮助", "Options & help"),
            Action::Help,
            "F1",
            if chinese { 102. } else { 124. },
        );
        [first, second, Some(help)].into_iter().flatten()
    }

    fn bar_width(&self, width: f32) -> f32 {
        self.bar_items(width)
            .fold(8_f32, |sum, item| sum + item.4 + 2.)
            .min((width - 16.).max(0.))
    }

    pub(super) fn clear_lens(&self, w: &Window, mut at: [f32; 2]) -> [f32; 2] {
        if self.drag.is_some() {
            return at;
        }
        let [vw, vh] = self.viewport(w);
        let [pw, ph] = selection::PANEL_SIZE;
        let (selection, toolbar) = self.obstacles(w);
        let width = self.bar_width(vw);
        let [left, bottom] = bar_anchor([vw, vh], width, selection, toolbar);
        let notice = self.message.is_some()
            || (!self.selected_area && candidate_notice(&self.candidates, self.language).is_some());
        let top = bottom - BAR_H - GAP - if notice { 64. } else { 0. };
        let right = left + if notice { 320. } else { width } + GAP;
        if at[0] + pw > left && at[0] < right && at[1] + ph > top && at[1] < bottom + GAP {
            if top - ph >= GAP {
                at[1] = top - ph;
            } else if right + pw <= vw - GAP {
                at[0] = right;
            }
        }
        at
    }

    pub(super) fn help_replaces_toolbar(&self, w: &Window) -> bool {
        // On compact displays the wrapped toolbar can leave less than one row for help.
        self.help_open && self.viewport(w)[0] < compact::WIDTH + 32. && self.pin.is_none()
    }

    pub(super) fn capture_controls(&self, w: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.drag.is_some()
            || self.compact.popup.is_some()
            || self.menu.is_some()
            || self.parameters.is_some()
            || self.text_target.is_some()
        {
            return vec![];
        }
        let viewport = self.viewport(w);
        let [width, height] = viewport;
        let lang = self.language;
        let p = Palette::new(self.night);
        let m = NeutralMaterial::new(self.night);
        let notice = if self.pin_save_failed {
            Some(lang.text("贴图未保存", "PIN not saved"))
        } else if let Some(raw) = self.message.as_deref() {
            Some(operation_notice(raw, lang))
        } else if !self.selected_area && self.pin.is_none() {
            candidate_notice(&self.candidates, lang)
        } else {
            None
        };
        let mut elements = Vec::with_capacity(2);
        let (selection, toolbar) = self.obstacles(w);
        let mut bottom = height - 16.;
        let mut left = 16.;
        if self.pin.is_none() {
            let bar = self
                .surface("capture-options", cx)
                .p(px(4.))
                .flex()
                .items_center()
                .gap(px(2.))
                .children(self.bar_items(width).map(|(id, label, action, key, size)| {
                    self.button(id, label, action, cx)
                        .role(Role::Button)
                        .aria_label(label)
                        .w(px(size))
                        .h(px(28.))
                        .px(px(4.))
                        .gap(px(6.))
                        .flex_shrink_0()
                        .when(matches!(action, Action::Help) && self.help_open, |el| {
                            el.bg(m.well())
                        })
                        .when(!key.is_empty(), |el| {
                            el.child(div().text_color(p.neutral).child(key))
                        })
                }));
            let bw = self.bar_width(width);
            let [x, y] = bar_anchor(viewport, bw, selection, toolbar);
            left = x;
            bottom = y - BAR_H - GAP;
            elements.push(
                bar.absolute()
                    .left(px(x))
                    .bottom(px(height - y))
                    .w(px(bw))
                    .h(px(BAR_H))
                    .overflow_x_scroll()
                    .into_any_element(),
            );
        }
        if self.help_open || notice.is_some() {
            let panel_width =
                (if self.help_open { 248_f32 } else { 320. }).min((width - 24.).max(0.));
            let mut panel = if self.help_open {
                self.help_panel(cx)
            } else {
                self.surface("capture-notice", cx).px(px(10.)).py(px(7.))
            };
            if let Some(text) = notice {
                panel = panel.child(
                    div()
                        .when(self.help_open, |el| {
                            el.p(px(8.)).bg(m.well()).rounded(px(6.))
                        })
                        .child(text.to_owned()),
                );
            }
            if self.pin_save_failed {
                panel = panel.child(
                    div()
                        .id("capture-pin-retry")
                        .mt(px(6.))
                        .cursor_pointer()
                        .text_color(p.blue)
                        .child(lang.text("重试保存", "Retry save"))
                        .on_click(cx.listener(|v, _, w, cx| {
                            v.schedule_pin(w, cx);
                            cx.notify();
                        })),
                );
            }
            let x = left.min((width - panel_width - 8.).max(0.));
            let mut limit = bottom;
            let obstacle = if self.help_replaces_toolbar(w) || self.selection_complete.is_some() {
                selection
            } else {
                toolbar
            };
            if let Some([tx, ty, tw, th]) = obstacle
                && x < tx + tw + GAP
                && x + panel_width > tx - GAP
                && bottom > ty - GAP
            {
                if bottom - ty - th >= 100. || (ty < 100. && bottom - ty - th > ty) {
                    limit = bottom - ty - th;
                } else if ty >= 80. {
                    bottom = ty - GAP;
                    limit = bottom;
                }
            }
            let mut available = (limit - GAP).max(0.);
            if self.help_open && notice.is_none() {
                // Leave whole shortcut rows at the initial scroll position. The panel
                // has 7 px per edge and a 1 px divider with 4 px margins after toggles.
                let toggles = if self.selection_handler.is_none() {
                    0.
                } else if self.selection_complete.is_some() {
                    HELP_TOGGLE + 9.
                } else {
                    2. * HELP_TOGGLE + 9.
                };
                let rows = available - 14. - toggles;
                if rows >= HELP_ROW {
                    available -= rows % HELP_ROW;
                }
            }
            let panel = panel
                .max_w(px(panel_width))
                .when(self.help_open, |el| {
                    el.w(px(panel_width)).track_scroll(&self.help_scroll)
                })
                .max_h(px(available))
                .overflow_y_scroll();
            elements.push(
                div()
                    .absolute()
                    .left(px(x))
                    .bottom(px(height - bottom))
                    .child(panel)
                    .when(self.help_open, |el| {
                        el.child(scroll_indicator(&self.help_scroll, p.neutral))
                    })
                    .into_any_element(),
            );
        }
        elements
    }
}

pub(super) fn scroll_indicator(scroll: &ScrollHandle, ink: Hsla) -> Div {
    let scroll = scroll.clone();
    div()
        .absolute()
        .right(px(3.))
        .top(px(8.))
        .bottom(px(8.))
        .w(px(3.))
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, window, _| {
                    let max = scroll.max_offset().y;
                    if max <= px(0.) {
                        return;
                    }
                    let visible = scroll.bounds().size.height;
                    let h = (b.size.height * (visible / (visible + max)))
                        .max(px(16.))
                        .min(b.size.height);
                    let offset = (-scroll.offset().y / max).clamp(0., 1.);
                    let origin = b.origin + point(px(0.), (b.size.height - h) * offset);
                    window.paint_quad(fill(
                        Bounds::new(origin, size(b.size.width, h)),
                        ink.opacity(0.5),
                    ));
                },
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::{CandidateSnapshot, Language, bar_anchor, candidate_notice, operation_notice};

    #[test]
    fn partial_providers_are_diagnostic_and_cannot_mask_permissions() {
        let mut snapshot = CandidateSnapshot::default();
        for code in [
            "ACCESSIBILITY_CHANGED",
            "ACCESSIBILITY_PARTIAL",
            "ACCESSIBILITY_EMPTY",
            "ACCESSIBILITY_PROVIDER",
            "AX_STRUCTURE",
            "AX_LIMIT",
        ] {
            snapshot
                .warnings
                .push(format!("E_CAPTURE_{code}: FixturePanel"));
        }
        let original = snapshot.warnings.clone();
        for lang in [Language::Chinese, Language::English] {
            assert!(candidate_notice(&snapshot, lang).is_none());
        }
        assert_eq!(snapshot.warnings, original);
        snapshot
            .warnings
            .push("E_CAPTURE_ACCESSIBILITY_TIMEOUT: FixturePanel".into());
        assert!(
            candidate_notice(&snapshot, Language::English)
                .unwrap()
                .contains("Drag")
        );
        snapshot
            .warnings
            .push("E_CAPTURE_AX_PERMISSION: FixturePanel".into());
        assert!(
            candidate_notice(&snapshot, Language::Chinese)
                .unwrap()
                .contains("辅助功能")
        );
        assert!(
            candidate_notice(&snapshot, Language::English)
                .unwrap()
                .contains("Accessibility")
        );
    }

    #[test]
    fn operation_feedback_is_localized_and_does_not_leak_native_diagnostics() {
        for (code, zh, en) in [
            ("E_CAPTURE_CLIPBOARD_BUSY", "复制", "Copy"),
            ("E_CAPTURE_POINTER", "指针", "Pointer"),
            ("E_SCREEN_SETTINGS_READ", "设置", "Settings"),
            ("Save failed", "另存为", "Save as"),
            ("E_SCREEN_RECORDING_WINDOW", "录屏", "recorder"),
            ("E_UNKNOWN", "重试", "Try again"),
        ] {
            let raw = format!("{code}: FixturePanel");
            for (lang, expected) in [(Language::Chinese, zh), (Language::English, en)] {
                let text = operation_notice(&raw, lang);
                assert!(
                    text.contains(expected)
                        && !text.contains("FixturePanel")
                        && !text.contains("E_")
                );
            }
        }
    }

    #[test]
    fn edge_and_spanning_selections_leave_toolbar_clickable() {
        let viewport = [900., 640.];
        let toolbar = Some([8., 420., 862., 42.]);
        assert_eq!(bar_anchor(viewport, 158., None, None), [16., 624.]);
        assert_eq!(
            bar_anchor(viewport, 158., Some([0., 470., 216., 170.]), toolbar),
            [224., 624.]
        );
        assert_eq!(
            bar_anchor(viewport, 158., Some([-900., 470., 1800., 170.]), toolbar),
            [16., 412.]
        );
        let bottom = Some([8., 590., 862., 42.]);
        assert_eq!(
            bar_anchor(viewport, 158., Some([0., 0., 900., 640.]), bottom),
            [16., 582.]
        );
        assert_eq!(
            bar_anchor(
                [320., 420.],
                298.,
                Some([0., 252., 142., 72.]),
                Some([8., 104., 298., 140.])
            ),
            [14., 404.]
        );
    }
}
