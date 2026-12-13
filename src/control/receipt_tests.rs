use super::*;
use super::super::maintenance::{InstallReceipt, read_install, create_install, update_install};
use serde_json::json;
use super::super::maintenance::receipt_tests::{followup_owner, followup_tracked};

fn receipt(id: char, instance: char) -> InstallReceipt {
    InstallReceipt { instance_id: instance.to_string().repeat(32), operation: json!({
        "id":id.to_string().repeat(32),"action":"install","phase":"pending",
        "done":false,"success":null,"error":null,"target_version":"1.2.3"
    }) }
}
fn options(wait: bool) -> Options {
    parse(if wait { vec!["app".into(),"wait".into(),"--timeout".into(),"1".into()] }
        else {vec!["app".into(),"status".into()]}).unwrap()
}
fn greeting(instance: &str) -> Response {
    Response::from_result(&request(Command::Hello {}, None, None).unwrap(), instance,
        Ok(json!({"startup_pending":false,"commands_allowed":true,"app_version":"1.2.3","installed_version":"1.2.3"})))
}
fn status(instance: &str, operation: serde_json::Value) -> Response {
    Response::from_result(&request(Command::AppAction {action:"status".into()}, Some(instance.into()), None).unwrap(),
        instance, Ok(json!({"operation":operation})))
}

#[test]
fn receipt_new_operation_survives_old_wait_and_status() {
    for wait in [false, true] {
        for same_owner in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let old = receipt('a','b');
            let new = receipt('c','d');
            create_install(root.path(), &old).unwrap();
            let result = wait_saved_application_with(&options(wait), root.path(), old.operation["id"].as_str().unwrap(),
                &old.instance_id, |_| {
                    create_install(root.path(), &new).unwrap();
                    Ok(greeting(if same_owner {&old.instance_id} else {&new.instance_id}))
                }, |_, _| Ok(status(&old.instance_id, new.operation.clone())));
            assert_eq!(result.unwrap_err().error.code, "E_OPERATION_CHANGED");
            assert_eq!(read_install(root.path(), new.operation["id"].as_str().unwrap()).unwrap().operation, new.operation);
        }
    }
}

#[test]
fn receipt_terminal_result_survives_old_wait() {
    let root = tempfile::tempdir().unwrap();
    let old = receipt('a','b');
    let mut finished = old.clone();
    finished.operation["done"] = true.into();
    finished.operation["success"] = false.into();
    finished.operation["phase"] = "failed".into();
    finished.operation["error"] = "E_ORIGINAL_FAILURE".into();
    create_install(root.path(), &old).unwrap();
    let (response, code) = wait_saved_application_with(&options(true), root.path(), old.operation["id"].as_str().unwrap(),
        &old.instance_id, |_| {
            update_install(root.path(), &finished).unwrap();
            Ok(greeting(&"d".repeat(32)))
        }, |_, _| panic!("replacement does not query original owner")).map_err(|err|err.error).unwrap();
    assert_eq!(code, 4);
    assert_eq!(response.result.unwrap()["operation"], finished.operation);
}

#[test]
fn receipt_long_errors_remain_readable() {
    for error in ["x".repeat(4300), "猫\n\"\\".repeat(1500)] {
        let root = tempfile::tempdir().unwrap();
        let mut value = receipt('a','b');
        value.operation["done"] = true.into();
        value.operation["success"] = false.into();
        value.operation["error"] = error.into();
        create_install(root.path(), &value).unwrap();
        let loaded = read_install(root.path(), value.operation["id"].as_str().unwrap()).unwrap();
        assert!(!loaded.operation["error"].as_str().unwrap().is_empty());
        assert!(std::fs::metadata(root.path().join("app-install-receipt.json")).unwrap().len() <= 4096);
    }
}

