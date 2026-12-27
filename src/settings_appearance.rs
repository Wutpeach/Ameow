use super::*;
use std::sync::{Arc, OnceLock};

const THEME_IDS: [&str; 3] = ["theme-system", "theme-light", "theme-dark"];
const TRAY_IDS: [&str; 3] = ["tray-appearance", "tray-blue", "tray-apricot"];

fn choice_ids(kind: PreferenceKind) -> [&'static str; 3] {
    match kind {
        PreferenceKind::Theme => THEME_IDS,
        PreferenceKind::TrayIcon => TRAY_IDS,
        _ => unreachable!("only visual preferences have choice buttons"),
    }
}

fn tray_image(index: usize, night: bool) -> Arc<Image> {
    static IMAGES: OnceLock<[Arc<Image>; 4]> = OnceLock::new();
    let images = IMAGES.get_or_init(|| [
        include_bytes!("../assets/brand/tray/follow-appearance/light/32.png").as_slice(),
        include_bytes!("../assets/brand/tray/follow-appearance/night/32.png").as_slice(),
        include_bytes!("../assets/brand/tray/ameow-blue/32.png").as_slice(),
        include_bytes!("../assets/brand/tray/apricot/32.png").as_slice(),
    ].map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))));
    images[match index { 0 => usize::from(night), 1 => 2, _ => 3 }].clone()
}

fn preview(night: bool, cat: ameow_next::desktop_preferences::Cat) -> Div {
    let material = tokens::NeutralMaterial::new(night);
    div().size_full().bg(rgb(if night { 0x232730 } else { 0xe7eaf0 }))
        .flex().items_center().justify_center()
        .child(div().relative().size(px(50.)).rounded(px(5.)).bg(material.settings_film())
            .border_1().border_color(material.rim()).overflow_hidden()
            .child(div().absolute().right(px(5.)).top(px(5.))
                .child(crate::full_corner::tool_element(ameow_next::desktop_preferences::Tool::Screenshot, night, 10.)))
            .child(div().absolute().left(px(5.)).bottom(px(10.))
                .child(crate::full_corner::tool_element(ameow_next::desktop_preferences::Tool::Notes, night, 10.)))
            .child(div().absolute().right_0().bottom_0()
                .child(crate::full_corner::cat_element(cat, crate::full_corner::CatPose::default(), night))))
}

fn theme_preview(index: usize, cat: ameow_next::desktop_preferences::Cat) -> Div {
    let mut frame = div().w_full().h(px(57.)).rounded(px(tokens::THEME_PREVIEW_RADIUS)).overflow_hidden();
    if index == 0 {
        // Both appearances reuse the native corner artwork.
        frame = frame.relative().child(preview(false, cat))
            .child(div().absolute().top_0().right_0().w(relative(0.5)).h_full().overflow_hidden()
                .child(div().absolute().right_0().w(relative(2.)).h_full().child(preview(true, cat))));
    } else { frame = frame.child(preview(index == 2, cat)); }
    frame
}

impl SettingsWindow {
    fn visual_preference_key(&mut self, kind: PreferenceKind, index: usize, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let next = match event.keystroke.key.as_str() {
            "left" | "up" => (index + 2) % 3,
            "right" | "down" => (index + 1) % 3,
            "home" => if matches!(kind, PreferenceKind::Theme) { 1 } else { 0 },
            "end" => if matches!(kind, PreferenceKind::Theme) { 0 } else { 2 },
            _ => return,
        };
        self.select_option(kind, next, cx);
        if let Some(focus) = self.control_focus.borrow().get(choice_ids(kind)[next]) { window.focus(focus, cx); }
        self.reveal_focus.set(true);
        cx.stop_propagation();
    }

    pub(super) fn appearance_choices(&self, kind: PreferenceKind, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let l = self.projection.language;
        let theme = matches!(kind, PreferenceKind::Theme);
        let selected = kind.selected(&self.projection);
        let labels = kind.labels(l);
        let enabled = enabled && !self.passive.get();
        let mut choices = div().id(if theme { "theme-choices" } else { "tray-choices" })
            .role(Role::RadioGroup).aria_label(if theme { l.text("主题", "Theme") } else { l.text("托盘图标", "Tray icon") })
            .relative().w_full().min_w(px(0.)).flex().gap(px(if theme { 10. } else { 2. }))
            .when(!theme, |s| s.p(px(3.)).rounded_full().border_1().border_color(material.control_edge()).bg(material.well()));
        if !theme && let Some(selected) = selected {
            let position = self.motion.value("tray-selection", selected as f32);
            choices = choices.child(div().absolute().left(px(4.)).right(px(4.)).top(px(4.)).bottom(px(4.))
                .child(canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let width = (bounds.size.width - px(4.)) / 3.;
                    let origin = bounds.origin + point((width + px(2.)) * position, px(0.));
                    window.paint_quad(quad(Bounds::new(origin, size(width, bounds.size.height)),
                        bounds.size.height / 2., material.selected_segment(), px(0.), transparent_black(), BorderStyle::Solid));
                }).size_full()));
        }
        // The presentation order is Light, Dark, System; stored preference indices stay unchanged.
        for index in if theme { [1, 2, 0] } else { [0, 1, 2] } {
            let id = choice_ids(kind)[index];
            let checked = selected == Some(index);
            let (container, focus) = self.control_container(id, enabled, cx);
            let mut control = gpui_base::Button::new(id).role(Role::RadioButton).accessibility_label(labels[index]).disabled(!enabled).track_focus(&focus)
                .aria_toggled(if checked { Toggled::True } else { Toggled::False })
                .relative().w_full().min_w(px(0.)).border_1()
                .border_color(if checked && theme { p.blue } else if theme { material.control_edge() } else { transparent_black() })
                .rounded(px(if theme { tokens::THEME_CARD_RADIUS } else { 9999. }))
                .bg(if theme { material.control_fill() } else { transparent_black() })
                .text_color(if enabled && checked { p.primary_text() } else { p.neutral })
                .opacity(if enabled { 1. } else { 0.5 })
                .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(material.control_hover()))
                    .active(move |s| s.bg(material.well()))
                    .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_option(kind, index, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| this.visual_preference_key(kind, index, event, window, cx))));
            if theme {
                control = control.p(px(4.)).flex().flex_col().items_center().gap(px(4.))
                    .child(theme_preview(index, self.projection.desktop.cat))
                    .child(div().h(px(18.)).text_size(px(11.)).line_height(px(18.))
                        .font_weight(if checked { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(labels[index]));
            } else {
                control = control.h(px(30.)).px(px(5.)).flex().items_center().justify_center().gap(px(5.))
                    .child(img(tray_image(index, p.night)).size(px(18.)).flex_none())
                    .child(div().min_w(px(0.)).truncate().text_size(px(11.)).child(labels[index]));
            }
            choices = choices.child(container.flex_1().min_w(px(0.)).child(control));
        }
        div().mt(px(if theme { 0. } else { 8. })).flex().flex_col().gap(px(7.))
            .when(!theme, |s| s.child(div().text_size(px(13.)).child(l.text("托盘图标", "Tray icon"))))
            .child(choices).into_any_element()
    }
}
