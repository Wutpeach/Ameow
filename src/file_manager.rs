use std::{io, path::Path};

#[cfg(windows)]
mod win;

/// Show and open ordinary Windows paths without changing verbatim-only names.
pub fn display_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix(r"\\?\") else {
        return path.to_owned();
    };
    // Removing the prefix must not change Win32 normalization or length semantics.
    if path.encode_utf16().count() >= 260 {
        return path.to_owned();
    }
    let plain = |tail: &str| {
        let mut parts = tail.split('\\').peekable();
        while let Some(part) = parts.next() {
            if part.is_empty() {
                if parts.peek().is_some() {
                    return false;
                }
                continue;
            }
            if part.ends_with(['.', ' '])
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"/|?*".contains(c))
            {
                return false;
            }
            let stem = part
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            if matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && matches!(
                    &stem[3..],
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                ))
            {
                return false;
            }
        }
        true
    };
    let bytes = rest.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && plain(&rest[3..])
    {
        return rest.to_owned();
    }
    if rest
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("UNC\\"))
    {
        let unc = &rest[4..];
        let mut parts = unc.split('\\');
        let valid = |part: &str| !part.is_empty() && part != "." && part != "..";
        if parts.next().is_some_and(valid) && parts.next().is_some_and(valid) && plain(unc) {
            return format!(r"\\{unc}");
        }
    }
    path.to_owned()
}

#[cfg(target_os = "macos")]
fn command(path: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("/usr/bin/open");
    // Keep directory syntax even if the saved path has since been replaced by a file.
    command.arg("--").arg(path.join(""));
    command
}

/// Call on a background owner; each surface retains its eligibility and feedback.
pub fn open_directory(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    return win::open(path);
    #[cfg(target_os = "macos")]
    {
        let mut command = command(path);
        if command.status()?.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                "System file manager exited unsuccessfully",
            ))
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn directory_is_one_exact_argument_without_shell_interpretation() {
        let path = Path::new("/Users/Shared/目录 空格/--作品");
        let command = command(path);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
        assert_eq!(args, [OsStr::new("--"), OsStr::new("/Users/Shared/目录 空格/--作品/")]);
        for root in ["/", "/Volumes/Media/"] {
            assert_eq!(super::command(Path::new(root)).get_args().nth(1), Some(OsStr::new(root)));
        }
    }

    #[test]
    fn directory_argument_rejects_replacement_file_at_filesystem_boundary() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("output");
        std::fs::create_dir(&path).unwrap();
        let open = command(&path);
        let arg = Path::new(open.get_args().nth(1).unwrap());
        assert!(arg.is_absolute() && arg.is_dir());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, b"ordinary file").unwrap();
        assert_eq!(arg.metadata().unwrap_err().kind(), io::ErrorKind::NotADirectory);
    }
}
