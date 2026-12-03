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
    store::{Receipt, Session, Store, Workspace},
};
use gpui::{prelude::*, *};
use gpui_base::text::editor_host::{
    self, BlockNode, FlowPosition, ImageNode, InlineNode, LeafGeometry, Paragraph, RenderContext,
    TextMark,
};
use gpui_component::input::{Input, InputState};
use std::{collections::HashMap, ops::Range, path::PathBuf, time::Duration};
#[path = "notes_editor.rs"]
mod editor;
#[path = "notes_native.rs"]
mod native;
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
    Link,
    Preview,
}
#[derive(Clone, Copy)]
enum FormatAction {
    Bold,
    Italic,
    Paragraph,
    Heading,
    Bullets,
    Numbers,
    Task,
    Link,
    Image,
    ExportText,
    ExportMarkdown,
    Delete,
}
impl FormatAction {
    const ALL: [Self; 12] = [
        Self::Bold,
        Self::Italic,
        Self::Paragraph,
        Self::Heading,
        Self::Bullets,
        Self::Numbers,
        Self::Task,
        Self::Link,
        Self::Image,
        Self::ExportText,
        Self::ExportMarkdown,
        Self::Delete,
    ];
    fn label(self, l: Language) -> &'static str {
        match self {
            Self::Bold => l.text("粗体", "Bold"),
            Self::Italic => l.text("斜体", "Italic"),
            Self::Paragraph => l.text("正文", "Paragraph"),
            Self::Heading => l.text("标题", "Heading"),
            Self::Bullets => l.text("无序列表", "Bulleted list"),
            Self::Numbers => l.text("有序列表", "Numbered list"),
            Self::Task => l.text("待办", "Task list"),
            Self::Link => l.text("链接…", "Link…"),
            Self::Image => l.text("插入图片…", "Insert image…"),
            Self::ExportText => l.text("导出纯文本…", "Export text…"),
            Self::ExportMarkdown => l.text("导出 Markdown 与图片…", "Export Markdown with images…"),
            Self::Delete => l.text("移到最近删除", "Move to Recently deleted"),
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
            _ => "",
        }
    }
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
pub(super) struct NotesWindow {
    handle: AnyWindowHandle,
    main: Option<WeakEntity<Prototype>>,
    pub(super) store: Store,
    workspace: Workspace,
    current: Session,
    others: HashMap<String, Session>,
    focus: FocusHandle,
    menu_focus: FocusHandle,
    menu_cursor: usize,
    menu_scroll: ScrollHandle,
    field: Entity<InputState>,
    tooltips: crate::ui_tooltip::Host,
    panel: Panel,
    preview: Option<String>,
    preview_bookmark: Option<u64>,
    message: Option<String>,
    composition_notice: bool,
    exported: Option<PathBuf>,
    language: Language,
    night: bool,
    layout: Option<CurrentLayout>,
    scroll: ScrollHandle,
    selecting: bool,
    reveal_caret: bool,
    save_task: Option<Task<()>>,
    debounce: Option<Task<()>>,
    operations: Vec<Task<()>>,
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
}
impl CurrentLayout {
    fn caret(&self, byte: usize) -> Option<(Point<Pixels>, Pixels)> {
        let (id, base, len) = self
            .leaves
            .iter()
            .find(|(_, base, len)| byte >= *base && byte <= *base + *len)?;
        let g = self.geometry.get(id)?;
        Some((
            g.position_for_index((byte - base).min(*len)),
            g.caret_height(),
        ))
    }
    fn hit(&self, p: Point<Pixels>) -> Option<usize> {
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
        Some(base + self.geometry[id].index_for_position(p))
    }
}
impl NotesWindow {
    #[cfg(all(feature = "notes-fixture", debug_assertions))]
    pub(super) fn notes_fixture_hold_import(&mut self) { self.imports += 1; }
    pub(super) fn matches_preferences(&self, night: bool, language: Language) -> bool {
        self.night == night && self.language == language
    }
    pub(super) fn preferences(
        &mut self,
        night: bool,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.night = night;
        self.language = language;
        if matches!(self.panel, Panel::Browse | Panel::Deleted) {
            self.field.update(cx, |field, cx| {
                field.set_placeholder(language.text("搜索笔记", "Search notes"), window, cx)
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (notes, errors) = store.list();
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
            InputState::new(window, cx).placeholder(language.text("搜索笔记", "Search notes"))
        });
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |v, cx| v.hide(window, cx));
            false
        });
        let subscriptions = vec![
            cx.observe_window_bounds(window, |v, window, cx| {
                v.remember_bounds(window);
                v.schedule_save(cx);
            }),
            cx.observe(&field, |_, _, cx| cx.notify()),
        ];
        Self {
            handle: window.window_handle(),
            main,
            store,
            workspace,
            current,
            others,
            focus,
            menu_focus: cx.focus_handle(),
            menu_cursor: 0,
            menu_scroll: ScrollHandle::new(),
            field,
            tooltips: crate::ui_tooltip::Host::new(cx),
            panel: Panel::Editor,
            preview: None,
            preview_bookmark: None,
            message: (!errors.is_empty()).then(|| errors.join("\n")),
            composition_notice: false,
            exported: None,
            language,
            night,
            layout: None,
            scroll: ScrollHandle::new(),
            selecting: false,
            reveal_caret: false,
            save_task: None,
            debounce: None,
            operations: Vec::new(),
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
            task_probe_style: None,
            _subscriptions: subscriptions,
            visible: false,
        }
    }
    fn error_text(&self) -> Option<String> {
        self.message.clone().or_else(|| self.current.error.clone())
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
        self.workspace.bounds = Some([
            b.origin.x.into(),
            b.origin.y.into(),
            b.size.width.into(),
            b.size.height.into(),
        ]);
        self.workspace_dirty = true;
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
        if let Err(e) = result {
            self.message = Some(e);
        } else if !self.all_sessions().any(|s| s.editor.composing()) {
            self.composition_notice = false;
        }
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
            .and_then(|l| l.caret(self.current.editor.state.selection.head))
        {
            let top = px(76.);
            let bottom = window.viewport_size().height - px(24.);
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
                Ok(e) => work.push((
                    Receipt {
                        note_id: e.note_id.clone(),
                        session_id: s.id.clone(),
                        revision: e.revision,
                    },
                    e,
                )),
                Err(e) => {
                    snapshot_error = Some(e);
                    break;
                }
            }
        }
        if let Some(error) = snapshot_error {
            self.message = Some(error);
            self.failed_settle(cx);
            return;
        }
        let workspace = self.workspace_dirty.then(|| self.workspace.clone());
        if work.is_empty() && workspace.is_none() {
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
                        .map(|(r, e)| {
                            let result = store.save(&e);
                            (r, result)
                        })
                        .collect::<Vec<_>>();
                    let workspace_result = workspace.map(|w| {
                        if results.iter().any(|(_, r)| r.is_err()) {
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
                for (r, result) in result.0 {
                    failed |= result.is_err();
                    if let Some(s) = v.session_mut(&r.note_id) {
                        s.acknowledge(&r, result);
                    }
                }
                if let Some(result) = result.1 {
                    match result {
                        Ok(()) => {}
                        Err(e) => {
                            v.workspace_dirty = true;
                            v.message = Some(e);
                            failed = true;
                        }
                    }
                }
                if failed {
                    let recovery = v.settle.is_some_and(Settle::recovery);
                    v.failed_settle(cx);
                    v.reveal_error(recovery, cx);
                } else if v.all_sessions().any(Session::dirty) || v.workspace_dirty {
                    v.save_now(cx);
                } else {
                    v.finish_settle(cx);
                }
                cx.notify();
            });
        }));
        self.workspace_dirty = false;
    }
    fn reveal_error(&mut self, activate: bool, cx: &mut Context<Self>) {
        self.message = self
            .message
            .take()
            .or_else(|| self.all_sessions().find_map(|s| s.error.clone()));
        let h = self.handle;
        if !activate {
            return;
        }
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.hidden_fixture {
            return;
        }
        cx.defer(move |cx| {
            let _ = h.update(cx, |_, w, cx| native::show(w, cx));
        });
        self.visible = true;
    }
    fn finish_settle(&mut self, cx: &mut Context<Self>) {
        if self.imports > 0
            || self
                .all_sessions()
                .any(|s| s.editor.composing() || s.dirty())
        {
            return;
        }
        if let Some(action) = self.settle.take() {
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
        if matches!(action, Settle::Disable) {
            self.workspace.enabled = false;
            self.workspace_dirty = true;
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
        self.remember_bounds(window);
        self.remember_position();
        self.save_now(cx);
        native::hide(window);
        self.visible = false;
        self.selecting = false;
        cx.notify();
    }
    fn lock_editing(&mut self, locked: bool) {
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
        self.panel = Panel::Editor;
        self.layout = None;
        self.scroll
            .set_offset(point(px(0.), px(self.current.envelope.scroll)));
        window.focus(&self.focus, cx);
        self.schedule_save(cx);
        cx.notify();
    }
    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        let s = Session::new(Envelope::blank(), false).unwrap();
        let id = s.envelope.note_id.clone();
        self.others.insert(id.clone(), s);
        self.switch(id, window, cx);
    }
    fn panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        if self.panel == Panel::Preview && panel != Panel::Preview {
            if let Some(id) = self.preview_bookmark.take() {
                self.current.editor.forget_bookmark(id);
            }
            self.preview = None;
        }
        self.panel = panel;
        if matches!(panel, Panel::Browse | Panel::Deleted | Panel::Link) {
            let placeholder = self.language.text(
                if panel == Panel::Link {
                    "https://…"
                } else {
                    "搜索笔记"
                },
                if panel == Panel::Link {
                    "https://…"
                } else {
                    "Search notes"
                },
            );
            self.field.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder(placeholder, window, cx);
                s.focus(window, cx);
            });
        } else if panel == Panel::Format {
            self.menu_cursor = 0;
            self.menu_scroll.set_offset(point(px(0.), px(0.)));
            window.focus(&self.menu_focus, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    fn insertion_target(&mut self) -> ImportTarget {
        ImportTarget {
            note: self.current.envelope.note_id.clone(),
            session: self.current.id.clone(),
            bookmark: self.current.editor.bookmark(),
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
            if let Err(e) = r {
                self.message = Some(e);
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
                    match result {
                        Ok(asset) => {
                            let mut document = model::Document::default();
                            std::sync::Arc::make_mut(&mut document.blocks[0])
                                .content
                                .push(Inline::Image {
                                    asset,
                                    alt: String::new(),
                                });
                            v.pending_imports.push(PendingImport { target, document });
                            v.apply_imports(w, cx);
                        }
                        Err(e) => {
                            if let Some(s) = v.session_mut(&target.note) {
                                s.editor.forget_bookmark(target.bookmark);
                            }
                            v.imports -= 1;
                            v.message = Some(e);
                        }
                    }
                    v.save_now(cx);
                    cx.notify();
                });
            }));
    }
    fn choose_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        let target = self.insertion_target();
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
    fn export(
        &mut self,
        format: notes::export::Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = match self.current.snapshot() {
            Ok(e) => e,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let store = self.store.clone();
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
        self.operations
            .push(cx.spawn_in(window, async move |view, cx| {
                if let Ok(Ok(Some(paths))) = picker.await {
                    if let Some(parent) = paths.into_iter().next() {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                notes::export::export(&store, &snapshot, &parent, format)
                            })
                            .await;
                        let _ = view.update(cx, |v, cx| {
                            match result {
                                Ok(path) => {
                                    v.exported = Some(path);
                                    v.message = None;
                                }
                                Err(e) => v.message = Some(e),
                            }
                            cx.notify();
                        });
                    }
                }
            }));
    }
    fn delete_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.current.set_deleted(true) {
            self.message = Some(e);
            return;
        }
        let next = self
            .others
            .values()
            .filter(|s| s.envelope.deleted_at.is_none())
            .max_by_key(|s| s.editor.modified_at)
            .map(|s| s.envelope.note_id.clone());
        if let Some(id) = next {
            self.switch(id, window, cx);
        } else {
            self.new_note(window, cx);
        }
        self.save_now(cx);
    }
    fn restore(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.session_mut(&id) {
            let _ = s.set_deleted(false);
        }
        self.switch(id, window, cx);
        self.save_now(cx);
    }
    fn permanently_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.is_locked() || self.save_task.is_some() || self.imports > 0 {
            return;
        }
        let Some(s) = self.others.get(&id) else {
            return;
        };
        match s.snapshot() {
            Ok(_) => {}
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let prompt = window.prompt(
            PromptLevel::Warning,
            self.language.text(
                "永久删除这篇笔记及其图片？",
                "Permanently delete this note and its images?",
            ),
            Some(self.language.text(
                "此操作无法撤销，其他笔记不受影响。",
                "This cannot be undone. Other notes are kept.",
            )),
            &[
                self.language.text("取消", "Cancel"),
                self.language.text("永久删除", "Delete permanently"),
            ],
            cx,
        );
        let store = self.store.clone();
        self.operations.push(cx.spawn(async move |view, cx| {
            if prompt.await == Ok(1) {
                let reserved = view
                    .update(cx, |v, _| {
                        if v.current.editor.is_locked()
                            || v.save_task.is_some()
                            || v.imports > 0
                            || v.others
                                .get(&id)
                                .is_none_or(|s| s.envelope.deleted_at.is_none())
                        {
                            return None;
                        }
                        v.imports += 1;
                        v.others.remove(&id)
                    })
                    .ok()
                    .flatten();
                let Some(session) = reserved else {
                    return;
                };
                let note = session.snapshot().expect("reserved validated deleted note");
                let result = cx
                    .background_executor()
                    .spawn(async move { store.permanently_delete(&note) })
                    .await;
                let _ = view.update(cx, |v, cx| {
                    v.imports -= 1;
                    match result {
                        Ok(()) => {
                            v.others.remove(&id);
                        }
                        Err(e) => {
                            v.others.insert(id, session);
                            v.message = Some(e);
                        }
                    }
                    cx.notify();
                    v.finish_settle(cx);
                });
            }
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
}
struct PendingImport {
    target: ImportTarget,
    document: model::Document,
}
struct NotesTooltip {
    label: &'static str,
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
            .child(self.label)
    }
}
impl Focusable for NotesWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl NotesWindow {
    fn icon(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        gpui_base::Button::new(id)
            .accessibility_label(label)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .rounded(px(tokens::CONTROL_RADIUS))
            .border_1()
            .border_color(transparent_black())
            .focus(move |s| s.border_color(p.blue))
            .text_color(p.neutral)
            .cursor_pointer()
            .hover(move |s| {
                s.bg(tokens::NeutralMaterial::new(p.night).control_hover())
                    .text_color(p.primary_text())
            })
            .child(
                svg()
                    .path(icon)
                    .size(px(15.))
                    .flex_none()
                    .text_color(p.neutral),
            )
            .tooltip_above(&self.tooltips, move |_, cx| {
                cx.new(|_| NotesTooltip {
                    label,
                    night: p.night,
                })
                .into()
            })
            .on_click(cx.listener(move |v, _, w, cx| action(v, w, cx)))
            .into_any_element()
    }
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
            .hover(move |s| s.bg(tokens::NeutralMaterial::new(p.night).control_hover()))
            .child(label)
            .on_click(cx.listener(move |v, _, w, cx| action(v, w, cx)))
            .into_any_element()
    }
    fn format_action(&mut self, action: FormatAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.editor.composing() || self.current.editor.is_locked() {
            return;
        }
        self.panel(Panel::Editor, window, cx);
        let result = match action {
            FormatAction::Bold => self.current.editor.toggle(Mark::Bold),
            FormatAction::Italic => self.current.editor.toggle(Mark::Italic),
            FormatAction::Paragraph => self.current.editor.block_kind(BlockKind::Paragraph),
            FormatAction::Heading => self
                .current
                .editor
                .block_kind(BlockKind::Heading { level: 1 }),
            FormatAction::Bullets => self.current.editor.block_kind(BlockKind::ListItem {
                style: ListStyle::Unordered,
            }),
            FormatAction::Numbers => self.current.editor.block_kind(BlockKind::ListItem {
                style: ListStyle::Ordered,
            }),
            FormatAction::Task => self.current.editor.block_kind(BlockKind::ListItem {
                style: ListStyle::Task { checked: false },
            }),
            FormatAction::Link => {
                self.panel(Panel::Link, window, cx);
                return;
            }
            FormatAction::Image => {
                self.choose_image(window, cx);
                return;
            }
            FormatAction::ExportText => {
                self.export(notes::export::Format::Text, window, cx);
                return;
            }
            FormatAction::ExportMarkdown => {
                self.export(notes::export::Format::Markdown, window, cx);
                return;
            }
            FormatAction::Delete => {
                self.delete_current(window, cx);
                return;
            }
        };
        self.changed("format", result, window, cx);
    }
    fn format_menu(
        &self,
        trigger: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        div()
            .id("notes-format")
            .w(px(232.))
            .max_h((window.viewport_size().height - px(64.)).max(px(100.)))
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(tokens::MENU_RADIUS))
            .border_1()
            .border_color(material.control_edge())
            .bg(material.menu_fill())
            .shadow(material.menu_shadow())
            .occlude()
            .track_focus(&self.menu_focus)
            .role(Role::Menu)
            .aria_label(self.language.text("格式与更多", "Format and more"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(move |v, event: &MouseDownEvent, w, cx| {
                if trigger
                    .get()
                    .is_some_and(|bounds| bounds.contains(&event.position))
                {
                    return;
                }
                if v.panel == Panel::Format {
                    v.panel(Panel::Editor, w, cx);
                    cx.stop_propagation();
                }
            }))
            .children(
                FormatAction::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, action)| {
                        let item = gpui_base::Button::new(("notes-command", index))
                            .focusable(false)
                            .accessibility_label(action.label(self.language))
                            .role(Role::MenuItem)
                            .w_full()
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .rounded(px(tokens::CONTROL_RADIUS))
                            .text_size(px(13.))
                            .text_color(if matches!(action, FormatAction::Delete) {
                                p.red
                            } else {
                                p.primary_text()
                            })
                            .when(self.menu_cursor == index, |s| {
                                s.bg(material.control_hover()).aria_active_descendant()
                            })
                            .cursor_pointer()
                            .on_hover(cx.listener(move |v, inside, _, cx| {
                                if *inside {
                                    v.menu_cursor = index;
                                    cx.notify();
                                }
                            }))
                            .child(div().min_w_0().flex_1().child(action.label(self.language)))
                            .when(!action.shortcut().is_empty(), |s| {
                                s.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.neutral)
                                        .child(action.shortcut()),
                                )
                            })
                            .on_click(
                                cx.listener(move |v, _, w, cx| v.format_action(action, w, cx)),
                            );
                        div()
                            .flex_none()
                            .when(matches!(index, 2 | 8 | 9 | 11), |s| {
                                s.child(
                                    div()
                                        .h(px(1.))
                                        .mx(px(4.))
                                        .my(px(4.))
                                        .bg(material.control_edge()),
                                )
                            })
                            .child(item)
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let leaves = self.current.editor.state.doc.leaves();
        let selection = self.current.editor.state.selection.range();
        let p = self.palette();
        let mut decorations = HashMap::new();
        let mut blocks = Vec::new();
        for (block, base) in &leaves {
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
                        let mut spans = vec![(0..text.len(), style.clone())];
                        if let Some(marked) = self.current.editor.marked() {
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
        let text_style = context
            .style()
            .clone()
            .with_paragraph_gap(rems(0.))
            .with_heading(|level| {
                let mut style = StyleRefinement::default();
                style.text = TextStyleRefinement {
                    font_size: Some(px(if level == 1 { 20. } else { 17. }).into()),
                    line_height: Some(px(26.).into()),
                    ..Default::default()
                };
                style.padding.top = Some(px(8.).into());
                style.padding.bottom = Some(px(4.).into());
                style
            });
        let context = context
            .with_style(text_style)
            .with_body_font_size(px(15.))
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
                let content = b.render_with_id(
                    format!("note-leaf-{}", leaves[i].0.id),
                    FlowPosition::at(&refs, i, i + 1 == refs.len()),
                    &context,
                    window,
                    cx,
                );
                let block = &leaves[i].0;
                let mut row = div().flex().items_start().gap(px(6.));
                if let BlockKind::ListItem { style } = &block.kind {
                    match style {
                        ListStyle::Task { checked } => {
                            let id = block.id;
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
                            row = row.child(
                                gpui_base::Button::new(("task", id))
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
                                    })),
                            );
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
                row.child(div().flex_1().min_w(px(0.)).child(content))
                    .into_any_element()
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
        div()
            .id("notes-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(20.))
            .py(px(16.))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pointer_down))
            .on_mouse_move(cx.listener(Self::pointer_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.selecting = false),
            )
            .on_scroll(cx.listener(|v, _, _, cx| v.schedule_save(cx)))
            .on_drop(cx.listener(|v, paths: &ExternalPaths, w, cx| {
                if let Some(path) = paths.0.first() {
                    v.import(Import::File(path.clone()), w, cx);
                }
                cx.stop_propagation();
            }))
            .when(self.current.editor.state.doc.byte_len() == 0, |s| {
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
            .child(body)
            .into_any_element()
    }
}
impl Render for NotesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let material = tokens::NeutralMaterial::new(p.night);
        let l = self.language;
        let title = self.current.editor.state.doc.title();
        let trigger_bounds = std::rc::Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
        let measured_trigger = trigger_bounds.clone();
        let toolbar = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(material.control_edge())
            .child(self.icon(
                "notes-browse",
                if matches!(self.panel, Panel::Browse | Panel::Deleted) {
                    "icons/chevron-left.svg"
                } else {
                    "icons/list.svg"
                },
                if matches!(self.panel, Panel::Browse | Panel::Deleted) {
                    l.text("返回编辑", "Back to editing")
                } else {
                    l.text("浏览与搜索笔记", "Browse and search notes")
                },
                cx,
                |v, w, cx| {
                    v.panel(
                        if matches!(v.panel, Panel::Browse | Panel::Deleted) {
                            Panel::Editor
                        } else {
                            Panel::Browse
                        },
                        w,
                        cx,
                    )
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if matches!(self.panel, Panel::Browse | Panel::Deleted) {
                        l.text(
                            if self.panel == Panel::Deleted {
                                "最近删除"
                            } else {
                                "笔记"
                            },
                            if self.panel == Panel::Deleted {
                                "Recently deleted"
                            } else {
                                "Notes"
                            },
                        )
                        .into()
                    } else if title.is_empty() {
                        l.text("新笔记", "New note").into()
                    } else {
                        title
                    }),
            )
            .child(self.icon(
                "notes-new",
                "icons/plus.svg",
                l.text("新建笔记", "New note"),
                cx,
                Self::new_note,
            ))
            .child(
                div()
                    .on_children_prepainted(move |children, _, _| {
                        measured_trigger.set(children.first().copied())
                    })
                    .child(self.icon(
                        "notes-menu",
                        "icons/ellipsis.svg",
                        l.text("格式与更多", "Format and more"),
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
                    )),
            );
        let menu = (self.panel == Panel::Format && !self.current.editor.is_locked())
            .then(|| self.format_menu(trigger_bounds, window, cx));
        let content =
            match self.panel {
                Panel::Editor | Panel::Format => self.render_body(window, cx),
                Panel::Browse | Panel::Deleted => {
                    let deleted = self.panel == Panel::Deleted;
                    let query = self.field.read(cx).value().to_lowercase();
                    let mut rows = self
                        .all_sessions()
                        .filter(|s| s.envelope.deleted_at.is_some() == deleted)
                        .filter(|s| s.editor.state.doc.plain().to_lowercase().contains(&query))
                        .map(|s| {
                            (
                                s.envelope.note_id.clone(),
                                s.editor.modified_at,
                                s.editor.state.doc.title(),
                                s.editor.state.doc.plain(),
                            )
                        })
                        .collect::<Vec<_>>();
                    rows.sort_by_key(|s| std::cmp::Reverse(s.1));
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .px(px(16.))
                        .py(px(12.))
                        .gap(px(8.))
                        .child(Input::new(&self.field))
                        .child(
                            self.menu_item(
                                "browse-mode",
                                l.text(
                                    if deleted {
                                        "返回笔记"
                                    } else {
                                        "最近删除"
                                    },
                                    if deleted {
                                        "Back to notes"
                                    } else {
                                        "Recently deleted"
                                    },
                                )
                                .into(),
                                cx,
                                move |v, w, cx| {
                                    v.panel(
                                        if deleted {
                                            Panel::Browse
                                        } else {
                                            Panel::Deleted
                                        },
                                        w,
                                        cx,
                                    )
                                },
                            ),
                        )
                        .child(
                            div()
                                .id("notes-results")
                                .flex_1()
                                .overflow_y_scroll()
                                .when(rows.is_empty(), |s| {
                                    s.child(
                                        div()
                                            .p(px(12.))
                                            .text_color(p.neutral)
                                            .child(l.text("没有匹配的笔记", "No matching notes")),
                                    )
                                })
                                .children(rows.into_iter().map(|(id, _, title, plain)| {
                                    let target = id.clone();
                                    let preview = search_snippet(&plain, &query);
                                    div()
                                        .mb(px(4.))
                                        .rounded(px(tokens::CONTROL_RADIUS))
                                        .child(
                                            gpui_base::Button::new(SharedString::from(format!(
                                                "note-row-{id}"
                                            )))
                                            .w_full()
                                            .h_auto()
                                            .px(px(10.))
                                            .py(px(10.))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .items_start()
                                            .rounded(px(tokens::CONTROL_RADIUS))
                                            .border_1()
                                            .border_color(transparent_black())
                                            .focus(move |s| s.border_color(p.blue))
                                            .text_size(px(13.))
                                            .when(id == self.current.envelope.note_id, |s| {
                                                s.bg(material.control_fill())
                                            })
                                            .text_color(p.primary_text())
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(material.control_hover()))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(if title.is_empty() {
                                                        l.text("新笔记", "New note").into()
                                                    } else {
                                                        title
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .line_height(px(18.))
                                                    .text_color(p.neutral)
                                                    .child(preview),
                                            )
                                            .on_click(cx.listener(move |v, _, w, cx| {
                                                if deleted {
                                                    v.restore(target.clone(), w, cx);
                                                } else {
                                                    v.switch(target.clone(), w, cx);
                                                }
                                            })),
                                        )
                                        .when(deleted, |s| {
                                            s.child(
                                                gpui_base::Button::new(SharedString::from(
                                                    format!("permanent-delete-{id}"),
                                                ))
                                                .accessibility_label(
                                                    l.text("永久删除", "Delete permanently"),
                                                )
                                                .w_full()
                                                .h(px(28.))
                                                .px(px(10.))
                                                .justify_start()
                                                .rounded(px(tokens::CONTROL_RADIUS))
                                                .border_1()
                                                .border_color(transparent_black())
                                                .focus(move |s| s.border_color(p.blue))
                                                .cursor_pointer()
                                                .hover(move |s| s.bg(material.control_hover()))
                                                .text_size(px(12.))
                                                .text_color(p.red)
                                                .child(l.text("永久删除…", "Delete permanently…"))
                                                .on_click(cx.listener(move |v, _, w, cx| {
                                                    v.permanently_delete(id.clone(), w, cx)
                                                })),
                                            )
                                        })
                                        .into_any_element()
                                })),
                        )
                        .into_any_element()
                }
                Panel::Link => div()
                    .flex_1()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(Input::new(&self.field))
                    .child(self.menu_item(
                        "apply-link",
                        l.text("应用链接", "Apply link").into(),
                        cx,
                        |v, w, cx| {
                            let link = v.field.read(cx).value().to_string();
                            let r = v.current.editor.link(Some(link));
                            if r.is_ok() {
                                v.panel = Panel::Editor;
                                window_focus(v, w, cx);
                            }
                            v.changed("link", r, w, cx);
                        },
                    ))
                    .child(self.menu_item(
                        "remove-link",
                        l.text("移除链接", "Remove link").into(),
                        cx,
                        |v, w, cx| {
                            let r = v.current.editor.link(None);
                            v.panel = Panel::Editor;
                            v.changed("unlink", r, w, cx);
                            window_focus(v, w, cx);
                        },
                    ))
                    .into_any_element(),
                Panel::Preview => {
                    let asset = self.preview.clone().unwrap_or_default();
                    let path = self
                        .store
                        .asset_path(&self.current.envelope.note_id, &asset)
                        .unwrap_or_default();
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .p(px(12.))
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
                            move |v, w, cx| {
                                if let Some(bookmark) = v.preview_bookmark.take() {
                                    let r = v
                                        .current
                                        .editor
                                        .insert_at_bookmark(bookmark, &model::Document::default());
                                    v.preview = None;
                                    v.panel = Panel::Editor;
                                    v.changed("remove_image", r, w, cx);
                                    window_focus(v, w, cx);
                                }
                            },
                        ))
                        .into_any_element()
                }
            };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(material.settings_film())
            .text_color(p.primary_text())
            .font_family(tokens::DESKTOP_FONT)
            .text_size(px(15.))
            .line_height(px(22.))
            .track_focus(&self.focus)
            .key_context("Notes")
            .on_key_down(cx.listener(Self::key))
            .child(toolbar)
            .when(matches!(self.panel, Panel::Link | Panel::Preview), |s| {
                s.child(self.menu_item(
                    "notes-back",
                    l.text("返回编辑   Esc", "Back to editing   Esc").into(),
                    cx,
                    |v, w, cx| v.panel(Panel::Editor, w, cx),
                ))
            })
            .child(content)
            .when_some(menu, |s, menu| {
                s.child(
                    div().absolute().right(px(12.)).top(px(42.)).child(deferred(
                        anchored()
                            .anchor(gpui::Anchor::TopRight)
                            .snap_to_window_with_margin(Edges::all(px(8.)))
                            .child(menu),
                    )),
                )
            })
            .when(self.current.editor.is_locked(), |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(material.menu_fill().opacity(0.88))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(l.text("正在完成退出…", "Finishing exit…")),
                )
            })
            .when_some(self.exported.clone(), |s, path| {
                s.child(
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
                )
            })
            .when(self.composition_notice, |s| {
                s.child(div().p(px(10.)).text_size(px(12.)).child(l.text(
                    "请先完成输入法组合，再退出或停用",
                    "Finish composition before quitting or disabling Notes",
                )))
            })
            .when_some(self.error_text(), |s, message| {
                s.child(
                    div()
                        .p(px(10.))
                        .border_t_1()
                        .border_color(material.control_edge())
                        .text_size(px(12.))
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
                )
            })
    }
}
fn window_focus(v: &NotesWindow, w: &mut Window, cx: &mut Context<NotesWindow>) {
    w.focus(&v.focus, cx);
}
fn search_snippet(plain: &str, query: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let plain = plain.replace(model::OBJECT, "[图片]").replace('\n', " ");
    let lower = plain.to_lowercase();
    let at = lower.find(query).unwrap_or(0);
    let index = plain
        .char_indices()
        .map(|(i, _)| i)
        .take_while(|i| *i <= at)
        .last()
        .unwrap_or(0);
    let start = plain[..index]
        .grapheme_indices(true)
        .rev()
        .nth(12)
        .map(|(i, _)| i)
        .unwrap_or(0);
    format!(
        "{}{}",
        if start > 0 { "…" } else { "" },
        plain[start..].graphemes(true).take(90).collect::<String>()
    )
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
            let b = d.bounds();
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
impl Prototype {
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
        if let Some(id) = self.notes_permit_pending {
            if request.is_none_or(|r| r.id != id || r.status == ExitStatus::Denied) {
                self.notes_permit_pending = None;
                if let Some(view) = &self.notes_view {
                    view.update(cx, |v, cx| v.cancel_external(id, cx));
                }
            }
        }
        if let Some(request) = request.filter(|r| r.status == ExitStatus::Requested) {
            if self.notes_quit != QuitState::Open {
                gate.reject(request.id);
                return;
            }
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
    }
    pub(super) fn resume_shortcuts(&mut self) {
        if self.notes_quit != QuitState::Open {
            return;
        }
        self.shortcut.resume();
        if self.notes_enabled {
            self.notes_shortcut.resume();
        }
    }
    fn notes_may_activate(&self) -> bool {
        #[cfg(all(feature = "notes-fixture", debug_assertions))]
        if self.notes_hidden_fixture {
            return false;
        }
        true
    }
    pub(super) fn summon_notes(&mut self, toggle: bool, cx: &mut Context<Self>) {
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
        if let (Some(handle), Some(view)) = (self.notes_window, self.notes_view.clone()) {
            if handle
                .update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| {
                        if toggle && v.visible && native::active(window) {
                            v.hide(window, cx);
                        } else {
                            v.visible = true;
                            v.language = self.language;
                            v.night = self.night;
                            if activate {
                                native::show(window, cx);
                                window.focus(&v.focus, cx);
                            }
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
        let mut editor = None;
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Ameow · Notes".into()),
                    appears_transparent: false,
                    ..Default::default()
                }),
                show: false,
                focus: false,
                is_movable: true,
                is_resizable: true,
                is_minimizable: true,
                window_min_size: Some(size(px(320.), px(280.))),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| {
                    NotesWindow::new(Some(main), store, workspace, language, night, window, cx)
                });
                #[cfg(all(feature = "notes-fixture", debug_assertions))]
                view.update(cx, |v, _| v.hidden_fixture = !activate);
                editor = Some(view.clone());
                cx.new(|cx| gpui_component::Root::new(view, window, cx))
            },
        );
        match result {
            Ok(handle) => {
                self.notes_window = Some(handle);
                self.notes_view = editor;
                let view = self.notes_view.clone().unwrap();
                let _ = handle.update(cx, |_, window, cx| {
                    view.update(cx, |v, cx| {
                        v.visible = true;
                        v.workspace.recent = Some(v.current.envelope.note_id.clone());
                        v.workspace_dirty = true;
                        v.scroll
                            .set_offset(point(px(0.), px(v.current.envelope.scroll)));
                        if activate {
                            native::show(window, cx);
                            window.focus(&v.focus, cx);
                        }
                        v.schedule_save(cx);
                        cx.notify();
                    })
                });
            }
            Err(e) => {
                self.notes_notice = Some(format!("无法打开 Notes / Could not open Notes: {e}"));
                self.open_or_focus_settings(cx);
            }
        }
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
    pub(super) fn quit_after_control(&mut self, ready: ameow_next::control::lifecycle::ExitReady, cx: &mut Context<Self>) {
        let Some(request) = ready.notes_request else { return; };
        let Some(gate) = self.downloads.as_ref().map(|ui| ui.exit_permit.clone()) else { return; };
        if self.notes_quit != QuitState::Open
            || request.kind != ExitKind::Control || request.status != ExitStatus::Granted
            || gate.current() != Some(request) || self.notes_permit_pending != Some(request.id)
        { return; }
        if self.notes_view.as_ref().is_some_and(|view| {
            let v = view.read(cx);
            !v.external_exit.as_ref().is_some_and(|(id, owner)| *id == request.id && std::sync::Arc::ptr_eq(owner, &gate))
                || v.settle.is_some() || v.imports != 0 || v.save_task.is_some() || v.workspace_dirty
                || v.all_sessions().any(|s| !s.editor.is_locked() || s.editor.composing() || s.dirty())
        }) { return; }
        if !gate.consume_control(request) { return; }
        self.notes_permit_pending = None;
        self.notes_quit = QuitState::Committed;
        self.quit_after_notes(cx);
    }
    pub(super) fn quit_after_notes(&mut self, cx: &mut Context<Self>) {
        if !self.settle_notes_before_stop(cx) {
            return;
        }
        self.shortcut.stop();
        self.notes_shortcut.stop();
        self.stop_notes_listener();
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
        if let Some(view) = &self.notes_view {
            view.update(cx, |v, _| v.lock_editing(false));
        }
        self.start_notes_listener(cx);
        self.resume_shortcuts();
    }
    pub(super) fn settle_notes_before_stop(&mut self, cx: &mut Context<Self>) -> bool {
        match self.notes_quit {
            QuitState::Committed => return true,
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
        if let Some(view) = &self.notes_view {
            self.notes_quit = QuitState::Saving;
            if !view.update(cx, |v, cx| v.settle(Settle::Quit, cx)) {
                self.notes_quit = QuitState::Open;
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
