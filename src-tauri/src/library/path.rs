//! Нормализация путей (D-17): `TrackId` — абсолютный путь после лексической нормализации.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};

/// Приводит путь к виду `TrackId` (D-17): абсолютный, без `.` и `..`, без завершающего
/// разделителя, с нативными разделителями. На Windows — без `\\?\` (`\\?\UNC\` → `\\`),
/// буква диска заглавная. Unicode-форма не меняется, символические ссылки не разрешаются.
pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute: PathBuf = if path.is_absolute() || path.has_root() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };

    let mut out = PathBuf::new();
    // Сколько обычных компонентов лежит выше корня/префикса (чтобы `..` не вышел за корень).
    let mut depth = 0usize;
    let mut anchored = false;

    for comp in absolute.components() {
        match comp {
            Component::Prefix(p) => {
                out.push(prefix_to_os(p.kind()));
                anchored = true;
            }
            Component::RootDir => {
                out.push(Component::RootDir.as_os_str());
                anchored = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if depth > 0 {
                    out.pop();
                    depth -= 1;
                } else if !anchored {
                    out.push("..");
                }
            }
            Component::Normal(name) => {
                out.push(name);
                depth += 1;
            }
        }
    }
    out
}

/// Префикс в «пользовательском» виде: без `\\?\`, диск заглавный, UNC как `\\server\share`.
fn prefix_to_os(prefix: Prefix<'_>) -> OsString {
    match prefix {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
            let letter = (d as char).to_ascii_uppercase();
            OsString::from(format!("{letter}:"))
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let mut s = OsString::from(r"\\");
            s.push(server);
            s.push(r"\");
            s.push(share);
            s
        }
        Prefix::Verbatim(name) => name.to_os_string(),
        Prefix::DeviceNS(name) => {
            let mut s = OsString::from(r"\\.\");
            s.push(name);
            s
        }
    }
}

/// Строковый `TrackId` для пути. `None`, если путь не является валидным UTF-8
/// (такие файлы пропускаются при сканировании).
pub fn path_to_id(path: &Path) -> Option<String> {
    normalize_path(path).to_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_becomes_absolute() {
        let n = normalize_path(Path::new("some/rel"));
        assert!(n.is_absolute());
        assert!(n.ends_with("some/rel"));
    }

    #[test]
    fn prefix_conversion_is_cross_platform() {
        assert_eq!(prefix_to_os(Prefix::VerbatimDisk(b'c')), "C:");
        assert_eq!(prefix_to_os(Prefix::Disk(b'd')), "D:");
        assert_eq!(
            prefix_to_os(Prefix::VerbatimUNC("srv".as_ref(), "share".as_ref())),
            r"\\srv\share"
        );
    }

    #[test]
    fn unicode_form_is_preserved() {
        // NFD: «й» = и + U+0306.
        let nfd = "/Музыка/Разогрев/\u{0438}\u{0306}.mp3";
        let n = normalize_path(Path::new(nfd));
        let _ = n; // на Windows путь без диска — не абсолютный, проверка ниже только для Unix
        #[cfg(unix)]
        assert_eq!(n.to_str(), Some(nfd));
    }

    #[cfg(unix)]
    mod unix {
        use super::*;

        fn n(s: &str) -> String {
            normalize_path(Path::new(s)).to_str().unwrap().to_owned()
        }

        #[test]
        fn removes_dots_and_trailing_slash() {
            assert_eq!(n("/a/./b/../c/"), "/a/c");
            assert_eq!(n("/a//b"), "/a/b");
            assert_eq!(n("/"), "/");
            assert_eq!(n("/.."), "/");
            assert_eq!(n("/a/../../b"), "/b");
        }

        #[test]
        fn keeps_spaces_and_cyrillic() {
            assert_eq!(n("/Users/и/Музыка/Peak Time/"), "/Users/и/Музыка/Peak Time");
        }

        #[test]
        fn does_not_resolve_symlinks() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target");
            std::fs::create_dir(&target).unwrap();
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert_eq!(normalize_path(&link), link);
        }

        #[test]
        fn invalid_utf8_has_no_id() {
            use std::os::unix::ffi::OsStrExt;
            let p = Path::new(std::ffi::OsStr::from_bytes(b"/a/\xff.mp3"));
            assert_eq!(path_to_id(p), None);
        }
    }

    #[cfg(windows)]
    mod windows {
        use super::*;

        fn n(s: &str) -> String {
            normalize_path(Path::new(s)).to_str().unwrap().to_owned()
        }

        #[test]
        fn strips_verbatim_and_uppercases_drive() {
            assert_eq!(n(r"\\?\c:\Music\Set"), r"C:\Music\Set");
            assert_eq!(n(r"c:\Music\Set\"), r"C:\Music\Set");
            assert_eq!(n(r"C:/Music/./Set/../Set2"), r"C:\Music\Set2");
        }

        #[test]
        fn unc() {
            assert_eq!(n(r"\\?\UNC\srv\share\Music"), r"\\srv\share\Music");
            assert_eq!(n(r"\\srv\share\a\..\b"), r"\\srv\share\b");
        }

        #[test]
        fn drive_root_and_cyrillic() {
            assert_eq!(n(r"d:\"), r"D:\");
            assert_eq!(n(r"d:\Музыка\Разогрев\"), r"D:\Музыка\Разогрев");
        }
    }
}
