//! Explicit isolated native entry for platform input and raster verification.
use super::*;
#[path = "notes_fixture_boundaries.rs"]
mod boundaries;
#[cfg(windows)]
#[path = "notes_fixture_cli_exit.rs"]
mod cli_exit;
#[path = "notes_fixture_exercise.rs"]
mod exercise;
#[path = "notes_fixture_layout.rs"]
mod layout;
#[path = "notes_fixture_motion.rs"]
mod motion;
#[path = "notes_fixture_preferences.rs"]
mod preferences;
#[path = "notes_fixture_interaction.rs"]
mod interaction;
pub(crate) fn run(args: &[String]) {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let Some(root) = value("--notes-fixture").map(PathBuf::from) else {
        std::process::exit(2);
    };
    let show = args.iter().any(|a| a == "--show");
    let preferences_exercise = args.iter().any(|a| a == "--notes-preferences-exercise");
    let host_exercise = args.iter().any(|a| a == "--notes-host-exercise");
    let layout_exercise = args.iter().any(|a| a == "--notes-layout-exercise");
    let interaction_exercise = args.iter().any(|a| a == "--notes-interaction-exercise");
    let motion_exercise = args.iter().any(|a| a == "--notes-motion-exercise");
    let header_exercise = args.iter().any(|a| a == "--notes-header-exercise");
    let hold_ms = value("--notes-capture-hold-ms")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        .min(15000);
    #[cfg(not(windows))]
    if host_exercise {
        eprintln!("Host command capture is a Windows diagnostic");
        std::process::exit(2);
    }
    let exercise = args.iter().any(|a| a == "--notes-exercise") || host_exercise;
    let capture = value("--notes-capture").map(PathBuf::from);
    if !root.is_absolute() || (!show && capture.is_none()) {
        eprintln!("Use an absolute isolated root and --show or --notes-capture <output-directory>");
        std::process::exit(2);
    }
    let root = ameow_next::control::isolated_root(&[
        "--instance-root".into(),
        root.to_string_lossy().into_owned(),
    ])
    .expect("isolated notes data")
    .unwrap();
    let store = Store::new(root);
    let final_store = store.clone();
    let task_style = value("--notes-task-style").and_then(|s| s.parse::<u8>().ok());
    let scene = value("--notes-scene").unwrap_or_else(|| "editor".into());
    let night = args.iter().any(|a| a == "--dark");
    let language = if args.iter().any(|a| a == "--english") {Language::English} else {Language::Chinese};
    let reduced = args.iter().any(|a| a == "--notes-reduced-motion");
    let width = value("--notes-width")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(400.)
        .clamp(320., 960.);
    let height = value("--notes-height")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(440.)
        .clamp(280., 960.);
    if store.list().0.is_empty() {
        let mut note = Envelope::blank();
        let mut e = model::Editor::new(&note).unwrap();
        e.replace("随手记下一个想法\n中文、emoji 🙂 与 é 都在同一篇笔记里。")
            .unwrap();
        e.select(0, "随手记下一个想法".len()).unwrap();
        let _ = e.toggle(Mark::Bold);
        e.select(e.state.doc.byte_len(), e.state.doc.byte_len())
            .unwrap();
        e.replace("\n").unwrap();
        let asset = store
            .import_bytes(
                &note.note_id,
                include_bytes!("../tests/fixtures/notes/image.png"),
            )
            .unwrap();
        e.insert_image(asset, "本地图片副本".into()).unwrap();
        e.replace("\n下一步").unwrap();
        e.block_kind(BlockKind::ListItem {
            style: ListStyle::Task { checked: false },
        })
        .unwrap();
        note.snapshot = e.state;
        note.revision = e.revision;
        store.save(&note).unwrap();
    }
    if let Some(case) = value("--notes-cli-exit-exercise") {
        #[cfg(windows)]
        {
            let Some(output) = capture else {
                std::process::exit(2);
            };
            cli_exit::run(store, output, case);
            return;
        }
        #[cfg(not(windows))]
        {
            let _ = case;
            eprintln!("The CLI terminal fixture is a Windows diagnostic");
            std::process::exit(2);
        }
    }
    if let Some(case) = value("--notes-boundary-exercise") {
        let Some(output) = capture else {
            std::process::exit(2);
        };
        boundaries::run(store, output, case);
        return;
    }
    let ok = std::rc::Rc::new(std::cell::Cell::new(false));
    let result = ok.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move|cx:&mut App|{
        #[cfg(target_os="macos")]cx.set_activation_policy(ActivationPolicy::Accessory);
        gpui_component::init(cx);tokens::sync_kit_theme(night,cx);cx.on_window_closed(|cx,_|{if cx.windows().is_empty(){cx.quit();}}).detach();let workspace=store.workspace().unwrap();let mut editor=None;let mut host_owner=None;
        let bounds=Bounds::new(if show{point(px(160.),px(160.))}else{point(px(-20000.),px(-20000.))},size(px(400.),px(440.)));let window=cx.open_window(window_options(bounds),|w,cx|{let parent=if host_exercise || preferences_exercise{let mut options=crate::Options::from_args();options.fixture=true;options.preview=false;options.preview_session=None;let main=cx.new(|cx|Prototype::new(options,w,cx));let(ui,commands)=crate::download_ui::DownloadUi::notes_test_transport();main.update(cx,|m,_|{m.downloads=Some(ui);m.notes_store=Some(store.clone());m.notes_enabled=true;});host_owner=Some((main.clone(),commands));Some(main.downgrade())}else{None};let v=cx.new(|cx|NotesWindow::new(parent,store.clone(),workspace,language,night,reduced,w,cx));editor=Some(v.clone());cx.new(|cx|gpui_component::Root::new(v,w,cx).bg(transparent_black()))}).unwrap();
        let view=editor.unwrap();window.update(cx,|_,w,cx|{native::prepare(w,bounds,cx);view.update(cx,|v,cx|{v.hidden_fixture=!show;v.visible=true;v.task_probe_style=task_style;v.trace=Some(store.root.join("native-events.jsonl"));if matches!(scene.as_str(),"task-checked"|"task-unchecked"){let task=v.current.editor.state.doc.blocks.iter().find_map(|b|if let BlockKind::ListItem{style:ListStyle::Task{checked}}=b.kind{Some((b.id,checked))}else{None});if let Some((id,checked))=task{if checked!=(scene=="task-checked"){v.current.editor.toggle_task(id).unwrap();v.save_now(cx);}}}let panel=match scene.as_str(){"format"|"actions"=>Panel::Format,"browse"|"search"|"search-empty"=>Panel::Browse,"deleted"=>Panel::Deleted,"headings"=>Panel::Headings,"lists"=>Panel::Lists,_=>Panel::Editor};v.panel(panel,w,cx);v.format_bar=matches!(scene.as_str(),"expanded"|"headings"|"lists");v.reduced=reduced;
            if scene == "search" || scene == "search-empty" {
                v.field.update(cx, |f, cx| f.set_value(if scene == "search" { "emoji" } else { "不存在的关键字" }, w, cx));
            }
            if scene == "deleted" {
                v.delete_current(w, cx);
                v.panel = Panel::Deleted;
            }
if show{v.visible=true;native::show(w,cx);w.focus(&v.focus,cx);} });}).unwrap();
        if let Some((main,_))=&host_owner{main.update(cx,|m,_|{m.notes_window=Some(window);m.notes_view=Some(view.clone());});}
        let first=window.update(cx,|_,w,cx|view.update(cx,|v,cx|if exercise{exercise::begin(v,w,cx)}else{v.current.envelope.note_id.clone()})).unwrap();
        if let Some(output)=capture{std::fs::create_dir_all(&output).unwrap();window.update(cx,|_,w,cx|{native::resize_quiet(w, size(px(width),px(height)),cx);w.refresh();w.spawn(cx,async move|cx|{
            interaction::scene(&view,cx,&scene).await;
            if preferences_exercise { preferences::run(&view,cx,&output).await; }
            if exercise{exercise::complete(&view,cx,&first).await;}
            if layout_exercise { layout::run(&view, cx, &output).await; }
            if interaction_exercise { interaction::run(&view, cx, &output).await; }
            if header_exercise { cx.update(|w,cx| {w.refresh();let _=w.draw(cx);capture_header(&view,w,cx,&output);}).unwrap(); }
            if motion_exercise { motion::run(&view, cx, &output).await; }
            if hold_ms > 0 {
                if header_exercise { for _ in 0..(hold_ms/50) {cx.background_executor().timer(Duration::from_millis(50)).await;cx.update(|w,cx|{w.refresh();let _=w.draw(cx);}).unwrap();} }
                else { cx.background_executor().timer(Duration::from_millis(hold_ms)).await; }
            }
            for _ in 0..5{cx.background_executor().timer(Duration::from_millis(160)).await;let _=cx.update(|w,cx|{w.refresh();let _=w.draw(cx);});}
            let _=cx.update(|w,cx|{let image=w.render_to_image().expect("native Notes raster");assert!(image.width()>=320&&image.height()>=280);image.save(output.join("notes-native.png")).unwrap();let diagnostics=view.read(cx);
                std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"scene":scene,"slashOpen":diagnostics.slash.is_some(),"selectedImage":diagnostics.selected_image().is_some(),"formatAvailability":{"previewImage":diagnostics.format_enabled(FormatAction::PreviewImage),"removeImage":diagnostics.format_enabled(FormatAction::RemoveImage),"exportText":diagnostics.format_enabled(FormatAction::ExportText),"exportMarkdown":diagnostics.format_enabled(FormatAction::ExportMarkdown)},"width":image.width(),"height":image.height(),"quads":w.painted_quads().len(),"geometryLeaves":diagnostics.layout.as_ref().map(|l|l.geometry.len()),"text":diagnostics.current.editor.state.doc.plain(),"mode":"hidden native raster","actualInput":"NOT VERIFIED","scriptExercise":exercise,"formatBar":diagnostics.format_bar,"motionMoving":diagnostics.motion.moving(),"logicalVisible":diagnostics.visible,"native":native::snapshot(w),"query":diagnostics.field.read(cx).value().to_string(),"deletedNotes":diagnostics.all_sessions().filter(|s|s.envelope.deleted_at.is_some()).count(),"tasks":diagnostics.current.editor.state.doc.blocks.iter().filter_map(|b|if let BlockKind::ListItem{style:ListStyle::Task{checked}}=b.kind{Some(checked)}else{None}).collect::<Vec<_>>(),"savedRevision":diagnostics.current.saved_revision,"revision":diagnostics.current.editor.revision,"notes":diagnostics.all_sessions().count()})).unwrap()).unwrap();result.set(true);if !host_exercise{if exercise{view.update(cx,|v,cx|v.settle(Settle::Disable,cx));}else{cx.quit();}}});
            #[cfg(windows)] if host_exercise { if let Some((main,commands))=host_owner{exercise::host_exit(&view,&main,&commands,cx).await;} }
        }).detach();}).unwrap();}
    });
    if exercise && !host_exercise {
        assert!(!final_store.workspace().unwrap().enabled);
    }
    if !show && !ok.get() {
        std::process::exit(1);
    }
}

fn capture_header(
    view: &Entity<NotesWindow>,
    w: &mut Window,
    cx: &mut App,
    output: &std::path::Path,
) {
    #[cfg(windows)]
    let title_down = w
        .dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: point(w.viewport_size().width / 2., px(20.)),
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        )
        .propagate;
    #[cfg(windows)]
    w.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position: point(w.viewport_size().width / 2., px(20.)),
            click_count: 1,
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    #[cfg(not(windows))]
    let title_down = false;
    let v = view.read(cx);
    let bounds = v
        .chrome_bounds
        .borrow()
        .iter()
        .map(|(id, b)| {
            (
                (*id).to_owned(),
                [
                    f32::from(b.origin.x),
                    f32::from(b.origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ],
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let panel = match v.panel {
        Panel::Browse => "browse",
        Panel::Format => "actions",
        _ => "other",
    };
    std::fs::write(output.join("header.json"),serde_json::to_vec_pretty(&serde_json::json!({"bounds":bounds,"titleMouseDownPropagates":title_down,"formatBar":v.format_bar,"panel":panel,"hostAttached":v.main.is_some(),"viewport":[f32::from(w.viewport_size().width),f32::from(w.viewport_size().height)]})).unwrap()).unwrap();
}
