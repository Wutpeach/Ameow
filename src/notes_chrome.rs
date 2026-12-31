use super::*;
#[cfg(all(feature = "notes-fixture", debug_assertions))]
use gpui_base::ElementExt as _;
use gpui_base::FocusTrapElement as _;
use unicode_segmentation::UnicodeSegmentation as _;
const COMMAND_GROUP_HEIGHT: f32 = 20.;
const COMMAND_ROW_HEIGHT: f32 = 30.;
const SLASH_ROW_HEIGHT: f32 = 34.;
const SLASH_FIRST_GROUP_HEIGHT: f32 = 22.;
const SLASH_GROUP_HEIGHT: f32 = 30.;
pub(super) const SLASH_MAX_HEIGHT: f32 = 256.;
const SLASH_FRAME_HEIGHT: f32 = 10.;
const NOTE_ROW_HEIGHT: f32 = 46.;
const QUERY_EMPTY_HEIGHT: f32 = 36.;
const QUERY_LIST_INSETS: f32 = 10.;
const QUERY_MAX_HEIGHT: f32 = 320.;
pub(super) const QUERY_SHADOW_X: f32 = if cfg!(windows) { 24. } else { 0. };
pub(super) const QUERY_SHADOW_TOP: f32 = if cfg!(windows) { 20. } else { 0. };
pub(super) const QUERY_SHADOW_BOTTOM: f32 = if cfg!(windows) { 24. } else { 0. };

pub(super) fn query_card_contains(viewport: Size<Pixels>, at: Point<Pixels>) -> bool {
    let x = at.x.as_f32() - QUERY_SHADOW_X;
    let y = at.y.as_f32() - QUERY_SHADOW_TOP;
    let width = viewport.width.as_f32() - 2. * QUERY_SHADOW_X;
    let height = viewport.height.as_f32() - QUERY_SHADOW_TOP - QUERY_SHADOW_BOTTOM;
    if x < 0. || y < 0. || x >= width || y >= height { return false; }
    let radius = tokens::MENU_RADIUS.min(width / 2.).min(height / 2.);
    let dx = x - x.clamp(radius, width - radius);
    let dy = y - y.clamp(radius, height - radius);
    dx * dx + dy * dy <= radius * radius
}

fn query_shadow(night: bool) -> Vec<BoxShadow> {
    [(if night { 0.18 } else { 0.08 }, 1., 3.),
     (if night { 0.20 } else { 0.10 }, 3., 9.)].into_iter()
        .map(|(alpha, offset, blur)| BoxShadow {
            inset: false, color: black().opacity(alpha), offset: point(px(0.), px(offset)),
            blur_radius: px(blur), spread_radius: px(-1.),
        }).collect()
}
const QUERY_HEADER_HEIGHT: f32 = 38.;
const QUERY_FOOTER_HEIGHT: f32 = 28.;
const CHROME_TARGET: f32 = 28.;
const HEADER_INSET: f32 = 10.;
pub(super) const HEADER_HEIGHT: f32 = 40.;
pub(super) const DELETED_NOTICE_LANE: f32 = 28.;
const HEADER_ACTIONS_WIDTH: f32 = 3. * CHROME_TARGET + 8.;
const HEADER_ACTIONS_RIGHT: f32 = HEADER_INSET + CHROME_TARGET + 4.;
const HEADER_TITLE_SIZE: f32 = 12.;
const HEADER_REVEAL_MS: u64 = 155;
const HEADER_HIDE_MS: u64 = 118;
const HEADER_TITLE_HANDOFF: f32 = 0.42;
const HEADER_TITLE_MIN_ALPHA: f32 = 0.16;
const HEADER_TRAVEL: f32 = 3.;
const CAPSULE_HEIGHT: f32 = 32.;
pub(super) const NOTES_SURFACE_RADIUS: f32 = 18.;
const FOOTER_INSET: f32 = 16.;
const FOOTER_BOTTOM: f32 = 8.;
pub(super) const FOOTER_HEIGHT: f32 = 48.;
pub(super) const FOOTER_CLEARANCE: f32 = FOOTER_HEIGHT + 24.;
pub(super) const CONTENT_HEIGHT_INSETS: f32 = HEADER_HEIGHT + FOOTER_CLEARANCE + 16. + 2.;

pub(super) fn editor_clear_bottom(viewport: Size<Pixels>) -> Pixels {
    (viewport.height - px(FOOTER_CLEARANCE)).max(px(HEADER_HEIGHT + 24.))
}
const STYLE_MENU_WIDTH: f32 = 180.;

struct FormatTray {
    height: f32,
    padding: f32,
    gap: f32,
}

impl FormatTray {
    fn for_viewport(viewport: Size<Pixels>) -> Self {
        let height = 36.;
        let toggle_edge = 1. + FOOTER_INSET + CHROME_TARGET
            + (height - CHROME_TARGET) / 2.;
        let available = viewport.width.as_f32() - 2. * (toggle_edge + 8.);
        let targets = TOOLS.len() as f32 * CHROME_TARGET;
        let expansion = ((available - targets - 2.) / 40.).clamp(0., 1.);
        Self { height, padding: 1. + 2. * expansion, gap: 6. * expansion }
    }

    fn width(&self) -> f32 {
        TOOLS.len() as f32 * CHROME_TARGET + (TOOLS.len() - 1) as f32 * self.gap
            + 2. * self.padding
    }

    fn top(&self) -> f32 {
        FOOTER_HEIGHT - FOOTER_BOTTOM - self.height
    }
}

fn chrome_fill(night: bool) -> Hsla {
    let material = tokens::NeutralMaterial::new(night);
    if night { material.control_hover() } else { material.well() }
}

fn vertical_film(top: u32, bottom: u32) -> Background {
    use gpui::{linear_color_stop, linear_gradient};
    linear_gradient(
        180.,
        linear_color_stop(rgb(top), 0.),
        linear_color_stop(rgb(bottom), 1.),
    )
}

pub(super) fn notes_film_colors(night: bool) -> (Hsla, Hsla) {
    let (top, bottom) = if night { (0x303236, 0x282b32) } else { (0xffffff, 0xf2f4f7) };
    (rgb(top).into(), rgb(bottom).into())
}

pub(super) fn notes_film(night: bool) -> Background {
    let (top, bottom) = notes_film_colors(night);
    gpui::linear_gradient(180., gpui::linear_color_stop(top, 0.), gpui::linear_color_stop(bottom, 1.))
}

enum CapsuleSurface {
    Header,
    Footer,
}

fn capsule_surface(night: bool, height: f32, surface: CapsuleSurface) -> Div {
    let inset = px(0.75);
    let radius = px(height / 2.);
    let (edge, rim, face, contact, shadow) = match (night, surface) {
        (false, CapsuleSurface::Header) => (
            vertical_film(0xe8eaee, 0xdce0e5), 0xffffff,
            vertical_film(0xfdfdfe, 0xf1f3f5), 0.04, 0.07,
        ),
        (false, CapsuleSurface::Footer) => (
            vertical_film(0xe5e7eb, 0xd3d7dd), 0xffffff,
            vertical_film(0xfbfcfd, 0xe9ecf0), 0.08, 0.14,
        ),
        (true, CapsuleSurface::Header) => (
            vertical_film(0x404249, 0x27292e), 0x42444a,
            vertical_film(0x383a40, 0x303239), 0.12, 0.16,
        ),
        (true, CapsuleSurface::Footer) => (
            vertical_film(0x404249, 0x202228), 0x454851,
            vertical_film(0x35373d, 0x2c2f35), 0.21, 0.28,
        ),
    };
    div()
        .absolute()
        .rounded(radius)
        .bg(edge)
        .shadow(vec![
            BoxShadow {
                inset: false,
                color: black().opacity(contact),
                offset: point(px(0.), px(1.2)),
                blur_radius: px(1.25),
                spread_radius: px(-0.35),
            },
            BoxShadow {
                inset: false,
                color: black().opacity(shadow),
                offset: point(px(0.), px(2.65)),
                blur_radius: px(4.),
                spread_radius: px(-1.9),
            },
        ])
        .child(div().absolute().inset(inset).rounded(radius - inset).bg(rgb(rim)))
        .child(
            div()
                .absolute()
                .inset(inset)
                .top(px(1.25))
                .bottom(px(1.6))
                .rounded(radius - inset)
                .bg(face),
        )
}

pub(super) fn pointer_fill(p: Palette, pressed: bool) -> Hsla {
    p.neutral.opacity(if pressed { 0.26 } else { 0.14 })
}

fn permanent_delete_ink(p: Palette) -> Hsla {
    rgb(if p.night { 0xff9195 } else { 0xb42c35 }).into()
}

pub(super) fn style_menu_anchor(panel: Panel, viewport: Size<Pixels>) -> Bounds<Pixels> {
    let tray = FormatTray::for_viewport(viewport);
    let width = viewport.width.as_f32();
    let tool_index = if panel == Panel::Headings { 0. } else { 5. };
    let left = ((width - tray.width()) / 2. + tray.padding + tool_index * (CHROME_TARGET + tray.gap))
        .clamp(FOOTER_INSET, (width - 1. - FOOTER_INSET - STYLE_MENU_WIDTH).max(FOOTER_INSET));
    Bounds::new(
        point(px(left), viewport.height - px(1. + FOOTER_BOTTOM + tray.height)),
        size(px(0.), px(tray.height)),
    )
}
fn matches_query(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|term| text.contains(term))
}
fn shortcut_caps(mut binding: &str) -> Vec<&str> {
    let mut caps = Vec::new();
    loop {
        let modifier = ["Ctrl+", "Alt+", "Shift+", "Win+", "⌃", "⌥", "⇧", "⌘"]
            .into_iter().find(|modifier| binding.starts_with(modifier));
        let Some(modifier) = modifier else { break; };
        caps.push(modifier.trim_end_matches('+'));
        binding = &binding[modifier.len()..];
    }
    if !binding.is_empty() { caps.push(binding); }
    caps
}

fn keycaps(keys: Vec<&str>, p: Palette) -> impl IntoElement {
    div().flex_none().w(px(82.)).flex().justify_end().gap(px(3.))
        .text_size(px(11.)).text_color(p.neutral)
        .children(keys.into_iter().map(|key| {
            div().flex_none().min_w(px(16.)).px(px(4.)).rounded(px(4.))
                .bg(chrome_fill(p.night)).text_align(TextAlign::Center)
                .line_height(px(16.)).child(key.to_owned())
        }))
}
fn matched_text(text: String, query: &str, p: Palette) -> StyledText {
    let terms = query.to_lowercase();
    let mut lower = String::new();
    let mut boundaries = Vec::new();
    for (start, ch) in text.char_indices() {
        for folded in ch.to_lowercase() {
            let at = lower.len();
            lower.push(folded);
            boundaries.push((at, lower.len(), start, start + ch.len_utf8()));
        }
    }
    let mut ranges = Vec::new();
    for term in terms.split_whitespace() {
        for (at, _) in lower.match_indices(term) {
            let start = boundaries
                .iter()
                .find(|b| b.0 <= at && b.1 > at)
                .map(|b| b.2);
            let end = boundaries
                .iter()
                .rev()
                .find(|b| b.0 < at + term.len() && b.1 >= at + term.len())
                .map(|b| b.3);
            if let (Some(start), Some(end)) = (start, end) {
                ranges.push(start..end);
            }
        }
    }
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(previous) = merged.last_mut().filter(|p| p.end >= range.start) {
            previous.end = previous.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    StyledText::new(text).with_highlights(merged.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                color: Some(p.primary_text()),
                background_color: Some(p.blue.opacity(0.12)),
                ..Default::default()
            },
        )
    }))
}

