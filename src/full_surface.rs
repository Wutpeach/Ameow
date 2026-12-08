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

#[derive(Default)]
pub struct ToolbarArt {
    pub svg_preparations: u64,
    pub composed_frames: u64,
    prepared: Option<PreparedTools>,
    cache: Option<(ToolbarFrame, bool, f32, Arc<RenderImage>)>,
}
struct PreparedTools {
    night: bool,
    scale: f32,
    icons: Vec<tiny_skia::Pixmap>,
    shadow: tiny_skia::Pixmap,
}
#[derive(PartialEq)]
struct ToolbarFrame {
    actions: [usize; ToolAction::ALL.len()],
    alpha: [f32; ToolAction::ALL.len()],
    travel: [f32; ToolAction::ALL.len()],
    hover: [f32; ToolAction::ALL.len()],
    enabled: [bool; ToolAction::ALL.len()],
    hovered: Option<usize>,
    press: [f32; ToolAction::ALL.len()],
    focused: Option<usize>,
    reduced: bool,
    y: f32,
    height: f32,
    edges: [f32; 2],
}
impl ToolbarFrame {
    fn sample(toolbar: &full_toolbar::ToolbarPresentation, now: u64, reduced: bool,
        enabled: [bool; ToolAction::ALL.len()], focused: Option<usize>) -> Self {
        Self {
            actions: std::array::from_fn(|i| i),
            alpha: std::array::from_fn(|i| toolbar.entry(i, now)),
            travel: std::array::from_fn(|i| if reduced { 0. } else { toolbar.entry_y(i, now) }),
            hover: std::array::from_fn(|i| toolbar.scale(i, now)), enabled,
            hovered: toolbar.hovered, press: std::array::from_fn(|i| toolbar.press_amount(i, now)), focused, reduced,
            y: toolbar.y, height: toolbar.viewport, edges: toolbar.edge_strengths(now),
        }
    }
    fn pixels(&self, prepared: &PreparedTools, toolbar: &full_toolbar::ToolbarPresentation, p: Palette) -> tiny_skia::Pixmap {
        use tiny_skia::{FillRule, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};
        use full_toolbar::{BUTTON, DRAW_TOP, DRAW_WIDTH, HOVER_BUTTON, ROW_CENTER};
        let scale = prepared.scale;
        let mut pixels = Pixmap::new((DRAW_WIDTH * scale).ceil() as u32, ((self.height + DRAW_TOP) * scale).ceil() as u32).expect("toolbar carrier");
        let material = crate::tokens::NeutralMaterial::new(p.night);
        let paint = |color: Hsla| {
            let c: Rgba = color.into();
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8((c.r * 255.).round() as u8, (c.g * 255.).round() as u8, (c.b * 255.).round() as u8, (c.a * 255.).round() as u8);
            paint
        };
        let mut layer = Pixmap::new((DRAW_WIDTH * scale).ceil() as u32, (DRAW_WIDTH * scale).ceil() as u32).expect("toolbar item");
        for i in 0..ToolAction::ALL.len() {
            let alpha = self.alpha[i];
            let rest_center = toolbar.row_y(i) + ROW_CENTER;
            let row_center = rest_center + self.travel[i];
            if alpha <= 0.001 || full_toolbar::viewport_mask(rest_center, self.height, self.edges) <= 0.05 { continue; }
            layer.fill(tiny_skia::Color::TRANSPARENT);
            let press = if self.enabled[i] { self.press[i] } else { 0. };
            let compression = if self.reduced { 1. } else { 1. - 0.08 * press };
            let diameter = BUTTON * self.hover[i] * compression;
            let icon = (14. + 2. * ((self.hover[i] - 1.) / (HOVER_BUTTON / BUTTON - 1.)).clamp(0., 1.)) * compression;
            let center = DRAW_WIDTH * scale * 0.5;
            let shadow = &prepared.shadow;
            let factor = diameter / HOVER_BUTTON * DRAW_WIDTH * scale / (shadow.width() - 4) as f32;
            layer.draw_pixmap(0, 0, shadow.as_ref(), &PixmapPaint { opacity: 1. - 0.5 * press, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
                Transform::from_row(factor, 0., 0., factor, center - shadow.width() as f32 * factor * 0.5, center + (2. - press) * scale - shadow.height() as f32 * factor * 0.5), None);
            let target = self.hovered == Some(i);
            let fill = p.surface.blend(if target { material.control_hover() } else { material.control_fill() })
                .blend(p.neutral.opacity(0.14 * press));
            let edge = p.surface.blend(if target { p.neutral.opacity(0.26) } else { material.control_edge() });
            let circle = PathBuilder::from_circle(center, center, (diameter * 0.5 - 0.5) * scale).expect("tool disc");
            layer.fill_path(&circle, &paint(fill.opacity(if self.enabled[i] { 1. } else { 0.96 })), FillRule::Winding, Transform::identity(), None);
            layer.stroke_path(&circle, &paint(edge), &Stroke { width: scale, ..Default::default() }, Transform::identity(), None);
            let source = &prepared.icons[self.actions[i]];
            let factor = icon * scale / (source.width() - 4) as f32;
            layer.draw_pixmap(0, 0, source.as_ref(), &PixmapPaint { opacity: if self.enabled[i] { 1. } else { 0.58 }, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
                Transform::from_row(factor, 0., 0., factor, center - source.width() as f32 * factor * 0.5, center - source.height() as f32 * factor * 0.5), None);
            if self.focused == Some(i) {
                let focus = PathBuilder::from_circle(center, center + scale, 16.5 * scale).expect("tool focus");
                layer.stroke_path(&focus, &paint(p.neutral.opacity(0.7)), &Stroke { width: scale, ..Default::default() }, Transform::identity(), None);
            }
            let stride = layer.width() as usize * 4;
            for (y, row) in layer.data_mut().chunks_exact_mut(stride).enumerate() {
                let rest_y = rest_center + (y as f32 + 0.5) / scale - DRAW_WIDTH * 0.5;
                let mask = if i == 0 && self.y >= 0. && rest_y < 0. { 1. } else {
                    full_toolbar::viewport_mask(rest_y, self.height, self.edges)
                };
                let mask = (mask.min(full_toolbar::entry_top_mask(rest_y + self.travel[i])) * 255.).round() as u16;
                if mask != 255 { for channel in row { *channel = ((*channel as u16 * mask + 127) / 255) as u8; } }
            }
            pixels.draw_pixmap(0, 0, layer.as_ref(), &PixmapPaint { opacity: alpha, quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() },
                Transform::from_translate(0., (row_center + DRAW_TOP - DRAW_WIDTH * 0.5) * scale), None);
        }
        pixels
    }
}
impl ToolbarArt {
    fn prepare(&mut self, p: Palette, scale: f32, renderer: &SvgRenderer) -> &PreparedTools {
        if !self.prepared.as_ref().is_some_and(|v| v.night == p.night && v.scale == scale) {
            let c: Rgba = p.neutral.into();
            let foreground = format!("#{:02x}{:02x}{:02x}", (c.r * 255.).round() as u8, (c.g * 255.).round() as u8, (c.b * 255.).round() as u8);
            let icons = ToolAction::ALL.into_iter().map(|action| {
                let source = crate::Assets.load(action.icon()).expect("toolbar asset").expect("embedded toolbar icon");
                let source = std::str::from_utf8(&source).expect("toolbar SVG")
                    .replace(r#"stroke="white""#, &format!(r#"stroke="{foreground}""#)).replace("currentColor", &foreground);
                crate::mascot::prepared_pixels(&renderer.render_single_frame(source.as_bytes(), scale).expect("prepared tool icon"))
            }).collect();
            let source = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="46" height="46"><defs><filter id="s" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="1.3"/></filter></defs><circle cx="23" cy="23" r="17" fill="black" fill-opacity="{}" filter="url(#s)"/></svg>"#, if p.night { 0.09 } else { 0.05 });
            let shadow = crate::mascot::prepared_pixels(&renderer.render_single_frame(source.as_bytes(), scale).expect("prepared tool shadow"));
            self.svg_preparations += ToolAction::ALL.len() as u64 + 1;
            self.prepared = Some(PreparedTools { night: p.night, scale, icons, shadow });
        }
        self.prepared.as_ref().unwrap()
    }
    fn image(&mut self, toolbar: &full_toolbar::ToolbarPresentation, p: Palette, now: u64, reduced: bool,
        enabled: [bool; ToolAction::ALL.len()], actions: &[ToolAction], focused: Option<usize>, window: &mut Window, cx: &App) -> Arc<RenderImage> {
        let scale = window.scale_factor();
        let mut frame = ToolbarFrame::sample(toolbar, now, reduced, enabled, focused);
        for (row, action) in actions.iter().enumerate() {
            frame.actions[row] = ToolAction::ALL.iter().position(|candidate| candidate == action).expect("known toolbar action");
        }
        if let Some((last, night, dpi, image)) = &self.cache {
            if *last == frame && *night == p.night && *dpi == scale { return image.clone(); }
        }
        let pixels = frame.pixels(self.prepare(p, scale, &cx.svg_renderer()), toolbar, p);
        self.composed_frames += 1;
        let (width, height) = (pixels.width(), pixels.height());
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(width, height, crate::mascot::straight_bgra(pixels)).expect("toolbar pixels"))]));
        if let Some((_, _, _, previous)) = self.cache.take() { let _ = window.drop_image(previous); }
        self.cache = Some((frame, p.night, scale, image.clone()));
        image
    }
}

