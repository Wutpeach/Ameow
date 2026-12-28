use super::*;
use ameow_next::cat_appearance::CatAppearance;

const THEME_IDS: [&str; 3] = ["theme-system", "theme-light", "theme-dark"];
const CAT_IDS: [&str; 6] = ["cat-classic", "cat-blue", "cat-apricot", "cat-milk", "cat-ginger", "cat-soot"];
fn choice_ids(kind: PreferenceKind) -> &'static [&'static str] {
    match kind { PreferenceKind::Theme => &THEME_IDS, PreferenceKind::TrayIcon => &CAT_IDS, _ => unreachable!() }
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
            .flex().flex_col().gap(px(8.));
        if theme {
            choices = choices.relative().w(px(tokens::SETTINGS_CONTROL_WIDTH)).h(px(tokens::CONTROL_HEIGHT))
                .p(px(2.)).rounded_full().border_1().border_color(material.control_edge()).bg(material.well());
            if let Some(slot) = order.iter().position(|&index| Some(index) == selected) {
                let position = self.motion.value_for("theme-position", slot as f32, 170);
                let stride = (tokens::SETTINGS_CONTROL_WIDTH - 6.) / 3.;
                choices = choices.child(div().absolute().left(px(2. + position * stride)).top(px(2.))
                    .w(px(stride - 2.)).h(px(26.)).rounded_full().bg(material.selected_segment()));
            }
        } else {
            choices = choices.w_full().min_w(px(0.));
        }
        for row in order.chunks(3) {
            let mut line = div().w_full().min_w(px(0.)).flex().gap(px(if theme { 2. } else { 8. }))
                .when(theme, |s| s.h_full());
            for &index in row {
                let id = ids[index];
                let checked = selected == Some(index);
                let (container, focus) = self.control_container(id, enabled, cx);
                let control = gpui_base::Button::new(id).role(Role::RadioButton).accessibility_label(labels[index]).disabled(!enabled).track_focus(&focus)
                    .aria_toggled(if checked { Toggled::True } else { Toggled::False })
                    .w_full().min_w(px(0.)).border_1().flex().items_center()
                    .opacity(if enabled { 1. } else { 0.5 });
                let control = if theme {
                    control.h_full().rounded_full().border_color(transparent_black()).justify_center()
                        .text_size(px(12.)).text_color(p.primary_text())
                        .font_weight(if checked { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                        .child(labels[index])
                } else {
                    control.border_color(if checked { p.blue } else { material.control_edge() })
                        .rounded(px(tokens::THEME_CARD_RADIUS)).bg(material.control_fill()).p(px(4.))
                        .flex_col().gap(px(4.)).text_color(if enabled && checked { p.primary_text() } else { p.neutral })
                        .child(div().h(px(38.)).w_full().flex().items_center().justify_center()
                            .child(crate::cat_preview::element(CatAppearance::ALL[index], p.night, 38.)))
                        .child(div().h(px(18.)).text_size(px(11.)).line_height(px(18.))
                            .font_weight(if checked { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }).child(labels[index]))
                };
                let hover = if theme { p.neutral.opacity(if p.night { 0.1 } else { 0.04 }) } else { material.control_hover() };
                let control = control
                    .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(material.well()))
                        .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue)))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_option(kind, index, cx)))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| this.visual_preference_key(kind, index, event, window, cx))));
                line = line.child(container.flex_1().min_w(px(0.)).when(theme, |s| s.h_full()).child(control));
            }
            choices = choices.child(line);
        }
        if theme { return choices.into_any_element(); }
        div().mt(px(8.)).flex().flex_col().gap(px(7.))
            .child(div().text_size(px(13.)).child(l.text("猫咪外观", "Cat appearance")))
            .child(choices).into_any_element()
    }
}
