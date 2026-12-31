use super::*;

#[cfg(all(feature = "dev-tools", windows))]
pub(crate) fn retry_inspection_cleanup_for_test(queue: &DownloadCoordinator, job: u64) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let mut server = Server::start(&path).unwrap();
    let instance = server.instance_id.clone();
    let client = std::thread::spawn(move || {
        let task_id = format!("{instance}:{job}");
        let show = rpc(&path, &request(&instance, "cleanup_show_01", Command::Show { task_id: task_id.clone() }))?;
        assert!(show.ok, "{show:?}");
        let result = show.result.unwrap();
        assert_eq!(result["inspect_only"], true);
        assert_eq!(result["phase"], "Held");
        let token = serde_json::from_value(result["cleanup_token"].clone()).expect("live Held inspection cleanup token from Show");
        rpc(&path, &request(&instance, "cleanup_retry_01", Command::RetryCleanup { task_id, token }))
    });
    let until = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() && Instant::now() < until { server.poll(queue, false, false); std::thread::sleep(Duration::from_millis(5)); }
    let reply = client.join().unwrap().unwrap();
    assert!(reply.ok, "{reply:?}");
    let result = reply.result.unwrap();
    assert_eq!(result["cleanup_retry"], true);
    assert_eq!(result["job_id"], job);
}

fn isolated_server() -> Server {
    let (_, receiver) = mpsc::sync_channel(1);
    Server {
        queries:vec![],
        instance_id: "instance_current".into(),
        receiver,
        cache: HashMap::new(),
        stop: Arc::new(AtomicBool::new(false)),
        worker: None,
        maintenance: maintenance::Maintenance::new(Path::new(".")),
    }
}

fn request(instance: &str, id: &str, command: Command) -> Request {
    Request {
        protocol_version: PROTOCOL_VERSION,
        request_id: id.into(),
        instance_id: Some(instance.into()),
        command,
    }
}

