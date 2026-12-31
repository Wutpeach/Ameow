use super::*;

const THEME_IDS: [&str; 3] = ["theme-system", "theme-light", "theme-dark"];
impl SettingsWindow {
    fn theme_key(&mut self, index: usize, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ids = THEME_IDS;
        let next = match event.keystroke.key.as_str() {
            "left" | "up" => (index + ids.len() - 1) % ids.len(),
            "right" | "down" => (index + 1) % ids.len(),
            "home" => 1,
            "end" => 0,
            _ => return,
        };
        self.select_option(PreferenceKind::Theme, next, cx);
        if let Some(focus) = self.control_focus.borrow().get(ids[next]) { window.focus(focus, cx); }
        self.reveal_focus.set(true);
        cx.stop_propagation();
    }
    pub(super) fn theme_choices(&self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let l = self.projection.language;
        let kind = PreferenceKind::Theme;
        let selected = kind.selected(&self.projection);
        let labels = kind.labels(l);
        let enabled = enabled && !self.passive.get();
        let ids = THEME_IDS;
        let order = [1, 2, 0];
        let mut choices = div().id("theme-choices")
            .role(Role::RadioGroup).aria_label(l.text("主题", "Theme"))
            .flex().flex_col().gap(px(8.))
            .relative().w(px(tokens::SETTINGS_CONTROL_WIDTH)).h(px(tokens::CONTROL_HEIGHT))
            .p(px(2.)).rounded_full().border_1().border_color(material.control_edge()).bg(material.well());
        if let Some(slot) = order.iter().position(|&index| Some(index) == selected) {
            let position = self.motion.value_for("theme-position", slot as f32, 170);
            let stride = (tokens::SETTINGS_CONTROL_WIDTH - 6.) / 3.;
            choices = choices.child(div().absolute().left(px(2. + position * stride)).top(px(2.))
                .w(px(stride - 2.)).h(px(26.)).rounded_full().bg(material.selected_segment()));
        }
        let mut line = div().w_full().min_w(px(0.)).flex().gap(px(2.)).h_full();
        for index in order {
            let id = ids[index];
            let checked = selected == Some(index);
            let (container, focus) = self.control_container(id, enabled, cx);
            let control = gpui_base::Button::new(id).role(Role::RadioButton).accessibility_label(labels[index]).disabled(!enabled).track_focus(&focus)
                .aria_toggled(if checked { Toggled::True } else { Toggled::False })
                .w_full().min_w(px(0.)).border_1().flex().items_center()
                .opacity(if enabled { 1. } else { 0.5 })
                .h_full().rounded_full().border_color(transparent_black()).justify_center()
                .text_size(px(12.)).text_color(p.primary_text())
                .font_weight(if checked { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                .child(labels[index]);
            let hover = p.neutral.opacity(if p.night { 0.1 } else { 0.04 });
            let control = control
                .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(hover)).active(move |s| s.bg(material.well()))
                    .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_option(kind, index, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| this.theme_key(index, event, window, cx))));
            line = line.child(container.flex_1().min_w(px(0.)).h_full().child(control));
        }
        choices.child(line).into_any_element()
    }
}
