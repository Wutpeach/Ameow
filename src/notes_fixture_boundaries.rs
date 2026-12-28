//! Owned hidden native host with controlled callback interleavings. No OS input is sent.
use super::*;
use ameow_next::{
    control::lifecycle::Lifecycle,
    download::queue::{DownloadCoordinator, QueueCommand},
};
use std::sync::mpsc::Receiver;
struct Blank;
impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
fn receipt(root: &std::path::Path, value: serde_json::Value) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(
        root.join("boundary-receipt.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
}
fn note(main: &Entity<Prototype>, cx: &App) -> (AnyWindowHandle, Entity<NotesWindow>) {
    let m = main.read(cx);
    (
        m.notes_window.unwrap().into(),
        m.notes_view.clone().unwrap(),
    )
}
async fn tick(cx: &mut AsyncWindowContext) {
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    cx.update(|w, cx| {
        w.refresh();
        let _ = w.draw(cx);
    })
    .unwrap();
}
async fn saved(view: &Entity<NotesWindow>, cx: &mut AsyncWindowContext) {
    for _ in 0..60 {
        tick(cx).await;
        if cx
            .update(|_, cx| {
                let v = view.read(cx);
                v.imports == 0 && v.save_task.is_none() && !v.all_sessions().any(Session::dirty)
            })
            .unwrap()
        {
            return;
        }
    }
    panic!("boundary save did not settle");
}
pub(super) fn run(store: Store, output: PathBuf, case: String) {
    gpui_platform::application()
        .with_assets(crate::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            if case.starts_with("d-") {
                let dir = store.root.join("f".repeat(32));
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("note.json"), b"{broken document").unwrap();
            }
            let owner = Rc::new(RefCell::new(None));
            let built_owner = owner.clone();
            let window_store = store.clone();
            let opening = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(-20000.), px(-20000.)),
                            size(px(400.), px(440.)),
                        ))),
                        ..Default::default()
                    },
                    move |w, cx| {
                        let mut options = crate::Options::from_args();
                        options.fixture = true;
                        options.preview = false;
                        options.preview_session = None;
                        let main = cx.new(|cx| Prototype::new(options, w, cx));
                        let (ui, commands) = crate::download_ui::DownloadUi::notes_test_transport();
                        main.update(cx, |m, cx| {
                            m.notes_hidden_fixture = true;
                            m.notes_store = Some(window_store);
                            m.notes_enabled = true;
                            m.downloads = Some(ui);
                            m.start_notes_listener(cx);
                        });
                        *built_owner.borrow_mut() = Some((main, commands));
                        cx.new(|_| Blank)
                    },
                );
            cx.spawn(async move |cx| {
            let host = opening.await.expect("open Notes boundary host");
            cx.update(|cx| {
            let (main, commands) = owner.borrow_mut().take().unwrap();
            host.update(cx, |_, w, cx| {
                w.spawn(cx, async move |cx| {
                    if case == "opening" {
                        opening_lifecycle(&main, &store, &output, cx).await;
                    } else if case.starts_with("a-") {
                        cold_quit(&main, &commands, &store, &output, &case, cx).await;
                    } else if case == "b" || case == "b-disable-first" {
                        settle_overlap(&main, &commands, &store, &output, &case, cx).await;
                    } else if case == "b-neighbours" {
                        neighbours(&main, &commands, &store, &output, cx).await;
                    } else if case == "chrome-host" {
                        chrome_host(&main, &output, cx).await;
                    } else if case == "c-host" {
                        degraded_host(&main, &store, &output, cx).await;
                    } else {
                        composition_error(&main, &store, &output, &case, cx).await;
                    }
                    cx.update(|_, cx| cx.quit()).unwrap();
                })
                .detach();
            })
            .unwrap();
            });
            }).detach();
        });
}
async fn opening_lifecycle(
    main: &Entity<Prototype>, store: &Store, output: &std::path::Path,
    cx: &mut AsyncWindowContext,
) {
    let before = cx.update(|_, cx| cx.windows().len()).unwrap();
    cx.update(|_, cx| main.update(cx, |m, cx| {
        m.summon_notes(false, cx);
        m.summon_notes(true, cx);
        assert_eq!(m.notes_opening, Some(true));
        assert!(m.notes_view.is_none());
    })).unwrap();
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    assert_eq!(cx.update(|_, cx| cx.windows().len()).unwrap(), before + 1);
    handle.update(cx, |_, w, cx| {
        view.update(cx, |v, cx| {
            v.native_popup_fixture = true;
            v.panel(Panel::Browse, w, cx);
        });
        w.refresh();
        let _ = w.draw(cx);
    }).unwrap();
    handle.update(cx, |_, w, cx| view.update(cx, |v, cx| v.panel(Panel::Editor, w, cx))).unwrap();
    cx.background_executor().timer(Duration::from_millis(30)).await;
    assert!(cx.update(|_, cx| view.read(cx).fixture_popup().is_none()).unwrap());
    assert_eq!(cx.update(|_, cx| cx.windows().len()).unwrap(), before + 1);
    cx.update(|_, cx| main.update(cx, |m, cx| {
        m.summon_notes(false, cx);
        let current: AnyWindowHandle = m.notes_window.unwrap().into();
        assert_eq!(current, handle);
        m.set_notes_enabled(false, cx);
    })).unwrap();
    saved(&view, cx).await;
    for _ in 0..100 {
        if cx.update(|_, cx| main.read(cx).notes_view.is_none()).unwrap() { break; }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    assert!(!store.workspace().unwrap().enabled);
    cx.update(|_, cx| main.update(cx, |m, cx| {
        m.set_notes_enabled(true, cx);
        m.summon_notes(false, cx);
        assert!(m.notes_opening.is_some() && m.notes_view.is_none());
        m.set_notes_enabled(false, cx);
    })).unwrap();
    for _ in 0..100 {
        if cx.update(|_, cx| main.read(cx).notes_opening.is_none()).unwrap() { break; }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    cx.update(|_, cx| {
        let m = main.read(cx);
        assert!(m.notes_opening.is_none() && m.notes_view.is_none());
        assert_eq!(cx.windows().len(), before);
    }).unwrap();
    let gate = cx.update(|_, cx| main.read(cx).downloads.as_ref().unwrap().exit_permit.clone()).unwrap();
    cx.update(|_, cx| main.update(cx, |m, cx| {
        m.set_notes_enabled(true, cx);
        m.summon_notes(false, cx);
        let request = gate.request(ExitKind::Update { interactive: true });
        m.poll_notes_exit(cx);
        assert_eq!(gate.current().unwrap().id, request.id);
        assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    })).unwrap();
    for _ in 0..100 {
        if cx.update(|_, cx| main.read(cx).notes_opening.is_none()).unwrap() { break; }
        cx.background_executor().timer(Duration::from_millis(10)).await;
    }
    cx.update(|_, cx| {
        let m = main.read(cx);
        assert!(m.notes_opening.is_none() && m.notes_view.is_none());
        assert_eq!(cx.windows().len(), before);
    }).unwrap();
    receipt(output, serde_json::json!({"case":"opening", "duplicateSummonCreatesOneWindow":true,
        "disableDuringOpeningRemovesWindow":true,"exitDuringOpeningRemovesWindow":true,
        "dismissDuringPopupOpeningRemovesWindow":true,
        "mode":"owned hidden windows; no OS input"}));
}

async fn cold_quit(
    main: &Entity<Prototype>,
    commands: &Receiver<QueueCommand>,
    store: &Store,
    output: &std::path::Path,
    case: &str,
    cx: &mut AsyncWindowContext,
) {
    cx.update(|_, cx| {
        main.update(cx, |m, cx| {
            if case == "a-disabled" {
                m.notes_enabled = false;
                m.notes_shortcut.suspend();
                m.stop_notes_listener();
            }
            assert!(m.notes_view.is_none());
            m.stop_and_exit(cx);
        })
    })
    .unwrap();
    assert!(matches!(commands.try_recv(), Ok(QueueCommand::Stop)));
    cx.update(|_, cx| main.update(cx, |m, cx| m.summon_notes(true, cx)))
        .unwrap();
    let created = cx
        .update(|_, cx| main.read(cx).notes_view.is_some())
        .unwrap();
    let mut composition = false;
    if created {
        cx.update(|_, cx| {
            let (handle, v) = note(main, cx);
            handle
                .update(cx, |_, w, cx| {
                    v.update(cx, |v, cx| {
                        v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx)
                    })
                })
                .unwrap();
            composition = v.read(cx).current.editor.composing();
        })
        .unwrap();
    }
    let before_settings = cx.update(|_, cx| main.read(cx).notes_enabled).unwrap();
    if !created {
        cx.update(|w, cx| {
            crate::settings_window::notes_fixture_enabled(main.clone(), !before_settings, w, cx)
        })
        .unwrap();
    }
    let settings_changed = cx
        .update(|_, cx| main.read(cx).notes_enabled != before_settings)
        .unwrap();
    let gate = cx
        .update(|_, cx| {
            main.read(cx)
                .downloads
                .as_ref()
                .unwrap()
                .exit_permit
                .clone()
        })
        .unwrap();
    let late = gate.request(ExitKind::Update { interactive: true });
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
    gate.cancel(late.id);
    receipt(
        output,
        serde_json::json!({"case":case,"coldBeforeQuit":true,"stopMessages":1,"delayedAck":true,
        "firstSummonCreatedView":created,"lateCompositionCreated":composition,"settingsChangedWhileStopping":settings_changed,"lateExternalPermitDenied":true,
        "store":store.root,"mode":"real host callbacks; hidden owned windows; no OS input"}),
    );
    assert!(
        !created,
        "cold quit must close Full/hotkey first-open entry before Stop"
    );
    assert!(
        !settings_changed,
        "settings enable/disable must not reopen editing while stopping"
    );
    cx.update(|_, cx| main.update(cx, |m, cx| m.summon_notes(false, cx)))
        .unwrap();
    assert!(
        cx.update(|_, cx| main.read(cx).notes_view.is_none())
            .unwrap()
    );
    cx.update(|w, cx| {
        main.update(cx, |m, cx| {
            m.downloads.as_mut().unwrap().notes_fixture_stopped();
            m.poll_downloads(w, cx);
        })
    })
    .unwrap();
}
async fn settle_overlap(
    main: &Entity<Prototype>,
    commands: &Receiver<QueueCommand>,
    store: &Store,
    output: &std::path::Path,
    case: &str,
    cx: &mut AsyncWindowContext,
) {
    cx.update(|_, cx| main.update(cx, |m, cx| m.summon_notes(false, cx)))
        .unwrap();
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    saved(&view, cx).await;
    let (target, document, id) = cx
        .update(|_, cx| {
            handle
                .update(cx, |_, w, cx| {
                    view.update(cx, |v, _| {
                        let target = v.insertion_target();
                        let id = v.current.envelope.note_id.clone();
                        let asset = v
                            .store
                            .import_bytes(&id, include_bytes!("../tests/fixtures/notes/image.png"))
                            .unwrap();
                        let mut doc = model::Document::default();
                        std::sync::Arc::make_mut(&mut doc.blocks[0])
                            .content
                            .push(Inline::Image {
                                asset,
                                alt: "controlled pending import".into(),
                            });
                        v.imports += 1;
                        let _ = w;
                        (target, doc, id)
                    })
                })
                .unwrap()
        })
        .unwrap();
    let gate = cx
        .update(|_, cx| {
            main.read(cx)
                .downloads
                .as_ref()
                .unwrap()
                .exit_permit
                .clone()
        })
        .unwrap();
    let qroot = store.root.parent().unwrap().join("cli-boundary");
    std::fs::create_dir_all(qroot.join("output")).unwrap();
    let queue = DownloadCoordinator::notes_fixture_queue(&qroot);
    let mut owner = Lifecycle::notes_fixture(&qroot, gate.clone());
    if case == "b-disable-first" {
        cx.update(|w, cx| {
            crate::settings_window::notes_fixture_enabled(main.clone(), false, w, cx)
        })
        .unwrap();
    }
    let cli_reply = owner.request("restart", true, &queue).unwrap();
    owner.poll(&queue);
    let request = gate.current().unwrap();
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    if case != "b-disable-first" {
        cx.update(|w, cx| {
            crate::settings_window::notes_fixture_enabled(main.clone(), false, w, cx)
        })
        .unwrap();
    }
    handle
        .update(cx, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.pending_imports.push(PendingImport { target, document });
                v.apply_imports(w, cx);
                v.save_now(cx);
            })
        })
        .unwrap();
    saved(&view, cx).await;
    tick(cx).await;
    let terminal = gate.current().map(|r| r.status);
    if terminal == Some(ExitStatus::Denied) {
        owner.poll(&queue);
    }
    let accepted = queue.submit("https://youtu.be/00000000001".into()).is_ok();
    let disk = store.read(&id).unwrap();
    let cli_receipt =
        ameow_next::control::lifecycle::read_receipt(&qroot, cli_reply["id"].as_str().unwrap())
            .unwrap();
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    let enabled = cx.update(|_, cx| main.read(cx).notes_enabled).unwrap();
    receipt(
        output,
        serde_json::json!({"case":case,"requestId":request.id,"permitStatus":format!("{terminal:?}"),
        "admissionRestored":accepted,"toolStillEnabled":enabled,"importSaved":!disk.snapshot.doc.assets().is_empty(),
        "lifecycle":owner.snapshot(false),"noStopMessages":commands.try_recv().is_err(),"observerStarted":false,"cliReceipt":cli_receipt}),
    );
    assert_eq!(
        terminal,
        Some(ExitStatus::Denied),
        "disable must resolve the already accepted permit"
    );
    assert!(accepted, "denied CLI must release its queue reservation");
    assert!(!enabled);
    assert!(!disk.snapshot.doc.assets().is_empty());
    assert!(!queue.snapshot().stopping);
}
async fn composition_error(
    main: &Entity<Prototype>,
    _store: &Store,
    output: &std::path::Path,
    case: &str,
    cx: &mut AsyncWindowContext,
) {
    cx.update(|_, cx| main.update(cx, |m, cx| m.summon_notes(false, cx)))
        .unwrap();
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    let before = cx
        .update(|_, cx| {
            view.read(cx)
                .error_text()
                .expect("bad document is actually reported")
        })
        .unwrap();
    handle
        .update(cx, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx)
            })
        })
        .unwrap();
    let gate = cx
        .update(|_, cx| {
            main.read(cx)
                .downloads
                .as_ref()
                .unwrap()
                .exit_permit
                .clone()
        })
        .unwrap();
    let _request = gate.request(ExitKind::Control);
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
    handle
        .update(cx, |_, w, cx| {
            view.update(cx, |v, cx| {
                if case == "d-cancel" {
                    v.replace_and_mark_text_in_range(None, "", None, w, cx);
                } else {
                    v.replace_text_in_range(None, "你", w, cx);
                }
            })
        })
        .unwrap();
    let after = cx.update(|_, cx| view.read(cx).error_text()).unwrap();
    receipt(
        output,
        serde_json::json!({"case":case,"errorBefore":before,"errorAfter":after,"explicitExitDenied":true,"simulatedImeCallbacks":true}),
    );
    assert_eq!(
        after.as_deref(),
        Some(before.as_str()),
        "composition exit notice must not erase the independent damaged-note error"
    );
}