#[test]
fn receipt_replacement_versions_are_confirmed_and_retained_offline() {
    for (app, installed, ready, success) in [
        ("1.2.3", "1.2.3", true, true),
        ("1.2.4", "1.2.3", true, false),
        ("1.2.3", "1.2.4", true, false),
        ("1.2.3", "1.2.3", false, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let old = receipt('a','b');
        create_install(root.path(), &old).unwrap();
        let (_, code) = wait_saved_application_with(&options(false), root.path(), old.operation["id"].as_str().unwrap(),
            &old.instance_id, |_| {
                let mut hello = greeting(&"d".repeat(32));
                let state = hello.result.as_mut().unwrap();
                state["app_version"] = app.into();
                state["installed_version"] = installed.into();
                state["startup_pending"] = (!ready).into();
                Ok(hello)
            }, |_, _| panic!("replacement must not query original owner")).map_err(|err|err.error).unwrap();
        assert_eq!(code,0);
        let saved = read_install(root.path(), old.operation["id"].as_str().unwrap()).unwrap();
        assert_eq!(saved.operation["done"],ready);
        if ready {
            assert_eq!(saved.operation["success"],success);
            let (offline, code) = wait_saved_application_with(&options(true), root.path(), old.operation["id"].as_str().unwrap(),
                &old.instance_id, |_| panic!("completed receipt is offline"), |_, _| panic!("completed receipt is offline"))
                .map_err(|err|err.error).unwrap();
            assert_eq!(code,if success {0} else {4});
            assert_eq!(offline.result.unwrap()["operation"],saved.operation);
        } else {
            assert_eq!(saved.operation,old.operation);
        }
    }
}

#[test]
fn receipt_same_owner_status_does_not_write_and_errors_stay_unconfirmed() {
    let root = tempfile::tempdir().unwrap();
    let old = receipt('a','b');
    create_install(root.path(), &old).unwrap();
    let path = root.path().join("app-install-receipt.json");
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        open.share_mode(1);
    }
    let held = open.open(&path).unwrap();
    for done in [false, true] {
        let mut current = old.operation.clone();
        current["done"] = done.into();
        current["success"] = if done {true.into()} else {serde_json::Value::Null};
        let (reply, _) = wait_saved_application_with(&options(false), root.path(), old.operation["id"].as_str().unwrap(),
            &old.instance_id, |_| Ok(greeting(&old.instance_id)), |_, _| Ok(status(&old.instance_id, current.clone())))
            .map_err(|err|err.error).unwrap();
        assert_eq!(reply.result.unwrap()["operation"],current);
        assert_eq!(read_install(root.path(), old.operation["id"].as_str().unwrap()).unwrap().operation,old.operation);
    }
    drop(held);
    for online in [false, true] {
        let mut opts = options(true);
        if let Action::WaitMaintenance {timeout, ..} = &mut opts.action { *timeout = Some(Duration::ZERO); }
        let error = wait_saved_application_with(&opts, root.path(), old.operation["id"].as_str().unwrap(),
            &old.instance_id, |_| if online {Ok(greeting(&old.instance_id))} else {Err(ControlError::new("E_OFFLINE","synthetic"))},
            |_, _| Err(ControlError::new("E_RPC","synthetic"))).unwrap_err().error;
        assert_eq!(error.code,"E_WAIT_TIMEOUT");
        assert_eq!(read_install(root.path(), old.operation["id"].as_str().unwrap()).unwrap().operation,old.operation);
    }
}

#[test]
fn receipt_updates_are_bound_to_operation_instance_and_terminal_state() {
    let root = tempfile::tempdir().unwrap();
    let old = receipt('a','b');
    create_install(root.path(), &old).unwrap();
    let mut terminal = old.clone();
    terminal.operation["done"] = true.into();
    terminal.operation["success"] = true.into();
    update_install(root.path(), &terminal).unwrap();
    for pending in [false, true] {
        let mut late = old.clone();
        late.operation["done"] = (!pending).into();
        late.operation["success"] = false.into();
        assert_eq!(update_install(root.path(), &late).unwrap().operation,terminal.operation);
        assert_eq!(create_install(root.path(), &late).unwrap().operation,terminal.operation);
    }
    let mut wrong = old.clone();
    wrong.instance_id = "c".repeat(32);
    assert_eq!(update_install(root.path(), &wrong).unwrap_err().code,"E_INSTANCE_CHANGED");
    assert_eq!(create_install(root.path(), &wrong).unwrap_err().code,"E_INSTANCE_CHANGED");
    let new = receipt('d','e');
    create_install(root.path(), &new).unwrap();
    assert_eq!(update_install(root.path(), &old).unwrap_err().code,"E_OPERATION_CHANGED");
    assert_eq!(read_install(root.path(),new.operation["id"].as_str().unwrap()).unwrap().operation,new.operation);
}

