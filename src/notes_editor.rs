use super::*;
#[derive(serde::Serialize, serde::Deserialize)]
struct RichClipboard {
    ameow_notes: u32,
    note_id: String,
    document: model::Document,
}
impl NotesWindow {
    pub(super) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current.editor.composing() {
            return;
        }
        let image = self.current_layout(window).and_then(|l| {
            l.leaves.iter().find_map(|(id, base, _)| {
                l.geometry
                    .get(id)
                    .and_then(|g| g.atom_at(event.position))
                    .map(|r| base + r.start)
            })
        });
        if let Some(pos) = image {
            let asset = self
                .current
                .editor
                .state
                .doc
                .leaves()
                .iter()
                .find_map(|(b, base)| {
                    let mut at = *base;
                    for inline in &b.content {
                        if at == pos {
                            if let Inline::Image { asset, .. } = inline {
                                return Some(asset.clone());
                            }
                        }
                        at += inline.len();
                    }
                    None
                });
            if let Some(asset) = asset {
                let _ = self
                    .current
                    .editor
                    .select(pos, pos + model::OBJECT.len_utf8());
                self.preview_bookmark = Some(self.current.editor.bookmark());
                self.preview = Some(asset);
                self.panel(Panel::Preview, window, cx);
                self.schedule_save(cx);
                cx.notify();
                return;
            }
        }
        let Some(mut pos) = self
            .current_layout(window)
            .and_then(|l| l.hit(event.position))
        else {
            return;
        };
        let text = self.current.editor.state.doc.plain();
        use unicode_segmentation::UnicodeSegmentation;
        pos = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .take_while(|i| *i <= pos)
            .last()
            .unwrap_or(0);
        window.focus(&self.focus, cx);
        self.selecting = true;
        let anchor = if event.modifiers.shift {
            self.current.editor.state.selection.anchor
        } else {
            pos
        };
        self.select(anchor, pos, window, cx);
    }
    pub(super) fn pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting || !event.dragging() {
            return;
        }
        if let Some(pos) = self
            .current_layout(window)
            .and_then(|l| l.hit(event.position))
        {
            self.select(self.current.editor.state.selection.anchor, pos, window, cx);
        }
    }
    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) -> notes::Result<()> {
        if let Some(item) = cx.read_from_clipboard() {
            if let Some(metadata) = item.metadata().filter(|s| s.len() < 24 * 1024 * 1024) {
                if let Ok(rich) = serde_json::from_str::<RichClipboard>(metadata) {
                    if rich.ameow_notes == 1
                        && model::valid_id(&rich.note_id)
                        && rich.document.validate().is_ok()
                    {
                        if rich.document.assets().is_empty()
                            || rich.note_id == self.current.envelope.note_id
                        {
                            return self.current.editor.insert_fragment(&rich.document);
                        }
                        let target = self.insertion_target();
                        let store = self.store.clone();
                        self.imports += 1;
                        self.operations
                            .push(cx.spawn_in(window, async move |view, cx| {
                                let (target, result) = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let result = (|| {
                                            for asset in rich.document.assets() {
                                                let path =
                                                    store.asset_path(&rich.note_id, &asset)?;
                                                let copied =
                                                    store.import_file(&target.note, &path)?;
                                                if copied != asset {
                                                    return Err("Image identity changed".into());
                                                }
                                            }
                                            Ok::<_, String>(rich.document)
                                        })();
                                        (target, result)
                                    })
                                    .await;
                                let _ = view.update_in(cx, |v, w, cx| {
                                    match result {
                                        Ok(document) => {
                                            v.pending_imports
                                                .push(PendingImport { target, document });
                                            v.apply_imports(w, cx);
                                        }
                                        Err(e) => {
                                            if let Some(s) = v.session_mut(&target.note) {
                                                s.editor.forget_bookmark(target.bookmark);
                                            }
                                            v.imports -= 1;
                                            v.message = Some(e);
                                            if matches!(v.settle, Some(Settle::Data)) { v.failed_settle(cx); }
                                        }
                                    }
                                    v.save_now(cx);
                                    cx.notify();
                                });
                            }));
                        return Ok(());
                    }
                }
            }
            for entry in item.entries() {
                match entry {
                    ClipboardEntry::Image(image) => {
                        self.import(Import::Bytes(image.bytes().to_vec()), window, cx);
                        return Ok(());
                    }
                    ClipboardEntry::ExternalPaths(paths) => {
                        if let Some(path) = paths.0.first() {
                            self.import(Import::File(path.clone()), window, cx);
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(text) = item.text() {
                return self.current.editor.replace(&text);
            }
        }
        Ok(())
    }
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if self.panel.query() || self.panel == Panel::Link {
            return;
        }
        if self.current.editor.is_locked() {
            cx.stop_propagation();
            return;
        }
        let mods = event.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        if self.current.editor.composing() {
            return;
        }
        if key == "escape"
            && self
                .last_composition_cancel
                .take()
                .is_some_and(|at| at.elapsed() < Duration::from_millis(100))
        {
            cx.stop_propagation();
            return;
        }
        if self.slash.is_some() && self.panel == Panel::Editor && self.slash_key(event, window, cx)
        {
            return;
        }
        if self.footer_focus.is_focused(window) && self.panel == Panel::Editor {
            let count = self.footer_count();
            match key {
                "left" | "up" => self.footer_cursor = (self.footer_cursor + count - 1) % count,
                "right" | "down" => self.footer_cursor = (self.footer_cursor + 1) % count,
                "tab" => {
                    if mods.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
                "enter" | "space" => self.footer_action(self.footer_cursor, window, cx),
                "escape" => window.focus(&self.focus, cx),
                _ => return,
            }
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            if self.panel != Panel::Editor {
                self.panel(Panel::Editor, window, cx);
            } else {
                self.hide(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if key == "tab" && self.panel == Panel::Editor && !primary {
            if mods.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        if primary && key == "f" {
            self.panel(Panel::Browse, window, cx);
            cx.stop_propagation();
            return;
        }
        if primary && key == "n" {
            self.new_note(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.panel.small_menu() {
            let count = self.small_menu_count();
            match key {
                "up" | "tab" if key == "up" || mods.shift => {
                    self.menu_cursor = (self.menu_cursor + count - 1) % count;
                    cx.notify();
                }
                "down" | "tab" => {
                    self.menu_cursor = (self.menu_cursor + 1) % count;
                    cx.notify();
                }
                "home" => {
                    self.menu_cursor = 0;
                    cx.notify();
                }
                "end" => {
                    self.menu_cursor = count - 1;
                    cx.notify();
                }
                "enter" | "space" => self.confirm_small_menu(window, cx),
                "b" if primary => self.format_action(FormatAction::Bold, window, cx),
                "i" if primary => self.format_action(FormatAction::Italic, window, cx),
                "k" if primary => self.format_action(FormatAction::Link, window, cx),
                _ => return,
            }
            self.menu_scroll.scroll_to_item(self.menu_cursor);
            cx.stop_propagation();
            return;
        }
        if self.panel != Panel::Editor {
            return;
        }
        if !self.focus.is_focused(window) {
            return;
        }
        let mut handled = true;
        let r = if primary {
            match key {
                "s" => {
                    self.save_now(cx);
                    Ok(())
                }
                "q" => {
                    if let Some(main) = self.main.clone() {
                        cx.defer(move |cx| {
                            let _ = main.update(cx, |main, cx| {
                                if let Some(ui) = &mut main.downloads {
                                    ui.request_menu_exit();
                                } else {
                                    main.quit_after_notes(cx);
                                }
                            });
                        });
                    } else {
                        self.settle(Settle::Quit, cx);
                    }
                    Ok(())
                }
                "z" if mods.shift => self.current.editor.redo(),
                "z" => self.current.editor.undo(),
                "y" => self.current.editor.redo(),
                "b" => self.current.editor.toggle(Mark::Bold),
                "i" => self.current.editor.toggle(Mark::Italic),
                "k" => {
                    self.panel(Panel::Link, window, cx);
                    Ok(())
                }
                "a" => self
                    .current
                    .editor
                    .select(0, self.current.editor.state.doc.byte_len()),
                "1" if mods.shift => self
                    .current
                    .editor
                    .block_kind(BlockKind::Heading { level: 1 }),
                "7" if mods.shift => self.current.editor.block_kind(BlockKind::ListItem {
                    style: ListStyle::Ordered,
                }),
                "8" if mods.shift => self.current.editor.block_kind(BlockKind::ListItem {
                    style: ListStyle::Unordered,
                }),
                "9" if mods.shift => self.current.editor.block_kind(BlockKind::ListItem {
                    style: ListStyle::Task { checked: false },
                }),
                "c" | "x" => {
                    let s = self.current.editor.state.doc.plain();
                    let range = self.current.editor.state.selection.range();
                    if !range.is_empty() {
                        let document = self
                            .current
                            .editor
                            .state
                            .doc
                            .fragment(range.clone())
                            .expect("validated selection");
                        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(
                            s[range].replace(model::OBJECT, "[图片]"),
                            RichClipboard {
                                ameow_notes: 1,
                                note_id: self.current.envelope.note_id.clone(),
                                document,
                            },
                        ));
                    }
                    if key == "x" {
                        self.current.editor.replace("")
                    } else {
                        Ok(())
                    }
                }
                "v" if mods.shift => self.paste_plain(cx),
                "v" => self.paste(window, cx),
                _ => {
                    handled = false;
                    Ok(())
                }
            }
        } else {
            match key {
                "backspace" | "delete" => self.current.editor.delete(key == "backspace"),
                "enter" => self.current.editor.replace("\n"),
                "left" | "right" | "home" | "end" | "up" | "down" => {
                    let s = self.current.editor.state.selection.clone();
                    let target = match key {
                        "left" if !mods.shift && s.anchor != s.head => s.range().start,
                        "right" if !mods.shift && s.anchor != s.head => s.range().end,
                        "left" => self.current.editor.previous(s.head),
                        "right" => self.current.editor.next(s.head),
                        "home" => {
                            let text = self.current.editor.state.doc.plain();
                            text[..s.head].rfind('\n').map_or(0, |p| p + 1)
                        }
                        "end" => {
                            let text = self.current.editor.state.doc.plain();
                            text[s.head..].find('\n').map_or(text.len(), |p| s.head + p)
                        }
                        _ => self
                            .current_layout(window)
                            .and_then(|l| {
                                l.caret(s.head).and_then(|(p, h)| {
                                    l.hit(point(p.x, p.y + if key == "up" { -h } else { h * 1.5 }))
                                })
                            })
                            .unwrap_or(s.head),
                    };
                    self.current
                        .editor
                        .select(if mods.shift { s.anchor } else { target }, target)
                }
                _ => {
                    handled = false;
                    Ok(())
                }
            }
        };
        if handled {
            self.changed(key, r, window, cx);
            cx.stop_propagation();
        }
    }
}
pub(super) struct Surface {
    pub(super) owner: Entity<NotesWindow>,
    pub(super) child: Option<AnyElement>,
    pub(super) decorations: HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    pub(super) leaves: Vec<(u64, usize, usize)>,
    pub(super) generation: u64,
}
impl IntoElement for Surface {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Surface {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().unwrap();
        (child.request_layout(window, cx), child)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (_, geometry) =
            editor_host::collect_leaf_geometry(std::mem::take(&mut self.decorations), || {
                child.prepaint(window, cx)
            });
        let reveal = self.owner.update(cx, |view, cx| {
            view.layout = Some(CurrentLayout {
                generation: self.generation,
                viewport: window.viewport_size(),
                scroll: view.scroll.offset(),
                leaves: self.leaves.clone(),
                geometry,
            });
            view.size_to_content(window, cx);
            let scrolled = if view.reveal_caret {
                view.reveal_caret = false;
                view.ensure_caret_visible(window)
            } else {
                false
            };
            let anchor = view
                .slash
                .as_ref()
                .and_then(|context| view.current.editor.bookmarked(context.bookmark))
                .and_then(|selection| {
                    view.layout.as_ref().and_then(|layout| {
                        layout.caret(selection.range().start).map(|(point, line)| {
                            let delta = window.pixel_snap_point(view.scroll.offset())
                                - window.pixel_snap_point(layout.scroll);
                            (point + delta, line)
                        })
                    })
                });
            let mut anchor_changed = false;
            if let Some(context) = &mut view.slash {
                anchor_changed = context.anchor != anchor;
                context.anchor = anchor;
            }
            scrolled || anchor_changed
        });
        if reveal {
            let owner = self.owner.clone();
            window.on_next_frame(move |_, cx| owner.update(cx, |_, cx| cx.notify()));
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        let view = self.owner.read(cx);
        let focus = view.focus.clone();
        let caret = view
            .current_layout(window)
            .and_then(|l| l.caret(view.current.editor.state.selection.head));
        let empty =
            view.current.editor.state.selection.anchor == view.current.editor.state.selection.head;
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.owner.clone()),
            cx,
        );
        if empty && focus.is_focused(window) {
            if let Some((p, h)) = caret {
                window.paint_quad(fill(Bounds::new(p, size(px(1.5), h)), view.palette().blue));
            }
        }
    }
}
impl EntityInputHandler for NotesWindow {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.current.editor.state.doc.plain();
        let r = model::from_utf16(&s, r).ok()?;
        *actual = Some(model::to_utf16(&s, r.start)..model::to_utf16(&s, r.end));
        Some(s[r].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let s = self.current.editor.state.doc.plain();
        let r = self.current.editor.state.selection.range();
        Some(UTF16Selection {
            range: model::to_utf16(&s, r.start)..model::to_utf16(&s, r.end),
            reversed: self.current.editor.state.selection.reversed(),
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let s = self.current.editor.state.doc.plain();
        self.current
            .editor
            .marked()
            .map(|r| model::to_utf16(&s, r.start)..model::to_utf16(&s, r.end))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.current.editor.unmark();
        self.changed("unmark_confirm", Ok(()), window, cx);
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current.editor.is_locked() {
            return;
        }
        if text.is_empty() && self.current.editor.composing() {
            self.last_composition_cancel = Some(std::time::Instant::now());
        }
        let result = self.current.editor.native_commit(r, text);
        self.changed(
            if text == "/" {
                "slash_trigger"
            } else {
                "native_commit"
            },
            result,
            window,
            cx,
        );
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current.editor.is_locked() {
            return;
        }
        if text.is_empty() && self.current.editor.composing() {
            self.last_composition_cancel = Some(std::time::Instant::now());
        }
        let result = self.current.editor.native_mark(r, text, selected);
        self.changed("native_mark", result, window, cx);
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let s = self.current.editor.state.doc.plain();
        let r = model::from_utf16(&s, r).ok()?;
        let (p, h) = self.current_layout(window)?.caret(r.start)?;
        Some(Bounds::new(p, size(px(2.), h)))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let byte = self.current_layout(window)?.hit(p)?;
        Some(model::to_utf16(
            &self.current.editor.state.doc.plain(),
            byte,
        ))
    }
    fn set_selected_text_range(
        &mut self,
        r: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.current.editor.native_select(r);
        self.changed("native_selection", result, window, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.current.editor.state.doc.plain().encode_utf16().count())
    }
}
