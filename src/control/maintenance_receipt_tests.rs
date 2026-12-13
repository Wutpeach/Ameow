use super::*;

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