fn submit() -> Command {
    Command::Submit {
        work_binding: None,
        exact_short_edge:None,
        clip: None,
        url: "https://youtu.be/jNQXAC9IVRw".into(),
        quality: None,
        output_dir: None,
    }
}
#[test]
fn current_page_readiness_is_instance_read_only_and_missing_component_is_not_ready(){
    let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());let mut server=isolated_server();
    let before=queue.snapshot();let reply=server.handle(&request("instance_current","page_ready_01",Command::CurrentPageReady{}),&queue,true).0;
    assert!(reply.ok);assert_eq!(reply.result.unwrap()["ready"],false);assert!(server.cache.is_empty());assert_eq!(queue.snapshot().jobs.len(),before.jobs.len());
    assert!(!Command::CurrentPageReady{}.mutation());
}
#[test]fn quality_options_rpc_is_read_only_and_keeps_default_on_unavailable_runtime(){
    let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());let mut server=Server::start(root.path()).unwrap();
    server.poll(&queue,true,false);
    let before=queue.snapshot();let path=root.path().to_path_buf();let instance=server.instance_id.clone();
    let client=std::thread::spawn(move||rpc(&path,&request(&instance,"quality_read_01",Command::QualityOptions{url:"https://youtu.be/jNQXAC9IVRw".into(),capture:None,cache_context:None})));
    let deadline=Instant::now()+Duration::from_secs(5);
    while !client.is_finished() && Instant::now()<deadline{server.poll(&queue,true,false);std::thread::sleep(Duration::from_millis(5));}
    let reply=client.join().unwrap().unwrap();assert!(reply.ok);let result=reply.result.unwrap();assert_eq!(result["reason"],"failed");assert_eq!(result["levels"],json!([]));assert_eq!(result["default_quality"],json!(before.settings.quality));
    server.poll(&queue,true,false);assert!(server.cache.is_empty());assert!(queue.snapshot().jobs.is_empty());assert_eq!(queue.snapshot().revision,before.revision);
    assert!(!Command::QualityOptions{url:String::new(),capture:None,cache_context:None}.mutation());
}
#[cfg(all(feature="dev-tools",debug_assertions))]
#[test]
#[ignore="requires explicit verified offline component; real Control transport, no network"]
fn phase5_real_control_queries_share_one_offline_parse_without_busy_or_tasks(){
    use crate::download::current_page::{CaptureWire,WorkSite};
    let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());
    queue.provision_local_extractor(Path::new(&std::env::var_os("AMEOW_TEST_EXTRACTOR").unwrap()),&std::env::var("AMEOW_TEST_EXTRACTOR_SHA256").unwrap()).unwrap();
    let mut server=Server::start(root.path()).unwrap();let before=queue.snapshot();
    let clients:Vec<_>=(0..4).map(|index|{let path=root.path().to_path_buf();let instance=server.instance_id.clone();std::thread::spawn(move||{
        let url="https://www.douyin.com/video/7000000000000000001".to_owned();
        let capture=CaptureWire{site:WorkSite::Douyin,work_id:"7000000000000000001".into(),tab_id:1,document_id:"document-1".into(),page_epoch:1,url:url.clone(),document_url:url.clone(),body:json!({"aweme_detail":{"aweme_id":"7000000000000000001","video":{"width":1920,"height":1080,"play_addr":{"url_list":["https://example.com/synthetic.mp4"]}}}}).to_string()};
        rpc(&path,&request(&instance,&format!("phase5_read_{index:02}"),Command::QualityOptions{url,capture:Some(capture),cache_context:Some("a".repeat(64))}))
    })}).collect();
    let until=Instant::now()+Duration::from_secs(15);
    while clients.iter().any(|client|!client.is_finished()) && Instant::now()<until{server.poll(&queue,true,false);std::thread::sleep(Duration::from_millis(5));}
    assert!(clients.iter().all(|client|client.is_finished()));
    for client in clients{let result=client.join().unwrap().unwrap();assert!(result.ok);assert_eq!(result.result.unwrap()["levels"][0]["short_edge"],1080);}
    server.poll(&queue,true,false);assert!(server.cache.is_empty());assert!(queue.snapshot().jobs.is_empty());assert_eq!(queue.snapshot().revision,before.revision);assert_eq!(queue.quality_parse_count(),1);
    println!("phase5 real Control: four query responses, one offline parser invocation, zero queued tasks");
}
#[test]
fn canonical_appearance_and_explicit_legacy_tray_writes_share_one_saved_choice() {
    use crate::cat_appearance::CatAppearance;
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    server.attach_native_preferences(native_preferences::Handle::new(|request| { request.process(|_| Ok(())); Ok(()) }));
    for (id, key, value, expected) in [
        ("appearance_soot_01", "cat_appearance", "soot", CatAppearance::Soot),
        ("appearance_theme01", "theme", "dark", CatAppearance::Soot),
        // Even the same legacy fallback is an explicit choice at the CLI key boundary.
        ("appearance_tray_01", "tray_icon", "follow_appearance", CatAppearance::Classic),
        ("appearance_tray_02", "tray_icon", "ameow_blue", CatAppearance::AmeowBlue),
        ("appearance_ginger01", "cat_appearance", "ginger", CatAppearance::Ginger),
    ] {
        let reply = server.handle(&request("instance_current", id, Command::SetPreference { key: key.into(), value: json!(value) }), &queue, true).0;
        assert!(reply.ok, "{reply:?}");
        assert_eq!(queue.snapshot().settings.appearance(), expected);
        let saved: Value = serde_json::from_slice(&std::fs::read(root.path().join("defaults.json")).unwrap()).unwrap();
        assert_eq!(saved["cat_appearance"], json!(expected));
        assert_eq!(saved["tray_icon"], json!(expected.tray_icon()));
    }
}
#[test]
fn preference_writes_persist_replay_and_keep_previous_value_on_rejection() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    server.attach_native_preferences(native_preferences::Handle::new(|request| { request.process(|_| Ok(())); Ok(()) }));
    let req = request("instance_current", "settings_save_01", Command::SetPreference { key: "quality".into(), value: json!("saver") });
    let first = server.handle(&req, &queue, true).0;
    assert!(first.ok, "{first:?}");
    assert_eq!(first.result.as_ref().unwrap()["saved"], true);
    let saved = std::fs::read(root.path().join("defaults.json")).unwrap();
    let decoded: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(decoded["quality"], "Saver");
    assert_eq!(queue.snapshot().settings.quality, Quality::Saver);
    assert_eq!(server.handle(&req, &queue, true).0.result, first.result);
    for (id, key, value, code) in [
        ("settings_save_02", "output_dir", json!(root.path().join("missing")), "E_REQUEST_REJECTED"),
        ("settings_save_03", "quality", json!("unbounded"), "E_INVALID_REQUEST"),
        ("settings_save_04", "unknown", json!(true), "E_INVALID_REQUEST"),
        ("settings_save_05", "login_startup", json!(true), "E_ACCESS_DENIED"),
    ] {
        let rejected = request("instance_current", id, Command::SetPreference { key:key.into(), value });
        assert_eq!(error(server.handle(&rejected, &queue, true).0), code);
        assert_eq!(std::fs::read(root.path().join("defaults.json")).unwrap(), saved);
    }
    let blocked = request("instance_current", "settings_save_06", Command::SetPreference { key: "quality".into(), value: json!("highest") });
    assert_eq!(error(server.handle(&blocked, &queue, false).0), "E_APP_UPDATE_BUSY");
    assert_eq!(std::fs::read(root.path().join("defaults.json")).unwrap(), saved);
}
#[test]
fn encoding_preference_uses_native_settings_ack_and_rejects_unknown_encoder() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    server.attach_native_preferences(native_preferences::Handle::new(|request| { request.process(|_| Ok(())); Ok(()) }));
    for (id, value) in [("encoding_cpu", "cpu"), ("encoding_gpu", "hardware"), ("encoding_auto", "auto")] {
        let req = request("instance_current", id, Command::SetPreference { key: "encoding".into(), value: json!(value) });
        let reply = server.handle(&req, &queue, true).0;
        assert!(reply.ok, "{reply:?}");
        let saved: Value = serde_json::from_slice(&std::fs::read(root.path().join("defaults.json")).unwrap()).unwrap();
        assert_eq!(saved["encoding"], value);
    }
    let bytes = std::fs::read(root.path().join("defaults.json")).unwrap();
    let bad = request("instance_current", "encoding_bad", Command::SetPreference { key: "encoding".into(), value: json!("cuda") });
    assert_eq!(error(server.handle(&bad, &queue, true).0), "E_INVALID_REQUEST");
    assert_eq!(std::fs::read(root.path().join("defaults.json")).unwrap(), bytes);
}
#[test]
fn download_preferences_use_the_saved_owner_and_reject_invalid_partial_edits() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    server.attach_native_preferences(native_preferences::Handle::new(|request| { request.process(|_| Ok(())); Ok(()) }));
    for (id, key, value) in [
        ("network_concurrent", "concurrent_downloads", json!(2)),
        ("network_connections", "connections_per_task", json!(8)),
        ("network_rate", "bandwidth_limit_bytes_per_second", json!(1_000_000)),
    ] {
        let request = request("instance_current", id, Command::SetPreference { key: key.into(), value });
        let reply = server.handle(&request, &queue, true).0;
        assert!(reply.ok, "{reply:?}");
    }
    let expected = json!({"concurrent_downloads":2,"connections_per_task":8,"bandwidth_limit_bytes_per_second":1_000_000});
    let read = request("instance_current", "network_read", Command::Settings {});
    assert_eq!(server.handle(&read, &queue, true).0.result.unwrap()["download"], expected);
    let path = root.path().join("defaults.json");
    assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap()["download"], expected);
    let before = std::fs::read(&path).unwrap();
    for (id, key, value) in [
        ("network_bad_concurrent", "concurrent_downloads", json!(0)),
        ("network_bad_connections", "connections_per_task", json!(3)),
        ("network_bad_rate", "bandwidth_limit_bytes_per_second", json!(0)),
    ] {
        let request = request("instance_current", id, Command::SetPreference { key: key.into(), value });
        assert_eq!(error(server.handle(&request, &queue, true).0), "E_INVALID_REQUEST");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}
