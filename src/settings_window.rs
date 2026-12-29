//! Independent settings presentation. Writes go through the relevant command owner.
use crate::{
    Prototype,
    download_ui::SettingsStatus,
    login_startup::{self, StartupState},
    tokens::{self, Palette},
    ui_text::Language,
    ui_tooltip::TooltipExt as _,
};
use ameow_next::download::settings::{LanguagePreference, ThemePreference, TrayIconPreference};
use ameow_next::download::encoding::EncodingPreference;
use ameow_next::download::request::Quality;
use gpui::{prelude::*, *};
use gpui_component::Root;
#[cfg(target_os = "windows")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};
#[cfg(target_os = "windows")]
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};
#[path = "settings_browser_sessions.rs"]
mod browser_sessions_ui;
#[path = "settings_components.rs"]
mod components;
#[path = "settings_notices.rs"]
mod notices;
#[path = "settings_scroll.rs"]
mod scroll_motion;
#[path = "settings_shortcut.rs"]
mod shortcut_ui;
use shortcut_ui::{ShortcutTarget, ShortcutNotice};
#[path = "settings_appearance.rs"]
mod appearance;
#[path = "settings_desktop.rs"]
mod desktop;
#[path = "settings_maintenance.rs"]
mod maintenance;
#[path = "settings_preferences.rs"]
mod preference_pages;
use preference_pages::PreferenceKind;
#[path = "settings_capture.rs"]
mod capture_page_ui;
#[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
#[path = "settings_fixture.rs"]
mod fixture;
#[cfg(all(feature="app-update-fixture",any(feature="screen-tools-fixture",feature="notes-fixture"),debug_assertions))]
pub(crate) use fixture::corner_raster as fixture_corner_raster;
#[cfg(all(feature="app-update-fixture",any(feature="screen-tools-fixture",feature="notes-fixture"),debug_assertions))]
pub(crate) use fixture::appearance_raster as fixture_appearance_raster;
#[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
#[path = "settings_latency.rs"]
pub(crate) mod latency;

actions!(ameow_settings, [TabForward, TabBackward]);
#[path = "settings_icons.rs"]
mod icon_assets;
pub(super) use icon_assets::SettingsAssets;
struct SettingsKeyBindings;
impl Global for SettingsKeyBindings {}

fn error_text(p: Palette) -> Hsla {
    if p.night { p.red } else { rgb(0xb8323c).into() }
}
fn component_dot(p: Palette, label: &'static str, id: &'static str) -> AnyElement {
    div().id(id).size(px(6.)).flex_none().rounded_full().bg(p.orange)
        .aria_label(label).into_any_element()
}

fn inline_notice(p: Palette, message: impl Into<String>, danger: bool) -> Div {
    let color = if danger { error_text(p) } else { p.neutral };
    div().p(px(10.)).rounded(px(tokens::FIELD_RADIUS))
        .bg(if danger { p.red.opacity(if p.night { 0.12 } else { 0.07 }) } else { p.badge.opacity(0.55) })
        .flex().items_start().gap(px(8.))
        .child(svg().path(if danger { "icons/circle-alert.svg" } else { "icons/info.svg" })
            .size(px(14.)).mt(px(2.)).flex_none().text_color(color))
        .child(div().flex_1().min_w(px(0.)).text_size(px(12.)).line_height(px(18.))
            .text_color(color).child(message.into()))
}

fn focus_scroll_delta(viewport: Bounds<Pixels>, target: Bounds<Pixels>) -> Pixels {
    if target.top() < viewport.top() {
        viewport.top() - target.top()
    } else if target.bottom() > viewport.bottom() {
        viewport.bottom() - target.bottom()
    } else {
        px(0.)
    }
}

fn settings_message(language: Language, message: &str) -> String {
    let pair = match message {
        #[cfg(test)]
        "测试宿主禁用用户启动项操作" => Some((
            "测试宿主禁用用户启动项操作",
            "Startup changes are disabled in this test host.",
        )),
        "当前无法保存，若另一个设置正在保存，请稍后重试" => Some((
            "当前无法保存，若另一个设置正在保存，请稍后重试",
            "Cannot save now. If another setting is being saved, try again shortly.",
        )),
        "下载设置尚未就绪，请稍后重试" => Some((
            "下载设置尚未就绪，请稍后重试",
            "Download settings are not ready. Try again shortly.",
        )),
        "保存未受理，请稍后重试" => Some((
            "保存未受理，请稍后重试",
            "Save was not accepted. Try again.",
        )),
        "无法读取文件夹选择结果，请重试" => Some((
            "无法读取文件夹选择结果，请重试",
            "Cannot read the folder selection. Try again.",
        )),
        "请选择一个文件夹，目录未更改" => Some((
            "请选择一个文件夹，目录未更改",
            "Choose one folder; the folder is unchanged.",
        )),
        "无法打开文件夹，请检查目录后重试" => Some((
            "无法打开文件夹，请检查目录后重试",
            "Cannot open the folder. Check it and try again.",
        )),
        "已请求在资源管理器中打开" => Some((
            "已请求在资源管理器中打开",
            "Requested opening in File Explorer.",
        )),
        "完整路径已复制" => Some(("完整路径已复制", "Full path copied.")),
        "无法复制路径，请重试" => {
            Some(("无法复制路径，请重试", "Cannot copy the path. Try again."))
        }
        "当前目录已不存在或不是文件夹，请重新选择。" => Some((
            "当前目录已不存在或不是文件夹，请重新选择。",
            "The current folder no longer exists or is not a folder. Choose another.",
        )),
        "当前目录无法访问，请检查权限或重新选择。" => Some((
            "当前目录无法访问，请检查权限或重新选择。",
            "Cannot access the current folder. Check permissions or choose another.",
        )),
        _ => None,
    };
    pair.map_or_else(
        || language.message(message),
        |(zh, en)| language.text(zh, en).to_owned(),
    )
}

fn download_location_label(path: Option<&Path>, error: Option<&str>, l: Language) -> String {
    if let Some(path) = path {
        display_path(&path.to_string_lossy())
    } else if error.is_some() {
        l.text("暂时无法读取下载位置", "Download location unavailable").into()
    } else {
        l.text("正在读取…", "Loading…").into()
    }
}

