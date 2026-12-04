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
    cache: Option<(bool, Stage, f32, f32, Arc<RenderImage>)>,
}
impl Material {
    pub fn image(
        &mut self,
        p: Palette,
        stage: Stage,
        scale: f32,
        radius: f32,
        window: &mut Window,
        cx: &App,
    ) -> Arc<RenderImage> {
        if let Some((night, s, dpi, r, image)) = &self.cache {
            if *night == p.night && *s == stage && *dpi == scale && *r == radius {
                return image.clone();
            }
        }
        let image = cx
            .svg_renderer()
            .render_single_frame(material_svg(p, stage, radius).as_bytes(), scale)
            .expect("Full material SVG");
        if let Some((_, _, _, _, previous)) = self.cache.take() {
            let _ = window.drop_image(previous);
        }
        self.cache = Some((p.night, stage, scale, radius, image.clone()));
        image
    }
}
fn material_svg(p: Palette, stage: Stage, radius: f32) -> String {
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
<radialGradient id="source"><stop stop-color="{source}" stop-opacity="{source_alpha}"/><stop offset=".48" stop-color="{source}" stop-opacity="{}"/><stop offset="1" stop-color="{source}" stop-opacity="0"/></radialGradient><clipPath id="clip"><rect width="200" height="200" rx="{radius}"/></clipPath></defs>
<g clip-path="url(#clip)"><rect width="200" height="200" fill="url(#film)"/><ellipse cx="100" cy="124" rx="92" ry="76" fill="url(#source)"/><rect width="200" height="200" fill="url(#sheen)"/></g><rect x=".5" y=".5" width="199" height="199" rx="{}" fill="none" stroke="url(#rim)"/></svg>"##,
        source_alpha * 0.42, (radius - 0.5).max(0.)
    )
}

#[derive(Default)]
pub struct ToolbarArt {
    cache: Option<(String, f32, Arc<RenderImage>)>,
}
impl ToolbarArt {
    fn image(&mut self, source: String, window: &mut Window, cx: &App) -> Arc<RenderImage> {
        let scale = window.scale_factor();
        if let Some((svg, dpi, image)) = &self.cache {
            if *svg == source && *dpi == scale { return image.clone(); }
        }
        let image = cx.svg_renderer().render_single_frame(source.as_bytes(), scale).expect("Full toolbar pixels");
        if let Some((_, _, previous)) = self.cache.take() { let _ = window.drop_image(previous); }
        self.cache = Some((source, scale, image.clone()));
        image
    }
}

fn svg_color(color: Hsla) -> String {
    let c: Rgba = color.into();
    format!("#{:02x}{:02x}{:02x}", (c.r * 255.).round() as u8, (c.g * 255.).round() as u8, (c.b * 255.).round() as u8)
}

