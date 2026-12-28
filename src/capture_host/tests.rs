use super::{RegionSelection, ScreenTools};
use crate::{Options, Prototype, capture_editor::EditorOwner, recording_window::fixture};
use ameow_next::{notes::store::Store, screen_tools::Preferences};
use gpui::{App, AppContext, Empty, Entity, Global, TestAppContext};
use std::time::Duration;

pub(super) struct Restore(pub Result<(), String>);
impl Global for Restore {}

struct Host {
    app: TestAppContext,
    main: Entity<Prototype>,
    root: tempfile::TempDir,
}

impl Host {
    fn new(restore: Result<(), String>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut prefs = Preferences::default();
        prefs.screenshot_shortcut.chord = None;
        prefs.stop_shortcut.chord = None;
        prefs.persist(root.path()).unwrap();
        let mut app = TestAppContext::single();
        let mut main = None;
        app.add_window(|window, cx| {
            let mut options = Options::from_args();
            options.fixture = true;
            main = Some(cx.new(|cx| Prototype::new(options, window, cx)));
            Empty
        });
        let main = main.unwrap();
        let path = root.path().to_path_buf();
        let window = app
            .add_window(|window, cx| fixture::exit_build(path.clone(), path.clone(), window, cx));
        app.update(|cx| {
            cx.set_global(Restore(restore));
            let view = window.entity(cx).unwrap();
            main.update(cx, |host, cx| {
                host.notes_store = Some(Store::new(&path));
                let mut tools = ScreenTools::load(path.clone());
                tools.fixture_quiet = true;
                tools.editor = Some(EditorOwner::new(path.join("screenshots")).unwrap());
                tools.region_selection = Some(RegionSelection { serial: 1, window });
                host.screens = Some(tools);
                host.attach_screen_recorder(window, view, cx);
            });
        });
        Self { app, main, root }
    }

    fn save(&self, enabled: bool) {
        self.app.update(|cx| {
            self.main.update(cx, |host, cx| {
                let mut next = host.screens.as_ref().unwrap().preferences.clone().unwrap();
                next.set_capture_enabled(enabled);
                let result = host.save_screen_preferences(next.clone(), cx);
                let tools = host.screens.as_ref().unwrap();
                assert_eq!(Preferences::load(self.root.path()).unwrap(), next);
                assert_eq!(tools.preferences.as_ref(), Some(&next));
                assert_eq!(result, Ok(()));
                assert!(tools.editor.is_none());
                if !enabled {
                    assert!(tools.settlement.is_some());
                    let view = &tools.recorder.as_ref().unwrap().view;
                    assert_eq!(fixture::exit_state(view, cx)["exiting"], true);
                }
            })
        });
    }

    fn inspect<R>(&self, check: impl FnOnce(&ScreenTools, &App) -> R) -> R {
        self.app
            .read(|cx| check(self.main.read(cx).screens.as_ref().unwrap(), cx))
    }

    fn lose_window(&self) {
        let window = self.inspect(|tools, _| tools.region_selection.as_ref().unwrap().window);
        self.app.update(|cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap()
        });
    }

    fn settle(&self) {
        self.app.run_until_parked();
        self.app
            .executor()
            .advance_clock(Duration::from_millis(100));
        self.app.run_until_parked();
    }
}

#[test]
fn disabled_region_releases_a_restored_recorder() {
    let host = Host::new(Ok(()));
    host.save(false);
    host.settle();
    host.inspect(|tools, _| {
        assert!(tools.region_selection.is_none() && tools.recorder.is_none());
        assert!(tools.notice.is_none());
    });
}

#[test]
fn missing_region_window_still_settles_after_disable() {
    let host = Host::new(Ok(()));
    host.lose_window();
    host.save(false);
    host.inspect(|tools, _| {
        assert!(tools.region_selection.is_none());
        assert!(tools.recorder.as_ref().unwrap().window_missing);
        assert!(
            tools
                .notice
                .as_ref()
                .unwrap()
                .contains("E_SCREEN_REGION_RESTORE")
        );
    });
    host.settle();
    host.inspect(|tools, _| assert!(tools.recorder.is_none()));
}