#[test]
fn receipt_boundaries_reject_unreadable_records_without_replacing_valid_data() {
    let root = tempfile::tempdir().unwrap();
    let old = receipt('a','b');
    create_install(root.path(), &old).unwrap();
    let path = root.path().join("app-install-receipt.json");
    let baseline = std::fs::read(&path).unwrap();
    for invalid in [json!({"id":"a".repeat(32),"action":"install","done":"false"}),
        json!({"id":"a".repeat(32),"action":"install","done":true}),
        json!({"id":"a".repeat(32),"action":"install","done":false,"target_version":"x".repeat(4100)})] {
        let bad = InstallReceipt {instance_id:old.instance_id.clone(),operation:invalid};
        assert_eq!(update_install(root.path(),&bad).unwrap_err().code,"E_PROTOCOL");
        assert_eq!(std::fs::read(&path).unwrap(),baseline);
    }
    for length in [4096,4097] {
        let mut bytes = baseline.clone();
        bytes.resize(length,b' ');
        std::fs::write(&path,bytes).unwrap();
        let result = read_install(root.path(),old.operation["id"].as_str().unwrap());
        if length == 4096 {assert!(result.is_ok());} else {assert_eq!(result.unwrap_err().code,"E_PROTOCOL");}
    }
    for bytes in [vec![255;10],b"{".to_vec()] {
        std::fs::write(&path,bytes).unwrap();
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap_err().code,"E_PROTOCOL");
    }
    assert_eq!(read_install(root.path(),"invalid").unwrap_err().code,"E_INVALID_ARGUMENT");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap_err().code,"E_OPERATION_NOT_FOUND");
    assert_eq!(update_install(root.path(),&old).unwrap_err().code,"E_OPERATION_NOT_FOUND");
}

fn wait_marker(path: &Path, child: &mut std::process::Child) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !path.exists() {
        assert!(child.try_wait().unwrap().is_none(),"child exited before barrier");
        assert!(Instant::now() < deadline,"child barrier timed out");
        thread::sleep(Duration::from_millis(2));
    }
}

struct ReceiptChild(Option<std::process::Child>);
impl Drop for ReceiptChild {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 { let _ = child.kill(); let _ = child.wait(); }
    }
}

#[test]
fn receipt_lock_child() {
    let Some(root) = std::env::var_os("AMEOW_RECEIPT_LOCK_FIXTURE") else {return;};
    let root = PathBuf::from(root);
    assert_eq!(std::fs::read(root.join("fixture")).unwrap(),b"synthetic receipt only");
    let lock = std::fs::OpenOptions::new().read(true).write(true).open(root.join("app-install-receipt.lock")).unwrap();
    assert!(matches!(lock.try_lock(),Err(std::fs::TryLockError::WouldBlock)));
    std::fs::write(root.join("contended"),[]).unwrap();
    let mode = std::env::var("AMEOW_RECEIPT_LOCK_MODE").unwrap();
    if mode == "create" {
        create_install(&root,&receipt('c','d')).unwrap();
    } else {
        let mut value = receipt('a','b');
        value.operation["done"] = true.into();
        value.operation["success"] = false.into();
        update_install(&root,&value).unwrap();
    }
    std::fs::write(root.join("completed"),[]).unwrap();
}