#[derive(Clone)]
struct Projection {
    desktop: ameow_next::desktop_preferences::Preferences,
    desktop_error: Option<String>,
    desktop_writable: bool,
    notes_root: Option<PathBuf>,
    notes: Option<ameow_next::notes::preferences::Preferences>,
    notes_error: Option<String>,
    download: Option<ameow_next::download::settings::DownloadPreferences>,
    screen: Option<ameow_next::screen_tools::Preferences>,
    screen_notice: Option<String>,
    app_update: ameow_next::app_update::service::View,
    preview: bool,
    path: Option<PathBuf>,
    pending: bool,
    status: SettingsStatus,
    error: Option<String>,
    night: bool,
    reduced: bool,
    language: Language,
    preferences: Option<(ThemePreference, LanguagePreference, TrayIconPreference)>,
    cat_appearance: Option<ameow_next::cat_appearance::CatAppearance>,
    encoding: Option<EncodingPreference>,
    quality: Option<Quality>,
    shortcut: Option<ameow_next::shortcut::ShortcutPreference>,
    notes_shortcut: Option<ameow_next::shortcut::ShortcutPreference>,
    notes_shortcut_error: Option<String>,
    notes_shortcut_pending: bool,
    notes_enabled: bool,
    notes_notice:Option<String>,
    shortcut_error: Option<String>,
    shortcut_pending: bool,
    shortcut_failed_save: bool,
    queue: Option<std::sync::Arc<ameow_next::download::queue::QueueSnapshot>>,
    preparation_retry_available: bool,
    preparation_copy_pending: bool,
    preparation_status: Option<(String, bool)>,
    upstream: ameow_next::download::upstream::UpstreamChecker,
    preview_upstream: Option<ameow_next::download::upstream::UpstreamSnapshot>,
    upstream_available: bool,
    engine_command_pending: bool,
    engine_notice: Option<bool>,
    extension: ameow_next::browser_sessions::extension::Snapshot,
    extension_location: Option<(PathBuf, PathBuf)>,
    component_root: Option<PathBuf>,
    bridge_config_pending: bool,
    bridge_config_result: Option<Result<(), String>>,
}
impl Projection {
    fn from_main(main: &Prototype) -> Self {
        let ui = main.downloads.as_ref();
        let settings = ui.and_then(|ui| ui.settings());
        Self {
            desktop: main.desktop_preferences.clone(),
            desktop_error: main.desktop_preferences_error.clone(),
            desktop_writable: main.desktop_preferences_root.is_some(),
            notes_root: main.notes_store.as_ref().and_then(|store| store.root.parent()).map(Path::to_path_buf),
            notes: None, notes_error: None,
            download: settings.as_ref().map(|s| s.download),
            screen: main.screens.as_ref().and_then(|s| s.preferences.clone()),
            screen_notice: main.screen_shortcut_error().map(str::to_owned),
            app_update: ui.map(|u| u.updates.snapshot()).unwrap_or_default(),
            preview: main.preview.is_some(),
            path: settings.as_ref().map(|s| s.output_dir.clone()),
            pending: ui.is_some_and(|ui| ui.settings_pending),
            status: ui.map_or(SettingsStatus::Idle, |ui| ui.settings_status.clone()),
            error: ui.and_then(|ui| ui.startup_error.clone()),
            night: main.night,
            reduced: main.model.reduced,
            language: main.language,
            shortcut: settings.as_ref().map(|settings| settings.shortcut.clone()),
            notes_shortcut: settings.as_ref().map(|settings| settings.notes_shortcut.clone()),
            notes_shortcut_error: main.notes_shortcut.error.clone(),
            notes_shortcut_pending: main.notes_shortcut.is_pending(),
            notes_enabled: main.notes_enabled,
            notes_notice:main.notes_notice.clone(),
            encoding: settings.as_ref().map(|settings| settings.encoding),
            quality: settings.as_ref().map(|settings| settings.quality),
            shortcut_error: main.shortcut.error.clone(),
            shortcut_pending: main.shortcut.is_pending(),
            shortcut_failed_save: ui.is_some_and(|ui| ui.shortcut_save_failed()),
            preferences: settings.as_ref()
                .map(|s| (s.theme, s.language, s.tray_icon)),
            cat_appearance: settings.as_ref().map(|s| s.appearance()),
            queue: ui.and_then(|ui| ui.snapshot.clone()),
            preparation_retry_available: ui.is_some_and(|ui| ui.preparation_retry_available()),
            preparation_copy_pending: ui.is_some_and(|ui| ui.preparation_copy_pending),
            preparation_status: ui.and_then(|ui| ui.preparation_status_at(main.now())),
            upstream: ui.map(|ui| ui.upstream.clone()).unwrap_or_default(),
            preview_upstream: None,

            upstream_available: ui.is_some_and(|ui| ui.upstream_check_available()),
            engine_command_pending: ui.is_some_and(|ui| ui.engine_command_pending),
            engine_notice: ui.and_then(|ui| ui.engine_notice),
            extension: ui.map(|ui| ui.extension.clone()).unwrap_or_default(),
            extension_location: ui.and_then(|ui| ui.component_locations()),
            component_root: ui.and_then(|ui| ui.component_root()),
            bridge_config_pending: ui.is_some_and(|ui| ui.bridge_config_pending),
            bridge_config_result: ui.and_then(|ui| ui.bridge_config_result.clone()),
        }
    }
    fn upstream_snapshot(&self) -> ameow_next::download::upstream::UpstreamSnapshot {
        self.preview_upstream.clone().unwrap_or_else(|| self.upstream.snapshot())
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Shortcuts,
    Features,
    Download,
    Capture,
    Notes,
    UpdatesMaintenance,
}
impl Page {
    const ALL: [Self; 7] = [Self::General, Self::Shortcuts, Self::Features, Self::Download, Self::Capture, Self::Notes, Self::UpdatesMaintenance];
    fn id(self) -> &'static str {
        match self { Self::General => "nav-general", Self::Shortcuts => "nav-shortcuts", Self::Features => "nav-features", Self::Download => "nav-download", Self::Capture => "nav-capture", Self::Notes => "nav-notes", Self::UpdatesMaintenance => "nav-maintenance" }
    }
}
struct PreferenceSelect {
    kind: PreferenceKind, trigger: FocusHandle, menu: FocusHandle, open: bool, cursor: usize,
    trigger_focused: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonStyle {
    Standard,
    Quiet,
    Menu,
}
pub struct SettingsWindow {
    shortcut_target: ShortcutTarget,
    shortcut_reset_queue: Vec<ShortcutTarget>,
    shortcut_reset_waiting: Option<(ShortcutTarget, ameow_next::shortcut::ShortcutPreference)>,
    shortcut_recording: bool,
    shortcut_draft: Option<ameow_next::shortcut::ShortcutChord>,
    shortcut_notice: Option<ShortcutNotice>,
    _shortcut_subscriptions: Vec<Subscription>,
    main: WeakEntity<Prototype>,
    projection: Projection,
    _observer: Subscription,
    _browser_visibility: Subscription,
    _component_menu_blur: Subscription,
    focus: FocusHandle,
    component_menu_focus: FocusHandle,
    page: Page,
    scroll: ScrollHandle,
    overlay_scroll: ScrollHandle,
    wheel: scroll_motion::WheelState,
    control_focus: RefCell<HashMap<String, FocusHandle>>,
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    acceptance_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    acceptance_renders: u64,
    reveal_focus: Rc<Cell<bool>>,
    picker_pending: bool,
    open_pending: bool,
    notice: Option<(String, bool)>,
    health_path: Option<PathBuf>,
    health_generation: u64,
    health: Option<Result<(), String>>,
    startup: Option<Result<StartupState, String>>,
    startup_pending: bool,
    selects: Vec<PreferenceSelect>,
    _select_subscriptions: Vec<Subscription>,
    motion: crate::ui_motion::Motion,
    tooltips: crate::ui_tooltip::Host,
    shown_page: (Page, bool),
    previous_page: Option<(Page, bool)>,
    passive: Cell<bool>,
    _help_focus_subscriptions: Vec<Subscription>,
    preview_select: Option<PreferenceKind>,
    keyboard_focus: bool,
    component_menu_open: bool,
    component_downloader: ameow_next::download::contract::Downloader,
    components_seen: Vec<String>,
    components_visible: bool,
    extractor: components::ExtractorPanel,
    closed_for_reuse: bool,
    refresh_task: Option<Task<()>>,
    help_open: Option<&'static str>,
    upstream_feedback: [Option<(std::time::Instant, bool)>; 2],
    title_language: Language,
    update_notice_deadline: Option<std::time::Instant>,
    notices_open: bool,
    notices_focus: FocusHandle,
    notices_scroll: ListState,
    notices_copied: Option<bool>,
    copy_feedback: HashMap<&'static str, std::time::Instant>,
    browser_ui: browser_sessions_ui::BrowserUi,
    overlay: Option<maintenance::Overlay>,
    extension_tutorial: maintenance::ExtensionTutorial,
    rate_input: Entity<gpui_component::input::InputState>,
    rate_error: Option<String>,
    notes_data_pending: bool,
    notes_data_notice: Option<(String,bool)>,
    #[cfg(target_os="macos")]
    capture_permissions: (bool,bool),
    #[cfg(target_os="macos")]
    capture_permission_notice: Option<String>,
}
impl SettingsWindow {
    #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
    pub(super) fn acceptance_snapshot(&self, window: &Window, _: &App) -> serde_json::Value {
        serde_json::json!({
            "selects": self.selects.iter().map(|s| serde_json::json!({
                "id": s.kind.id(), "value": s.kind.selected(&self.projection),
                "ack": s.kind.selected(&self.projection), "open": s.open, "cursor": s.cursor,
                "presentation": if matches!(s.kind, PreferenceKind::Theme | PreferenceKind::TrayIcon) { "choices" } else { "menu" },
                "focused": if s.open { s.menu.is_focused(window) } else { s.trigger.is_focused(window) },
            })).collect::<Vec<_>>(),
            "disabled": self.projection.preferences.is_none() || self.projection.pending || self.picker_pending,
            "status": format!("{:?}", self.projection.status),
            "shortcut":self.projection.shortcut, "shortcut_error":self.projection.shortcut_error,
            "shortcut_recording":self.shortcut_recording, "shortcut_draft":self.shortcut_draft,
            "shortcut_notice":self.shortcut_notice,
            "shortcut_failed_save":self.projection.shortcut_failed_save,
            "shortcut_saving":self.projection.shortcut_pending,
            "desktop":self.projection.desktop,"cat_appearance":self.projection.cat_appearance,"desktop_writable":self.projection.desktop_writable,"desktop_error":self.projection.desktop_error,
            "download_preferences":self.projection.download,"notes_preferences":self.projection.notes,"notes_preferences_error":self.projection.notes_error,
            "notes_data_pending":self.notes_data_pending,"notes_data_notice":self.notes_data_notice,
            "screen_preferences":self.projection.screen,"shortcut_target":format!("{:?}",self.shortcut_target),
            "shortcut_saved":self.copy_feedback.contains_key("shortcut"),
            "shortcut_repair_focused":self.control_focus.borrow().get("shortcut-repair").is_some_and(|focus| focus.is_focused(window)),
            "page": self.page.id().trim_start_matches("nav-"),
            "browser_sessions": self.projection.queue.as_ref().map(|q| &q.browser_sessions),
            "controls": self.acceptance_bounds.borrow().iter().map(|(id, bounds)| serde_json::json!({
                "id": id, "bounds": [f32::from(bounds.origin.x), f32::from(bounds.origin.y), f32::from(bounds.size.width), f32::from(bounds.size.height)],
                "focused": self.control_focus.borrow().get(id).is_some_and(|focus| focus.is_focused(window)),
            })).collect::<Vec<_>>(),
            "appearance": { "theme": PreferenceKind::Theme.selected(&self.projection), "tray": PreferenceKind::TrayIcon.selected(&self.projection) },
            "scale_factor": window.scale_factor(),
            "scroll": self.wheel_snapshot(),
            "render_count": self.acceptance_renders,
            "modal_scroll": {"offset_y":f32::from(self.overlay_scroll.offset().y),"viewport":[f32::from(self.overlay_scroll.bounds().origin.x),f32::from(self.overlay_scroll.bounds().origin.y),f32::from(self.overlay_scroll.bounds().size.width),f32::from(self.overlay_scroll.bounds().size.height)]},
            "window_visible": window.is_visible(), "window_active":window.is_window_active(), "refresh_running": self.refresh_task.is_some(),
        })
    }
    fn new(
        main: Entity<Prototype>,
        projection: Projection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("constructor-enter");
        let shortcut_owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            let _ = shortcut_owner.update(cx, |this, cx| {
                #[cfg(windows)]
                this.close_settings(_window, cx);
                #[cfg(not(windows))]
                this.finish_shortcut(cx);
            });
            !cfg!(windows)
        });
        if !cx.has_global::<SettingsKeyBindings>() {
            cx.bind_keys([
                KeyBinding::new("tab", TabForward, Some("AmeowSettings")),
                KeyBinding::new("shift-tab", TabBackward, Some("AmeowSettings")),
            ]);
            cx.set_global(SettingsKeyBindings);
        }
        #[cfg(target_os = "windows")]
        crate::brand_icons::set_window(hwnd(window));
        let browser_visibility = cx.observe_window_visibility(window, |this, visibility, _window, cx| {
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            fixture::close_trace(if visibility.is_visible() {"visibility-visible"} else {"visibility-hidden"},_window);
            this.components_visible = visibility.is_visible();
            this.extractor.refresh = true;
            if this.components_visible { this.start_refresh_timer(cx); }
            else { this.refresh_task = None; this.wheel.clear(); }
            this.mark_components_seen(cx);
            cx.notify();
        });
        let observer = cx.observe(&main, |this, main, cx| {
            if this.projection.preview || (!this.components_visible && this.shortcut_reset_waiting.is_none() && this.shortcut_reset_queue.is_empty()) { return; }
            let mut next = Projection::from_main(main.read(cx));
            next.notes = this.projection.notes.clone(); next.notes_error = this.projection.notes_error.clone();
            let update_scheduled = next.app_update.update.phase == ameow_next::app_update::Phase::WaitingForTasks
                && this.projection.app_update.update.phase != ameow_next::app_update::Phase::WaitingForTasks;
            if next.path != this.projection.path || next.status != this.projection.status {
                this.notice = None;
            }
            let shortcut_saved = !next.shortcut_pending && next.shortcut_error.is_none()
                && (this.projection.shortcut_pending || (next.shortcut != this.projection.shortcut && matches!(next.status, SettingsStatus::Saved)));
            let notes_shortcut_saved = !next.notes_shortcut_pending && next.notes_shortcut_error.is_none() && this.projection.notes_shortcut_pending;
            this.projection = next;
            this.advance_shortcut_defaults(cx);
            this.mark_components_seen(cx);
            if shortcut_saved { this.reset_copy_feedback_later("shortcut", cx); }
            if notes_shortcut_saved { this.reset_copy_feedback_later("notes-shortcut", cx); }
            if update_scheduled { this.show_update_notice(cx); }
            this.refresh_health(false, cx);
            cx.notify();
        });
        let focus = cx.focus_handle();
        let component_menu_focus = cx.focus_handle();
        let component_menu_blur = cx.on_focus_out(&component_menu_focus, window, |this, _, _, cx| {
            if this.component_menu_open {
                this.component_menu_open = false;
                cx.notify();
            }
        });
        window.focus(&focus, cx);
        let mut select_subscriptions = Vec::new();
        let selects = PreferenceKind::ALL.into_iter().enumerate().map(|(index, kind)| {
            let trigger = cx.focus_handle().tab_index(0).tab_stop(true);
            let menu = cx.focus_handle();
            select_subscriptions.push(cx.on_focus_out(&menu, window, move |this, _, _, cx| {
                if this.selects[index].open { this.selects[index].open = false; cx.notify(); }
            }));
            PreferenceSelect { kind, trigger, menu, trigger_focused: false, open: false, cursor: kind.selected(&projection).unwrap_or(0) }
        }).collect();
        let mut control_focus = HashMap::new();
        let mut shortcut_subscriptions = Vec::new();
        for target in ShortcutTarget::ALL {
            let recorder = cx.focus_handle().tab_index(0).tab_stop(true);
            shortcut_subscriptions.push(cx.on_focus_out(&recorder, window, |this, _, _, cx| this.finish_shortcut(cx)));
            control_focus.insert(target.record_id().to_owned(), recorder);
        }
        shortcut_subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() { this.finish_shortcut(cx); }
            #[cfg(target_os="macos")]
            if window.is_window_active() {this.refresh_capture_permissions();cx.notify();}
        }));
        shortcut_subscriptions.push(cx.on_release(|this, cx| {
            let _ = this.main.update(cx, |main, cx| { main.screen_end_shortcut(cx); main.resume_shortcuts(); cx.notify(); });
        }));
        let mut help_focus_subscriptions = Vec::new();
        for id in ["download-read-help", "encoding-help", "reduced-motion-help", "update-automatic-help", "update-notifications-help", "concurrent-downloads-help", "connections-per-task-help", "download-rate-help", "notes-capture-help"] {
            let focus = cx.focus_handle().tab_index(0).tab_stop(true);
            help_focus_subscriptions.push(cx.on_focus_in(&focus, window, move |this, _, cx| {
                if this.keyboard_focus { this.help_open = Some(id); cx.notify(); }
            }));
            help_focus_subscriptions.push(cx.on_focus_out(&focus, window, move |this, _, _, cx| {
                if this.help_open == Some(id) { this.help_open = None; cx.notify(); }
            }));
            control_focus.insert(id.to_owned(), focus);
        }
        let mut this = Self {
            shortcut_target: ShortcutTarget::Summon,
            shortcut_reset_queue: Vec::new(),
            shortcut_reset_waiting: None,
            shortcut_recording: false, shortcut_draft: None, shortcut_notice: None,
            _shortcut_subscriptions: shortcut_subscriptions,
            title_language: projection.language,
            main: main.downgrade(),
            projection,
            _observer: observer,
            _browser_visibility: browser_visibility,
            _component_menu_blur: component_menu_blur,
            focus,
            component_menu_focus,
            page: Page::General,
            scroll: ScrollHandle::new(),
            overlay_scroll: ScrollHandle::new(),
            wheel: scroll_motion::WheelState::default(),
            control_focus: RefCell::new(control_focus),
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            acceptance_bounds: Rc::new(RefCell::new(HashMap::new())),
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            acceptance_renders: 0,
            reveal_focus: Rc::new(Cell::new(false)),
            picker_pending: false,
            open_pending: false,
            notice: None,
            health_path: None,
            health_generation: 0,
            health: None,
            startup: None,
            startup_pending: false,
            selects,
            _select_subscriptions: select_subscriptions,
            motion: crate::ui_motion::Motion::default(),
            tooltips: crate::ui_tooltip::Host::new(cx),
            shown_page: (Page::General, false), previous_page: None, passive: Cell::new(false),
            _help_focus_subscriptions: help_focus_subscriptions,
            preview_select: None,
            keyboard_focus: false,
            component_menu_open: false,
            component_downloader: Default::default(),
            components_seen: Vec::new(),
            components_visible: false,
            extractor: Default::default(),
            closed_for_reuse: false,
            refresh_task: None,
            help_open: None,
            upstream_feedback: [None; 2],
            update_notice_deadline: None,
            notices_open: false,
            notices_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            notices_scroll: ListState::new(ameow_next::third_party_notices::TEXT.lines().count(), ListAlignment::Top, px(100.)),
            notices_copied: None,
            copy_feedback: HashMap::new(),
            browser_ui: browser_sessions_ui::BrowserUi::default(),
            overlay: None,
            extension_tutorial: maintenance::ExtensionTutorial::default(),
            rate_input: cx.new(|cx| gpui_component::input::InputState::new(window,cx)),
            rate_error: None,
            notes_data_pending: false,
            notes_data_notice: None,
            #[cfg(target_os="macos")]
            capture_permissions: ameow_next::screen_capture::permissions(),
            #[cfg(target_os="macos")]
            capture_permission_notice: None,
        };
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("preferences-read-begin");
        this.reload_notes_preferences();
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("preferences-read-end");
        this.refresh_health(true, cx);
        this.refresh_startup(None, cx);
        this
    }
    fn start_refresh_timer(&mut self, cx: &mut Context<Self>) {
        if self.refresh_task.is_some() || self.projection.preview { return; }
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let mut ticks = 0;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                ticks += 1;
                if this
                    .update(cx, |this, cx| {
                        if this.projection.preview { return; }
                        if ticks % 10 == 0 {
                            this.refresh_startup(None, cx);
                        }
                        this.advance_shortcut_defaults(cx);
                        if this.components_unread() { cx.notify(); }
                        if this.page == Page::UpdatesMaintenance {
                            if let Ok(next) =
                                this.main.update(cx, |main, _| Projection::from_main(main))
                            {
                                this.projection = next;
                            }
                            this.mark_components_seen(cx);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wheel.clear();
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        fixture::close_trace("close-enter",window);
        self.finish_shortcut(cx);
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        fixture::close_trace("shortcut-finished",window);
        if matches!(self.shortcut_notice, Some(ShortcutNotice::Entry(_))) { self.shortcut_notice = None; }
        #[cfg(windows)]
        {
            if self.projection.preview { window.remove_window(); return; }
            self.closed_for_reuse = true;
            self.show_page(Page::General, cx);
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            fixture::close_trace("page-reset",window);
            self.refresh_task = None;
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            fixture::close_trace("resources-released",window);
            self.components_visible = false;
            self.motion = crate::ui_motion::Motion::default();
            self.shown_page = (Page::General, false);
            self.previous_page = None;
            let target = hwnd(window);
            cx.defer(move |_| unsafe {
                #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
                if let Some(root)=std::env::var_os("AMEOW_SETTINGS_CLOSE_TRACE") {let _=std::fs::write(PathBuf::from(root).join("hide-enter"),b"entered");}
                let _ = ShowWindow(target, SW_HIDE);
                #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
                if let Some(root)=std::env::var_os("AMEOW_SETTINGS_CLOSE_TRACE") {let _=std::fs::write(PathBuf::from(root).join("hide-return"),b"returned");}
            });
        }
        #[cfg(not(windows))]
        window.remove_window();
    }
    fn refresh_startup(&mut self, change: Option<bool>, cx: &mut Context<Self>) {
        // The ignored native acceptance host must never touch user startup registration.
        #[cfg(test)]
        if std::env::var_os("AMEOW_NATIVE_ACCEPTANCE_DIR").is_some() {
            self.startup = Some(Err("测试宿主禁用用户启动项操作".into()));
            return;
        }
        if self.projection.preview {
            if let Some(on) = change { self.startup = Some(Ok(if on { StartupState::Enabled } else { StartupState::Disabled })); cx.notify(); }
            return;
        }
        if self.startup_pending {
            return;
        }
        self.startup_pending = true;
        let task = cx.background_executor().spawn(async move {
            match change {
                Some(enabled) => login_startup::set_enabled(enabled),
                None => login_startup::read(),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.startup_pending = false;
                this.startup = Some(result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn save_preferences(
        &mut self,
        theme: ThemePreference,
        language: LanguagePreference,
        cx: &mut Context<Self>,
    ) {
        if self.projection.preview { return; }
        if self.projection.pending || self.picker_pending || self.projection.preferences.is_none() {
            return;
        }
        self.notice = None;
        let admitted = self
            .main
            .update(cx, |main, cx| {
                let now = main.now();
                let admitted = main
                    .downloads
                    .as_mut()
                    .is_some_and(|ui| ui.request_preferences(theme, language, now));
                cx.notify();
                admitted
            })
            .unwrap_or(false);
        if !admitted {
            self.notice = Some((
                "当前无法保存，若另一个设置正在保存，请稍后重试".into(),
                true,
            ));
        }
        cx.notify();
    }
    fn notice_bar(&self, id: &str, current: Option<(String, bool)>) -> Div {
        let p = Palette::new(self.projection.night);
        let mut slot = div();
        if let Some((text, danger, presence)) = self.motion.notice(id, current) {
            slot = slot.child(self.motion.reveal(id, presence,
                div().pt(px(12.)).child(inline_notice(p, text, danger))));
        }
        slot
    }
    fn help_button(&self, id: &'static str, label: &'static str, text: String, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let (container, focus) = self.control_container(id, true, cx);
        let tooltip = text.clone();
        let open = !self.passive.get() && self.help_open == Some(id);
        container.relative().flex_none()
            .child(gpui_base::Button::new(id).disabled(self.passive.get()).track_focus(&focus).accessibility_label(label)
                .size(px(tokens::SMALL_ICON_BUTTON_SIZE)).flex().items_center().justify_center().rounded(px(4.))
                .border_1().border_color(transparent_black())
                .when(open, |s| s.bg(p.badge))
                .when(!self.passive.get(), |s| s.cursor_pointer()
                    .hover(move |s| tokens::icon_hover(s, p)).active(move |s| s.bg(p.border))
                    .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue))))
                .when(!open, |s| s.tooltip_above(&self.tooltips, move |_, cx| cx.new(|_| HelpTooltip {
                    text: tooltip.clone(), night: p.night,
                }).into()))
                .child(svg().path("icons/info.svg").size(px(tokens::ICON_SIZE)).text_color(p.neutral))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.help_open = if open { None } else { Some(id) };
                    cx.notify();
                })))
            .when(self.motion.presence(format!("help:{id}"), open).visible(), |s| s.child(self.help_panel(id, text, cx)))
            .into_any_element()
    }
    fn help_panel(&self, id: &str, text: String, cx: &mut Context<Self>) -> Div {
        let presence = self.motion.presence(format!("help:{id}"), !self.passive.get() && self.help_open == Some(id));
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let panel = div().relative().top(px(if self.projection.reduced { 0. } else { presence.travel(-4.) })).opacity(presence.alpha)
            .w(px(252.)).p(px(10.)).rounded(px(tokens::MENU_RADIUS)).bg(material.menu_fill())
            .border_1().border_color(material.control_edge()).occlude()
            .text_color(p.primary_text()).text_size(px(12.)).line_height(px(18.))
            .child(text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.help_open = None; this.update_notice_deadline = None; cx.notify();
            }));
        div().absolute().left_0().top(px(28.))
            .child(deferred(anchored().anchor(gpui::Anchor::TopLeft)
                .snap_to_window_with_margin(Edges::all(px(12.))).child(panel)))
    }
    fn show_update_notice(&mut self, cx: &mut Context<Self>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        self.update_notice_deadline = Some(deadline);
        self.help_open = Some("update-restart-notice");
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                if this.update_notice_deadline == Some(deadline) {
                    this.update_notice_deadline = None;
                    if this.help_open == Some("update-restart-notice") { this.help_open = None; }
                    cx.notify();
                }
            });
        }).detach();
        cx.notify();
    }
    fn general_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let prefs = self.projection.preferences;
        let enabled = prefs.is_some() && !self.projection.pending && !self.picker_pending;
        let on = matches!(self.startup, Some(Ok(StartupState::Enabled)));
        let switch_enabled = !self.startup_pending && self.startup.is_some() && !self.passive.get();
        let thumb = self.motion.value("switch:startup", if on { 1. } else { 0. });
        let switch = self.focusable_control("startup-switch", switch_enabled, cx)
            .w(px(40.))
            .h(px(32.))
            .rounded(px(tokens::FIELD_RADIUS))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_end()
            .child(div().relative().w(px(32.)).h(px(18.)).rounded(px(9.)).bg(p.control_border())
                .child(div().absolute().inset_0().rounded_full().bg(p.blue.opacity(thumb)))
                .child(div().absolute().left(px(3. + 14. * thumb)).top(px(3.)).size(px(12.)).rounded_full().bg(rgb(if p.night { 0xe7ebf1 } else { 0xffffff }))))
            .opacity(if switch_enabled { 1. } else { 0.45 })
            .when(switch_enabled, |s| {
                s.cursor_pointer()
                    .when(self.keyboard_focus, |s| {
                        s.focus(move |s| s.border_color(p.blue))
                    })
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.refresh_startup(Some(!on), cx)),
                    )
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.refresh_startup(Some(!on), cx);
                            cx.stop_propagation();
                        }
                    }))
            });
        #[cfg(target_os = "macos")]
        let switch = div().flex().items_center().gap(px(8.))
            .when(matches!(self.startup, Some(Ok(StartupState::RequiresApproval))), |control| {
                control.child(self.button(
                    "startup-unregister",
                    l.text("撤销注册", "Unregister"),
                    !self.startup_pending,
                    ButtonStyle::Quiet,
                    cx,
                    |this, _, cx| this.refresh_startup(Some(false), cx),
                ))
            })
            .child(switch);
        let row = |label: &'static str, control: AnyElement| {
            div()
                .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(div().flex_none().text_size(px(13.)).child(label))
                .child(control)
        };
        let startup_status = match &self.startup {
            #[cfg(target_os = "macos")]
            Some(Ok(StartupState::RequiresApproval)) => Some((
                l.text(
                    "尚未获准开机启动。请在系统设置的“登录项”中批准，或撤销注册。",
                    "Login startup is not approved. Approve it in System Settings > Login Items, or unregister.",
                ).to_owned(),
                true,
            )),
            #[cfg(target_os = "macos")]
            Some(Ok(StartupState::Stale)) => Some((
                l.text(
                    "系统尚未找到有效登录项，开启可注册或修复。",
                    "No valid login item was found; turn on to register or repair it.",
                ).to_owned(),
                true,
            )),
            #[cfg(target_os = "windows")]
            Some(Ok(StartupState::Stale)) => Some((
                l.text(
                    "启动项指向旧位置，开启可修复。",
                    "Startup entry points to an old location; turn on to repair.",
                )
                .to_owned(),
                true,
            )),
            Some(Err(error)) => Some((
                format!(
                    "{}{}",
                    l.text(
                        "无法读取或更改启动项：",
                        "Cannot read or change startup entry: "
                    ),
                    settings_message(l, error)
                ),
                true,
            )),
            _ => None,
        };
        let group = div().flex().flex_col()
            .child(self.group_heading(l.text("使用习惯", "Behavior")))
            .child(div().child(row(l.text("开机启动", "Launch at login"), switch.into_any_element()))
                .child(self.notice_bar("startup", startup_status)))
            .child(self.reduced_motion_row(cx))
            .child(self.group_separator())
            .child(self.group_heading(l.text("外观", "Appearance")))
            .child(row(l.text("主题", "Theme"), self.appearance_choices(PreferenceKind::Theme, enabled, cx)))
            .child(self.appearance_choices(PreferenceKind::TrayIcon, enabled, cx))
            .child(self.group_separator())
            .child(row(l.text("语言", "Language"), self.preference_select(1, l.text("语言", "Language"), enabled, cx)));
        let status = if let Some((message, danger)) = &self.notice {
            Some((settings_message(l, message), *danger))
        } else if let Some(error) = &self.projection.error {
            Some((
                format!(
                    "{}{}",
                    l.text("无法读取设置：", "Cannot load settings: "),
                    settings_message(l, error)
                ),
                true,
            ))
        } else {
            match &self.projection.status {
                SettingsStatus::Failed(message) if !self.projection.shortcut_failed_save => Some((settings_message(l, message), true)),
                _ => None,
            }
        };
        div()
            .flex()
            .flex_col()
            .child(self.notice_bar("desktop-read-error",self.projection.desktop_error.clone().map(|error|(error,true))))
            .child(group)
            .child(self.notice_bar("general_page", status))
            .into_any_element()
    }
    fn preference_available(&self, kind: PreferenceKind) -> bool {
        !self.passive.get() && !self.picker_pending && !kind.blocked_by_save(self.projection.pending)
            && kind.selected(&self.projection).is_some()
    }
    fn set_preference_open(&mut self, index: usize, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(select) = self.selects.get(index) else { return; };
        if open && !self.preference_available(select.kind) { return; }
        for (other, select) in self.selects.iter_mut().enumerate() {
            if other != index { select.open = false; }
        }
        let select = &mut self.selects[index];
        if open && !select.open { select.cursor = select.kind.selected(&self.projection).unwrap_or(0); }
        select.open = open;
        window.focus(if open { &select.menu } else { &select.trigger }, cx);
        cx.notify();
    }
    fn confirm_preference(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selects[index].open { return; }
        let select = &self.selects[index];
        let (kind, cursor) = (select.kind, select.cursor);
        self.set_preference_open(index, false, window, cx);
        if !self.preference_available(kind) { return; }
        if matches!(kind, PreferenceKind::RateLimit) && cursor == 5 { self.open_rate_limit(window,cx); return; }
        self.select_option(kind, cursor, cx);
        // Base Select focuses its content after Confirm; restore the trigger after that dispatch.
        let trigger = self.selects[index].trigger.clone();
        let menu = self.selects[index].menu.clone();
        window.on_next_frame(move |window, cx| {
            if menu.is_focused(window) { window.focus(&trigger, cx); }
        });
    }
    fn preference_select(&self, index: usize, label: &'static str, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let select = &self.selects[index];
        let enabled = enabled && self.preference_available(select.kind);
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let mut labels = select.kind.labels(self.projection.language);
        if matches!(select.kind, PreferenceKind::RecordingFps | PreferenceKind::RecordingCountdown)
            && select.kind.selected(&self.projection) != Some(3) { labels.pop(); }
        let option_count = labels.len();
        let selected = select.kind.selected(&self.projection);
        let value_label = select.kind.value_label(&self.projection);
        let id = select.kind.id();
        let open = select.open && enabled;
        let presence = self.motion.presence(format!("select:{id}"), open);
        let cursor_y = self.motion.value(format!("select-cursor:{id}"), select.cursor as f32 * 31.);
        self.control_focus.borrow_mut().insert(id.to_owned(), select.trigger.clone());
        let (container, _) = self.control_container(id, enabled, cx);
        let owner = cx.entity(); let confirm = owner.clone();
        let trigger_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let measured_trigger = trigger_bounds.clone();
        let trigger = div().id(("preference-trigger", index)).h(px(32.)).w_full().px(px(10.)).rounded(px(tokens::FIELD_RADIUS))
            .border_1().border_color(if enabled && self.keyboard_focus && (open || select.trigger_focused) { p.blue } else { material.control_edge() })
            .bg(if open { p.badge } else { material.control_fill() })
            .flex().items_center().justify_between().gap(px(8.)).text_size(px(12.))
            .text_color(if enabled { p.primary_text() } else { p.disabled_text() })
            .child(value_label.clone())
            .child(svg().path("icons/chevron-down.svg").size(px(12.)).text_color(p.neutral))
            .when(enabled, |s| s.cursor_pointer().hover(move |s| s.bg(p.badge)).active(move |s| s.bg(p.border))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.set_preference_open(index, !open, window, cx))));
        let mut root = gpui_base::Select::new(id).open(open).disabled(!enabled)
            .focus_handle(&select.trigger).content_focus_handle(&select.menu)
            .accessibility_label(label).accessibility_value(value_label.clone())
            .w_full().relative()
            .on_open_change(move |open, window, cx| owner.update(cx, |this, cx| this.set_preference_open(index, open, window, cx)))
            .on_confirm(move |window, cx| confirm.update(cx, |this, cx| this.confirm_preference(index, window, cx)))
            .child(div().on_children_prepainted(move |children, _, _| measured_trigger.set(children.first().copied())).child(trigger));
        if presence.visible() {
            let menu = div();
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            let menu = {
                let measured = self.acceptance_bounds.clone();
                menu.on_children_prepainted(move |children, _, _| {
                    let mut measured = measured.borrow_mut();
                    for (option, bounds) in children.into_iter().skip(1).enumerate() {
                        measured.insert(format!("{id}-option-{option}"), bounds);
                    }
                })
            };
            let mut menu = menu.id(("preference-popup", index)).relative().w(px(tokens::SETTINGS_CONTROL_WIDTH)).p(px(4.))
                .rounded(px(tokens::MENU_RADIUS)).border_1().border_color(material.control_edge()).bg(material.menu_fill()).occlude()
                .opacity(presence.alpha).top(px(if self.projection.reduced { 0. } else { presence.travel(-4.) }))
                .shadow(material.menu_shadow())
                .when(open, |s| s.track_focus(&select.menu))
                .role(Role::ListBox).aria_label(label)
                .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    // The trigger owns its toggle; dismissing here would reopen it on mouse-up.
                    if trigger_bounds.get().is_some_and(|bounds| bounds.contains(&event.position)) { return; }
                    if this.selects[index].open { this.set_preference_open(index, false, window, cx); }
                }))
                .on_action(cx.listener(move |this, _: &gpui_base::actions::SelectDown, _, cx| {
                    if this.selects[index].open { this.selects[index].cursor = (this.selects[index].cursor + 1) % option_count; cx.notify(); cx.stop_propagation(); }
                }))
                .on_action(cx.listener(move |this, _: &gpui_base::actions::SelectUp, _, cx| {
                    if this.selects[index].open { this.selects[index].cursor = (this.selects[index].cursor + option_count - 1) % option_count; cx.notify(); cx.stop_propagation(); }
                }))
                .child(div().absolute().left(px(4.)).right(px(4.)).top(px(4. + cursor_y)).h(px(31.)).rounded(px(tokens::MENU_ITEM_RADIUS)).bg(material.control_hover()));
            for (option, text) in labels.into_iter().enumerate() {
                let text = if option == 3 && matches!(select.kind, PreferenceKind::RecordingFps | PreferenceKind::RecordingCountdown) { value_label.clone() } else { text.to_owned() };
                let detail = select.kind.option_detail(option, self.projection.language);
                let accessible = detail.map_or_else(|| text.clone(), |detail| format!("{text}, {detail}"));
                menu = menu.child(div().id(("preference-option", option)).relative().h(px(31.)).px(px(9.)).rounded(px(tokens::MENU_ITEM_RADIUS))
                    .flex().items_center().justify_between().text_size(px(12.)).text_color(p.primary_text())
                    .role(Role::ListBoxOption).aria_label(accessible).aria_selected(selected == Some(option))
                    .when(open && select.cursor == option, |s| s.aria_active_descendant())
                    .child(text).child(div().flex().items_center().gap(px(6.))
                        .when_some(detail, |s, detail| s.child(div().text_size(px(10.)).text_color(p.neutral).child(detail)))
                        .child(div().size(px(12.)).when(selected == Some(option), |s| s.child(svg().path("icons/check.svg").size(px(12.)).text_color(p.neutral)))))
                    .when(open, |s| s.cursor_pointer().on_hover(cx.listener(move |this, inside, _, cx| {
                        if *inside { this.selects[index].cursor = option; cx.notify(); }
                    })).on_click(cx.listener(move |this, _, window, cx| {
                        if this.selects[index].open { this.selects[index].cursor = option; this.confirm_preference(index, window, cx); }
                    }))));
            }
            root = root.child(div().absolute().right_0().top(px(38.)).child(deferred(
                anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(Edges::all(px(12.))).child(menu))));
        }
        container.w(px(tokens::SETTINGS_CONTROL_WIDTH)).child(root).into_any_element()
    }
    fn select_option(&mut self, kind: PreferenceKind, index: usize, cx: &mut Context<Self>) {
        if index >= kind.labels(self.projection.language).len() || !self.preference_available(kind) { cx.notify(); return; }
        if self.select_additional_option(kind, index, cx) { return; }
        if matches!(kind, PreferenceKind::TrayIcon) {
            let next = ameow_next::cat_appearance::CatAppearance::ALL[index];
            if self.projection.preview {
                self.projection.cat_appearance = Some(next);
            } else if self.projection.cat_appearance != Some(next) && !self.projection.pending && !self.picker_pending {
                self.notice = None;
                let admitted = self.main.update(cx, |main, cx| {
                    let now = main.now();
                    let admitted = main.downloads.as_mut().is_some_and(|ui| ui.request_cat_appearance(next, now));
                    cx.notify();
                    admitted
                }).unwrap_or(false);
                if !admitted { self.notice = Some(("当前无法保存，若另一个设置正在保存，请稍后重试".into(), true)); }
            }
            cx.notify();
            return;
        }
        if matches!(kind, PreferenceKind::Quality) {
            let next = [Quality::Highest, Quality::Balanced, Quality::Saver][index];
            if self.projection.preview {
                self.projection.quality = Some(next);
            } else if self.projection.quality.is_some_and(|old| old != next) {
                let admitted = self.main.update(cx, |main, cx| {
                    let now = main.now();
                    let admitted = main.downloads.as_mut().is_some_and(|ui| ui.request_quality(next, now));
                    cx.notify();
                    admitted
                }).unwrap_or(false);
                if !admitted { self.notice = Some(("当前无法保存，若另一个设置正在保存，请稍后重试".into(), true)); }
            }
            cx.notify();
            return;
        }
        if matches!(kind, PreferenceKind::Encoding) {
            let next = [EncodingPreference::Auto, EncodingPreference::Hardware, EncodingPreference::Cpu][index];
            if self.projection.preview {
                self.projection.encoding = Some(next);
            } else if self.projection.encoding.is_some_and(|old| old != next) {
                let admitted = self.main.update(cx, |main, cx| {
                    let now = main.now();
                    let admitted = main.downloads.as_mut().is_some_and(|ui| ui.request_encoding(next, now));
                    cx.notify();
                    admitted
                }).unwrap_or(false);
                if !admitted { self.notice = Some(("当前无法保存，若另一个设置正在保存，请稍后重试".into(), true)); }
            }
            cx.notify();
            return;
        }
        if self.projection.preview {
            // Gallery mutates only its disposable projection, never settings or the OS.
            if let Some((theme, language, icon)) = self.projection.preferences {
                self.projection.preferences = Some(match kind {
                    PreferenceKind::Theme => ([ThemePreference::System, ThemePreference::Light, ThemePreference::Dark][index], language, icon),
                    PreferenceKind::Language => (theme, [LanguagePreference::System, LanguagePreference::Chinese, LanguagePreference::English][index], icon),
                    _ => unreachable!(),
                });
                match kind {
                    PreferenceKind::Theme if index != 0 => self.projection.night = index == 2,
                    PreferenceKind::Language if index != 0 => self.projection.language = if index == 2 { Language::English } else { Language::Chinese },
                    _ => {}
                }
            }
            cx.notify(); return;
        }
        if let Some((theme, language, _tray_icon)) = self.projection.preferences {
            if matches!(kind, PreferenceKind::Theme) {
                let next = [
                    ThemePreference::System,
                    ThemePreference::Light,
                    ThemePreference::Dark,
                ][index];
                if next != theme {
                    self.save_preferences(next, language, cx);
                    return;
                }
            } else if matches!(kind, PreferenceKind::Language) {
                let next = [
                    LanguagePreference::System,
                    LanguagePreference::Chinese,
                    LanguagePreference::English,
                ][index];
                if next != language {
                    self.save_preferences(theme, next, cx);
                    return;
                }

            }
        }
        cx.notify();
    }
    fn refresh_health(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.projection.preview { return; }
        let Some(path) = self.projection.path.clone() else {
            return;
        };
        if !force && self.health_path.as_ref() == Some(&path) {
            return;
        }
        self.health_path = Some(path.clone());
        self.health = None;
        self.health_generation += 1;
        let generation = self.health_generation;
        let task = cx
            .background_executor()
            .spawn(async move { directory_health(&path) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.health_generation == generation {
                    this.health = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.projection.preview { return; }
        if self.picker_pending || self.projection.pending || self.projection.path.is_none() {
            return;
        }
        self.picker_pending = true;
        self.notice = None;
        cx.notify();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                self.projection
                    .language
                    .text("选择下载文件夹", "Choose download folder")
                    .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let selection = match receiver.await {
                Ok(Ok(paths)) => normalize_selection(paths),
                Ok(Err(_)) | Err(_) => Err("无法读取文件夹选择结果，请重试".into()),
            };
            let _ = this.update(cx, |this, cx| {
                this.picker_pending = false;
                match selection {
                    Ok(Some(path)) => {
                        let admitted = this
                            .main
                            .update(cx, |main, cx| {
                                let now = main.now();
                                let admitted = main
                                    .downloads
                                    .as_mut()
                                    .is_some_and(|ui| ui.request_output_directory(path, now));
                                cx.notify();
                                admitted
                            })
                            .unwrap_or(false);
                        if !admitted {
                            this.notice = Some((
                                "当前无法保存，若另一个设置正在保存，请稍后重试".into(),
                                true,
                            ));
                        }
                    }
                    // GPUI Windows maps all native Show failures to None, so do not assert cancellation.
                    Ok(None) => this.notice = None,
                    Err(message) => this.notice = Some((message, true)),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn open_directory(&mut self, cx: &mut Context<Self>) {
        if self.projection.preview { return; }
        if self.projection.pending || self.open_pending || self.picker_pending {
            return;
        }
        let Some(path) = self.projection.path.clone() else {
            return;
        };
        self.open_pending = true;
        self.notice = None;
        let task = cx.background_executor().spawn(async move {
            directory_health(&path)?;
            ameow_next::file_manager::open_directory(&path)
                .map_err(|_| "无法打开文件夹，请检查目录后重试".to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.open_pending = false;
                this.notice = result.err().map(|message| (message, true));
                this.refresh_health(true, cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn move_focus(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard_focus = true;
        if self.overlay.is_some() { self.move_overlay_focus(backwards, window, cx); return; }
        if let Some(select) = self.selects.iter().find(|select| select.open) {
            let trigger = select.trigger.clone();
            for select in &mut self.selects { select.open = false; }
            window.focus(&trigger, cx);
            if backwards { window.focus_prev(cx); } else { window.focus_next(cx); }
        } else if self.component_menu_open {
            let actions: Vec<_> = self.component_menu_action_ids().iter()
                .filter_map(|id| self.control_focus.borrow().get(*id).cloned()).collect();
            let trigger = self.control_focus.borrow().get(self.component_trigger_id()).cloned();
            let stops: Vec<_> = trigger.iter().chain(actions.iter()).collect();
            let current = stops.iter().position(|f| f.is_focused(window)).unwrap_or(0);
            let next = if backwards { current.checked_sub(1) }
                else { (current + 1 < stops.len()).then_some(current + 1) };
            if let Some(next) = next {
                window.focus(stops[next], cx);
            } else {
                self.component_menu_open = false;
                if let Some(trigger) = &trigger { window.focus(trigger, cx); }
                // The closing deferred menu keeps its tab stops for this frame.
                for _ in 0..=actions.len() {
                    if backwards { window.focus_prev(cx); } else { window.focus_next(cx); }
                    if !actions.iter().any(|f| f.is_focused(window)) { break; }
                }
            }
        } else if backwards { window.focus_prev(cx); } else { window.focus_next(cx); }
        self.reveal_focus.set(true);
        cx.notify();
    }
    fn control_container(&self, id: &str, enabled: bool, cx: &mut Context<Self>) -> (Div, FocusHandle) {
        let id = id.to_owned();
        let focus = self.control_focus.borrow_mut().entry(id.clone())
            .or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true)).clone();
        let enabled = enabled && !self.passive.get();
        let tracked = focus.clone();
        let scroll = if self.overlay.is_some() { self.overlay_scroll.clone() } else { self.scroll.clone() };
        let reveal = self.reveal_focus.clone();
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        let measured = self.acceptance_bounds.clone();
        let container = div().on_children_prepainted(move |children, window, _| {
            #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
            if let Some(bounds) = children.iter().copied().reduce(|a, b| a.union(&b)) {
                measured.borrow_mut().insert(id.clone(), bounds);
            }
            // Reveal only on keyboard traversal, so wheel scrolling never fights the focused control.
            if !enabled || matches!(id.as_str(), "close-settings" | "close-settings-overlay") || !reveal.get() || !focus.is_focused(window) { return; }
            if let Some(bounds) = children.into_iter().reduce(|a, b| a.union(&b)) {
                let target = Bounds::new(bounds.origin - point(px(0.), px(8.)),
                    size(bounds.size.width, bounds.size.height + px(16.)));
                let delta = focus_scroll_delta(scroll.bounds(), target);
                if delta != px(0.) {
                    scroll.set_offset(scroll.offset() + point(px(0.), delta));
                    window.refresh();
                }
            }
        });
        (container, tracked)
    }
    fn focusable_control(&self, id: &'static str, enabled: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (container, focus) = self.control_container(id, enabled, cx);
        container.id(id).when(enabled, |s| s.track_focus(&focus))
    }
    fn button(
        &self,
        id: &'static str,
        label: impl IntoElement,
        enabled: bool,
        style: ButtonStyle,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let quiet = matches!(style, ButtonStyle::Quiet | ButtonStyle::Menu);
        let enabled = enabled && !self.passive.get();
        let (container, focus) = self.control_container(id, enabled, cx);
        let button = gpui_base::Button::new(id)
            .track_focus(&focus)
            .disabled(!enabled)
            .flex_none()
            .h(px(tokens::CONTROL_HEIGHT))
            .px(px(if style == ButtonStyle::Quiet {
                0.
            } else if quiet {
                8.
            } else {
                12.
            }))
            .flex()
            .items_center()
            .justify_center()
            .when(style == ButtonStyle::Menu, |s| s.w_full().justify_start())
            .rounded(px(tokens::FIELD_RADIUS))
            .border_1()
            .border_color(if quiet {
                transparent_black()
            } else {
                material.control_edge()
            })
            .bg(if quiet {
                transparent_black()
            } else {
                material.control_fill()
            })
            .text_color(if enabled {
                p.primary_text()
            } else {
                p.disabled_text()
            })
            .text_size(px(12.))
            .line_height(px(tokens::CONTROL_LINE_HEIGHT))
            .child(label)
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(material.control_hover())).active(move |s| s.bg(material.well()))
                    .when(self.keyboard_focus, |s| {
                        s.focus(move |s| s.border_color(p.blue))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| action(this, window, cx)))
            });
        container.flex_none().child(button).into_any_element()
    }
    fn nav(&self, page: Page, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let selected = self.page == page;
        let icon = match page {
            Page::General => "icons/sliders-horizontal.svg",
            Page::Download => "icons/download.svg",
            Page::Shortcuts => "icons/keyboard.svg",
            Page::Features => "icons/layout-grid.svg",
            Page::Capture => "icons/tool-screenshot.svg",
            Page::Notes => "icons/tool-notes.svg",
            Page::UpdatesMaintenance => "icons/refresh-cw.svg",
        };
        let id = page.id();
        let (container, focus) = self.control_container(id, true, cx);
        container.child(div()
            .id(id).role(Role::Tab).aria_label(label).aria_selected(selected)
            .h(px(36.))
            .px(px(10.))
            .rounded(px(tokens::FIELD_RADIUS))
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(transparent_black())
            .text_color(if selected {
                p.primary_text()
            } else {
                p.neutral
            })
            .text_size(px(13.))
            .track_focus(&focus)
            .cursor_pointer()
            .border_1()
            .border_color(transparent_black())
            .when(self.keyboard_focus, |s| {
                s.focus(move |s| s.border_color(p.blue))
            })
            .when(!selected, |s| s.hover(move |s| s.bg(material.control_hover())).active(move |s| s.bg(material.well())))
            .child(svg().path(icon).size(px(15.)).flex_none()
                .text_color(if selected { p.primary_text() } else { p.neutral }))
            .whitespace_nowrap()
            .child(div().relative().child(label)
                .when(page == Page::UpdatesMaintenance && self.components_unread(), |s| s.child(div().absolute().right(px(-7.)).top(px(-1.)).child(component_dot(p, self.projection.language.text("有未查看的更新", "Unread update"), "component-navigation-unread")))))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let target = match event.keystroke.key.as_str() {
                    "enter" | "space" => Some(page),
                    "up" | "left" => Some(Page::ALL[(page as usize + Page::ALL.len() - 1) % Page::ALL.len()]),
                    "down" | "right" => Some(Page::ALL[(page as usize + 1) % Page::ALL.len()]),
                    "home" => Some(Page::General), "end" => Some(Page::UpdatesMaintenance), _ => None,
                };
                if let Some(page) = target {
                    for select in &mut this.selects { select.open = false; }
                    this.extractor.refresh = true;
                    this.page = page;
                    if page==Page::Notes {this.reload_notes_preferences();}
                    if let Some(focus) = this.control_focus.borrow().get(page.id()) { window.focus(focus, cx); }
                    if page == Page::UpdatesMaintenance { this.components_seen.clear(); this.mark_components_seen(cx); }
                    this.browser_ui.clear_menu();
                    this.finish_shortcut(cx);
                    this.notices_open = false;
                    this.component_menu_open = false;
                    this.help_open = None;
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                for select in &mut this.selects { select.open = false; }
                this.extractor.refresh = true;
                this.page = page;
                if page==Page::Notes {this.reload_notes_preferences();}
                if page == Page::UpdatesMaintenance { this.components_seen.clear(); this.mark_components_seen(cx); }
                this.browser_ui.clear_menu();
                this.finish_shortcut(cx);
                this.notices_open = false;
                this.component_menu_open = false;
                this.help_open = None;
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            })))
            .into_any_element()
    }
    fn reset_copy_feedback_later(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let started = std::time::Instant::now();
        self.copy_feedback.insert(id, started);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(crate::ui_motion::COPY_FEEDBACK_MS)).await;
            let _ = this.update(cx, |this, cx| {
                // A repeated copy starts a fresh hold; an older timer cannot clear it.
                if this.copy_feedback.get(id) != Some(&started) { return; }
                this.copy_feedback.remove(id);
                match id {
                    "path" if this.notice.as_ref().is_some_and(|(message, danger)| !danger && message == "完整路径已复制") => this.notice = None,
                    "notices" if this.notices_copied == Some(true) => this.notices_copied = None,
                    "component" if this.projection.preview && this.projection.preparation_status.as_ref()
                        .is_some_and(|(message, danger)| !danger && message == "已复制组件诊断") => this.projection.preparation_status = None,
                    _ => {},
                }
                cx.notify();
            });
        }).detach();
    }
    fn copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = &self.projection.path {
            let result = if self.projection.preview { Ok(()) }
                else { crate::tray::copy_text(hwnd(window), &display_path(&path.to_string_lossy())) };
            self.notice = Some(match result {
                Ok(()) => ("完整路径已复制".into(), false),
                Err(_) => ("无法复制路径，请重试".into(), true),
            });
            if result.is_ok() { self.reset_copy_feedback_later("path", cx); }
            cx.notify();
        }
    }
    fn download_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let l = self.projection.language;
        let enabled =
            self.projection.path.is_some() && !self.projection.pending && !self.picker_pending;
        let path = download_location_label(self.projection.path.as_deref(), self.projection.error.as_deref(), l);
        let read_error = self.projection.error.as_deref().filter(|_| self.projection.path.is_none());
        let copied = self.notice.as_ref().is_some_and(|(message, danger)| !danger && message == "完整路径已复制");
        let preview = path_preview(&path);
        let status = if let Some((message, danger)) = &self.notice {
            (!copied).then(|| (settings_message(l, message), *danger))
        } else if let Some(error) = &self.projection.error {
            read_error.is_none().then(|| (settings_message(l, error), true))
        } else {
            match &self.projection.status {
                SettingsStatus::Failed(message) => Some((settings_message(l, message), true)),
                _ => None,
            }
        };
        div()
            .flex()
            .flex_col()
            .child(self.group_heading(l.text("文件保存", "File saving")))
            .child(
                div()
                    .pb(px(4.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(13.))
                                    .child(l.text("素材保存目录", "Media folder")),
                            )
                            .child(self.icon_button(
                                "open-folder",
                                if self.open_pending { "icons/loader-circle.svg" } else { "icons/folder-open.svg" },
                                if self.open_pending {
                                    l.text("正在打开…", "Opening…")
                                } else {
                                    l.text("打开", "Open")
                                },
                                enabled && !self.open_pending, cx,
                                |this, _, cx| this.open_directory(cx),
                            ))
                            .child(self.button(
                                "choose-folder",
                                if self.picker_pending {
                                    l.text("正在选择…", "Choosing…")
                                } else {
                                    l.text("更改", "Change")
                                },
                                enabled,
                                ButtonStyle::Standard,
                                cx,
                                |this, _, cx| this.choose(cx),
                            )),
                    )
                    .child(
                        div().w_full().min_h(px(40.)).pl(px(11.)).pr(px(4.)).py(px(3.))
                            .rounded(px(tokens::THEME_CARD_RADIUS)).border_1().border_color(material.control_edge()).bg(material.well()).flex().items_center().gap(px(8.))
                            .flex_none().min_w(px(0.))
                            .when(read_error.is_some(), |s| s.child(svg().path("icons/circle-alert.svg")
                                .size(px(14.)).flex_none().text_color(error_text(p))))
                            .child(div().id("download-path-preview").flex_1().min_w(px(0.))
                                .text_size(px(12.)).font(tokens::ui_font())
                                .overflow_hidden().whitespace_nowrap()
                                .when(self.projection.path.is_some() && preview != path, |s| s.tooltip_above(&self.tooltips, {
                                    let full_path = path.clone();
                                    move |_, cx| cx.new(|_| ValueTooltip { path: full_path.clone(), night: p.night }).into()
                                }))
                                // Bound the preview before GPUI's early zero-width measure.
                                .child(preview))
                            .when(self.projection.path.is_some(), |s| s.child(self.icon_button(
                                "copy-folder", if copied { "icons/check.svg" } else { "icons/copy.svg" },
                                if copied { l.text("已复制", "Copied") } else { l.text("复制路径", "Copy path") },
                                true, cx,
                                |this, window, cx| this.copy_path(window, cx),
                            )))
                            .when_some(read_error, |s, error| s.child(self.help_button(
                                "download-read-help", l.text("读取失败详情", "Read error details"),
                                settings_message(l, error), cx))),
                    ),
            )
            .child(div().mt(px(12.)).min_h(px(tokens::SETTINGS_ROW_HEIGHT)).flex().items_center().justify_between().gap(px(12.))
                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).child(l.text("默认画质", "Default quality")))
                .child(self.preference_select(4, l.text("默认画质", "Default quality"), self.projection.quality.is_some() && !self.projection.pending && !self.picker_pending, cx)))
            .child(div().min_h(px(tokens::SETTINGS_ROW_HEIGHT)).flex().items_center().gap(px(12.))
                .child(div().flex_1().flex().items_center().gap(px(6.)).text_size(px(13.))
                    .child(l.text("视频编码", "Video encoding"))
                    .child(self.help_button("encoding-help", l.text("视频编码说明", "Video encoding help"),
                        l.text("自动优先使用可用的 GPU。GPU 不可用或编码器失败时使用 CPU。",
                            "Automatic uses a usable GPU first. CPU is used when GPU encoding is unavailable or fails.").into(), cx)))
                .child(self.preference_select(3, l.text("视频编码", "Video encoding"), enabled, cx)))
            .child(self.download_network_section(cx))
            .child(self.browser_sessions_section(cx))
            .child(self.notice_bar("download_page", status))
            .child(self.notice_bar("download-health", self.health.as_ref()
                .and_then(|health| health.as_ref().err()).map(|error| (settings_message(l, error), true))))
            .into_any_element()
    }
    fn session_command(&mut self, command: ameow_next::download::queue::QueueCommand, cx: &mut Context<Self>) {
        if self.projection.preview { return; }
        let accepted = self.main.update(cx, |main, cx| {
            let now = main.now();
            let accepted = main.downloads.as_mut().is_some_and(|ui| ui.send(command, now));
            cx.notify(); accepted
        }).unwrap_or(false);
        if !accepted { self.notice = Some((self.projection.language.text("操作未受理，请重试", "Request was not accepted. Try again.").into(), true)); }
        cx.notify();
    }
    fn icon_button(
        &self,
        id: &'static str,
        icon: &'static str,
        label: impl Into<String>,
        enabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let enabled = enabled && !self.passive.get();
        let arrival = self.motion.change(format!("icon:{id}"), icon);
        let shortcut_clear=id=="shortcut-clear"||id.ends_with("-shortcut-clear");
        let close = matches!(id, "close-settings" | "close-settings-overlay");
        let width=if shortcut_clear||id=="close-settings" {24.} else {tokens::CONTROL_HEIGHT};
        let height=if shortcut_clear {28.} else if id=="close-settings" {24.} else {tokens::CONTROL_HEIGHT};
        let (container, focus) = self.control_container(id, enabled, cx);
        let label = label.into();
        container.flex_none().child(
            gpui_base::Button::new(id).track_focus(&focus).disabled(!enabled).accessibility_label(label.clone())
                .group(id)
                .when(id == "close-settings", |s| s.occlude())
                .w(px(width)).h(px(height)).flex().items_center().justify_center().rounded(px(if close { 9999. } else { 8. }))
                .border_1().border_color(if id == "close-settings" { material.control_edge() } else { transparent_black() })
                .bg(if id == "close-settings" { material.control_fill() } else if id == "component-details" && self.component_menu_open { p.badge } else { transparent_black() })
                .text_color(if enabled { p.neutral } else { p.disabled_text() })
                .when(id != "close-settings" && (id != "update-restart" || self.help_open != Some("update-restart-notice")), |s| s
                    .tooltip_above(&self.tooltips, move |_, cx| cx.new(|_| HelpTooltip { text: label.clone(), night: p.night }).into()))
                .child(svg().path(icon).size(px(if shortcut_clear {12.} else {tokens::ICON_SIZE})).opacity(0.4 + 0.6 * arrival)
                    .text_color(if enabled { p.neutral } else { p.disabled_text() })
                    .when(enabled, |icon| icon.group_hover(id, move |s| s.text_color(p.primary_text()))))
                .when(enabled, |s| s.cursor_pointer()
                    .hover(move |s| s.bg(if close { p.neutral.opacity(0.16) } else { p.badge }).text_color(p.primary_text()))
                    .active(move |s| s.bg(if close { p.neutral.opacity(0.26) } else { p.border }).text_color(p.primary_text()))
                    .when(self.keyboard_focus, |s| s.focus(move |s| s.border_color(p.blue)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
                        if id=="close-settings" {fixture::close_trace("button-click",window);}
                        action(this, window, cx)
                    }))),
        ).into_any_element()
    }
    fn update_action(
        &mut self,
        action: ameow_next::app_update::service::Action,
        cx: &mut Context<Self>,
    ) {
        if self.projection.preview {
            if let ameow_next::app_update::service::Action::Save(preferences) = action {
                self.projection.app_update.preferences = preferences;
                cx.notify();
            }
            return;
        }
        let restart = matches!(&action, ameow_next::app_update::service::Action::Restart);
        let accepted = self
            .main
            .update(cx, |main, cx| main.app_update_action(action, cx)).unwrap_or(false);
        if accepted && restart && self.projection.app_update.update.phase == ameow_next::app_update::Phase::WaitingForTasks {
            self.show_update_notice(cx);
        }
        cx.notify();
    }
    fn update_interaction(&self, cx: &mut Context<Self>) {
        let _ = self.main.update(cx, |main, _| {
            if let Some(ui) = &main.downloads { ui.updates.user_interaction(); }
        });
    }
    fn update_switch(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        use ameow_next::app_update::service::Action;
        let v = &self.projection.app_update;
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let on = match index {
            0 => v.preferences.auto_update,
            _ => v.preferences.notify_updates,
        };
        let enabled = !v.saving && !self.passive.get();
        let thumb = self.motion.value(format!("switch:update:{index}"), if on { 1. } else { 0. });
        let id = match index {
            0 => "update-automatic",
            _ => "update-notifications",
        };
        let mut prefs = v.preferences.clone();
        match index {
            0 => prefs.auto_update = !on,
            _ => prefs.notify_updates = !on,
        };
        let keyboard = prefs.clone();
        let switch = self
            .focusable_control(id, enabled, cx)
            .w(px(40.))
            .h(px(32.))
            .rounded(px(tokens::FIELD_RADIUS))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .justify_end()
            .child(
                div().relative().w(px(32.)).h(px(18.)).rounded(px(9.)).bg(p.control_border())
                    .child(div().absolute().inset_0().rounded_full().bg(p.blue.opacity(thumb)))
                    .child(div().absolute().left(px(3. + 14. * thumb)).top(px(3.)).size(px(12.)).rounded_full().bg(rgb(if p.night { 0xe7ebf1 } else { 0xffffff }))),
            )
            .opacity(if enabled { 1. } else { 0.45 })
            .when(enabled, |s| {
                s.cursor_pointer()
                    .when(self.keyboard_focus, |s| {
                        s.focus(move |s| s.border_color(p.blue))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_action(Action::Save(prefs.clone()), cx)
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.update_action(Action::Save(keyboard.clone()), cx);
                            cx.stop_propagation();
                        }
                    }))
            });
        let label = match index {
            0 => l.text("自动更新", "Automatic updates"),
            _ => l.text("更新提醒", "Update notifications"),
        };
        let (help_id, help_label, help) = match index {
            0 => ("update-automatic-help", l.text("自动更新说明", "Automatic update help"), if on {
                l.text("自动检查、后台下载，任务结束且资源释放后，在合适的空闲时机重启安装。", "Automatically checks and downloads in the background, then restarts to install at a suitable idle time after tasks finish and release their resources.")
            } else {
                l.text("继续检查并提醒有新版本，由用户决定下载和安装。", "Continues checking for new versions and notifying you. You choose when to download and install.")
            }),
            _ => ("update-notifications-help", l.text("更新提醒说明", "Update notification help"), l.text("只控制 Full 左下角的应用更新提醒，不改变自动更新或其他提醒。", "Only controls application update notifications in Full. Automatic updates and other notifications are unchanged.")),
        };
        div()
            .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(div().flex_1().min_w(px(0.)).flex().items_center().gap(px(4.)).text_size(px(13.))
                .child(div().min_w(px(0.)).child(label)).child(self.help_button(help_id, help_label, help.into(), cx)))
            .child(switch)
            .into_any_element()
    }
    fn app_update_section(&self, cx: &mut Context<Self>) -> AnyElement {
        use ameow_next::app_update::{Phase, service::Action};
        let v = &self.projection.app_update;
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        let busy = matches!(
            v.update.phase,
            Phase::Checking
                | Phase::Downloading
                | Phase::Verifying
                | Phase::Switching
                | Phase::WaitingForTasks
        );
        let mut actions = div().flex().flex_wrap().gap(px(8.));
        if v.update.phase == Phase::Available {
            actions = actions.child(self.icon_button(
                "update-download",
                "icons/download.svg",
                l.text("下载更新", "Download update"),
                true,
                cx,
                |t, _, cx| t.update_action(Action::Download, cx),
            ));
        }
        if matches!(v.update.phase, Phase::Ready | Phase::WaitingForTasks) {
            actions = actions.child(div().relative().flex_none().child(self.icon_button(
                "update-restart",
                "icons/rotate-cw.svg",
                l.text("重启并更新", "Restart and update"),
                v.launcher,
                cx,
                |t, _, cx| t.update_action(Action::Restart, cx),
            )).when(self.motion.presence("help:update-restart-notice", self.help_open == Some("update-restart-notice")).visible(), |s| s.child(self.help_panel("update-restart-notice",
                crate::app_update_ui::detail(v, l), cx))));
        }
        actions = actions.child(self.icon_button(
                "update-check",
                "icons/refresh-cw.svg",
                if v.check_retry_secs > 0 {
                    format!("{} ({}s)", l.text("检查更新", "Check for updates"), v.check_retry_secs)
                } else { l.text("检查更新", "Check for updates").to_string() },
                !busy && v.check_retry_secs == 0,
                cx,
                |t, _, cx| t.update_action(Action::Check, cx),
            ));
        let detail = crate::app_update_ui::detail(v, l);
        let current = v.update.phase == Phase::NoUpdate && v.check_error.is_none() && v.update.error.is_none();
        let available = v.update.phase == Phase::Available;
        let headline = crate::app_update_ui::headline(v, l);
        div().flex_none().flex().flex_col()
            .child(div().min_h(px(38.)).flex().items_center().justify_between().gap(px(12.))
                .child(div().flex().items_center().gap(px(6.)).child("Ameow")
                    .child(div().text_size(px(12.)).text_color(p.neutral).child(ameow_next::app_update::BUILD_VERSION))
                    .when(current || available, |row| {
                        let label = headline.clone();
                        row.child(div().id("app-update-state").flex().items_center().justify_center().size(px(16.))
                            .aria_label(label.clone())
                            .tooltip_above(&self.tooltips, move |_, cx| cx.new(|_| HelpTooltip { text: label.clone(), night: p.night }).into())
                            .when(current, |s| s.child(svg().path("icons/check.svg").size(px(14.)).text_color(p.green)))
                            .when(available, |s| s.child(div().size(px(6.)).rounded_full().bg(p.orange))))
                    }))
                .child(actions.flex_none()))
            .when(!matches!(v.update.phase, Phase::Unchecked | Phase::NoUpdate | Phase::Available), |s|
                s.child(div().text_size(px(12.)).text_color(p.neutral).child(headline)))
            .child(self.notice_bar("app-update-error", (!detail.is_empty() && (matches!(v.update.phase, Phase::Failed | Phase::RolledBack) || v.update.error.is_some()))
                .then(|| (detail.clone(), true))))
            .child(self.notice_bar("app-update-check-error", crate::app_update_ui::check_feedback(v,l).map(|message| (message.into(),true))))
            .when(!detail.is_empty() && !matches!(v.update.phase, Phase::Failed | Phase::RolledBack) && v.update.error.is_none(), |s|
                s.child(div().mt(px(6.)).text_size(px(12.)).line_height(px(18.)).text_color(p.neutral).child(detail)))

            .child(self.notice_bar("update-preferences", v.save_error.as_ref().map(|_|
                (l.text("保存失败，请重试", "Could not save. Try again").into(), true))))
            .into_any_element()
    }
}
pub(super) struct HelpTooltip {
    pub(super) text: String,
    pub(super) night: bool,
}
impl Render for HelpTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.night);
        div().max_w(px(280.)).p(px(8.)).rounded(px(tokens::FIELD_RADIUS)).bg(p.surface)
            .border_1().border_color(p.border).text_color(p.primary_text())
            .font(tokens::desktop_ui_font()).text_size(px(12.)).line_height(px(18.))
            .child(self.text.clone())

    }
}
struct ValueTooltip {
    path: String,
    night: bool,
}
impl Render for ValueTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.night);
        let mut lines = String::new();
        for (i, character) in self.path.chars().enumerate() {
            if i > 0 && i % 38 == 0 {
                lines.push('\n');
            }
            lines.push(character);
        }
        div()
            .max_w(px(340.))
            .p(px(8.))
            .rounded(px(tokens::FIELD_RADIUS))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_color(p.neutral)
            .font(tokens::ui_font())
            .text_size(px(11.))
            .child(lines)
    }
}
impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        { self.acceptance_renders += 1; }
        #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
        self.acceptance_bounds.borrow_mut().clear();
        if self.title_language != self.projection.language {
            self.title_language = self.projection.language;
            window.set_window_title(self.title_language.text("Ameow · 设置", "Ameow · Settings"));
        }
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("first-render-enter");
        self.advance_settings_wheel(window);
        for select in &mut self.selects { select.trigger_focused = select.trigger.is_focused(window); }
        tokens::sync_kit_theme(self.projection.night, cx);
        self.motion.begin(self.projection.reduced);
        let p = Palette::new(self.projection.night);
        let material = tokens::NeutralMaterial::new(p.night);
        let l = self.projection.language;
        let reveal = self.reveal_focus.clone();
        let scroll = self.scroll.clone();
        let nav_y = self.motion.value("settings-nav", self.page as u8 as f32 * 41.);
        let next_page = (self.page, self.notices_open);
        if self.shown_page != next_page { self.previous_page = Some(self.shown_page); self.shown_page = next_page; }
        let arrival = self.motion.change("settings-page", format!("{}:{}", self.page as u8, self.notices_open));
        if arrival >= 0.999 { self.previous_page = None; }
        let build = |this: &Self, page: Page, notices: bool, cx: &mut Context<Self>| {
            match page {
                Page::General => this.general_page(cx),
                Page::Shortcuts => this.shortcut_section(cx),
                Page::Features => this.features_page(cx),
                Page::Download => this.download_page(cx),
                Page::Capture => this.capture_page(cx),
                Page::Notes => this.notes_page(cx),
                Page::UpdatesMaintenance if notices => this.notices_page(cx),
                Page::UpdatesMaintenance => this.maintenance_page(cx),
            }
        };
        let forward = self.previous_page.is_none_or(|(page, notices)| (self.page as u8, self.notices_open) >= (page as u8, notices));
        let direction = if forward { 1. } else { -1. };
        self.passive.set(self.overlay.is_some());
        let current = build(self, self.page, self.notices_open, cx);
        self.passive.set(false);
        if let Some(kind) = self.preview_select.take() {
            let trigger = match kind {
                PreferenceKind::Theme => self.control_focus.borrow().get("theme-light").cloned(),
                PreferenceKind::TrayIcon => self.control_focus.borrow().get("cat-classic").cloned(),
                _ => Some(self.selects.iter().find(|s| s.kind.id() == kind.id()).unwrap().trigger.clone()),
            };
            // Dispatch after the trigger exists in the rendered focus tree.
            window.on_next_frame(move |window, cx| {
                if let Some(trigger) = trigger {
                    trigger.focus(window, cx);
                    if !matches!(kind, PreferenceKind::Theme | PreferenceKind::TrayIcon) {
                        trigger.dispatch_action(&gpui_base::actions::Confirm { secondary: false }, window, cx);
                    }
                }
            });
        }
        if self.browser_ui.menu_focus_pending {
            self.browser_ui.menu_focus_pending = false;
            if let Some(focus) = self.control_focus.borrow().get("browser-site-diagnostics").cloned() {
                let owner = cx.entity().downgrade();
                window.on_next_frame(move |window, cx| { let _ = owner.update(cx, |this, cx| {
                    if this.page == Page::Download && this.browser_ui.has_selected() { window.focus(&focus, cx); }
                }); });
            }
        }
        let mut content = div().relative().w_full().when(self.notices_open, |s| s.h_full());
        if let Some((old_page, notices)) = self.previous_page {
            self.passive.set(true);
            let outgoing = build(self, old_page, notices, cx);
            self.passive.set(false);
            content = content.child(div().id("settings-outgoing-page").absolute().inset_0().overflow_hidden()
                .top(px(if self.projection.reduced { 0. } else { -direction * arrival * 5. })).opacity(1. - arrival)
                .capture_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .capture_key_down(|_, _, cx| cx.stop_propagation()).child(outgoing));
        }
        content = content.child(div().relative().w_full().when(self.notices_open, |s| s.h_full())
            .top(px(if self.projection.reduced { 0. } else { direction * (1. - arrival) * 5. })).opacity(arrival).child(current));
        let root = div().on_children_prepainted(move |_, _, _| reveal.set(false))
            .id("settings-root")
            .key_context("AmeowSettings")
            .on_action(cx.listener(|this, _: &TabForward, window, cx| {
                this.finish_shortcut(cx);
                this.move_focus(false, window, cx); cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &TabBackward, window, cx| {
                this.finish_shortcut(cx);
                this.move_focus(true, window, cx); cx.stop_propagation();
            }))
            .relative()
            .size_full()
            .rounded(px(tokens::SETTINGS_RADIUS)).border_1().border_color(material.rim()).overflow_hidden()
            .flex()
            .bg(material.settings_film())
            .text_color(p.primary_text())
            .font(tokens::desktop_ui_font())
            .text_size(px(13.))
            .line_height(px(20.))
            .on_mouse_move(cx.listener(|this, _, _, cx| this.update_interaction(cx)))
            .on_scroll(cx.listener(|this, _, _, cx| this.update_interaction(cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|_, _, _window, _| {
                #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
                fixture::close_trace("root-mouse-up",_window);
            }))
            .capture_any_mouse_down(cx.listener(|this, _, _window, cx| {
                this.wheel.clear();
                #[cfg(any(test, all(feature = "app-update-fixture", debug_assertions)))]
                fixture::close_trace("root-mouse-down",_window);
                this.update_interaction(cx);
                if this.keyboard_focus {
                    this.keyboard_focus = false;
                    cx.notify();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.wheel.clear();
                this.update_interaction(cx);
                if !this.keyboard_focus { this.keyboard_focus = true; cx.notify(); }
                if this.overlay.is_some() {
                    this.extension_take_over();
                    if event.keystroke.key == "escape" { this.close_settings_overlay(window,cx); cx.stop_propagation(); return; }
                }
                if this.shortcut_key(event, window, cx) { cx.stop_propagation(); return; }
                if this.notices_key(&event.keystroke.key, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && this.close_browser_site_menu(window, cx) { cx.stop_propagation(); return; }
                if event.keystroke.key == "escape" && this.help_open.take().is_some() {
                    cx.notify(); cx.stop_propagation(); return;
                }
                if this.selects.iter().any(|s| s.open)
                    && matches!(event.keystroke.key.as_str(), "escape" | "enter" | "space" | "up" | "down") { return; }
                if this.component_menu_open {
                    let actions: Vec<_> = this.component_menu_action_ids().iter()
                        .filter_map(|id| this.control_focus.borrow().get(*id).cloned()).collect();
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.component_menu_open = false;
                            if let Some(focus) = this.control_focus.borrow().get(this.component_trigger_id()) {
                                window.focus(focus, cx);
                            }
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        "up" | "down" if !actions.is_empty() => {
                            let current = actions.iter().position(|f| f.is_focused(window));
                            let next = if event.keystroke.key == "up" {
                                current.map_or(actions.len() - 1, |i| (i + actions.len() - 1) % actions.len())
                            } else { current.map_or(0, |i| (i + 1) % actions.len()) };
                            window.focus(&actions[next], cx);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        "enter" | "space" if this.engine_update_available() && this.component_menu_focus.is_focused(window) => {
                            this.component_menu_open = false;
                            this.select_engine_version(None, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if event.keystroke.key == "escape" {
                    this.close_settings(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "tab" {
                    this.move_focus(event.keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(div().absolute().inset_0().rounded(px(tokens::SETTINGS_RADIUS)).bg(material.reflection()))
            .child(
                div().id("settings-navigation").role(Role::TabList).aria_label(l.text("设置页面", "Settings pages"))
                    .relative().w(px(144.))
                    .h_full()
                    .flex_none()
                    .px(px(10.))
                    .py(px(15.))
                    .bg(transparent_black())
                    .border_r_1()
                    .border_color(if p.night { transparent_black() } else { material.control_edge().opacity(0.5) })
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .when(cfg!(target_os = "macos"), |sidebar| {
                        sidebar.relative().pt(px(28. + 15.)).child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .h(px(28.))
                                .window_control_area(WindowControlArea::Drag),
                        )
                    })
                    .child(div().absolute().left(px(10.)).right(px(10.)).top(px(15. + nav_y + if cfg!(target_os = "macos") { 28. } else { 0. })).h(px(36.)).rounded(px(tokens::FIELD_RADIUS)).bg(material.selected_nav()))
                    .child(self.nav(Page::General, l.text("常规", "General"), cx))
                    .child(self.nav(Page::Shortcuts, l.text("快捷键", "Shortcuts"), cx))
                    .child(self.nav(Page::Features, l.text("功能与入口", "Features"), cx))
                    .child(self.nav(Page::Download, l.text("下载", "Downloads"), cx))
                    .child(self.nav(Page::Capture, l.text("截图与录屏", "Screen tools"), cx))
                    .child(self.nav(Page::Notes, l.text("便签", "Notes"), cx))
                    .child(self.nav(Page::UpdatesMaintenance, l.text("更新与维护", "Maintenance"), cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(if cfg!(windows) { 36. } else { 16. }))
                            .flex_none()
                            .flex()
                            .items_center()
                            .when(cfg!(windows), |s| s.pr(px(40.)))
                            // Keep the close hit target out of the native drag region.
                            .child(
                                div()
                                    .h_full()
                                    .flex_1()
                                    .window_control_area(WindowControlArea::Drag),
                            )

                    )
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .px(px(22.))
                            .pt(px(0.))
                            .pb(px(if cfg!(windows) { 8. } else { 12. }))
                            .track_focus(&self.focus)
                            .when(!self.notices_open, |s| s.overflow_y_scroll())
                            .when(self.notices_open, |s| s.overflow_hidden())
                            .track_scroll(&self.scroll)
                            .on_scroll(cx.listener(|this, _, _, cx| {
                                if this.component_menu_open || this.help_open.is_some() {
                                    this.component_menu_open = false;
                                    this.help_open = None;
                                    cx.notify();
                                }
                            }))
                            .child(content),
                    ),
            )
            .child(div().absolute().right(px(if cfg!(windows) { 10. } else { 6. })).top(px(if cfg!(windows) { 44. } else { 36. })).bottom(px(12.)).w(px(3.))
                .child(canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let maximum = scroll.max_offset().y;
                    if maximum <= px(0.) { return; }
                    let viewport = scroll.bounds().size.height;
                    let thumb = (bounds.size.height * (viewport / (viewport + maximum))).max(px(24.)).min(bounds.size.height);
                    let progress = (-scroll.offset().y / maximum).clamp(0., 1.);
                    let origin = bounds.origin + point(px(0.), (bounds.size.height - thumb) * progress);
                    window.paint_quad(fill(Bounds::new(origin, size(bounds.size.width, thumb)), p.neutral.opacity(0.4)));
                }).size_full()));
        let root = root.when(!cfg!(target_os = "macos"), |root| root.child(
            div().absolute().top(px(10.)).right(px(10.)).child(self.icon_button(
                "close-settings", "icons/x.svg", l.text("关闭设置", "Close settings"), true, cx,
                |this, window, cx| this.close_settings(window, cx),
            )),
        ));
        let root = root.when_some(self.overlay, |root, _| root.child(self.settings_overlay(cx)));
        let root = root.child(self.settings_wheel_capture(cx));
        self.extension_tick(window);
        self.motion.finish(window);
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        let root = root.child(canvas(|_,_,_|(), |_,_,_,cx| {
            if latency::mark("first-paint") { cx.defer(|_|{latency::mark("paint-deferred-callback");}); }
        }).absolute().size(px(1.)));
        root.tooltip_root(&self.tooltips)
    }
}

fn normalize_selection(paths: Option<Vec<PathBuf>>) -> Result<Option<PathBuf>, String> {
    match paths {
        None => Ok(None),
        Some(mut paths) if paths.len() == 1 => Ok(paths.pop()),
        Some(_) => Err("请选择一个文件夹，目录未更改".into()),
    }
}
fn path_preview(path: &str) -> String {
    fn width(c: char) -> usize {
        if c.is_ascii() { 1 } else { 2 }
    }
    if path.chars().map(width).sum::<usize>() <= 44 {
        return path.to_owned();
    }
    fn take_side(chars: impl Iterator<Item = char>) -> String {
        let mut result = String::new();
        let mut used = 0;
        for c in chars {
            used += width(c);
            if used > 21 {
                break;
            }
            result.push(c);
        }
        result
    }
    let start = take_side(path.chars());
    let end = take_side(path.chars().rev())
        .chars()
        .rev()
        .collect::<String>();
    format!("{start}…{end}")
}
pub(crate) fn display_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return path.to_owned();
    };
    // Removing the prefix must not change Win32 normalization or length semantics.
    if path.encode_utf16().count() >= 260 {
        return path.to_owned();
    }
    let plain = |tail: &str| {
        let mut parts = tail.split('\\').peekable();
        while let Some(part) = parts.next() {
            if part.is_empty() {
                if parts.peek().is_some() {
                    return false;
                }
                continue;
            }
            if part.ends_with(['.', ' '])
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"/|?*".contains(c))
            {
                return false;
            }
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            if matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(
                    &stem[3..],
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                ))
            {
                return false;
            }
        }
        true
    };
    let bytes = rest.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && plain(&rest[3..])
    {
        return rest.to_owned();
    }
    if rest
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
    {
        let unc = &rest[4..];
        let mut parts = unc.split('\\');
        let valid = |part: &str| !part.is_empty() && part != "." && part != "..";
        if parts.next().is_some_and(valid) && parts.next().is_some_and(valid) && plain(unc) {
            return format!(r"\\{unc}");
        }
    }
    path.to_owned()
}
fn directory_health(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err("当前目录已不存在或不是文件夹，请重新选择。".into());
    }
    std::fs::read_dir(path)
        .map(|_| ())
        .map_err(|_| "当前目录无法访问，请检查权限或重新选择。".into())
}

/// Physical screen coordinates throughout, including negative monitor origins.
fn anchored_bounds(a: &Anchor) -> [i32; 4] {
    side_bounds(a.main, a.work, a.scale.max(1.))
}
fn side_bounds(main: Option<[i32; 4]>, work: [i32; 4], scale: f32) -> [i32; 4] {
    let width = ((580. * scale).round() as i32).min((work[2] - work[0]).max(1));
    let height = ((440. * scale).round() as i32).min((work[3] - work[1]).max(1));
    let gap = (16. * scale).round() as i32;
    let main =
        main.filter(|r| r[0] < work[2] && r[2] > work[0] && r[1] < work[3] && r[3] > work[1]);
    let (x, y) = main.map_or(
        (
            work[0] + (work[2] - work[0] - width) / 2,
            work[1] + (work[3] - work[1] - height) / 2,
        ),
        |r| {
            (
                if r[2] + gap + width <= work[2] {
                    r[2] + gap
                } else {
                    r[0] - gap - width
                },
                r[1],
            )
        },
    );
    [
        x.clamp(work[0], work[2] - width),
        y.clamp(work[1], work[3] - height),
        width,
        height,
    ]
}
#[cfg(target_os = "windows")]
fn hwnd(window: &Window) -> HWND {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window)
        .expect("settings HWND")
        .as_raw()
    else {
        unreachable!()
    };
    HWND(handle.hwnd.get() as *mut std::ffi::c_void)
}
struct Anchor {
    main: Option<[i32; 4]>,
    work: [i32; 4],
    monitor: [i32; 4],
    scale: f32,
}
#[cfg(target_os = "windows")]
fn anchor(main: HWND) -> Anchor {
    // SAFETY: called on the foreground thread with the owned main HWND.
    unsafe {
        let visible = IsWindowVisible(main).as_bool();
        let owned_anchor = cfg!(all(feature="app-update-fixture",debug_assertions)) && std::env::var_os("AMEOW_SETTINGS_ANCHOR_FIXTURE").is_some();
        let monitor = if visible || owned_anchor {
            MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .ok()
            .expect("settings monitor");
        let mut x = 96;
        let mut y = 96;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let mut r = RECT::default();
        let valid = (visible || owned_anchor) && GetWindowRect(main, &mut r).is_ok();
        let w = info.rcWork;
        let m = info.rcMonitor;
        Anchor {
            main: valid.then_some([r.left, r.top, r.right, r.bottom]),
            work: [w.left, w.top, w.right, w.bottom],
            monitor: [m.left, m.top, m.right, m.bottom],
            scale: x as f32 / 96.,
        }
    }
}
#[cfg(target_os = "windows")]
fn show(handle: WindowHandle<Root>, first: Option<Anchor>, cx: &mut App) {
    cx.defer(move |cx| {
        let Ok((target, preview, reopening)) = handle.update(cx, |root, window, cx| {
            let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
            let reopening = view.read(cx).closed_for_reuse;
            view.update(cx, |view, cx| {
                view.closed_for_reuse = false;
                if !window.is_visible() && !view.projection.preview {
                    if let Some(main) = view.main.upgrade() { view.projection = Projection::from_main(main.read(cx)); }
                    view.refresh_startup(None, cx);
                }
                window.focus(&view.focus, cx);
                view.refresh_health(true, cx);
            });
            let background_fixture = cfg!(any(test, all(feature="app-update-fixture",debug_assertions))) && std::env::var_os("AMEOW_SETTINGS_V34_FIXTURE").is_some();
            (hwnd(window), view.read(cx).projection.preview || background_fixture, reopening)
        }) else {
            return;
        };
        // Native geometry can synchronously reenter GPUI. All entity/window borrows
        // end before this foreground task runs. Never call GPUI activate_window.
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        let probe_executor = cx.background_executor().clone();
        cx.foreground_executor()
            .spawn(async move {
                unsafe {
                    if !IsWindow(Some(target)).as_bool() {
                        return;
                    }
                    if let Some(a) = first {
                        // The hidden-title normal HWND retains WS_CAPTION's nonclient fill.
                        // GPUI owns the chrome; keep the system menu and minimize styles.
                        if !reopening {
                            let style = GetWindowLongPtrW(target, GWL_STYLE);
                            SetWindowLongPtrW(target, GWL_STYLE, style & !(WS_CAPTION.0 as isize));
                        }
                        let mut r = anchored_bounds(&a);
                        if cfg!(any(test,all(feature="app-update-fixture",debug_assertions))) && std::env::var_os("AMEOW_SETTINGS_V34_FIXTURE").is_some() {
                            if std::env::var_os("AMEOW_SETTINGS_ANCHOR_FIXTURE").is_some() { r[0] -= 20000; r[1] -= 20000; }
                            else { r[0] = -2000; r[1] = -1400; }
                        }
                        // A frame-only change can leave GPUI's old client viewport cached.
                        // Stage a resize while still hidden, then show only the final bounds.
                        if !reopening {
                            let _ = SetWindowPos(
                                target, None, 0, 0, r[2] + 1, r[3],
                                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                        let _ = SetWindowPos(
                            target,
                            Some(HWND_TOPMOST),
                            r[0],
                            r[1],
                            r[2],
                            r[3],
                            SWP_NOOWNERZORDER | SWP_NOACTIVATE | if reopening { SET_WINDOW_POS_FLAGS(0) } else { SWP_SHOWWINDOW | SWP_FRAMECHANGED },
                        );
                        if reopening {
                            let _ = ShowWindow(target, if preview { SW_SHOWNOACTIVATE } else { SW_RESTORE });
                        }
                    } else {
                        let _ = ShowWindow(target, if preview { SW_SHOWNOACTIVATE } else { SW_RESTORE });
                        let _ = SetWindowPos(
                            target,
                            Some(HWND_TOPMOST),
                            0,
                            0,
                            0,
                            0,
                            SWP_SHOWWINDOW
                                | SWP_NOMOVE
                                | SWP_NOSIZE
                                | SWP_NOOWNERZORDER
                                | SWP_NOACTIVATE,
                        );
                    }
                    if !preview { let _ = SetForegroundWindow(target); }
                    #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
                    latency::shown(target, &probe_executor);
                }
            })
            .detach();
    });
}
#[cfg(target_os = "macos")]
fn hwnd(window: &Window) -> crate::native::NativeHandle {
    crate::native::handle(window)
}

#[cfg(target_os = "macos")]
fn anchor(main: crate::native::NativeHandle) -> Anchor {
    let window = main.window();
    let screen = window.as_ref().and_then(|window| window.screen()).unwrap_or_else(|| crate::native::screen_at(crate::native::Native::cursor()));
    Anchor {
        main: window.filter(|window| window.isVisible()).map(|window| crate::native::rect_edges(window.frame()).map(|value| value.round() as i32)),
        work: crate::native::rect_edges(screen.visibleFrame()).map(|value| value.round() as i32),
        monitor: crate::native::rect_edges(screen.frame()).map(|value| value.round() as i32),
        scale: 1.,
    }
}

#[cfg(target_os = "macos")]
fn show(handle: WindowHandle<Root>, _first: Option<Anchor>, cx: &mut App) {
    cx.defer(move |cx| {
        let Ok(native) = handle.update(cx, |root, window, cx| {
            let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
            view.update(cx, |view, cx| {
                window.focus(&view.focus, cx);
                view.refresh_health(true, cx);
            });
            crate::native::handle(window)
        }) else { return; };
        cx.foreground_executor().spawn(async move {
            let Some(window) = native.window() else { return; };
            window.setCollectionBehavior(objc2_app_kit::NSWindowCollectionBehavior::FullScreenNone);
            if !window.isVisible() && let Some(view) = window.contentView() {
                view.setNeedsDisplay(true);
            }
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(crate::native::marker()).activateIgnoringOtherApps(true);
            if window.isMiniaturized() { window.deminiaturize(None); }
            window.makeKeyAndOrderFront(None);
        }).detach();
    });
}

pub(super) enum OpenIntent {
    Page(Page),
    Components,
    Update,
    Preview(crate::preview::Scene),
}

impl Prototype {
    pub(crate) fn open_capture_settings(&mut self,cx:&mut Context<Self>){self.open_settings_page(Page::Capture,cx);}
    fn open_settings_page(&mut self,page:Page,cx:&mut Context<Self>){
        self.open_or_focus_settings(cx);
        if self.settings_window.is_none() {
            self.settings_open_intent = Some(OpenIntent::Page(page));
            return;
        }
        if let Some(handle)=self.settings_window {
            let _=handle.update(cx,|root,window,cx|{
                if let Ok(view)=root.view().clone().downcast::<SettingsWindow>(){
                    view.update(cx,|view,cx|view.show_page(page,cx));
                    let focus=view.read(cx).focus.clone();
                    window.on_next_frame(move|window,cx|window.focus(&focus,cx));
                }
            });
        }
    }
    pub(super) fn open_component_settings(&mut self, cx: &mut Context<Self>) {
        self.open_or_focus_settings(cx);
        if self.settings_window.is_none() {
            self.settings_open_intent = Some(OpenIntent::Components);
            return;
        }
        if let Some(handle) = self.settings_window {
            let _ = handle.update(cx, |root, _, cx| {
                let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
                view.update(cx, |view, cx| {
                    view.page = Page::UpdatesMaintenance;
                    view.extractor.refresh = true;
                    view.mark_components_seen(cx);
                    view.notices_open = false;
                    view.help_open = None;
                    view.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                });
            });
        }
    }
    pub(super) fn open_update_settings(&mut self, cx: &mut Context<Self>) {
        self.open_or_focus_settings(cx);
        if self.settings_window.is_none() {
            self.settings_open_intent = Some(OpenIntent::Update);
            return;
        }
        if let Some(handle) = self.settings_window {
            let _ = handle.update(cx, |root, _, cx| {
                let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
                view.update(cx, |view, cx| {
                    view.page = Page::UpdatesMaintenance;
                    view.extractor.refresh = true;
                    view.mark_components_seen(cx);
                    view.notices_open = false;
                    view.scroll.set_offset(point(px(0.), px(0.)));
                    if view.projection.app_update.update.phase == ameow_next::app_update::Phase::WaitingForTasks {
                        view.show_update_notice(cx);
                    }
                    cx.notify();
                });
            });
        }
    }
    pub(super) fn apply_preview_settings_scene(&mut self, scene: &crate::preview::Scene, cx: &mut Context<Self>) {
        self.open_or_focus_settings(cx);
        if self.settings_window.is_none() {
            self.settings_open_intent = Some(OpenIntent::Preview(scene.clone()));
            return;
        }
        let mut projection = Projection::from_main(self);
        projection.preview = true;
        projection.path = Some(PathBuf::from(r"C:\Users\Ameow\Downloads"));
        projection.preferences = Some((if self.night { ThemePreference::Dark } else { ThemePreference::Light },
            LanguagePreference::System, TrayIconPreference::FollowAppearance));
        projection.cat_appearance = Some(Default::default());
        projection.encoding = Some(EncodingPreference::Auto);
        projection.quality = Some(Quality::Balanced);
        projection.error = None;
        projection.pending = false;
        projection.status = SettingsStatus::Idle;
        projection.shortcut = Some(Default::default());
        projection.shortcut_error = (scene.state == "shortcut-conflict").then(|| "taken".into());
        projection.shortcut_pending = false;
        projection.shortcut_failed_save = false;
        if scene.state == "shortcut-unset" { projection.shortcut = Some(ameow_next::shortcut::ShortcutPreference { chord: None }); }
        projection.upstream_available = true;
        let mut upstream = ameow_next::download::upstream::UpstreamSnapshot::default();
        if let Some(snapshot) = projection.queue.as_mut() {
            use ameow_next::download::{preparation::PreparationPhase, runtime_update::RuntimeUpdatePhase};
            let snapshot = std::sync::Arc::make_mut(snapshot);
            if matches!(scene.state.as_str(), "browser-sessions" | "browser-session-failed" | "browser-session-partitioned" | "browser-session-long" | "browser-session-diagnostic") {
                use ameow_next::browser_sessions::{SiteView, SyncResult, SyncError};
                let at = ameow_next::browser_sessions::now();
                snapshot.browser_sessions.sites = [
                    ("bilibili.com", 3, 0, Some(SyncResult { at, error: None })),
                    ("youtube.com", 0, 2, Some(SyncResult { at, error: None })),
                    ("bsky.app", 2, 0, Some(SyncResult { at, error: Some(SyncError::Bridge) })),
                    ("douyin.com", 3, 0, Some(SyncResult { at, error: None })),
                    ("imgur.com", 0, 0, Some(SyncResult { at, error: None })),
                    ("x.com", 2, 0, None),
                    ("vimeo.com", 4, 0, Some(SyncResult { at, error: None })),
                ].into_iter().enumerate().map(|(index, (site, cookie_count, skipped_partitioned, last_result))| SiteView {
                    site: site.into(), source_id: "a".repeat(32), source_name: "Microsoft Edge".into(),
                    grant_id: format!("{index:032}"), synced_at: at, cookie_count, skipped_partitioned, last_result,
                }).collect();
                match scene.state.as_str() {
                    "browser-session-failed" => { snapshot.browser_sessions.sites = vec![snapshot.browser_sessions.sites[2].clone()]; },
                    "browser-session-partitioned" => { snapshot.browser_sessions.sites = vec![snapshot.browser_sessions.sites[1].clone()]; },
                    "browser-session-long" => {
                        let site = &mut snapshot.browser_sessions.sites[0];
                        site.site = "very-long-unknown-example-site-name-that-must-wrap.example".into();
                        site.source_name = "Unknown source with a long browser profile name 示例浏览器配置".into();
                        site.source_id = "long-source-identifier-".repeat(5);
                        snapshot.browser_sessions.sites.truncate(1);
                    },
                    _ => {},
                }
            } else if scene.state == "browser-session-empty" {
                snapshot.browser_sessions = Default::default();
            } else if scene.state == "browser-session-error" {
                snapshot.browser_sessions.error = Some("E_SESSION_STORAGE".into());
            }
            snapshot.preparation.phase = PreparationPhase::Ready;
            snapshot.verified_runtime_versions = vec![("yt-dlp".into(), "2026.10.01".into()), ("deno".into(), "2.5.0".into()), ("ffmpeg".into(), "8.0".into())];
            match scene.state.as_str() {
                "missing" => { snapshot.preparation.phase = PreparationPhase::Idle; snapshot.verified_runtime_versions.clear(); },
                "preparing" => { snapshot.preparing = true; snapshot.preparation.phase = PreparationPhase::Preparing; },
                "owner-lost" => snapshot.preparation_owner_lost = true,
                "version-menu" | "restore-menu" => {
                    snapshot.runtime_update.policy = ameow_next::download::runtime_update::RuntimeSelectionPolicy::UserSelected;
                    snapshot.runtime_update.active_version = Some("2026.11.01".into());
                    snapshot.verified_runtime_versions[0].1 = "2026.11.01".into();
                },
                "updating" => snapshot.runtime_update.phase = RuntimeUpdatePhase::Downloading,
                "update-waiting" => snapshot.runtime_update.phase = RuntimeUpdatePhase::Waiting,
                "update-failed" => snapshot.runtime_update.phase = RuntimeUpdatePhase::Failed,
                "restored" => snapshot.runtime_update.phase = RuntimeUpdatePhase::RolledBack,
                "recovery-required" => snapshot.runtime_update.phase = RuntimeUpdatePhase::RecoveryRequired,
                _ => {},
            }
        }
        match scene.state.as_str() {
            "checking" => upstream.pending = true,
            "check-failed" => { upstream.checked_at_ms = Some(ameow_next::download::progress::now_ms()); upstream.result = Some(Err(ameow_next::download::upstream::UpstreamError::Network)); },
            "update-available" | "updates-available" => { upstream.checked_at_ms = Some(ameow_next::download::progress::now_ms()); upstream.result = Some(Ok("2026.11.01".into())); upstream.installability = ameow_next::download::upstream::Installability::Installable; },
            _ => {},
        }
        if scene.state == "requires-ameow" {
            upstream.checked_at_ms = Some(ameow_next::download::progress::now_ms());
            upstream.result = Some(Ok("2026.11.01".into()));
            upstream.installability = ameow_next::download::upstream::Installability::RequiresAmeow;
        }


        if scene.state == "extension-reload" {
            projection.extension = ameow_next::browser_sessions::extension::Snapshot {
                available: Some(ameow_next::browser_sessions::extension::Identity { version: "0.5.2".into(),
                    extension_id: ameow_next::browser_sessions::native::EXTENSION_ID.into(), source_sha256: "b".repeat(64), capabilities: vec![] }),
                pending: true, unread: true, needs_reload: true, ..Default::default()
            };
            projection.extension_location = Some((PathBuf::from("preview-runtime"), PathBuf::from("C:/Apps/Ameow/browser-extension")));
        }
        projection.preview_upstream = Some(upstream);
        if let Some(handle) = self.settings_window {
            let _ = handle.update(cx, |root, window, cx| {
                let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
                view.update(cx, |view, cx| {
                window.focus(&view.focus, cx);
                view.projection = projection;
                view.shortcut_recording = scene.state == "shortcut-recording";
                view.shortcut_draft = None;
                view.shortcut_notice = None;
                view.startup = Some(Ok(StartupState::Disabled));
                view.startup_pending = false;
                for select in &mut view.selects { select.open = false; }
                view.preview_select = match scene.state.as_str() {
                    "theme-menu" => Some(PreferenceKind::Theme),
                    "language-menu" => Some(PreferenceKind::Language),
                    "tray-menu" => Some(PreferenceKind::TrayIcon),
                    "encoding-menu" => Some(PreferenceKind::Encoding),
                    "quality-menu" => Some(PreferenceKind::Quality),
                    _ => None,
                };
                view.health = Some(Ok(()));
                view.notice = None;
                view.browser_ui = browser_sessions_ui::BrowserUi::default();
                if scene.state.starts_with("browser-connect") {view.preview_extension_popup(&scene.state);}
                view.browser_ui.details = scene.state == "browser-session-long";
                if scene.state == "browser-session-diagnostic"
                    && let Some(site) = view.projection.queue.as_ref().and_then(|s| s.browser_sessions.sites.first()) {
                    view.browser_ui.preview_diagnostic(site);
                }
                view.open_pending = scene.state == "folder-opening";
                view.help_open = match scene.state.as_str() {
                    "app-help" => Some("update-automatic-help"),
                    "app-update-feedback" => Some("update-restart-notice"),
                    _ => None,
                };
                view.update_notice_deadline = None;
                view.notices_open = scene.state.starts_with("third-party-licenses");
                view.copy_feedback.clear();
                view.notices_copied = match scene.state.as_str() {
                    "third-party-licenses-copied" => Some(true),
                    "third-party-licenses-copy-failed" => Some(false),
                    _ => None,
                };
                view.component_downloader = Default::default();
                view.component_menu_open = matches!(scene.state.as_str(), "version-menu" | "restore-menu");
                view.page = match scene.surface.as_str() {
                    _ if scene.state.starts_with("browser-connect") => Page::UpdatesMaintenance,
                    _ if scene.state.starts_with("shortcut") => Page::Shortcuts,
                    _ if scene.state.starts_with("app-") || scene.state.starts_with("third-party-licenses") || scene.state == "about" => Page::UpdatesMaintenance,
                    "components" | "diagnostics" => Page::UpdatesMaintenance,
                    _ if scene.state.starts_with("shortcut-") || matches!(scene.state.as_str(), "general" | "theme-menu" | "language-menu" | "tray-menu" | "startup-enabled" | "startup-unavailable" | "startup-pending") => Page::General,
                    _ => Page::Download,
                };
                match (scene.surface.as_str(), scene.state.as_str()) {
                    ("settings", "startup-enabled") => view.startup = Some(Ok(StartupState::Enabled)),
                    ("settings", "startup-unavailable") => view.startup = Some(Err("无法读取 Windows 启动应用的批准状态".into())),
                    ("settings", "startup-pending") => { view.startup = None; view.startup_pending = true; },
                    ("settings", "saving") => { view.projection.pending = true; view.projection.status = SettingsStatus::Saving; },
                    ("settings", "save-failed") => view.projection.status = SettingsStatus::Failed("保存未受理，请稍后重试".into()),
                    ("settings", "unavailable") => { view.projection.path = None; view.projection.error = Some("下载设置尚未就绪，请稍后重试".into()); },
                    ("settings", "download-loading") => { view.projection.path = None; },
                    ("settings", "path-unavailable") => view.health = Some(Err("当前目录已不存在或不是文件夹，请重新选择。".into())),
                    ("settings", "path-denied") => view.health = Some(Err("当前目录无法访问，请检查权限或重新选择。".into())),
                    ("settings", "path-copied") => view.notice = Some(("完整路径已复制".into(), false)),
                    ("settings", "path-copy-failed") => view.notice = Some(("无法复制路径，请重试".into(), true)),
                    ("settings", "open-failed") => view.notice = Some(("无法打开文件夹，请检查目录后重试".into(), true)),
                    ("diagnostics", "copying") => { view.projection.preparation_copy_pending = true; view.projection.preparation_status = Some(("正在复制组件诊断".into(), false)); },
                    ("diagnostics", "copied") => view.projection.preparation_status = Some(("已复制组件诊断".into(), false)),
                    ("diagnostics", "copy-failed") => view.projection.preparation_status = Some(("无法复制组件诊断，请重试".into(), true)),
                    ("diagnostics", "unavailable") => { view.projection.queue = None; view.projection.error = Some("unavailable".into()); },
                    _ => {},
                }
                view.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
                });
            });
        }
    }
    pub(super) fn open_or_focus_settings(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("open-enter");
        if let Some(ui) = &mut self.downloads { ui.request_component_checks(); }
        self.model.keyboard(false, self.now());
        if let Some(handle) = self.settings_window {
            if let Ok(reanchor) = handle.update(cx, |root, window, cx| {
                let view = root.view().clone().downcast::<SettingsWindow>().expect("settings content");
                view.read(cx).closed_for_reuse && !window.is_visible()
            }) {
                #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
                latency::mark("reuse-existing");
                let placement = if cfg!(windows) && reanchor { self.native.as_ref().map(|native| anchor(native.hwnd)) } else { None };
                show(handle, placement, cx);
                return;
            }
            self.settings_window = None;
        }
        if self.settings_open.is_some() { return; }
        let Some(native) = &self.native else {
            return;
        };
        let a = anchor(native.hwnd);
        let bounds = anchored_bounds(&a);
        // Match GPUI's per-display logical coordinate system before creation.
        let display = cx
            .displays()
            .into_iter()
            .find(|display| {
                let b = display.bounds();
                (f32::from(b.origin.x) - a.monitor[0] as f32 / a.scale).abs() < 2.
                    && (f32::from(b.origin.y) - a.monitor[1] as f32 / a.scale).abs() < 2.
                    && (f32::from(b.size.width) - (a.monitor[2] - a.monitor[0]) as f32 / a.scale)
                        .abs()
                        < 2.
            })
            .map(|display| display.id());
        let main = cx.entity();
        let projection = Projection::from_main(self);
        let title = projection.language.text("Ameow · 设置", "Ameow · Settings");
        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
        latency::mark("create-window-begin");
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(
                        px(bounds[0] as f32 / a.scale),
                        px(bounds[1] as f32 / a.scale),
                    ),
                    size(
                        px(bounds[2] as f32 / a.scale),
                        px(bounds[3] as f32 / a.scale),
                    ),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(title.into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                display_id: display,
                kind: WindowKind::Normal,
                window_background: WindowBackgroundAppearance::Transparent,
                show: false,
                focus: false,
                is_movable: true,
                is_resizable: false,
                is_minimizable: true,
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| SettingsWindow::new(main, projection, window, cx));
                cx.new(|cx| Root::new(view, window, cx).bg(transparent_black()))
            },
        );
        self.settings_open = Some(cx.spawn(async move |owner, cx| {
            let result = opening.await;
            let _ = owner.update(cx, |this, cx| {
                this.settings_open = None;
                match result {
                    Ok(handle) => {
                        #[cfg(all(windows, feature="app-update-fixture", debug_assertions))]
                        latency::mark("create-window-end");
                        this.settings_window = Some(handle);
                        show(handle, Some(a), cx);
                        match this.settings_open_intent.take() {
                            Some(OpenIntent::Page(page)) => this.open_settings_page(page, cx),
                            Some(OpenIntent::Components) => this.open_component_settings(cx),
                            Some(OpenIntent::Update) => this.open_update_settings(cx),
                            Some(OpenIntent::Preview(scene)) => this.apply_preview_settings_scene(&scene, cx),
                            None => {}
                        }
                    }
                    Err(error) => {
                        this.settings_open_intent = None;
                        eprintln!("Open settings window: {error}");
                    }
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use super::{
        Language, directory_health, display_path, download_location_label, normalize_selection, path_preview,
        settings_message, side_bounds,
    };
    use std::path::Path;
    #[test]
    fn keyboard_reveal_scrolls_only_enough_to_show_the_target() {
        use gpui::{Bounds, point, px, size};
        let viewport = Bounds::new(point(px(0.), px(28.)), size(px(400.), px(380.)));
        for (top, expected) in [(40., 0.), (10., 18.), (400., -24.)] {
            let target = Bounds::new(point(px(0.), px(top)), size(px(100.), px(32.)));
            assert_eq!(super::focus_scroll_delta(viewport, target), px(expected));
        }
    }
    #[test]
    fn path_preview_preserves_short_paths_and_bounds_long_unicode() {
        let normal = r"C:\Users\Administrator\Desktop\223";
        assert_eq!(path_preview(normal), normal);
        let long = "猫".repeat(50);
        let preview = path_preview(&long);
        assert!(preview.contains('…'));
        assert!(
            preview
                .chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
                <= 44
        );
    }
    #[test]
    fn display_paths_only_unwrap_absolute_drive_and_complete_unc() {
        assert_eq!(display_path(r"\\?\C:\用户\下载"), r"C:\用户\下载");
        assert_eq!(display_path(r"\\?\uNc\服务器\共享\猫"), r"\\服务器\共享\猫");
        for raw in [
            r"\\?\C:relative",
            r"\\?\UNC\server",
            r"\\?\UNC\server\\file",
            r"\\?\C:\downloads\folder.",
            "\\\\?\\C:\\downloads\\folder ",
            r"\\?\UNC\server\share\folder.",
            "\\\\?\\UNC\\server\\share\\folder ",
            r"\\?\C:\downloads\..\folder",
            r"\\?\UNC\server\share\.\folder",
            r"\\?\C:\downloads\con.txt",
            r"\\?\UNC\server\share\LPT1.log",
            r"\\?\C:\downloads\file:stream",
            r"\\?\C:\downloads/mixed",
            r"\\?\Volume{abc}\dir",
            r"\\?\GLOBALROOT\Device\disk",
            r"\\.\PhysicalDrive0",
            r"C:\普通",
        ] {
            assert_eq!(display_path(raw), raw);
        }
    }
    #[test]
    fn download_location_never_reports_loading_after_a_read_failure() {
        assert_eq!(download_location_label(None, None, Language::Chinese), "正在读取…");
        assert_eq!(download_location_label(None, Some("read failed"), Language::Chinese), "暂时无法读取下载位置");
        assert_eq!(download_location_label(None, Some("read failed"), Language::English), "Download location unavailable");
        let path = Path::new(r"C:\Downloads");
        assert_eq!(download_location_label(Some(path), Some("old error"), Language::Chinese), r"C:\Downloads");
    }
    #[test]
    fn settings_notices_follow_effective_language() {
        let message = "当前目录无法访问，请检查权限或重新选择。";
        assert_eq!(settings_message(Language::Chinese, message), message);
        assert!(settings_message(Language::English, message).contains("Cannot access"));
        assert!(
            settings_message(Language::English, "E_SETTINGS_SAVE: failure").contains("not saved")
        );
        let isolated = "测试宿主禁用用户启动项操作";
        assert_eq!(settings_message(Language::Chinese, isolated), isolated);
        assert_eq!(
            settings_message(Language::English, isolated),
            "Startup changes are disabled in this test host."
        );
    }
    #[test]
    fn placement_uses_right_then_left_and_clamps_to_work_area_at_each_scale() {
        for scale in [1., 1.5, 2.] {
            let work = [-2400, -100, 2400, 1800];
            let right = side_bounds(Some([0, 100, 200, 300]), work, scale);
            assert_eq!(right[0], 200 + (16. * scale) as i32);
            let left = side_bounds(Some([2200, 1600, 2400, 1800]), work, scale);
            assert_eq!(left[0] + left[2] + (16. * scale) as i32, 2200);
            assert_eq!(left[1] + left[3], 1800);
        }
        assert_eq!(
            side_bounds(None, [-800, 0, -400, 300], 2.),
            [-800, 0, 400, 300]
        );
        assert_eq!(
            side_bounds(Some([5000, 5000, 5200, 5200]), [0, 0, 1000, 800], 1.),
            side_bounds(None, [0, 0, 1000, 800], 1.)
        );
    }
    #[test]
    fn cached_placement_uses_the_current_anchor_work_area_and_target_dpi() {
        let first = super::Anchor { main:Some([200,200,280,280]),work:[0,0,2560,1400],monitor:[0,0,2560,1440],scale:1. };
        let next = super::Anchor { main:Some([2700,600,2900,800]),work:[2560,0,5120,1440],monitor:[2560,0,5120,1440],scale:1.5 };
        assert_eq!(super::anchored_bounds(&first),[296,200,580,440]);
        assert_eq!(super::anchored_bounds(&next),[2924,600,870,660]);
        let edge = super::Anchor {main:Some([4900,1300,5100,1440]),..next};
        assert_eq!(super::anchored_bounds(&edge),[4006,780,870,660]);
    }
    #[test]
    fn picker_empty_multiple_and_unavailable_paths_do_not_claim_a_saved_directory() {
        assert_eq!(normalize_selection(None).unwrap(), None);
        assert!(normalize_selection(Some(vec![])).is_err());
        assert!(normalize_selection(Some(vec!["a".into(), "b".into()])).is_err());
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(directory_health(&folder).is_ok());
        std::fs::remove_dir(&folder).unwrap();
        assert!(directory_health(&folder).is_err());
        std::fs::write(&folder, b"file").unwrap();
        assert!(directory_health(&folder).is_err());
    }
}
#[cfg(all(feature = "notes-fixture", debug_assertions, windows))]
pub(super) fn notes_fixture_clear_shortcuts(window: &mut Window, cx: &mut App) -> serde_json::Value {
    for notes in [false, true] {
        let mut options = crate::Options::from_args();
        options.fixture = true;
        options.preview = false;
        options.preview_session = None;
        let main = cx.new(|cx| Prototype::new(options, window, cx));
        let (ui, commands) = crate::download_ui::DownloadUi::notes_test_transport();
        main.update(cx, |m, _| { m.downloads = Some(ui); m.shortcut_allowed = true; });
        let projection = Projection::from_main(main.read(cx));
        let settings = cx.new(|cx| SettingsWindow::new(main.clone(), projection, window, cx));
        settings.update(cx,|s,cx|{
            let target=if notes{ShortcutTarget::Notes}else{ShortcutTarget::Summon};
            let event=|key:&'static str|KeyDownEvent{keystroke:Keystroke::parse(key).unwrap(),is_held:false,prefer_character_input:false};
            s.begin_shortcut(target,window,cx);
            assert!(s.shortcut_key(&event("ctrl-alt-shift-j"),window,cx));
            assert!(s.shortcut_draft.is_some());
            assert!(s.shortcut_key(&event("escape"),window,cx));
            assert!(!s.shortcut_recording&&s.shortcut_draft.is_none());
            assert!(commands.try_recv().is_err());
            s.begin_shortcut(target,window,cx);
            assert!(s.shortcut_key(&event(if notes{"ctrl-shift-f"}else{"ctrl-alt-shift-n"}),window,cx));
            assert_eq!(s.shortcut_notice.as_ref().map(ShortcutNotice::code),Some("duplicate"));
            assert!(s.shortcut_draft.is_none());
            s.cancel_shortcut(cx);
            s.begin_shortcut(target,window,cx);
            assert!(s.shortcut_key(&event("tab"),window,cx));
            assert!(!s.shortcut_recording);
            assert!(commands.try_recv().is_err());
        });
        settings.update(cx, |s, cx| {
            s.shortcut_recording = true;
            s.shortcut_target = if notes { ShortcutTarget::Notes } else { ShortcutTarget::Summon };
            let mut chord = ameow_next::shortcut::ShortcutPreference::notes_default().chord.unwrap();
            chord.key = "j".into();
            chord.key_code = 0x4a;
            s.shortcut_draft = Some(chord);
            s.clear_shortcut(if notes { ShortcutTarget::Notes } else { ShortcutTarget::Summon }, cx);
            assert!(!s.shortcut_recording);
            assert!(s.shortcut_draft.is_none());
        });
        let ameow_next::download::queue::QueueCommand::SaveSettings(saved) = commands.try_recv().unwrap()
            else { panic!("expected one preference save") };
        assert!(if notes { saved.notes_shortcut.chord.is_none() } else { saved.shortcut.chord.is_none() });
        assert!(commands.try_recv().is_err(), "X must not first save its draft");
    }
    serde_json::json!({"bothTools":true,"draftDiscarded":true,"escapeCancelsDraft":true,"crossToolConflictRejected":true,"tabWithoutDraftDoesNotSave":true,"saveMessagesPerTool":1,"savedChord":null,
        "method":"actual SettingsWindow clear handler and isolated command capture; no keyboard input"})
}

#[cfg(all(feature = "notes-fixture", debug_assertions))]
pub(super) fn notes_fixture_enabled(main: Entity<Prototype>, enabled: bool, window: &mut Window, cx: &mut App) {
    let projection = Projection::from_main(main.read(cx));
    let settings = cx.new(|cx| SettingsWindow::new(main, projection, window, cx));
    settings.update(cx, |s, cx| s.change_notes_enabled(enabled, cx));
}

#[cfg(all(feature = "notes-fixture", debug_assertions))]
pub(super) fn notes_fixture_finish_recording(main: Entity<Prototype>, window: &mut Window, cx: &mut App) {
    let projection = Projection::from_main(main.read(cx));
    let settings = cx.new(|cx| SettingsWindow::new(main, projection, window, cx));
    settings.update(cx, |s, cx| {
        s.shortcut_recording = true;
        s.shortcut_draft = None;
        s.change_notes_enabled(false, cx);
    });
}

#[cfg(all(feature = "notes-fixture", debug_assertions, windows))]
pub(super) fn notes_fixture_draft_during_quit(main:Entity<Prototype>,case:&str,window:&mut Window,cx:&mut App)->serde_json::Value{
    use ameow_next::shortcut::ShortcutPreference;
    let (ameow,ameow_owner)=crate::global_shortcut::notes_fixture_reserve();
    let (notes,notes_owner)=crate::global_shortcut::notes_fixture_reserve();
    let (candidate,mut candidate_owner)=crate::global_shortcut::notes_fixture_reserve();
    let conflict=case.contains("conflict");let external=case.contains("external");let target_notes=case.contains("notes");
    if !conflict{candidate_owner.suspend();}
    main.update(cx,|m,_|{m.shortcut=ameow_owner;m.notes_shortcut=notes_owner;m.shortcut_allowed=true;});
    if case.contains("saving") {
        main.update(cx,|m,cx|m.summon_notes(false,cx));
        let v=main.read(cx).notes_view.clone().unwrap();
        v.update(cx,|v,_|v.notes_fixture_hold_import());
    }

    let projection=Projection::from_main(main.read(cx));
    let settings=cx.new(|cx|SettingsWindow::new(main.clone(),projection,window,cx));
    settings.update(cx,|s,cx|{s.begin_shortcut(if target_notes { ShortcutTarget::Notes } else { ShortcutTarget::Summon },window,cx);s.shortcut_draft=candidate.chord.clone();});
    let gate=main.read(cx).downloads.as_ref().unwrap().exit_permit.clone();
    let external_id=if external{
        let r=gate.request(ameow_next::notes::lifecycle::ExitKind::Update{interactive:true});
        main.update(cx,|m,cx|m.poll_notes_exit(cx));Some(r.id)
    }else{main.update(cx,|m,cx|m.stop_and_exit(cx));None};
    settings.update(cx,|s,cx|{
        let event=KeyDownEvent{keystroke:Keystroke::parse("tab").unwrap(),is_held:false,prefer_character_input:false};
        assert!(s.shortcut_key(&event,window,cx));assert!(!s.shortcut_recording);
    });
    if let Some(id)=external_id{gate.cancel(id);main.update(cx,|m,cx|m.poll_notes_exit(cx));}
    let (ameow_active,notes_active,ameow_suspended,notes_suspended)= {
        let m=main.read(cx);(m.shortcut.is_active(),m.notes_shortcut.is_active(),m.shortcut.is_suspended(),m.notes_shortcut.is_suspended())
    };
    let availability=|preference:&ShortcutPreference|{let mut proof=crate::global_shortcut::Controller::default();proof.observe(preference);proof.is_active()};
    let old_ameow_free=availability(&ameow);let old_notes_free=availability(&notes);
    serde_json::json!({"case":case,"nonemptyTabSubmission":true,"candidateConflict":conflict,"external":external,
        "ameowActive":ameow_active,"notesActive":notes_active,"ameowSuspended":ameow_suspended,"notesSuspended":notes_suspended,
        "oldAmeowFree":old_ameow_free,"oldNotesFree":old_notes_free,
        "expectedRegistrations":if external{ameow_active&&notes_active&&!old_ameow_free&&!old_notes_free}else{!ameow_active&&!notes_active&&old_ameow_free&&old_notes_free},
        "settingsNotice":settings.read(cx).shortcut_notice,"method":"actual SettingsWindow nonempty draft Tab handler and owned native registrations; no OS keys"})
}