#[derive(Default)]
pub(super) struct Feedback {
    pointer_inside: bool,
    accessible_activation: bool,
    hover: Option<&'static str>,
    pressed: Option<&'static str>,
}
impl Feedback {
    pub(super) fn clear_controls(&mut self) {
        self.hover = None;
        self.pressed = None;
    }
}
#[derive(Clone, Copy)]
enum Command {
    New,
    Browse,
    Deleted,
    ToggleBar,
    Format(FormatAction),
}
impl Command {
    fn label(self, l: Language, expanded: bool) -> &'static str {
        match self {
            Self::New => l.text("新建笔记", "New note"),
            Self::Browse => l.text("浏览笔记", "Browse Notes"),
            Self::Deleted => l.text("最近删除", "Recently deleted"),
            Self::ToggleBar => {
                if expanded {
                    l.text("收起排版条", "Hide format bar")
                } else {
                    l.text("展开排版条", "Show format bar")
                }
            }
            Self::Format(action) => action.label(l),
        }
    }
    fn shortcut(self) -> &'static str {
        match self {
            Self::New => {
                if cfg!(target_os = "macos") {
                    "⌘N"
                } else {
                    "Ctrl+N"
                }
            }
            Self::Browse => {
                if cfg!(target_os = "macos") {
                    "⌘F"
                } else {
                    "Ctrl+F"
                }
            }
            Self::Format(action) => action.shortcut(),
            _ => "",
        }
    }
    fn group(self, l: Language) -> &'static str {
        match self {
            Self::New | Self::Browse | Self::Deleted | Self::ToggleBar => l.text("笔记", "Notes"),
            Self::Format(FormatAction::Paste | FormatAction::PastePlain) => l.text("编辑", "Edit"),
            Self::Format(
                FormatAction::ExportText | FormatAction::ExportMarkdown | FormatAction::Delete,
            ) => l.text("文件", "File"),
            Self::Format(FormatAction::PreviewImage | FormatAction::RemoveImage) => {
                l.text("图片", "Image")
            }
            _ => l.text("排版", "Format"),
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::New => "icons/plus.svg",
            Self::Browse => "icons/list.svg",
            Self::Deleted => "icons/archive-restore.svg",
            Self::ToggleBar => "icons/type.svg",
            Self::Format(action) => match action {
                FormatAction::Bold => "icons/bold.svg",
                FormatAction::Italic => "icons/italic.svg",
                FormatAction::Paragraph => "icons/pilcrow.svg",
                FormatAction::Heading => "icons/heading-1.svg",
                FormatAction::Heading2 => "icons/heading-2.svg",
                FormatAction::Heading3 => "icons/heading-3.svg",
                FormatAction::Bullets => "icons/list.svg",
                FormatAction::Numbers => "icons/list-ordered.svg",
                FormatAction::Task => "icons/list-todo.svg",
                FormatAction::Link => "icons/link.svg",
                FormatAction::Image => "icons/image-plus.svg",
                FormatAction::PreviewImage => "icons/image.svg",
                FormatAction::RemoveImage => "icons/image-off.svg",
                FormatAction::ExportText => "icons/file-text.svg",
                FormatAction::ExportMarkdown => "icons/file-code.svg",
                FormatAction::Delete => "icons/trash.svg",
                FormatAction::Paste => "icons/clipboard-paste.svg",
                FormatAction::PastePlain => "icons/clipboard-type.svg",
            },
        }
    }
}
pub(super) struct NoteRow {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) modified: u64,
    created: u64,
    current: bool,
    pinned: bool,
    pending: Option<notes::store::ListChange>,
}

struct Formatting {
    bold: bool,
    italic: bool,
    link: bool,
    paragraph: bool,
    heading: bool,
    heading_level: Option<u8>,
    bullets: bool,
    numbers: bool,
    task: bool,
}
impl Formatting {
    fn contains(&self, a: FormatAction) -> bool {
        match a {
            FormatAction::Bold => self.bold,
            FormatAction::Italic => self.italic,
            FormatAction::Link => self.link,
            FormatAction::Paragraph => self.paragraph,
            FormatAction::Heading => self.heading && self.heading_level == Some(1),
            FormatAction::Heading2 => self.heading && self.heading_level == Some(2),
            FormatAction::Heading3 => self.heading && self.heading_level == Some(3),
            FormatAction::Bullets => self.bullets,
            FormatAction::Numbers => self.numbers,
            FormatAction::Task => self.task,
            _ => false,
        }
    }
}
#[derive(Clone, Copy)]
enum Tool {
    Headings,
    Bold,
    Italic,
    Link,
    Image,
    Lists,
    Task,
}
const TOOLS: [Tool; 7] = [
    Tool::Headings,
    Tool::Bold,
    Tool::Italic,
    Tool::Link,
    Tool::Image,
    Tool::Lists,
    Tool::Task,
];

impl NotesWindow {
    fn pointer_inside(&self, w: &Window) -> bool {
        #[cfg(windows)]
        { self.native_pointer.as_ref().map_or_else(|| w.is_window_hovered(), |_| self.feedback.pointer_inside) }
        #[cfg(not(windows))]
        { let _ = w; self.feedback.pointer_inside }
    }

    pub(super) fn slash_actions(&self) -> Vec<FormatAction> {
        let filter = self.slash.as_ref().map_or("", |s| s.filter.as_str());
        [FormatAction::Paragraph, FormatAction::Heading, FormatAction::Heading2,
         FormatAction::Heading3, FormatAction::Bold, FormatAction::Italic, FormatAction::Link,
         FormatAction::Bullets, FormatAction::Numbers, FormatAction::Task, FormatAction::Image]
            .into_iter()
            .filter(|a| {
                matches_query(
                    &format!(
                        "{} {}",
                        a.label(Language::Chinese),
                        a.label(Language::English)
                    ),
                    filter,
                )
            })
            .collect()
    }

