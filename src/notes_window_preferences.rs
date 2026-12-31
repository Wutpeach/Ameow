use super::*;
use notes::preferences::{ReadingFont, Retention};

#[derive(Default)]
struct CaptureState {
    active: bool,
}
impl Global for CaptureState {}
#[derive(Default)]
struct DataBusy(bool);
impl Global for DataBusy {}

enum DataOperation {
    Backup(PathBuf),
    Restore(PathBuf),
    Retain,
}
#[derive(Clone)]
enum DataReceipt {
    Backup(PathBuf),
    Restored(Vec<String>),
    Removed {
        ids: Vec<String>,
        errors: Vec<String>,
    },
}
type Completion = Box<dyn FnOnce(notes::Result<DataReceipt>, &mut App)>;
pub(super) struct DataRequest {
    operation: DataOperation,
    completion: Completion,
}

impl NotesWindow {
    pub(super) fn reading_font(&self) -> SharedString {
        match self.reading.reading_font {
            ReadingFont::System => tokens::DESKTOP_FONT,
            ReadingFont::Monospace => {
                if cfg!(target_os = "macos") {
                    "Menlo"
                } else {
                    "Consolas"
                }
            }
            ReadingFont::Serif => {
                if cfg!(target_os = "macos") {
                    "Songti SC"
                } else {
                    "SimSun"
                }
            }
        }
        .into()
    }
    pub(super) fn paste_plain(&mut self, cx: &mut Context<Self>) -> notes::Result<()> {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_plain_text(&text)?;
        }
        Ok(())
    }
    pub(super) fn paste_plain_text(&mut self, text: &str) -> notes::Result<()> {
        let mut editor = model::Editor::new(&Envelope::blank())?;
        editor.replace(text)?;
        self.current.editor.insert_fragment(&editor.state.doc)
    }
    pub(super) fn cycle_sort(&mut self, cx: &mut Context<Self>) {
        match self.store.cycle_sort_order() {
            Ok(value) => {
                self.reading = value;
                self.menu_cursor = 0;
                self.menu_scroll.set_offset(point(px(0.), px(0.)));
            }
            Err(error) => self.message = Some(error),
        }
        cx.notify();
    }
    pub(super) fn size_to_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.reading.auto_height
            || self.panel != Panel::Editor
            || self.current.editor.composing()
            || self.current.editor.is_locked()
        {
            return;
        }
        let Some(layout) = &self.layout else {
            return;
        };
        let top = layout
            .geometry
            .values()
            .map(|g| f32::from(g.bounds().top()))
            .reduce(f32::min);
        let bottom = layout
            .geometry
            .values()
            .map(|g| f32::from(g.bounds().bottom()))
            .reduce(f32::max);
        let (Some(top), Some(bottom)) = (top, bottom) else {
            return;
        };
        let b = window.bounds();
        let display = window.display(cx).map(|d| d.visible_bounds());
        let available = display
            .map_or(900., |d| f32::from(d.bottom() - b.origin.y) - 16.)
            .max(MIN_WINDOW_HEIGHT);
        let desired = (bottom - top + chrome::CONTENT_HEIGHT_INSETS)
            .ceil()
            .clamp(MIN_WINDOW_HEIGHT, available.min(1400.));
        if (desired - f32::from(window.viewport_size().height)).abs() < 2. {
            return;
        }
        let size = size(window.viewport_size().width, px(desired));
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let resize = view.update(cx, |v, _| {
                v.reading.auto_height && v.panel == Panel::Editor && !v.current.editor.composing()
            });
            if matches!(resize, Ok(true)) {
                native::resize_quiet(window, size, cx);
            }
        });
    }
    fn apply_reading_preferences(
        &mut self,
        saved: notes::preferences::Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reading = saved;
        self.layout = None;
        let active = cx.try_global::<CaptureState>().is_some_and(|s| s.active);
        self.capture_visibility(active, window, cx);
        self.start_retention(cx);
    }
    pub(super) fn capture_visibility(
        &mut self,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let hide_during_capture = active && self.reading.hide_during_capture;
        let hiding = hide_during_capture && self.visible;
        if hiding {
            self.stop_wheel();
            self.capture_restore = true;
            self.visible = false;
            self.feedback = chrome::Feedback::default();
            #[cfg(windows)]
            if self.pending_origin(window).is_some() {
                self.remember_bounds(window);
            }
            self.save_now(cx);
            self.suspend_popup(cx);
            self.clear_deleted_notice(cx);
            native::hide(window);
            self.tooltips.hide(cx);
        } else if !hide_during_capture && self.capture_restore {
            self.capture_restore = false;
            self.visible = true;
            #[cfg(all(feature = "notes-fixture", debug_assertions))]
            let suppress_show = self.native_popup_fixture && self.hidden_fixture;
            #[cfg(not(all(feature = "notes-fixture", debug_assertions)))]
            let suppress_show = false;
            if !suppress_show { native::restore_quiet(window); }
            window.refresh();
        }
        cx.notify();
        hiding
    }
    pub(super) fn start_retention(&mut self, cx: &mut Context<Self>) {
        self.retention_task = None;
        if self.reading.retention == Retention::Manual {
            return;
        }
        self.retention_task = Some(cx.spawn(async move |view, cx| {
            loop {
                if view.update(cx, |v, cx| v.retention_cleanup(cx)).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
            }
        }));
    }
    fn retention_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.reading.retention == Retention::Manual
            || self.data_request.is_some()
            || self.settle.is_some()
            || self.current.editor.is_locked()
            || self.imports > 0
            || self.all_sessions().any(|s| s.editor.composing())
        {
            return;
        }
        let at = model::now();
        if !self
            .others
            .values()
            .any(|s| self.reading.retention.expired(&s.envelope, at))
        {
            return;
        }
        let _ = self.begin_data_request(
            DataRequest {
                operation: DataOperation::Retain,
                completion: Box::new(|_, _| {}),
            },
            cx,
        );
    }
    fn begin_data_request(
        &mut self,
        request: DataRequest,
        cx: &mut Context<Self>,
    ) -> notes::Result<()> {
        if self.data_request.is_some()
            || self.settle.is_some()
            || self.current.editor.is_locked()
            || self.all_sessions().any(|s| s.editor.composing())
        {
            return Err(
                "请先完成输入或当前保存操作 / Finish composing or the current save first".into(),
            );
        }
        self.data_request = Some(request);
        if !self.settle(Settle::Data, cx) {
            self.data_request = None;
            return Err("Notes is busy finishing another operation".into());
        }
        Ok(())
    }
    pub(super) fn fail_data_request(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.data_request.take() {
            let error = self.error_text().unwrap_or_else(|| {
                "保存未完成，数据操作已取消 / Save incomplete; data operation cancelled".into()
            });
            cx.defer(move |cx| (request.completion)(Err(error), cx));
        }
    }
    pub(super) fn run_data_request(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.data_request.take() else {
            self.lock_editing(false);
            return;
        };
        let store = self.store.clone();
        let retention = self.reading.retention;
        let candidates: Vec<_> = self
            .others
            .values()
            .filter(|s| retention.expired(&s.envelope, model::now()))
            .filter_map(|s| s.snapshot().ok())
            .collect();
        self.operations.push(cx.spawn(async move |view,cx| {
            let result = cx.background_executor().spawn(async move {
                match request.operation {
                    DataOperation::Backup(parent) => store.backup_to(&parent).map(DataReceipt::Backup),
                    DataOperation::Restore(source) => store.restore_backup(&source).map(|r| DataReceipt::Restored(r.note_ids)),
                    DataOperation::Retain => {
                        let mut removed = Vec::new();
                        let mut errors = Vec::new();
                        for note in candidates {
                            match store.permanently_delete(&note) { Ok(())=>removed.push(note.note_id),Err(error)=>errors.push(error) }
                        }
                        Ok(DataReceipt::Removed { ids: removed, errors })
                    }
                }
            }).await;
            let mut result = result;
            let applied = view.update(cx, |v,cx| {
                v.lock_editing(false);
                match &result {
                    Ok(DataReceipt::Restored(ids)) => {
                        for id in ids {
                            match v.store.read(id).and_then(|e| Session::new(e,true)) {
                                Ok(session) => { v.others.insert(id.clone(),session); }
                                Err(error) => { v.message = Some(error); }
                            }
                        }
                    }
                    Ok(DataReceipt::Removed { ids, errors }) => {
                        for id in ids { v.others.remove(id); }
                        if !errors.is_empty() { v.message = Some(errors.join("; ")); }
                    }
                    Err(error) => v.message = Some(error.clone()),
                    _ => {}
                }
                cx.notify();
            });
            if applied.is_err() { result = Err("Notes window closed before operation acknowledgement; inspect backup or restored copies".into()); }
            let _ = cx.update(move |cx| (request.completion)(result,cx));
        }));
    }
    pub(super) fn notes_capture_hidden(&self, cx: &App) -> bool {
        self.reading.hide_during_capture
            && cx.try_global::<CaptureState>().is_some_and(|s| s.active)
    }
}

