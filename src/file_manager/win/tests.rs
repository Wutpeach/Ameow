use super::*;
use std::{ffi::OsString, os::windows::ffi::OsStringExt};
use windows::Win32::System::Com::COINIT_MULTITHREADED;

#[test]
fn only_short_unambiguous_drive_paths_drop_the_prefix() {
    for dir in [r"D:\", r"C:\目录 空格\--作品 & # , %TEMP%", r"d:\a\"] {
        assert_eq!(plain_drive(Path::new(dir)), Some(dir));
        assert_eq!(plain_drive(Path::new(&format!(r"\\?\{dir}"))), Some(dir));
    }
    for raw in [
        r"\\server\share",
        r"\\?\UNC\server\share",
        r"\\?\Volume{abc}\dir",
        r"\\?\GLOBALROOT\Device\disk",
        r"\\?\C:relative",
        r"C:\a\..\b",
        r"C:\a\.\b",
        r"C:\a\\b",
        r"C:\a/b",
        r"C:\a\file:stream",
        r"C:\aux.tar.gz",
        r"C:\conin$",
        r"C:\LPT¹.txt",
        r"C:\com2 .log",
        r"C:\end.",
        r"C:\end ",
        "C:\\a\0b",
    ] {
        assert_eq!(plain_drive(Path::new(raw)), None, "{raw}");
        assert_eq!(
            plain_drive(Path::new(&format!(r"\\?\{raw}"))),
            None,
            "{raw}"
        );
    }
    let long = format!(r"\\?\D:\{}", "🐱".repeat(127));
    assert!(plain_drive(Path::new(&long)).is_none());
    let broken = OsString::from_wide(&[68, 58, 92, 0xd800]);
    assert!(plain_drive(Path::new(&broken)).is_none());
}

#[test]
fn fixed_folder_verb_holds_directory_and_never_retries_a_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("目录 空格 & # , %TEMP% --作品");
    fs::create_dir(&dir).unwrap();
    let saved = dir.canonicalize().unwrap();
    let expected = saved.to_str().unwrap().strip_prefix(r"\\?\").unwrap();
    let err = dispatch(
        &saved,
        |info| {
            assert_eq!(
                info.fMask,
                SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI
            );
            assert!(info.lpParameters.is_null());
            unsafe {
                assert_eq!(info.lpClass.to_string().unwrap(), "Folder");
                assert_eq!(info.lpVerb.to_string().unwrap(), "open");
                assert_eq!(info.lpFile.to_string().unwrap(), expected);
            }
            assert!(fs::rename(&dir, tmp.path().join("moved")).is_err());
            Err(io::ErrorKind::PermissionDenied.into())
        },
        |_| panic!("unexpected Explorer launch"),
    )
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    fs::remove_dir(&dir).unwrap();
    fs::write(&dir, b"replacement").unwrap();
    assert_rejected(&saved);
}

fn assert_rejected(path: &Path) {
    assert!(
        dispatch(
            path,
            |_| panic!("unexpected Shell verb"),
            |_| panic!("unexpected Explorer launch")
        )
        .is_err()
    );
}

#[test]
fn files_urls_devices_and_switches_never_reach_either_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["file.exe", "link.lnk", "site.url", "run.cmd", "file"] {
        let path = tmp.path().join(name);
        assert_rejected(&path);
        fs::write(&path, b"").unwrap();
        assert_rejected(&path);
    }
    for name in [
        "https://example.invalid",
        "shell:Downloads",
        r"\\.\PhysicalDrive0",
        r"/select,C:\",
        r"C:relative",
        r"..\relative",
    ] {
        assert_rejected(Path::new(name));
    }
}

#[test]
fn ordinary_directory_on_existing_sta_dispatches_once() {
    let tmp = tempfile::tempdir().unwrap();
    let mut called = false;
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let _apartment = Apartment;
    dispatch(
        tmp.path(),
        |info| {
            called = true;
            assert_eq!(
                unsafe { info.lpFile.to_string().unwrap() },
                tmp.path().to_str().unwrap()
            );
            Ok(())
        },
        |_| panic!("unexpected Explorer launch"),
    )
    .unwrap();
    assert!(called);
    assert_eq!(
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) },
        RPC_E_CHANGED_MODE
    );
}

#[test]
fn long_directory_keeps_the_exact_verbatim_argument() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("猫".repeat(125))
        .join("a".repeat(125));
    fs::create_dir_all(&path).unwrap();
    let mut called = false;
    dispatch(
        &path,
        |_| panic!("long path sent to Shell"),
        |arg| {
            called = true;
            assert_eq!(arg.as_os_str(), path.as_os_str());
            Ok(())
        },
    )
    .unwrap();
    assert!(called);
}

#[test]
fn existing_mta_preserves_original_argument_and_error() {
    let tmp = tempfile::tempdir().unwrap();
    let saved = tmp.path().canonicalize().unwrap();
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let _apartment = Apartment;
    let err = dispatch(
        &saved,
        |_| panic!("must not switch apartments"),
        |path| {
            assert_eq!(path.as_os_str(), saved.as_os_str());
            assert!(
                super::super::command(path)
                    .get_args()
                    .eq([saved.as_os_str()])
            );
            Err(io::ErrorKind::NotFound.into())
        },
    )
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}
