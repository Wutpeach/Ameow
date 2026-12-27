use super::*;
use ameow_next::screen_recording as media;
#[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
use gpui_base::ElementExt as _;
use std::cell::Cell;

type ScanResult = Result<Vec<RecoverableRecording>, String>;

#[derive(Default)]
pub(in crate::capture_editor) struct Finder {
    pub(in crate::capture_editor) entries: Vec<RecoverableRecording>,
    scan: Option<Task<()>>,
    pending: Option<ScanResult>,
    error: Option<String>,
    cursor: Option<usize>,
    scroll: ScrollHandle,
    offered: Cell<bool>,
    dismissed: bool,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(in crate::capture_editor) menu_bounds: Cell<Option<Bounds<Pixels>>>,
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(in crate::capture_editor) row_bounds: std::cell::RefCell<Vec<Bounds<Pixels>>>,
}

impl Finder {
    #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
    pub(in crate::capture_editor) fn has_pending_scan(&self) -> bool {
        self.pending.is_some()
    }
    fn apply(&mut self, result: ScanResult) {
        match result {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(reason) => {
                self.entries.clear();
                self.error = Some(reason);
            }
        }
    }
    pub(super) fn reset_cursor(&mut self) {
        self.cursor = None;
        self.scroll = ScrollHandle::new();
        if let Some(result) = self.pending.take() {
            self.apply(result);
        }
    }
    pub(super) fn offer_visible(&self) -> bool {
        !self.dismissed && self.entries.iter().any(|e| e.prompt_pending)
    }
    pub(super) fn dismiss_offer(&mut self) -> bool {
        if self.offered.get() && !self.dismissed {
            self.dismissed = true;
            true
        } else {
            false
        }
    }
    fn presented(&self, cx: &mut App) {
        if self.offered.replace(true) {
            return;
        }
        let entries = self
            .entries
            .iter()
            .filter(|e| e.prompt_pending)
            .cloned()
            .collect::<Vec<_>>();
        cx.background_executor()
            .spawn(async move {
                for entry in entries {
                    if let Err(reason) = entry.acknowledge_interruption() {
                        eprintln!("Recording reminder state: {reason}");
                    }
                }
            })
            .detach();
    }
}

impl Session {
    pub(super) fn more_label(&self, l: Language) -> &'static str {
        if self.finder.entries.is_empty() {
            l.text("更多 · 保存位置", "More · Save location")
        } else {
            l.text("保存位置与找回录屏", "Save folder and recovery")
        }
    }
    fn actions(&self) -> Vec<Command> {
        if self.menu == Some(Menu::Recoveries) {
            return std::iter::once(Command::Back)
                .chain((0..self.finder.entries.len()).map(Command::Recover))
                .collect();
        }
        let mut actions = vec![Command::Directory];
        if !self.finder.entries.is_empty() {
            actions.push(Command::Menu(Menu::Recoveries));
        }
        if self.finder.error.is_some() {
            actions.push(Command::Rescan);
        }
        #[cfg(target_os = "macos")]
        if !media::pointer_permission() {
            actions.push(Command::Permission);
        }
        actions
    }
}

fn anchor([right, top, vw, vh]: [f32; 4], size: [f32; 2]) -> [f32; 4] {
    let width = size[0].min((vw - 16.).max(0.));
    let above = (top - 14.).max(0.);
    let below = (vh - top - 58.).max(0.);
    let height = size[1].min(above.max(below));
    let x = (right - width).max(8.).min((vw - width - 8.).max(0.));
    let y = if above >= height {
        top - 6. - height
    } else {
        top + 50.
    };
    [x, y, width, height]
}

