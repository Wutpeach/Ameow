use super::*;

pub(crate) fn followup_tracked(done: bool) -> crate::app_update::service::TrackedOperation {
    crate::app_update::service::TrackedOperation {
        id:"1".into(),action:"install".into(),phase:if done {"failed"} else {"pending"}.into(),
        done,success:done.then_some(false),error:done.then(|| "E_INSTALL_FAILED".into()),target_version:Some("1.2.3".into()),
    }
}

pub(crate) fn followup_owner(root: &Path) -> (Maintenance, Handle, InstallReceipt, DownloadCoordinator) {
    let queue = DownloadCoordinator::update_test_queue(root);
    let updates = Handle::default();
    updates.set_tracked_for_receipt_test(followup_tracked(false));
    let original = InstallReceipt {instance_id:"b".repeat(32),operation:json!({
        "id":"a".repeat(32),"tracked_id":"1","action":"install","done":false,"success":null,"target_version":"1.2.3"
    })};
    create_install(root,&original).unwrap();
    let mut owner = Maintenance::new(root);
    owner.configure_identity(&original.instance_id);
    owner.updates = Some(updates.clone());
    owner.install_receipt = Some(original.clone());
    (owner,updates,original,queue)
}

#[test]
fn receipt_maintenance_late_status_preserves_new_operations_and_completed_results() {
    for newer in [false,true] {
        let root = tempfile::tempdir().unwrap();
        let original = InstallReceipt {instance_id:"b".repeat(32),operation:json!({
            "id":"a".repeat(32),"tracked_id":"1","action":"install","done":false,"success":null,"target_version":"1.2.3"
        })};
        create_install(root.path(),&original).unwrap();
        let mut maintenance = Maintenance::new(root.path());
        maintenance.install_receipt = Some(original.clone());
        let mut authoritative = original.clone();
        if newer {
            authoritative.operation["id"] = "c".repeat(32).into();
            authoritative.instance_id = "d".repeat(32);
            create_install(root.path(),&authoritative).unwrap();
        } else {
            authoritative.operation["done"] = true.into();
            authoritative.operation["success"] = false.into();
            authoritative.operation["error"] = "E_ALREADY_FAILED".into();
            update_install(root.path(),&authoritative).unwrap();
        }
        for done in [false,true] {
            let mut stale = original.operation.clone();
            stale["id"] = "1".into();
            stale["done"] = done.into();
            stale["success"] = if done {true.into()} else {Value::Null};
            let mut result = json!({"operation":stale});
            maintenance.retain_install_status(&mut result);
            if newer {
                assert_eq!(result["receipt_error"]["code"],"E_OPERATION_CHANGED");
            } else {
                assert_eq!(result["operation"],authoritative.operation);
            }
            assert_eq!(read_install(root.path(),authoritative.operation["id"].as_str().unwrap()).unwrap().operation,authoritative.operation);
        }
    }
}

#[test]
fn receipt_maintenance_rejected_request_is_retained_without_installing() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut maintenance = Maintenance::new(root.path());
    maintenance.configure_identity(&"b".repeat(32));
    maintenance.updates = Some(Handle::default());
    assert_eq!(maintenance.app_action(&queue,"install",true).unwrap_err().code,"E_REQUEST_REJECTED");
    let receipt = load_install(root.path()).unwrap();
    assert_eq!(receipt.operation["done"],true);
    assert_eq!(receipt.operation["success"],false);
    assert_eq!(receipt.operation["error"],"E_APP_UPDATE_OWNER_UNAVAILABLE");
}

#[test]
fn receipt_followup_terminal_is_retained_before_another_tracked_request() {
    let root = tempfile::tempdir().unwrap();
    let (mut owner,updates,old,queue) = followup_owner(root.path());
    updates.set_tracked_for_receipt_test(followup_tracked(true));
    assert!(owner.app_action(&queue,"check",true).is_err());
    let saved = read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap();
    assert_eq!(saved.operation["done"],true,"next tracked request left A only in memory");
    assert_eq!(saved.operation["error"],"E_INSTALL_FAILED");
    let mut next = followup_tracked(false);
    next.id="2".into();next.action="check".into();
    updates.set_tracked_for_receipt_test(next);
    assert_eq!(owner.app_action(&queue,"status",true).unwrap()["operation"]["action"],"check");
    assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation,saved.operation);
}

