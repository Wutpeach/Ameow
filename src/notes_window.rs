//! One lazy native editor window; all note sessions and finite save work have this owner.
use crate::ui_tooltip::TooltipExt as _;
use crate::{
    Prototype,
    tokens::{self, Palette},
    ui_text::Language,
};
use ameow_next::notes::lifecycle::{ExitKind, ExitPermit, ExitRequest, ExitStatus};
use ameow_next::notes::{
    self,
    model::{self, BlockKind, Envelope, Inline, ListStyle, Mark},
    store::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, Receipt, Session, Store, Workspace},
};
use gpui::{prelude::*, *};
use gpui_base::text::editor_host::{
    self, BlockNode, FlowPosition, ImageNode, InlineNode, LeafGeometry, Paragraph, RenderContext,
    TextMark,
};
use gpui_component::input::{Input, InputState};
use std::{cell::RefCell, collections::HashMap, ops::Range, path::PathBuf, rc::Rc, time::Duration};
#[path = "notes_chrome.rs"]
mod chrome;
#[path = "notes_editor.rs"]
mod editor;
#[path = "notes_scroll_lines.rs"]
mod scroll_lines;
#[path = "notes_scroll_blur.rs"]
mod scroll_blur;
#[cfg(windows)]
#[path = "notes_wheel.rs"]
mod wheel;
#[path = "notes_native.rs"]
mod native;
#[path = "notes_popup.rs"]
mod popup;
#[path = "notes_notice.rs"]
mod notice;
#[path = "notes_window_preferences.rs"]
mod note_preferences;
#[cfg(all(test, feature = "screen-tools-fixture"))]
#[path = "notes_window/export_tests.rs"]
mod export_tests;
#[cfg(all(feature = "notes-fixture", not(debug_assertions)))]
compile_error!("Notes fixtures must never ship in release builds");
#[cfg(all(feature = "notes-fixture", debug_assertions))]
#[path = "notes_fixture.rs"]
pub(super) mod fixture;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Editor,
    Browse,
    Deleted,
    Format,
    Headings,
    Lists,
    Link,
    Preview,
}
impl Panel {
    fn query(self) -> bool {
        matches!(self, Self::Browse | Self::Deleted | Self::Format)
    }
    fn small_menu(self) -> bool {
        matches!(self, Self::Headings | Self::Lists)
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FormatAction {
    Bold,
    Italic,
    Paragraph,
    Heading,
    Heading2,
    Heading3,
    Bullets,
    Numbers,
    Task,
    Link,
    Image,
    PreviewImage,
    RemoveImage,
    ExportText,
    ExportMarkdown,
    Delete,
    Paste,
    PastePlain,
}
impl FormatAction {
    const ALL: [Self; 18] = [
        Self::Bold,
        Self::Italic,
        Self::Paragraph,
        Self::Heading,
        Self::Heading2,
        Self::Heading3,
        Self::Bullets,
        Self::Numbers,
        Self::Task,
        Self::Link,
        Self::Image,
        Self::Paste,
        Self::PastePlain,
        Self::PreviewImage,
        Self::RemoveImage,
        Self::ExportText,
        Self::ExportMarkdown,
        Self::Delete,
    ];
    fn label(self, l: Language) -> &'static str {
        match self {
            Self::Bold => l.text("粗体", "Bold"),
            Self::Italic => l.text("斜体", "Italic"),
            Self::Paragraph => l.text("正文", "Paragraph"),
            Self::Heading => l.text("一级标题", "Heading 1"),
            Self::Heading2 => l.text("二级标题", "Heading 2"),
            Self::Heading3 => l.text("三级标题", "Heading 3"),
            Self::Bullets => l.text("无序列表", "Bulleted list"),
            Self::Numbers => l.text("有序列表", "Numbered list"),
            Self::Task => l.text("待办", "Task list"),
            Self::Link => l.text("链接…", "Link…"),
            Self::Image => l.text("插入图片…", "Insert image…"),
            Self::PreviewImage => l.text("预览所选图片", "Preview selected image"),
            Self::RemoveImage => l.text("移除所选图片", "Remove selected image"),
            Self::ExportText => l.text("导出纯文本…", "Export text…"),
            Self::ExportMarkdown => l.text("导出 Markdown 与图片…", "Export Markdown with images…"),
            Self::Delete => l.text("移到最近删除", "Move to Recently deleted"),
            Self::Paste => l.text("粘贴", "Paste"),
            Self::PastePlain => l.text("粘贴为纯文本", "Paste as plain text"),
        }
    }
    fn shortcut(self) -> &'static str {
        match (self, cfg!(target_os = "macos")) {
            (Self::Bold, true) => "⌘B",
            (Self::Bold, false) => "Ctrl+B",
            (Self::Italic, true) => "⌘I",
            (Self::Italic, false) => "Ctrl+I",
            (Self::Link, true) => "⌘K",
            (Self::Link, false) => "Ctrl+K",
            (Self::Paste, true) => "⌘V",
            (Self::Paste, false) => "Ctrl+V",
            (Self::PastePlain, true) => "⌘⇧V",
            (Self::PastePlain, false) => "Ctrl+Shift+V",
            _ => "",
        }
    }
    fn native(self) -> Option<model::FormatCommand> {
        Some(match self {
            Self::Bold => model::FormatCommand::Toggle(Mark::Bold),
            Self::Italic => model::FormatCommand::Toggle(Mark::Italic),
            Self::Paragraph => model::FormatCommand::Block(BlockKind::Paragraph),
            Self::Heading | Self::Heading2 | Self::Heading3 => {
                model::FormatCommand::Block(BlockKind::Heading {
                    level: match self {
                        Self::Heading2 => 2,
                        Self::Heading3 => 3,
                        _ => 1,
                    },
                })
            }
            Self::Bullets => model::FormatCommand::Block(BlockKind::ListItem {
                style: ListStyle::Unordered,
            }),
            Self::Numbers => model::FormatCommand::Block(BlockKind::ListItem {
                style: ListStyle::Ordered,
            }),
            Self::Task => model::FormatCommand::Block(BlockKind::ListItem {
                style: ListStyle::Task { checked: false },
            }),
            _ => return None,
        })
    }
}
struct SlashContext {
    bookmark: u64,
    filter: String,
    selected: usize,
    anchor: Option<(Point<Pixels>, Pixels)>,
}
struct CharacterCount {
    block: std::sync::Arc<model::Block>,
    bytes: usize,
    excluded: Option<Range<usize>>,
    count: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum SwitchRequest {
    Note(String),
    New,
    Restore(String),
    TrashCurrent(String),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QuitState {
    Open,
    Saving,
    Committed,
}
#[derive(Clone, Copy)]
pub(super) enum Settle {
    Quit,
    Disable,
    Permit(ExitRequest),
    Data,
}
impl Settle {
    fn recovery(self) -> bool {
        !matches!(
            self,
            Self::Permit(ExitRequest {
                kind: ExitKind::Update { interactive: false },
                ..
            })
        )
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum FeedbackSource {
    Save,
    Import,
    Export,
    General,
}

#[derive(Default)]
struct TransferFeedback {
    attempt: u64,
    message: Option<String>,
}

pub(super) struct NotesWindow {
    handle: AnyWindowHandle,
    main: Option<WeakEntity<Prototype>>,
    pub(super) store: Store,
    workspace: Workspace,
    reading: notes::preferences::Preferences,
    capture_restore: bool,
    data_request: Option<note_preferences::DataRequest>,
    retention_task: Option<Task<()>>,
    current: Session,
    others: HashMap<String, Session>,
    focus: FocusHandle,
    header_focus: [FocusHandle; 3],
    close_focus: FocusHandle,
    popup: popup::Owner,
    deletion_notice: notice::State,
    pending_deletions: Vec<Receipt>,
    menu_focus: FocusHandle,
    note_row_focus: [FocusHandle; 2],
    permanent_prompt: bool,
    menu_cursor: usize,
    menu_scroll: ScrollHandle,
    footer_focus: FocusHandle,
    footer_cursor: usize,
    feedback: chrome::Feedback,
    #[cfg(windows)]
    native_pointer: Option<std::rc::Rc<native::pointer::Pointer>>,
    field: Entity<InputState>,
    tooltips: crate::ui_tooltip::Host,
    panel: Panel,
    last_panel: Panel,
    slash: Option<SlashContext>,
    panel_bookmark: Option<u64>,
    panel_scroll: Point<Pixels>,
    format_bar: bool,
    character_counts: Vec<CharacterCount>,
    motion: crate::ui_motion::Motion,
    reduced: bool,
    query: String,
    pending_switch: Option<SwitchRequest>,
    preview: Option<String>,
    preview_bookmark: Option<u64>,
    message: Option<String>,
    save_feedback: Option<String>,
    transfer_attempt: u64,
    image_feedback: TransferFeedback,
    export_feedback: TransferFeedback,
    composition_notice: bool,
    exported: Option<PathBuf>,
    language: Language,
    night: bool,
    layout: Option<CurrentLayout>,
    scroll: ScrollHandle,
    scroll_blur: scroll_blur::Cache,
    #[cfg(windows)]
    wheel_motion: Option<wheel::WheelMotion>,
    selecting: bool,
    reveal_caret: bool,
    save_task: Option<Task<()>>,
    debounce: Option<Task<()>>,
    operations: Vec<Task<()>>,
    export_task: Option<Task<()>>,
    #[cfg(all(test, feature = "screen-tools-fixture"))]
    export_test_gate: Option<std::sync::Arc<export_tests::WriteGate>>,
    imports: usize,
    pending_imports: Vec<PendingImport>,
    workspace_dirty: bool,
    settle: Option<Settle>,
    external_exit: Option<(u64, std::sync::Arc<ExitPermit>)>,
    last_composition_cancel: Option<std::time::Instant>,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    trace: Option<PathBuf>,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    hidden_fixture: bool,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    native_popup_fixture: bool,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    chrome_bounds: std::rc::Rc<std::cell::RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    task_probe_style: Option<u8>,
    _subscriptions: Vec<Subscription>,
    pub(super) visible: bool,
}
struct CurrentLayout {
    generation: u64,
    viewport: Size<Pixels>,
    scroll: Point<Pixels>,
    leaves: Vec<(u64, usize, usize)>,
    geometry: HashMap<u64, LeafGeometry>,
    scroll_lines: Vec<scroll_lines::Line>,
}
impl CurrentLayout {
    fn caret(&self, byte: usize) -> Option<(Point<Pixels>, Pixels)> {
        let (id, p, height) = self.document_caret(byte)?;
        let Some(line) = self.scroll_lines.iter().find(|line| line.contains(id, p.y)) else {
            return Some((p, height));
        };
        Some((line.transform(p), height * line.scale))
    }

    fn document_caret(&self, byte: usize) -> Option<(u64, Point<Pixels>, Pixels)> {
        let (id, base, len) = self
            .leaves
            .iter()
            .find(|(_, base, len)| byte >= *base && byte <= *base + *len)?;
        let g = self.geometry.get(id)?;
        Some((
            *id,
            g.position_for_index((byte - base).min(*len)),
            g.caret_height(),
        ))
    }
    fn hit(&self, p: Point<Pixels>) -> Option<usize> {
        self.hit_at(p, true)
    }

    fn hit_at(&self, p: Point<Pixels>, use_painted_lines: bool) -> Option<usize> {
        let (id, base, _) = self
            .leaves
            .iter()
            .filter(|(id, _, _)| self.geometry.contains_key(id))
            .min_by(|a, b| {
                let d = |id| {
                    let r = self.geometry[&id].bounds();
                    if p.y < r.top() {
                        (r.top() - p.y).as_f32()
                    } else if p.y > r.bottom() {
                        (p.y - r.bottom()).as_f32()
                    } else {
                        0.
                    }
                };
                d(a.0).total_cmp(&d(b.0))
            })?;
        let p = if use_painted_lines {
            self.scroll_lines.iter().find(|line| line.contains(*id, p.y))
                .map_or(p, |line| line.untransform(p))
        } else {
            p
        };
        Some(base + self.geometry[id].index_for_position(p))
    }
}
impl NotesWindow {
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn notes_fixture_hold_import(&mut self) {
        self.imports += 1;
    }
    pub(super) fn matches_preferences(
        &self,
        night: bool,
        language: Language,
        reduced: bool,
    ) -> bool {
        self.night == night && self.language == language && self.reduced == reduced
    }
    pub(super) fn preferences(
        &mut self,
        night: bool,
        language: Language,
        reduced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.night = night;
        native::configure(window, night);
        self.language = language;
        self.reduced = reduced;
        if matches!(self.panel, Panel::Browse | Panel::Deleted) {
            let placeholder = if self.panel == Panel::Deleted {
                language.text("搜索最近删除…", "Search Recently Deleted…")
            } else {
                language.text("搜索笔记…", "Search notes…")
            };
            self.field.update(cx, |field, cx| {
                field.set_placeholder(placeholder, window, cx)
            });
        }
        cx.notify();
    }
    fn new(
        main: Option<WeakEntity<Prototype>>,
        store: Store,
        workspace: Workspace,
        language: Language,
        night: bool,
        reduced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        window.set_window_title("Ameow · Notes");
        #[cfg(not(all(test, feature = "screen-tools-fixture")))]
        native::configure(window, night);
        let (notes, mut errors) = store.list();
        let reading = store.preferences().unwrap_or_else(|error| { errors.push(error); Default::default() });
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if std::env::args().any(|a| a == "--notes-fixture") {
            let record = serde_json::json!({"native":native::snapshot(window),"hostAttached":main.is_some(),"builder":"notes_window::window_options"});
            let _ = std::fs::write(
                store.root.join("created-native.json"),
                serde_json::to_vec_pretty(&record).unwrap(),
            );
        }
        let recent = workspace
            .recent
            .as_ref()
            .and_then(|id| {
                notes
                    .iter()
                    .find(|n| &n.note_id == id && n.deleted_at.is_none())
            })
            .or_else(|| notes.iter().find(|n| n.deleted_at.is_none()));
        let current = Session::new(
            recent.cloned().unwrap_or_else(Envelope::blank),
            recent.is_some(),
        )
        .expect("validated note");
        let others = notes
            .into_iter()
            .filter(|n| n.note_id != current.envelope.note_id)
            .filter_map(|n| Session::new(n, true).ok())
            .map(|s| (s.envelope.note_id.clone(), s))
            .collect();
        let focus = cx.focus_handle();
        let field = cx.new(|cx| {
            InputState::new(window, cx).placeholder(language.text("搜索笔记…", "Search notes…"))
        });
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |v, cx| v.hide(window, cx));
            false
        });
        let subscriptions = vec![
            cx.on_release(|v, cx| { v.dismiss_popup(cx); v.clear_deleted_notice(cx); }),
            cx.observe_window_bounds(window, |v, window, cx| {
                v.stop_wheel();
                v.remember_bounds(window);
                v.schedule_save(cx);
                cx.notify();
            }),
            cx.observe_window_activation(window, |v, w, cx| {
                if !w.is_window_active() {
                    v.stop_wheel();
                    v.feedback.clear_controls();
                    v.selecting = false;
                    v.tooltips.hide(cx);
                    cx.notify();
                }
            }),
            cx.observe(&field, |v, field, cx| {
                let query = field.read(cx).value().to_string();
                if v.query != query {
                    v.query = query;
                    v.pending_switch = None;
                    v.menu_cursor = 0;
                    v.menu_scroll.set_offset(point(px(0.), px(0.)));
                }
                cx.notify();
            }),
        ];
        let mut view = Self {
            handle: window.window_handle(),
            main,
            store,
            workspace,
            reading,
            capture_restore: false,
            data_request: None,
            retention_task: None,
            current,
            others,
            focus,
            header_focus: std::array::from_fn(|_| cx.focus_handle()),
            close_focus: cx.focus_handle(),
            popup: popup::Owner::default(),
            deletion_notice: notice::State::default(),
            pending_deletions: Vec::new(),
            menu_focus: cx.focus_handle(),
            note_row_focus: std::array::from_fn(|_| cx.focus_handle()),
            permanent_prompt: false,
            menu_cursor: 0,
            menu_scroll: ScrollHandle::new(),
            footer_focus: cx.focus_handle(),
            footer_cursor: 0,
            feedback: chrome::Feedback::default(),
            #[cfg(all(windows, not(all(test, feature = "screen-tools-fixture"))))]
            native_pointer: native::pointer::Pointer::install(window, cx),
            #[cfg(all(windows, test, feature = "screen-tools-fixture"))]
            native_pointer: None,
            field,
            tooltips: crate::ui_tooltip::Host::new(cx),
            panel: Panel::Editor,
            last_panel: Panel::Editor,
            slash: None,
            panel_bookmark: None,
            panel_scroll: point(px(0.), px(0.)),
            format_bar: false,
            character_counts: Vec::new(),
            motion: crate::ui_motion::Motion::default(),
            reduced,
            query: String::new(),
            pending_switch: None,
            preview: None,
            preview_bookmark: None,
            message: (!errors.is_empty()).then(|| errors.join("\n")),
            save_feedback: None,
            transfer_attempt: 0,
            image_feedback: TransferFeedback::default(),
            export_feedback: TransferFeedback::default(),
            composition_notice: false,
            exported: None,
            language,
            night,
            layout: None,
            scroll: ScrollHandle::new(),
            scroll_blur: scroll_blur::Cache::default(),
            #[cfg(windows)]
            wheel_motion: None,
            selecting: false,
            reveal_caret: false,
            save_task: None,
            debounce: None,
            operations: Vec::new(),
            export_task: None,
            #[cfg(all(test, feature = "screen-tools-fixture"))]
            export_test_gate: None,
            imports: 0,
            pending_imports: Vec::new(),
            workspace_dirty: false,
            settle: None,
            external_exit: None,
            last_composition_cancel: None,
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            trace: None,
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            hidden_fixture: false,
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            native_popup_fixture: false,
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            chrome_bounds: Default::default(),
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            task_probe_style: None,
            _subscriptions: subscriptions,
            visible: false,
        };
        if view.main.is_none() {
            view.start_retention(cx);
        }
        view
    }
    fn error_text(&self) -> Option<String> {
        self.error_feedback().map(|(_, text)| text)
    }
    fn error_feedback(&self) -> Option<(FeedbackSource, String)> {
        self.save_feedback.clone()
            .or_else(|| self.all_sessions().find_map(|session| session.error.clone()))
            .map(|error| (FeedbackSource::Save, error))
            .or_else(|| {
                [
                    (FeedbackSource::Import, &self.image_feedback),
                    (FeedbackSource::Export, &self.export_feedback),
                ]
                .into_iter()
                .filter_map(|(source, feedback)| {
                    Some((feedback.attempt, source, feedback.message.as_ref()?))
                })
                .max_by_key(|(attempt, _, _)| *attempt)
                .map(|(_, source, text)| (source, text.clone()))
            })
            .or_else(|| self.message.clone().map(|error| (FeedbackSource::General, error)))
    }
    fn save_can_retry(&self) -> bool {
        self.workspace_dirty || self.all_sessions().any(Session::dirty)
    }
    fn next_transfer_attempt(&mut self) -> u64 {
        self.transfer_attempt += 1;
        self.transfer_attempt
    }
    fn record_transfer(&mut self, source: FeedbackSource, attempt: u64, error: Option<String>) {
        let feedback = match source {
            FeedbackSource::Import => &mut self.image_feedback,
            FeedbackSource::Export => &mut self.export_feedback,
            _ => unreachable!("only transfer outcomes carry an attempt"),
        };
        if attempt >= feedback.attempt {
            feedback.attempt = attempt;
            feedback.message = error;
        }
    }
    fn dismiss_feedback(&mut self, source: FeedbackSource) {
        match source {
            FeedbackSource::Save if !self.save_can_retry() => {
                self.save_feedback = None;
                for session in std::iter::once(&mut self.current).chain(self.others.values_mut()) {
                    session.error = None;
                }
            }
            FeedbackSource::Save => {}
            FeedbackSource::Import => self.image_feedback.message = None,
            FeedbackSource::Export => self.export_feedback.message = None,
            FeedbackSource::General => self.message = None,
        }
    }
    fn palette(&self) -> Palette {
        Palette::new(self.night)
    }
    fn current_layout(&self, window: &Window) -> Option<&CurrentLayout> {
        self.layout.as_ref().filter(|l| {
            l.generation == self.current.editor.generation
                && l.viewport == window.viewport_size()
                && l.scroll == self.scroll.offset()
        })
    }
    fn remember_bounds(&mut self, window: &Window) {
        let b = window.bounds();
        // A hotkey or capture can hide Notes before Windows ends the move loop.
        #[cfg(windows)]
        let b = self.pending_origin(window).map_or(b, |origin| Bounds::new(origin, b.size));
        self.workspace.bounds = Some([
            b.origin.x.into(),
            b.origin.y.into(),
            b.size.width.into(),
            b.size.height.into(),
        ]);
        self.workspace_dirty = true;
    }
    #[cfg(windows)]
    fn pending_origin(&self, window: &Window) -> Option<Point<Pixels>> {
        self.native_pointer.as_ref()?.pending_origin(window.scale_factor())
    }
    fn remember_position(&mut self) {
        let y = f32::from(self.scroll.offset().y);
        if self.current.envelope.scroll != y {
            self.current.envelope.scroll = y;
            self.current.editor.revision += 1;
        }
    }
    fn changed(
        &mut self,
        event: &str,
        result: notes::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_wheel();
        if let Err(e) = result {
            self.message = Some(e);
        } else if !self.all_sessions().any(|s| s.editor.composing()) {
            self.composition_notice = false;
        }
        self.sync_slash(event == "slash_trigger", window);
        if !self.pending_imports.is_empty() {
            self.apply_imports(window, cx);
        }
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
        self.reveal_caret = true;
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if let Some(path) = &self.trace {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(
                    f,
                    "{}",
                    serde_json::json!({"event":event,"revision":self.current.editor.revision,"selection":self.current.editor.state.selection,"marked":self.current.editor.marked(),"history":self.current.editor.history_len(),"plain":self.current.editor.state.doc.plain(),"savedRevision":self.current.saved_revision})
                );
            }
        }
        let _ = event;
        let main = self.main.clone();
        cx.defer(move |cx| {
            if let Some(main) = main {
                let _ = main.update(cx, |main, _| {
                    if let Some(ui) = &main.downloads {
                        ui.updates.user_interaction();
                    }
                });
            }
        });
        self.schedule_save(cx);
        cx.notify();
    }
    fn ensure_caret_visible(&mut self, window: &Window) -> bool {
        if let Some((p, h)) = self
            .current_layout(window)
            .and_then(|l| l.document_caret(self.current.editor.state.selection.head).map(|(_, p, h)| (p, h)))
        {
            let top = px(56.);
            let bottom = chrome::editor_clear_bottom(window.viewport_size());
            let dy = if p.y < top {
                top - p.y
            } else if p.y + h > bottom {
                bottom - p.y - h
            } else {
                px(0.)
            };
            if dy != px(0.) {
                let offset = self.scroll.offset();
                self.scroll.set_offset(point(offset.x, offset.y + dy));
                return true;
            }
        }
        false
    }
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.debounce = Some(cx.spawn(async |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(450))
                .await;
            let _ = view.update(cx, |v, cx| {
                v.debounce = None;
                v.save_now(cx);
            });
        }));
    }
    fn all_sessions(&self) -> impl Iterator<Item = &Session> {
        std::iter::once(&self.current).chain(self.others.values())
    }
    fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        if self.current.envelope.note_id == id {
            Some(&mut self.current)
        } else {
            self.others.get_mut(id)
        }
    }
    fn save_now(&mut self, cx: &mut Context<Self>) {
        self.debounce = None;
        if self.save_task.is_some() {
            return;
        }
        self.remember_position();
        let mut work = Vec::new();
        let mut snapshot_error = None;
        for s in self
            .all_sessions()
            .filter(|s| s.dirty() && !s.editor.composing())
        {
            match s.snapshot() {
                Ok(mut e) => {
                    if let Some(change) = s.list_change {
                        change.apply(&mut e);
                    }
                    work.push((
                        Receipt {
                            note_id: e.note_id.clone(),
                            session_id: s.id.clone(),
                            revision: e.revision,
                            modified_at: e.modified_at,
                        },
                        e,
                        s.list_change,
                    ));
                }
                Err(e) => {
                    snapshot_error = Some(e);
                    break;
                }
            }
        }
        if let Some(error) = snapshot_error {
            self.save_feedback = Some(error);
            self.discard_list_changes();
            self.failed_settle(cx);
            return;
        }
        let workspace = self.workspace_dirty.then(|| self.workspace.clone());
        if work.is_empty() && workspace.is_none() {
            self.finish_pending_switch(cx);
            self.finish_settle(cx);
            return;
        }
        let store = self.store.clone();
        self.save_task = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let results = work
                        .into_iter()
                        .map(|(r, e, list_change)| {
                            let result = store.save(&e);
                            (r, result, list_change)
                        })
                        .collect::<Vec<_>>();
                    let workspace_result = workspace.map(|w| {
                        if results.iter().any(|(_, r, _)| r.is_err()) {
                            Err("Notes settings retained until notes save succeeds".into())
                        } else {
                            store.save_workspace(&w)
                        }
                    });
                    (results, workspace_result)
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                v.save_task = None;
                let mut failed = false;
                let selected = if matches!(v.panel, Panel::Browse | Panel::Deleted) && !result.0.is_empty() {
                    v.note_rows(v.panel == Panel::Deleted).into_iter().nth(v.menu_cursor).map(|row| row.id)
                } else {
                    None
                };
                let mut list_changed = false;
                let mut deleted = false;
                for (r, result, list_change) in result.0 {
                    failed |= result.is_err();
                    let saved = result.is_ok();
                    let mut saved_deletion = false;
                    if let Some(s) = v.session_mut(&r.note_id).filter(|s| s.id == r.session_id) {
                        list_changed |= saved && (list_change.is_some() || s.envelope.modified_at != r.modified_at);
                        if let Some(change) = list_change {
                            if saved {
                                change.apply(&mut s.envelope);
                            }
                            s.list_change = None;
                        }
                        s.acknowledge(&r, result);
                        saved_deletion = saved && s.envelope.deleted_at.is_some();
                    }
                    let matching = v.pending_deletions.iter().position(|pending|
                        pending.note_id == r.note_id && pending.session_id == r.session_id
                            && pending.revision <= r.revision);
                    if let Some(index) = matching {
                        if saved_deletion {
                            v.pending_deletions.remove(index);
                            deleted = true;
                        } else if matches!(list_change, Some(notes::store::ListChange::Trash(_))) {
                            v.pending_deletions.remove(index);
                        }
                    }
                }
                if deleted { v.show_deleted_notice(cx); }
                if list_changed && let Some(id) = selected.as_deref() {
                    v.keep_note_selection(id, cx);
                }
                if failed {
                    v.save_feedback = None;
                }
                if let Some(result) = result.1 {
                    match result {
                        Ok(()) => {}
                        Err(e) => {
                            v.workspace_dirty = true;
                            if !failed {
                                v.save_feedback = Some(e);
                            }
                            failed = true;
                        }
                    }
                }
                if failed {
                    v.pending_switch = None;
                    let recovery = v.settle.is_some_and(Settle::recovery);
                    v.discard_list_changes();
                    v.failed_settle(cx);
                    v.reveal_error(recovery, cx);
                } else if v.all_sessions().any(Session::dirty) || v.workspace_dirty {
                    v.save_now(cx);
                } else {
                    v.save_feedback = None;
                    v.finish_pending_switch(cx);
                    v.finish_settle(cx);
                }
                cx.notify();
            });
        }));
        self.workspace_dirty = false;
    }
    fn discard_list_changes(&mut self) {
        let mut discarded = false;
        for session in std::iter::once(&mut self.current).chain(self.others.values_mut()) {
            discarded |= session.list_change.take().is_some();
        }
        let deleted_sessions: Vec<_> = self.all_sessions()
            .filter(|session| session.envelope.deleted_at.is_some())
            .map(|session| (session.envelope.note_id.clone(), session.id.clone())).collect();
        self.pending_deletions.retain(|pending| deleted_sessions.iter()
            .any(|(note, session)| *note == pending.note_id && *session == pending.session_id));
        if discarded {
            let notice = self.language.text(
                "笔记列表更改未保存，请重新操作。",
                "List changes were not saved. Try the row action again.",
            );
            let error = self.save_feedback.take().or_else(|| self.all_sessions().find_map(|s| s.error.clone()));
            self.save_feedback = Some(match error {
                Some(error) => format!("{error}\n{notice}"),
                None => notice.into(),
            });
        }
    }

    fn reveal_error(&mut self, activate: bool, cx: &mut Context<Self>) {
        let h = self.handle;
        if !activate || self.notes_capture_hidden(cx) {
            return;
        }
        #[cfg(all(test, feature = "screen-tools-fixture"))]
        if self.export_test_gate.is_some() { return; }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.hidden_fixture {
            return;
        }
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, w, cx| {
                let _ = view.update(cx, |v,cx| {
                    if !v.notes_capture_hidden(cx) { native::show(w,cx); }
                });
            });
        });
        self.visible = true;
    }
    fn finish_settle(&mut self, cx: &mut Context<Self>) {
        if self.imports > 0
            || self.export_task.is_some()
            || self
                .all_sessions()
                .any(|s| s.editor.composing() || s.dirty())
        {
            return;
        }
        if matches!(self.settle, Some(Settle::Disable)) && self.workspace.enabled {
            self.workspace.enabled = false;
            self.workspace_dirty = true;
            self.save_now(cx);
            return;
        }
        if let Some(action) = self.settle.take() {
            if matches!(action, Settle::Data) {
                self.run_data_request(cx);
                return;
            }
            if let Settle::Permit(request) = action {
                let granted = self
                    .external_exit
                    .as_ref()
                    .is_some_and(|(id, gate)| *id == request.id && gate.grant(request.id));
                if !granted {
                    self.external_exit = None;
                    self.lock_editing(false);
                }
                return;
            }
            let main = self.main.clone();
            let h = self.handle;
            cx.defer(move |cx| {
                if let Some(main) = main {
                    let _ = main.update(cx, |main, cx| {
                        match action {
                            Settle::Quit => {
                                main.notes_quit = QuitState::Committed;
                                if main.downloads.is_some() {
                                    main.stop_and_exit(cx);
                                } else {
                                    main.quit_after_notes(cx);
                                }
                            }
                            Settle::Disable => {
                                main.notes_enabled = false;
                                main.notes_shortcut.suspend();
                                main.stop_notes_listener();
                                main.notes_window = None;
                                main.notes_view = None;
                            }
                            Settle::Permit(_) => unreachable!(),
                            Settle::Data => unreachable!(),
                        }
                        cx.notify();
                    });
                } else if matches!(action, Settle::Quit) {
                    cx.quit();
                }
                if matches!(action, Settle::Disable) {
                    let _ = h.update(cx, |_, w, _| w.remove_window());
                }
            });
        }
    }
    fn failed_settle(&mut self, cx: &mut Context<Self>) {
        self.lock_editing(false);
        match self.settle.take() {
            Some(Settle::Disable) => {
                self.workspace.enabled = true;
                self.workspace_dirty = true;
            }
            Some(Settle::Quit) => {
                let main = self.main.clone();
                cx.defer(move |cx| {
                    if let Some(main) = main {
                        let _ = main.update(cx, |main, cx| {
                            main.cancel_notes_quit(cx);
                            if let Some(ui) = &mut main.downloads {
                                ui.exit_when_stopped = false;
                            }
                            cx.notify();
                        });
                    }
                });
            }
            Some(Settle::Permit(request)) => {
                if let Some((id, gate)) = self.external_exit.take() {
                    if id == request.id {
                        gate.reject(id);
                    }
                }
            }
            Some(Settle::Data) => {
                self.fail_data_request(cx);
            }
            None => {}
        }
    }
    pub(super) fn settle(&mut self, action: Settle, cx: &mut Context<Self>) -> bool {
        if let Some(active) = self.settle {
            if matches!((action, active), (Settle::Disable, Settle::Permit(_))) {
                if self.external_exit.as_ref().is_some_and(|(_, gate)| {
                    gate.current()
                        .is_some_and(|r| r.status == ExitStatus::Granted)
                }) {
                    return false;
                }
                if let Some((id, gate)) = self.external_exit.take() {
                    gate.reject(id);
                }
                self.settle = None;
                self.lock_editing(false);
            } else {
                return false;
            }
        }
        // A completed local action may still be delivering its deferred owner callback.
        if self.current.editor.is_locked() {
            return false;
        }
        if self.all_sessions().any(|s| s.editor.composing()) {
            self.settle = Some(action);
            self.failed_settle(cx);
            self.composition_notice = true;
            self.reveal_error(action.recovery(), cx);
            cx.notify();
            return false;
        }
        self.lock_editing(true);
        self.settle = Some(action);
        self.save_now(cx);
        true
    }
    fn settle_external(
        &mut self,
        request: ExitRequest,
        gate: std::sync::Arc<ExitPermit>,
        cx: &mut Context<Self>,
    ) {
        if self.settle.is_some() || self.current.editor.is_locked() {
            gate.reject(request.id);
            return;
        }
        self.external_exit = Some((request.id, gate.clone()));
        if !self.settle(Settle::Permit(request), cx) {
            gate.reject(request.id);
        }
    }
    fn cancel_external(&mut self, id: u64, cx: &mut Context<Self>) {
        if self
            .external_exit
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            self.external_exit = None;
            if matches!(self.settle, Some(Settle::Permit(_))) {
                self.settle = None;
            }
            self.lock_editing(false);
            cx.notify();
        }
    }
    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing()
            || self
                .field
                .update(cx, |f, cx| f.marked_text_range(window, cx).is_some())
        {
            return;
        }
        self.stop_wheel();
        self.cancel_slash();
        self.release_panel_bookmark();
        self.remember_bounds(window);
        self.remember_position();
        self.save_now(cx);
        self.dismiss_popup(cx);
        self.clear_deleted_notice(cx);
        #[cfg(not(all(test, feature = "screen-tools-fixture")))]
        native::hide(window);
        window.blur(cx);
        self.visible = false;
        self.panel = Panel::Editor;
        self.last_panel = Panel::Editor;
        self.pending_switch = None;
        self.feedback = chrome::Feedback::default();
        self.tooltips.hide(cx);
        self.motion = crate::ui_motion::Motion::default();
        self.selecting = false;
        cx.notify();
    }
    fn lock_editing(&mut self, locked: bool) {
        if locked {
            self.stop_wheel();
        }
        self.current.editor.set_locked(locked);
        for s in self.others.values_mut() {
            s.editor.set_locked(locked);
        }
    }
    fn select(&mut self, anchor: usize, head: usize, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.current.editor.select(anchor, head);
        self.changed("selection", r, window, cx);
    }
    fn switch(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        self.stop_wheel();
        self.pending_switch = None;
        self.cancel_slash();
        self.release_panel_bookmark();
        if let Some(id) = self.preview_bookmark.take() {
            self.current.editor.forget_bookmark(id);
        }
        self.preview = None;
        if id != self.current.envelope.note_id {
            self.remember_position();
            if let Some(next) = self.others.remove(&id) {
                let old = std::mem::replace(&mut self.current, next);
                self.others.insert(old.envelope.note_id.clone(), old);
            }
        }
        self.workspace.recent = Some(id);
        self.workspace_dirty = true;
        self.restore_parent_focus(window, cx);
        self.panel = Panel::Editor;
        self.layout = None;
        self.scroll
            .set_offset(point(px(0.), px(self.current.envelope.scroll)));
        window.focus(&self.focus, cx);
        self.schedule_save(cx);
        cx.notify();
    }
    fn request_switch(
        &mut self,
        request: SwitchRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.window_handle() != self.handle {
            if !self.query_composing(window, cx) {
                self.on_editor(window, cx, move |v, w, cx| v.request_switch(request, w, cx));
            }
            return;
        }
        if self.current.editor.composing()
            || self.current.editor.is_locked()
            || self
                .field
                .update(cx, |f, cx| f.marked_text_range(window, cx).is_some())
        {
            return;
        }
        self.stop_wheel();
        self.remember_position();
        let leaving =
            !matches!(&request,SwitchRequest::Note(id) if *id==self.current.envelope.note_id);
        if leaving && (self.current.dirty() || self.imports > 0 || self.save_task.is_some()) {
            self.pending_switch = Some(request);
            self.save_now(cx);
            cx.notify();
        } else {
            self.complete_switch(request, window, cx);
        }
    }
    fn complete_switch(
        &mut self,
        request: SwitchRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = match request {
            SwitchRequest::Note(id) => {
                let Some(target) = self.session_mut(&id) else {
                    return;
                };
                if target.envelope.deleted_at.is_some()
                    || matches!(target.list_change, Some(notes::store::ListChange::Trash(_)))
                {
                    return;
                }
                id
            }
            SwitchRequest::New => {
                let session = Session::new(Envelope::blank(), false).unwrap();
                let id = session.envelope.note_id.clone();
                self.others.insert(id.clone(), session);
                id
            }
            SwitchRequest::TrashCurrent(id) => {
                if self.current.envelope.note_id == id && self.current.envelope.deleted_at.is_none() {
                    self.delete_current(window, cx);
                }
                return;
            }
            SwitchRequest::Restore(id) => {
                let Some(session) = self.session_mut(&id) else {
                    return;
                };
                if let Err(error) = session.set_deleted(false) {
                    self.message = Some(error);
                    cx.notify();
                    return;
                }
                id
            }
        };
        self.switch(id, window, cx);
        self.save_now(cx);
    }
    fn finish_pending_switch(&mut self, cx: &mut Context<Self>) {
        if self.current.editor.is_locked() {
            self.pending_switch = None;
            return;
        }
        if self.current.dirty() || self.current.editor.composing() || self.imports > 0 {
            return;
        }
        let Some(target) = self.pending_switch.clone() else {
            return;
        };
        let view = cx.weak_entity();
        let handle = self.handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = view.update(cx, |v, cx| {
                    if v.pending_switch.as_ref() == Some(&target)
                        && !v.current.dirty()
                        && !v.current.editor.composing()
                        && !v.current.editor.is_locked()
                        && !v.field.update(cx, |field, cx| {
                            field.marked_text_range(window, cx).is_some()
                        })
                    {
                        v.pending_switch = None;
                        v.complete_switch(target, window, cx);
                    }
                });
            });
        });
    }
    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_switch(SwitchRequest::New, window, cx);
    }
    fn panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if window.window_handle() != self.handle {
            if !self.query_composing(window, cx) {
                self.on_editor(window, cx, move |v, w, cx| v.panel(panel, w, cx));
            }
            return;
        }
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        if (self.panel.query() || self.panel == Panel::Link)
            && self.field.update(cx, |field, cx| {
                field.marked_text_range(window, cx).is_some()
            })
        {
            return;
        }
        self.stop_wheel();
        self.cancel_slash();
        if self.panel == Panel::Editor && panel != Panel::Editor {
            self.panel_bookmark = Some(self.current.editor.bookmark());
            self.panel_scroll = self.scroll.offset();
        }
        if panel == Panel::Editor {
            if let Some(id) = self.panel_bookmark.take() {
                if let Some(selection) = self.current.editor.bookmarked(id).cloned() {
                    let _ = self.current.editor.select(selection.anchor, selection.head);
                }
                self.current.editor.forget_bookmark(id);
                self.scroll.set_offset(self.panel_scroll);
            }
        }
        if self.panel == Panel::Preview && panel != Panel::Preview {
            if let Some(id) = self.preview_bookmark.take() {
                self.current.editor.forget_bookmark(id);
            }
            self.preview = None;
        }
        self.pending_switch = None;
        if !panel.query() && panel != Panel::Link { self.restore_parent_focus(window, cx); }
        self.panel = panel;
        self.selecting = false;
        self.tooltips.hide(cx);
        if panel != Panel::Editor {
            self.last_panel = panel;
        }
        if panel.query() || panel == Panel::Link {
            self.menu_cursor = 0;
            self.menu_scroll.set_offset(point(px(0.), px(0.)));
            let placeholder = self.language.text(
                if panel == Panel::Link {
                    "https://…"
                } else if panel == Panel::Deleted {
                    "搜索最近删除…"
                } else {
                    if panel == Panel::Format {
                        "搜索动作…"
                    } else {
                        "搜索笔记…"
                    }
                },
                if panel == Panel::Link {
                    "https://…"
                } else if panel == Panel::Deleted {
                    "Search Recently Deleted…"
                } else {
                    if panel == Panel::Format {
                        "Search actions…"
                    } else {
                        "Search notes…"
                    }
                },
            );
            let native_menu = self.native_menus();
            self.field.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder(placeholder, window, cx);
                if !native_menu { s.focus(window, cx); }
            });
            if native_menu { window.blur(cx); }
        } else if panel.small_menu() {
            self.menu_cursor = 0;
            self.menu_scroll.set_offset(point(px(0.), px(0.)));
            self.summon_focus(window, cx, false);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    fn release_panel_bookmark(&mut self) {
        if let Some(id) = self.panel_bookmark.take() {
            self.current.editor.forget_bookmark(id);
        }
    }
    fn cancel_slash(&mut self) {
        if let Some(context) = self.slash.take() {
            self.current.editor.forget_bookmark(context.bookmark);
        }
    }
    fn slash_range(&self) -> Option<Range<usize>> {
        let context = self.slash.as_ref().filter(|_| self.panel == Panel::Editor)?;
        self.current.editor.committed_bookmark(context.bookmark).map(|selection| selection.range())
    }
    fn sync_slash(&mut self, allow_open: bool, window: &Window) {
        if self.panel != Panel::Editor || self.current.editor.is_locked() {
            self.cancel_slash();
            return;
        }
        if self.current.editor.composing() {
            return;
        }
        if self.slash.is_none() && !allow_open {
            return;
        }
        let editor = &self.current.editor;
        let selection = &editor.state.selection;
        let plain = editor.state.doc.plain();
        if let Some(context) = &mut self.slash {
            let range = editor
                .bookmarked(context.bookmark)
                .map(model::Selection::range);
            if let Some(range) = range.filter(|r| {
                selection.range().is_empty()
                    && r.end == selection.head
                    && r.start < r.end
                    && r.end <= plain.len()
            }) {
                let trigger = &plain[range.clone()];
                if let Some(filter) = trigger
                    .strip_prefix('/')
                    .filter(|s| s.chars().all(|c| c.is_alphanumeric() || c == '-'))
                {
                    if context.filter != filter {
                        context.filter = filter.into();
                        context.selected = 0;
                        self.menu_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    context.anchor = self.layout.as_ref().and_then(|l| l.caret(range.start));
                    return;
                }
            }
            self.cancel_slash();
            return;
        }
        if allow_open && selection.range().is_empty() && plain[..selection.head].ends_with('/') {
            let start = selection.head - 1;
            if start == 0
                || plain[..start]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
            {
                let head = selection.head;
                let anchor = self.current_layout(window).and_then(|l| l.caret(start));
                let bookmark = self.current.editor.bookmark_selection(model::Selection {
                    anchor: start,
                    head,
                });
                self.menu_scroll.set_offset(point(px(0.), px(0.)));
                self.slash = Some(SlashContext {
                    bookmark,
                    filter: String::new(),
                    selected: 0,
                    anchor,
                });
            }
        }
    }
    fn insertion_target(&mut self) -> ImportTarget {
        let bookmark = self.current.editor.bookmark();
        self.import_target(bookmark)
    }
    fn import_target(&mut self, bookmark: u64) -> ImportTarget {
        ImportTarget {
            note: self.current.envelope.note_id.clone(),
            session: self.current.id.clone(),
            bookmark,
            attempt: self.next_transfer_attempt(),
        }
    }
    fn apply_imports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for pending in std::mem::take(&mut self.pending_imports) {
            let Some(s) = self.session_mut(&pending.target.note) else {
                self.imports -= 1;
                continue;
            };
            if s.id != pending.target.session || s.envelope.deleted_at.is_some() {
                s.editor.forget_bookmark(pending.target.bookmark);
                self.imports -= 1;
                continue;
            }
            if s.editor.composing() {
                self.pending_imports.push(pending);
                continue;
            }
            let locked = s.editor.is_locked();
            s.editor.set_locked(false);
            let r = s
                .editor
                .insert_at_bookmark(pending.target.bookmark, &pending.document);
            s.editor.set_locked(locked);
            let failed = r.is_err();
            self.record_transfer(FeedbackSource::Import, pending.target.attempt, r.err());
            if failed && matches!(self.settle, Some(Settle::Data)) {
                self.failed_settle(cx);
            }
            self.imports -= 1;
        }
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
        self.schedule_save(cx);
    }
    fn import(&mut self, source: Import, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        let target = self.insertion_target();
        self.start_import(target, source, window, cx);
    }
    fn start_import(
        &mut self,
        target: ImportTarget,
        source: Import,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        self.imports += 1;
        self.operations
            .push(cx.spawn_in(window, async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let result = match source {
                            Import::File(path) => store.import_file(&target.note, &path),
                            Import::Bytes(bytes) => store.import_bytes(&target.note, &bytes),
                        };
                        (target, result)
                    })
                    .await;
                let _ = view.update_in(cx, |v, w, cx| {
                    let (target, result) = result;
                    let document = result.map(|asset| {
                        let mut document = model::Document::default();
                        std::sync::Arc::make_mut(&mut document.blocks[0])
                            .content
                            .push(Inline::Image {
                                asset,
                                alt: String::new(),
                            });
                        document
                    });
                    v.complete_import(target, document, w, cx);
                });
            }));
    }
    fn complete_import(
        &mut self,
        target: ImportTarget,
        result: notes::Result<model::Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(document) => {
                self.pending_imports.push(PendingImport { target, document });
                self.apply_imports(window, cx);
            }
            Err(error) => {
                if let Some(session) = self.session_mut(&target.note) {
                    session.editor.forget_bookmark(target.bookmark);
                }
                self.imports -= 1;
                self.record_transfer(FeedbackSource::Import, target.attempt, Some(error));
                if matches!(self.settle, Some(Settle::Data)) {
                    self.failed_settle(cx);
                }
            }
        }
        self.save_now(cx);
        cx.notify();
    }
    fn choose_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        let target = self.image_target();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.language.text("插入图片", "Insert image").into()),
        });
        self.imports += 1;
        self.operations
            .push(cx.spawn_in(window, async move |view, cx| {
                let selection = picker.await;
                let _ = view.update_in(cx, |v, w, cx| {
                    v.imports -= 1;
                    match selection {
                        Ok(Ok(Some(paths))) => {
                            if let Some(path) = paths.into_iter().next() {
                                v.start_import(target, Import::File(path), w, cx);
                            }
                        }
                        _ => {
                            if let Some(s) = v.session_mut(&target.note) {
                                s.editor.forget_bookmark(target.bookmark);
                            }
                        }
                    }
                    v.finish_settle(cx);
                    cx.notify();
                });
            }));
    }
    fn image_target(&mut self) -> ImportTarget {
        if let Some(context) = self.slash.take() {
            self.current.editor.pin_bookmark_range(context.bookmark);
            self.import_target(context.bookmark)
        } else {
            self.insertion_target()
        }
    }
    fn export(&mut self, format: notes::export::Format, cx: &mut Context<Self>) {
        let attempt = self.next_transfer_attempt();
        let snapshot = match self.current.snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.record_transfer(FeedbackSource::Export, attempt, Some(error));
                cx.notify();
                return;
            }
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                self.language
                    .text("导出到文件夹", "Export to folder")
                    .into(),
            ),
        });
        self.start_export(attempt, snapshot, format, async move {
            picker.await
                .map_err(|error| error.to_string())?
                .map(|paths| paths.and_then(|paths| paths.into_iter().next()))
                .map_err(|error| error.to_string())
        }, cx);
    }

    fn start_export(
        &mut self,
        attempt: u64,
        snapshot: Envelope,
        format: notes::export::Format,
        destination: impl std::future::Future<Output = Result<Option<PathBuf>, String>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        #[cfg(all(test, feature = "screen-tools-fixture"))]
        let write_gate = self.export_test_gate.clone();
        self.export_task = Some(cx.spawn(async move |view, cx| {
            let result = match destination.await {
                Ok(Some(parent)) => cx.background_executor().spawn(async move {
                    #[cfg(all(test, feature = "screen-tools-fixture"))]
                    if let Some(gate) = write_gate {
                        gate.wait().await;
                    }
                    notes::export::export(&store, &snapshot, &parent, format).map(Some)
                }).await,
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = view.update(cx, |v, cx| {
                if let Some(task) = v.export_task.take() {
                    task.detach();
                }
                match result {
                    Ok(path) => {
                        if let Some(path) = path {
                            v.exported = Some(path);
                            v.record_transfer(FeedbackSource::Export, attempt, None);
                        }
                        v.save_now(cx);
                    }
                    Err(error) => {
                        v.record_transfer(FeedbackSource::Export, attempt, Some(error));
                        let recovery = v.settle.is_some_and(Settle::recovery);
                        v.failed_settle(cx);
                        v.reveal_error(recovery, cx);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn change_browse_note(
        &mut self,
        id: &str,
        pin: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use notes::store::ListChange;
        if self.panel != Panel::Browse || self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        let current = self.current.envelope.note_id == id;
        let Some(note) = self.session_mut(id) else {
            return;
        };
        if note.envelope.deleted_at.is_some() || note.editor.composing() || note.list_change.is_some() {
            return;
        }
        if current && pin.is_none() {
            self.request_switch(SwitchRequest::TrashCurrent(id.to_owned()), window, cx);
            return;
        }
        note.list_change = Some(match pin {
            Some(pinned) => ListChange::Pin(pinned),
            None => ListChange::Trash(model::now()),
        });
        if pin.is_none() {
            let receipt = Receipt { note_id: note.envelope.note_id.clone(), session_id: note.id.clone(),
                revision: note.editor.revision, modified_at: note.editor.modified_at };
            self.pending_deletions.push(receipt);
        }
        self.message = None;
        self.save_now(cx);
        cx.notify();
    }

    fn delete_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.current.set_deleted(true) {
            self.message = Some(e);
            return;
        }
        self.pending_deletions.push(Receipt {
            note_id: self.current.envelope.note_id.clone(), session_id: self.current.id.clone(),
            revision: self.current.editor.revision, modified_at: self.current.editor.modified_at,
        });
        let next = self
            .others
            .values()
            .filter(|s| {
                s.envelope.deleted_at.is_none()
                    && !matches!(s.list_change, Some(notes::store::ListChange::Trash(_)))
            })
            .max_by_key(|s| s.editor.modified_at)
            .map(|s| s.envelope.note_id.clone());
        if let Some(id) = next {
            self.switch(id, window, cx);
        } else {
            self.complete_switch(SwitchRequest::New, window, cx);
        }
        self.save_now(cx);
    }
    fn restore(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.request_switch(SwitchRequest::Restore(id), window, cx);
    }
    fn can_permanently_delete(&self) -> bool {
        !self.permanent_prompt && !self.current.editor.is_locked()
            && !self.current.editor.composing() && self.save_task.is_none() && self.imports == 0
            && self.export_task.is_none()
    }

    fn permanently_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let origin = window.window_handle();
        if !self.can_permanently_delete() || !self.deleted_popup_matches(origin)
            || self.query_composing(window, cx)
        {
            return;
        }
        let Some(s) = self.others.get(&id).filter(|s| s.envelope.deleted_at.is_some()) else {
            return;
        };
        let session_id = s.id.clone();
        let note = match s.snapshot() {
            Ok(note) => note,
            Err(e) => {
                self.message = Some(e);
                cx.notify();
                return;
            }
        };
        let title = note.snapshot.doc.title();
        let title = if title.is_empty() { self.language.text("新笔记", "New note") } else { &title };
        let detail = if self.language == Language::Chinese {
            format!("“{title}”及其图片将被永久删除。此操作无法撤销。")
        } else {
            format!("“{title}” and its images will be permanently deleted. This cannot be undone.")
        };
        self.permanent_prompt = true;
        window.focus(&self.note_row_focus[1], cx);
        let message = self.language.text(
            "永久删除这篇笔记及其图片？",
            "Permanently delete this note and its images?",
        );
        let cancel = self.language.text("取消", "Cancel");
        let delete = self.language.text("永久删除", "Delete permanently");
        cx.notify();
        let owner = cx.weak_entity();
        let respond = move |confirmed, cx: &mut App| {
            let _ = owner.update(cx, |v, cx| v.resolve_permanent_delete(origin, session_id, note, confirmed, cx));
        };
        #[cfg(target_os = "macos")]
        if self.show_native_windows() {
            let async_app = cx.to_async();
            let foreground = async_app.foreground_executor().clone();
            native::confirm_permanent_delete(window, message, &detail, cancel, delete, move |confirmed| {
                foreground.spawn(async move {
                    async_app.update(|cx| respond(confirmed, cx));
                }).detach();
            });
            return;
        }
        let prompt = window.prompt(PromptLevel::Warning, message, Some(&detail),
            &[PromptButton::cancel(cancel), PromptButton::new(delete)], cx);
        self.operations.push(cx.spawn(async move |_, cx| {
            let confirmed = prompt.await == Ok(1);
            cx.update(|cx| respond(confirmed, cx));
        }));
    }

    fn resolve_permanent_delete(
        &mut self,
        origin: AnyWindowHandle,
        session_id: String,
        note: Envelope,
        confirmed: bool,
        cx: &mut Context<Self>,
    ) {
        self.permanent_prompt = false;
        cx.notify();
        if !confirmed || !self.deleted_popup_matches(origin) || !self.can_permanently_delete() {
            return;
        }
        let id = note.note_id.clone();
        if self.others.get(&id).is_none_or(|s| {
            s.id != session_id || s.envelope.deleted_at != note.deleted_at
                || s.editor.revision != note.revision
        }) {
            return;
        }
        let selected = self.note_rows(true).into_iter().nth(self.menu_cursor).map(|row| row.id);
        let Some(session) = self.others.remove(&id) else { return; };
        self.imports += 1;
        self.message = None;
        if let Some(selected) = selected {
            self.keep_note_selection(&selected, cx);
        }
        let store = self.store.clone();
        self.operations.push(cx.spawn(async move |view, cx| {
            let result = cx.background_executor().spawn(async move { store.permanently_delete(&note) }).await;
            let _ = view.update(cx, |v, cx| {
                v.imports -= 1;
                if let Err(e) = result {
                    let selected = (v.panel == Panel::Deleted).then(|| {
                        v.note_rows(true).into_iter().nth(v.menu_cursor).map(|row| row.id)
                    }).flatten();
                    v.others.insert(id, session);
                    if let Some(selected) = selected {
                        v.keep_note_selection(&selected, cx);
                    }
                    v.message = Some(e);
                }
                cx.notify();
                if v.save_task.is_none() {
                    v.finish_pending_switch(cx);
                }
                v.finish_settle(cx);
            });
        }));
    }
}
enum Import {
    File(PathBuf),
    Bytes(Vec<u8>),
}
struct ImportTarget {
    note: String,
    session: String,
    bookmark: u64,
    attempt: u64,
}
struct PendingImport {
    target: ImportTarget,
    document: model::Document,
}
struct NotesTooltip {
    label: SharedString,
    night: bool,
}
impl Render for NotesTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.night);
        div()
            .px(px(8.))
            .py(px(5.))
            .rounded(px(tokens::CONTROL_RADIUS))
            .bg(tokens::NeutralMaterial::new(p.night).menu_fill())
            .text_color(p.primary_text())
            .font_family(tokens::DESKTOP_FONT)
            .text_size(px(12.))
            .child(self.label.clone())
    }
}
impl Focusable for NotesWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NotesWindow {
    fn menu_item(
        &self,
        id: &'static str,
        label: String,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        gpui_base::Button::new(id)
            .accessibility_label(label.clone())
            .w_full()
            .min_h(px(32.))
            .h_auto()
            .px(px(10.))
            .py(px(6.))
            .justify_start()
            .rounded(px(tokens::CONTROL_RADIUS))
            .border_1()
            .border_color(transparent_black())
            .focus(move |s| s.border_color(p.blue))
            .text_size(px(13.))
            .text_color(p.primary_text())
            .cursor_pointer()
            .hover(move |s| s.bg(chrome::pointer_fill(p, false)))
            .active(move |s| s.bg(chrome::pointer_fill(p, true)))
            .child(label)
            .on_click(cx.listener(move |v, _, w, cx| action(v, w, cx)))
            .into_any_element()
    }
    fn format_action(&mut self, action: FormatAction, window: &mut Window, cx: &mut Context<Self>) {
        if !self.format_enabled(action)
            || self
                .field
                .update(cx, |f, cx| f.marked_text_range(window, cx).is_some())
        {
            return;
        }
        self.panel(Panel::Editor, window, cx);
        if let Some(command) = action.native() {
            let result = self.current.editor.command(command);
            self.changed("format", result, window, cx);
            return;
        }
        let result = match action {
            FormatAction::Paste => {
                let result = self.paste(window, cx);
                self.changed("paste", result, window, cx);
                return;
            }
            FormatAction::PastePlain => {
                let result = self.paste_plain(cx);
                self.changed("paste_plain", result, window, cx);
                return;
            }
            FormatAction::Link => {
                self.panel(Panel::Link, window, cx);
                return;
            }
            FormatAction::Image => {
                self.choose_image(window, cx);
                return;
            }
            FormatAction::PreviewImage => {
                self.preview = self.selected_image();
                self.preview_bookmark = Some(self.current.editor.bookmark());
                self.panel(Panel::Preview, window, cx);
                return;
            }
            FormatAction::RemoveImage => self.current.editor.replace(""),
            FormatAction::ExportText => {
                self.export(notes::export::Format::Text, cx);
                return;
            }
            FormatAction::ExportMarkdown => {
                self.export(notes::export::Format::Markdown, cx);
                return;
            }
            FormatAction::Delete => {
                self.delete_current(window, cx);
                return;
            }
            _ => unreachable!("native format command"),
        };
        self.changed("format", result, window, cx);
    }
    fn selected_image(&self) -> Option<String> {
        let selection = self.current.editor.state.selection.range();
        if selection.len() != model::OBJECT.len_utf8() {
            return None;
        }
        self.current
            .editor
            .state
            .doc
            .fragment(selection)
            .ok()?
            .blocks
            .iter()
            .flat_map(|b| &b.content)
            .find_map(|i| match i {
                Inline::Image { asset, .. } => Some(asset.clone()),
                _ => None,
            })
    }
    fn format_enabled(&self, action: FormatAction) -> bool {
        if self.current.editor.composing()
            || self.current.editor.is_locked()
            || self.current.envelope.deleted_at.is_some()
        {
            return false;
        }
        match action {
            FormatAction::PreviewImage | FormatAction::RemoveImage => {
                self.selected_image().is_some()
            }
            FormatAction::ExportText | FormatAction::ExportMarkdown => {
                self.export_task.is_none() && self.current.editor.state.doc.byte_len() > 0
            }
            FormatAction::Bold | FormatAction::Italic | FormatAction::Link => {
                self.selected_image().is_none()
            }
            _ => true,
        }
    }
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(windows)]
        self.advance_wheel(window);
        let leaves = self.current.editor.state.doc.leaves();
        let selection = self.current.editor.state.selection.range();
        let marked = self.current.editor.marked();
        let slash = self.slash_range().filter(|_| marked.is_none());
        let p = self.palette();
        let mut decorations = HashMap::new();
        let mut blocks = Vec::new();
        for (block, base) in &leaves {
            let slash_here = slash.as_ref().filter(|range| range.start >= *base && range.start < *base + block.len());
            let heading_slash = slash_here.is_some() && matches!(block.kind, BlockKind::Heading { .. });
            let mut paragraph = Paragraph::default();
            let mut offset = *base;
            for inline in &block.content {
                match inline {
                    Inline::Text { text, marks } => {
                        let mut style = TextMark::default();
                        style.bold = marks.bold;
                        style.italic = marks.italic;
                        style.underline = marks.link.is_some();
                        style.link =
                            marks
                                .link
                                .as_ref()
                                .map(|url| gpui_base::text::editor_host::LinkMark {
                                    url: url.clone().into(),
                                    ..Default::default()
                                });
                        let mut spans = if let Some(range) = slash_here {
                            let start = range.start.saturating_sub(offset).min(text.len());
                            let end = range.end.saturating_sub(offset).min(text.len());
                            let mut regular = style.clone();
                            regular.bold = false;
                            // GPUI's styled inline spans can override an inherited heading weight
                            // while keeping glyph shaping and caret geometry on the same path.
                            regular.code = heading_slash;
                            [(0..start, style.clone()), (start..end, regular), (end..text.len(), style.clone())]
                                .into_iter().filter(|(range, _)| !range.is_empty()).collect()
                        } else {
                            vec![(0..text.len(), style.clone())]
                        };
                        if let Some(marked) = &marked {
                            let a = marked.start.max(offset);
                            let b = marked.end.min(offset + text.len());
                            if a < b {
                                style.underline = true;
                                spans.push((a - offset..b - offset, style));
                            }
                        }
                        paragraph.push(InlineNode::new(text.clone()).marks(spans));
                    }
                    Inline::Image { asset, alt } => {
                        let mut image = ImageNode::default();
                        image.url = format!("note-asset:{asset}").into();
                        image.alt = Some(alt.clone().into());
                        image.width = Some(
                            px((f32::from(window.viewport_size().width) - 72.).clamp(96., 320.))
                                .into(),
                        );
                        paragraph.push(InlineNode::image(image));
                    }
                }
                offset += inline.len();
            }
            let a = selection.start.max(*base);
            let b = selection.end.min(offset);
            if a < b {
                decorations.insert(block.id, vec![(a - base..b - base, p.blue.opacity(0.20))]);
            }
            let paragraph = paragraph.with_leaf_key(block.id);
            blocks.push(match block.kind {
                BlockKind::Heading { level } => BlockNode::Heading {
                    level,
                    children: paragraph,
                    span: None,
                },
                _ => BlockNode::Paragraph(paragraph),
            });
        }
        let store = self.store.clone();
        let note = self.current.envelope.note_id.clone();
        let context = RenderContext::from_app(cx);
        let font_size = f32::from(self.reading.font_size);
        let line_height = self.reading.line_height();
        let heading_size = move |level| px(font_size + if level == 1 { 5. } else { 2. });
        let text_style = context
            .style()
            .clone()
            .with_paragraph_gap(rems(0.))
            .with_heading(move |level| StyleRefinement::default()
                .text_size(heading_size(level)).line_height(px(line_height + 4.))
                .pt(px(8.)).pb(px(4.)));
        let context = context
            .with_style(text_style)
            .with_body_font_size(px(font_size))
            .on_link_click(|url, event, _, cx| {
                let mods = event.modifiers();
                if (if cfg!(target_os = "macos") {
                    mods.platform
                } else {
                    mods.control
                }) && model::validate_link(url).is_ok()
                {
                    cx.open_url(url);
                }
            })
            .with_image_source(move |uri| {
                ImageSource::from(
                    store
                        .asset_path(
                            &note,
                            uri.to_string().strip_prefix("note-asset:").unwrap_or(""),
                        )
                        .unwrap_or_else(|_| PathBuf::from("unavailable-note-asset")),
                )
            });
        let refs: Vec<_> = blocks.iter().collect();
        let children: Vec<_> = refs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let (block, base) = &leaves[i];
                let command_context;
                let render_context = if let BlockKind::Heading { level } = block.kind
                    && slash.as_ref().is_some_and(|range| range.start >= *base && range.start < *base + block.len())
                {
                    let style = context.style().clone()
                        .with_inline_code(HighlightStyle {
                            background_color: Some(transparent_black()),
                            ..Default::default()
                        })
                        .with_inline_code_style(StyleRefinement::default()
                            .font_family(self.reading_font())
                            .font_weight(FontWeight::NORMAL)
                            .text_size(heading_size(level))
                            .p(px(0.))
                            .bg(transparent_black()));
                    command_context = context.clone().with_style(style);
                    &command_context
                } else {
                    &context
                };
                let content = b.render_with_id(
                    format!("note-leaf-{}", block.id),
                    FlowPosition::at(&refs, i, i + 1 == refs.len()),
                    render_context,
                    window,
                    cx,
                );
                let content = if block.content.iter().all(|inline| {
                    matches!(inline, Inline::Text { marks, .. } if marks.link.is_none())
                }) && !block.content.is_empty() {
                    scroll_lines::TextLeaf {
                        id: block.id,
                        base: *base,
                        index: i,
                        owner: cx.entity(),
                        child: Some(content),
                    }.into_any_element()
                } else {
                    content
                };
                let mut row = div().flex().items_start().gap(px(6.));
                if let BlockKind::ListItem { style } = &block.kind {
                    match style {
                        ListStyle::Task { checked } => {
                            let id = block.id;
                            let enabled = !self.current.editor.composing() && !self.current.editor.is_locked();
                            let (task_color, task_position) = {
                                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                                {
                                    self.task_probe_style
                                        .map_or((true, false), |s| (s & 1 != 0, s & 2 != 0))
                                }
                                #[cfg(not(all(feature = "notes-fixture", debug_assertions)))]
                                {
                                    (true, false)
                                }
                            };
                            let button = gpui_base::Button::new(("task", id))
                                    .accessibility_label(
                                        self.language.text("切换待办", "Toggle task"),
                                    )
                                    .size(px(20.))
                                    .mt(px(1.))
                                    .when(task_position, |s| {
                                        s.flex().items_center().justify_center()
                                    })
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(p.neutral.opacity(0.4))
                                    .focus(move |s| s.border_color(p.blue))
                                    .disabled(!enabled)
                                    .when(enabled, |s| s.cursor_pointer()
                                        .hover(move |s| s.bg(chrome::pointer_fill(p, false)))
                                        .active(move |s| s.bg(chrome::pointer_fill(p, true))))
                                    .when(*checked, |s| {
                                        s.child(
                                            svg()
                                                .path("icons/check.svg")
                                                .size(px(12.))
                                                .when(task_color, |s| {
                                                    s.text_color(p.primary_text())
                                                }),
                                        )
                                    })
                                    .on_click(cx.listener(move |v, _, w, cx| {
                                        let r = v.current.editor.toggle_task(id);
                                        v.changed("task", r, w, cx);
                                    }));
                            #[cfg(all(feature = "notes-fixture", debug_assertions))]
                            let button = self.fixture_feedback_target(button, "task-check");
                            row = row.child(button);
                        }
                        ListStyle::Unordered => {
                            row = row.child(div().w(px(18.)).text_color(p.neutral).child("•"))
                        }
                        ListStyle::Ordered => {
                            let ordinal = leaves[..=i]
                                .iter()
                                .rev()
                                .take_while(|(b, _)| {
                                    matches!(
                                        b.kind,
                                        BlockKind::ListItem {
                                            style: ListStyle::Ordered
                                        }
                                    )
                                })
                                .count();
                            row = row.child(
                                div()
                                    .w(px(24.))
                                    .text_color(p.neutral)
                                    .child(format!("{ordinal}.")),
                            );
                        }
                    }
                }
                let mut leaf = div().relative().flex_1().min_w(px(0.)).child(content);
                if let BlockKind::Heading { level } = block.kind
                    && block.content.is_empty()
                {
                    let label = match level {
                        1 => self.language.text("一级标题", "Heading 1"),
                        2 => self.language.text("二级标题", "Heading 2"),
                        _ => self.language.text("三级标题", "Heading 3"),
                    };
                    leaf = leaf.child(div().absolute().left_0().top(px(8.))
                        .text_size(heading_size(level))
                        .line_height(px(line_height + 4.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.neutral)
                        .child(label));
                }
                row.child(leaf).into_any_element()
            })
            .collect();
        let root = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(children)
            .into_any_element();
        let body = editor::Surface {
            owner: cx.entity(),
            child: Some(root),
            decorations,
            leaves: leaves
                .into_iter()
                .map(|(b, base)| (b.id, base, b.len()))
                .collect(),
            generation: self.current.editor.generation,
        };
        let scroller = div()
            .id("notes-body")
            .font_family(self.reading_font())
            .text_size(px(font_size))
            .line_height(px(line_height))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(20.))
            .pt(px(16.)).pb(px(chrome::FOOTER_CLEARANCE))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pointer_down))
            .on_mouse_move(cx.listener(Self::pointer_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    if std::mem::take(&mut v.selecting) {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|v, _, _, cx| v.schedule_save(cx)))
            .on_drop(cx.listener(|v, paths: &ExternalPaths, w, cx| {
                if let Some(path) = paths.0.first() {
                    v.import(Import::File(path.clone()), w, cx);
                }
                cx.stop_propagation();
            }))
            .when(self.current.editor.state.doc.byte_len() == 0
                && !matches!(self.current.editor.state.doc.blocks[0].kind, BlockKind::Heading { .. }), |s| {
                s.child(
                    div()
                        .absolute()
                        .text_color(p.neutral)
                        .child(self.language.text(
                            "写点什么，或粘贴一张截图…",
                            "Write something, or paste a screenshot…",
                        )),
                )
            })
            .child(body);
        let scroll = self.scroll.clone();
        let color = p.neutral.opacity(0.8);
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        let fixture_bounds = self.chrome_bounds.clone();
        let body = div().flex_1().min_h_0().relative().flex().flex_col().child(scroller);
        #[cfg(windows)]
        let body = {
            let owner = cx.weak_entity();
            body.child(canvas(
                |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, w, _| {
                    w.on_mouse_event(move |event: &ScrollEvent, phase, w, cx| {
                        if phase.capture() && hitbox.should_handle_scroll(w) {
                            let _ = owner.update(cx, |v, cx| v.intercept_wheel(event, cx));
                        }
                    });
                },
            ).absolute().inset_0())
        };
        body.child(
            canvas(|_, _, _| (), move |bounds, _, w, _| {
                let remaining = scroll.max_offset().y + scroll.offset().y;
                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                fixture_bounds.borrow_mut().remove("body-more-below");
                if remaining <= px(1.) { return; }
                let center = bounds.bottom_right() - point(px(10.), px(9.));
                let mut arrow = PathBuilder::stroke(px(1.4));
                arrow.move_to(center - point(px(4.), px(2.)));
                arrow.line_to(center + point(px(0.), px(2.)));
                arrow.line_to(center + point(px(4.), -px(2.)));
                if let Ok(path) = arrow.build() { w.paint_path(path, color); }
                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                fixture_bounds.borrow_mut().insert("body-more-below", Bounds::new(center, size(px(8.),px(4.))));
            }).absolute().inset_0(),
        )
            .into_any_element()
    }

    fn stop_wheel(&mut self) {
        #[cfg(windows)]
        { self.wheel_motion = None; }
    }
}

