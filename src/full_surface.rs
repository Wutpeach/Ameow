//! Full's approved neutral material and native toolbar. Prototype owns every action.
use crate::{
    Prototype,
    full_toolbar::{self, ToolAction},
    model::{Geometry, Stage},
    tokens::Palette,
};
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

#[derive(Default)]
pub struct BoundsRegistry(Rc<RefCell<BTreeMap<String, [f32; 4]>>>);
impl BoundsRegistry {
    pub fn probe(&self, id: impl Into<String>) -> impl IntoElement {
        let id = id.into();
        let registry = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                registry.borrow_mut().insert(
                    id.clone(),
                    [
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    ],
                );
            },
        )
        .absolute()
        .inset_0()
    }
    pub fn contains(&self, id: &str, p: Point<Pixels>) -> bool {
        self.0.borrow().get(id).is_some_and(|r| {
            let x = f32::from(p.x);
            let y = f32::from(p.y);
            x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]
        })
    }
}

#[derive(Default)]
pub struct Material {
    cache: Option<(bool, Stage, f32, Arc<RenderImage>)>,
}
impl Material {
    pub fn image(
        &mut self,
        p: Palette,
        stage: Stage,
        scale: f32,
        window: &mut Window,
        cx: &App,
    ) -> Arc<RenderImage> {
        if let Some((night, s, dpi, image)) = &self.cache {
            if *night == p.night && *s == stage && *dpi == scale {
                return image.clone();
            }
        }
        let image = cx
            .svg_renderer()
            .render_single_frame(material_svg(p, stage).as_bytes(), scale)
            .expect("Full material SVG");
        if let Some((_, _, _, previous)) = self.cache.take() {
            let _ = window.drop_image(previous);
        }
        self.cache = Some((p.night, stage, scale, image.clone()));
        image
    }
}
fn material_svg(p: Palette, stage: Stage) -> String {
    let (top, middle, bottom, rim, rim_bottom, sheen) = if p.night {
        ("#303236", "#2c2e32", "#282a2e", ".14", ".075", ".025")
    } else {
        ("#ffffff", "#fbfbfb", "#f5f6f7", ".88", ".57", ".072")
    };
    let c: Rgba = p.ring(stage).into();
    let source = format!(
        "rgb({},{},{})",
        (c.r * 255.).round() as u8,
        (c.g * 255.).round() as u8,
        (c.b * 255.).round() as u8
    );
    let source_alpha = if stage == Stage::Idle {
        0.
    } else {
        0.25 * if p.night { 0.12 } else { 0.24 }
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="0 0 200 200">
<defs><linearGradient id="film" x2="0" y2="1"><stop stop-color="{top}"/><stop offset=".47" stop-color="{middle}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>
<linearGradient id="rim" x2="0" y2="1"><stop stop-color="white" stop-opacity="{rim}"/><stop offset="1" stop-color="white" stop-opacity="{rim_bottom}"/></linearGradient>
<linearGradient id="sheen" x2="0" y2="1"><stop stop-color="white" stop-opacity="{sheen}"/><stop offset=".65" stop-color="white" stop-opacity="0"/></linearGradient>
<radialGradient id="source"><stop stop-color="{source}" stop-opacity="{source_alpha}"/><stop offset=".48" stop-color="{source}" stop-opacity="{}"/><stop offset="1" stop-color="{source}" stop-opacity="0"/></radialGradient><clipPath id="clip"><rect width="200" height="200" rx="20"/></clipPath></defs>
<g clip-path="url(#clip)"><rect width="200" height="200" fill="url(#film)"/><ellipse cx="100" cy="124" rx="92" ry="76" fill="url(#source)"/><rect width="200" height="200" fill="url(#sheen)"/></g><rect x=".5" y=".5" width="199" height="199" rx="19.5" fill="none" stroke="url(#rim)"/></svg>"##,
        source_alpha * 0.42
    )
}

