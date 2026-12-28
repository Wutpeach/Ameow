use super::*;
use crate::browser_sessions::{Cookie, Operation, Store, SyncError, now};
const SITE: &str = "xiaohongshu.com";
const MARK: &str = "SYNTHETIC_PAGE_ONLY";
fn cookie() -> Cookie {
    Cookie {
        domain: "www.xiaohongshu.com".into(),
        path: "/explore".into(),
        name: "grant".into(),
        value: MARK.into(),
        secure: false,
        http_only: true,
        host_only: true,
        expires: None,
    }
}
fn authorize(env: &Env) -> (Store, crate::browser_sessions::Attempt) {
    let store = Store::new(env.root.path());
    store
        .apply(Operation::Authorize {
            site: SITE.into(),
            source_id: "a".repeat(32),
            source_name: "Local".into(),
            grant_id: "b".repeat(32),
            replaces: None,
            cookies: vec![cookie()],
            skipped_partitioned: 0,
        })
        .unwrap();
    let auth = store.snapshot(WORK, env.root.path()).unwrap().unwrap();
    (store, auth)
}
fn get(context: &ExecutionContext<'_>, addr: SocketAddr) -> Result<Document, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(fetch_with(
            Target::parse(WORK).unwrap(),
            context,
            |_| Ok(Route::Proxy(format!("http://{addr}"))),
            |_| panic!("unexpected DNS"),
            http::client_builder,
        ))
}
#[test]
fn offline_process_has_no_attempt_jar_or_inherited_profile() {
    let env = Env::new();
    let (_, auth) = authorize(&env);
    let mut ctx = env.context();
    ctx.authentication = Some(&auth);
    let (temp, spec) = offline_spec(&ctx, "owned-component".into()).unwrap();
    assert!(auth.path.is_file() && !spec.cwd.starts_with(ctx.workspace()));
    assert_eq!(spec.args, ["--offline", "--request", "-"]);
    assert!(!spec.cwd.join("authentication").exists());
    assert!(
        spec.env
            .iter()
            .all(|(_, v)| !v.contains(MARK) && !v.contains(&*ctx.workspace().to_string_lossy()))
    );
    drop(temp);
    assert!(!spec.cwd.exists());
}
#[test]
fn short_hosts_never_borrow_parent_grants() {
    for url in [
        "https://v.douyin.com/abc/#part",
        "https://v.douyin.com/a+b",
        "https://xhslink.com/",
        "https://www.xhslink.com/a",
        "https://t.cn/abc",
    ] {
        assert!(is_short_link(url));
    }
    assert!(!is_short_link(WORK));
    assert!(!is_short_link(
        "https://www.douyin.com/video/7000000000000000001"
    ));
}
#[test]
fn work_cookie_scope_and_engine_jar_are_independent() {
    let env = Env::new();
    let (_, auth) = authorize(&env);
    std::fs::write(&auth.path, b"engine-modified").unwrap();
    let url = Url::parse(WORK).unwrap();
    let h = auth.work_page_cookie(&url).unwrap().unwrap();
    assert!(h.is_sensitive() && h.to_str().unwrap().contains(MARK));
    for value in [
        "https://www.xiaohongshu.com/explores/1",
        "https://img.xiaohongshu.com/explore/1",
        "https://www.xiaohongshu.com.evil.test/explore/1",
        "https://v.xhscdn.com/explore/1",
    ] {
        assert!(
            auth.work_page_cookie(&Url::parse(value).unwrap())
                .unwrap()
                .is_none()
        );
    }
    let store = Store::new(env.root.path());
    let mut c = cookie();
    c.secure = true;
    c.host_only = false;
    c.domain = ".xiaohongshu.com".into();
    store
        .apply(Operation::Sync {
            site: SITE.into(),
            source_id: "a".repeat(32),
            grant_id: "b".repeat(32),
            sequence: 1,
            cookies: vec![
                c.clone(),
                Cookie {
                    secure: false,
                    expires: Some(now()),
                    ..cookie()
                },
            ],
            skipped_partitioned: 0,
        })
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let next = store.snapshot(WORK, tmp.path()).unwrap().unwrap();
    assert!(next.work_page_cookie(&url).unwrap().is_none());
    let tls = Url::parse(&WORK.replacen("http:", "https:", 1)).unwrap();
    assert!(next.work_page_cookie(&tls).unwrap().is_some());
    assert!(!auth.valid() && next.valid());
}
#[test]
fn each_redirect_reselects_cookies_and_retains_authorized_provenance() {
    let env = Env::new();
    let (_, auth) = authorize(&env);
    let mut ctx = env.context();
    ctx.authentication = Some(&auth);
    let (addr, thread) = server(|l| {
        let mut a = accept(&l);
        let first = head(&mut a);
        response(
            &mut a,
            "302 Found",
            &format!(
                "Location: {}\r\n",
                WORK.replace("/explore/", "/discovery/item/")
            ),
            b"",
        );
        let mut b = accept(&l);
        let second = head(&mut b);
        response(&mut b, "200 OK", "", b"{}");
        (
            first.contains(MARK),
            second.to_ascii_lowercase().contains("cookie:"),
        )
    });
    let doc = get(&ctx, addr).unwrap();
    assert!(doc.used_session);
    assert_eq!(thread.join().unwrap(), (true, false));
    let input = doc.request(WORK).unwrap();
    assert!(!String::from_utf8_lossy(&input.0).contains(MARK));
}
#[test]
fn reflected_cookie_header_cannot_become_extractor_input() {
    let env = Env::new();
    let (_, auth) = authorize(&env);
    let mut ctx = env.context();
    ctx.authentication = Some(&auth);
    let (addr, owner) = server(|l| {
        let mut a = accept(&l);
        assert!(head(&mut a).contains(MARK));
        response(
            &mut a,
            "200 OK",
            "",
            format!("Cookie: grant={MARK}").as_bytes(),
        );
    });
    assert_eq!(get(&ctx, addr).err().unwrap(), "E_DOCUMENT_INVALID");
    owner.join().unwrap();
}
#[test]
fn authenticated_cross_site_redirect_never_reaches_target() {
    let env = Env::new();
    let (_, auth) = authorize(&env);
    let mut ctx = env.context();
    ctx.authentication = Some(&auth);
    let (addr, owner) = server(|l| {
        let mut a = accept(&l);
        assert!(head(&mut a).contains(MARK));
        response(
            &mut a,
            "307 Temporary Redirect",
            "Location: http://www.douyin.com/video/7000000000000000001\r\n",
            b"",
        );
        l
    });
    assert_eq!(get(&ctx, addr).err().unwrap(), "E_IDENTITY");
    let listener = owner.join().unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
fn in_flight_sync_failure_switch_revocation_and_user_cancel() {
    for action in ["same", "report", "switch", "revoke", "cancel"] {
        let env = Env::new();
        let (store, auth) = authorize(&env);
        let mut ctx = env.context();
        ctx.authentication = Some(&auth);
        let control = env.control.clone();
        let _watch = auth.watch(control.clone()).unwrap();
        let (addr, owner) = server(move |l| {
            let mut a = accept(&l);
            let req = head(&mut a);
            assert!(req.ends_with("\r\n\r\n") && req.contains(MARK));
            match action {
                "cancel" => control.cancel(),
                "revoke" => store.remove(SITE, &"b".repeat(32)).unwrap(),
                "report" => {
                    store
                        .apply(Operation::ReportFailure {
                            site: SITE.into(),
                            source_id: "a".repeat(32),
                            grant_id: "b".repeat(32),
                            sequence: 1,
                            error: SyncError::Bridge,
                        })
                        .unwrap();
                }
                _ => {
                    let mut c = cookie();
                    if action == "switch" {
                        c.value = "CHANGED".into();
                    }
                    store
                        .apply(Operation::Sync {
                            site: SITE.into(),
                            source_id: "a".repeat(32),
                            grant_id: "b".repeat(32),
                            sequence: 1,
                            cookies: vec![c],
                            skipped_partitioned: 0,
                        })
                        .unwrap();
                }
            }
            if matches!(action, "cancel" | "revoke") {
                let mut byte = [0];
                match a.read(&mut byte) {
                    Ok(0) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::ConnectionAborted
                        ) => {}
                    _ => panic!("pending socket did not close"),
                }
            } else {
                response(&mut a, "200 OK", "", b"{}");
            }
        });
        let result = get(&ctx, addr);
        owner.join().unwrap();
        if matches!(action, "report" | "same") {
            assert!(result.unwrap().used_session);
            assert!(!env.control.is_cancelled());
        } else {
            assert_eq!(result.err().unwrap(), "E_CANCELLED");
            assert!(env.control.is_cancelled());
        }
    }
}
