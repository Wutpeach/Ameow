use super::*;

impl SettingsWindow {
    pub(super) fn capture_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let Some(preferences) = &self.projection.screen else {
            return div()
                .child(inline_notice(
                    p,
                    self.projection.screen_notice.clone().unwrap_or_else(|| {
                        l.text(
                            "截图设置暂不可用，请重新打开。",
                            "Screen settings are unavailable. Reopen settings.",
                        )
                        .into()
                    }),
                    true,
                ))
                .into_any_element();
        };
        let radial = preferences.radial_menu;
        let mut page = div()
            .flex()
            .flex_col()
            .child(self.group_heading(l.text("截图与贴图", "Screenshots & PIN")))
            .child(self.settings_row(
                l.text("编辑器操作方式", "Editor controls"),
                self.preference_select(12, l.text("编辑器操作方式", "Editor controls"), true, cx),
            ));
        if radial {
            if let Some(editor) = &self.radial_editor {
                page = page.child(div().mt(px(12.)).child(editor.clone()));
            }
        } else {
            let icons = [
                "icons/move-up-right.svg",
                "icons/square-dashed.svg",
                "icons/pen-tool.svg",
                "icons/type.svg",
                "icons/list-ordered.svg",
                "icons/copy.svg",
                "icons/pin.svg",
                "icons/download.svg",
                "icons/x.svg",
            ];
            page = page.child(
                div()
                    .h(px(190.))
                    .mt(px(8.))
                    .rounded(px(12.))
                    .bg(material.well())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(7.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(material.control_edge())
                            .bg(material.control_fill())
                            .flex()
                            .gap(px(4.))
                            .children(icons.into_iter().enumerate().map(|(index, icon)| {
                                div()
                                    .when(index == 5, |s| {
                                        s.border_l_1().border_color(p.border).ml(px(2.)).pl(px(5.))
                                    })
                                    .w(px(27.))
                                    .h(px(27.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(svg().path(icon).size(px(16.)).text_color(p.neutral))
                            })),
                    ),
            );
        }
        page.child(self.notice_bar(
            "capture-settings-error",
            self.notice.clone().filter(|(_, danger)| *danger),
        ))
        .into_any_element()
    }
}