    fn slash_group(&self, action: FormatAction) -> &'static str {
        let l = self.language;
        match action {
            FormatAction::Paragraph | FormatAction::Heading | FormatAction::Heading2 | FormatAction::Heading3 =>
                l.text("标题与正文", "Headings & text"),
            FormatAction::Bold | FormatAction::Italic | FormatAction::Link => l.text("行内格式", "Inline"),
            FormatAction::Bullets | FormatAction::Numbers | FormatAction::Task => l.text("列表", "Lists"),
            _ => l.text("插入", "Insert"),
        }
    }

    pub(super) fn slash_height(&self, grouped: bool, limit: Pixels) -> Pixels {
        let mut height = px(SLASH_FRAME_HEIGHT);
        let mut previous_group = "";
        for action in self.slash_actions() {
            let group = self.slash_group(action);
            let heading = grouped && group != previous_group;
            let step = px(SLASH_ROW_HEIGHT + if !heading { 0. } else if previous_group.is_empty() {
                SLASH_FIRST_GROUP_HEIGHT
            } else {
                SLASH_GROUP_HEIGHT
            });
            if height + step > limit { break; }
            height += step;
            previous_group = group;
        }
        height.max(px(48.)).min(limit)
    }
    pub(super) fn slash_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = self.slash_actions().len();
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.cancel_slash(),
            "up" | "down" if count > 0 => {
                let context = self.slash.as_mut().unwrap();
                context.selected = if key == "up" {
                    (context.selected + count - 1) % count
                } else {
                    (context.selected + 1) % count
                };
                self.menu_scroll.scroll_to_item(context.selected);
            }
            "enter" | "tab" if count > 0 => self.confirm_slash(w, cx),
            "enter" | "tab" => {
                self.cancel_slash();
                return false;
            }
            _ => return false,
        }
        cx.notify();
        cx.stop_propagation();
        true
    }
    pub(super) fn confirm_slash(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if w.window_handle() != self.handle {
            self.on_editor(w, cx, Self::confirm_slash);
            return;
        }
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        self.sync_slash(false, w);
        let Some(action) = self
            .slash
            .as_ref()
            .and_then(|s| self.slash_actions().get(s.selected).copied())
        else {
            return;
        };
        if !self.format_enabled(action) {
            return;
        }
        if action == FormatAction::Image {
            self.choose_image(w, cx);
            window_focus(self, w, cx);
            cx.notify();
            return;
        }
        let Some(context) = self.slash.take() else {
            return;
        };
        if action == FormatAction::Link {
            self.panel(Panel::Link, w, cx);
            self.slash = Some(context);
            return;
        }
        let range = self
            .current
            .editor
            .bookmarked(context.bookmark)
            .map(model::Selection::range);
        self.current.editor.forget_bookmark(context.bookmark);
        if let (Some(range), Some(command)) = (range, action.native()) {
            let result = self.current.editor.command_replacing(range, command);
            window_focus(self, w, cx);
            self.changed("slash_command", result, w, cx);
        }
    }
    pub(super) fn slash_menu(&self, alpha: f32, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.slash.as_ref().unwrap();
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let width = (f32::from(w.viewport_size().width) - 24.).min(264.);
        let desired = self.slash_height(false, px(188.)).as_f32();
        let (anchor, line) = context.anchor.unwrap_or((point(px(20.), px(60.)), px(22.)));
        let x = f32::from(anchor.x).clamp(
            12.,
            (f32::from(w.viewport_size().width) - width - 12.).max(12.),
        );
        let top = 44.;
        let bottom = f32::from(editor_clear_bottom(w.viewport_size())) + 20.;
        let below = f32::from(anchor.y + line).max(top) + 6.;
        let above = (f32::from(anchor.y) - 6.).min(bottom);
        let below_space = (bottom - below).max(0.);
        let above_space = (above - top).max(0.);
        let use_below =
            below_space >= desired || (above_space < desired && below_space >= above_space);
        let height = desired.min(if use_below { below_space } else { above_space });
        let y = if use_below { below } else { above - height };
        let native = w.window_handle() != self.handle;
        let (x, y, width, height) = if native {
            (0., 0., w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32())
        } else { (x, y, width, height) };
        let frame = div()
            .id("notes-slash-menu")
            .opacity(alpha.max(0.001))
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .rounded(px(tokens::MENU_RADIUS))
            .border_1()
            .border_color(material.control_edge())
            .bg(p.surface)
            .shadow(material.menu_shadow())
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut menu = div()
            .id("notes-slash-options")
            .size_full()
            .p(px(4.))
            .pr(px(10.))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .role(Role::ListBox)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let actions = self.slash_actions();
        if actions.is_empty() {
            menu = menu.child(
                div()
                    .h(px(38.)).flex().items_center()
                    .px(px(8.))
                    .text_size(px(13.))
                    .text_color(p.neutral)
                    .child(self.language.text("没有匹配的格式", "No matching formats")),
            );
        }
        let mut previous_group = "";
        for (index, action) in actions.into_iter().enumerate() {
            let group = self.slash_group(action);
            let group_changed = native && group != previous_group;
            let first_group = previous_group.is_empty();
            previous_group = group;
            let disabled = !self.format_enabled(action);
            let color = if disabled { p.disabled_text() } else { p.primary_text() };
            let button = gpui_base::Button::new(("notes-slash-action", index))
                .focusable(false)
                .disabled(disabled)
                .w_full()
                .h(px(SLASH_ROW_HEIGHT)).flex_none()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .role(Role::ListBoxOption)
                .aria_selected(context.selected == index)
                .text_size(px(13.))
                .text_color(color)
                .when(context.selected == index, |s| {
                    s.bg(p.neutral.opacity(0.12))
                })
                .when(!disabled, |s| s.cursor_pointer()
                    .hover(move |s| s.bg(pointer_fill(p, false)))
                    .active(move |s| s.bg(pointer_fill(p, true))))
                .child(div().w(px(16.)).flex_none().flex().justify_center().child(
                    svg().path(Command::Format(action).icon()).size(px(15.)).text_color(color),
                ))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(action.label(self.language)),
                )
                .child(
                    keycaps(shortcut_caps(action.shortcut()), p),
                )
                .when(!disabled, |s| s.on_hover(cx.listener(move |v, inside, _, cx| {
                    if *inside {
                        if let Some(s) = &mut v.slash {
                            s.selected = index;
                        }
                        cx.notify();
                    }
                })))
                .on_click(cx.listener(move |v, _, w, cx| {
                    let Some(bookmark) = v.slash.as_ref().map(|s| s.bookmark) else { return; };
                    v.on_editor(w, cx, move |v, w, cx| {
                        if let Some(s) = &mut v.slash && s.bookmark == bookmark {
                            s.selected = index;
                            v.confirm_slash(w, cx);
                        }
                    });
                }));
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let button = {
                let selected = context.selected == index;
                let bounds = self.chrome_bounds.clone();
                button.on_prepaint(move |rect, _, _| {
                    if selected {
                        bounds.borrow_mut().insert("slash-selected", rect);
                    }
                })
            };
            menu = menu.child(div().flex_none().when(group_changed, |s| s.child(
                div().h(px(if first_group { SLASH_FIRST_GROUP_HEIGHT } else { SLASH_GROUP_HEIGHT }))
                    .px(px(8.)).flex_none().flex().flex_col().justify_end()
                    .when(!first_group, |s| s.pt(px(4.)).child(
                        div().h(px(1.)).bg(material.control_edge()),
                    ))
                    .child(div().h(px(SLASH_FIRST_GROUP_HEIGHT)).flex().items_center()
                        .text_size(px(11.)).text_color(p.neutral).child(group)),
            )).child(button));
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        {
            let mut bounds = self.chrome_bounds.borrow_mut();
            bounds.insert(
                "slash-requested",
                Bounds::new(point(px(x), px(y)), size(px(width), px(height))),
            );
            bounds.insert(
                "slash-render-anchor",
                Bounds::new(anchor, size(px(0.), line)),
            );
        }
        let frame = frame.child(menu).child(div().absolute().inset_0().child(
            gpui_base::Scrollbar::vertical(&self.menu_scroll)
                .id("notes-slash-scrollbar").mode(gpui_base::ScrollbarMode::Always)
                .styles(move |s| s
                    .track(|s| s.width(px(9.)).bg(transparent_black()).border_color(transparent_black()))
                    .thumb(|s| s.width(px(3.)).inset(px(3.)).radius(px(1.5)).bg(p.neutral.opacity(0.65)))),
        ));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let frame = {
            let bounds = self.chrome_bounds.clone();
            frame.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert("slash-menu", rect);
            })
        };
        frame.into_any_element()
    }
    pub(super) fn query_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.permanent_prompt || (!self.panel.query() && self.panel != Panel::Link) {
            return;
        }
        let input_focused = self.field.read(cx).focus_handle(cx).is_focused(w);
        let composing = self
            .field
            .update(cx, |f, cx| f.marked_text_range(w, cx).is_some());
        if composing {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if key == "escape" {
            self.panel(Panel::Editor, w, cx);
            cx.stop_propagation();
            return;
        }
        if primary {
            match key {
                "f" => self.panel(Panel::Browse, w, cx),
                "n" => self.new_note(w, cx),
                "k" => self.panel(Panel::Link, w, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if !input_focused {
            return;
        }
        if self.panel == Panel::Link {
            if key == "enter" {
                self.apply_link(w, cx);
                cx.stop_propagation();
            }
            return;
        }
        let count = self.query_count();
        match key {
            "down" if count > 0 => {
                self.menu_cursor = (self.menu_cursor + 1) % count;
            }
            "up" if count > 0 => {
                self.menu_cursor = (self.menu_cursor + count - 1) % count;
            }
            "enter" => self.confirm_query(w, cx),
            _ => return,
        }
        self.menu_scroll.scroll_to_item(self.menu_cursor);
        cx.notify();
        cx.stop_propagation();
    }
    fn apply_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if w.window_handle() != self.handle {
            if !self.query_composing(w, cx) { self.on_editor(w, cx, Self::apply_link); }
            return;
        }
        if self.panel != Panel::Link {
            return;
        }
        if self
            .field
            .update(cx, |f, cx| f.marked_text_range(w, cx).is_some())
        {
            return;
        }
        let link = self.field.read(cx).value().to_string();
        let result = if let Some(range) = self
            .slash
            .as_ref()
            .and_then(|s| self.current.editor.bookmarked(s.bookmark))
            .map(model::Selection::range)
        {
            self.current
                .editor
                .command_replacing(range, model::FormatCommand::Link(Some(link)))
        } else {
            self.current.editor.link(Some(link))
        };
        if result.is_ok() {
            self.panel(Panel::Editor, w, cx);
        }
        self.changed("link", result, w, cx);
    }
    fn age(&self, modified: u64) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let minutes = now.saturating_sub(modified) / 60000;
        if minutes == 0 {
            self.language.text("刚刚", "Now").into()
        } else if minutes < 60 {
            format!("{minutes}m")
        } else if minutes < 1440 {
            format!("{}h", minutes / 60)
        } else {
            format!("{}d", minutes / 1440)
        }
    }
    pub(super) fn query_height(&self, panel: Panel) -> Pixels {
        let frame = QUERY_HEADER_HEIGHT + QUERY_FOOTER_HEIGHT + QUERY_LIST_INSETS;
        let max_list = QUERY_MAX_HEIGHT - frame;
        let mut height = 0.;
        match panel {
            Panel::Link => height = 72.,
            Panel::Format => {
                let mut group = None;
                for command in self.commands() {
                    let next = Some(command.group(self.language));
                    let step = COMMAND_ROW_HEIGHT + if group != next { COMMAND_GROUP_HEIGHT } else { 0. };
                    if height + step > max_list { break; }
                    height += step;
                    group = next;
                }
            }
            Panel::Browse | Panel::Deleted => {
                height = (self.note_rows(panel == Panel::Deleted).len() as f32)
                    .min((max_list / NOTE_ROW_HEIGHT).floor()) * NOTE_ROW_HEIGHT;
            }
            _ => {}
        }
        px((frame + height.max(QUERY_EMPTY_HEIGHT)
            + if self.error_text().is_some() { 38. } else { 0. }).min(QUERY_MAX_HEIGHT))
    }
    pub(super) fn query_panel(
        &self,
        panel: Panel,
        open: bool,
        query_composing: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.language;
        let material = tokens::NeutralMaterial::new(p.night);
        let polished = matches!(panel, Panel::Browse | Panel::Deleted | Panel::Format);
        let separator = if polished && !p.night { p.neutral.opacity(0.17) } else { material.control_edge() };
        let commands = if panel == Panel::Format {
            self.commands()
        } else {
            Vec::new()
        };
        let rows = if matches!(panel, Panel::Browse | Panel::Deleted) {
            self.note_rows(panel == Panel::Deleted)
        } else {
            Vec::new()
        };
        let count = if panel == Panel::Format {
            commands.len()
        } else {
            rows.len()
        };
        let native = w.window_handle() != self.handle;
        let field_focused = open && self.field.read(cx).focus_handle(cx).is_focused(w);
        let header = div()
            .h(px(QUERY_HEADER_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(12.))
            .border_b_1()
            .border_color(if field_focused { p.blue.opacity(if polished { 0.38 } else { 0.65 }) } else { separator })
            .child(svg().path(match panel {
                Panel::Link => "icons/link.svg",
                Panel::Deleted => "icons/trash.svg",
                _ => "icons/search.svg",
            })
                .flex_none().size(px(14.)).text_color(p.neutral));
        let mut header = if open {
            header.child(Input::new(&self.field).appearance(false).h_full().min_w_0().flex_1())
        } else {
            header.child(div().px(px(8.)).min_w_0().truncate().text_size(px(13.)).child(self.query.clone()))
        };
        if matches!(panel, Panel::Browse | Panel::Deleted) {
            use notes::preferences::SortOrder;
            let label = match self.reading.sort_order {
                SortOrder::Modified => l.text("最近修改", "Last edited"),
                SortOrder::Created => l.text("最近创建", "Newest created"),
                SortOrder::Title => l.text("按标题", "By title"),
            };
            let sort = gpui_base::Button::new("notes-sort")
                .accessibility_label(format!("{} {label}", l.text("切换排序，当前", "Change sort, current order")))
                .disabled(!open || query_composing)
                .flex_none()
                .h(px(26.))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(tokens::CONTROL_RADIUS))
                .border_1()
                .border_color(transparent_black())
                .focus(move |s| s.border_color(p.blue))
                .when(open && !query_composing, |s| s.cursor_pointer()
                    .hover(move |s| s.bg(pointer_fill(p, false)))
                    .active(move |s| s.bg(pointer_fill(p, true))))
                .text_size(px(11.))
                .text_color(p.neutral)
                .child(svg().path("icons/list-ordered.svg").size(px(12.)).text_color(p.neutral))
                .child(label)
                .capture_any_mouse_down(cx.listener(|v, _, w, cx| {
                    if v.query_composing(w, cx) {
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .on_click(cx.listener(move |v, event, w, cx| {
                    if v.panel != panel || v.query_composing(w, cx) { return; }
                    v.cycle_sort(cx);
                    if matches!(event, ClickEvent::Mouse(_)) {
                        w.focus(&v.field.read(cx).focus_handle(cx), cx);
                    }
                }));
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let sort = {
                let bounds = self.chrome_bounds.clone();
                sort.on_prepaint(move |at, _, _| { bounds.borrow_mut().insert("query-sort", at); })
            };
            header = header.pr(px(8.)).child(sort);
        }
        let mut card = div()
            .id("notes-query-panel")
            .track_focus(&self.menu_focus.clone().tab_index(0).tab_stop(false))
            .tab_group()
            .tab_stop(false)
            .w(if native { w.viewport_size().width - px(if polished { 2. * QUERY_SHADOW_X } else { 0. }) } else { px((f32::from(w.viewport_size().width) - 32.).min(480.)) })
            .h(if native { w.viewport_size().height - px(if polished { QUERY_SHADOW_TOP + QUERY_SHADOW_BOTTOM } else { 0. }) } else {
                self.query_height(panel).min((w.viewport_size().height - px(64.)).max(px(160.)))
            })
            .flex()
            .flex_col()
            .rounded(px(tokens::MENU_RADIUS))
            .border_1()
            .border_color(separator)
            .bg(if polished { p.surface } else { material.menu_fill() })
            .shadow(if polished {
                if native && cfg!(target_os = "macos") { Vec::new() } else { query_shadow(p.night) }
            } else { material.menu_shadow() })
            .when(open, |s| {
                s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(header);
        if panel == Panel::Link {
            card = card.child(
                div()
                    .p(px(8.))
                    .child(self.menu_item(
                        "apply-link",
                        l.text("应用链接", "Apply link").into(),
                        cx,
                        Self::apply_link,
                    ))
                    .child(self.menu_item(
                        "remove-link",
                        l.text("移除链接", "Remove link").into(),
                        cx,
                        |v, w, cx| {
                            if v.field
                                .update(cx, |f, cx| f.marked_text_range(w, cx).is_some())
                            {
                                return;
                            }
                            if v.panel != Panel::Link {
                                return;
                            }
                            v.on_editor(w, cx, |v, w, cx| {
                                let r = v.current.editor.link(None);
                                v.panel(Panel::Editor, w, cx);
                                v.changed("unlink", r, w, cx);
                            });
                        },
                    )),
            );
        } else {
            let mut results = div()
                .id("notes-query-results")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.menu_scroll)
                .p(px(4.))
                .flex()
                .flex_col();
            if count == 0 {
                results = results.child(
                    div()
                        .h(px(if polished { QUERY_EMPTY_HEIGHT } else { 48. }))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .text_color(p.neutral)
                        .child(l.text(
                            if panel == Panel::Format {
                                "没有匹配的动作"
                            } else if panel == Panel::Deleted {
                                if self.query.trim().is_empty() { "最近删除为空" } else { "没有匹配的已删除笔记" }
                            } else {
                                "没有匹配的笔记"
                            },
                            if panel == Panel::Format {
                                "No matching actions"
                            } else if panel == Panel::Deleted {
                                if self.query.trim().is_empty() { "Recently Deleted is empty" } else { "No matching deleted notes" }
                            } else {
                                "No matching notes"
                            },
                        )),
                );
            }
            let mut group = "";
            for (index, command) in commands.into_iter().enumerate() {
                let next = command.group(l);
                let heading = next != group;
                group = next;
                let button = self.query_command_row(command, index, count, open, query_composing, cx);
                results = results.child(
                    div()
                        .flex_none()
                        .when(heading, |s| {
                            s.child(
                                div()
                                    .h(px(COMMAND_GROUP_HEIGHT))
                                    .flex_none()
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .when(index > 0, |s| s.border_t_1().border_color(separator))
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(p.neutral)
                                    .child(next),
                            )
                        })
                        .child(button),
                );
            }
            for (index, row) in rows.into_iter().enumerate() {
                results = results.child(self.note_list_row(panel, row, index, open && !query_composing, cx));
            }
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let results = {
                let bounds = self.chrome_bounds.clone();
                results.on_prepaint(move |rect, _, _| {
                    bounds.borrow_mut().insert("query-results", rect);
                })
            };
            card = card.child(results);
        }
        if let Some((source, error)) = self.error_feedback() {
            card = card.child(self.feedback_strip("query-feedback-action", source, error, cx));
        }
        card.child(
            div()
                .h(px(QUERY_FOOTER_HEIGHT))
                .flex_none()
                .px(px(10.))
                .border_t_1()
                .border_color(separator)
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(11.))
                .text_color(p.neutral)
                .child(if matches!(panel, Panel::Browse | Panel::Deleted) {
                    let button = gpui_base::Button::new("query-mode")
                        .focusable(true)
                        .disabled(!open)
                        .h(px(22.)).px(px(4.)).flex_none()
                        .rounded(px(tokens::CONTROL_RADIUS)).border_1().border_color(transparent_black())
                        .focus(move |s| s.border_color(p.blue))
                        .when(open, |s| s.cursor_pointer()
                            .hover(move |s| s.bg(pointer_fill(p, false)))
                            .active(move |s| s.bg(pointer_fill(p, true))))
                        .text_size(px(11.))
                        .text_color(p.neutral)
                        .child(l.text(
                            if panel == Panel::Browse {
                                "最近删除"
                            } else {
                                "返回笔记"
                            },
                            if panel == Panel::Browse {
                                "Recently deleted"
                            } else {
                                "Back to notes"
                            },
                        ))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            v.panel(
                                if panel == Panel::Browse {
                                    Panel::Deleted
                                } else {
                                    Panel::Browse
                                },
                                w,
                                cx,
                            )
                        }));
                    #[cfg(all(feature = "notes-fixture", debug_assertions))]
                    let button = self.fixture_feedback_target(button, "query-mode");
                    button.into_any_element()
                } else {
                    div().into_any_element()
                })
                .child(div().flex_1().min_w_0().truncate().text_align(TextAlign::Right).child(
                    if panel == Panel::Link {
                        l.text("↵ 应用 · Esc 返回", "↵ Apply · Esc Back")
                            } else if panel == Panel::Format {
                        l.text("↑↓ 选择 · ↵ 执行 · Esc 返回", "↑↓ Select · ↵ Run · Esc Back")
                    } else if panel == Panel::Deleted {
                        l.text("↑↓ 选择 · ↵ 恢复 · Esc 返回", "↑↓ Select · ↵ Restore · Esc Back")
                    } else {
                        l.text("↑↓ 选择 · ↵ 打开 · Esc 返回", "↑↓ Select · ↵ Open · Esc Back")
                    }
                )),
        )
        .focus_trap("notes-query-trap", &self.menu_focus)
        .into_any_element()
    }
    fn query_command_row(
        &self,
        command: Command,
        index: usize,
        count: usize,
        open: bool,
        query_composing: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let l = self.language;
        let _ = count;
        let disabled = self.current.editor.is_locked()
            || self.current.editor.composing()
            || query_composing
            || !open
            || matches!(command,Command::Format(a) if !self.format_enabled(a));
        let danger = matches!(command, Command::Format(FormatAction::Delete));
        let keys = shortcut_caps(command.shortcut());
        let label = command.label(l, self.format_bar);
        let accessible = if keys.is_empty() { label.to_owned() } else {
            format!("{label}, {}", keys.iter().map(|key| match *key {
                "⌘" => l.text("命令键", "Command"),
                "⇧" => "Shift",
                "⌃" | "Ctrl" => "Control",
                "⌥" => "Option",
                key => key,
            }).collect::<Vec<_>>().join(" + "))
        };
        let button = gpui_base::Button::new(("notes-action", index))
            .focusable(false)
            .disabled(disabled)
            .accessibility_label(accessible)
            .w_full()
            .h(px(COMMAND_ROW_HEIGHT))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(tokens::CONTROL_RADIUS))
            .role(Role::ListBoxOption)
            .aria_selected(self.menu_cursor == index)
            .text_size(px(13.))
            .text_color(if disabled {
                p.disabled_text()
            } else if danger {
                p.red
            } else {
                p.primary_text()
            })
            .when(self.menu_cursor == index, |s| {
                s.bg(p.blue.opacity(0.12)).aria_active_descendant()
            })
            .when(!disabled, |s| s.cursor_pointer()
                .hover(move |s| s.bg(p.surface.blend(p.blue.opacity(0.12)).blend(pointer_fill(p, false))))
                .active(move |s| s.bg(p.surface.blend(p.blue.opacity(0.12)).blend(pointer_fill(p, true)))))
            .child(
                svg()
                    .path(command.icon())
                    .flex_none()
                    .size(px(14.))
                    .text_color(if disabled { p.disabled_text() } else if danger { p.red } else { p.neutral }),
            )
            .child(div().flex_1().min_w_0().truncate().child(matched_text(
                label.into(),
                &self.query,
                p,
            )))
            .child(keycaps(keys, p))
            .when(!disabled, |s| s.on_hover(cx.listener(move |v, inside, _, cx| {
                if *inside {
                    v.menu_cursor = index;
                    cx.notify();
                }
            })))
            .on_click(cx.listener(move |v, _, w, cx| {
                if open {
                    v.command(command, w, cx);
                }
            }));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let button = {
            let bounds = self.chrome_bounds.clone();
            let selected = self.menu_cursor == index;
            button.on_prepaint(move |rect, _, _| {
                if selected { bounds.borrow_mut().insert("query-selected-result", rect); }
                if index == 0 {
                    bounds.borrow_mut().insert("query-first-action", rect);
                }
                if index + 1 == count {
                    bounds.borrow_mut().insert("query-last-action", rect);
                }
            })
        };
        button.into_any_element()
    }

    fn note_list_row(
        &self,
        panel: Panel,
        row: NoteRow,
        index: usize,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use notes::store::ListChange;
        let p = self.palette();
        let l = self.language;
        let deleted = panel == Panel::Deleted;
        let selected = self.menu_cursor == index;
        let title = if row.title.is_empty() { l.text("新笔记", "New note").to_owned() } else { row.title };
        let modified = format!("{} {}", l.text("修改于", "Edited"), self.age(row.modified));
        let active = enabled && !self.current.editor.is_locked() && !self.current.editor.composing();
        let body_enabled = active && !matches!(row.pending, Some(ListChange::Trash(_)));
        let id = row.id;
        let open_id = id.clone();
        let body = gpui_base::Button::new(SharedString::from(format!("note-open-{id}")))
            .focusable(false)
            .disabled(!body_enabled)
            .accessibility_label(format!("{title}, {modified}{}{}",
                if row.current { l.text("，当前", ", Current") } else { "" },
                if row.pinned && !deleted { l.text("，已置顶", ", Pinned") } else { "" }))
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .when(selected, |s| s.aria_active_descendant())
            .flex_1().min_w_0().h_full().pl(px(10.))
            .rounded(px(tokens::CONTROL_RADIUS))
            .when(body_enabled, |s| s.cursor_pointer().active(move |s| s.bg(pointer_fill(p, true))))
            .flex().flex_col().justify_center().items_start().gap(px(2.))
            .child(div().w_full().truncate().text_size(px(13.)).font_weight(FontWeight::MEDIUM)
                .child(matched_text(title.clone(), &self.query, p)))
            .child(div().w_full().flex().items_center().gap(px(6.))
                .text_size(px(11.)).line_height(px(15.)).text_color(p.neutral)
                .child(div().min_w_0().truncate().child(modified))
                .when(row.current, |line| line.child(div().flex_none().px(px(4.)).rounded(px(4.))
                    .bg(chrome_fill(p.night)).child(l.text("当前", "Current")))))
            .on_click(cx.listener(move |v, _, w, cx| {
                if v.panel != panel || v.query_composing(w, cx) { return; }
                if deleted {
                    v.restore(open_id.clone(), w, cx);
                } else {
                    v.request_switch(SwitchRequest::Note(open_id.clone()), w, cx);
                }
            }));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let body = if selected {
            let bounds = self.chrome_bounds.clone();
            body.on_prepaint(move |at, _, _| { bounds.borrow_mut().insert("query-browse-open", at); })
        } else { body };

        let mut controls = div().w(px(if deleted { 31. } else { 60. }))
            .flex_none().flex().items_center().justify_end().gap(px(4.)).pr(px(6.));
        if deleted && selected && enabled {
            let label = l.text("永久删除…", "Delete permanently…");
            let note_id = id.clone();
            let ring = p.blue;
            let button_enabled = active && self.can_permanently_delete();
            let button = gpui_base::Button::new(SharedString::from(format!("permanent-delete-{id}")))
                .track_focus(&self.note_row_focus[1])
                .size(px(25.)).flex_none()
                .rounded(px(tokens::CONTROL_RADIUS)).border_1().border_color(transparent_black())
                .focus(move |s| s.border_color(ring))
                .disabled(!button_enabled)
                .when(button_enabled, |s| s.cursor_pointer()
                    .hover(move |s| s.bg(pointer_fill(p, false)))
                    .active(move |s| s.bg(pointer_fill(p, true))))
                .accessibility_label(format!("{label} · {title}"))
                .child(svg().path("icons/trash.svg").size(px(14.)).text_color(permanent_delete_ink(p)))
                .when(button_enabled, |s| s.tooltip(move |_, cx| cx.new(|_| NotesTooltip { label: label.into(), night: p.night }).into()))
                .on_click(cx.listener(move |v, _, w, cx| v.permanently_delete(note_id.clone(), w, cx)));
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let button = {
                let bounds = self.chrome_bounds.clone();
                button.on_prepaint(move |at, _, _| { bounds.borrow_mut().insert("query-permanent-delete", at); })
            };
            controls = controls.child(button);
        } else if !deleted && selected && enabled {
            let pin_label = if row.pinned { l.text("取消置顶", "Unpin") } else { l.text("置顶笔记", "Pin note") };
            let delete_label = l.text("移到最近删除", "Move to Recently deleted");
            for (slot, label, glyph, action) in [
                (0, pin_label, if row.pinned { "icons/pin-off.svg" } else { "icons/pin.svg" }, Some(!row.pinned)),
                (1, delete_label, "icons/trash.svg", None),
            ] {
                let note_id = id.clone();
                let color = if slot == 0 && row.pinned { p.blue } else { p.neutral };
                let ring = p.blue;
                let button_enabled = active && row.pending.is_none();
                let button = gpui_base::Button::new(SharedString::from(format!("note-row-{slot}-{id}")))
                    .track_focus(&self.note_row_focus[slot])
                    .size(px(25.)).flex_none().flex().items_center().justify_center()
                    .rounded(px(tokens::CONTROL_RADIUS)).border_1().border_color(transparent_black())
                    .focus(move |s| s.border_color(ring))
                    .disabled(!button_enabled)
                    .when(button_enabled, |s| s.cursor_pointer()
                        .hover(move |s| s.bg(pointer_fill(p, false)))
                        .active(move |s| s.bg(pointer_fill(p, true))))
                    .accessibility_label(format!("{label} · {title}"))
                    .child(svg().path(glyph).size(px(14.)).text_color(color))
                    .capture_any_mouse_down(cx.listener(|v, _, w, cx| {
                        if v.query_composing(w, cx) {
                            w.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(move |v, event, w, cx| {
                        if v.panel != Panel::Browse || v.query_composing(w, cx) { return; }
                        if action.is_none() || matches!(event, ClickEvent::Mouse(_)) {
                            w.focus(&v.field.read(cx).focus_handle(cx), cx);
                        }
                        let id = note_id.clone();
                        v.on_editor(w, cx, move |v, w, cx| v.change_browse_note(&id, action, w, cx));
                    }));
                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                let button = {
                    let bounds = self.chrome_bounds.clone();
                    button.on_prepaint(move |at, _, _| { bounds.borrow_mut().insert(if slot == 0 { "query-pin" } else { "query-trash" }, at); })
                };
                controls = controls.child(button);
            }
        } else if !deleted && row.pinned {
            controls = controls.child(div().mr(px(29.)).size(px(25.)).flex().items_center().justify_center()
                .child(svg().path("icons/pin.svg").size(px(12.)).text_color(p.neutral)));
        }

        let wrapper = div().id(SharedString::from(format!("browse-row-{id}")))
            .h(px(NOTE_ROW_HEIGHT)).flex_none().flex().items_center().gap(px(4.))
            .rounded(px(tokens::CONTROL_RADIUS))
            .when(selected, |s| s.bg(p.blue.opacity(0.12)))
            .when(body_enabled, |s| s.hover(move |s| s.bg(p.surface.blend(p.blue.opacity(0.12)).blend(p.neutral.opacity(0.07))))
                .on_hover(cx.listener(move |v, inside, w, cx| {
                if *inside && !v.note_row_focus.iter().any(|focus| focus.is_focused(w)) {
                    v.menu_cursor = index;
                    cx.notify();
                }
            })))
            .child(body).child(controls);
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let wrapper = if selected {
            let bounds = self.chrome_bounds.clone();
            wrapper.on_prepaint(move |at, _, _| { bounds.borrow_mut().insert("query-selected-result", at); })
        } else { wrapper };
        wrapper.into_any_element()
    }

    fn feedback_strip(
        &self,
        id: &'static str,
        source: FeedbackSource,
        error: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let retry = source == FeedbackSource::Save
            && (self.save_can_retry() || self.save_task.is_some());
        let l = self.language;
        let (summary, has_details) = match (source, error.as_str()) {
            (FeedbackSource::Save, _) if self.all_sessions().any(Session::dirty) => (
                l.text("保存失败，改动已保留。", "Save failed. Your edits are kept."),
                true,
            ),
            (FeedbackSource::Save, _) => (l.text("保存失败。", "Save failed."), true),
            (FeedbackSource::Import, notes::store::UNSUPPORTED_IMAGE) => (
                l.text("图片格式不支持，请换一张。", "Unsupported image. Choose another."),
                false,
            ),
            (FeedbackSource::Import, _) => (
                l.text("图片未导入，请重试。", "Image not imported. Try again."),
                true,
            ),
            (FeedbackSource::Export, notes::export::EXPORT_FOLDER_REQUIRED) => (
                l.text("导出失败，请选择文件夹。", "Export failed. Choose a folder."),
                false,
            ),
            (FeedbackSource::Export, _) => (
                l.text("笔记未导出，请重试。", "Note not exported. Try again."),
                true,
            ),
            (FeedbackSource::General, _) => (error.as_str(), true),
        };
        let accessible = if has_details && summary != error {
            format!("{summary}\n{error}")
        } else {
            summary.to_owned()
        };
        let visible = summary.replace('\n', " · ");
        let label = if retry {
            l.text("重试保存", "Retry save")
        } else {
            l.text("关闭", "Dismiss")
        };
        let button = self.menu_item(id, label.into(), cx, move |v, _, cx| {
            if retry {
                v.save_now(cx);
            } else {
                v.dismiss_feedback(source);
                cx.notify();
            }
        });
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let button = {
            let bounds = self.chrome_bounds.clone();
            div().on_prepaint(move |rect, _, _| { bounds.borrow_mut().insert(id, rect); }).child(button).into_any_element()
        };
        let p = self.palette();
        div().h(px(38.)).flex_none().flex().items_center().gap(px(8.)).px(px(10.))
            .border_t_1().border_color(tokens::NeutralMaterial::new(p.night).control_edge())
            .text_size(px(12.)).text_color(p.primary_text())
            .child(
                div().id(id).flex_1().min_w_0().truncate()
                    .aria_label(accessible)
                    .child(visible)
                    .when(has_details, |this| {
                        this.tooltip(move |_, cx| {
                            cx.new(|_| NotesTooltip { label: error.clone().into(), night: p.night }).into()
                        })
                    }),
            )
            .child(button)
            .into_any_element()
    }

    pub(super) fn small_menu(&self, panel: Panel, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let formatting = self.formatting();
        div()
            .id("notes-style-menu")
            .w(px(STYLE_MENU_WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .p(px(4.))
            .rounded(px(tokens::MENU_RADIUS))
            .border_1()
            .border_color(material.control_edge())
            .bg(material.menu_fill())
            .shadow(material.menu_shadow())
            .track_focus(&self.menu_focus)
            .role(Role::Menu)
            .when(open, |s| {
                s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .children(
                Self::small_actions(panel)
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, action)| {
                        let button = gpui_base::Button::new(("notes-style", i))
                            .focusable(false)
                            .disabled(!open)
                            .w_full()
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .text_size(px(13.))
                            .text_color(p.primary_text())
                            .when(self.menu_cursor == i, |s| s.bg(p.neutral.opacity(0.09)))
                            .when(open, |s| s.cursor_pointer()
                                .hover(move |s| s.bg(pointer_fill(p, false)))
                                .active(move |s| s.bg(pointer_fill(p, true))))
                            .child(action.label(self.language))
                            .when(formatting.contains(action), |s| {
                                s.child(svg().path("icons/check.svg").size(px(12.)))
                            })
                            .when(open, |s| s.on_hover(cx.listener(move |v, inside, _, cx| {
                                if *inside {
                                    v.menu_cursor = i;
                                    cx.notify();
                                }
                            })))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if open {
                                    v.on_editor(w, cx, move |v, w, cx| v.format_action(action, w, cx));
                                }
                            }));
                        #[cfg(all(feature = "notes-fixture", debug_assertions))]
                        let button = if i == 0 {
                            self.fixture_feedback_target(button, "style-first")
                        } else { button };
                        button.into_any_element()
                    }),
            )
            .into_any_element()
    }
    fn commands(&self) -> Vec<Command> {
        [Command::New, Command::Browse, Command::Deleted]
            .into_iter()
            .chain(std::iter::once(Command::ToggleBar))
            .chain(FormatAction::ALL.into_iter().map(Command::Format))
            .filter(|a| {
                matches_query(
                    &format!(
                        "{} {} {} {}",
                        a.label(Language::Chinese, self.format_bar),
                        a.label(Language::English, self.format_bar),
                        a.shortcut(),
                        shortcut_caps(a.shortcut()).join(" "),
                    ),
                    &self.query,
                )
            })
            .collect()
    }
    pub(super) fn note_rows(&self, deleted: bool) -> Vec<NoteRow> {
        let query = self.query.trim().to_lowercase();
        let mut rows = self
            .all_sessions()
            .filter(|s| s.envelope.deleted_at.is_some() == deleted)
            .filter_map(|s| {
                let plain = s.editor.state.doc.plain();
                if !matches_query(&plain, &query) { return None; }
                let title = s.editor.state.doc.title();
                Some(NoteRow {
                    id: s.envelope.note_id.clone(),
                    title,
                    modified: s.envelope.modified_at,
                    created: s.envelope.created_at,
                    current: s.envelope.note_id == self.current.envelope.note_id,
                    pinned: s.envelope.pinned,
                    pending: s.list_change,
                })
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a,b| {
            use notes::preferences::SortOrder;
            (!deleted && b.pinned).cmp(&(!deleted && a.pinned)).then_with(|| match self.reading.sort_order {
                SortOrder::Modified => b.modified.cmp(&a.modified),
                SortOrder::Created => b.created.cmp(&a.created),
                SortOrder::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            }).then_with(|| a.id.cmp(&b.id))
        });
        rows
    }
    pub(super) fn query_count(&self) -> usize {
        if self.panel == Panel::Format {
            self.commands().len()
        } else {
            self.note_rows(self.panel == Panel::Deleted).len()
        }
    }
    pub(super) fn confirm_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.is_locked() || self.current.editor.composing() {
            return;
        }
        if self.panel == Panel::Format {
            if let Some(action) = self.commands().get(self.menu_cursor).copied() {
                self.command(action, w, cx);
            }
        } else if let Some(row) = self
            .note_rows(self.panel == Panel::Deleted)
            .get(self.menu_cursor)
        {
            let id = row.id.clone();
            if self.panel == Panel::Deleted {
                self.restore(id, w, cx);
            } else {
                self.request_switch(SwitchRequest::Note(id), w, cx);
            }
        }
    }
    fn command(&mut self, action: Command, w: &mut Window, cx: &mut Context<Self>) {
        if w.window_handle() != self.handle {
            if !self.query_composing(w, cx) { self.on_editor(w, cx, move |v, w, cx| v.command(action, w, cx)); }
            return;
        }
        if matches!(action, Command::Format(a) if !self.format_enabled(a)) {
            return;
        }
        if self.current.editor.is_locked()
            || self.current.editor.composing()
            || self
                .field
                .update(cx, |f, cx| f.marked_text_range(w, cx).is_some())
        {
            return;
        }
        self.panel(Panel::Editor, w, cx);
        match action {
            Command::New => self.new_note(w, cx),
            Command::Browse => self.panel(Panel::Browse, w, cx),
            Command::Deleted => self.panel(Panel::Deleted, w, cx),
            Command::ToggleBar => {
                self.footer_action(TOOLS.len(), w, cx);
            }
            Command::Format(action) => self.format_action(action, w, cx),
        }
    }
    fn small_actions(panel: Panel) -> &'static [FormatAction] {
        match panel {
            Panel::Headings => &[
                FormatAction::Paragraph,
                FormatAction::Heading,
                FormatAction::Heading2,
                FormatAction::Heading3,
            ],
            Panel::Lists => &[
                FormatAction::Bullets,
                FormatAction::Numbers,
                FormatAction::Task,
            ],
            _ => &[],
        }
    }
    pub(super) fn confirm_small_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = Self::small_actions(self.panel)
            .get(self.menu_cursor)
            .copied()
        {
            self.format_action(action, w, cx);
        }
    }
    pub(super) fn small_menu_count(&self) -> usize {
        Self::small_actions(self.panel).len()
    }
    fn formatting(&self) -> Formatting {
        let state = &self.current.editor.state;
        let range = state.selection.range();
        let leaves = state.doc.leaves();
        let a = leaves
            .iter()
            .position(|(b, base)| range.start <= base + b.len())
            .unwrap_or(0);
        let mut b = leaves
            .iter()
            .position(|(b, base)| range.end <= base + b.len())
            .unwrap_or(a);
        if !range.is_empty() && range.end == leaves[b].1 && b > a {
            b -= 1;
        }
        let mut result = Formatting {
            bold: true,
            italic: true,
            link: true,
            paragraph: true,
            heading: true,
            heading_level: match leaves[a].0.kind {
                BlockKind::Heading { level } => Some(level),
                _ => None,
            },
            bullets: true,
            numbers: true,
            task: true,
        };
        let mut text = false;
        for (block, base) in &leaves[a..=b] {
            if !matches!(block.kind,BlockKind::Heading {level} if Some(level)==result.heading_level)
            {
                result.heading_level = None;
            }
            result.paragraph &= matches!(block.kind, BlockKind::Paragraph);
            result.heading &= matches!(block.kind, BlockKind::Heading { .. });
            result.bullets &= matches!(
                block.kind,
                BlockKind::ListItem {
                    style: ListStyle::Unordered
                }
            );
            result.numbers &= matches!(
                block.kind,
                BlockKind::ListItem {
                    style: ListStyle::Ordered
                }
            );
            result.task &= matches!(
                block.kind,
                BlockKind::ListItem {
                    style: ListStyle::Task { .. }
                }
            );
            let mut at = *base;
            for inline in &block.content {
                let end = at + inline.len();
                if at < range.end && end > range.start {
                    if let Inline::Text { marks, .. } = inline {
                        text = true;
                        result.bold &= marks.bold;
                        result.italic &= marks.italic;
                        result.link &= marks.link.is_some();
                    }
                }
                at = end;
            }
        }
        if range.is_empty() {
            result.bold = state.typing_marks.bold;
            result.italic = state.typing_marks.italic;
            result.link = state.typing_marks.link.is_some();
        } else if !text {
            result.bold = false;
            result.italic = false;
            result.link = false;
        }
        result
    }
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn fixture_bold_active(&self) -> bool {
        self.formatting().bold
    }

    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn fixture_feedback_target(
        &self,
        button: gpui_base::Button,
        id: &'static str,
    ) -> gpui_base::Button {
        let bounds = self.chrome_bounds.clone();
        button.on_prepaint(move |rect, _, _| { bounds.borrow_mut().insert(id, rect); })
    }
    fn control(
        &self,
        id: &'static str,
        glyph: &'static str,
        label: SharedString,
        selected: bool,
        disabled: bool,
        keyboard: bool,
        header: Option<(&FocusHandle, Pixels)>,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let format_toggle = id == "notes-format-toggle";
        let presence = self.motion.presence_for(
            format!("hover:{id}"),
            !disabled && self.feedback.hover == Some(id),
            120,
            90,
            0,
        );
        let pressed = !disabled && self.feedback.pressed == Some(id);
        let feedback = if pressed {
            pointer_fill(p, true)
        } else {
            pointer_fill(p, false).opacity(presence.alpha)
        };
        let fill = if selected && !format_toggle {
            p.neutral.opacity(0.10 + 0.90 * feedback.a)
        } else {
            feedback
        };
        let foreground = if disabled {
            p.disabled_text()
        } else if selected {
            p.primary_text()
        } else {
            p.neutral
        };
        let action = std::rc::Rc::new(action);
        let glyph_y = header.map_or(px(0.), |(_, offset)| offset);
        let button = gpui_base::Button::new(id)
            .focusable(id.starts_with("notes-") && !format_toggle)
            .when(format_toggle && !disabled, |button| {
                let view = cx.weak_entity();
                let action = action.clone();
                button.on_a11y_action(AccessibleAction::Click, move |_, w, cx| {
                    let _ = view.update(cx, |v, cx| {
                        if v.panel == Panel::Editor && !v.current.editor.composing() && !v.current.editor.is_locked() { action(v, w, cx); }
                    });
                })
            })
            .when_some(header, |s, (focus, _)| {
                let action = action.clone();
                let view = cx.weak_entity();
                s.track_focus(focus).when(!disabled, |s| {
                    s.on_a11y_action(
                        AccessibleAction::Click,
                        move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| {
                                if v.panel.query() || v.panel == Panel::Link
                                    || v.panel.small_menu() || v.slash.is_some()
                                {
                                    return;
                                }
                                v.feedback.accessible_activation = true;
                                action(v, w, cx);
                                cx.notify();
                            });
                        },
                    )
                })
            })
            .disabled(disabled)
            .accessibility_label(label.clone())
            .aria_toggled(selected.into())
            .size(px(CHROME_TARGET))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(CHROME_TARGET / 2.))
            .border_1()
            .border_color(if keyboard {
                p.blue
            } else {
                transparent_black()
            })
            .focus(move |s| s.border_color(p.blue))
            .bg(fill)
            .text_color(if disabled {
                p.disabled_text()
            } else if selected {
                p.primary_text()
            } else {
                p.neutral
            })
            .when(!disabled, |s| s.cursor_pointer())
            .child(if format_toggle {
                let mix = self.motion.presence_for("format-bar", self.format_bar, 160, 100, 0).alpha;
                div().relative().size(px(15.))
                    .child(svg().path("icons/type.svg").absolute().inset_0()
                        .opacity(1. - mix).text_color(foreground)
                        .with_transformation(Transformation::translate(point(px(0.), px(-3. * mix)))))
                    .child(svg().path("icons/x.svg").absolute().inset_0()
                        .opacity(mix).text_color(foreground)
                        .with_transformation(Transformation::translate(point(px(0.), px(3. * (1. - mix))))))
                    .into_any_element()
            } else if glyph.ends_with(".svg") {
                svg()
                    .path(glyph)
                    .size(px(15.))
                    .when(glyph_y != px(0.), |icon| {
                        icon.with_transformation(Transformation::translate(point(px(0.), glyph_y)))
                    })
                    .text_color(foreground)
                    .into_any_element()
            } else {
                div()
                    .text_size(px(13.))
                    .font_weight(if glyph == "B" {
                        FontWeight::BOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .child(glyph)
                    .into_any_element()
            })
            .when(!disabled, |button| button.on_hover(cx.listener(move |v, inside, _, cx| {
                if *inside {
                    v.feedback.hover = Some(id)
                } else if v.feedback.hover == Some(id) {
                    v.feedback.hover = None
                };
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, _, cx| {
                    #[cfg(windows)]
                    if let Some(pointer) = &v.native_pointer {
                        pointer.begin_press();
                    }
                    v.feedback.pressed = Some(id);
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.feedback.pressed = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |v, _, _, cx| {
                    let mut changed = false;
                    if v.feedback.pressed == Some(id) {
                        v.feedback.pressed = None;
                        changed = true;
                    }
                    if v.feedback.hover == Some(id) {
                        v.feedback.hover = None;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .tooltip_above(&self.tooltips, move |_, cx| {
                cx.new(|_| NotesTooltip {
                    label: label.clone(),
                    night: p.night,
                })
                .into()
            })
            .on_click(cx.listener(move |v, event, w, cx| {
                if matches!(event, ClickEvent::Mouse(_)) {
                    if v.feedback.pressed != Some(id) {
                        return;
                    }
                    #[cfg(windows)]
                    if v.native_pointer.as_ref().is_some_and(|pointer| pointer.cancelled_press()) {
                        return;
                    }
                }
                v.feedback.pressed = None;
                action(v, w, cx);
            })));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let button = {
            let bounds = self.chrome_bounds.clone();
            button.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert(id, rect);
            })
        };
        button.into_any_element()
    }
    fn toolbar(&self, w: &mut Window, cx: &mut Context<Self>, accessible_activation: bool) -> AnyElement {
        let p = self.palette();
        let l = self.language;
        let title = self.current.editor.state.doc.title();
        let disabled = self.current.editor.composing() || self.current.editor.is_locked();
        let pointer_inside = self.pointer_inside(w);
        let in_use = self.header_focus.iter().any(|focus| focus.is_focused(w))
            || self.panel != Panel::Editor
            || self.slash.is_some()
            || accessible_activation;
        if accessible_activation && self.visible {
            w.request_animation_frame();
        }
        let presence = self.motion.presence_for(
            "header-actions",
            self.visible && (pointer_inside || in_use),
            if in_use { 0 } else { HEADER_REVEAL_MS },
            HEADER_HIDE_MS,
            0,
        );
        let close_focus = self.close_focus.is_focused(w);
        let close = self.motion.presence_for(
            "window-close",
            self.visible && (pointer_inside || in_use || close_focus),
            if close_focus || in_use { 0 } else { HEADER_REVEAL_MS },
            HEADER_HIDE_MS,
            0,
        );
        let reveal = |progress: f32| {
            ((progress - HEADER_TITLE_HANDOFF) / (1. - HEADER_TITLE_HANDOFF)).clamp(0., 1.)
        };
        let actions_alpha = reveal(presence.alpha);
        let close_alpha = reveal(close.alpha);
        let actions_y = px(-HEADER_TRAVEL * (1. - actions_alpha));
        let close_y = px(-HEADER_TRAVEL * (1. - close_alpha));
        let action_inset = HEADER_ACTIONS_RIGHT + HEADER_ACTIONS_WIDTH + 4.;
        let width = w.viewport_size().width;
        let resting_width = (width * 0.52).min(px(216.));
        let compact_width = (width - px(action_inset * 2.)).clamp(px(0.), resting_width);
        let untitled = title.is_empty();
        let title: SharedString = if untitled { l.text("新笔记", "New note").into() } else { title.into() };
        let weight = FontWeight::MEDIUM;
        let title_width = w.text_system().shape_line(title.clone(), px(HEADER_TITLE_SIZE), &[TextRun {
            len: title.len(),
            font: Font { weight, ..font(tokens::DESKTOP_FONT) },
            color: p.neutral,
            background_color: None,
            underline: None,
            strikethrough: None,
        }], None).width;
        // Only one truncation is painted. Switch its measure at the low point
        // of the fade, before the entering controls occupy the title's space.
        let brief_untitled = untitled && title_width > compact_width;
        let (measure, label_alpha) = if brief_untitled || compact_width == resting_width || title_width <= compact_width {
            (compact_width, 1.)
        } else if presence.alpha < HEADER_TITLE_HANDOFF {
            (resting_width, 1. - presence.alpha / HEADER_TITLE_HANDOFF)
        } else {
            (compact_width, (actions_alpha * 1.4).min(1.))
        };
        let label_inset = (width - measure) / 2.;
        let label = div()
            .id("notes-title-label")
            .absolute()
            .left(label_inset)
            .right(label_inset)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(HEADER_TITLE_SIZE))
            .font_weight(weight)
            .text_color(p.neutral)
            .opacity(HEADER_TITLE_MIN_ALPHA + (1. - HEADER_TITLE_MIN_ALPHA) * label_alpha)
            .aria_label(title.clone())
            .child(div().min_w_0().truncate().child(if brief_untitled {
                l.text("新笔记", "Note").into()
            } else {
                title
            }));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let label = {
            let bounds = self.chrome_bounds.clone();
            label.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert("title-label", rect);
            })
        };
        let drag = div()
            .id("notes-title-drag")
            .absolute()
            .left_0()
            .right(px(if presence.open && actions_alpha > 0.001 {
                action_inset
            } else if close.open && close_alpha > 0.001 {
                HEADER_ACTIONS_RIGHT
            } else { 0. }))
            .h_full()
            .occlude()
            .window_control_area(WindowControlArea::Drag)
            .when(cfg!(target_os = "macos"), |s| {
                s.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, w, _| {
                        #[cfg(all(feature = "notes-fixture", debug_assertions))]
                        if v.hidden_fixture {
                            return;
                        }
                        let _ = v;
                        w.start_window_move();
                    }),
                )
            });
        #[cfg(windows)]
        let drag = drag.when_some(self.native_pointer.clone(), |drag, pointer| {
            let enabled = self.visible && !self.current.editor.is_locked()
                && self.panel == Panel::Editor && self.slash.is_none();
            // A separate notice window needs live placement. Let a move stop active scrolling, too.
            let defer_moves = !self.deletion_notice.active && self.deletion_notice.native.is_none()
                && self.wheel_motion.is_none();
            drag.child(canvas(
                move |bounds, _, _| pointer.set_drag(enabled.then_some(bounds), defer_moves),
                |_, _, _, _| {},
            ).size_full())
        });
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let drag = {
            let bounds = self.chrome_bounds.clone();
            drag.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert("title-drag", rect);
            })
        };
        let actions = div()
            .absolute()
            .right(px(HEADER_ACTIONS_RIGHT))
            .w(px(HEADER_ACTIONS_WIDTH))
            .h(px(CAPSULE_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .opacity(actions_alpha)
            .child(capsule_surface(p.night, CAPSULE_HEIGHT, CapsuleSurface::Header)
                .inset_0().top(actions_y).bottom(-actions_y))
            .child(self.control(
                "notes-menu",
                "icons/terminal.svg",
                l.text("搜索动作", "Search actions").into(),
                self.panel == Panel::Format,
                disabled,
                false,
                Some((&self.header_focus[0], actions_y)),
                cx,
                |v, w, cx| {
                    v.panel(
                        if v.panel == Panel::Format {
                            Panel::Editor
                        } else {
                            Panel::Format
                        },
                        w,
                        cx,
                    )
                },
            ))
            .child(self.control(
                "notes-browse",
                "icons/list.svg",
                l.text("浏览笔记", "Browse Notes").into(),
                self.panel == Panel::Browse,
                disabled,
                false,
                Some((&self.header_focus[1], actions_y)),
                cx,
                |v, w, cx| v.panel(Panel::Browse, w, cx),
            ))
            .child(self.control(
                "notes-new",
                "icons/plus.svg",
                (if cfg!(target_os = "macos") {
                    l.text("新建笔记 ⌘N", "New note ⌘N")
                } else {
                    l.text("新建笔记 Ctrl+N", "New note Ctrl+N")
                }).into(),
                false,
                disabled,
                false,
                Some((&self.header_focus[2], actions_y)),
                cx,
                Self::new_note,
            ));
        let close_button = div().absolute().right(px(HEADER_INSET)).opacity(close_alpha).child(self.control(
            "notes-close", "icons/x.svg", l.text("隐藏便笺", "Hide note").into(),
            false, false, false, Some((&self.close_focus, close_y)), cx, Self::hide,
        ));
        div()
            .relative()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .child(actions)
            .child(close_button)
            // The drag region paints above the fading buttons and takes ordinary mouse hits.
            // Their focus and accessibility nodes remain available at their stable positions.
            .child(drag)
            .child(label)
            .into_any_element()
    }
    pub(super) fn footer_action(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.stop_wheel();
        if !self.format_bar || index >= TOOLS.len() {
            self.format_bar = !self.format_bar;
            self.footer_cursor = if self.format_bar { TOOLS.len() } else { 0 };
            cx.notify();
            return;
        }
        match TOOLS[index] {
            Tool::Headings => self.panel(Panel::Headings, w, cx),
            Tool::Lists => self.panel(Panel::Lists, w, cx),
            tool => self.format_action(
                match tool {
                    Tool::Bold => FormatAction::Bold,
                    Tool::Italic => FormatAction::Italic,
                    Tool::Link => FormatAction::Link,
                    Tool::Image => FormatAction::Image,
                    _ => FormatAction::Task,
                },
                w,
                cx,
            ),
        }
    }
    pub(super) fn footer_count(&self) -> usize {
        if self.format_bar { TOOLS.len() + 1 } else { 1 }
    }
    pub(super) fn character_count(&mut self) -> usize {
        let slash = self.slash_range();
        let blocks = &self.current.editor.committed_document().blocks;
        self.character_counts.truncate(blocks.len());
        let mut base = 0;
        let mut total = 0;
        for (index, block) in blocks.iter().enumerate() {
            let cached = self.character_counts.get(index)
                .filter(|cached| std::sync::Arc::ptr_eq(block, &cached.block));
            let bytes = cached.map_or_else(|| block.len(), |cached| cached.bytes);
            let end = base + bytes;
            let omitted = slash.as_ref()
                .filter(|range| range.start < end && range.end > base)
                .map(|range| range.start.max(base) - base..range.end.min(end) - base);
            base = end + 1;
            if let Some(cached) = cached.filter(|cached| cached.excluded == omitted) {
                total += cached.count;
                continue;
            }
            let count = block_characters(block, omitted.as_ref());
            let cached = CharacterCount { block: block.clone(), bytes, excluded: omitted, count };
            if index < self.character_counts.len() {
                self.character_counts[index] = cached;
            } else {
                self.character_counts.push(cached);
            }
            total += count;
        }
        total
    }
    fn footer(&mut self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = self.palette();
        let tray = FormatTray::for_viewport(w.viewport_size());
        let presence = self
            .motion
            .presence_for("format-bar", self.format_bar, 160, 100, 0);
        let count_alpha = (1. - 2. * presence.alpha).max(0.);
        let tools_alpha = (2. * presence.alpha - 1.).max(0.);
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        {
            self.motion.value_for("format-count", count_alpha, 0);
            self.motion.value_for("format-tools", tools_alpha, 0);
        }
        let disabled = self.current.editor.composing()
            || self.current.editor.is_locked()
            || self.panel.query();
        let formatting = self.formatting();
        let mut row = div()
            .id("notes-format-toolbar")
            .h(px(FOOTER_HEIGHT))
            .absolute().left(px(1.)).right(px(1.)).bottom(px(1.))
            .flex()
            .items_start()
            .justify_center()
            .track_focus(&self.footer_focus.clone().tab_index(0).tab_stop(true))
            .tab_index(0)
            .role(Role::Toolbar)
            .aria_label(l.text("排版", "Formatting"))
            .when(self.format_bar, |row| row.block_mouse_except_scroll());
        if presence.visible() {
            let strip = div()
                .w(px(tray.width()))
                .h(px(tray.height))
                .flex_none()
                .relative()
                .mt(px(tray.top()))
                .px(px(tray.padding))
                .flex()
                .items_center()
                .gap(px(tray.gap))
                .child(capsule_surface(p.night, tray.height, CapsuleSurface::Footer)
                    .inset_0().opacity(presence.alpha))
                .children(TOOLS.into_iter().enumerate().map(|(i, tool)| {
                    let unavailable = match tool {
                        Tool::Bold => !self.format_enabled(FormatAction::Bold),
                        Tool::Italic => !self.format_enabled(FormatAction::Italic),
                        Tool::Link => !self.format_enabled(FormatAction::Link),
                        _ => false,
                    };
                    let (id, glyph, label, marked) = match tool {
                        Tool::Headings => (
                            "format-heading",
                            "H",
                            l.text("标题与正文", "Heading and paragraph"),
                            formatting.heading,
                        ),
                        Tool::Bold => (
                            "format-bold",
                            "B",
                            FormatAction::Bold.label(l),
                            formatting.contains(FormatAction::Bold),
                        ),
                        Tool::Italic => (
                            "format-italic",
                            "I",
                            FormatAction::Italic.label(l),
                            formatting.contains(FormatAction::Italic),
                        ),
                        Tool::Link => (
                            "format-link",
                            "icons/link.svg",
                            FormatAction::Link.label(l),
                            formatting.contains(FormatAction::Link),
                        ),
                        Tool::Image => (
                            "format-image",
                            "icons/image.svg",
                            l.text("插入图片", "Insert image"),
                            false,
                        ),
                        Tool::Lists => (
                            "format-lists",
                            "icons/list.svg",
                            l.text("列表", "Lists"),
                            formatting.contains(FormatAction::Bullets)
                                || formatting.contains(FormatAction::Numbers),
                        ),
                        Tool::Task => (
                            "format-task",
                            "icons/check.svg",
                            l.text("待办", "Task list"),
                            formatting.contains(FormatAction::Task),
                        ),
                    };
                    let shortcut = match tool {
                        Tool::Bold => FormatAction::Bold.shortcut(),
                        Tool::Italic => FormatAction::Italic.shortcut(),
                        Tool::Link => FormatAction::Link.shortcut(),
                        _ => "",
                    };
                    let label = if shortcut.is_empty() { label.into() } else { format!("{label} {shortcut}").into() };
                    div().size(px(CHROME_TARGET)).flex_none().opacity(tools_alpha).child(self.control(
                        id,
                        glyph,
                        label,
                        marked,
                        disabled || !self.format_bar || unavailable,
                        self.footer_focus.is_focused(w) && self.footer_cursor == i,
                        None,
                        cx,
                        move |v, w, cx| v.footer_action(i, w, cx),
                    ))
                }));
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let strip = {
                let bounds = self.chrome_bounds.clone();
                strip.on_prepaint(move |rect, _, _| {
                    bounds.borrow_mut().insert("format-strip", rect);
                })
            };
            row = row.child(strip);
        }
        let focus = self.footer_focus.is_focused(w) && self.footer_cursor == if self.format_bar { TOOLS.len() } else { 0 };
        if count_alpha > 0. {
            let count = self.character_count();
            let label = match l {
                Language::Chinese => format!("{count} 个字符"),
                Language::English if count == 1 => "1 character".into(),
                Language::English => format!("{count} characters"),
            };
            row = row.child(div().id("notes-character-count")
                .absolute().left_0().w_full().top(px(tray.top())).h(px(tray.height))
                .flex().items_center().justify_center()
                .opacity(count_alpha)
                .text_size(px(11.)).text_color(p.neutral).child(label));
        }
        let retain_expanded = self.format_bar && (self.panel != Panel::Editor || self.slash.is_some());
        let reveal = self.motion.presence_for("format-toggle", self.visible && (
            self.pointer_inside(w) || focus || retain_expanded),
            if focus { 0 } else { 120 }, 90, 0);
        let toggle = self.control(
            "notes-format-toggle",
            if self.format_bar { "icons/x.svg" } else { "icons/type.svg" },
            (if self.format_bar {
                l.text("收起排版条", "Hide format bar")
            } else {
                l.text("展开排版条", "Show format bar")
            }).into(),
            self.format_bar,
            if self.format_bar {
                disabled
            } else {
                self.current.editor.is_locked()
            },
            focus,
            None,
            cx,
            |v, w, cx| v.footer_action(TOOLS.len(), w, cx),
        );
        row = row.child(div().id("notes-format-toggle-holder").absolute()
            .right(px(FOOTER_INSET)).top(px(tray.top() + (tray.height - CHROME_TARGET) / 2.))
            .size(px(CHROME_TARGET)).opacity(reveal.alpha)
            // Align the painted circle to the tray while retaining the smaller hit target.
            .child(capsule_surface(p.night, tray.height, CapsuleSurface::Footer)
                .inset(px((CHROME_TARGET - tray.height) / 2.)))
            .child(toggle)
            .when(!reveal.open || reveal.alpha <= 0.001, |s| {
                s.child(div().absolute().inset_0().occlude())
            }));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let row = {
            let bounds = self.chrome_bounds.clone();
            row.on_prepaint(move |rect, _, _| { bounds.borrow_mut().insert("footer", rect); })
        };
        row.text_color(p.neutral).into_any_element()
    }
}