impl Prototype {
    pub(super) fn save_desktop_preferences(&mut self, next: ameow_next::desktop_preferences::Preferences, cx: &mut Context<Self>) -> Result<(), String> {
        if !self.production_preferences { return Err("E_DESKTOP_SETTINGS_SAVE: preview cannot change preferences".into()); }
        let result = self.desktop_preferences_root.as_deref().ok_or_else(|| "E_DESKTOP_SETTINGS_SAVE: data root unavailable".to_owned()).and_then(|root| next.persist(root));
        if let Err(error) = result { self.desktop_preferences_error = Some(error.clone()); cx.notify(); return Err(error); }
        let actions: Vec<_> = next.visible_tools().into_iter().map(ToolAction::from_tool).collect();
        if self.toolbar_actions != actions {
            self.toolbar_actions = actions;
            self.toolbar = full_toolbar::ToolbarPresentation::new(self.toolbar_actions.len());
            self.toolbar_focus = std::array::from_fn(|_| cx.focus_handle());
            self.toolbar_keyboard = false;
            self.full_bounds.clear();
        }
        self.model.set_reduced(self.forced_reduced_motion || next.reduced_motion || crate::native::Native::reduced_motion(), self.now());
        self.desktop_preferences = next;
        self.desktop_preferences_error = None;
        cx.notify();
        Ok(())
    }
    pub(super) fn toolbar_action(&mut self, action: ToolAction, cx: &mut Context<Self>) {
        if !self.toolbar_actions.contains(&action)
            || !self.toolbar.can_click(self.now())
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
        if action == ToolAction::Settings { return true; }
        if action == ToolAction::Notes { return self.notes_enabled && self.notes_store.is_some(); }
        if matches!(action, ToolAction::Screenshot | ToolAction::Recording) {
            return self.screens.as_ref().and_then(|state| state.preferences.as_ref()).is_some_and(|preferences| preferences.capture_enabled());
        }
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
        let enabled_actions = std::array::from_fn(|i| self.toolbar_actions.get(i).is_some_and(|action| self.toolbar_enabled(*action) && !blocked));
        let focused = self.toolbar_focus.iter().position(|focus| self.toolbar_keyboard && focus.is_focused(window));
        let image = self.toolbar_art.image(&self.toolbar, p, now, reduced, enabled_actions, &self.toolbar_actions, focused, window, cx);
        let paint = canvas(|_, _, _| (), move |bounds, _, window, _| {
            let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
        }).absolute().left(px(left - full_toolbar::DRAW_INSET)).top(px(top - full_toolbar::DRAW_TOP))
            .w(px(full_toolbar::DRAW_WIDTH)).h(px(self.toolbar.viewport + full_toolbar::DRAW_TOP));
        let mut track = div()
            .id("full-toolbar")
            .absolute()
            .left(px(left))
            .top(px(top - full_toolbar::DRAW_TOP))
            .w(px(34.))
            .h(px(self.toolbar.viewport + full_toolbar::DRAW_TOP))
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
                this.toolbar_keyboard = false;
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
        for (index, action) in self.toolbar_actions.clone().into_iter().enumerate() {
            let alpha = self.toolbar.entry(index, now);
            let Some([hit_top, hit_bottom]) = self.toolbar.hit_span(index, now).filter(|_| alpha > 0.001) else { continue; };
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
                .top(px(hit_top + full_toolbar::DRAW_TOP))
                .w(px(full_toolbar::PITCH))
                .h(px(hit_bottom - hit_top))
                .rounded_full()
                .when(enabled, |s| s.cursor_pointer())
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if enabled && open {
                        window.focus(&this.toolbar_focus[index], cx);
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
                    } else if this.toolbar.pressed == Some(index) {
                        this.toolbar.set_pressed(None, this.now(), this.model.reduced);
                    }
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if enabled && open && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.toolbar.set_pressed(Some(index), this.now(), this.model.reduced);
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
                        this.toolbar.set_pressed(None, this.now(), this.model.reduced);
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
        if let Some(index) = self.toolbar.label.filter(|i| self.toolbar.hit_span(*i, now).is_some()) {
            let action = self.toolbar_actions[index];
            let name = action.name(english);
            let parts = full_toolbar::name_parts(name);
            let row_y = top + self.toolbar.presented_row_y(index, now);
            let line = window.text_system().shape_line(name.into(), px(11.), &[TextRun {
                len: name.len(), font: crate::tokens::desktop_ui_font(), color: p.primary_text(),
                background_color: None, underline: None, strikethrough: None,
            }], None);
            let width = (f32::from(line.width) + 12.).min(78.);
            self.toolbar.label_width = width;
            let label = div()
                .id("full-tool-name")
                .absolute()
                .left_0()
                .top(px(row_y - top + full_toolbar::DRAW_TOP))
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
            let plate_alpha = alphas.iter().copied().fold(0_f32, f32::max);
            let text = canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let scale = window.scale_factor();
                    let mut y = px((f32::from(bounds.origin.y) * scale).floor() / scale).max(px(top - full_toolbar::DRAW_TOP));
                    while y < bounds.bottom() {
                        let h = if y >= px(top - full_toolbar::DRAW_TOP + full_toolbar::ENTRY_MASK) {
                            bounds.bottom() - y
                        } else { px(1. / scale).min(bounds.bottom() - y) };
                        let mask = full_toolbar::entry_top_mask(f32::from(y + h * 0.5) - top);
                        if mask > 0. {
                            window.with_content_mask(Some(ContentMask { bounds: Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, h)) }), |window| {
                                window.paint_quad(quad(Bounds::new(bounds.origin + point(px(0.), px(5.)), size(bounds.size.width, px(22.))),
                                    px(6.), p.surface.opacity(0.97 * plate_alpha * mask), px(1.), p.border.opacity(plate_alpha * mask), BorderStyle::Solid));
                                let mut x = bounds.origin.x + px(6.);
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
                                                color: p.primary_text().opacity(*alpha * opacity * mask),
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
                            });
                        }
                        y += h;
                    }
                },
            )
            .size_full();
            result = result.child(div().absolute().left(px(left + 37.)).top(px(top - full_toolbar::DRAW_TOP))
                .w(px(width)).h(px(self.toolbar.viewport + full_toolbar::DRAW_TOP)).overflow_hidden()
                .child(label.child(self.full_bounds.probe("tool-name"))
                .child(text)));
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
            "raster": {"material_svg_preparations": self.full_material.svg_preparations,
                "toolbar_svg_preparations": self.toolbar_art.svg_preparations, "toolbar_composed_frames":self.toolbar_art.composed_frames},
            "body": screen((g.native-g.surface)*0.5 + self.visual_offset[0], (g.native-g.surface)*0.5 + self.visual_offset[1], g.surface, g.surface),
            "presented_geometry": {"surface":g.surface,"native":g.native,"gutter":g.gutter,"radius":g.radius}, "surface": "synth", "source_glow": 0.25,
            "stage": format!("{:?}", self.model.stage), "progress_target": self.model.progress.target, "preview": self.preview.is_some(),
            "toolbar": {"open": self.toolbar.is_open(), "visible": self.toolbar.visible(now),
                "pressed":self.toolbar.pressed,"hover": self.toolbar.hovered, "label": self.toolbar.label.and_then(|i| self.toolbar_actions.get(i)).map(|a| a.name(self.language == crate::ui_text::Language::English)),
                "index": self.toolbar.index, "scroll_y": self.toolbar.y, "overflow": self.toolbar.overflow(),
                "viewport":self.toolbar.viewport,"max_offset":self.toolbar.max_offset(),
                "mask_alpha": ([0.,8.,140.,150.,176.,184.].map(|y|self.toolbar.mask_alpha(y, now))),
                "edge_strengths":self.toolbar.edge_strengths(now), "keyboard_modality":self.toolbar_keyboard,
                "focus_visible": self.toolbar_art.cache.as_ref().and_then(|(frame, _, _, _)| frame.focused),
                "origin": screen(left,top,full_toolbar::DRAW_WIDTH,self.toolbar.viewport),
                "busy": self.toolbar.busy(), "label_parts_alpha": (0..4).map(|i| self.toolbar.label_alpha(i, now)).collect::<Vec<_>>(),
                "last_action": self.toolbar_last_action.map(|a| format!("{a:?}")), "action_count": self.toolbar_action_count,
                "buttons": self.toolbar_actions.iter().copied().enumerate().map(|(i, a)| serde_json::json!({
                    "action": format!("{a:?}"), "enabled": self.toolbar_enabled(a), "alpha": self.toolbar.entry(i, now),
                    "bounds": screen(left, top + self.toolbar.row_y(i), full_toolbar::PITCH, full_toolbar::PITCH),
                    "entry_y":self.toolbar.entry_y(i,now),"presented_row_y":self.toolbar.presented_row_y(i,now),
                    "hit_span":self.toolbar.hit_span(i,now),"scale":self.toolbar.scale(i,now), "press_amount":self.toolbar.press_amount(i,now)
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
        for index in 0..ToolAction::ALL.len() {
            if let Some([a, b]) = toolbar.hit_span(index, now) {
                rects.push([g.gutter + g.surface + offset[0], top + (a - full_toolbar::DRAW_INSET).max(-full_toolbar::DRAW_TOP),
                    left + full_toolbar::PITCH + full_toolbar::DRAW_INSET, top + (b + full_toolbar::DRAW_INSET).min(viewport)]);
            }
        }
        if let Some(index) = toolbar.label.filter(|i| toolbar.hit_span(*i, now).is_some()) {
            let y = top + toolbar.presented_row_y(index, now);
            rects.push([left + full_toolbar::PITCH - 6., y.max(top - full_toolbar::DRAW_TOP),
                left + 37. + toolbar.label_width, (y + full_toolbar::PITCH).min(top + viewport)]);
        }
    }
    rects
}
#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn every_embedded_toolbar_glyph_uses_the_theme_foreground() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for night in [false, true] {
            let palette = Palette::new(night);
            let foreground: Rgba = palette.neutral.into();
            let expected = [foreground.r, foreground.g, foreground.b].map(|channel| (channel * 255.).round() as u8);
            let mut art = ToolbarArt::default();
            let prepared = art.prepare(palette, 1., &renderer);
            for (action, icon) in ToolAction::ALL.into_iter().zip(&prepared.icons) {
                let opaque: Vec<_> = icon.data().chunks_exact(4).filter(|pixel| pixel[3] > 240).collect();
                assert!(!opaque.is_empty(), "{action:?} has no visible glyph");
                for pixel in opaque {
                    let actual: [u8; 3] = std::array::from_fn(|channel| (u32::from(pixel[channel]) * 255 / u32::from(pixel[3])) as u8);
                    assert!(actual.iter().zip(expected).all(|(actual, expected)| actual.abs_diff(expected) <= 2),
                        "{action:?}, night={night}: rendered {actual:?}, expected {expected:?}");
                }
            }
        }
    }
    #[test]
    fn hidden_pool_has_no_native_extension_and_five_entries_keep_original_motion() {
        let g = Geometry::at(1.);
        let mut empty = full_toolbar::ToolbarPresentation::new(0);
        empty.show(true, 0, false);
        assert_eq!(native_input_rects(g, &empty, 600, [0., 0.]), vec![[0., 0., g.native, g.native]]);
        let mut five = full_toolbar::ToolbarPresentation::new(5);
        five.show(true, 0, false);
        assert_eq!(five.entry(0, 180), 1.);
        assert_eq!(five.entry(4, 180), 1.);
        assert!(five.entry_y(0, 180) < five.entry_y(4, 180));
        assert_eq!(five.entry(4, 520), 1.);
        assert_eq!(five.entry(5, 600), 0.);
        assert_eq!(five.max_offset(), 0.);
        assert!(!owned_hit(g, &empty, 600, [0., 0.], [g.native + 30., 50.]));
    }
    #[test]
    fn entry_pixels_keep_the_first_disc_above_the_track_and_hidden_rows_out() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut art = ToolbarArt::default();
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, false);
        let p = Palette::new(false);
        let frame = ToolbarFrame::sample(&toolbar, 340, false, [true; 7], None);
        let image = frame.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
        let at = |x: usize, y: usize| image.data()[(y * image.width() as usize + x) * 4 + 3];
        assert!(at(23, full_toolbar::DRAW_TOP as usize - 3) > 200);
        let mut hidden = frame; hidden.alpha = [0.;7]; hidden.alpha[5] = 1.; hidden.travel[5] = -12.;
        let image = hidden.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
        assert!(image.data().iter().all(|v| *v == 0));
        assert_eq!(art.svg_preparations, 8);
    }
    #[test]
    fn entry_crosses_a_fixed_clip_with_solid_pixels_and_no_hidden_native_target() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut art = ToolbarArt::default();
        let mut toolbar = full_toolbar::ToolbarPresentation::new(5);
        toolbar.show(true, 0, false);
        let p = Palette::new(false);
        let g = Geometry::at(1.);
        let [left, top] = toolbar_origin(g, [0., 0.]);
        for now in [0, 1] {
            let frame = ToolbarFrame::sample(&toolbar, now, false, [true; 7], None);
            let image = frame.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
            assert!(image.data().iter().all(|v| *v == 0));
            assert_eq!(native_input_rects(g, &toolbar, now, [0., 0.]), vec![[0., 0., g.native, g.native]]);
        }
        let frame = ToolbarFrame::sample(&toolbar, 16, false, [true; 7], None);
        let image = frame.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
        let edge = image.data()[(23 * 4) + 3];
        assert!(edge > 0 && edge < 64, "only the fixed top band softens entering pixels");
        assert!(image.data()[((12 * image.width() as usize + 23) * 4) + 3] > 240, "entered pixels keep full opacity");
        assert!(owned_hit(g, &toolbar, 16, [0., 0.], [left + 17., top - full_toolbar::DRAW_TOP + 1.]));
        assert!(!owned_hit(g, &toolbar, 16, [0., 0.], [left + 17., top - full_toolbar::DRAW_TOP - 1.]));
    }
    #[test]
    fn entry_and_scroll_masks_use_the_lower_alpha_without_double_fading() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut art = ToolbarArt::default();
        let mut toolbar = full_toolbar::ToolbarPresentation::new(1);
        toolbar.show(true, 0, false);
        let p = Palette::new(false);
        let mut frame = ToolbarFrame::sample(&toolbar, 400, false, [true; 7], None);
        frame.travel[0] = -12.;
        frame.hover[0] = full_toolbar::HOVER_BUTTON / full_toolbar::BUTTON;
        frame.edges = [0.5, 0.];
        let image = frame.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
        let alpha = image.data()[((8 * image.width() as usize + 23) * 4) + 3];
        assert!((179..=183).contains(&alpha), "space mask 0.708 is below scroll mask 0.781; alpha={alpha}");
    }
    #[test]
    fn sliding_name_and_first_hit_share_the_visible_entry_origin() {
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, false);
        toolbar.hover(Some(0), 350, false);
        let now = 400;
        for offset in [[-6.,-6.],[0.,0.],[6.,6.]] {
            let g = Geometry::at(1.);
            let [x,y] = toolbar_origin(g, offset);
            let row = toolbar.presented_row_y(0, now);
            let rects = native_input_rects(g, &toolbar, now, offset);
            assert_eq!(rects.last().unwrap()[1], y + row);
            assert!(owned_hit(g, &toolbar, now, offset, [x + 17.,y + row + 3.]));
            assert!(owned_hit(g, &toolbar, now, offset, [x + 50.,y + row + 17.]));
        }
    }
    #[test]
    fn toolbar_pixels_fade_to_transparency_and_keep_disabled_icons() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, true);
        for night in [false, true] {
            let mut art = ToolbarArt::default();
            let prepared = art.prepare(Palette::new(night), 1., &renderer);
            let frame = ToolbarFrame::sample(&toolbar, 100, true, [false; 7], None);
            let image = frame.pixels(prepared, &toolbar, Palette::new(night));
            let bytes = image.data();
            let width = image.width() as usize;
            let factor = width / full_toolbar::DRAW_WIDTH as usize;
            let pixel = |x: usize, y: usize| &bytes[(((y + full_toolbar::DRAW_TOP as usize) * factor) * width + x * factor) * 4..][..4];
            assert!(pixel(23, 156)[3] > 0 && pixel(23, 156)[3] < 100, "fade pixel {:?}; solid {:?}",pixel(23,156),pixel(23,88));
            assert_eq!(pixel(23, 178)[3], 0);
            let disc = pixel(23, 98);
            assert!( (17..29).flat_map(|x| (82..94).map(move |y| (x,y)))
                .any(|(x,y)| pixel(x,y)[..3].iter().zip(&disc[..3]).any(|(a,b)| a.abs_diff(*b) > 20)), "disabled Queue glyph must differ from its disc");
        }
        toolbar.keyboard("end", 200, true);
        let mut art = ToolbarArt::default();
        let prepared = art.prepare(Palette::new(false), 1., &renderer);
        let frame = ToolbarFrame::sample(&toolbar, 300, true, [true; 7], None);
        let image = frame.pixels(prepared, &toolbar, Palette::new(false));
        let bytes = image.data();
        let width = image.width() as usize;
        let factor = width / full_toolbar::DRAW_WIDTH as usize;
        assert_eq!(bytes[(((164 + full_toolbar::DRAW_TOP as usize) * factor) * width + 23 * factor) * 4 + 3], 255);
        assert!(toolbar.hit_span(0, 300).is_none());
    }
    #[test]
    fn toolbar_animation_keeps_svg_preparation_stable() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut art = ToolbarArt::default();
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, false);
        let p = Palette::new(false);
        for now in (16..800).step_by(16) {
            if now == 320 { toolbar.hover(Some(0), now, false); }
            if now == 352 { toolbar.press_item(0, 30., now); }
            if now == 384 { toolbar.release(30., now, false); }
            if now == 400 { toolbar.hover(Some(1), now, false); }
            if now == 480 { toolbar.wheel(44., now, false); }
            toolbar.tick(now, false);
            let frame = ToolbarFrame::sample(&toolbar, now, false, [true; 7], None);
            let pixels = frame.pixels(art.prepare(p, 1., &renderer), &toolbar, p);
            assert!(pixels.data().chunks_exact(4).any(|p| p[3] != 0));
        }
        assert_eq!(art.svg_preparations, 8, "seven icons and one shadow, independent of animation frames");
    }
    #[test]
    fn pressed_pixels_compress_at_the_same_center_and_reduced_keeps_color_feedback() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut art = ToolbarArt::default();
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, false);
        toolbar.hover(Some(1), 300, false);
        let p = Palette::new(false);
        let hover = ToolbarFrame::sample(&toolbar, 700, false, [true; 7], None);
        toolbar.press_item(1, 54., 700);
        let down = ToolbarFrame::sample(&toolbar, 800, false, [true; 7], None);
        assert!(hover != down);
        let prepared = art.prepare(p, 1., &renderer);
        let normal = hover.pixels(prepared, &toolbar, p);
        let pressed = down.pixels(prepared, &toolbar, p);
        let at = |image: &tiny_skia::Pixmap, x: usize, y: usize| image.data()[((y + full_toolbar::DRAW_TOP as usize) * image.width() as usize + x) * 4 + 3];
        let span = |image: &tiny_skia::Pixmap| {
            let xs: Vec<_> = (0..image.width() as usize).filter(|x| at(image, *x, 54) > 200).collect();
            (*xs.first().unwrap(), *xs.last().unwrap())
        };
        let normal_span = span(&normal);
        let pressed_span = span(&pressed);
        assert!(pressed_span.1 - pressed_span.0 + 2 <= normal_span.1 - normal_span.0);
        assert_eq!(normal_span.0 + normal_span.1, pressed_span.0 + pressed_span.1);
        assert!(at(&pressed, 23, 54) > 240);
        let mut reduced = down; reduced.reduced = true;
        let reduced_pixels = reduced.pixels(prepared, &toolbar, p);
        assert_eq!(span(&reduced_pixels), normal_span);
        assert_ne!(reduced_pixels.data(), normal.data());
        toolbar.release(54., 800, false);
        let released = ToolbarFrame::sample(&toolbar, 950, false, [true; 7], None);
        assert!(released == hover);
    }
    #[test]
    fn reduced_edge_animation_changes_the_cached_frame_at_fixed_scroll_geometry() {
        let mut toolbar = full_toolbar::ToolbarPresentation::default();
        toolbar.show(true, 0, false); toolbar.tick(300, true);
        toolbar.keyboard("end", 400, true); toolbar.tick(400, true);
        let first = ToolbarFrame::sample(&toolbar, 400, true, [true; 7], None);
        let middle = ToolbarFrame::sample(&toolbar, 425, true, [true; 7], None);
        assert_eq!(first.y, middle.y);
        assert!(first != middle);
        assert!(toolbar.animating(425));
        toolbar.tick(600, true);
        let settled = ToolbarFrame::sample(&toolbar, 600, true, [true; 7], None);
        assert!(middle != settled);
        assert!(!toolbar.animating(600));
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
    fn stable_material_covers_each_intermediate_clip() {
        let renderer = SvgRenderer::new(Arc::new(()));
        for fullness in [0.4, 0.72, 0.8, 0.95, 1.] {
            let g = Geometry::at(fullness);
            for dpi in [1.,1.5,2.] {
                assert!(g.radius >= 20. * g.surface / 200.);
                let image = renderer.render_single_frame(material_svg(Palette::new(false), Stage::Idle).as_bytes(), g.surface / 200. * dpi).unwrap();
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
    #[test]
    fn toolbar_hover_and_scrolling_keep_the_shared_origin() {
        use full_toolbar::{HOVER_BUTTON, PITCH, ROW_TOP, ROW_CENTER};
        let g = Geometry::at(1.);
        for offset in [[-6., -6.], [0., 0.], [6., 6.]] {
            let [left, top] = toolbar_origin(g, offset);
            let center = [left + PITCH * 0.5, top + ROW_TOP + ROW_CENTER];
            assert!(top >= 0. && center[1] - HOVER_BUTTON * 0.5 >= 0.);
            let mut toolbar = full_toolbar::ToolbarPresentation::default();
            toolbar.show(true, 0, true);
            toolbar.hover(Some(0), 100, true);
            for scale in [1., 1.25, 1.5, 2.] {
                let edge = [(center[0] + 4.) * scale, (center[1] - 13.) * scale];
                assert!(owned_hit(g, &toolbar, 200, offset, edge.map(|v|v / scale)));
            }
            let origin = toolbar_origin(g, offset);
            toolbar.keyboard("end", 200, true);
            assert_eq!(toolbar_origin(g, offset), origin);
            assert_eq!(toolbar.y, -60.);
            assert!((toolbar.viewport - (toolbar.row_y(6) + ROW_CENTER + HOVER_BUTTON * 0.5) - 2.).abs() < 0.001);
        }
    }
}
