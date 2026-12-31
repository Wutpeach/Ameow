use super::*;
use crate::browser_sessions::{Cookie, Operation, Store};
use crate::download::network::test_support;
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, Ordering},
};

const WORK: &str = "http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4";
const MEDIA: &str = "http://v.xhscdn.com/owned-session.mp4";
const SITE: &str = "xiaohongshu.com";
const MARK: &str = "SESSION_TEST_ONLY_FIRST";
const OTHER: &str = "SESSION_TEST_ONLY_SECOND";

fn grant(store: &Store, id: char, old: Option<char>, marker: &str) -> Result<(), String> {
    store.apply(Operation::Authorize {
        site: SITE.into(),
        source_id: id.to_string().repeat(32),
        source_name: "Synthetic local site".into(),
        grant_id: id.to_string().repeat(32),
        replaces: old.map(|x| x.to_string().repeat(32)),
        cookies: vec![Cookie {
            domain: "www.xiaohongshu.com".into(),
            path: "/explore".into(),
            name: "work_session".into(),
            value: marker.into(),
            secure: false,
            http_only: true,
            host_only: true,
            expires: None,
        }],
        skipped_partitioned: 0,
    })?;
    Ok(())
}

#[test]
#[ignore = "needs owned cache, synthetic video and offline extractor"]
fn managed_site_session_delivery() -> Result<(), String> {
    let base = PathBuf::from(std::env::var_os("AMEOW_SESSION_PROOF").ok_or("output required")?);
    assert!(
        base.canonicalize().unwrap().starts_with(
            std::env::current_dir()
                .unwrap()
                .join("evidence/phase5/session-page")
                .canonicalize()
                .unwrap()
        )
    );
    let output = base.join("results.json");
    assert!(!output.exists());
    let media = fs::read(std::env::var_os("AMEOW_TEST_MEDIA").unwrap()).unwrap();
    let source_hash = crate::download::runtime::hash(media.as_slice())?;
    let id = "68614ad6000000000b01f1a4";
    let body=json!({"note":{"noteDetailMap":{(id):{"note":{"noteId":id,"type":"video","video":{"media":{"stream":{"h264":[{"masterUrl":MEDIA,"width":1280,"height":720,"audioCodec":"aac"}]}}}}}}}}).to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let _route = test_support::managed_fixture(
        vec![WORK.into(), MEDIA.into()],
        format!("http://{}", listener.local_addr().unwrap()),
    );
    let (_root, backend, _tools, lease, verified) = managed_queue_fixture(false)?;
    let store = Store::new(&backend.shared.manager.root);
    let hits = Arc::new(Mutex::new(Vec::new()));
    let seen = hits.clone();
    let public = Arc::new(AtomicBool::new(false));
    let visible = public.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let server = thread::spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(_) => break,
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 16384 {
                let mut b = [0];
                if stream.read(&mut b).unwrap_or(0) == 0 {
                    break;
                }
                bytes.push(b[0]);
            }
            assert!(
                bytes.ends_with(b"\r\n\r\n"),
                "incomplete fixture request header ({} bytes)",
                bytes.len()
            );
            let text = String::from_utf8_lossy(&bytes);
            let lower = text.to_ascii_lowercase();
            let page = text.starts_with(&format!("GET {WORK} "));
            let cdn = text.starts_with(&format!("GET {MEDIA} "));
            let marker = if text.contains(MARK) {
                1
            } else if text.contains(OTHER) {
                2
            } else {
                0
            };
            lock(&seen).push((
                page,
                cdn,
                marker,
                lower.contains("cookie:"),
                lower.contains("authorization:"),
            ));
            let (status, mime, data) = if page && (marker == 1 || visible.load(Ordering::Acquire)) {
                ("200 OK", "application/json", body.as_bytes())
            } else if page {
                ("401 Unauthorized", "text/plain", &b""[..])
            } else if cdn {
                ("200 OK", "video/mp4", media.as_slice())
            } else {
                ("400 Bad Request", "text/plain", &b""[..])
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            );
            let _ = stream.write_all(data);
        }
    });
    publish_available(&backend.shared, lease);
    let owner = backend.update_test_start_owner();
    let result = (|| -> Result<(), String> {
        let mut results = Vec::new();
        let mut failed = None;
        for (name, marker, success) in [
            ("missing", 0, false),
            ("granted", 1, true),
            ("switched", 2, false),
            ("revoked", 0, false),
            ("public", 0, true),
        ] {
            match name {
                "granted" => grant(&store, 'a', None, MARK)?,
                "switched" => grant(&store, 'b', Some('a'), OTHER)?,
                "revoked" => store.remove(SITE, &"b".repeat(32))?,
                "public" => public.store(true, Ordering::Release),
                _ => {}
            }
            let job = match failed.take() {
                Some(previous) => backend.retry(previous)?,
                None => backend.submit(WORK.into())?,
            };
            let done = wait_until(&backend, |s| {
                s.jobs.iter().any(|j| {
                    j.job_id == job && j.phase.terminal() && j.resources_released && !j.slot_owned
                })
            })
            .map_err(|_| "queue timeout")?;
            let row = done.jobs.iter().find(|r| r.job_id == job).unwrap();
            if !success {
                assert_eq!(row.phase, JobPhase::Failure);
                failed = Some(job);
            }
            let events = std::mem::take(&mut *lock(&hits));
            let code = row.failure.as_ref().map(|f| f.code.as_str());
            let saved = base.join(format!("{name}.mp4"));
            let mut decoded = false;
            if let Some(d) = &row.delivered {
                assert!(d.sha256.eq_ignore_ascii_case(&source_hash));
                assert_eq!((d.width, d.height), (Some(1280), Some(720)));
                fs::copy(&d.path, &saved).unwrap();
                let status = std::process::Command::new(verified.file("ffmpeg.exe")?)
                    .args([
                        "-v",
                        "error",
                        "-xerror",
                        "-protocol_whitelist",
                        "file,pipe",
                        "-i",
                    ])
                    .arg(&saved)
                    .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
                    .status()
                    .unwrap();
                decoded = status.success();
            }
            let mut archived = 0;
            for dir in fs::read_dir(backend.shared.manager.root.join("diagnostics"))
                .unwrap()
                .flatten()
            {
                if !dir
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!("job-{job}-"))
                {
                    continue;
                }
                for file in fs::read_dir(dir.path()).unwrap().flatten() {
                    let data = fs::read(file.path()).unwrap();
                    assert!(
                        ![MARK, OTHER, "work_session"]
                            .iter()
                            .any(|v| String::from_utf8_lossy(&data).contains(v))
                    );
                    archived += 1;
                }
            }
            assert!(archived > 0);
            let safe = diagnostics::copy_text(
                job,
                "xiaohongshu",
                &lock(&backend.shared.model).records[&job].history,
            );
            assert!(
                ![MARK, OTHER, "work_session"]
                    .iter()
                    .any(|s| safe.contains(s))
            );
            let entry = json!({"case":name,"diagnostics_checked":archived,"page_hits":events.iter().filter(|e|e.0).count(),"media_hits":events.iter().filter(|e|e.1).count(),"page_marker_class":events.first().map(|e|e.2),"cdn_credentials":events.iter().any(|e|e.1&&(e.3||e.4)),"phase":format!("{:?}",row.phase),"error":code,"sha256":row.delivered.as_ref().map(|d|&d.sha256),"full_video_audio_decode":decoded,"cache_parses":backend.quality_parse_count(),"attempt":row.attempt,"terminal":row.terminal_count,"settled":row.resources_released});
            println!("{entry}");
            results.push(entry);
            fs::write(&output, serde_json::to_vec_pretty(&results).unwrap()).unwrap();
            let mut expected = vec![(true, false, marker, marker != 0, false)];
            if success {
                expected.push((false, true, 0, false, false));
            }
            assert_eq!(events, expected);
            assert_eq!(code, (!success).then_some("E_LOGIN_REQUIRED"));
            assert_eq!(decoded, success);
            assert_eq!(
                (
                    row.attempt,
                    row.terminal_count,
                    backend.quality_parse_count()
                ),
                (1, 1, 0)
            );
        }
        Ok(())
    })();
    backend.stop();
    let settled = wait_until(&backend, |s| s.stopped);
    owner.join().unwrap();
    stop.store(true, Ordering::Release);
    server.join().unwrap();
    settled?;
    result
}
