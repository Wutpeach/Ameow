use super::*;
use std::{cell::Cell, path::PathBuf, time::Duration};
async fn frame(cx: &mut AsyncWindowContext) {
    cx.update(|w, cx| {
        w.refresh();
        w.simulate_next_frame(cx);
        let _ = w.draw(cx);
    })
    .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(80))
        .await;
    cx.update(|w, cx| {
        w.refresh();
        w.simulate_next_frame(cx);
        let _ = w.draw(cx);
    })
    .unwrap();
}
#[test]
#[ignore = "Owned Windows GPUI exercise; requires AMEOW_RADIAL_NATIVE_FIXTURE absolute task directory"]
fn radial_native_settings_transactions_and_surfaces() {
    use ameow_next::screen_tools::Preferences;
    use std::os::windows::fs::OpenOptionsExt;
    let root =
        PathBuf::from(std::env::var_os("AMEOW_RADIAL_NATIVE_FIXTURE").expect("task fixture root"));
    assert!(root.is_absolute());
    std::fs::create_dir_all(&root).unwrap();
    let mut initial = Preferences::default();
    initial.extra.insert(
        "future-setting".into(),
        serde_json::json!({
            "preserved":true
        }),
    );
    initial.persist(&root).unwrap();
    let passed = Rc::new(Cell::new(false));
    let finished = passed.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move|cx:&mut App|{
        gpui_component::init(cx);
        crate::tokens::sync_kit_theme(false,cx);
        let mut view=None;
        let save_root=root.clone();
        let saves=Rc::new(Cell::new(0));
        let saved=saves.clone();
        let window=cx.open_window(WindowOptions{
            window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-20000.),px(-20000.)),size(px(390.),px(300.))))),show:false,focus:false,titlebar:None,..Default::default()
        },|w,cx|{
            crate::capture_editor::native::place(w,Bounds::new(point(px(-20000.),px(-20000.)),size(px(390.),px(360.))),cx).unwrap();
            let editor=cx.new(|cx|RadialSettings::new(initial.radial_layout,Language::Chinese,false,move|layout,_|{
                let mut preferences=Preferences::load(&save_root)?;
                preferences.radial_layout=layout;
                preferences.persist(&save_root)?;
                saved.set(saved.get()+1);
                Ok(())
            },cx));
            view=Some(editor.clone());
            cx.new(|cx|gpui_component::Root::new(editor,w,cx))
        }).unwrap();
        let view=view.unwrap();
        window.update(cx,|_,w,cx|{
            w.spawn(cx,async move|cx|{
                cx.background_executor().timer(Duration::from_secs(20)).await;
                let _=cx.update(|_,cx|cx.quit());
            }).detach();
            w.spawn(cx,async move|cx|{
                frame(cx).await;
                cx.update(|w,_|{assert!((w.viewport_size().width.as_f32()-390.).abs()<1.);assert!((w.viewport_size().height.as_f32()-360.).abs()<1.);}).unwrap();
                cx.update(|w,_|w.render_to_image().unwrap().save(root.join("annotation-light-zh.png")).unwrap()).unwrap();
                cx.update(|w,cx|view.update(cx,|v,cx|{
                    let disk=||Preferences::load(&root).unwrap().radial_layout;
                    let default=RadialLayout::default();
                    v.activate(4+RadialItem::Copy.index(),cx);
                    v.key(&KeyDownEvent{keystroke:Keystroke{key:"2".into(),..Default::default()},is_held:false,prefer_character_input:false},w,cx);
                    assert_eq!(disk().0[1],Some(RadialItem::Copy));
                    v.activate(22,cx);
                    assert_eq!(disk().0[1],None);
                    assert_eq!(disk().0[7],Some(RadialItem::Copy));
                    v.activate(15,cx);
                    assert_eq!(disk().0[0],Some(RadialItem::Copy));
                    assert_eq!(disk().0[7],Some(RadialItem::Arrow));
                    v.activate(4+RadialItem::Save.index(),cx);
                    v.activate(15,cx);
                    assert_eq!(disk().0[0],Some(RadialItem::Save));
                    assert_eq!(disk().slot(RadialItem::Copy),None);
                    v.activate(23,cx);
                    assert_eq!(disk().0[0],None);
                    v.activate(2,cx);
                    assert_eq!(disk().0[0],Some(RadialItem::Save));
                    assert!(v.undo.is_none());
                    let before=disk();
                    v.activate(3,cx);
                    assert_eq!(disk(),default);
                    v.activate(2,cx);
                    assert_eq!(disk(),before);
                    let count=saves.get();
                    v.activate(4+RadialItem::Copy.index(),cx);
                    v.key(&KeyDownEvent{
                        keystroke:Keystroke{
                            key:"escape".into(),..Default::default()
                        },is_held:false,prefer_character_input:false
                    },w,cx);
                    assert!(v.selected.is_none());
                    assert_eq!(saves.get(),count);
                    let source=point(px(20.),px(60.));
                    v.begin(RadialItem::Copy,None,source,w,cx);
                    v.move_pointer(&MouseMoveEvent{
                        position:source+point(px(5.),px(0.)),..Default::default()
                    },w,cx);
                    assert!(!v.pointer.unwrap().dragging);
                    assert_eq!(saves.get(),count);
                    v.release(&MouseUpEvent{
                        position:source+point(px(5.),px(0.)),..Default::default()
                    },w,cx);
                    assert_eq!(saves.get(),count);
                    assert_eq!(v.selected,Some(RadialItem::Copy));
                    let target=v.bounds.borrow()[1].center();
                    v.begin(RadialItem::Copy,None,source,w,cx);
                    v.move_pointer(&MouseMoveEvent{
                        position:target,..Default::default()
                    },w,cx);
                    assert!(v.pointer.unwrap().dragging);
                    assert_eq!(saves.get(),count);
                    v.release(&MouseUpEvent{
                        position:target,..Default::default()
                    },w,cx);
                    assert_eq!(disk().0[1],Some(RadialItem::Copy));
                    assert_eq!(saves.get(),count+1);
                    let swap=v.bounds.borrow()[7].center();
                    v.begin(RadialItem::Copy,Some(1),target,w,cx);
                    v.move_pointer(&MouseMoveEvent{
                        position:swap,..Default::default()
                    },w,cx);
                    v.release(&MouseUpEvent{
                        position:swap,..Default::default()
                    },w,cx);
                    assert_eq!(disk().0[7],Some(RadialItem::Copy));
                    assert_eq!(disk().0[1],Some(RadialItem::Arrow));
                    let before=disk();
                    let count=saves.get();
                    v.begin(RadialItem::Copy,Some(7),swap,w,cx);
                    let outside=point(px(-10.),px(-10.));
                    v.move_pointer(&MouseMoveEvent{
                        position:outside,..Default::default()
                    },w,cx);
                    v.release(&MouseUpEvent{
                        position:outside,..Default::default()
                    },w,cx);
                    assert_eq!(disk(),before);
                    assert_eq!(saves.get(),count);
                    let original=std::fs::read(root.join("screen-tools.json")).unwrap();
                    let lock=std::fs::OpenOptions::new().read(true).share_mode(0).open(root.join("screen-tools.json")).unwrap();
                    v.activate(4+RadialItem::SaveAs.index(),cx);
                    v.activate(17,cx);
                    assert!(v.error.is_some());
                    assert_eq!(v.layout,before);
                    assert_eq!(saves.get(),count);
                    drop(lock);
                    assert_eq!(std::fs::read(root.join("screen-tools.json")).unwrap(),original);
                    assert_eq!(Preferences::load(&root).unwrap().extra["future-setting"]["preserved"],true);
                    v.activate(1,cx);
                })).unwrap();
                frame(cx).await;
                cx.update(|w,_|w.render_to_image().unwrap().save(root.join("actions-save-failure-light-zh.png")).unwrap()).unwrap();
                cx.update(|_,cx|{
                    crate::tokens::sync_kit_theme(true,cx);
                    view.update(cx,|v,cx|{
                        v.error=None;
                        v.sync(v.layout,Language::English,true,cx);
                    });
                }).unwrap();
                frame(cx).await;
                cx.update(|w,_|w.render_to_image().unwrap().save(root.join("actions-dark-en.png")).unwrap()).unwrap();
                cx.update(|_,cx|view.update(cx,|v,cx|{
                    for item in RadialItem::ALL {
                        if v.layout.slot(item).is_some(){
                            v.selected=Some(item);
                            v.activate(23,cx);
                        }
                    }                     assert_eq!(Preferences::load(&root).unwrap().radial_layout,RadialLayout([None;
                    8]));
                    assert_eq!(v.layout,RadialLayout([None;
                    8]));
                    v.activate(0,cx);
                })).unwrap();
                frame(cx).await;
                cx.update(|w,_|w.render_to_image().unwrap().save(root.join("empty-dark-en.png")).unwrap()).unwrap();
                cx.update(|_,cx|{
                    std::fs::write(root.join("receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({
                        "nativeGpuiRaster":true,"programmaticProductionCallbacks":true,"realPreferenceFile":true,"actualFileSharingFailure":true,"addReplaceMoveSwapRemove":true,"undoDefaults":true,"sixPixelThreshold":true,"releaseOnlySave":true,"outsideEscapeCancel":true,"emptyLayoutReopened":true,"unknownFieldsPreserved":true,"clipboardTouched":false,"physicalInput":false,"userUX":"NOT VERIFIED","saves":saves.get()
                    })).unwrap()).unwrap();
                    finished.set(true);
                    cx.quit();
                }).unwrap();
            }).detach();
        }).unwrap();
    });
    assert!(
        passed.get(),
        "native radial exercise did not reach its final receipt"
    );
}
