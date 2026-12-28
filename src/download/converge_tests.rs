use super::*;

#[test]
fn retired_gallery_selection_and_history_are_read_without_activation_or_rewrite() {
    use contract::Downloader;
    let root=tempfile::tempdir().unwrap();
    let old=serde_json::json!({"policy":"user_selected","version":"2026.11.23","gallery_version":"obsolete-unvalidated-value","downloader":"gallery_dl","previous":{"policy":"follow_ameow","version":null,"gallery_version":"1.32.20","downloader":"gallery_dl"}});
    let bytes=serde_json::to_vec(&old).unwrap();
    let path=root.path().join("runtime-selection.json");fs::write(&path,&bytes).unwrap();
    let selected=runtime_update::Selection::load(root.path()).unwrap();
    assert_eq!(selected.version_for(Downloader::YtDlp),Some("2026.11.23"));
    assert_eq!(selected.version_for(Downloader::GalleryDl),None);
    assert_eq!(selected.downloader,Downloader::YtDlp);
    assert_eq!(selected.previous.as_ref().unwrap().downloader,Downloader::GalleryDl);
    assert_eq!(fs::read(path).unwrap(),bytes);
    let checker=upstream::UpstreamChecker::with_root(root.path().into());
    assert!(!checker.request_for(Downloader::GalleryDl,false));
    assert!(!checker.snapshot_for(Downloader::GalleryDl).worker_running);
    assert!(upstream::query_release(Downloader::GalleryDl).is_err());
    let historic:preparation::RuntimeComponent=serde_json::from_str("\"GalleryDl\"").unwrap();
    assert_eq!(historic.label(),"gallery-dl");
}

#[test]
fn current_requirements_exclude_retired_tools_and_former_gallery_stays_generic() {
    let all=composition::requirements();
    assert!(!all.contains("gallery-dl.exe"));
    assert!(composition::preparation_groups(&all).iter().all(|group|!group.contains("gallery-dl.exe")));
    let output=tempfile::tempdir().unwrap();
    for url in ["https://imgur.com/a/abcde","https://bsky.app/profile/owned.test/post/123","https://weibo.com/1234567890/AbCdE"] {
        let accepted=request::Accepted::new(request::DownloadIntent{url:url.into(),quality:request::Quality::Highest,output_dir:output.path().into(),encoding:Default::default(),clip:None}).unwrap();
        assert!(matches!(accepted.object,request::Object::Generic{..}));
        use adapter::DownloaderAdapter;
        let adapter=adapters::automatic::AutomaticAdapter::new(all.clone());
        let tools=adapter.requirements_for(&accepted,false);
        assert!(!tools.contains("gallery-dl.exe"));assert!(tools.contains("yt-dlp.exe"));
    }
}
