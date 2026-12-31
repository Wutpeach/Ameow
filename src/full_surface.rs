//! Full material and inward tools. The host retains command ownership.
use crate::{
    Prototype,
    model::{Geometry, Model, Stage},
    tokens::Palette,
};
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

#[derive(Default)]
pub struct BoundsRegistry(Rc<RefCell<BTreeMap<String, [f32; 4]>>>);
impl BoundsRegistry {
    pub fn clear(&self) { self.0.borrow_mut().clear(); }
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
    pub svg_preparations: u64,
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
        self.svg_preparations += 1;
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


use ameow_next::desktop_preferences::{Preferences, Tool};
use crate::ui_tooltip::TooltipExt as _;

struct CornerHint { text: &'static str, night: bool }
impl Render for CornerHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p=Palette::new(self.night);
        div().px(px(7.)).py(px(3.)).rounded(px(6.)).bg(p.surface).text_color(p.primary_text()).text_size(px(11.)).child(self.text)
    }
}

pub fn tool_name(tool: Tool, english: bool) -> &'static str {
    match (tool, english) {
        (Tool::Screenshot, false) => "截图",
        (Tool::Screenshot, true) => "Screenshot",
        (Tool::Notes, false) => "便笺",
        (Tool::Notes, true) => "Notes",
        (Tool::Recording, false) => "录屏",
        (Tool::Recording, true) => "Recording",
    }
}
pub fn tool_icon(tool: Tool) -> &'static str {
    match tool {
        Tool::Screenshot => "icons/tool-screenshot.svg",
        Tool::Notes => "icons/tool-notes.svg",
        Tool::Recording => "icons/video.svg",
    }
}

fn corner_surface_ready(model: &Model, g: Geometry) -> bool {
    model.retaining_full() && g.surface >= 199.5 && model.stage == Stage::Idle
        && !model.locks.drop && !model.locks.menu && model.directory.is_none()
}