#[test]
fn receipt_all_writers_obey_the_cross_process_file_lock() {
    for mode in ["create","update"] {
        let root = tempfile::tempdir().unwrap();
        let old = receipt('a','b');
        create_install(root.path(),&old).unwrap();
        std::fs::write(root.path().join("fixture"),b"synthetic receipt only").unwrap();
        let lock = std::fs::OpenOptions::new().read(true).write(true)
            .open(root.path().join("app-install-receipt.lock")).unwrap();
        lock.lock().unwrap();
        let mut command = Process::new(std::env::current_exe().unwrap());
        command.args(["--exact","control::cli::receipt_tests::receipt_lock_child","--nocapture","--test-threads=1"])
            .env("AMEOW_RECEIPT_LOCK_FIXTURE",root.path()).env("AMEOW_RECEIPT_LOCK_MODE",mode)
            .stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = ReceiptChild(Some(command.spawn().unwrap()));
        wait_marker(&root.path().join("contended"),child.0.as_mut().unwrap());
        thread::sleep(Duration::from_millis(150));
        assert!(!root.path().join("completed").exists(),"writer bypassed held file lock");
        assert!(child.0.as_mut().unwrap().try_wait().unwrap().is_none());
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation,old.operation);
        drop(lock);
        wait_marker(&root.path().join("completed"),child.0.as_mut().unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.0.as_mut().unwrap().try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline,"child did not exit");
            thread::sleep(Duration::from_millis(2));
        }
        let output = child.0.take().unwrap().wait_with_output().unwrap();
        assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
        println!("{mode} child blocked under held lock, completed after release; {}",String::from_utf8_lossy(&output.stdout));
        let id = if mode == "create" {"c"} else {"a"}.repeat(32);
        let saved = read_install(root.path(),&id).unwrap();
        assert_eq!(saved.operation["done"],mode == "update");
    }
}

#[test]
fn receipt_new_install_recovers_invalid_legacy_records_without_old_queries_repairing_them() {
    for bytes in [vec![b'x';4300], b"{corrupt legacy receipt".to_vec()] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("app-install-receipt.json");
        std::fs::write(&path,&bytes).unwrap();
        let old = receipt('a','b');
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap_err().code,"E_PROTOCOL");
        assert_eq!(update_install(root.path(),&old).unwrap_err().code,"E_PROTOCOL");
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
        for wait in [false,true] {
            assert_eq!(wait_saved_application_with(&options(wait),root.path(),old.operation["id"].as_str().unwrap(),
                &old.instance_id, |_| panic!("invalid receipt must not contact IPC"), |_, _| panic!("invalid receipt must not contact IPC"))
                .unwrap_err().error.code,"E_PROTOCOL");
            assert_eq!(std::fs::read(&path).unwrap(),bytes);
        }
        let new = receipt('c','d');
        create_install(root.path(),&new).unwrap();
        assert_eq!(read_install(root.path(),new.operation["id"].as_str().unwrap()).unwrap().operation,new.operation);
    }
}

#[test]
fn receipt_exact_serialized_limit_and_overflow_stay_readable() {
    for extra in [0,1] {
        let root = tempfile::tempdir().unwrap();
        let mut value = receipt('a','b');
        value.operation["done"] = true.into();
        value.operation["success"] = false.into();
        value.operation["error"] = "".into();
        let overhead = serde_json::to_vec(&value).unwrap().len();
        value.operation["error"] = "x".repeat(4096-overhead+extra).into();
        create_install(root.path(),&value).unwrap();
        let loaded = read_install(root.path(),value.operation["id"].as_str().unwrap()).unwrap();
        assert_eq!(std::fs::metadata(root.path().join("app-install-receipt.json")).unwrap().len(),4096);
        if extra == 0 {assert_eq!(loaded.operation,value.operation);} else {
            assert!(loaded.operation["error"].as_str().unwrap().ends_with('…'));
        }
    }
}