#[cfg(windows)]
#[test]
fn receipt_followup_next_request_cannot_discard_a_terminal_that_failed_to_persist() {
    use std::os::windows::fs::OpenOptionsExt;
    for action in ["check","download","install","quit","restart"] {
        let root = tempfile::tempdir().unwrap();
        let (mut owner,updates,old,queue) = followup_owner(root.path());
        updates.set_tracked_for_receipt_test(followup_tracked(true));
        let path=root.path().join("app-install-receipt.json");
        let bytes=std::fs::read(&path).unwrap();
        let held=std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        assert_eq!(owner.app_action(&queue,action,true).unwrap_err().code,"E_OPERATION_UNCONFIRMED","{action}");
        assert_eq!(std::fs::read(&path).unwrap(),bytes,"{action}");
        let tracked=updates.tracked().unwrap();
        assert_eq!(tracked.id,"1");assert!(tracked.done);assert_eq!(tracked.success,Some(false));
        drop(held);
        owner.retain_install_before_action().unwrap();
        assert_eq!(read_install(root.path(),old.operation["id"].as_str().unwrap()).unwrap().operation["done"],true);
    }
}

#[test]
fn receipt_followup_pending_install_blocks_other_tracked_and_lifecycle_actions_without_writes() {
    for action in ["check","download","install","quit","restart"] {
        let root = tempfile::tempdir().unwrap();
        let (mut owner,updates,_,queue) = followup_owner(root.path());
        let path=root.path().join("app-install-receipt.json");
        let bytes=std::fs::read(&path).unwrap();
        assert_eq!(owner.app_action(&queue,action,true).unwrap_err().code,"E_APP_UPDATE_BUSY","{action}");
        assert_eq!(std::fs::read(&path).unwrap(),bytes,"{action}");
        assert!(!updates.tracked().unwrap().done);
    }
}

#[test]
fn receipt_followup_rejected_replacement_retires_the_previous_local_binding() {
    let root = tempfile::tempdir().unwrap();
    let (mut owner,updates,old,queue) = followup_owner(root.path());
    updates.set_tracked_for_receipt_test(followup_tracked(true));
    assert_eq!(owner.app_action(&queue,"install",true).unwrap_err().code,"E_REQUEST_REJECTED");
    let replacement = load_install(root.path()).unwrap();
    assert_ne!(replacement.operation["id"],old.operation["id"]);
    assert_eq!(replacement.operation["done"],true);
    assert_eq!(replacement.operation["error"],"E_APP_UPDATE_OWNER_UNAVAILABLE");
    let bytes = std::fs::read(root.path().join("app-install-receipt.json")).unwrap();
    assert_eq!(updates.tracked().unwrap().id,"1");
    assert_eq!(owner.app_action(&queue,"check",true).unwrap_err().code,"E_REQUEST_REJECTED",
        "retired A must not report an unconfirmed write over B");
    let status = owner.app_action(&queue,"status",true).unwrap();
    assert_eq!(status["operation"], replacement.operation);
    assert_eq!(std::fs::read(root.path().join("app-install-receipt.json")).unwrap(),bytes);
    assert_eq!(owner.app_action(&queue,"install",true).unwrap_err().code,"E_REQUEST_REJECTED");
    let next = load_install(root.path()).unwrap();
    assert_ne!(next.operation["id"],replacement.operation["id"]);
    assert_eq!(next.operation["error"],"E_APP_UPDATE_OWNER_UNAVAILABLE");
}

#[cfg(windows)]
#[test]
fn receipt_followup_failed_replacement_write_keeps_the_previous_local_binding() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().unwrap();
    let (mut owner,updates,old,queue) = followup_owner(root.path());
    updates.set_tracked_for_receipt_test(followup_tracked(true));
    owner.retain_install_before_action().unwrap();
    let path=root.path().join("app-install-receipt.json");
    let bytes=std::fs::read(&path).unwrap();
    let held=std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
    assert_eq!(owner.app_action(&queue,"install",true).unwrap_err().code,"E_REQUEST_REJECTED");
    assert_eq!(std::fs::read(&path).unwrap(),bytes);
    assert_eq!(owner.install_receipt.as_ref().unwrap().operation["id"],old.operation["id"]);
    let current=owner.app_action(&queue,"status",true).unwrap();
    assert_eq!(current["operation"]["id"],old.operation["id"]);
    assert!(current["receipt_error"].is_null());
    drop(held);
    assert_eq!(owner.app_action(&queue,"check",true).unwrap_err().code,"E_REQUEST_REJECTED");
    assert_eq!(std::fs::read(&path).unwrap(),bytes);
}
