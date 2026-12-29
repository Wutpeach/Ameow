use super::*;
use std::{ffi::OsString, os::windows::ffi::OsStringExt};
use windows::Win32::System::Com::COINIT_MULTITHREADED;

// The injected boundary replaces the only OS open call. No shares or windows are used.
fn assert_folder(raw: &Path, expected: &Path) {
    let mut calls = 0;
    dispatch(raw, |info| {
        calls += 1;
        assert_eq!(info.fMask, SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC);
        assert!(info.lpParameters.is_null());
        unsafe {
            assert_eq!(info.lpClass.to_string().unwrap(), "Folder");
            assert_eq!(info.lpVerb.to_string().unwrap(), "open");
            assert_eq!(
                info.lpFile.as_wide(),
                expected.as_os_str().encode_wide().collect::<Vec<_>>()
            );
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(calls, 1);
}

#[test]
fn plain_and_saved_paths_reach_the_same_folder_verb_without_probing() {
    for (raw, expected) in [
        (r"\\missing.invalid\share", r"\\missing.invalid\share\"),
        (
            r"\\?\UNC\missing.invalid\share\目录 & # , %TEMP%",
            r"\\missing.invalid\share\目录 & # , %TEMP%\",
        ),
        (
            r"\\?\UNC\missing.invalid\share\",
            r"\\missing.invalid\share\",
        ),
        (r"Q:\missing\--作品", r"Q:\missing\--作品\"),
        (r"\\?\C:\目录 空格", r"C:\目录 空格\"),
        (r"C:\", r"C:\"),
        (r"C:\stale.exe", r"C:\stale.exe\"),
        (r"C:\stale.lnk", r"C:\stale.lnk\"),
    ] {
        assert_folder(Path::new(raw), Path::new(expected));
    }
}

#[test]
fn verbatim_only_names_keep_their_prefix_and_code_units() {
    for raw in [
        r"\\?\UNC\missing.invalid\share\tail.",
        r"\\?\C:\tail ",
        r"\\?\C:\LPT¹.txt",
        r"\\?\C:\AUX.tar.gz",
    ] {
        assert_folder(Path::new(raw), Path::new(&format!(r"{raw}\")));
    }
    let long = format!(r"\\?\UNC\missing.invalid\share\{}\", "猫".repeat(245));
    assert_folder(Path::new(&long), Path::new(&long));
    let broken = OsString::from_wide(&[68, 58, 92, 0xd800, 92]);
    assert_folder(Path::new(&broken), Path::new(&broken));
}

#[test]
fn non_filesystem_input_never_reaches_shell() {
    for raw in [
        "https://example.invalid",
        "shell:Downloads",
        r"\\.\PhysicalDrive0",
        r"\\?\GLOBALROOT\Device\disk",
        r"/select,C:\",
        r"C:relative",
        r"..\relative",
        r"\\missing.invalid",
        r"\\?\UNC\missing.invalid",
        "C:\\a\0b",
    ] {
        assert_eq!(
            dispatch(Path::new(raw), |_| panic!("{raw}"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn existing_mta_dispatches_once_and_returns_the_shell_error() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let _apartment = Apartment;
    let mut calls = 0;
    let err = dispatch(Path::new(r"\\?\UNC\missing.invalid\offline"), |info| {
        calls += 1;
        assert_eq!(
            unsafe { info.lpFile.to_string().unwrap() },
            r"\\missing.invalid\offline\"
        );
        Err(io::ErrorKind::PermissionDenied.into())
    })
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(calls, 1);
}