impl Prototype {
    pub(super) fn corner_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.corner.visible() || !self.corner_available(self.presented_geometry) { return false; }
        if key == "escape" && self.corner.is_open() {
            self.corner.close(self.now(), self.model.reduced);
            window.focus(&self.corner_focus[0], cx);
            cx.notify();
            return true;
        }
        let Some(focused) = self.corner_focus.iter().position(|f| f.is_focused(window)) else { return false; };
        if matches!(key, "enter" | "space") {
            if focused == 0 {
                self.corner.toggle(self.now(), self.model.reduced);
                if self.corner.is_open() {
                    self.corner.focus(Some(crate::full_corner::Target::Action(0)), self.now(), self.model.reduced);
                    window.focus(&self.corner_focus[1], cx);
                }
            } else if let Some(tool) = self.corner_actions.get(focused - 1).copied() {
                self.corner_action(tool, cx);
                window.focus(&self.corner_focus[0], cx);
            }
            cx.notify();
            return true;
        }
        if matches!(key, "left" | "up" | "right" | "down" | "home" | "end") {
            if !self.corner.is_open() { self.corner.toggle(self.now(), self.model.reduced); }
            let count = self.corner_actions.len();
            let next = match key {
                "home" => 1,
                "end" => count,
                "left" | "up" => if focused <= 1 { count } else { focused - 1 },
                _ => if focused >= count { 1 } else { focused + 1 },
            };
            self.corner.focus(Some(crate::full_corner::Target::Action(next - 1)), self.now(), self.model.reduced);
            window.focus(&self.corner_focus[next], cx);
            cx.notify();
            return true;
        }
        false
    }
    pub(super) fn save_desktop_preferences(&mut self, next: Preferences, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.production_preferences { return Err("E_DESKTOP_SETTINGS_SAVE: preview cannot change preferences".into()); }
        let result = self.desktop_preferences_root.as_deref().ok_or_else(|| "E_DESKTOP_SETTINGS_SAVE: data root unavailable".to_owned()).and_then(|root| next.persist(root));
        if let Err(error) = result { self.desktop_preferences_error = Some(error.clone()); cx.notify(); return Err(error); }
        let actions = next.visible_tools();
        if self.corner_actions != actions || self.desktop_preferences.cat != next.cat {
            self.corner_actions = actions;
            self.corner = crate::full_corner::CornerPresentation::new(self.corner_actions.len());
            self.corner_keyboard = false;
            self.full_bounds.clear();
        }
        self.model.set_reduced(self.forced_reduced_motion || next.reduced_motion || crate::native::Native::reduced_motion(), self.now());
        self.desktop_preferences = next;
        self.desktop_preferences_error = None;
        cx.notify();
        Ok(())
    }
    pub(super) fn corner_visible(&self, g: Geometry) -> bool {
        corner_surface_ready(&self.model, g)
            && !self.corner_actions.is_empty() && !self.unknown_downloading
            && !self.surface_menu.is_open() && self.surface_menu.menu_alpha(self.now(), self.model.reduced) <= 0.001
            && !self.full_info_pinned && self.ui_motion.sampled("full-preparation-popup").unwrap_or(0.) <= 0.001
            && !self.downloads.as_ref().is_some_and(|ui| ui.queue_open || ui.exit_open || ui.preparation_hovered
                || ui.snapshot.as_ref().is_some_and(|s| s.jobs.iter().any(|job| !job.inspect_only && !job.phase.terminal())))
    }
    pub(super) fn window_dragging(&self) -> bool {
        self.model.locks.drag || self.drag.is_some()
    }
    fn corner_available(&self, g: Geometry) -> bool {
        self.corner_visible(g) && !self.window_dragging()
    }
    pub(super) fn corner_action(&mut self, action: Tool, cx: &mut Context<Self>) {
        let Some(index) = self.corner_actions.iter().position(|tool| *tool == action) else { return; };
        if !self.corner_available(self.presented_geometry) || !self.corner.entries(self.now()).get(index).is_some_and(|entry| entry.operable) || !self.corner_tool_enabled(action) {
            return;
        }
        self.background_clicks.reset();
        self.corner_last_action = Some(action);
        self.corner_action_count = self.corner_action_count.saturating_add(1);
        self.corner.close(self.now(), self.model.reduced);
        match action {
            Tool::Notes => self.summon_notes(false, cx),
            Tool::Screenshot => self.start_screenshot(cx),
            Tool::Recording => self.open_screen_recording(cx),
        }
    }
    fn corner_tool_enabled(&self, action: Tool) -> bool {
        match action {
            Tool::Notes => self.notes_enabled && self.notes_store.is_some(),
            Tool::Screenshot | Tool::Recording => self.screens.as_ref().and_then(|state| state.preferences.as_ref()).is_some_and(|preferences| preferences.capture_enabled()),
        }
    }
    pub(super) fn owned_pointer_inside(&self) -> bool {
        self.native.as_ref().is_some_and(crate::native::Native::inside)
    }
    pub(super) fn full_corner(&mut self, g: Geometry, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = self.now();
        let p = Palette::new(self.displayed_night());
        let english = self.language == crate::ui_text::Language::English;
        let [left, top] = [g.gutter + self.visual_offset[0], g.gutter + self.visual_offset[1]];
        let layer = div().id("full-corner").absolute().left(px(left)).top(px(top)).size(px(200.));
        let appearance = self.cat_appearance();
        let cat = self.corner_art.element(appearance, self.corner.pose(now), self.displayed_night());
        let bounds = self.full_bounds.probe("corner-cat");
        // While the window owns the drag, paint the cat without a button or focus target.
        if self.window_dragging() {
            return layer.child(div().absolute().left(px(161.)).top(px(161.)).size(px(34.))
                .flex().items_center().justify_center().child(bounds).child(cat)).into_any_element();
        }
        let trigger_focus = self.corner_focus[0].clone();
        let trigger_label = if self.corner.is_open() { if english { "Close tools" } else { "收起工具" } }
            else if english { "Open tools" } else { "展开工具" };
        let trigger = gpui_base::Button::new("full-corner-cat")
            .track_focus(&trigger_focus).tab_index(0).accessibility_label(trigger_label)
            .absolute().left(px(161.)).top(px(161.)).size(px(34.)).rounded_full().cursor_pointer()
            .flex().items_center().justify_center()
            .when(self.corner_keyboard && trigger_focus.is_focused(window), |s| s.border_1().border_color(p.neutral.opacity(0.6)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.background_clicks.reset(); cx.stop_propagation(); }))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.corner_available(this.presented_geometry) {
                    window.focus(&this.corner_focus[0], cx);
                    this.corner.toggle(this.now(), this.model.reduced);
                    if this.corner_keyboard && this.corner.is_open() {
                        this.corner.focus(Some(crate::full_corner::Target::Action(0)), this.now(), this.model.reduced);
                        window.focus(&this.corner_focus[1], cx);
                    }
                    cx.notify();
                }
            }))
            .child(bounds).child(cat);
        let mut result = layer.child(trigger);
        for (index, tool) in self.corner_actions.clone().into_iter().enumerate() {
            let Some(item) = self.corner.entries(now).get(index).copied() else { continue; };
            if item.alpha <= 0.001 { continue; }
            let enabled = self.corner_tool_enabled(tool);
            let actionable = enabled && item.operable;
            let focused = self.corner_keyboard && self.corner_focus[index + 1].is_focused(window);
            let hovered = self.corner.hot() == Some(crate::full_corner::Target::Action(index));
            let highlight = self.ui_motion.value(format!("corner-ink-{index}"),
                if actionable && (hovered || focused) { 1. } else { 0. });
            let lift = if self.model.reduced { 0. } else { highlight };
            let id = SharedString::from(format!("full-corner-tool-{index}"));
            let icon_size = 18. * item.scale;
            let icon = crate::full_corner::tool_element(tool, p.night, icon_size * (1. + 0.16 * lift))
                .relative().top(px(-0.6 * lift)).opacity(0.81 + 0.19 * highlight)
                .when(actionable && !self.model.reduced, |s| s.group_active(id.clone(), |s| s.size(px(icon_size * 0.95)).top_0()));
            let button = gpui_base::Button::new(id.clone()).group(id)
                .track_focus(&self.corner_focus[index + 1]).tab_index((index + 1) as isize)
                .accessibility_label(tool_name(tool, english)).disabled(!actionable)
                .absolute().left(px(item.center[0] - 17.)).top(px(item.center[1] - 17.)).size(px(34.))
                .rounded_full().flex().items_center().justify_center()
                .opacity(item.alpha * if enabled { 1. } else { 0.45 })
                .when(actionable, |s| s.cursor_pointer())
                .when(focused, |s| s.border_1().border_color(p.neutral.opacity(0.6)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| { this.background_clicks.reset(); cx.stop_propagation(); }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.corner_action(tool, cx);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .tooltip_above(&self.tooltips, move |_, cx| cx.new(|_| CornerHint { text: tool_name(tool, english), night: p.night }).into())
                .child(icon)
                .child(self.full_bounds.probe(format!("corner-tool-{index}")));
            result = result.child(button);
        }
        result.into_any_element()
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn full_acceptance_snapshot(&self) -> serde_json::Value {
        let g = self.presented_geometry;
        let now = self.now();
        let scale = self.native.as_ref().map_or(1., crate::native::Native::scale);
        let actual = self.native.as_ref().map_or([0., 0.], |n| { let r = n.bounds(); [r[0] as f32, r[1] as f32] });
        let screen = |x: f32, y: f32, w: f32, h: f32| [actual[0] + x * scale, actual[1] + y * scale, w * scale, h * scale];
        serde_json::json!({
            "painted_bounds_local_xywh": self.full_bounds.0.borrow().clone(),
            "native_input_region": self.native.as_ref().map(crate::native::Native::input_region_snapshot),
            "body": screen(g.gutter+self.visual_offset[0],g.gutter+self.visual_offset[1],g.surface,g.surface),
            "presented_geometry": {"surface":g.surface,"native":g.native,"gutter":g.gutter,"radius":g.radius},
            "surface":"synth", "source_glow":0.25,
            "stage":format!("{:?}",self.model.stage), "progress_target":self.model.progress.target, "preview":self.preview.is_some(),
            "corner": {"available":self.corner_available(g),"visible":self.full_bounds.0.borrow().contains_key("corner-cat"),"open":self.corner.is_open(),
                "cat":u8::from(self.desktop_preferences.cat),"cat_appearance":self.cat_appearance(),"entry_progress":self.corner.pose(now).entry_progress,"keyboard_modality":self.corner_keyboard,
                "last_action":self.corner_last_action.map(|a|format!("{a:?}")),"action_count":self.corner_action_count,
                "buttons":self.corner_actions.iter().copied().enumerate().map(|(i,a)| {
                    let item=self.corner.entries(now).get(i).copied();
                    serde_json::json!({"action":format!("{a:?}"),"enabled":self.corner_tool_enabled(a),"ink":self.ui_motion.sampled(&format!("corner-ink-{i}")),"alpha":item.map_or(0.,|p|p.alpha),
                        "center":item.map(|p|p.center),"bounds":item.map(|p|screen(g.gutter+self.visual_offset[0]+p.center[0]-17.,g.gutter+self.visual_offset[1]+p.center[1]-17.,34.,34.))})
                }).collect::<Vec<_>>()},
            "menu": {"open":self.surface_menu.is_open(),"alpha":self.surface_menu.menu_alpha(now,self.model.reduced),"selected":self.surface_menu.selected,
                "quality_plate":self.ui_motion.sampled("menu-quality-position"),"quality_requested":self.surface_menu.requested_quality.map(|q|format!("{q:?}"))},
            "info": {"visible":self.preparation_indicator_visible(),"hover":self.downloads.as_ref().is_some_and(|ui|ui.preparation_hovered),
                "accessible_label":self.downloads.as_ref().map(crate::download_ui::DownloadUi::full_notification_label),
                "alpha":self.ui_motion.sampled("full-preparation-popup"),"pinned":self.full_info_pinned,
                "bounds":screen(g.gutter+12.+self.visual_offset[0],g.gutter+164.+self.visual_offset[1],24.,24.)}
        })
    }
}
pub fn native_input_rects(g: Geometry) -> Vec<[f32; 4]> { vec![[0.,0.,g.native,g.native]] }

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use crate::full_corner::{CornerPresentation, Target};
    use crate::model::{LEAVE_MS, SUCCESS_EXIT_MS};

    #[test]
    fn corner_stays_absent_from_completion_through_compact() {
        for reduced in [false, true] {
            let mut model = Model::new(0, reduced);
            let mut corner = CornerPresentation::new(2);
            model.observed_state(Stage::Downloading, 0.8, 0);
            let done = 1000;
            let idle = done + Stage::Success.retention() + if reduced { 0 } else { SUCCESS_EXIT_MS };
            for now in 0..=idle + LEAVE_MS + 1000 {
                if now == done {
                    model.observed_state(Stage::Success, 1., now);
                }
                model.tick(now);
                if now >= idle && now < idle + LEAVE_MS {
                    assert_eq!(model.stage, Stage::Idle);
                    assert!(model.target_full && model.geometry().surface >= 199.5);
                }
                let show = corner_surface_ready(&model, model.geometry());
                assert!(!show, "unexpected corner at {now}ms, reduced={reduced}");
                corner.set_visible(show, now, reduced);
                corner.set_available(show, now, reduced);
                assert!(!corner.visible() && corner.entries(now).is_empty());
                assert_eq!(corner.next_wake_ms(now), None);
            }
            assert!(!model.target_full && model.fullness == 0.);
        }
    }

    #[test]
    fn corner_returns_for_retained_full_and_reentry_without_waiting() {
        for reduced in [false, true] {
            let mut model = Model::new(0, reduced);
            model.pointer(true, 0);
            model.state(Stage::Success, 1., 0);
            let idle = Stage::Success.retention() + if reduced { 0 } else { SUCCESS_EXIT_MS };
            for now in 0..=idle {
                model.tick(now);
            }
            let ready = |m: &Model| corner_surface_ready(m, m.geometry());
            assert!(ready(&model));
            model.pointer(false, idle + 1);
            assert!(!ready(&model));
            model.locks.menu = true;
            model.locks_changed(idle + 2);
            assert!(!ready(&model));
            model.locks.menu = false;
            model.locks_changed(idle + 3);
            assert!(!ready(&model));
            model.keyboard(true, idle + 4);
            assert!(ready(&model));
            model.tick(idle + 4);
            model.pointer(true, idle + 5);
            assert!(ready(&model));
            let mut corner = CornerPresentation::new(2);
            corner.set_visible(ready(&model), idle + 5, reduced);
            corner.set_available(true, idle + 5, reduced);
            corner.toggle(idle + 5, reduced);
            corner.focus(Some(Target::Action(0)), idle + 5, reduced);
            model.tick(idle + 500);
            assert!(ready(&model) && corner.is_open());
            let entries = corner.entries(idle + 500);
            assert_eq!(entries.len(), 2);
            assert!(entries.iter().all(|e| e.operable));
        }
    }

    #[test]
    fn full_and_compact_have_no_external_tool_region() {
        for fullness in [0.,0.25,0.8,1.] {
            let g=Geometry::at(fullness);
            assert_eq!(native_input_rects(g),vec![[0.,0.,g.native,g.native]]);
        }
    }
    #[test]
    fn material_preserves_full_size_and_theme_stops() {
        for night in [false,true] {
            let svg=material_svg(Palette::new(night),Stage::Idle);
            assert!(svg.contains("width=\"200\" height=\"200\""));
            assert!(svg.contains(if night {"#303236"} else {"#ffffff"}));
        }
    }
}