impl Prototype {
    pub(super) fn toolbar_action(&mut self, action: ToolAction, cx: &mut Context<Self>) {
        if !self.toolbar.can_click(self.now())
            || !self.toolbar_enabled(action)
            || self.surface_menu.is_open()
            || self
                .downloads
                .as_ref()
                .is_some_and(|ui| ui.queue_open || ui.exit_open)
        {
            return;
        }
        self.background_clicks.reset();
        self.toolbar_last_action = Some(action);
        self.toolbar_action_count = self.toolbar_action_count.saturating_add(1);
        match action {
            ToolAction::Paste => self.paste_download(cx),
            ToolAction::Folder => self.open_output_directory(cx),
            ToolAction::Queue => self.open_queue(cx),
            ToolAction::Settings => self.open_or_focus_settings(cx),
            ToolAction::Notes => self.summon_notes(false,cx),
            ToolAction::Screenshot => self.start_screenshot(cx),
            ToolAction::Recording => self.open_screen_recording(cx),
        }
    }
    fn toolbar_enabled(&self, action: ToolAction) -> bool {
        if action == ToolAction::Notes { return self.notes_store.is_some(); }
        if matches!(action, ToolAction::Screenshot | ToolAction::Recording) { return self.screens.is_some(); }
        let Some(ui) = &self.downloads else {
            return false;
        };
        match action {
            ToolAction::Paste => true,
            ToolAction::Folder => ui.settings().is_some(),
            ToolAction::Queue => ui.queue_available(self.now()),
            ToolAction::Settings => true,
            ToolAction::Notes => true,
            ToolAction::Screenshot | ToolAction::Recording => true,
        }
    }
    pub(super) fn owned_pointer_inside(&self) -> bool {
        let Some(native) = &self.native else {
            return false;
        };
        if self.toolbar.is_dragging() {
            return native.visible();
        }
        if !native.inside() {
            return false;
        }
        let g = self.model.geometry();
        let cursor = crate::native::Native::cursor();
        let local = [
            (cursor[0] - self.anchor[0]) / native.scale(),
            (cursor[1] - self.anchor[1]) / native.scale(),
        ];
        owned_hit(
            g,
            self.toolbar.visible(self.now()),
            self.toolbar.label,
            local,
        )
    }
    pub(super) fn full_toolbar(
        &mut self,
        g: Geometry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::new(self.night);
        let material = crate::tokens::NeutralMaterial::new(self.night);
        let now = self.now();
        let reduced = self.model.reduced;
        let english = self.language == crate::ui_text::Language::English;
        self.toolbar.whole_word(english);
        if self.toolbar_keyboard
            && let Some(index) = self.toolbar_focus.iter().position(|f| f.is_focused(window))
        {
            self.toolbar.hover(Some(index), now, reduced);
        }
        let open = self.toolbar.is_open();
        let blocked = self.surface_menu.is_open()
            || self
                .downloads
                .as_ref()
                .is_some_and(|ui| ui.queue_open || ui.exit_open);
        if blocked {
            self.toolbar.hover(None, now, reduced);
        }
        let left = g.gutter + 200. + full_toolbar::GAP;
        let top = g.gutter + 8.;
        let mut track = div()
            .id("full-toolbar")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(34.))
            .h(px(full_toolbar::VIEWPORT))
            .overflow_hidden()
            .on_hover(cx.listener(|this, inside, _, cx| {
                if *inside {
                    this.toolbar.retain_hover();
                } else {
                    this.toolbar.leave(this.now());
                }
                cx.notify();
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if !this.toolbar.overflow() || event.modifiers.control {
                    return;
                }
                let (x, y) = match event.delta {
                    ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                    ScrollDelta::Lines(p) => (p.x * 16., p.y * 16.),
                };
                if y.abs() >= x.abs() {
                    this.toolbar.wheel(-y, this.now(), this.model.reduced);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.background_clicks.reset();
                    this.toolbar.press(event.position.y.into());
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        for (index, action) in ToolAction::ALL.into_iter().enumerate() {
            let alpha = self.toolbar.entry(index, now);
            let scale = if reduced {
                1.
            } else {
                self.toolbar.scale(index, now)
            };
            let enabled = self.toolbar_enabled(action) && !blocked;
            let row_y = 4. + index as f32 * full_toolbar::PITCH + self.toolbar.y;
            let name = action.name(english);
            let focus = self.toolbar_focus[index].clone();
            let target = self.toolbar.hovered == Some(index);
            let disc = div()
                .absolute()
                .left(px((34. - full_toolbar::BUTTON * scale) * 0.5))
                .top(px(16. - full_toolbar::BUTTON * scale * 0.5
                    + if reduced { 0. } else { (1. - alpha) * 4. }))
                .size(px(full_toolbar::BUTTON * scale))
                .rounded_full()
                .bg(p.surface.blend(if target {
                    material.control_hover()
                } else {
                    material.control_fill()
                }))
                .border_1()
                .border_color(if target {
                    p.neutral.opacity(0.26)
                } else {
                    material.control_edge()
                })
                .shadow(vec![BoxShadow {
                    inset: false,
                    color: black().opacity(if p.night { 0.09 } else { 0.05 }),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(4.),
                    spread_radius: px(-1.),
                }])
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(action.icon())
                        .size(px(14. * scale))
                        .text_color(p.neutral),
                );
            let button = gpui_base::Button::new(SharedString::from(format!("full-tool-{index}")))
                .track_focus(&focus)
                .accessibility_label(name)
                .disabled(!enabled || !open)
                .tab_index(index as isize)
                .absolute()
                .left_0()
                .top(px(row_y))
                .size(px(34.))
                .rounded_full()
                .border_1()
                .border_color(transparent_black())
                .focus(move |s| s.border_color(p.neutral.opacity(0.7)))
                .when(enabled, |s| s.cursor_pointer())
                .opacity(alpha * if enabled { 1. } else { 0.4 })
                .on_hover(cx.listener(move |this, inside, _, cx| {
                    if *inside {
                        this.toolbar
                            .hover(Some(index), this.now(), this.model.reduced);
                    }
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if this
                        .toolbar
                        .keyboard(&event.keystroke.key, this.now(), this.model.reduced)
                    {
                        window.focus(&this.toolbar_focus[this.toolbar.selected], cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled && this.toolbar.can_click(this.now()) {
                        this.toolbar_action(action, cx);
                    }
                }))
                .child(disc)
                .child(self.full_bounds.probe(format!("tool-{index}")));
            track = track.child(button);
        }
        let mut result = div().absolute().size_full().child(track);
        if let Some(index) = self.toolbar.label {
            let action = ToolAction::ALL[index];
            let name = action.name(english);
            let parts = full_toolbar::name_parts(name);
            let row_y = top + 4. + index as f32 * full_toolbar::PITCH + self.toolbar.y;
            let label = div()
                .id("full-tool-name")
                .absolute()
                .left(px(left + 37.))
                .top(px(row_y))
                .w(px(78.))
                .h(px(34.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .text_color(p.primary_text())
                .on_hover(cx.listener(move |this, inside, _, cx| {
                    if *inside {
                        this.toolbar
                            .hover(Some(index), this.now(), this.model.reduced);
                    } else {
                        this.toolbar.leave(this.now());
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.toolbar_enabled(action) && this.toolbar.can_click(this.now()) {
                        this.toolbar_action(action, cx);
                    }
                }));
            let alphas: Vec<_> = parts
                .iter()
                .enumerate()
                .map(|(i, _)| self.toolbar.label_alpha(i, now))
                .collect();
            // Paint-only text keeps the full button name as the sole accessible label.
            // Four soft copies approximate the comp's small, transient text blur.
            let text = canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let mut x = bounds.origin.x;
                    for (part, alpha) in parts.iter().zip(&alphas) {
                        let blur = if reduced { 0. } else { (1. - alpha) * 1.4 };
                        let travel = if reduced { 0. } else { (1. - alpha) * 2. };
                        let shape = |opacity: f32| {
                            window.text_system().shape_line(
                                part.clone().into(),
                                px(11.),
                                &[TextRun {
                                    len: part.len(),
                                    font: crate::tokens::desktop_ui_font(),
                                    color: p.primary_text().opacity(*alpha * opacity),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                }],
                                None,
                            )
                        };
                        let line = shape(if reduced { 1. } else { 0.4 + 0.6 * alpha });
                        let soft = shape(if reduced { 0. } else { 0.15 * (1. - alpha) });
                        let origin = point(x + px(travel), bounds.origin.y + px(8.));
                        if blur > 0.001 {
                            for [dx, dy] in [[-blur, 0.], [blur, 0.], [0., -blur], [0., blur]] {
                                let _ = soft.paint(
                                    origin + point(px(dx), px(dy)),
                                    px(16.),
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        }
                        let _ = line.paint(origin, px(16.), TextAlign::Left, None, window, cx);
                        x += line.width;
                    }
                },
            )
            .size_full();
            result = result.child(label.child(text));
        }
        if self.toolbar.animating(now) {
            window.request_animation_frame();
        }
        result.into_any_element()
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn full_acceptance_snapshot(&self) -> serde_json::Value {
        let g = self.model.geometry();
        let now = self.now();
        let scale = self
            .native
            .as_ref()
            .map_or(1., crate::native::Native::scale);
        let screen = |x: f32, y: f32, w: f32, h: f32| {
            [
                self.anchor[0] + x * scale,
                self.anchor[1] + y * scale,
                w * scale,
                h * scale,
            ]
        };
        serde_json::json!({
            "painted_bounds_local_xywh": self.full_bounds.0.borrow().clone(),
            "native_input_region": self.native.as_ref().map(crate::native::Native::input_region_snapshot),
            "body": screen(0., 0., g.surface, g.surface), "surface": "synth", "source_glow": 0.25,
            "stage": format!("{:?}", self.model.stage), "progress_target": self.model.progress.target, "preview": self.preview.is_some(),
            "toolbar": {"open": self.toolbar.is_open(), "visible": self.toolbar.visible(now),
                "hover": self.toolbar.hovered, "label": self.toolbar.label.map(|i| ToolAction::ALL[i].name(self.language == crate::ui_text::Language::English)),
                "index": self.toolbar.index, "scroll_y": self.toolbar.y, "overflow": self.toolbar.overflow(),
                "busy": self.toolbar.busy(), "label_parts_alpha": (0..4).map(|i| self.toolbar.label_alpha(i, now)).collect::<Vec<_>>(),
                "last_action": self.toolbar_last_action.map(|a| format!("{a:?}")), "action_count": self.toolbar_action_count,
                "buttons": ToolAction::ALL.into_iter().enumerate().map(|(i, a)| serde_json::json!({
                    "action": format!("{a:?}"), "enabled": self.toolbar_enabled(a), "alpha": self.toolbar.entry(i, now),
                    "bounds": screen(200. + full_toolbar::GAP, 12. + i as f32 * full_toolbar::PITCH + self.toolbar.y, 34., 34.)
                })).collect::<Vec<_>>()},
            "menu": {"open": self.surface_menu.is_open(), "alpha": self.surface_menu.menu_alpha(now, self.model.reduced), "selected": self.surface_menu.selected,
                "quality_plate": self.ui_motion.sampled("menu-quality-position"), "quality_requested": self.surface_menu.requested_quality.map(|q| format!("{q:?}"))},
            "info": {"visible": self.preparation_indicator_visible(), "hover": self.downloads.as_ref().is_some_and(|ui| ui.preparation_hovered),
                "accessible_label": self.downloads.as_ref().map(crate::download_ui::DownloadUi::full_notification_label),
                "alpha": self.ui_motion.sampled("full-preparation-popup"), "pinned": self.full_info_pinned,
                "bounds": screen(12., 164., 24., 24.)}
        })
    }
}
pub fn owned_hit(g: Geometry, toolbar_visible: bool, name: Option<usize>, local: [f32; 2]) -> bool {
    let [x, y] = local.map(|v| v + g.gutter);
    native_input_rects(g, toolbar_visible, name).iter().any(|r| x >= r[0] && y >= r[1] && x < r[2] && y < r[3])
}
pub fn native_input_rects(g: Geometry, toolbar_visible: bool, name: Option<usize>) -> Vec<[f32; 4]> {
    let mut rects = vec![[0., 0., g.native, g.native]];
    if toolbar_visible {
        let x = g.gutter + 200.;
        rects.push([x, g.gutter + 8., x + full_toolbar::GAP + 34., g.gutter + 192.]);
        if let Some(index) = name {
            let y = g.gutter + 9. + index as f32 * full_toolbar::PITCH;
            rects.push([x + full_toolbar::GAP + 28., y, x + full_toolbar::GAP + 34. + 82., y + 38.]);
        }
    }
    rects
}
#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn every_real_toolbar_action_has_an_embedded_icon() {
        for action in ToolAction::ALL {
            assert!(
                crate::Assets.load(action.icon()).unwrap().is_some(),
                "{:?} icon missing",
                action
            );
        }
    }
    #[test]
    fn body_bridge_toolbar_and_name_are_one_owned_region_without_blank_window_hold() {
        let g = Geometry::at(1.);
        for p in [[100., 100.], [206., 40.], [225., 40.], [290., 25.]] {
            assert!(owned_hit(g, true, Some(0), p));
        }
        assert!(!owned_hit(g, true, None, [290., 100.]));
        assert!(!owned_hit(g, false, None, [225., 40.]));
        assert!(owned_hit(Geometry::at(0.), false, None, [30., 30.]));
    }
}