#[test]
fn native_restore_failure_keeps_the_owner_until_retry() {
    let host = Host::new(Err("native restore failed".into()));
    host.save(false);
    host.settle();
    host.app.update(|cx| {
        let tools = host.main.read(cx).screens.as_ref().unwrap();
        assert!(tools.region_selection.is_some() && tools.recorder.is_some());
        assert!(tools.settlement.is_none());
        assert_eq!(tools.notice.as_deref(), Some("native restore failed"));
        cx.set_global(Restore(Ok(())));
        host.main.update(cx, |main, cx| {
            main.finish_screen_region(1, None, cx);
            assert!(main.screens.as_ref().unwrap().region_selection.is_some());
            main.reload_screen_preferences(cx).unwrap();
        });
    });
    host.settle();
    host.inspect(|tools, _| {
        assert!(tools.region_selection.is_none() && tools.recorder.is_none());
        assert!(tools.notice.is_none());
    });
}

#[test]
fn disabling_keeps_both_restore_and_recorder_errors() {
    let host = Host::new(Err("native restore failed".into()));
    let view = host.inspect(|tools, _| tools.recorder.as_ref().unwrap().view.clone());
    host.app.update(|cx| fixture::exit_picker_begin(&view, cx));
    host.save(false);
    host.app.update(|cx| fixture::exit_picker_fail(&view, cx));
    host.settle();
    host.inspect(|tools, _| {
        let notice = tools.notice.as_deref().unwrap();
        assert!(notice.contains("native restore failed"));
        assert!(notice.contains("无法打开另存窗口"));
        assert!(tools.region_selection.is_some() && tools.recorder.is_some());
        assert!(tools.settlement.is_none());
    });
}

#[test]
fn reenabling_retries_restore_without_closing_the_live_owner() {
    let host = Host::new(Err("native restore failed".into()));
    host.save(false);
    host.app.update(|cx| cx.set_global(Restore(Ok(()))));
    host.save(true);
    host.settle();
    host.inspect(|tools, cx| {
        assert!(tools.region_selection.is_none() && tools.settlement.is_none());
        assert!(tools.notice.is_none());
        assert_eq!(
            fixture::exit_state(&tools.recorder.as_ref().unwrap().view, cx)["exiting"],
            false
        );
    });
}

#[test]
fn rejected_save_preserves_the_active_selection() {
    let host = Host::new(Err("unexpected restore".into()));
    host.app.update(|cx| {
        host.main.update(cx, |main, cx| {
            let old = main.screens.as_ref().unwrap().preferences.clone().unwrap();
            let mut changed = old.clone();
            changed.selection_help = !changed.selection_help;
            changed.persist(host.root.path()).unwrap();
            let mut next = old.clone();
            next.set_capture_enabled(false);
            assert!(
                main.save_screen_preferences(next, cx)
                    .unwrap_err()
                    .contains("E_SCREEN_SETTINGS_CHANGED")
            );
            let tools = main.screens.as_ref().unwrap();
            assert_eq!(tools.preferences.as_ref(), Some(&old));
            assert_eq!(Preferences::load(host.root.path()).unwrap(), changed);
            assert!(tools.region_selection.is_some() && tools.editor.is_some());
            assert!(tools.settlement.is_none() && tools.notice.is_none());
        })
    });
}

#[test]
fn a_window_lost_during_retry_still_releases_the_recorder() {
    let host = Host::new(Err("native restore failed".into()));
    host.save(false);
    host.lose_window();
    host.settle();
    host.settle();
    host.inspect(|tools, _| {
        assert!(tools.region_selection.is_none() && tools.recorder.is_none());
        assert!(tools.settlement.is_none());
        let notice = tools.notice.as_deref().unwrap();
        assert!(notice.contains("native restore failed"));
        assert!(notice.contains("E_SCREEN_REGION_RESTORE"));
    });
}

#[test]
fn reenabling_does_not_revive_a_missing_window() {
    let host = Host::new(Ok(()));
    host.lose_window();
    host.save(false);
    host.save(true);
    host.settle();
    host.inspect(|tools, _| {
        assert!(tools.recorder.is_none() && tools.settlement.is_none());
        assert!(tools.preferences.as_ref().unwrap().capture_enabled());
    });
}

#[test]
fn finished_snapshot_releases_notes_summon_guard() {
    let host = Host::new(Ok(()));
    host.app.update(|cx| {
        host.main.update(cx, |main, cx| {
            main.screens.as_mut().unwrap().capture = Some(gpui::Task::ready(()));
            main.refresh_notes_capture_visibility(cx);
            assert!(main.notes_capture_blocks_summon(cx));
            main.finish_screen_snapshot(cx);
            assert!(!main.notes_capture_blocks_summon(cx));
            assert!(main.screens.as_ref().unwrap().capture.is_none());
        });
    });
}
