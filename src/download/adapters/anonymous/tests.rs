use super::*;
#[path="session_tests.rs"]
mod session_tests;
use crate::download::{diagnostics::{EngineFailure,EngineOutput,EngineReport,EngineStage},process_supervisor::Control,runtime::{RuntimeManager,RuntimeLease,TrustedRuntimeRequirements},request::{Accepted,DownloadIntent,Quality}};
use std::{io::{Read,Write},net::{TcpListener,TcpStream},sync::Arc,thread};
const WORK:&str="http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4";
struct Env{root:tempfile::TempDir,lease:Arc<RuntimeLease>,requirements:TrustedRuntimeRequirements,control:Control,observations:crate::download::media_observation::Observations}
impl Env{fn new()->Self{let root=tempfile::tempdir().unwrap();let requirements=TrustedRuntimeRequirements::empty();let control=Control::default();let lease=RuntimeManager::new(root.path().join("runtime")).prepare(&requirements,&control,Arc::new(|_|{}),|_|{}).unwrap();Self{root,lease,requirements,control,observations:Default::default()}}
fn context(&self)->ExecutionContext<'_>{ExecutionContext{extractor:None,current_page:None,authentication:None,workspace:self.root.path(),lease:&self.lease,requirements:&self.requirements,control:&self.control,observer:Arc::new(|_|{}),admission:Arc::new(|_|Ok(())),events:Arc::new(|_|{}),bandwidth:None,connections_per_task:1,media_observations:&self.observations}}
fn fetch(&self,url:&str,proxy:SocketAddr)->Result<Document,String>{let context=self.context();tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(fetch_with(Target::parse(url).unwrap(),&context,|_|Ok(Route::Proxy(format!("http://{proxy}"))),|_|panic!("proxy must not resolve media locally"),http::client_builder))}}
fn head(socket:&mut impl Read)->String{let mut data=Vec::new();while !data.ends_with(b"\r\n\r\n") && data.len()<16384{let mut byte=[0];if socket.read(&mut byte).unwrap_or(0)==0{break;}data.push(byte[0]);}String::from_utf8_lossy(&data).to_string()}
fn response(socket:&mut impl Write,status:&str,extra:&str,body:&[u8]){let bytes=format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",body.len());let _=socket.write_all(bytes.as_bytes());let _=socket.write_all(body);let _=socket.flush();}
fn server<T:Send+'static>(serve:impl FnOnce(std::net::TcpListener)->T+Send+'static)->(SocketAddr,thread::JoinHandle<T>){let listener=TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();(address,thread::spawn(move||serve(listener)))}
fn accept(listener:&TcpListener)->TcpStream{listener.set_nonblocking(true).unwrap();let until=Instant::now()+Duration::from_secs(5);loop{match listener.accept(){Ok((socket,_))=>{socket.set_nonblocking(false).unwrap();socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();return socket},Err(error) if error.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<until=>thread::sleep(Duration::from_millis(5)),Err(_)=>panic!("owned document fixture did not receive expected request")}}}
#[test]fn managed_gap_unknown_failures_and_restricted_operations_do_not_fetch(){
 let env=Env::new();let mut request=ExecutionRequest{accepted:Accepted::new(DownloadIntent{url:WORK.into(),quality:Quality::Balanced,output_dir:env.root.path().into(),encoding:Default::default(),clip:None}).unwrap(),resume:None};
 let mut failure=diagnostics::known("E_UNSUPPORTED_URL","resolve");failure.engine=Some(EngineFailure{stage:Some(EngineStage::Resolve),exit_code:1,observed_at_ms:0,report:EngineReport::UnsupportedUrl,output:EngineOutput::CompleteLines});
 assert!(target_for(&request).is_some());
 assert!(eligible(&failure,false,true,false));
 for code in ["E_ENGINE_FAILED","E_UNKNOWN","E_METADATA_INVALID_JSON","E_ACCESS_DENIED","E_LOGIN_REQUIRED","E_RATE_LIMIT","E_HTTP_FORBIDDEN","E_NETWORK_TEMPORARY","E_STORAGE","E_WAIT_COMPONENTS","E_FORMAT_UNAVAILABLE"]{let mut bad=failure.clone();bad.code=code.into();assert!(!eligible(&bad,false,true,false));}
 for (admitted,settled,cancelled) in [(true,true,false),(false,false,false),(false,true,true)]{assert!(!eligible(&failure,admitted,settled,cancelled));}
 failure.engine.as_mut().unwrap().output=EngineOutput::Truncated;assert!(!eligible(&failure,false,true,false));failure.engine.as_mut().unwrap().output=EngineOutput::CompleteLines;
 request.accepted.exact_short_edge=Some(720);assert!(target_for(&request).is_some());request.accepted.exact_short_edge=None;request.accepted.artifact=crate::download::request::RequestedArtifact::Cover;assert!(target_for(&request).is_none());
}
#[test]fn managed_target_shortlinks_identity_and_site_labels_are_restricted(){
 for host in ["v.douyin.com", "xhslink.com", "www.xhslink.com", "t.cn"] {
     assert!(is_short_link(&format!("https://{host}./")));
     assert!(is_short_link(&format!("https://{host}/")));
     assert!(Target::parse(&format!("https://{host}/")).is_none());
     assert!(!is_short_link(&format!("https://{host}.example/")));
 }
 for url in ["https://v.douyin.com/abc/","https://xhslink.com/a/AbC","https://t.cn/AbC"]{assert!(Target::parse(url).is_some());}
 let initial=Target::parse("https://v.douyin.com/abc/").unwrap();let bound=initial.follow(Url::parse("https://www.douyin.com/video/7000000000000000001").unwrap()).unwrap();
 assert!(bound.follow(Url::parse("https://www.douyin.com/video/7000000000000000002").unwrap()).is_err());
 for url in ["http://www.douyin.com/video/7000000000000000001","https://t.cn/abc","https://127.0.0.1/video/1","https://www.douyin.com.evil.test/video/1","https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4"]{assert!(bound.follow(Url::parse(url).unwrap()).is_err());}
 for url in ["https://weibo.com/ajax/statuses/show?id=7001","https://example.com/video","https://www.douyin.com/video/01","https://www.douyin.com/video/7001#fragment"]{assert!(Target::parse(url).is_none());}
 let env=Env::new();for (url,site) in [(WORK,"xiaohongshu"),("https://t.cn/abc","weibo"),("https://v.douyin.com/abc/","douyin")]{let accepted=Accepted::new(DownloadIntent{url:url.into(),quality:Quality::Balanced,output_dir:env.root.path().into(),encoding:Default::default(),clip:None}).unwrap();assert_eq!(accepted.diagnostic_site(),site);}
}
#[test]fn managed_anonymous_shortlink_redirect_no_credentials_and_no_fake_capture(){
 let (address,owner)=server(|listener|{let mut first=accept(&listener);let a=head(&mut first);response(&mut first,"302 Found",&format!("Location: {WORK}\r\n"),b"");let mut second=accept(&listener);let b=head(&mut second);response(&mut second,"200 OK","",b"{}");(a,b)});
 let env=Env::new();let doc=env.fetch("http://xhslink.com/a/fixture",address).unwrap();assert_eq!(doc.requests,2);assert!(doc.any_proxy);let data:serde_json::Value=serde_json::from_slice(&doc.request("http://xhslink.com/a/fixture").unwrap().0).unwrap();assert_eq!(data["current_page"]["document_url"],WORK);assert!(data.get("tab_id").is_none());assert!(data["current_page"].get("document_id").is_none());
 let (a,b)=owner.join().unwrap();for request in [a,b]{let lower=request.to_ascii_lowercase();assert!(!lower.contains("cookie:") && !lower.contains("authorization:"));}
}
#[test]
fn b23_resolves_anonymous_before_selecting_the_work_grant() {
    let env = Env::new();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    for (destination, valid) in [
        ("https://www.bilibili.com/video/BV17x411w7KC?p=2", true),
        ("https://www.bilibili.com/video/BV17x411w7KC?p=1", false),
        ("https://www.bilibili.com/video/BV17x411w7KC?p=2&p=1", false),
        ("https://example.com/video/BV17x411w7KC?p=2", false),
    ] {
        let (address, owner) = server(move |listener| {
            let mut socket = accept(&listener);
            let headers = head(&mut socket);
            response(&mut socket, "302 Found", &format!("Location: {destination}\r\n"), b"");
            headers
        });
        let result = runtime.block_on(follow_with(
            Url::parse("http://b23.tv/abc?p=2").unwrap(), &env.context(), true,
            |url| {
                assert_eq!(url.host_str(), Some("b23.tv"));
                Ok(Route::Proxy(format!("http://{address}")))
            }, |_| panic!("unexpected DNS"), http::client_builder,
        ));
        assert_eq!(result.ok().map(|(url, _)| url.to_string()).as_deref(), valid.then_some(destination));
        let headers = owner.join().unwrap().to_ascii_lowercase();
        assert!(!headers.contains("cookie:") && !headers.contains("authorization:"));
    }
}
#[test]
fn short_resolution_stops_before_the_work_and_preserves_its_share_query() {
    let destination = "https://www.xiaohongshu.com/explore/68614ad6000000000b01f1a4?xsec_token=owned";
    let (address, owner) = server(move |listener| {
        let mut socket = accept(&listener);
        let headers = head(&mut socket);
        response(&mut socket, "302 Found", &format!("Location: {destination}\r\n"), b"");
        headers
    });
    let env = Env::new();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (target, body) = runtime.block_on(follow_with(
        Url::parse("http://xhslink.com/a/fixture").unwrap(), &env.context(), true,
        |url| {
            assert_eq!(url.host_str(), Some("xhslink.com"));
            Ok(Route::Proxy(format!("http://{address}")))
        }, |_| panic!("unexpected DNS"), http::client_builder,
    )).unwrap();
    assert!(body.is_none());
    assert_eq!(target.as_str(), destination);
    assert_eq!(WorkKey::from_url(&target).unwrap().id, "68614ad6000000000b01f1a4");
    let headers = owner.join().unwrap().to_ascii_lowercase();
    assert!(!headers.contains("cookie:") && !headers.contains("authorization:"));
}
#[test]fn managed_redirect_wrong_work_cross_site_private_or_auth_never_follows(){
 for next in ["http://www.xiaohongshu.com/explore/68614ad6000000000b01f1a5","http://www.douyin.com/video/7000000000000000001","http://127.0.0.1/private","http://www.xiaohongshu.com/login"]{
 let next=next.to_owned();let(address,owner)=server(move|listener|{let mut socket=accept(&listener);head(&mut socket);response(&mut socket,"302 Found",&format!("Location: {next}\r\n"),b"");});let env=Env::new();assert!(matches!(env.fetch(WORK,address).err().unwrap().as_str(),"E_IDENTITY"|"E_URL_UNSAFE"));owner.join().unwrap();}
}
#[test]fn managed_proxy_failure_status_size_and_cancel_do_not_fallback(){
 for (status,extra,expected) in [("403 Forbidden","","E_ACCESS_DENIED"),("407 Proxy Authentication Required","","E_MEDIA_PROXY_UNSUPPORTED"),("200 OK","Content-Encoding: gzip\r\n","E_DOCUMENT_INVALID")]{
 let(address,owner)=server(move|listener|{let mut socket=accept(&listener);head(&mut socket);response(&mut socket,status,extra,b"{}");});let env=Env::new();assert_eq!(env.fetch(WORK,address).err().unwrap(),expected);owner.join().unwrap();}
 let env=Env::new();let context=env.context();let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();let mut builds=0;
 let error=runtime.block_on(fetch_with(Target::parse(WORK).unwrap(),&context,|_|Ok(Route::Direct),|_|Ok(vec!["127.0.0.1:80".parse().unwrap()]),|_,_,_|{builds+=1;panic!("unsafe DNS answers must not connect")})).err().unwrap();assert_eq!(error,"E_URL_UNSAFE");assert_eq!(builds,0);
 let(address,owner)=server(|listener|{let mut socket=accept(&listener);head(&mut socket);thread::sleep(Duration::from_millis(250));});let env=Env::new();let control=env.control.clone();let cancel=thread::spawn(move||{thread::sleep(Duration::from_millis(60));control.cancel();});assert_eq!(env.fetch(WORK,address).err().unwrap(),"E_CANCELLED");cancel.join().unwrap();owner.join().unwrap();
}
#[test]fn managed_direct_page_uses_validated_pin_and_revalidates_each_hop(){
 let(address,owner)=server(|listener|{let mut a=accept(&listener);let first=head(&mut a);response(&mut a,"302 Found",&format!("Location: {WORK}?view=next\r\n"),b"");let mut b=accept(&listener);let second=head(&mut b);response(&mut b,"200 OK","",b"{}");(first,second)});
 let env=Env::new();let context=env.context();let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();let mut calls=0;
 let doc=runtime.block_on(fetch_with(Target::parse(WORK).unwrap(),&context,|_|Ok(Route::Direct),|_|{calls+=1;Ok(vec!["8.8.8.8:80".parse().unwrap()])},|url,route,addresses|{assert_eq!(route,&Route::Direct);assert_eq!(addresses,["8.8.8.8:80".parse::<SocketAddr>().unwrap()]);http::client_builder(url,route,&[address])})).unwrap();assert_eq!(calls,2);assert_eq!(doc.requests,2);assert!(!doc.any_proxy);let(a,b)=owner.join().unwrap();assert!(a.contains("Host: www.xiaohongshu.com")||a.contains("host: www.xiaohongshu.com"));assert!(b.contains("view=next"));
}

