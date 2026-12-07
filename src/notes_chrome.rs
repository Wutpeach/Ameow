use super::*;
#[cfg(all(feature = "notes-fixture", debug_assertions))]
use gpui_base::ElementExt as _;
use gpui_base::FocusTrapElement as _;
const COMMAND_GROUP_HEIGHT: f32 = 30.;
fn matches_query(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|term| text.contains(term))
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
    hover: Option<&'static str>,
    pressed: Option<&'static str>,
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
            Self::Browse => l.text("搜索笔记", "Search notes"),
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
            Self::New | Self::Browse | Self::Deleted => l.text("笔记", "Notes"),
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
            Self::Browse | Self::Deleted => "icons/list.svg",
            Self::Format(FormatAction::ExportText | FormatAction::ExportMarkdown) => {
                "icons/download.svg"
            }
            Self::Format(FormatAction::Delete) => "icons/x.svg",
            Self::Format(FormatAction::PreviewImage | FormatAction::RemoveImage) => {
                "icons/image.svg"
            }
            _ => "icons/pencil.svg",
        }
    }
}
pub(super) struct NoteRow {
    pub(super) id: String,
    title: String,
    snippet: String,
    modified: u64,
    created: u64,
    current: bool,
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
    fn slash_actions(&self) -> Vec<FormatAction> {
        let filter = self.slash.as_ref().map_or("", |s| s.filter.as_str());
        FormatAction::ALL
            .into_iter()
            .filter(|a| {
                a.native().is_some() || matches!(a, FormatAction::Link | FormatAction::Image)
            })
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
    fn slash_menu(&self, alpha: f32, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.slash.as_ref().unwrap();
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let width = (f32::from(w.viewport_size().width) - 24.).min(264.);
        let desired = ((self.slash_actions().len().max(1) as f32) * 30. + 8.).min(188.);
        let (anchor, line) = context.anchor.unwrap_or((point(px(20.), px(60.)), px(22.)));
        let x = f32::from(anchor.x).clamp(
            12.,
            (f32::from(w.viewport_size().width) - width - 12.).max(12.),
        );
        let top = 44.;
        let bottom = f32::from(w.viewport_size().height) - 38.;
        let below = f32::from(anchor.y + line).max(top) + 4.;
        let above = (f32::from(anchor.y) - 4.).min(bottom);
        let below_space = (bottom - below).max(0.);
        let above_space = (above - top).max(0.);
        let use_below =
            below_space >= desired || (above_space < desired && below_space >= above_space);
        let height = desired.min(if use_below { below_space } else { above_space });
        let y = if use_below { below } else { above - height };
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
            .bg(material.menu_fill())
            .shadow(material.menu_shadow())
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut menu = div()
            .id("notes-slash-options")
            .size_full()
            .p(px(4.))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .role(Role::ListBox)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let actions = self.slash_actions();
        if actions.is_empty() {
            menu = menu.child(
                div()
                    .px(px(8.))
                    .text_size(px(13.))
                    .text_color(p.neutral)
                    .child(self.language.text("没有匹配的格式", "No matching formats")),
            );
        }
        for (index, action) in actions.into_iter().enumerate() {
            let disabled = !self.format_enabled(action);
            let button = gpui_base::Button::new(("notes-slash-action", index))
                .focusable(false)
                .disabled(disabled)
                .w_full()
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(tokens::CONTROL_RADIUS))
                .role(Role::ListBoxOption)
                .aria_selected(context.selected == index)
                .text_size(px(13.))
                .text_color(if disabled {
                    p.disabled_text()
                } else {
                    p.primary_text()
                })
                .when(context.selected == index, |s| {
                    s.bg(material.control_hover())
                })
                .active(move |s| s.bg(material.control_fill()))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(action.label(self.language)),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.neutral)
                        .child(action.shortcut()),
                )
                .on_hover(cx.listener(move |v, inside, _, cx| {
                    if *inside {
                        if let Some(s) = &mut v.slash {
                            s.selected = index;
                        }
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |v, _, w, cx| {
                    if let Some(s) = &mut v.slash {
                        s.selected = index;
                    }
                    v.confirm_slash(w, cx);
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
            menu = menu.child(button);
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
        let frame = frame.child(menu);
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
        if !self.panel.query() && self.panel != Panel::Link {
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
    fn query_panel(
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
        let row_height = if panel == Panel::Format { 32. } else { 54. };
        let mut group_count = 0;
        let mut previous_group = "";
        for command in &commands {
            let group = command.group(l);
            if group != previous_group {
                group_count += 1;
                previous_group = group;
            }
        }
        let desired = if panel == Panel::Link {
            176.
        } else {
            (count as f32 * (row_height + if panel == Panel::Deleted { 24. } else { 0. })
                + group_count as f32 * COMMAND_GROUP_HEIGHT
                + 108.)
                .max(148.)
        };
        let height = (desired + if self.error_text().is_some() { 80. } else { 0. })
            .min(320.)
            .min((f32::from(w.viewport_size().height) - 64.).max(180.));
        let mut card = div()
            .id("notes-query-panel")
            .track_focus(&self.menu_focus.clone().tab_index(0).tab_stop(false))
            .tab_group()
            .tab_stop(false)
            .w(px((f32::from(w.viewport_size().width) - 32.).min(480.)))
            .h(px(height))
            .flex()
            .flex_col()
            .rounded(px(tokens::MENU_RADIUS))
            .border_1()
            .border_color(material.control_edge())
            .bg(material.menu_fill())
            .shadow(material.menu_shadow())
            .when(open, |s| {
                s.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .flex_none()
                    .border_b_1()
                    .border_color(material.control_edge())
                    .child(Input::new(&self.field).disabled(!open)),
            );
        if matches!(panel, Panel::Browse | Panel::Deleted) {
            let order = self.reading.sort_order;
            let label = match order {
                notes::preferences::SortOrder::Modified => l.text("排序：最近修改", "Sort: Last edited"),
                notes::preferences::SortOrder::Created => l.text("排序：最近创建", "Sort: Newest created"),
                notes::preferences::SortOrder::Title => l.text("排序：标题", "Sort: Title"),
            };
            card = card.child(self.menu_item("notes-sort", label.into(), cx, |v, _, cx| v.cycle_sort(cx)));
        }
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
                            let r = v.current.editor.link(None);
                            v.panel(Panel::Editor, w, cx);
                            v.changed("unlink", r, w, cx);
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
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            {
                let bounds = self.chrome_bounds.clone();
                results = results.on_prepaint(move |rect, _, _| {
                    bounds.borrow_mut().insert("query-results", rect);
                });
            }
            if count == 0 {
                results = results.child(
                    div()
                        .p(px(16.))
                        .text_size(px(13.))
                        .text_color(p.neutral)
                        .child(l.text(
                            if panel == Panel::Format {
                                "没有匹配的动作"
                            } else {
                                "没有匹配的笔记"
                            },
                            if panel == Panel::Format {
                                "No matching actions"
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
                let disabled = self.current.editor.is_locked()
                    || self.current.editor.composing()
                    || query_composing
                    || !open
                    || matches!(command,Command::Format(a) if !self.format_enabled(a));
                let danger = matches!(command, Command::Format(FormatAction::Delete));
                let button = gpui_base::Button::new(("notes-action", index))
                    .focusable(false)
                    .disabled(disabled)
                    .w_full()
                    .h(px(32.))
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
                        s.bg(material.control_hover()).aria_active_descendant()
                    })
                    .active(move |s| s.bg(material.control_fill()))
                    .child(
                        svg()
                            .path(command.icon())
                            .size(px(14.))
                            .text_color(p.neutral),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(matched_text(
                        command.label(l, self.format_bar).into(),
                        &self.query,
                        p,
                    )))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.neutral)
                            .child(command.shortcut()),
                    )
                    .on_hover(cx.listener(move |v, inside, _, cx| {
                        if *inside {
                            v.menu_cursor = index;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |v, _, w, cx| {
                        if open {
                            v.command(command, w, cx);
                        }
                    }));
                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                let button = {
                    let bounds = self.chrome_bounds.clone();
                    button.on_prepaint(move |rect, _, _| {
                        if index == 0 {
                            bounds.borrow_mut().insert("query-first-action", rect);
                        }
                        if index + 1 == count {
                            bounds.borrow_mut().insert("query-last-action", rect);
                        }
                    })
                };
                results = results.child(
                    div()
                        .flex_none()
                        .when(heading, |s| {
                            s.child(
                                div()
                                    .h(px(COMMAND_GROUP_HEIGHT))
                                    .flex_none()
                                    .px(px(8.))
                                    .pt(px(8.))
                                    .pb(px(4.))
                                    .text_size(px(11.))
                                    .line_height(px(18.))
                                    .text_color(p.neutral)
                                    .child(next),
                            )
                        })
                        .child(button),
                );
            }
            for (index, row) in rows.into_iter().enumerate() {
                let id = row.id.clone();
                let permanent = row.id.clone();
                let selected = self.menu_cursor == index;
                let age = self.age(row.modified);
                let button =
                    gpui_base::Button::new(SharedString::from(format!("note-result-{id}")))
                        .focusable(false)
                        .disabled(!open || query_composing)
                        .w_full()
                        .h(px(54.))
                        .px(px(10.))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .items_start()
                        .gap(px(4.))
                        .rounded(px(tokens::CONTROL_RADIUS))
                        .role(Role::ListBoxOption)
                        .aria_selected(selected)
                        .when(selected, |s| {
                            s.bg(material.control_hover()).aria_active_descendant()
                        })
                        .active(move |s| s.bg(material.control_fill()))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(matched_text(
                                            if row.title.is_empty() {
                                                l.text("新笔记", "New note").into()
                                            } else {
                                                row.title
                                            },
                                            &self.query,
                                            p,
                                        )),
                                )
                                .child(div().text_size(px(10.)).text_color(p.neutral).child(
                                    if row.current {
                                        l.text("当前", "Current").into()
                                    } else {
                                        age
                                    },
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(p.neutral)
                                .child(matched_text(row.snippet, &self.query, p)),
                        )
                        .on_hover(cx.listener(move |v, inside, _, cx| {
                            if *inside {
                                v.menu_cursor = index;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |v, _, w, cx| {
                            if !open {
                                return;
                            }
                            if panel == Panel::Deleted {
                                v.restore(id.clone(), w, cx);
                            } else {
                                v.request_switch(SwitchRequest::Note(id.clone()), w, cx);
                            }
                        }));
                results = results.child(div().flex_none().child(button).when(
                    panel == Panel::Deleted,
                    |s| {
                        s.child(
                            gpui_base::Button::new(SharedString::from(format!(
                                "permanent-delete-{permanent}"
                            )))
                            .disabled(!open || query_composing)
                            .w_full()
                            .h(px(24.))
                            .px(px(10.))
                            .justify_start()
                            .text_size(px(11.))
                            .text_color(p.red)
                            .child(l.text("永久删除…", "Delete permanently…"))
                            .on_click(cx.listener(
                                move |v, _, w, cx| v.permanently_delete(permanent.clone(), w, cx),
                            )),
                        )
                    },
                ));
            }
            card = card.child(results);
        }
        if let Some(error) = self.error_text() {
            card = card.child(
                div()
                    .id("query-error")
                    .max_h(px(100.))
                    .overflow_y_scroll()
                    .px(px(12.))
                    .py(px(4.))
                    .text_size(px(12.))
                    .text_color(p.red)
                    .child(error)
                    .child(self.menu_item(
                        "query-retry",
                        l.text("重试保存", "Retry save").into(),
                        cx,
                        |v, _, cx| {
                            v.message = None;
                            v.save_now(cx);
                        },
                    )),
            );
        }
        card.child(
            div()
                .h(px(28.))
                .flex_none()
                .px(px(10.))
                .border_t_1()
                .border_color(material.control_edge())
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(10.))
                .text_color(p.neutral)
                .child(if matches!(panel, Panel::Browse | Panel::Deleted) {
                    gpui_base::Button::new("query-mode")
                        .focusable(true)
                        .disabled(!open)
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
                        }))
                        .into_any_element()
                } else {
                    div().child(l.text("动作", "Actions")).into_any_element()
                })
                .child(l.text(
                    "↑↓ 选择 · Enter 打开 · Esc 返回",
                    "↑↓ Select · Enter Open · Esc Back",
                )),
        )
        .focus_trap("notes-query-trap", &self.menu_focus)
        .into_any_element()
    }
    fn small_menu(&self, panel: Panel, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let formatting = self.formatting();
        div()
            .id("notes-style-menu")
            .w(px(180.))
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
                        gpui_base::Button::new(("notes-style", i))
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
                            .when(self.menu_cursor == i, |s| s.bg(material.control_hover()))
                            .active(move |s| s.bg(material.control_fill()))
                            .child(action.label(self.language))
                            .when(formatting.contains(action), |s| {
                                s.child(svg().path("icons/check.svg").size(px(12.)))
                            })
                            .on_hover(cx.listener(move |v, inside, _, cx| {
                                if *inside {
                                    v.menu_cursor = i;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                if open {
                                    v.format_action(action, w, cx);
                                }
                            }))
                            .into_any_element()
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
                        "{} {}",
                        a.label(Language::Chinese, self.format_bar),
                        a.label(Language::English, self.format_bar)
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
            .filter(|s| matches_query(&s.editor.state.doc.plain(), &query))
            .map(|s| NoteRow {
                id: s.envelope.note_id.clone(),
                title: s.editor.state.doc.title(),
                snippet: search_snippet(&s.editor.state.doc.plain(), &query),
                modified: s.editor.modified_at,
                created: s.envelope.created_at,
                current: s.envelope.note_id == self.current.envelope.note_id,
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a,b| {
            use notes::preferences::SortOrder;
            match self.reading.sort_order {
                SortOrder::Modified => b.modified.cmp(&a.modified),
                SortOrder::Created => b.created.cmp(&a.created),
                SortOrder::Title => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            }.then_with(|| a.id.cmp(&b.id))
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
    fn control(
        &self,
        id: &'static str,
        glyph: &'static str,
        label: &'static str,
        selected: bool,
        disabled: bool,
        keyboard: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let presence = self.motion.presence_for(
            format!("hover:{id}"),
            self.feedback.hover == Some(id),
            120,
            90,
            0,
        );
        let pressed = self.feedback.pressed == Some(id);
        let foreground = if disabled {
            p.disabled_text()
        } else if selected {
            p.primary_text()
        } else {
            p.neutral
        };
        let button = gpui_base::Button::new(id)
            .focusable(id.starts_with("notes-") && id != "notes-format-toggle")
            .disabled(disabled)
            .accessibility_label(label)
            .aria_toggled(selected.into())
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(tokens::CONTROL_RADIUS))
            .border_1()
            .border_color(if keyboard {
                p.blue
            } else {
                transparent_black()
            })
            .focus(move |s| s.border_color(p.blue))
            .active(move |s| s.bg(material.control_fill()))
            .bg(if selected || pressed {
                material.control_fill()
            } else {
                material.control_hover().opacity(presence.alpha)
            })
            .text_color(if disabled {
                p.disabled_text()
            } else if selected {
                p.primary_text()
            } else {
                p.neutral
            })
            .when(!disabled, |s| s.cursor_pointer())
            .child(if glyph.ends_with(".svg") {
                svg()
                    .path(glyph)
                    .size(px(15.))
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
            .on_hover(cx.listener(move |v, inside, _, cx| {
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
                    if v.feedback.pressed == Some(id) {
                        v.feedback.pressed = None;
                        cx.notify();
                    }
                }),
            )
            .tooltip_above(&self.tooltips, move |_, cx| {
                cx.new(|_| NotesTooltip {
                    label,
                    night: p.night,
                })
                .into()
            })
            .on_click(cx.listener(move |v, _, w, cx| {
                v.feedback.pressed = None;
                action(v, w, cx);
            }));
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let button = {
            let bounds = self.chrome_bounds.clone();
            button.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert(id, rect);
            })
        };
        button.into_any_element()
    }
    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let l = self.language;
        let title = self.current.editor.state.doc.title();
        let disabled = self.current.editor.composing() || self.current.editor.is_locked();
        let label = div()
            .id("notes-title-label")
            .absolute()
            .left_0()
            .right(px(64.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(4.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.neutral)
            .child(div().min_w_0().truncate().child(if title.is_empty() {
                l.text("新笔记", "New note").into()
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
            .h_full()
            .flex_1()
            .min_w_0()
            .relative()
            .window_control_area(WindowControlArea::Drag)
            .child(label)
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
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let drag = {
            let bounds = self.chrome_bounds.clone();
            drag.on_prepaint(move |rect, _, _| {
                bounds.borrow_mut().insert("title-drag", rect);
            })
        };
        div()
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(10.))
            .child(self.control(
                "notes-menu",
                "icons/terminal.svg",
                l.text("搜索动作", "Search actions"),
                self.panel == Panel::Format,
                disabled,
                false,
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
                "icons/files.svg",
                if cfg!(target_os = "macos") {
                    l.text("搜索笔记 ⌘F", "Search notes ⌘F")
                } else {
                    l.text("搜索笔记 Ctrl+F", "Search notes Ctrl+F")
                },
                false,
                disabled,
                false,
                cx,
                |v, w, cx| v.panel(Panel::Browse, w, cx),
            ))
            .child(self.control(
                "notes-new",
                "icons/plus.svg",
                if cfg!(target_os = "macos") {
                    l.text("新建笔记 ⌘N", "New note ⌘N")
                } else {
                    l.text("新建笔记 Ctrl+N", "New note Ctrl+N")
                },
                false,
                disabled,
                false,
                cx,
                Self::new_note,
            ))
            .child(drag)
            .child(self.control(
                "notes-close",
                "icons/x.svg",
                l.text("隐藏便笺", "Hide note"),
                false,
                false,
                false,
                cx,
                Self::hide,
            ))
            .into_any_element()
    }
    pub(super) fn footer_action(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.format_bar || index >= TOOLS.len() {
            self.format_bar = !self.format_bar;
            self.footer_cursor = if self.format_bar { TOOLS.len() } else { 0 };
            if !self.format_bar {
                window_focus(self, w, cx);
            }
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
    fn footer(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.language;
        let p = self.palette();
        let presence = self
            .motion
            .presence_for("format-bar", self.format_bar, 160, 100, 0);
        let disabled = self.current.editor.composing()
            || self.current.editor.is_locked()
            || self.panel.query();
        let formatting = self.formatting();
        let mut row = div()
            .id("notes-format-toolbar")
            .h(px(34.))
            .flex_none()
            .relative()
            .px(px(12.))
            .flex()
            .items_center()
            .justify_end()
            .track_focus(&self.footer_focus.clone().tab_index(0).tab_stop(true))
            .tab_index(0)
            .role(Role::Toolbar)
            .aria_label(l.text("排版", "Formatting"));
        if presence.visible() {
            let strip = div()
                .absolute()
                .left(px(12.))
                .right(px(48.))
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(4.))
                .opacity(presence.alpha)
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
                            if cfg!(target_os = "macos") {
                                l.text("粗体 ⌘B", "Bold ⌘B")
                            } else {
                                l.text("粗体 Ctrl+B", "Bold Ctrl+B")
                            },
                            formatting.contains(FormatAction::Bold),
                        ),
                        Tool::Italic => (
                            "format-italic",
                            "I",
                            l.text("斜体", "Italic"),
                            formatting.contains(FormatAction::Italic),
                        ),
                        Tool::Link => (
                            "format-link",
                            "icons/link.svg",
                            l.text("链接", "Link"),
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
                    self.control(
                        id,
                        glyph,
                        label,
                        marked,
                        disabled || !self.format_bar || unavailable,
                        self.footer_focus.is_focused(w) && self.footer_cursor == i,
                        cx,
                        move |v, w, cx| v.footer_action(i, w, cx),
                    )
                }));
            row = row.child(strip);
        }
        row = row.child(self.control(
            "notes-format-toggle",
            "icons/type.svg",
            if self.format_bar {
                l.text("收起排版条", "Hide format bar")
            } else {
                l.text("展开排版条", "Show format bar")
            },
            self.format_bar,
            if self.format_bar {
                disabled
            } else {
                self.current.editor.is_locked()
            },
            self.footer_focus.is_focused(w)
                && self.footer_cursor == if self.format_bar { TOOLS.len() } else { 0 },
            cx,
            |v, w, cx| v.footer_action(TOOLS.len(), w, cx),
        ));
        row.text_color(p.neutral).into_any_element()
    }
}
impl Render for NotesWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motion.begin(self.reduced || !self.visible);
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
        let toolbar = self.toolbar(cx);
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
            .rounded(px(12.))
            .border_1()
            .border_color(material.control_edge())
            .bg(if self.reading.translucent { p.surface.opacity(0.88).into() } else { material.settings_film() })
            .font_family(tokens::DESKTOP_FONT)
            .text_color(p.primary_text())
            .text_size(px(15.))
            .line_height(px(22.))
            .track_focus(&self.focus.clone().tab_index(0).tab_stop(true))
            .tab_index(0)
            .key_context("Notes")
            .capture_key_down(cx.listener(Self::query_key))
            .on_key_down(cx.listener(Self::key))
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
        if !querying {
            if let Some(message) = self.error_text() {
                root = root.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .text_color(p.red)
                        .child(message)
                        .child(self.menu_item(
                            "notes-retry",
                            l.text("重试保存", "Retry save").into(),
                            cx,
                            |v, _, cx| {
                                v.message = None;
                                v.save_now(cx);
                            },
                        )),
                );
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
        if query_presence.visible()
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
        if small_presence.visible() && !locked && self.last_panel.small_menu() {
            let menu = self.small_menu(self.last_panel, small, cx);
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
                            .left(px(12.))
                            .bottom(px(38.))
                            .opacity(small_presence.alpha.max(0.001))
                            .child(menu),
                    ),
            );
        }
        if slash_open {
            let overlay = div()
                .absolute()
                .left(px(-1.))
                .right(px(-1.))
                .top(px(-1.))
                .bottom(px(-1.))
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