#[test]
fn clip_changes_conflict_with_the_original_request_receipt() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    let mut command = submit();
    if let Command::Submit { clip, .. } = &mut command { *clip = Some(crate::download::request::ClipRange { start_ms: 1250, end_ms: 4750, precise: false }); }
    let req = request("instance_current", "clip_request_01", command.clone());
    let (first, _) = server.handle(&req, &queue, true);
    let (replay, notice) = server.handle(&req, &queue, true);
    assert_eq!(serde_json::to_value(first).unwrap(), serde_json::to_value(replay).unwrap());
    assert!(notice.is_none());
    if let Command::Submit { clip, .. } = &mut command { clip.as_mut().unwrap().precise = true; }
    let changed = request("instance_current", "clip_request_01", command);
    assert_eq!(error(server.handle(&changed, &queue, true).0), "E_REQUEST_CONFLICT");
}

fn error(response: Response) -> String {
    assert!(!response.ok);
    response.error.expect("error response").code
}

fn fill_normal_receipts(server: &mut Server, queue: &DownloadCoordinator) {
    while server.cache.len() < MAX_MUTATIONS {
        let req = request("instance_current", &format!("ordinary_rejection_{:04}", server.cache.len()),
            Command::Submit { work_binding:None,exact_short_edge:None,url: String::new(), quality: None, output_dir: None, clip: None });
        assert_eq!(error(server.handle(&req, queue, true).0), "E_REQUEST_REJECTED");
    }
}