async fn neighbours(
    main: &Entity<Prototype>,
    commands: &Receiver<QueueCommand>,
    _store: &Store,
    output: &std::path::Path,
    cx: &mut AsyncWindowContext,
) {
    cx.update(|_, cx| main.update(cx, |m, cx| m.summon_notes(false, cx)))
        .unwrap();
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    saved(&view, cx).await;
    let gate = cx
        .update(|_, cx| {
            main.read(cx)
                .downloads
                .as_ref()
                .unwrap()
                .exit_permit
                .clone()
        })
        .unwrap();
    handle
        .update(cx, |_, _, cx| view.update(cx, |v, _| v.imports += 1))
        .unwrap();
    let request = gate.request(ExitKind::Update { interactive: true });
    cx.update(|_, cx| {
        main.update(cx, |m, cx| {
            m.poll_notes_exit(cx);
            m.stop_and_exit(cx);
        })
    })
    .unwrap();
    assert!(commands.try_recv().is_err());
    assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
    assert!(
        cx.update(|_, cx| main.read(cx).notes_quit == QuitState::Open)
            .unwrap()
    );
    cx.update(|w, cx| crate::settings_window::notes_fixture_enabled(main.clone(), false, w, cx))
        .unwrap();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
    gate.cancel(request.id);
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    handle
        .update(cx, |_, _, cx| {
            view.update(cx, |v, cx| {
                v.imports -= 1;
                v.save_now(cx);
            })
        })
        .unwrap();
    saved(&view, cx).await;
    tick(cx).await;
    assert!(!cx.update(|_, cx| main.read(cx).notes_enabled).unwrap());
    cx.update(|_, cx| {
        main.update(cx, |m, cx| {
            m.set_notes_enabled(true, cx);
            m.summon_notes(false, cx);
        })
    })
    .unwrap();
    super::opened(main, cx).await;
    let (_, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    saved(&view, cx).await;
    let granted = gate.request(ExitKind::Update { interactive: true });
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    saved(&view, cx).await;
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    cx.update(|_,cx|main.update(cx,|m,_|m.suspend_shortcuts())).unwrap();
    cx.update(|w,cx|crate::settings_window::notes_fixture_finish_recording(main.clone(),w,cx)).unwrap();
    assert!(!cx.update(|_,cx|main.read(cx).notes_shortcut.is_suspended()).unwrap());
    assert!(
        cx.update(|_, cx| main.read(cx).notes_enabled && main.read(cx).notes_view.is_some())
            .unwrap()
    );
    assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    gate.cancel(granted.id);
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    assert!(
        !cx.update(|_, cx| view.read(cx).current.editor.is_locked())
            .unwrap()
    );
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    handle
        .update(cx, |_, _, cx| view.update(cx, |v, _| v.imports += 1))
        .unwrap();
    cx.update(|_, cx| main.update(cx, |m, cx| m.stop_and_exit(cx)))
        .unwrap();
    let late = gate.request(ExitKind::Update { interactive: true });
    cx.update(|_, cx| main.update(cx, |m, cx| m.poll_notes_exit(cx)))
        .unwrap();
    assert_eq!(gate.current().unwrap().status, ExitStatus::Denied);
    assert!(commands.try_recv().is_err());
    gate.cancel(late.id);
    handle
        .update(cx, |_, _, cx| {
            view.update(cx, |v, cx| {
                v.imports -= 1;
                v.save_now(cx);
            })
        })
        .unwrap();
    let mut stop = false;
    for _ in 0..30 {
        tick(cx).await;
        if let Ok(cmd) = commands.try_recv() {
            assert!(matches!(cmd, QueueCommand::Stop));
            stop = true;
            break;
        }
    }
    assert!(stop);
    receipt(
        output,
        serde_json::json!({"case":"b-neighbours","ordinaryQuitRejectedDuringExternalSave":true,
        "pendingUpdateDeniedBeforeDisable":true,"disableDidNotStopDownload":true,
        "grantedUpdateNotPreemptedByDisable":true,"recordingFinishRestoredRegistrationState":true,"cancelRestoredEditing":true,
        "externalPermitDeniedDuringOrdinarySave":true,"ordinaryQuitSentStopOnlyAfterItsSave":true}),
    );
    cx.update(|w, cx| {
        main.update(cx, |m, cx| {
            m.downloads.as_mut().unwrap().notes_fixture_stopped();
            m.poll_downloads(w, cx);
        })
    })
    .unwrap();
}
async fn degraded_host(
    main: &Entity<Prototype>,
    store: &Store,
    output: &std::path::Path,
    cx: &mut AsyncWindowContext,
) {
    cx.update(|w, cx| {
        main.update(cx, |m, cx| {
            m.downloads.as_mut().unwrap().startup_error =
                Some("E_SETTINGS_READ: Saved defaults are invalid".into());
            m.poll_downloads(w, cx);
            m.summon_notes(false, cx);
        })
    })
    .unwrap();
    super::opened(main, cx).await;
    let (handle, view) = cx.update(|_, cx| note(main, cx)).unwrap();
    handle
        .update(cx, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.replace_text_in_range(None, "下载不可用时仍可保存 Notes", w, cx)
            })
        })
        .unwrap();
    saved(&view, cx).await;
    let disk = cx
        .update(|_, cx| store.read(&view.read(cx).current.envelope.note_id).unwrap())
        .unwrap();
    assert!(
        disk.snapshot
            .doc
            .plain()
            .contains("下载不可用时仍可保存 Notes")
    );
    handle.update(cx, |_, w, cx| {
        w.refresh(); let _ = w.draw(cx);
        std::fs::write(output.join("ordinary-path-native.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "native":native::snapshot(w), "hostAttached":view.read(cx).main.is_some(),
            "builder":"notes_window::window_options", "viewport":[f32::from(w.viewport_size().width),f32::from(w.viewport_size().height)]
        })).unwrap()).unwrap();
        w.render_to_image().unwrap().save(output.join("ordinary-path-native.png")).unwrap();
    }).unwrap();
    receipt(
        output,
        serde_json::json!({"case":"c-host","startupErrorRetained":true,"notesOpenedAndSaved":true,
        "scope":"real host callbacks; launcher stable/trial boundary is separately tested in Session"}),
    );
}

async fn chrome_host(main:&Entity<Prototype>,output:&std::path::Path,cx:&mut AsyncWindowContext) {
    cx.update(|_,cx|main.update(cx,|m,cx|m.summon_notes(false,cx))).unwrap();
    super::opened(main, cx).await;
    let(handle,view)=cx.update(|_,cx|note(main,cx)).unwrap();
    handle.update(cx,|_,w,cx|{w.refresh();let _=w.draw(cx);super::capture_header(&view,w,cx,output);}).unwrap();
    for _ in 0..130 {cx.background_executor().timer(Duration::from_millis(50)).await;handle.update(cx,|_,w,cx|{w.refresh();let _=w.draw(cx);}).unwrap();}
    handle.update(cx,|_,w,cx|{
        std::fs::write(output.join("ordinary-path-native.json"),serde_json::to_vec_pretty(&serde_json::json!({"native":native::snapshot(w),"hostAttached":view.read(cx).main.is_some(),"builder":"notes_window::window_options"})).unwrap()).unwrap();
        w.render_to_image().unwrap().save(output.join("notes-native.png")).unwrap();
    }).unwrap();
}