fn block_characters(block: &model::Block, omitted: Option<&Range<usize>>) -> usize {
    let mut count = 0;
    let mut visible = String::new();
    let mut offset = 0;
    for inline in &block.content {
        match inline {
            Inline::Text { text, .. } => {
                if let Some(range) = omitted {
                    let start = range.start.saturating_sub(offset).min(text.len());
                    let end = range.end.saturating_sub(offset).min(text.len());
                    visible.push_str(&text[..start]);
                    visible.push_str(&text[end..]);
                } else {
                    visible.push_str(text);
                }
            }
            Inline::Image { .. } => {
                count += visible.graphemes(true).count();
                visible.clear();
            }
        }
        offset += inline.len();
    }
    count + visible.graphemes(true).count()
}
impl Render for NotesWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motion.begin(self.reduced || !self.visible);
        self.deletion_notice.presence = self.motion.presence_for("deleted-notice",
            self.visible && self.deletion_notice.active, 150, 180, 0);
        let p = self.palette();
        let l = self.language;
        let material = tokens::NeutralMaterial::new(p.night);
        let locked = self.current.editor.is_locked();
        let querying = (self.panel.query() || self.panel == Panel::Link) && !locked;
        let small = self.panel.small_menu() && !locked;
        let slash_open = self.slash.is_some()
            && self.panel == Panel::Editor
            && !self.current.editor.composing()
            && !locked;
        let native_menus = self.native_menus();
        if native_menus { self.reconcile_popup(w, cx); }
        if native_menus { self.reconcile_deleted_notice(w, cx); }
        let slash_presence = self
            .motion
            .presence_for("slash-menu", slash_open, 110, 70, 0);
        if querying || small {
            self.last_panel = self.panel;
        }
        let query_presence = self
            .motion
            .presence_for("query-panel", querying, 160, 100, 0);
        let small_presence = self.motion.presence_for("style-menu", small, 140, 90, 0);
        let progress = self
            .motion
            .change("body-view", self.panel == Panel::Preview);
        let accessible_activation = std::mem::take(&mut self.feedback.accessible_activation);
        let toolbar = self.toolbar(w, cx, accessible_activation);
        let content = if self.panel == Panel::Preview {
            let path = self
                .store
                .asset_path(
                    &self.current.envelope.note_id,
                    self.preview.as_deref().unwrap_or(""),
                )
                .unwrap_or_default();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .p(px(12.))
                .gap(px(4.))
                .child(self.menu_item(
                    "preview-back",
                    l.text("返回编辑   Esc", "Back to editing   Esc").into(),
                    cx,
                    |v, w, cx| v.panel(Panel::Editor, w, cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(img(path).size_full().object_fit(ObjectFit::Contain)),
                )
                .child(self.menu_item(
                    "remove-image",
                    l.text("移除图片", "Remove image").into(),
                    cx,
                    |v, w, cx| {
                        if let Some(bookmark) = v.preview_bookmark.take() {
                            let r = v
                                .current
                                .editor
                                .insert_at_bookmark(bookmark, &model::Document::default());
                            v.preview = None;
                            v.panel(Panel::Editor, w, cx);
                            v.changed("remove_image", r, w, cx);
                        }
                    },
                ))
                .into_any_element()
        } else {
            self.render_body(w, cx)
        };
        let footer = self.footer(w, cx);
        let mut root = div()
            .id("notes-window")
            .tab_group()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(NOTES_SURFACE_RADIUS))
            .p(px(1.))
            .bg(p.surface)
            .font_family(tokens::DESKTOP_FONT)
            .text_color(p.primary_text())
            .text_size(px(15.))
            .line_height(px(22.))
            .track_focus(&self.focus.clone().tab_index(0).tab_stop(true))
            .tab_index(0)
            .key_context("Notes")
            .capture_any_mouse_down(cx.listener(|v, _, _, _| v.stop_wheel()))
            .capture_key_down(cx.listener(Self::query_key))
            .on_key_down(cx.listener(Self::key))
            .child(div().absolute().inset_0().rounded(px(NOTES_SURFACE_RADIUS))
                .bg(notes_film(p.night)))
            .child(div().absolute().inset_0().rounded(px(NOTES_SURFACE_RADIUS))
                .bg(material.reflection()).opacity(0.35))
            .child(div().absolute().inset(px(0.5)).rounded(px(NOTES_SURFACE_RADIUS - 0.5))
                .border_1().border_color(material.rim().opacity(0.55)))
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .opacity(0.72 + 0.28 * progress)
                    .child(content),
            )
            .child(footer);
        #[cfg(target_os = "macos")]
        {
            let view = cx.weak_entity();
            root = root.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        let moved = view.clone();
                        w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                            if phase.capture() {
                                let inside = Bounds::new(Point::default(), w.viewport_size())
                                    .contains(&event.position);
                                let _ = moved.update(cx, |v, cx| v.pointer_changed(inside, false, cx));
                            }
                        });
                        w.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase.capture() {
                                let _ = view.update(cx, |v, cx| v.pointer_changed(false, true, cx));
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        if !querying {
            if let Some((source, message)) = self.error_feedback() {
                root = root.child(self.feedback_strip("notes-feedback-action", source, message, cx));
            }
        }
        if let Some(path) = self.exported.clone() {
            root = root.child(
                self.menu_item(
                    "notes-exported",
                    l.text("已导出 · 打开文件夹", "Exported · Open folder")
                        .into(),
                    cx,
                    move |v, _, cx| {
                        cx.reveal_path(&path);
                        v.exported = None;
                        cx.notify();
                    },
                ),
            );
        }
        if self.composition_notice {
            root = root.child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .child(l.text(
                        "请先完成输入法组合，再退出或停用",
                        "Finish composition before quitting or disabling Notes",
                    )),
            );
        }
        if native_menus && (querying || small || slash_open) {
            root = root.capture_any_mouse_down(cx.listener(|v, _, w, cx| {
                if v.slash.is_some() && v.panel == Panel::Editor {
                    if !v.current.editor.composing() { v.cancel_slash(); cx.notify(); }
                } else {
                    v.panel(Panel::Editor, w, cx);
                }
                cx.stop_propagation();
            }));
        }
        if !native_menus && query_presence.visible()
            && !locked
            && (self.last_panel.query() || self.last_panel == Panel::Link)
        {
            let panel = self.last_panel;
            let query_composing = self
                .field
                .update(cx, |f, cx| f.marked_text_range(w, cx).is_some());
            let card = self.query_panel(panel, querying, query_composing, w, cx);
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.surface.opacity(0.58 * query_presence.alpha))
                    .when(querying, |s| {
                        s.occlude().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, _, w, cx| {
                                v.panel(Panel::Editor, w, cx);
                                cx.stop_propagation();
                            }),
                        )
                    })
                    .child(
                        div()
                            .relative()
                            .top(px(query_presence.travel(4.)))
                            .opacity(query_presence.alpha.max(0.001))
                            .child(card),
                    ),
            );
        }
        if !native_menus && small_presence.visible() && !locked && self.last_panel.small_menu() {
            let menu = self.small_menu(self.last_panel, small, cx);
            let viewport = w.viewport_size();
            let anchor = style_menu_anchor(self.last_panel, viewport);
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .when(small, |s| {
                        s.occlude().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|v, _, w, cx| {
                                v.panel(Panel::Editor, w, cx);
                                cx.stop_propagation();
                            }),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .left(anchor.left())
                            .bottom(viewport.height - anchor.top() + px(6.))
                            .opacity(small_presence.alpha.max(0.001))
                            .child(menu),
                    ),
            );
        }
        if !native_menus && slash_open {
            let overlay = div()
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, _, cx| {
                        v.cancel_slash();
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .child(self.slash_menu(slash_presence.alpha, w, cx));
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let overlay = {
                let bounds = self.chrome_bounds.clone();
                overlay.on_prepaint(move |rect, _, _| {
                    bounds.borrow_mut().insert("slash-overlay", rect);
                })
            };
            root = root.child(overlay);
        }
        if locked {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(material.menu_fill().opacity(0.94))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(l.text("正在完成退出…", "Finishing exit…")),
            );
        }
        if !native_menus && self.deletion_notice.presence.visible() {
            root = root.child(div().absolute().top(px(notice::NOTICE_TOP))
                .left_0().w_full().flex().justify_center()
                .child(self.deleted_notice_surface()));
        }
        if self.visible {
            self.motion.finish(w);
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let root = {
            let bounds = self.chrome_bounds.clone();
            root.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert("root", rect);
            })
        };
        root.tooltip_root(&self.tooltips)
    }
}