#[test]fn managed_document_limit_and_secure_cookie_excluded_on_http(){
 let (address,owner)=server(|listener|{let mut socket=accept(&listener);head(&mut socket);write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",DOCUMENT_LIMIT+1).unwrap();});let env=Env::new();assert_eq!(env.fetch(WORK,address).err().unwrap(),"E_DOCUMENT_LIMIT");owner.join().unwrap();
 let env=Env::new();let store=crate::browser_sessions::Store::new(env.root.path());
 store.apply(crate::browser_sessions::Operation::Authorize{site:"xiaohongshu.com".into(),source_id:"a".repeat(32),source_name:"Owned fixture".into(),grant_id:"b".repeat(32),replaces:None,cookies:vec![crate::browser_sessions::Cookie{domain:".xiaohongshu.com".into(),path:"/".into(),name:"fixture_secret".into(),value:"OWNED_SYNTHETIC_ONLY".into(),secure:true,http_only:true,host_only:false,expires:None}],skipped_partitioned:0}).unwrap();
 let auth=store.snapshot(WORK,env.root.path()).unwrap().unwrap();let mut context=env.context();context.authentication=Some(&auth);
 let (address,owner)=server(|listener|{let mut socket=accept(&listener);let request=head(&mut socket);response(&mut socket,"200 OK","",b"{}");request});let runtime=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();runtime.block_on(fetch_with(Target::parse(WORK).unwrap(),&context,|_|Ok(Route::Proxy(format!("http://{address}"))),|_|panic!("proxy DNS must remain delegated"),http::client_builder)).unwrap();
 let request=owner.join().unwrap().to_ascii_lowercase();assert!(!request.contains("cookie:")&&!request.contains("authorization:")&&!request.contains("owned_synthetic_only"));
}
