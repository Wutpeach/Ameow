use super::*;
use ameow_next::browser_sessions::SiteView;
use gpui_base::ElementExt as _;
#[cfg(test)]
use ameow_next::browser_sessions::SyncError;
#[derive(Default)]
pub(super) struct BrowserUi {
    selected: Option<String>,
    pub(super) details: bool,
    pub(super) menu_focus_pending: bool,
    badge_focus: RefCell<HashMap<String, Rc<Cell<bool>>>>,
    copy_error: bool,
}
impl BrowserUi {
    pub(super) fn preview_diagnostic(&mut self, site: &SiteView) { self.selected = Some(site.grant_id.clone()); self.details = true; }
    pub(super) fn has_selected(&self) -> bool { self.selected.is_some() }
    pub(super) fn clear_menu(&mut self) { self.selected = None; self.details = false; self.menu_focus_pending = false; }
}

fn brand(site: &str) -> (&str, &'static str) {
    match site {
        "bilibili.com" => ("Bilibili", "brands/bilibili.svg"),
        "youtube.com" | "youtu.be" => ("YouTube", "brands/youtube.svg"),
        "bsky.app" => ("Bluesky", "brands/bluesky.svg"),
        "imgur.com" => ("Imgur", "brands/imgur.svg"),
        "x.com" | "twitter.com" => ("X", "brands/x.svg"),
        "vimeo.com" => ("Vimeo", "brands/vimeo.svg"),
        "xiaohongshu.com" => ("小红书", "brands/xiaohongshu.svg"),
        "douyin.com" => ("抖音", "brands/tiktok.svg"),
        _ => (site, "icons/info.svg"),
    }
}
fn brand_size(site: &str) -> f32 {
    match site { "youtube.com" | "youtu.be" => 30., "x.com" | "twitter.com" => 26., "bilibili.com" | "bsky.app" | "imgur.com" | "vimeo.com" | "xiaohongshu.com" | "douyin.com" => 28., _ => 26. }
}
fn failed(site: &SiteView) -> bool { site.last_result.as_ref().is_some_and(|r| r.error.is_some()) }
fn session_diagnostic(site: &SiteView, l: Language) -> String {
    let result = match site.last_result.as_ref() {
        None => l.text("未知", "Unknown"),
        Some(r) if r.error.is_some() => l.text("失败", "Failed"),
        Some(_) => l.text("成功", "Succeeded"),
    };
    let result = match site.last_result.as_ref() {
        Some(r) => format!("{} · {}{}", ameow_next::browser_sessions::utc_timestamp(r.at), result,
            r.error.map(|error| format!(" ({error:?})")).unwrap_or_default()),
        None => result.to_owned(),
    };
    format!("{}: {}\n{}: {}\n{}: {}\n{}: {}\n{}: {}",
        l.text("站点", "Site"), site.site, l.text("来源安装 ID", "Source installation ID"), site.source_id, l.text("上次快照", "Last snapshot"),
        ameow_next::browser_sessions::utc_timestamp(site.synced_at), l.text("最近同步", "Latest sync"), result,
        l.text("可用 / 排除的分区 Cookie", "Available / excluded partitioned cookies"), format!("{} / {}", site.cookie_count, site.skipped_partitioned))
}
fn short_status(site: &SiteView, l: Language) -> &'static str {
    if failed(site) { l.text("已授权；最近同步未完成", "Authorized; latest sync failed") }
    else if site.cookie_count == 0 { l.text("已授权；没有可用会话", "Authorized; no usable session") }
    else if site.last_result.is_none() { l.text("已授权；同步结果未知", "Authorized; sync result unknown") }
    else { l.text("已授权；上次同步成功", "Authorized; last sync succeeded") }
}
impl SettingsWindow {
    pub(super) fn close_browser_site_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.browser_ui.selected.take() else { return false; };
        self.browser_ui.clear_menu();
        if self.page == Page::Download {
            if let Some(focus) = self.control_focus.borrow().get(&format!("browser-site:{id}")) { window.focus(focus, cx); }
            else { window.focus(&self.focus, cx); }
        } else { window.focus(&self.focus, cx); }
        cx.notify(); true
    }
    pub(super) fn browser_sessions_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night); let l = self.projection.language;
        let material = tokens::NeutralMaterial::new(p.night);
        let status = self.projection.queue.as_ref().map(|q| q.browser_sessions.clone()).unwrap_or_default();
        let mut body = div().child(self.group_separator())
            .child(self.group_heading(l.text("站点授权", "Site permissions")));
        if status.error.is_some() {
            body = body.child(div().mt(px(12.)).child(inline_notice(p, l.text("会话暂不可用，请重试。", "Sessions are unavailable. Try again."), true)));
        } else if status.notice.as_ref().is_some_and(|s| s != "installed") {
            body = body.child(div().mt(px(12.)).child(inline_notice(p, l.text("操作未完成，请重试。", "The operation did not finish. Try again."), true)));
        }
        let mut badges = div().flex().flex_wrap().gap(px(10.));
        for site in &status.sites {
            let (name, icon) = brand(&site.site); let name = name.to_owned();
            let id = site.grant_id.clone(); let key = format!("browser-site:{id}");
            let (container, focus) = self.control_container(&key, true, cx);
            let is_open = self.browser_ui.selected.as_deref() == Some(id.as_str());
            let focused = self.browser_ui.badge_focus.borrow_mut().entry(id.clone()).or_insert_with(|| Rc::new(Cell::new(false))).clone();
            let keyboard_hint = focused.get() && self.keyboard_focus && !is_open;
            let state = short_status(site, l); let tip = format!("{} · {}", site.site, state);
            let tooltip = tip.clone(); let icon_size = brand_size(&site.site);
            let error = failed(site); let badge_color = if error { p.red } else if site.cookie_count == 0 || site.last_result.is_none() { p.neutral } else { p.green };
            let state_icon = if error { "icons/circle-alert.svg" } else if site.cookie_count == 0 || site.last_result.is_none() { "icons/info.svg" } else { "icons/check.svg" };
            let focus_for_paint = focus.clone(); let focused_for_paint = focused.clone();
            let control = gpui_base::Button::new(SharedString::from(key)).track_focus(&focus).disabled(self.passive.get())
                .accessibility_label(tip.clone()).w(px(88.)).min_h(px(80.)).py(px(6.)).px(px(8.)).flex().flex_col().items_center().gap(px(5.))
                .border_1().border_color(transparent_black()).rounded(px(tokens::FIELD_RADIUS)).overflow_hidden()
                .when(is_open, |s| s.bg(material.control_hover()))
                .when(self.keyboard_focus, |s| s.focus(move |s| s.rounded(px(tokens::FIELD_RADIUS)).border_color(p.blue).bg(material.control_hover())))
                .on_prepaint(move |_, window, _| {
                    let next = focus_for_paint.is_focused(window);
                    if focused_for_paint.replace(next) != next { window.request_animation_frame(); }
                })
                .tooltip_above(&self.tooltips, move |_, cx| cx.new(|_| HelpTooltip { text: tooltip.clone(), night: p.night }).into())
                .cursor_pointer().hover(move |s| s.rounded(px(tokens::FIELD_RADIUS)).bg(material.control_hover()))
                .active(move |s| s.rounded(px(tokens::FIELD_RADIUS)).bg(material.well()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser_ui.selected = if this.browser_ui.selected.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                    this.browser_ui.menu_focus_pending = this.browser_ui.selected.is_some() && this.keyboard_focus;
                    this.browser_ui.details = false; this.browser_ui.copy_error = false; cx.notify();
                }))
                .child(div().relative().size(px(48.)).rounded_full().border_2().border_color(if is_open { p.blue } else { transparent_black() })
                    .bg(p.badge).flex().items_center().justify_center()
                    .child(svg().path(icon).size(px(icon_size.min(27.))).text_color(p.primary_text()))
                    .child(div().absolute().right(px(-2.)).bottom(px(-2.)).size(px(16.)).rounded_full().border_2().border_color(p.surface).bg(badge_color)
                        .flex().items_center().justify_center().child(svg().path(state_icon).size(px(10.)).text_color(p.surface))))
                .child(div().w_full().text_center().text_size(px(13.)).truncate().child(name));
            let mut item = container.relative().flex_none().child(control);
            if keyboard_hint {
                item = item.child(div().absolute().left_0().bottom(px(76.)).child(deferred(anchored().anchor(gpui::Anchor::BottomLeft)
                    .snap_to_window_with_margin(Edges::all(px(12.))).child(div().max_w(px(260.)).p(px(8.)).rounded(px(tokens::FIELD_RADIUS))
                        .bg(p.surface).border_1().border_color(p.control_border()).text_size(px(12.)).child(break_long(&tip))))));
            }
            if is_open && !self.passive.get() { item = item.child(self.browser_site_menu(site, cx)); }
            badges = badges.child(item);
        }
        body.child(badges).into_any_element()
    }

    fn browser_site_menu(&self, site: &SiteView, cx: &mut Context<Self>) -> Div {
        let p = Palette::new(self.projection.night); let l = self.projection.language;
        let material = tokens::NeutralMaterial::new(p.night);
        let domain = site.site.clone(); let grant = site.grant_id.clone();
        let report = session_diagnostic(site, l); let copy_report = report.clone();
        let mut panel = div().w(px(280.)).max_w_full().p(px(4.)).rounded(px(tokens::MENU_RADIUS)).bg(material.menu_fill())
            .border_1().border_color(material.control_edge()).shadow(material.menu_shadow()).occlude().flex().flex_col().gap(px(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                let menu_has_focus = ["browser-site-remove", "browser-site-diagnostics", "browser-copy-diagnostic"].iter()
                    .any(|id| this.control_focus.borrow().get(*id).is_some_and(|focus| focus.is_focused(window)));
                this.browser_ui.clear_menu();
                if menu_has_focus { window.focus(&this.focus, cx); }
                cx.notify();
            }))
            .child(self.button("browser-site-remove", div().flex().items_center().gap(px(7.)).child(svg().path("icons/trash.svg").size(px(14.))).child(l.text("移除", "Remove")), true, ButtonStyle::Menu, cx, move |this, window, cx| {
                if this.projection.preview {
                    if let Some(snapshot) = this.projection.queue.as_mut() { std::sync::Arc::make_mut(snapshot).browser_sessions.sites.retain(|s| s.grant_id != grant); }
                } else { this.session_command(ameow_next::download::queue::QueueCommand::RemoveBrowserSession { site: domain.clone(), grant_id: grant.clone() }, cx); }
                this.browser_ui.selected = None; this.browser_ui.details = false; window.focus(&this.focus, cx); cx.notify();
            }))
            .child(self.button("browser-site-diagnostics", div().flex().items_center().gap(px(7.)).child(svg().path("icons/file-text.svg").size(px(14.))).child(l.text("诊断", "Diagnostics")), true, ButtonStyle::Menu, cx, |this, _, cx| { this.browser_ui.details = !this.browser_ui.details; cx.notify(); }));
        if self.browser_ui.details {
            let copied = self.copy_feedback.contains_key("browser-diagnostic") && !self.browser_ui.copy_error;
            panel = panel.child(div().p(px(8.)).rounded(px(tokens::FIELD_RADIUS)).bg(p.badge.opacity(0.55)).flex().items_start().gap(px(8.))
                .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).child(break_long(&report)))
                .child(self.icon_button("browser-copy-diagnostic", if copied { "icons/check.svg" } else { "icons/copy.svg" },
                    if copied { l.text("已复制", "Copied") } else { l.text("复制诊断报告", "Copy diagnostic report") }, true, cx, move |this, window, cx| {
                    let result = if this.projection.preview { Ok(()) } else { crate::tray::copy_text(hwnd(window), &copy_report) };
                    this.browser_ui.copy_error = result.is_err();
                    if result.is_ok() { this.reset_copy_feedback_later("browser-diagnostic", cx); } cx.notify();
                })));
            if self.browser_ui.copy_error { panel = panel.child(inline_notice(p, l.text("复制失败，请重试。", "Copy failed. Try again."), true)); }
        }
        div().absolute().left_0().top(px(82.)).child(deferred(anchored().anchor(gpui::Anchor::TopLeft)
            .snap_to_window_with_margin(Edges::all(px(12.))).child(panel)))
    }

}