pub(crate) fn assert_cleanup_recovery_capacity_for_test(queue: &DownloadCoordinator, job: u64) {
    let mut server = isolated_server();
    fill_normal_receipts(&mut server, queue);
    let task_id = format!("instance_current:{job}");
    let show = request("instance_current", "cleanup_show_01", Command::Show { task_id: task_id.clone() });
    let before = server.handle(&show, queue, false).0.result.unwrap();
    let token = serde_json::from_value(before["cleanup_token"].clone()).unwrap();
    let cleanup = request("instance_current", "cleanup_first_01", Command::RetryCleanup { task_id, token });
    let first = server.handle(&cleanup, queue, false).0;
    assert!(first.ok, "{first:?}");
    assert_eq!(first.result.as_ref().unwrap()["applied"], true);
    for id in ["cleanup_first_01", "cleanup_second_02"] {
        let mut duplicate = cleanup.clone();
        duplicate.request_id = id.into();
        let reply = server.handle(&duplicate, queue, false).0;
        assert!(reply.ok, "{reply:?}");
        let result = reply.result.unwrap();
        assert_eq!(result["applied"], false);
        assert_eq!(result["status"], "already_requested");
        assert_eq!(result["phase"], "Held");
        assert_eq!(result["resources_released"], before["resources_released"]);
        assert_eq!(result["slot_owned"], before["slot_owned"]);
    }
    assert_eq!(server.cache.len(), MAX_MUTATIONS);
    let retry = request("instance_current", "ordinary_retry_01", Command::Retry { task_id: format!("instance_current:{job}") });
    assert_eq!(error(server.handle(&retry, queue, true).0), "E_REQUEST_LIMIT");
    if before["slot_owned"] == true {
        let cancel = request("instance_current", "held_cancel_01", Command::Cancel { task_id: format!("instance_current:{job}") });
        let first = server.handle(&cancel, queue, false).0;
        assert!(first.ok, "{first:?}");
        assert_eq!(first.result.unwrap()["status"], "requested");
        let current = server.handle(&cancel, queue, false).0.result.unwrap();
        assert_eq!(current["status"], "already_requested");
        assert_eq!(current["phase"], "Held");
        assert_eq!(current["slot_owned"], true);
        assert_eq!(current["resources_released"], false);
        assert_eq!(server.cache.len(), MAX_MUTATIONS);
    }
}

