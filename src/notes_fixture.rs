//! Explicit isolated native entry for platform input and raster verification.
use super::*;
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
    let scene = value("--notes-scene").unwrap_or_else(|| "editor".into());
    let night = args.iter().any(|a| a == "--dark");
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
    let ok = std::rc::Rc::new(std::cell::Cell::new(false));
    let result = ok.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move|cx:&mut App|{
        #[cfg(target_os="macos")]cx.set_activation_policy(ActivationPolicy::Accessory);
        gpui_component::init(cx);tokens::sync_kit_theme(night,cx);let workspace=store.workspace().unwrap();let mut editor=None;
        let window=cx.open_window(WindowOptions{window_bounds:Some(WindowBounds::Windowed(Bounds::new(if show{point(px(160.),px(160.))}else{point(px(-20000.),px(-20000.))},size(px(400.),px(440.))))),show:false,focus:false,is_resizable:true,titlebar:Some(TitlebarOptions{title:Some("Ameow · Notes · isolated".into()),..Default::default()}),..Default::default()},|w,cx|{let v=cx.new(|cx|NotesWindow::new(None,store.clone(),workspace,Language::Chinese,night,w,cx));editor=Some(v.clone());cx.new(|cx|gpui_component::Root::new(v,w,cx))}).unwrap();
        let view=editor.unwrap();window.update(cx,|_,w,cx|{view.update(cx,|v,cx|{v.trace=Some(store.root.join("native-events.jsonl"));v.panel=match scene.as_str(){"format"=>Panel::Format,"browse"=>Panel::Browse,_=>Panel::Editor};if show{v.visible=true;native::show(w,cx);w.focus(&v.focus,cx);} });}).unwrap();
        if let Some(output)=capture{std::fs::create_dir_all(&output).unwrap();window.update(cx,|_,w,cx|{w.resize(size(px(400.),px(440.)));w.refresh();w.spawn(cx,async move|cx|{
            for _ in 0..5{cx.background_executor().timer(Duration::from_millis(160)).await;let _=cx.update(|w,cx|{w.refresh();let _=w.draw(cx);});}
            let _=cx.update(|w,cx|{let image=w.render_to_image().expect("native Notes raster");assert!(image.width()>=320&&image.height()>=280);image.save(output.join("notes-native.png")).unwrap();let diagnostics=view.read(cx);
                std::fs::write(output.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({"width":image.width(),"height":image.height(),"quads":w.painted_quads().len(),"geometryLeaves":diagnostics.layout.as_ref().map(|l|l.geometry.len()),"text":diagnostics.current.editor.state.doc.plain(),"mode":"hidden native raster","actualInput":"NOT VERIFIED"})).unwrap()).unwrap();result.set(true);cx.quit();});
        }).detach();}).unwrap();}
    });
    if !show && !ok.get() {
        std::process::exit(1);
    }
}
