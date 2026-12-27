use super::*;
use ameow_next::cat_appearance::CatAppearance;
use std::sync::{Arc, OnceLock};

const THEME_IDS: [&str; 3] = ["theme-system", "theme-light", "theme-dark"];
const CAT_IDS: [&str; 6] = ["cat-classic", "cat-blue", "cat-apricot", "cat-milk", "cat-ginger", "cat-soot"];
fn choice_ids(kind: PreferenceKind) -> &'static [&'static str] {
    match kind { PreferenceKind::Theme => &THEME_IDS, PreferenceKind::TrayIcon => &CAT_IDS, _ => unreachable!() }
}
fn cat_image(cat: CatAppearance, night: bool) -> Arc<Image> {
    static IMAGES: OnceLock<[Arc<Image>; 7]> = OnceLock::new();
    let images = IMAGES.get_or_init(|| [
        CatAppearance::Classic.preview_png(false), CatAppearance::Classic.preview_png(true),
        CatAppearance::AmeowBlue.preview_png(false), CatAppearance::Apricot.preview_png(false),
        CatAppearance::Milk.preview_png(false), CatAppearance::Ginger.preview_png(false), CatAppearance::Soot.preview_png(false),
    ].map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))));
    images[if cat == CatAppearance::Classic { usize::from(night) } else { cat.index() + 1 }].clone()
}
fn preview(night: bool, cat: CatAppearance) -> Div {
    let material = tokens::NeutralMaterial::new(night);
    div().size_full().bg(rgb(if night { 0x232730 } else { 0xe7eaf0 })).flex().items_center().justify_center()
        .child(div().relative().size(px(50.)).rounded(px(5.)).bg(material.settings_film())
            .border_1().border_color(material.rim()).overflow_hidden()
            .child(div().absolute().right(px(5.)).top(px(5.)).child(crate::full_corner::tool_element(ameow_next::desktop_preferences::Tool::Screenshot, night, 10.)))
            .child(div().absolute().left(px(5.)).bottom(px(10.)).child(crate::full_corner::tool_element(ameow_next::desktop_preferences::Tool::Notes, night, 10.)))
            .child(div().absolute().right_0().bottom_0().child(img(cat_image(cat, night)).size(px(22.)))))
}
fn theme_preview(index: usize, cat: CatAppearance) -> Div {
    let frame = div().w_full().h(px(57.)).rounded(px(tokens::THEME_PREVIEW_RADIUS)).overflow_hidden();
    if index == 0 {
        frame.relative().child(preview(false, cat))
            .child(div().absolute().top_0().right_0().w(relative(0.5)).h_full().overflow_hidden()
                .child(div().absolute().right_0().w(relative(2.)).h_full().child(preview(true, cat))))
    } else { frame.child(preview(index == 2, cat)) }
}
impl SettingsWindow {
    fn visual_preference_key(&mut self, kind: PreferenceKind, index: usize, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ids = choice_ids(kind);
        let next = match event.keystroke.key.as_str() {
            "left" => (index + ids.len() - 1) % ids.len(),
            "right" => (index + 1) % ids.len(),
            "up" => (index + ids.len() - if ids.len() == 6 { 3 } else { 1 }) % ids.len(),
            "down" => (index + if ids.len() == 6 { 3 } else { 1 }) % ids.len(),
            "home" => if matches!(kind, PreferenceKind::Theme) { 1 } else { 0 },
            "end" => if matches!(kind, PreferenceKind::Theme) { 0 } else { ids.len() - 1 },
            _ => return,
        };
        self.select_option(kind, next, cx);
        if let Some(focus) = self.control_focus.borrow().get(ids[next]) { window.focus(focus, cx); }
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
        let ids = choice_ids(kind);
        let order: &[usize] = if theme { &[1, 2, 0] } else { &[0, 1, 2, 3, 4, 5] };
        let mut choices = div().id(if theme { "theme-choices" } else { "cat-appearance-choices" })
            .role(Role::RadioGroup).aria_label(if theme { l.text("主题", "Theme") } else { l.text("猫咪外观", "Cat appearance") })
            .w_full().min_w(px(0.)).flex().flex_col().gap(px(8.));
        for row in order.chunks(3) {
            let mut line = div().w_full().min_w(px(0.)).flex().gap(px(8.));
            for &index in row {
                let id = ids[index];
                let checked = selected == Some(index);
                let (container, focus) = self.control_container(id, enabled, cx);
                let control = gpui_base::Button::new(id).role(Role::RadioButton).accessibility_label(labels[index]).disabled(!enabled).track_focus(&focus)
                    .aria_toggled(if checked { Toggled::True } else { Toggled::False })
                    .w_full().min_w(px(0.)).border_1().border_color(if checked { p.blue } else { material.control_edge() })
                    .rounded(px(tokens::THEME_CARD_RADIUS)).bg(material.control_fill()).p(px(4.))
                    .flex().flex_col().items_center().gap(px(4.))
                    .text_color(if enabled && checked { p.primary_text() } else { p.neutral }).opacity(if enabled { 1. } else { 0.5 })
                    .child(if theme { theme_preview(index, self.projection.cat_appearance.unwrap_or_default()).into_any_element() }
                        else { div().h(px(38.)).w_full().flex().items_center().justify_center()
                            .child(img(cat_image(CatAppearance::ALL[index], p.night)).size(px(38.))).into_any_element() })
                    .child(div().h(px(18.)).text_size(px(11.)).line_height(px(18.))
                        .font_weight(if checked { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(labels[index]))
                    .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(material.control_hover())).active(move |s| s.bg(material.well()))
                        .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue)))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_option(kind, index, cx)))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| this.visual_preference_key(kind, index, event, window, cx))));
                line = line.child(container.flex_1().min_w(px(0.)).child(control));
            }
            choices = choices.child(line);
        }
        div().mt(px(if theme { 0. } else { 8. })).flex().flex_col().gap(px(7.))
            .when(!theme, |s| s.child(div().text_size(px(13.)).child(l.text("猫咪外观", "Cat appearance"))))
            .child(choices).into_any_element()
    }
}