#[test]
fn cancellation_survives_full_normal_receipts_and_replies_with_current_state() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    let original = request("instance_current", "normal_submit_01", submit());
    let first = server.handle(&original, &queue, true).0;
    assert!(first.ok);
    fill_normal_receipts(&mut server, &queue);
    let cancel = request("instance_current", "recover_cancel_01", Command::Cancel { task_id: "instance_current:1".into() });
    let accepted = server.handle(&cancel, &queue, false).0;
    assert!(accepted.ok, "{accepted:?}");
    assert_eq!(accepted.result.unwrap()["phase"], "Cancelled");
    for id in ["recover_cancel_01", "recover_cancel_02"] {
        let mut repeated = cancel.clone();
        repeated.request_id = id.into();
        let reply = server.handle(&repeated, &queue, false).0;
        assert!(reply.ok, "{reply:?}");
        let result = reply.result.unwrap();
        assert_eq!(result["status"], "already_cancelled");
        assert_eq!(result["phase"], "Cancelled");
        assert_eq!(result["resources_released"], true);
        assert_eq!(result["applied"], false);
    }
    let state = queue.snapshot();
    assert_eq!(state.jobs.len(), 1);
    assert_eq!(state.jobs[0].terminal_count, 1);
    assert_eq!(server.cache.len(), MAX_MUTATIONS);
    let replay = server.handle(&original, &queue, true);
    assert_eq!(replay.0.result, first.result);
    assert!(replay.1.is_none());
    let full = request("instance_current", "normal_submit_02", submit());
    assert_eq!(error(server.handle(&full, &queue, true).0), "E_REQUEST_LIMIT");
    assert_eq!(queue.snapshot().jobs.len(), 1);
}

#[test]
fn recovery_keys_do_not_retain_original_responses_or_conflict_history() {
    let root = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(root.path());
    let mut server = isolated_server();
    assert!(server.handle(&request("instance_current", "ordinary_submit_01", submit()), &queue, true).0.ok);
    let mut second = submit();
    if let Command::Submit { url, .. } = &mut second { *url = "https://youtu.be/dQw4w9WgXcQ".into(); }
    assert!(server.handle(&request("instance_current", "ordinary_submit_02", second), &queue, true).0.ok);
    for id in 1..=2 {
        let cancel = request("instance_current", "same_recovery_key", Command::Cancel { task_id: format!("instance_current:{id}") });
        assert!(server.handle(&cancel, &queue, false).0.ok);
    }
    assert_eq!(server.cache.len(), 2);
    assert!(queue.snapshot().jobs.iter().all(|job| job.phase == crate::download::queue::JobPhase::Cancelled));
}

#[test]
fn version_instance_and_task_identity_are_checked_before_execution() {
    let temp = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(temp.path());
    let mut server = isolated_server();
    let mut req = request("instance_current", "request_01", Command::List {});
    req.protocol_version += 1;
    assert_eq!(
        error(server.handle(&req, &queue, true).0),
        "E_PROTOCOL_VERSION"
    );
    req.protocol_version = PROTOCOL_VERSION;
    req.instance_id = Some("instance_previous".into());
    assert_eq!(
        error(server.handle(&req, &queue, true).0),
        "E_INSTANCE_CHANGED"
    );
    for (task, expected) in [
        ("nocolon", "E_INVALID_TASK_ID"),
        ("instance_current:0", "E_INVALID_TASK_ID"),
        ("instance_current:no", "E_INVALID_TASK_ID"),
        ("instance_previous:1", "E_INSTANCE_CHANGED"),
        ("instance_current:99", "E_TASK_NOT_FOUND"),
    ] {
        let req = request(
            "instance_current",
            "request_02",
            Command::Show {
                task_id: task.into(),
            },
        );
        assert_eq!(error(server.handle(&req, &queue, true).0), expected);
    }
    assert!(queue.snapshot().jobs.is_empty());
}