fn window_focus(v: &NotesWindow, w: &mut Window, cx: &mut Context<NotesWindow>) {
    w.focus(&v.focus, cx);
}

pub(super) fn run_application(ready: impl FnOnce(&mut App) + 'static) {
    let platform = gpui_platform::current_platform(false);
    let text = platform.text_system();
    Application::with_platform(platform).with_assets(crate::Assets).run(move |cx| {
        cx.set_global(scroll_blur::TextRaster(text));
        ready(cx);
    });
}
pub(super) fn store_for_instance() -> notes::Result<Store> {
    let args = std::env::args().collect::<Vec<_>>();
    let root = ameow_next::control::isolated_root(&args)
        .map_err(|e| e.to_string())?
        .map_or_else(
            ameow_next::download::runtime::RuntimeManager::default_root,
            Ok,
        )?;
    Ok(Store::new(root))
}
pub(super) fn saved_shortcuts(
    store: &Store,
) -> notes::Result<(
    ameow_next::shortcut::ShortcutPreference,
    ameow_next::shortcut::ShortcutPreference,
)> {
    use ameow_next::shortcut::ShortcutPreference;
    #[derive(serde::Deserialize)]
    struct Preferences {
        #[serde(default)]
        shortcut: ShortcutPreference,
        #[serde(default = "ShortcutPreference::notes_default")]
        notes_shortcut: ShortcutPreference,
    }
    let args = std::env::args().collect::<Vec<_>>();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let root = store.root.parent().ok_or("Missing Notes root")?;
    let path = if value("--instance-root").is_some() {
        root.join("settings.json")
    } else {
        value("--settings-path").unwrap_or_else(|| root.join("ui-settings.json"))
    };
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() < 16384 => {
            let p: Preferences = serde_json::from_slice(&bytes)
                .map_err(|_| "Saved shortcut preferences are invalid")?;
            Ok((p.shortcut, p.notes_shortcut))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((
            ShortcutPreference::default(),
            ShortcutPreference::notes_default(),
        )),
        _ => Err("Cannot read shortcut preferences".into()),
    }
}
fn restored_bounds(saved: Option<[f32; 4]>, cx: &App) -> Bounds<Pixels> {
    let displays = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.visible_bounds();
            [
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ]
        })
        .collect::<Vec<_>>();
    let b = notes::store::recover_bounds(saved, &displays);
    Bounds::new(point(px(b[0]), px(b[1])), size(px(b[2]), px(b[3])))
}
pub(super) fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    #[cfg(target_os = "macos")]
    let titlebar = Some(TitlebarOptions {
        title: Some("Ameow · Notes".into()),
        appears_transparent: true,
        ..Default::default()
    });
    #[cfg(not(target_os = "macos"))]
    let titlebar = None;
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar,
        app_owns_titlebar_drag: true,
        show: false,
        focus: false,
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}
impl Prototype {
    #[cfg(all(feature="notes-fixture", feature="screen-tools-fixture", debug_assertions))]
    pub(crate) fn exit_fixture_edit_note(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(view) = self.notes_view.clone() else { return false; };
        let editable = !view.read(cx).current.editor.is_locked();
        let handle = self.notes_window.unwrap();
        handle.update(cx, |_,w,cx|view.update(cx, |v,cx|v.replace_text_in_range(None,text,w,cx))).unwrap();
        editable
    }
    #[cfg(all(feature="notes-fixture", feature="screen-tools-fixture", debug_assertions))]
    pub(crate) fn exit_fixture_lock_note(&mut self, cx: &mut Context<Self>) {
        self.notes_view.as_ref().unwrap().update(cx, |v,_|v.lock_editing(true));
    }
    pub(super) fn start_notes_listener(&mut self, cx: &mut Context<Self>) {
        if !self.notes_enabled || self.notes_entries_closed() || self._notes_shortcut_task.is_some()
        {
            return;
        }
        let signal = self.notes_shortcut.signal.clone();
        self._notes_shortcut_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let id = signal.next().await;
                if this
                    .update(cx, |m, cx| {
                        if m.notes_shortcut.accepts(id) {
                            m.summon_notes(true, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    pub(super) fn stop_notes_listener(&mut self) {
        self._notes_shortcut_task = None;
        self.notes_shortcut.signal.clear_waiter();
    }
    pub(super) fn poll_notes_exit(&mut self, cx: &mut Context<Self>) {
        let Some(gate) = self.downloads.as_ref().map(|ui| ui.exit_permit.clone()) else {
            return;
        };
        let request = gate.current();
        self.sync_screen_exit_request(request, cx);
        if let Some(id) = self.notes_permit_pending {
            if request.is_none_or(|r| r.id != id || r.status == ExitStatus::Denied) {
                self.notes_permit_pending = None;
                if let Some(view) = &self.notes_view {
                    view.update(cx, |v, cx| v.cancel_external(id, cx));
                }
            }
        }
        if let Some(request) = request.filter(|r| r.status == ExitStatus::Requested) {
            if self.notes_data_busy(cx) { gate.reject(request.id); return; }
            if self.notes_quit != QuitState::Open {
                gate.reject(request.id);
                return;
            }
            if !self.screen_tools_ready_for_permit(request, cx) { return; }
            if self.notes_permit_pending != Some(request.id) {
                self.notes_permit_pending = Some(request.id);
                if let Some(view) = &self.notes_view {
                    view.update(cx, |v, cx| v.settle_external(request, gate, cx));
                } else {
                    gate.grant(request.id);
                }
            }
        }
    }
    pub(super) fn shortcut_controller(
        &mut self,
        notes: bool,
    ) -> &mut crate::global_shortcut::Controller {
        if notes {
            &mut self.notes_shortcut
        } else {
            &mut self.shortcut
        }
    }
    pub(super) fn suspend_shortcuts(&mut self) {
        self.shortcut.suspend();
        self.notes_shortcut.suspend();
        if let Some(screens) = &mut self.screens { screens.suspend_shortcuts(); }
    }
    pub(super) fn resume_shortcuts(&mut self) {
        if self.notes_quit != QuitState::Open {
            return;
        }
        self.shortcut.resume();
        if self.notes_enabled {
            self.notes_shortcut.resume();
        }
        if let Some(screens) = &mut self.screens { screens.resume_shortcuts(); }
    }
    fn notes_may_activate(&self) -> bool {
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.notes_hidden_fixture {
            return false;
        }
        true
    }
    pub(super) fn summon_notes(&mut self, toggle: bool, cx: &mut Context<Self>) {
        if self.notes_capture_blocks_summon(cx) { return; }
        if self.notes_entries_closed() {
            return;
        }
        if !self.notes_enabled {
            self.set_notes_enabled(true, cx);
            if !self.notes_enabled {
                self.open_or_focus_settings(cx);
                return;
            }
        }
        let activate = self.notes_may_activate();
        if let Some(visible) = &mut self.notes_opening {
            *visible = !(toggle && activate && *visible);
            return;
        }
        if let (Some(handle), Some(view)) = (self.notes_window, self.notes_view.clone()) {
            if handle
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| {
                        if toggle && v.visible && native::active(window) && !v.query_popup_open() {
                            v.hide(window, cx);
                        } else {
                            v.visible = true;
                            v.language = self.language;
                            v.night = self.night;
                            if activate && !v.query_popup_open() {
                                native::show(window, cx);
                            }
                            v.summon_focus(window, cx, activate);
                            cx.notify();
                        }
                    })
                })
                .is_ok()
            {
                return;
            }
            self.notes_window = None;
            self.notes_view = None;
        }
        let Some(store) = self.notes_store.clone() else {
            return;
        };
        let workspace = match store.workspace() {
            Ok(w) => w,
            Err(e) => {
                self.notes_notice = Some(e);
                self.open_or_focus_settings(cx);
                return;
            }
        };
        let mut bounds = restored_bounds(workspace.bounds, cx);
        if !activate {
            bounds.origin = point(px(-20000.), px(-20000.));
        }
        let main = cx.weak_entity();
        let language = self.language;
        let night = self.night;
        let reduced = self.model.reduced;
        let editor = Rc::new(RefCell::new(None));
        let built_editor = editor.clone();
        self.notes_opening = Some(true);
        let opening = cx.open_window(window_options(bounds), move |window, cx| {
            let view = cx.new(|cx| {
                NotesWindow::new(
                    Some(main), store, workspace, language, night, reduced, window, cx,
                )
            });
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            view.update(cx, |v, _| v.hidden_fixture = !activate);
            *built_editor.borrow_mut() = Some(view.clone());
            cx.new(|cx| gpui_component::Root::new(view, window, cx).bg(transparent_black()))
        });
        cx.spawn(async move |this, cx| {
            let result = opening.await;
            let _ = cx.update(|cx| {
                let attached = this.update(cx, |main, cx| {
                    let visible = main.notes_opening.take();
                    if !main.notes_enabled || main.notes_entries_closed() || visible.is_none() {
                        if let Ok(handle) = &result {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                        }
                        return;
                    }
                    match result.as_ref() {
                        Ok(handle) => {
                            let view = editor.borrow_mut().take().unwrap();
                            main.notes_window = Some(*handle);
                            main.notes_view = Some(view.clone());
                            let activate = main.notes_may_activate();
                            let capture_active = main.notes_capture_active(cx);
                            let _ = handle.update(cx, |_, window, cx| {
                                native::prepare(window, bounds, cx);
                                view.update(cx, |v, cx| {
                                    v.preferences(main.night, main.language, main.model.reduced, window, cx);
                                    v.visible = visible.unwrap();
                                    v.workspace.recent = Some(v.current.envelope.note_id.clone());
                                    v.workspace_dirty = true;
                                    v.scroll.set_offset(point(px(0.), px(v.current.envelope.scroll)));
                                    if capture_active {
                                        v.capture_visibility(true, window, cx);
                                    }
                                    if activate && v.visible {
                                        native::show(window, cx);
                                        window.focus(&v.focus, cx);
                                    }
                                    v.start_retention(cx);
                                    v.schedule_save(cx);
                                    cx.notify();
                                });
                            });
                        }
                        Err(error) => {
                            main.notes_notice = Some(format!("无法打开 Notes / Could not open Notes: {error}"));
                            main.open_or_focus_settings(cx);
                        }
                    }
                });
                if attached.is_err() {
                    if let Ok(handle) = result {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
            });
        }).detach();
    }

    pub(super) fn set_notes_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.notes_entries_closed() {
            self.notes_notice = Some(
                self.language
                    .text(
                        "未更改 Notes：退出尚未完成",
                        "Notes was not changed: exit is in progress",
                    )
                    .into(),
            );
            cx.notify();
            return;
        }
        if enabled == self.notes_enabled {
            return;
        }
        if !enabled {
            if let Some(view) = &self.notes_view {
                if view.update(cx, |v, cx| v.settle(Settle::Disable, cx)) {
                    self.notes_notice = None;
                } else {
                    self.notes_notice = Some(self.language.text("未停用 Notes：请完成当前输入或退出操作后重试", "Notes was not disabled: finish the current input or exit action and retry").into());
                }
                cx.notify();
                return;
            }
        }
        let Some(store) = self.notes_store.clone() else {
            self.notes_notice =
                Some("Notes 数据目录不可用 / Notes data directory unavailable".into());
            cx.notify();
            return;
        };
        let mut workspace = match store.workspace() {
            Ok(w) => w,
            Err(error) => {
                self.notes_notice = Some(error);
                cx.notify();
                return;
            }
        };
        workspace.enabled = enabled;
        match store.save_workspace(&workspace) {
            Ok(()) => {
                self.notes_notice = None;
                self.notes_enabled = enabled;
                if enabled {
                    self.start_notes_listener(cx);
                    self.notes_shortcut.resume();
                } else {
                    self.notes_shortcut.suspend();
                    self.stop_notes_listener();
                }
            }
            Err(e) => self.notes_notice = Some(e),
        }
        cx.notify();
    }
    pub(super) fn quit_after_control(
        &mut self,
        ready: ameow_next::control::lifecycle::ExitReady,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = ready.notes_request else {
            return;
        };
        let Some(gate) = self.downloads.as_ref().map(|ui| ui.exit_permit.clone()) else {
            return;
        };
        if self.notes_quit != QuitState::Open
            || request.kind != ExitKind::Control
            || request.status != ExitStatus::Granted
            || gate.current() != Some(request)
            || self.notes_permit_pending != Some(request.id)
        {
            return;
        }
        if self.notes_view.as_ref().is_some_and(|view| {
            let v = view.read(cx);
            !v.external_exit.as_ref().is_some_and(|(id, owner)| {
                *id == request.id && std::sync::Arc::ptr_eq(owner, &gate)
            }) || v.settle.is_some()
                || v.imports != 0
                || v.export_task.is_some()
                || v.save_task.is_some()
                || v.workspace_dirty
                || v.all_sessions()
                    .any(|s| !s.editor.is_locked() || s.editor.composing() || s.dirty())
        }) {
            return;
        }
        if !gate.consume_control(request) {
            return;
        }
        self.notes_permit_pending = None;
        self.notes_quit = QuitState::Committed;
        self.quit_after_notes(cx);
    }
    pub(super) fn quit_after_notes(&mut self, cx: &mut Context<Self>) {
        if !self.settle_notes_before_stop(cx) {
            return;
        }
        if !self.screen_tools_before_exit(cx) { return; }
        self.shortcut.stop();
        self.notes_shortcut.stop();
        self.stop_notes_listener();
        #[cfg(all(feature="notes-fixture",feature="screen-tools-fixture",debug_assertions))]
        if let Some(done) = &self.exit_fixture_final { done.set(true); return; }
        cx.quit();
    }
    fn notes_entries_closed(&self) -> bool {
        self.notes_quit != QuitState::Open
            || self
                .downloads
                .as_ref()
                .and_then(|ui| ui.exit_permit.current())
                .is_some_and(|r| r.status == ExitStatus::Granted)
    }
    pub(super) fn cancel_notes_quit(&mut self, cx: &mut Context<Self>) {
        self.notes_quit = QuitState::Open;
        self.cancel_screen_tools_exit(cx);
        if let Some(view) = &self.notes_view {
            view.update(cx, |v, _| {
                if matches!(v.settle, None | Some(Settle::Quit)) {
                    v.settle = None;
                    v.lock_editing(false);
                }
            });
        }
        self.start_notes_listener(cx);
        self.resume_shortcuts();
    }
    pub(super) fn settle_notes_before_stop(&mut self, cx: &mut Context<Self>) -> bool {
        if self.notes_data_busy(cx) {
            self.notes_notice = Some(self.language.text("便签数据操作完成后可退出", "Finish the Notes data operation before quitting").into());
            cx.notify();
            return false;
        }
        match self.notes_quit {
            QuitState::Committed => {
                return self.notes_view.as_ref().is_none_or(|view| view.read(cx).export_task.is_none());
            }
            QuitState::Saving => return false,
            QuitState::Open => {}
        }
        if self
            .downloads
            .as_ref()
            .and_then(|ui| ui.exit_permit.current())
            .is_some_and(|r| r.status != ExitStatus::Denied)
        {
            self.notes_notice = Some(
                self.language
                    .text(
                        "未退出：另一项退出操作尚未结束",
                        "Quit was not started: another exit action is in progress",
                    )
                    .into(),
            );
            cx.notify();
            return false;
        }
        if !self.screen_tools_before_stop(cx) { return false; }
        if let Some(view) = &self.notes_view {
            self.notes_quit = QuitState::Saving;
            if !view.update(cx, |v, cx| v.settle(Settle::Quit, cx)) {
                self.cancel_notes_quit(cx);
                if let Some(ui) = &mut self.downloads { ui.cancel_local_exit(); }
                self.notes_notice = Some(
                    self.language
                        .text(
                            "未退出：请先完成当前 Notes 操作",
                            "Quit was not started: finish the current Notes action first",
                        )
                        .into(),
                );
                cx.notify();
            }
            return false;
        }
        self.notes_quit = QuitState::Committed;
        true
    }
}
