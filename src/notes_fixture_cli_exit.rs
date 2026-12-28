//! Finite native exit-chain fixture. A real observer waits for this owned process.
use super::*;
use ameow_next::control::lifecycle::{ExitReady, Lifecycle};
use ameow_next::download::queue::DownloadCoordinator;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
struct Blank;
impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
fn write(path: &std::path::Path, name: &str, value: &serde_json::Value) {
    std::fs::create_dir_all(path).unwrap();
    std::fs::write(path.join(name), serde_json::to_vec_pretty(value).unwrap()).unwrap();
}
pub(super) fn run(store: Store, output: PathBuf, case: String) {
    let expected_blocked = matches!(
        case.as_str(),
        "wrong-id" | "cancelled" | "denied" | "pending" | "unsafe-view"
    );
    let cleanup = Rc::new(Cell::new(false));
    let final_cleanup = cleanup.clone();
    let stage = Rc::new(RefCell::new(serde_json::json!({"phase":"starting"})));
    let quit_stage = stage.clone();
    gpui_platform::application().with_assets(crate::Assets).run(move|cx|{
        gpui_component::init(cx);
        let quit_output=output.clone();let quit_cleanup=cleanup.clone();
        cx.on_app_quit(move |_|{
            write(&quit_output,"app-quit.json",&serde_json::json!({"platformOnAppQuit":true,"watchdogCleanup":quit_cleanup.get(),"stage":*quit_stage.borrow()}));
            async {}
        }).detach();
        let owner=Rc::new(RefCell::new(None));
        let built_owner=owner.clone();let window_store=store.clone();
        let opening=cx.open_window(WindowOptions{show:false,focus:false,window_bounds:Some(WindowBounds::Windowed(Bounds::new(point(px(-20000.),px(-20000.)),size(px(400.),px(440.))))),..Default::default()},move |w,cx|{
            let mut options=crate::Options::from_args();options.fixture=true;options.preview=false;options.preview_session=None;
            let main=cx.new(|cx|Prototype::new(options,w,cx));
            let(ui,commands,replies)=crate::download_ui::DownloadUi::notes_control_transport();
            main.update(cx,|m,_|{m.notes_hidden_fixture=true;m.notes_enabled=true;m.notes_store=Some(window_store);m.downloads=Some(ui);});
            *built_owner.borrow_mut()=Some((main,commands,replies));cx.new(|_|Blank)
        });
        cx.spawn(async move |cx| {
        let host=opening.await.expect("open Notes CLI exit host");
        cx.update(|cx| {
        let(main,commands,replies)=owner.borrow_mut().take().unwrap();
        host.update(cx,|_,w,cx|{w.spawn(cx,async move|cx|{
            if case.starts_with("hotkey-"){
                if case.contains("saving") {
                    cx.update(|_,cx|main.update(cx,|m,cx|m.summon_notes(false,cx))).unwrap();
                    super::opened(&main, cx).await;
                }
                let mut result=cx.update(|w,cx|crate::settings_window::notes_fixture_draft_during_quit(main.clone(),&case,w,cx)).unwrap();
                let mut saves=0;let mut stops=0;
                for command in commands.try_iter(){match command{ameow_next::download::queue::QueueCommand::SaveSettings(_)=>saves+=1,ameow_next::download::queue::QueueCommand::Stop=>stops+=1,_=>panic!("unexpected settings command")}}
                result["saveMessages"]=serde_json::json!(saves);result["stopMessages"]=serde_json::json!(stops);
                let pass=result["expectedRegistrations"]==true && saves==0;
                write(&output,"hotkey-receipt.json",&result);cleanup.set(!pass);*stage.borrow_mut()=result;
                cx.update(|_,cx|cx.quit()).unwrap();return;
            }
            let dirty=case!="empty";
            if dirty{cx.update(|_,cx|main.update(cx,|m,cx|m.summon_notes(false,cx))).unwrap();
                super::opened(&main, cx).await;
                cx.update(|_,cx|{let (handle,v)={let m=main.read(cx);(m.notes_window.unwrap(),m.notes_view.clone().unwrap())};handle.update(cx,|_,w,cx|v.update(cx,|v,cx|v.replace_text_in_range(None,"CLI final latest 中文🙂",w,cx))).unwrap();}).unwrap();}
            let gate=cx.update(|_,cx|main.read(cx).downloads.as_ref().unwrap().exit_permit.clone()).unwrap();
            let qroot=store.root.parent().unwrap().join("control-final");std::fs::create_dir_all(qroot.join("output")).unwrap();
            let queue=DownloadCoordinator::notes_fixture_queue(&qroot);
            let mut lifecycle=Lifecycle::notes_fixture(&qroot,gate.clone());
            let operation=lifecycle.request("quit",true,&queue).unwrap();assert!(!lifecycle.poll(&queue));
            cx.update(|_,cx|main.update(cx,|m,cx|m.poll_notes_exit(cx))).unwrap();
            for _ in 0..50{cx.background_executor().timer(Duration::from_millis(50)).await;
                if gate.current().is_some_and(|r|r.status==ExitStatus::Granted){break;}}
            let granted=gate.current().unwrap();assert_eq!(granted.status,ExitStatus::Granted);
            cx.update(|_,cx|{let m=main.read(cx);if let Some(v)=&m.notes_view{let v=v.read(cx);assert!(!v.current.dirty());assert!(v.current.editor.is_locked());assert_eq!(v.store.read(&v.current.envelope.note_id).unwrap().snapshot,v.current.snapshot().unwrap().snapshot);}}).unwrap();
            assert!(!lifecycle.poll(&queue)); // Real observer handshakes and the real lifecycle arms Stop.
            assert!(queue.snapshot().stopping);assert!(!queue.snapshot().stopped);
            queue.notes_fixture_stop_ack();assert!(lifecycle.poll(&queue));
            let mut ready:ExitReady=lifecycle.exit_ready().unwrap();assert_eq!(ready.notes_request,Some(granted));
            let armed=ameow_next::control::lifecycle::read_receipt(&qroot,operation["id"].as_str().unwrap()).unwrap();assert_eq!(armed.phase,"armed");
            assert!(commands.try_recv().is_err(),"CLI owner stops the queue, not a second GUI Stop");
            match case.as_str() {
                "wrong-id" => {ready.notes_request.as_mut().unwrap().id += 1;},
                "cancelled" => gate.cancel(granted.id),
                "denied"|"pending" => {gate.cancel(granted.id);let next=gate.request(ExitKind::Control);if case=="denied"{assert!(gate.reject(next.id));}},
                "unsafe-view" => {cx.update(|_,cx|{let v=main.read(cx).notes_view.clone().unwrap();v.update(cx,|v,_|v.current.editor.set_locked(false));}).unwrap();},
                _=>{},
            }
            *stage.borrow_mut()=serde_json::json!({"phase":"beforeFinalHostPoll","case":case,"permit":granted.id,"dirtyViewSaved":dirty,"observerArmed":true,"queueStopped":true,"expectedBlocked":expected_blocked,"operation":operation["id"]});
            replies.send(crate::download_ui::UiReply::ControlExitReady(ready)).unwrap();
            cx.update(|w,cx|main.update(cx,|m,cx|{m.downloads.as_mut().unwrap().notes_fixture_stopped();m.poll_downloads(w,cx);})).unwrap();
            cx.background_executor().timer(Duration::from_millis(600)).await;
            // Reaching this branch means the platform quit request was never delivered.
            cleanup.set(true);write(&output,if expected_blocked{"rejected-ready.json"}else{"stalled.json"},&serde_json::json!({"hostStillAliveAfterFinalAck":true,"expectedBlocked":expected_blocked,"case":case,"granted":granted.id,"lifecycle":lifecycle.snapshot(true)}));
            cx.update(|_,cx|cx.quit()).unwrap();
        }).detach();}).unwrap();
        });
        }).detach();
    });
    if final_cleanup.get() != expected_blocked {
        std::process::exit(1);
    }
}