fn break_long(text: &str) -> String {
    let mut result = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && i % 24 == 0 { result.push('\u{200b}'); }
        result.push(c);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn known_session_brands_and_fallback_resolve_to_embedded_assets() {
        use gpui::AssetSource as _;
        let assets = crate::Assets;
        for (domain, expected) in [
            ("bilibili.com", "brands/bilibili.svg"),
            ("youtube.com", "brands/youtube.svg"), ("youtu.be", "brands/youtube.svg"),
            ("bsky.app", "brands/bluesky.svg"), ("imgur.com", "brands/imgur.svg"),
            ("x.com", "brands/x.svg"), ("twitter.com", "brands/x.svg"),
            ("vimeo.com", "brands/vimeo.svg"), ("xiaohongshu.com", "brands/xiaohongshu.svg"),
            ("douyin.com", "brands/tiktok.svg"),
            ("example.com", "icons/info.svg"),
        ] {
            let (_, path) = brand(domain);
            assert_eq!(path, expected);
            assert!(!assets.load(path).unwrap().unwrap().is_empty());
            assert!(assets.list(path).unwrap().iter().any(|asset| asset.to_string() == path));
        }
        assert_eq!(brand("example.com").0, "example.com");
        assert_eq!(brand("douyin.com").0, "抖音");
    }
    #[::core::prelude::v1::test]
    fn dismissing_menu_clears_pending_focus_and_diagnostic() {
        let mut ui = BrowserUi::default();
        ui.selected = Some("grant".into()); ui.details = true; ui.menu_focus_pending = true;
        ui.clear_menu();
        assert!(!ui.has_selected());
        assert!(!ui.details && !ui.menu_focus_pending);
    }
    #[::core::prelude::v1::test]
    fn failed_and_empty_snapshots_are_distinct() {
        let mut site = SiteView { site: "example.com".into(), source_id: "源".into(), source_name: "Unknown".into(), grant_id: "x".into(), synced_at: 1, cookie_count: 0, skipped_partitioned: 2, last_result: None };
        assert_eq!(short_status(&site, Language::Chinese), "已授权；没有可用会话");
        site.last_result = Some(ameow_next::browser_sessions::SyncResult { at: 2, error: None });
        assert_eq!(short_status(&site, Language::Chinese), "已授权；没有可用会话");
        site.last_result = Some(ameow_next::browser_sessions::SyncResult { at: 3, error: Some(SyncError::Bridge) });
        assert_eq!(short_status(&site, Language::Chinese), "已授权；最近同步未完成");
        site.last_result = None;
        site.cookie_count = 3;
        assert_eq!(short_status(&site, Language::Chinese), "已授权；同步结果未知");
        site.last_result = Some(ameow_next::browser_sessions::SyncResult { at: 2, error: Some(SyncError::Bridge) });
        assert_eq!(short_status(&site, Language::Chinese), "已授权；最近同步未完成");
        assert_eq!(site.synced_at, 1);
        assert_eq!(break_long("源"), "源");
        let report = session_diagnostic(&site, Language::English);
        assert!(report.contains("example.com"));
        assert!(report.contains("Failed"));
        assert!(report.contains("Bridge"));
        assert!(report.contains(&ameow_next::browser_sessions::utc_timestamp(2)));
        assert!(report.contains(&site.source_id));
        assert!(!report.contains(&site.source_name));
    }
}