fn toolbar_svg(toolbar: &full_toolbar::ToolbarPresentation, p: Palette, now: u64, reduced: bool,
    enabled: [bool; ToolAction::ALL.len()], focused: Option<usize>) -> String {
    use full_toolbar::{BUTTON, DRAW_WIDTH, PITCH, ROW_CENTER};
    let height = toolbar.viewport;
    let material = crate::tokens::NeutralMaterial::new(p.night);
    let foreground = svg_color(p.neutral);
    let mut stops = String::new();
    let mut positions = [0., 8_f32.min(height), (height - 44.).max(0.), (height - 34.).max(0.), (height - 8.).max(0.), height];
    positions.sort_by(f32::total_cmp);
    for y in positions {
        stops.push_str(&format!(r#"<stop offset="{}" stop-color="white" stop-opacity="{}"/>"#, y / height, toolbar.mask_alpha(y)));
    }
    let mut source = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{DRAW_WIDTH}" height="{height}" viewBox="0 0 {DRAW_WIDTH} {height}"><defs><linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">{stops}</linearGradient><mask id="mask" maskUnits="userSpaceOnUse" x="0" y="0" width="{DRAW_WIDTH}" height="{height}"><rect width="{DRAW_WIDTH}" height="{height}" fill="url(#fade)"/></mask><filter id="shadow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="1.3"/></filter></defs><g mask="url(#mask)">"#);
    for (i, action) in ToolAction::ALL.into_iter().enumerate() {
        let alpha = toolbar.entry(i, now);
        let hover = toolbar.scale(i, now);
        let diameter = BUTTON * hover;
        let icon = 14. + 2. * ((hover - 1.) / (full_toolbar::HOVER_BUTTON / BUTTON - 1.)).clamp(0., 1.);
        let center = toolbar.row_y(i) + ROW_CENTER + if reduced { 0. } else { (1. - alpha) * 4. };
        let target = toolbar.hovered == Some(i);
        let pressed = enabled[i] && toolbar.pressed == Some(i);
        let fill = svg_color(p.surface.blend(if pressed { p.neutral.opacity(0.14) } else if target { material.control_hover() } else { material.control_fill() }));
        let edge = svg_color(p.surface.blend(if target { p.neutral.opacity(0.26) } else { material.control_edge() }));
        source.push_str(&format!(r#"<g opacity="{alpha}"><circle cx="{}" cy="{}" r="{}" fill="black" fill-opacity="{}" filter="url(#shadow)"/><circle cx="{}" cy="{center}" r="{}" fill="{fill}" fill-opacity="{}" stroke="{edge}" stroke-width="1"/>"#,
            DRAW_WIDTH * 0.5, center + 2., diameter * 0.5 - 1., if p.night { 0.09 } else { 0.05 },
            DRAW_WIDTH * 0.5, diameter * 0.5 - 0.5, if enabled[i] { 1. } else { 0.96 }));
        let asset = crate::Assets.load(action.icon()).expect("toolbar asset").expect("embedded toolbar icon");
        let icon_svg = std::str::from_utf8(&asset).expect("toolbar SVG")
            .replace(r#"stroke="white""#, &format!(r#"stroke="{foreground}""#))
            .replace("currentColor", &foreground);
        source.push_str(&format!(r#"<g opacity="{}" transform="translate({} {}) scale({})">{}</g>"#,
            if enabled[i] { 1. } else { 0.58 }, (DRAW_WIDTH - icon) * 0.5, center - icon * 0.5, icon / 24., &icon_svg[icon_svg.find("<svg").expect("icon root")..]));
        if focused == Some(i) {
            source.push_str(&format!(r#"<rect x="{}" y="{}" width="{PITCH}" height="{PITCH}" rx="17" fill="none" stroke="{foreground}" stroke-opacity=".7"/>"#,
                full_toolbar::DRAW_INSET, toolbar.row_y(i)));
        }
        source.push_str("</g>");
    }
    source.push_str("</g></svg>");
    source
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
        let cursor = crate::native::Native::cursor();
        let bounds = native.bounds();
        let local = [(cursor[0] - bounds[0] as f32) / native.scale(), (cursor[1] - bounds[1] as f32) / native.scale()];
        owned_hit(self.presented_geometry, &self.toolbar, self.now(), self.visual_offset, local)
    }
    pub(super) fn full_toolbar(
        &mut self,
        g: Geometry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::new(self.night);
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
        let [left, top] = toolbar_origin(g, self.visual_offset);
        let enabled_actions = ToolAction::ALL.map(|action| self.toolbar_enabled(action) && !blocked);
        let focused = self.toolbar_focus.iter().position(|focus| focus.is_focused(window));
        let source = toolbar_svg(&self.toolbar, p, now, reduced, enabled_actions, focused);
        let image = self.toolbar_art.image(source, window, cx);
        let paint = canvas(|_, _, _| (), move |bounds, _, window, _| {
            let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        }).absolute().left(px(left - full_toolbar::DRAW_INSET)).top(px(top))
            .w(px(full_toolbar::DRAW_WIDTH)).h(px(self.toolbar.viewport));
        let mut track = div()
            .id("full-toolbar")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(34.))
            .h(px(self.toolbar.viewport))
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
            let Some([hit_top, hit_bottom]) = self.toolbar.hit_span(index).filter(|_| alpha > 0.001) else { continue; };
            let enabled = enabled_actions[index];
            let name = action.name(english);
            let focus = self.toolbar_focus[index].clone();
            let button = gpui_base::Button::new(SharedString::from(format!("full-tool-{index}")))
                .track_focus(&focus)
                .accessibility_label(name)
                .disabled(!enabled || !open)
                .tab_index(index as isize)
                .absolute()
                .left_0()
                .top(px(hit_top))
                .w(px(full_toolbar::PITCH))
                .h(px(hit_bottom - hit_top))
                .rounded_full()
                .when(enabled, |s| s.cursor_pointer())
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if enabled && open {
                        this.background_clicks.reset();
                        this.toolbar.press_item(index, event.position.y.into(), this.now());
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(move |this, inside, _, cx| {
                    if *inside {
                        this.toolbar
                            .hover(Some(index), this.now(), this.model.reduced);
                    }
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if enabled && open && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.toolbar.pressed = Some(index);
                        cx.notify();
                    }
                    if this
                        .toolbar
                        .keyboard(&event.keystroke.key, this.now(), this.model.reduced)
                    {
                        window.focus(&this.toolbar_focus[this.toolbar.selected], cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.toolbar.pressed = None;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if enabled && this.toolbar.can_click(this.now()) {
                        this.toolbar_action(action, cx);
                    }
                }))
                .child(self.full_bounds.probe(format!("tool-{index}")));
            track = track.child(button);
        }
        let mut result = div().absolute().size_full().child(paint).child(track);
        if let Some(index) = self.toolbar.label.filter(|i| self.toolbar.hit_span(*i).is_some()) {
            let action = ToolAction::ALL[index];
            let name = action.name(english);
            let parts = full_toolbar::name_parts(name);
            let row_y = top + self.toolbar.row_y(index);
            let line = window.text_system().shape_line(name.into(), px(11.), &[TextRun {
                len: name.len(), font: crate::tokens::desktop_ui_font(), color: p.primary_text(),
                background_color: None, underline: None, strikethrough: None,
            }], None);
            let width = (f32::from(line.width) + 12.).min(78.);
            self.toolbar.label_width = width;
            let label = div()
                .id("full-tool-name")
                .absolute()
                .left(px(left + 37.))
                .top(px(row_y))
                .w(px(width))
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
            let plate_alpha = (0..4).map(|i| self.toolbar.label_alpha(i, now)).fold(0_f32, f32::max);
            result = result.child(label.child(self.full_bounds.probe("tool-name"))
                .child(div().absolute().top(px(5.)).left_0().w(px(width)).h(px(22.)).rounded(px(6.))
                    .bg(p.surface.opacity(0.97)).border_1().border_color(p.border).opacity(plate_alpha))
                .child(div().absolute().left(px(6.)).top_0().w(px(width - 12.)).h(px(34.)).child(text)));
        }
        if self.toolbar.animating(now) {
            window.request_animation_frame();
        }
        result.into_any_element()
    }
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn full_acceptance_snapshot(&self) -> serde_json::Value {
        let g = self.presented_geometry;
        let now = self.now();
        let scale = self
            .native
            .as_ref()
            .map_or(1., crate::native::Native::scale);
        let actual = self.native.as_ref().map_or([0., 0.], |n| { let r = n.bounds(); [r[0] as f32, r[1] as f32] });
        let [left, top] = toolbar_origin(g, self.visual_offset);
        let screen = |x: f32, y: f32, w: f32, h: f32| {
            [
                actual[0] + x * scale,
                actual[1] + y * scale,
                w * scale,
                h * scale,
            ]
        };
        serde_json::json!({
            "painted_bounds_local_xywh": self.full_bounds.0.borrow().clone(),
            "native_input_region": self.native.as_ref().map(crate::native::Native::input_region_snapshot),
            "body": screen((g.native-g.surface)*0.5 + self.visual_offset[0], (g.native-g.surface)*0.5 + self.visual_offset[1], g.surface, g.surface),
            "presented_geometry": {"surface":g.surface,"native":g.native,"gutter":g.gutter,"radius":g.radius}, "surface": "synth", "source_glow": 0.25,
            "stage": format!("{:?}", self.model.stage), "progress_target": self.model.progress.target, "preview": self.preview.is_some(),
            "toolbar": {"open": self.toolbar.is_open(), "visible": self.toolbar.visible(now),
                "pressed":self.toolbar.pressed,"hover": self.toolbar.hovered, "label": self.toolbar.label.map(|i| ToolAction::ALL[i].name(self.language == crate::ui_text::Language::English)),
                "index": self.toolbar.index, "scroll_y": self.toolbar.y, "overflow": self.toolbar.overflow(),
                "viewport":self.toolbar.viewport,"max_offset":self.toolbar.max_offset(),
                "mask_alpha": ([0.,8.,140.,150.,176.,184.].map(|y|self.toolbar.mask_alpha(y))),
                "origin": screen(left,top,full_toolbar::DRAW_WIDTH,self.toolbar.viewport),
                "busy": self.toolbar.busy(), "label_parts_alpha": (0..4).map(|i| self.toolbar.label_alpha(i, now)).collect::<Vec<_>>(),
                "last_action": self.toolbar_last_action.map(|a| format!("{a:?}")), "action_count": self.toolbar_action_count,
                "buttons": ToolAction::ALL.into_iter().enumerate().map(|(i, a)| serde_json::json!({
                    "action": format!("{a:?}"), "enabled": self.toolbar_enabled(a), "alpha": self.toolbar.entry(i, now),
                    "bounds": screen(left, top + self.toolbar.row_y(i), full_toolbar::PITCH, full_toolbar::PITCH),
                    "hit_span":self.toolbar.hit_span(i),"scale":self.toolbar.scale(i,now)
                })).collect::<Vec<_>>()},
            "menu": {"open": self.surface_menu.is_open(), "alpha": self.surface_menu.menu_alpha(now, self.model.reduced), "selected": self.surface_menu.selected,
                "quality_plate": self.ui_motion.sampled("menu-quality-position"), "quality_requested": self.surface_menu.requested_quality.map(|q| format!("{q:?}"))},
            "info": {"visible": self.preparation_indicator_visible(), "hover": self.downloads.as_ref().is_some_and(|ui| ui.preparation_hovered),
                "accessible_label": self.downloads.as_ref().map(crate::download_ui::DownloadUi::full_notification_label),
                "alpha": self.ui_motion.sampled("full-preparation-popup"), "pinned": self.full_info_pinned,
                "bounds": screen(g.gutter + 12. + self.visual_offset[0], g.gutter + 164. + self.visual_offset[1], 24., 24.)}
        })
    }
}
pub fn toolbar_origin(g: Geometry, offset: [f32; 2]) -> [f32; 2] {
    [g.gutter + g.surface + full_toolbar::GAP + offset[0], g.gutter + 8. + offset[1]]
}
pub fn owned_hit(g: Geometry, toolbar: &full_toolbar::ToolbarPresentation, now: u64, offset: [f32; 2], local: [f32; 2]) -> bool {
    let [x, y] = local;
    native_input_rects(g, toolbar, now, offset).iter().any(|r| x >= r[0] && y >= r[1] && x < r[2] && y < r[3])
}
pub fn native_input_rects(g: Geometry, toolbar: &full_toolbar::ToolbarPresentation, now: u64, offset: [f32; 2]) -> Vec<[f32; 4]> {
    let mut rects = vec![[0., 0., g.native, g.native]];
    if toolbar.visible(now) {
        let [left, top] = toolbar_origin(g, offset);
        let viewport = (g.surface - 16.).clamp(1., full_toolbar::VIEWPORT);
        rects.push([left - full_toolbar::GAP, top, left + full_toolbar::PITCH + full_toolbar::DRAW_INSET, top + viewport]);
        if let Some(index) = toolbar.label.filter(|i| toolbar.hit_span(*i).is_some()) {
            let y = top + toolbar.row_y(index);
            rects.push([left + full_toolbar::PITCH - 6., y, left + 37. + toolbar.label_width, y + full_toolbar::PITCH]);
        }
    }
    rects
}
#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn toolbar_pixels_fade_to_transparency_and_keep_disabled_icons() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, true);
        for night in [false, true] {
            let source = toolbar_svg(&toolbar, Palette::new(night), 100, true, [false; 7], None);
            let image = renderer.render_single_frame(source.as_bytes(), 1.).unwrap();
            let bytes = image.as_bytes(0).unwrap();
            let width = image.size(0).width.0 as usize;
            let factor = width / full_toolbar::DRAW_WIDTH as usize;
            let pixel = |x: usize, y: usize| &bytes[((y * factor) * width + x * factor) * 4..][..4];
            assert!(pixel(23, 156)[3] > 0 && pixel(23, 156)[3] < 100, "fade pixel {:?}; solid {:?}",pixel(23,156),pixel(23,88));
            assert_eq!(pixel(23, 178)[3], 0);
            let disc = pixel(23, 98);
            assert!( (17..29).flat_map(|x| (82..94).map(move |y| (x,y)))
                .any(|(x,y)| pixel(x,y)[..3].iter().zip(&disc[..3]).any(|(a,b)| a.abs_diff(*b) > 20)), "disabled Queue glyph must differ from its disc");
        }
        toolbar.keyboard("end", 200, true);
        let source = toolbar_svg(&toolbar, Palette::new(false), 300, true, [true; 7], None);
        let image = renderer.render_single_frame(source.as_bytes(), 1.).unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let width = image.size(0).width.0 as usize;
        let factor = width / full_toolbar::DRAW_WIDTH as usize;
        assert_eq!(bytes[((164 * factor) * width + 23 * factor) * 4 + 3], 255);
        assert!(toolbar.hit_span(0).is_none());
    }
    #[test]
    fn moving_scrolled_name_and_bridge_have_the_same_local_origin() {
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, true);
        toolbar.keyboard("end", 100, true);
        for offset in [[-6.,-6.], [0.,0.], [6.,6.]] {
            let [x,y] = toolbar_origin(Geometry::at(1.), offset);
            let label_y = y + toolbar.row_y(6);
            for scale in [1., 1.5, 2.] {
                let screen = [(x + 80.) * scale, (label_y + 17.) * scale];
                assert!(owned_hit(Geometry::at(1.), &toolbar, 200, offset, screen.map(|v| v / scale)));
                assert!(!owned_hit(Geometry::at(1.), &toolbar, 200, offset, [x + 80., y + 17.]));
            }
        }
    }
    #[test]
    fn intermediate_material_has_the_current_surface_corner() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for fullness in [0.4, 0.72, 0.8, 0.95, 1.] {
            let g = Geometry::at(fullness);
            for dpi in [1.,1.5,2.] {
                let ratio = 200. * g.radius / g.surface;
                let image = renderer.render_single_frame(material_svg(Palette::new(false), Stage::Idle, ratio).as_bytes(), g.surface / 200. * dpi).unwrap();
                let pixels = image.as_bytes(0).unwrap();
                let width = image.size(0).width.0 as usize;
                assert_eq!(pixels[3], 0);
                assert!(pixels[((width / 2) * 4) + 3] > 0);
            }
        }
    }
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
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, true);
        toolbar.hover(Some(0), 100, true);
        for p in [[100., 100.], [220., 40.], [239., 40.], [304., 39.]] {
            assert!(owned_hit(g, &toolbar, 200, [0., 0.], p));
        }
        assert!(!owned_hit(g, &toolbar, 200, [0., 0.], [304., 114.]));
        toolbar.show(false, 200, true);
        assert!(!owned_hit(g, &toolbar, 400, [0., 0.], [239., 40.]));
        assert!(owned_hit(Geometry::at(0.), &toolbar, 400, [0., 0.], [40., 40.]));
    }
}