#[test]
fn receipt_unready_replacement_and_changed_instance_cannot_restore_pending() {
    for changed_instance in [false,true] {
        let root = tempfile::tempdir().unwrap();
        let old = receipt('a','b');
        create_install(root.path(),&old).unwrap();
        let mut terminal = old.clone();
        terminal.operation["done"] = true.into();
        terminal.operation["success"] = false.into();
        if changed_instance { terminal.instance_id = "c".repeat(32); }
        let result = wait_saved_application_with(&options(false),root.path(),old.operation["id"].as_str().unwrap(),
            &old.instance_id, |_| {
                std::fs::write(root.path().join("app-install-receipt.json"),serde_json::to_vec(&terminal).unwrap()).unwrap();
                let mut reply = greeting(&"d".repeat(32));
                reply.result.as_mut().unwrap()["startup_pending"] = true.into();
                Ok(reply)
            },|_, _| panic!("replacement must not query original owner"));
        if changed_instance {assert_eq!(result.unwrap_err().error.code,"E_INSTANCE_CHANGED");} else {
            assert_eq!(result.map_err(|error|error.error).unwrap().0.result.unwrap()["operation"],terminal.operation);
        }
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation,terminal.operation);
    }
}

#[cfg(windows)]
#[test]
fn receipt_real_read_and_atomic_replace_failures_preserve_existing_file() {
    use std::os::windows::fs::OpenOptionsExt;
    for valid in [false,true] {
        let root = tempfile::tempdir().unwrap();
        let old = receipt('a','b');
        create_install(root.path(),&old).unwrap();
        let path = root.path().join("app-install-receipt.json");
        if !valid { std::fs::write(&path,b"{legacy damage").unwrap(); }
        let bytes = std::fs::read(&path).unwrap();
        for sharing in [0,1] {
            let held = std::fs::OpenOptions::new().read(true).share_mode(sharing).open(&path).unwrap();
            assert_eq!(create_install(root.path(),&receipt('c','d')).unwrap_err().code,"E_REQUEST_REJECTED");
            if valid || sharing == 0 {
                let mut update = old.clone();
                update.operation["phase"] = "switching".into();
                assert_eq!(update_install(root.path(),&update).unwrap_err().code,"E_REQUEST_REJECTED");
            }
            drop(held);
            assert_eq!(std::fs::read(&path).unwrap(),bytes);
            assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),2);
        }
    }
}

#[test]
fn receipt_followup_rejected_install_preserves_the_accepted_operation() {
    let root = tempfile::tempdir().unwrap();
    let (mut owner,updates,old,queue) = followup_owner(root.path());
    let path = root.path().join("app-install-receipt.json");
    let original = std::fs::read(&path).unwrap();
    let error = owner.app_action(&queue,"install",true).unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(),original,"rejected B replaced accepted A");
    assert_eq!(error.code,"E_APP_UPDATE_BUSY");
    updates.set_tracked_for_receipt_test(followup_tracked(true));
    let current = owner.app_action(&queue,"status",true).unwrap();
    assert_eq!(current["operation"]["id"],old.operation["id"]);
    assert_eq!(current["operation"]["done"],true);
    let (offline,code) = wait_saved_application_with(&options(true),root.path(),old.operation["id"].as_str().unwrap(),
        &old.instance_id, |_| panic!("completed result is offline"),|_, _| panic!("completed result is offline"))
        .map_err(|error|error.error).unwrap();
    assert_eq!(code,4);
    assert_eq!(offline.result.unwrap()["operation"]["error"],"E_INSTALL_FAILED");
}