impl NotesWindow {
    pub(super) fn pointer_changed(&mut self, inside: bool, cancelled: bool, cx: &mut Context<Self>) {
        let inside = inside && self.visible;
        let was_inside = std::mem::replace(&mut self.feedback.pointer_inside, inside);
        if cancelled || (was_inside && !inside) {
            self.feedback.clear_controls();
            self.tooltips.hide(cx);
        }
        if cancelled {
            self.selecting = false;
        }
        if was_inside != inside || cancelled {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tray_geometry_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn query_shadow_and_rounded_corners_do_not_take_input() {
        let viewport = size(px(352.+2.*QUERY_SHADOW_X), px(116.+QUERY_SHADOW_TOP+QUERY_SHADOW_BOTTOM));
        let (left,top)=(QUERY_SHADOW_X,QUERY_SHADOW_TOP);
        assert!(!query_card_contains(viewport,point(px(left+0.5),px(top+0.5))));
        assert!(!query_card_contains(viewport,point(px(left+351.5),px(top+115.5))));
        assert!(query_card_contains(viewport,point(px(left+14.),px(top+0.5))));
        assert!(query_card_contains(viewport,point(px(left+0.5),px(top+14.))));
        assert!(query_card_contains(viewport,point(px(left+176.),px(top+58.))));
        assert!(!query_card_contains(viewport,point(px(left-0.5),px(top+58.))));
    }
    #[::core::prelude::v1::test]
    fn format_tray_continuous_width_and_height_independent() {
        let mut previous: Option<f32> = None;
        for step in 0..=240 {
            let width = 320. + step as f32 / 4.;
            for height in [160., 223., 224., 225., 440.] {
                let viewport = size(px(width), px(height));
                let tray = FormatTray::for_viewport(viewport);
                assert_eq!(tray.height, 36.);
                assert_eq!(tray.top(), 4.);
                assert!(tray.gap >= 0. && tray.width() <= 238.001);
                let right = (width + tray.width()) / 2.;
                assert!(width - 49. - right >= 7.999, "{width}: T/tray clearance");
                assert!(tray.padding >= 1.);
                for panel in [Panel::Headings, Panel::Lists] {
                    let anchor = style_menu_anchor(panel, viewport);
                    assert_eq!(anchor.size.height, px(36.));
                    assert_eq!(anchor.top(), px(height - 45.));
                }
                if height == 160. {
                    if let Some(old) = previous { assert!((tray.width() - old).abs() <= 0.251); }
                    previous = Some(tray.width());
                }
            }
        }
        assert_eq!(FormatTray::for_viewport(size(px(380.), px(160.))).width(), 238.);
    }
}