impl CaptureEditor {
    pub(super) fn scan_recordings(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.recording else {
            return;
        };
        let root = session.root.clone();
        let output = session.output.clone();
        let finder = &mut session.finder;
        // A new scan drops the previous task's result receiver, including A → B → A switches.
        finder.pending = None;
        finder.error = None;
        finder.entries.clear();
        finder.scan = Some(cx.spawn(async move |this, cx| {
            let target = output.clone();
            let result = cx
                .background_executor()
                .spawn(async move { media::find_recordings(&root, &target) })
                .await;
            let _ = this.update(cx, |v, cx| {
                let Some(current) = &mut v.recording else {
                    return;
                };
                if v.closed || current.output != output {
                    return;
                }
                // Keep a held click on its original action when the scan finishes.
                if matches!(current.menu, Some(Menu::More | Menu::Recoveries)) {
                    current.finder.pending = Some(result);
                } else {
                    current.finder.apply(result);
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::capture_editor) fn finder_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = &mut self.recording else {
            return false;
        };
        if !matches!(session.menu, Some(Menu::More | Menu::Recoveries)) {
            return false;
        }
        let actions = session.actions();
        let idx = session.finder.cursor;
        let back = event.keystroke.modifiers.shift;
        let command = match event.keystroke.key.as_str() {
            "tab" | "up" | "down" => {
                let prev = event.keystroke.key == "up" || (event.keystroke.key == "tab" && back);
                let n = actions.len();
                let next = if prev {
                    (idx.unwrap_or(0) + n - 1) % n
                } else {
                    idx.map_or(0, |i| (i + 1) % n)
                };
                session.finder.cursor = Some(next);
                session.finder.scroll.scroll_to_item(next);
                cx.notify();
                return true;
            }
            "left" if session.menu == Some(Menu::Recoveries) => Command::Back,
            "right"
                if matches!(
                    idx.and_then(|i| actions.get(i)),
                    Some(Command::Menu(Menu::Recoveries))
                ) =>
            {
                Command::Menu(Menu::Recoveries)
            }
            "enter" | "space" if !event.is_held => {
                let Some(command) = idx.and_then(|i| actions.get(i)) else {
                    return true;
                };
                *command
            }
            _ => return false,
        };
        self.recording_command(command, w, cx);
        true
    }

    pub(super) fn finder_panel(
        &self,
        session: &Session,
        place: [f32; 4],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let l = self.language;
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let actions = session.actions();
        let list = session.menu == Some(Menu::Recoveries);
        let row_height = |cmd: &Command| {
            if matches!(cmd, Command::Recover(_)) {
                50.
            } else {
                32.
            }
        };
        let height = 12. + actions.iter().map(row_height).sum::<f32>();
        let [x, y, width, height] = anchor(
            place,
            [
                if list {
                    274.
                } else if l == Language::English {
                    210.
                } else {
                    174.
                },
                height.min(348.),
            ],
        );
        let panel = div()
            .id(("recording-storage", usize::from(list)))
            .occlude()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .bg(m.menu_fill())
            .rounded(px(10.))
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .p(px(5.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&session.finder.scroll)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(actions.into_iter().enumerate().map(|(index, command)| {
                let (icon, title, detail, hint) = match command {
                    Command::Directory => (
                        "icons/folder-open.svg",
                        l.text("更改保存目录…", "Change save folder…").to_string(),
                        None,
                        None,
                    ),
                    Command::Menu(Menu::Recoveries) => (
                        "icons/rotate-ccw.svg",
                        l.text("找回录屏", "Recover recordings").into(),
                        None,
                        None,
                    ),
                    Command::Back => (
                        "icons/chevron-left.svg",
                        l.text("找回录屏", "Recover recordings").into(),
                        None,
                        None,
                    ),
                    Command::Rescan => (
                        "icons/rotate-ccw.svg",
                        l.text("读取失败，重试", "Scan failed · Retry").into(),
                        None,
                        session.finder.error.clone(),
                    ),
                    #[cfg(target_os = "macos")]
                    Command::Permission => (
                        "icons/mouse-pointer-2.svg",
                        l.text("允许捕获点击…", "Allow click capture…").into(),
                        None,
                        None,
                    ),
                    Command::Recover(i) => {
                        let entry = &session.finder.entries[i];
                        let (title, detail) = recording_window::recording_details(entry, l);
                        let icon = if entry.interrupted {
                            "icons/circle-alert.svg"
                        } else {
                            "icons/video.svg"
                        };
                        (icon, title, Some(detail), None)
                    }
                    _ => unreachable!(),
                };
                let accessible = if matches!(command, Command::Back) {
                    l.text("返回更多选项", "Back to more options").to_string()
                } else if let Some(extra) = hint.as_ref().or(detail.as_ref()) {
                    format!("{title} · {extra}")
                } else {
                    title.clone()
                };
                let focused = session.finder.cursor == Some(index);
                let row = div()
                    .id(("storage-row", index))
                    .role(Role::Button)
                    .aria_label(accessible)
                    .h(px(row_height(&command)))
                    .flex_none()
                    .w_full()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(p.primary_text())
                    .text_size(px(13.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(focused, |el| el.bg(m.well()).border_color(p.blue))
                    .hover(move |el| el.bg(m.well()))
                    .when_some(hint, |el, text| {
                        el.tooltip(move |_, cx| {
                            cx.new(|_| crate::settings_window::HelpTooltip {
                                text: text.clone(),
                                night: p.night,
                            })
                            .into()
                        })
                    })
                    .child(
                        svg()
                            .path(icon)
                            .size(px(16.))
                            .flex_none()
                            .text_color(p.neutral),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().line_height(px(19.)).truncate().child(title))
                            .when_some(detail, |el, detail| {
                                el.child(
                                    div()
                                        .line_height(px(16.))
                                        .text_size(px(11.))
                                        .text_color(p.neutral)
                                        .truncate()
                                        .child(detail),
                                )
                            }),
                    )
                    .when(matches!(command, Command::Menu(Menu::Recoveries)), |el| {
                        el.child(
                            svg()
                                .path("icons/chevron-right.svg")
                                .size(px(14.))
                                .text_color(p.neutral),
                        )
                    })
                    .on_click(cx.listener(move |v, _, w, cx| v.recording_command(command, w, cx)));
                #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
                let row = {
                    let view = cx.entity();
                    row.on_prepaint(move |bounds, _, cx| {
                        if let Some(session) = view.read(cx).recording.as_ref() {
                            let mut rows = session.finder.row_bounds.borrow_mut();
                            if index == 0 {
                                rows.clear();
                            }
                            rows.push(bounds.dilate(px(1.)));
                        }
                    })
                };
                row
            }));
        #[cfg(all(feature = "screen-tools-fixture", debug_assertions))]
        let panel = {
            let view = cx.entity();
            panel.on_prepaint(move |bounds, _, cx| {
                if let Some(session) = view.read(cx).recording.as_ref() {
                    session.finder.menu_bounds.set(Some(bounds.dilate(px(1.))));
                }
            })
        };
        panel.into_any_element()
    }

    pub(super) fn interruption_prompt(
        &self,
        session: &Session,
        place: [f32; 4],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        session.finder.presented(cx);
        let l = self.language;
        let m = NeutralMaterial::new(self.night);
        let p = Palette::new(self.night);
        let [x, y, width, height] = anchor(
            place,
            [if l == Language::English { 398. } else { 332. }, 44.],
        );
        let button = |id: &'static str,
                      label: &'static str,
                      cmd: Command,
                      primary: bool,
                      cx: &mut Context<Self>| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .h(px(30.))
                .px(px(8.))
                .rounded(px(6.))
                .when(primary, |el| el.text_color(p.blue).bg(m.well()))
                .hover(move |el| el.bg(m.control_hover()))
                .child(label)
                .on_click(cx.listener(move |v, _, w, cx| v.recording_command(cmd, w, cx)))
        };
        div()
            .id("interrupted-recording")
            .occlude()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .h(px(height))
            .rounded(px(10.))
            .bg(m.menu_fill())
            .border_1()
            .border_color(m.control_edge())
            .shadow(m.menu_shadow())
            .flex()
            .items_center()
            .px(px(7.))
            .gap(px(4.))
            .text_size(px(13.))
            .text_color(p.primary_text())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                svg()
                    .path("icons/circle-alert.svg")
                    .size(px(16.))
                    .flex_none()
                    .text_color(p.orange),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .pl(px(3.))
                    .truncate()
                    .child(l.text("录屏意外中断", "Recording was interrupted")),
            )
            .child(button(
                "recording-reminder-now",
                l.text("找回", "Recover"),
                Command::Menu(Menu::Recoveries),
                true,
                cx,
            ))
            .child(button(
                "recording-reminder-later",
                l.text("稍后", "Later"),
                Command::Later,
                false,
                cx,
            ))
            .child(
                div()
                    .id("recording-reminder-close")
                    .role(Role::Button)
                    .aria_label(l.text("关闭提示", "Dismiss reminder"))
                    .cursor_pointer()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(6.))
                    .hover(move |el| el.bg(m.control_hover()))
                    .child(
                        svg()
                            .path("icons/x.svg")
                            .size(px(14.))
                            .text_color(p.neutral),
                    )
                    .on_click(
                        cx.listener(|v, _, w, cx| v.recording_command(Command::Later, w, cx)),
                    ),
            )
            .into_any_element()
    }
}