#[test]
fn duplicate_mutation_is_replayed_and_conflicts_and_capacity_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(temp.path());
    let mut server = isolated_server();
    let req = request("instance_current", "request_01", submit());
    let (first, notice) = server.handle(&req, &queue, true);
    assert!(first.ok);
    assert!(notice.is_some());
    let (second, notice) = server.handle(&req, &queue, true);
    assert!(second.ok);
    assert_eq!(first.result, second.result);
    assert!(notice.is_none());
    assert_eq!(queue.snapshot().jobs.len(), 1);
    let conflict = request(
        "instance_current",
        "request_01",
        Command::Cancel {
            task_id: "instance_current:1".into(),
        },
    );
    assert_eq!(
        error(server.handle(&conflict, &queue, true).0),
        "E_REQUEST_CONFLICT"
    );
    assert!(!queue.snapshot().jobs[0].phase.terminal());
    let fingerprint = serde_json::to_vec(&req.command).unwrap();
    while server.cache.len() < MAX_MUTATIONS {
        server.cache.insert(
            format!("filled_{:04}", server.cache.len()),
            (fingerprint.clone(), first.clone()),
        );
    }
    let full = request("instance_current", "request_03", submit());
    assert_eq!(
        error(server.handle(&full, &queue, true).0),
        "E_REQUEST_LIMIT"
    );
    let read = request("instance_current", "request_04", Command::List {});
    assert!(server.handle(&read, &queue, true).0.ok);
    assert_eq!(queue.snapshot().jobs.len(), 1);
}

#[test]
fn update_gate_denies_submissions_but_permits_cancellation_and_reads() {
    let temp = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(temp.path());
    let mut server = isolated_server();
    let denied = request("instance_current", "request_01", submit());
    assert_eq!(
        error(server.handle(&denied, &queue, false).0),
        "E_APP_UPDATE_BUSY"
    );
    assert!(queue.snapshot().jobs.is_empty());
    let accepted = request("instance_current", "request_02", submit());
    assert!(server.handle(&accepted, &queue, true).0.ok);
    let list = request("instance_current", "request_03", Command::List {});
    assert!(server.handle(&list, &queue, false).0.ok);
    let cancel = request(
        "instance_current",
        "request_04",
        Command::Cancel {
            task_id: "instance_current:1".into(),
        },
    );
    assert!(server.handle(&cancel, &queue, false).0.ok);
    assert_eq!(
        queue.snapshot().jobs[0].phase,
        crate::download::queue::JobPhase::Cancelled
    );
}