#[test]
fn receipt_followup_unrelated_actions_do_not_replace_installation_results() {
    for wait in [false,true] {
        for finished in [false,true] {
            for (action,same_id) in ["save","check","download","quit","restart"].into_iter()
                .flat_map(|action| [(action,false),(action,true)]) {
                let root = tempfile::tempdir().unwrap();
                let old = receipt('a','b');
                create_install(root.path(),&old).unwrap();
                let mut expected = old.clone();
                if finished {
                    expected.operation["done"] = true.into();
                    expected.operation["success"] = false.into();
                    expected.operation["error"] = "E_INSTALL_FAILED".into();
                }
                let mut opts = options(wait);
                if let Action::WaitMaintenance {timeout,..} = &mut opts.action { *timeout=Some(Duration::ZERO); }
                let result = wait_saved_application_with(&opts,root.path(),old.operation["id"].as_str().unwrap(),&old.instance_id,
                    |_| Ok(greeting(&old.instance_id)),|_, _| {
                        if finished {update_install(root.path(),&expected).unwrap();}
                        Ok(status(&old.instance_id,json!({"id":if same_id {old.operation["id"].clone()} else {json!("other-operation")},
                            "action":action,"done":true,"success":true})))
                    });
                if wait && !finished {assert_eq!(result.unwrap_err().error.code,"E_WAIT_TIMEOUT","{action}");} else {
                    let (reply,code) = result.map_err(|error|error.error).unwrap();
                    assert_eq!(code,if wait {4} else {0},"{action}");
                    assert_eq!(reply.result.unwrap()["operation"],expected.operation,"{action}");
                }
                assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation,expected.operation);
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn receipt_followup_cli_surfaces_real_maintenance_receipt_failure() {
    use std::os::windows::fs::OpenOptionsExt;
    for (wait,success) in [(false,false),(false,true),(true,false),(true,true)] {
        let root = tempfile::tempdir().unwrap();
        let (mut owner,updates,old,queue) = followup_owner(root.path());
        let mut finished = followup_tracked(true);
        finished.success=Some(success);
        if success {finished.phase="completed".into();finished.error=None;}
        updates.set_tracked_for_receipt_test(finished);
        let path = root.path().join("app-install-receipt.json");
        let original = std::fs::read(&path).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        let result = wait_saved_application_with(&options(wait),root.path(),old.operation["id"].as_str().unwrap(),&old.instance_id,
            |_| Ok(greeting(&old.instance_id)),|_, _| {
                let state = owner.app_action(&queue,"status",true).unwrap();
                assert_eq!(state["operation"]["done"],true);
                assert_eq!(state["receipt_error"]["code"],"E_REQUEST_REJECTED");
                Ok(Response::from_result(&request(Command::AppAction {action:"status".into()},Some(old.instance_id.clone()),None).unwrap(),
                    &old.instance_id,Ok(state)))
            });
        let error = result.unwrap_err().error;
        assert_eq!(error.code,"E_OPERATION_UNCONFIRMED");
        assert!(error.message.contains("E_REQUEST_REJECTED"));
        assert_eq!(std::fs::read(&path).unwrap(),original);
        drop(held);
        let retained = owner.app_action(&queue,"status",true).unwrap();
        assert!(retained["receipt_error"].is_null());
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation["done"],true);
    }
}

#[test]
fn receipt_followup_receipt_reread_decides_changed_install_and_stale_errors() {
    for wait in [false,true] {
        for persisted in [false,true] {
            let root = tempfile::tempdir().unwrap();
            let old = receipt('a','b');
            create_install(root.path(),&old).unwrap();
            let mut finished = old.clone();
            finished.operation["done"]=true.into();finished.operation["success"]=false.into();
            finished.operation["error"]="E_RETAINED_FAILURE".into();
            let mut opts = options(wait);
            if let Action::WaitMaintenance {timeout,..} = &mut opts.action { *timeout=Some(Duration::ZERO); }
            let result = wait_saved_application_with(&opts,root.path(),old.operation["id"].as_str().unwrap(),&old.instance_id,
                |_| Ok(greeting(&old.instance_id)),|_, _| {
                    if persisted {update_install(root.path(),&finished).unwrap();}
                    let mut reply = status(&old.instance_id,if persisted {old.operation.clone()} else {receipt('c','b').operation});
                    reply.result.as_mut().unwrap()["receipt_error"] = json!({"code":"E_STALE_FAILURE","message":"earlier response"});
                    Ok(reply)
                });
            if wait && !persisted {assert_eq!(result.unwrap_err().error.code,"E_WAIT_TIMEOUT");} else {
                let (reply,code) = result.map_err(|error|error.error).unwrap();
                assert_eq!(code,if wait {4} else {0});
                assert_eq!(reply.result.unwrap()["operation"],if persisted {finished.operation} else {old.operation});
            }
        }
    }
}