impl Prototype {
    pub(crate) fn refresh_notes_preferences(
        &mut self,
        saved: &notes::preferences::Preferences,
        cx: &mut Context<Self>,
    ) -> notes::Result<()> {
        if let (Some(handle), Some(view)) = (self.notes_window, self.notes_view.clone()) {
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| v.apply_reading_preferences(saved.clone(), w, cx))
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub(crate) fn set_notes_capture_hidden(
        &mut self,
        active: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if cx.try_global::<CaptureState>().is_none() {
            cx.set_global(CaptureState::default());
        }
        cx.global_mut::<CaptureState>().active = active;
        match (self.notes_window, self.notes_view.clone()) {
            (Some(handle), Some(view)) => handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, cx| v.capture_visibility(active, w, cx))
                })
                .unwrap_or(true),
            (None, None) => false,
            _ => true,
        }
    }
    pub(crate) fn notes_capture_active(&self, cx: &App) -> bool {
        cx.try_global::<CaptureState>().is_some_and(|s| s.active)
    }
    pub(crate) fn notes_capture_blocks_summon(&self, cx: &App) -> bool {
        self.notes_data_busy(cx)
            || (self.notes_capture_active(cx)
                && self
                    .notes_store
                    .as_ref()
                    .is_none_or(|s| s.preferences().map_or(true, |p| p.hide_during_capture)))
    }
    pub(super) fn notes_data_busy(&self, cx: &App) -> bool {
        cx.try_global::<DataBusy>().is_some_and(|s| s.0)
    }
    pub(crate) fn backup_notes_to(
        &mut self,
        parent: PathBuf,
        cx: &mut Context<Self>,
        completion: impl FnOnce(notes::Result<PathBuf>, &mut App) + 'static,
    ) -> notes::Result<()> {
        self.start_notes_data(
            DataRequest {
                operation: DataOperation::Backup(parent),
                completion: Box::new(move |result, cx| {
                    completion(
                        result.and_then(|r| match r {
                            DataReceipt::Backup(path) => Ok(path),
                            _ => Err("Unexpected Notes backup result".into()),
                        }),
                        cx,
                    )
                }),
            },
            cx,
        )
    }
    pub(crate) fn restore_notes_from(
        &mut self,
        source: PathBuf,
        cx: &mut Context<Self>,
        completion: impl FnOnce(notes::Result<Vec<String>>, &mut App) + 'static,
    ) -> notes::Result<()> {
        self.start_notes_data(
            DataRequest {
                operation: DataOperation::Restore(source),
                completion: Box::new(move |result, cx| {
                    completion(
                        result.and_then(|r| match r {
                            DataReceipt::Restored(ids) => Ok(ids),
                            _ => Err("Unexpected Notes restore result".into()),
                        }),
                        cx,
                    )
                }),
            },
            cx,
        )
    }
    fn start_notes_data(
        &mut self,
        request: DataRequest,
        cx: &mut Context<Self>,
    ) -> notes::Result<()> {
        if self.notes_entries_closed() || self.notes_data_busy(cx) {
            return Err("Notes is finishing exit".into());
        }
        if self.notes_opening.is_some() {
            return Err("Notes window is opening".into());
        }
        if let Some(view) = self.notes_view.clone() {
            return view.update(cx, |v, cx| v.begin_data_request(request, cx));
        }
        let store = self
            .notes_store
            .clone()
            .ok_or("Notes storage is unavailable")?;
        cx.set_global(DataBusy(true));
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match request.operation {
                        DataOperation::Backup(parent) => {
                            store.backup_to(&parent).map(DataReceipt::Backup)
                        }
                        DataOperation::Restore(source) => store
                            .restore_backup(&source)
                            .map(|r| DataReceipt::Restored(r.note_ids)),
                        DataOperation::Retain => unreachable!(),
                    }
                })
                .await;
            let _ = cx.update(move |cx| {
                cx.set_global(DataBusy(false));
                (request.completion)(result, cx);
            });
        })
        .detach();
        Ok(())
    }
}