#[test]
fn real_local_transport_preserves_request_and_session_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let queue = DownloadCoordinator::update_test_queue(&root);
    let mut server = Server::start(&root).unwrap();
    let identity = server.instance_id.clone();
    let client_root = root.clone();
    let client_identity = identity.clone();
    let client = std::thread::spawn(move || {
        let req = request(&client_identity, "wire_request_01", Command::List {});
        rpc(&client_root, &req)
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !client.is_finished() && Instant::now() < deadline {
        server.poll(&queue, true, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(client.is_finished(), "local control response timed out");
    let response = client.join().unwrap().unwrap();
    assert!(response.ok);
    assert_eq!(response.request_id, "wire_request_01");
    assert_eq!(response.instance_id, identity);
    assert_eq!(response.result.unwrap()["jobs"], json!([]));
}

#[test]
fn simultaneous_clients_receive_their_own_responses() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let queue = DownloadCoordinator::update_test_queue(&root);
    let mut server = Server::start(&root).unwrap();
    let barrier = Arc::new(std::sync::Barrier::new(3));
    let mut clients = Vec::new();
    for index in 0..2 {
        let path = root.clone();
        let instance = server.instance_id.clone();
        let barrier = barrier.clone();
        clients.push(std::thread::spawn(move || {
            let id = format!("parallel_request_{index}");
            let req = request(&instance, &id, Command::List {});
            barrier.wait();
            (id, rpc(&path, &req))
        }));
    }
    barrier.wait();
    let deadline = Instant::now() + Duration::from_secs(5);
    while clients.iter().any(|c| !c.is_finished()) && Instant::now() < deadline {
        server.poll(&queue, true, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        clients.iter().all(|c| c.is_finished()),
        "parallel clients timed out"
    );
    for client in clients {
        let (id, response) = client.join().unwrap();
        let response = response.unwrap();
        assert!(response.ok);
        assert_eq!(response.request_id, id);
        assert_eq!(response.instance_id, server.instance_id);
    }
}

#[test]
fn partial_frame_does_not_block_another_clients_submission() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let queue = DownloadCoordinator::update_test_queue(&root);
    let mut server = Server::start(&root).unwrap();
    let mut stalled = transport::connect(&root).unwrap();
    stalled.write_all(&[32, 0]).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let client_root = root.clone();
    let instance = server.instance_id.clone();
    let client = std::thread::spawn(move || {
        rpc(
            &client_root,
            &request(&instance, "healthy_request_01", submit()),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while !client.is_finished() && Instant::now() < deadline {
        server.poll(&queue, true, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    let timely = client.is_finished();
    drop(stalled);
    drop(server);
    let response = client.join().unwrap();
    assert!(timely, "a partial frame blocked a healthy submission");
    let response = response.unwrap();
    assert!(response.ok);
    assert_eq!(response.result.unwrap()["job_id"], 1);
    assert_eq!(queue.snapshot().jobs.len(), 1);
}

#[test]
fn dropping_server_with_idle_connected_client_releases_listener() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let server = Server::start(&root).unwrap();
    let _idle_clients: Vec<_> = (0..=MAX_CONNECTIONS)
        .map(|_| transport::connect(&root).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(50));
    let dropper = std::thread::spawn(move || drop(server));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !dropper.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dropper.is_finished(), "server drop blocked on idle client");
    dropper.join().unwrap();
    let replacement = Server::start(&root).expect("listener should be released at drop");
    drop(replacement);
}

#[test]
fn list_pages_preserve_all_queue_ids_with_bounded_responses() {
    let temp = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(temp.path());
    for index in 0..137 {
        queue
            .submit(format!("https://example.com/media/{index}"))
            .unwrap();
    }
    let mut server = isolated_server();
    let mut after = 0;
    let mut collected = Vec::new();
    loop {
        let req = request(
            "instance_current",
            "page_request",
            Command::ListPage { after },
        );
        let response = server.handle(&req, &queue, true).0;
        assert!(response.ok);
        assert!(serde_json::to_vec(&response).unwrap().len() < MAX_RESPONSE);
        let page = response.result.unwrap();
        collected.extend(
            page["jobs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|job| job["job_id"].as_u64().unwrap()),
        );
        match page["next_after"].as_u64() {
            Some(next) => {
                assert!(next > after);
                after = next;
            }
            None => break,
        }
    }
    assert_eq!(collected, (1..=137).collect::<Vec<u64>>());
}

#[test]
fn file_pages_preserve_all_collection_paths_with_bounded_responses() {
    use crate::download::{
        contract::{CollectionFile, CollectionState, MediaKind, VerifiedFacts},
        output::VerifiedMedia,
    };
    let temp = tempfile::tempdir().unwrap();
    let queue = DownloadCoordinator::update_test_queue(temp.path());
    queue.submit("https://youtu.be/jNQXAC9IVRw".into()).unwrap();
    let mut job = queue.snapshot().jobs[0].clone();
    let expected: Vec<_> = (0..257)
        .map(|i| temp.path().join(format!("file-{i:04}.jpg")))
        .collect();
    job.collection = Some(CollectionState {
        files: expected
            .iter()
            .map(|path| CollectionFile {
                relative_path: path.file_name().unwrap().into(),
                delivered: VerifiedMedia {
                    path: path.clone(),
                    bytes: 1,
                    sha256: "a".repeat(64),
                    kind: MediaKind::Data,
                    facts: VerifiedFacts::default(),
                    identity_guard: None,
                },
            })
            .collect(),
        total: Some(expected.len()),
        ..Default::default()
    });
    let mut after = 0;
    let mut collected = Vec::new();
    loop {
        let page = file_page("instance_current", &job, after);
        assert!(serde_json::to_vec(&page).unwrap().len() < MAX_RESPONSE);
        collected.extend(
            page["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|file| PathBuf::from(file["path"].as_str().unwrap())),
        );
        match page["next_files_after"].as_u64() {
            Some(next) => {
                assert!(next as usize > after);
                after = next as usize;
            }
            None => break,
        }
    }
    assert_eq!(collected, expected);
}

#[test]
fn isolated_root_rejects_production_overlap_and_divergent_overrides() {
    for production in [
        RuntimeManager::default_root().unwrap(),
        crate::app_update::default_install_root().unwrap(),
    ] {
        let candidate = production.join("cli-isolation-test-never-created");
        let args = vec![
            "--instance-root".into(),
            candidate.to_string_lossy().into_owned(),
        ];
        assert_eq!(isolated_root(&args).unwrap_err().code, "E_INSTANCE_ROOT");
        assert!(!candidate.exists());
    }
    let temp = tempfile::tempdir().unwrap();
    let selected = temp.path().join("isolated");
    for flag in ["--runtime-root", "--settings-path", "--output"] {
        let args = vec![
            "--instance-root".into(),
            selected.to_string_lossy().into_owned(),
            flag.into(),
            temp.path().join("elsewhere").to_string_lossy().into_owned(),
        ];
        assert_eq!(isolated_root(&args).unwrap_err().code, "E_INSTANCE_ROOT");
        assert!(!selected.exists());
    }
}

#[test]fn page_capture_replay_keeps_only_digest_and_safe_receipts(){
 use crate::download::current_page::{CaptureWire,PageSubmission,WorkSite};
 let root=tempfile::tempdir().unwrap();let queue=DownloadCoordinator::update_test_queue(root.path());let mut server=isolated_server();
 let command=Command::SubmitCurrentPage{submission:PageSubmission{cache_context:None,exact_short_edge:None,quality:None,capture:CaptureWire{site:WorkSite::Douyin,work_id:"7000000000000000001".into(),tab_id:1,document_id:"document-1".into(),page_epoch:1,url:"https://www.douyin.com/video/7000000000000000001?access=SYNTHETIC_URL_CONTEXT".into(),document_url:"https://www.douyin.com/video/7000000000000000001".into(),body:r#"{"aweme_detail":{"aweme_id":"7000000000000000001","desc":"SYNTHETIC_CAPTURE_CONTEXT"}}"#.into()}}};
 let req=request("instance_current","capture_receipt_01",command.clone());
 let(first,_)=server.handle(&req,&queue,true);let(replay,_)=server.handle(&req,&queue,true);
 assert_eq!(serde_json::to_value(&first).unwrap(),serde_json::to_value(&replay).unwrap());
 assert_eq!(server.cache["capture_receipt_01"].0.len(),32);
 for value in [serde_json::to_string(&server.cache).unwrap(),serde_json::to_string(&first).unwrap(),serde_json::to_string(&queue.snapshot()).unwrap()]{assert!(!value.contains("SYNTHETIC_CAPTURE_CONTEXT"));assert!(!value.contains("SYNTHETIC_URL_CONTEXT"));}
 let mut changed=command;if let Command::SubmitCurrentPage{submission}=&mut changed{submission.capture.body="{}".into();}
 assert_eq!(error(server.handle(&request("instance_current","capture_receipt_01",changed),&queue,true).0),"E_REQUEST_CONFLICT");
}
