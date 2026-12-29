use super::*;
use ameow_next::download::{
    process_supervisor::Control,
    runtime::{ExtractorAction, ExtractorStatus, manage_extractor},
};
use futures::FutureExt as _;

#[derive(Default)]
pub(in crate::settings_window) struct ExtractorPanel {
    pub(in crate::settings_window) refresh: bool,
    status: ExtractorStatus,
    running: Option<(ExtractorAction, Control)>,
    error: Option<String>,
}

impl Drop for ExtractorPanel {
    fn drop(&mut self) {
        if let Some((_, control)) = &self.running {
            control.cancel();
        }
    }
}

impl SettingsWindow {
    pub(super) fn refresh_extractor(&mut self, cx: &mut Context<Self>) {
        if self.extractor.refresh {
            self.run_extractor(ExtractorAction::Status, cx);
        }
    }

    fn run_extractor(&mut self, action: ExtractorAction, cx: &mut Context<Self>) {
        let Some(root) = self.projection.component_root.clone() else {
            return;
        };
        if self.projection.preview
            || self.extractor.running.is_some()
            || self
                .projection
                .queue
                .as_ref()
                .is_some_and(|q| q.stopping || q.stopped)
        {
            return;
        }
        self.extractor.refresh = false;
        self.extractor.error = None;
        let control = Control::default();
        self.extractor.running = Some((action, control.clone()));
        let worker = control.clone();
        let task = cx
            .background_executor()
            .spawn(async move { manage_extractor(&root, action, &worker) })
            .shared();
        let pending = task.clone();
        let quit = App::on_app_quit(cx, move |_| {
            control.cancel();
            let pending = pending.clone();
            async move {
                let _ = pending.await;
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            drop(quit);
            let _ = this.update(cx, |this, cx| {
                this.extractor.running = None;
                match result {
                    Ok(status) => this.extractor.status = status,
                    Err(error) if error == "E_CANCELLED" => this.extractor.refresh = true,
                    Err(error) => this.extractor.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn extractor_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = &self.extractor;
        let status = &panel.status;
        if self.projection.preview {
            return None;
        }
        let l = self.projection.language;
        let p = Palette::new(self.projection.night);
        if !status.configured {
            let error = panel.error.as_ref()?;
            return Some(
                inline_notice(
                    p,
                    format!(
                        "{} {error}",
                        l.text(
                            "无法读取页面解析器状态，请重新打开此页。",
                            "Cannot read page extractor status. Reopen this page."
                        )
                    ),
                    true,
                )
                .into_any_element(),
            );
        }
        let mut actions = div().flex_none().flex().items_center().gap(px(2.));
        let has_actions = panel.running.as_ref().map_or_else(
            || !status.local || (status.version.is_some() && !status.disabled),
            |(action, _)| *action != ExtractorAction::Status,
        );
        let value = if let Some((action, control)) = &panel.running {
            if *action != ExtractorAction::Status {
                let cancel = control.clone();
                actions = actions.child(self.icon_button(
                    "extractor-cancel",
                    "icons/x.svg",
                    l.text("取消操作", "Cancel operation"),
                    !control.is_cancelled(),
                    cx,
                    move |_, _, cx| {
                        cancel.cancel();
                        cx.notify();
                    },
                ));
            }
            if control.is_cancelled() {
                l.text("正在取消…", "Cancelling…")
            } else {
                match action {
                    ExtractorAction::Status => l.text("正在读取…", "Reading…"),
                    ExtractorAction::Update => l.text("正在更新…", "Updating…"),
                    ExtractorAction::Rollback => l.text("正在回退…", "Rolling back…"),
                    ExtractorAction::Uninstall => l.text("正在卸载…", "Uninstalling…"),
                }
            }
        } else {
            let installed = status.version.is_some() && !status.disabled;
            if !status.local {
                let label = if installed {
                    l.text("更新", "Update")
                } else if status.disabled {
                    l.text("恢复", "Restore")
                } else {
                    l.text("安装", "Install")
                };
                actions = actions.child(self.icon_button(
                    "extractor-update",
                    if installed {
                        "icons/circle-arrow-up.svg"
                    } else {
                        "icons/download.svg"
                    },
                    label,
                    true,
                    cx,
                    |this, _, cx| this.run_extractor(ExtractorAction::Update, cx),
                ));
                if installed && let Some(previous) = &status.previous {
                    actions = actions.child(self.icon_button(
                        "extractor-rollback",
                        "icons/rotate-ccw.svg",
                        format!("{} {previous}", l.text("回退至", "Roll back to")),
                        true,
                        cx,
                        |this, _, cx| this.run_extractor(ExtractorAction::Rollback, cx),
                    ));
                }
            }
            if installed {
                actions = actions.child(self.icon_button(
                    "extractor-uninstall",
                    "icons/trash.svg",
                    l.text("卸载解析组件", "Uninstall extractor"),
                    true,
                    cx,
                    |this, _, cx| this.run_extractor(ExtractorAction::Uninstall, cx),
                ));
            }
            if installed && !status.ready {
                l.text("验证失败", "Verification failed")
            } else if status.local && status.disabled {
                l.text("已卸载", "Uninstalled")
            } else if status.disabled {
                l.text("已停用", "Disabled")
            } else {
                status
                    .version
                    .as_deref()
                    .unwrap_or(l.text("未安装", "Not installed"))
            }
        };
        let preview = version_preview(value);
        let show_source = status.local || preview != value;
        let version = div()
            .id("extractor-version")
            .text_size(px(12.))
            .text_color(p.neutral)
            .child(preview)
            .when(show_source, |s| {
                s.tooltip_above(&self.tooltips, {
                    let full = if status.local {
                        format!("{} · {value}", l.text("本地", "Local"))
                    } else {
                        value.to_owned()
                    };
                    move |_, cx| {
                        cx.new(|_| ValueTooltip {
                            path: full.clone(),
                            night: p.night,
                        })
                        .into()
                    }
                })
            });
        let row = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_h(px(tokens::SETTINGS_ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .child("Extractor"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(version)
                            .when(has_actions, |s| s.child(actions)),
                    ),
            )
            .child(self.notice_bar(
                "extractor-error",
                panel.error.as_ref().map(|error| {
                    (
                        format!(
                            "{} {error}",
                            l.text("操作失败，请重试。", "Operation failed. Try again.")
                        ),
                        true,
                    )
                }),
            ));
        #[cfg(debug_assertions)]
        let row = row.when(
            status.local && !status.ready && panel.running.is_none(),
            |s| {
                s.child(inline_notice(
                    p,
                    l.text(
                        "本地组件只能通过 CLI 的 extractor stage-local 命令恢复。",
                        "To restore the local component, use extractor stage-local in the CLI.",
                    ),
                    false,
                ))
            },
        );
        Some(row.into_any_element())
    }
}
