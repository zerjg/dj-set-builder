//! Нормализация путей (D-17): `TrackId` — абсолютный путь после лексической нормализации.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};

/// Приводит путь к виду `TrackId` (D-17): абсолютный, без `.` и `..`, без завершающего
/// разделителя, с нативными разделителями. На Windows `\\?\C:\…` → `C:\…`, `\\?\UNC\srv\share\…` →
/// `\\srv\share\…`, буква диска заглавная; прочие verbatim-пути (`\\?\Volume{GUID}\…`) и
/// `\\.\…` остаются как есть. Unicode-форма не меняется, символические ссылки не разрешаются.
pub fn normalize_path(path: &Path) -> PathBuf {
    // `std::path::absolute` не обращается к ФС и на Windows корректно разбирает `\foo` (текущий
    // диск) и `C:foo` (текущая папка диска C). Лексическая нормализация идёт после неё.
    let absolute: PathBuf = match std::path::absolute(path) {
        Ok(p) => p,
        Err(_) => match std::env::current_dir() {
            Ok(cwd) if !path.has_root() => cwd.join(path),
            _ => path.to_path_buf(),
        },
    };

    // Verbatim (кроме диска и UNC) и `\\.\` не нормализуются: там `.`/`..` — обычные имена.
    if let Some(Component::Prefix(p)) = absolute.components().next() {
        if is_opaque_prefix(p.kind()) {
            return absolute;
        }
    }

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

/// Префиксы, которые оставляем без изменений.
fn is_opaque_prefix(prefix: Prefix<'_>) -> bool {
    matches!(prefix, Prefix::Verbatim(_) | Prefix::DeviceNS(_))
}

/// Префикс в «пользовательском» виде: `\\?\C:` → `C:`, `\\?\UNC\srv\share` → `\\srv\share`,
/// диск заглавный. Остальные verbatim-префиксы сохраняются с `\\?\`.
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
        Prefix::Verbatim(name) => {
            let mut s = OsString::from(r"\\?\");
            s.push(name);
            s
        }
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

/// Сравнивает каталог с реальными предками назначения. На APFS firmlink может
/// давать разные канонические имена одного и того же каталога (NFR-06).
pub(crate) fn is_same_or_under(path: &Path, root: &Path) -> bool {
    let path = normalize_path(path);
    let root = normalize_path(root);
    #[cfg(windows)]
    let lexical_match = path.ancestors().any(|ancestor| {
        ancestor.to_string_lossy().to_lowercase() == root.to_string_lossy().to_lowercase()
    });
    #[cfg(not(windows))]
    let lexical_match = path.starts_with(&root);

    if lexical_match {
        return true;
    }
    let Ok(library) = same_file::Handle::from_path(&root) else {
        return false;
    };
    path.ancestors().any(|ancestor| {
        same_file::Handle::from_path(ancestor).is_ok_and(|handle| handle == library)
    })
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
        assert_eq!(
            prefix_to_os(Prefix::Verbatim("Volume{1234}".as_ref())),
            r"\\?\Volume{1234}"
        );
        assert_eq!(prefix_to_os(Prefix::DeviceNS("COM1".as_ref())), r"\\.\COM1");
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
        fn recognizes_a_library_through_another_path_to_its_directory() {
            let dir = tempfile::tempdir().unwrap();
            let library = dir.path().join("Музыка");
            let alias = dir.path().join("alias");
            std::fs::create_dir(&library).unwrap();
            std::os::unix::fs::symlink(&library, &alias).unwrap();
            assert!(is_same_or_under(
                &alias.join("новая-папка/сет.m3u8"),
                &library
            ));
            assert!(!is_same_or_under(
                &dir.path().join("соседняя-папка"),
                &library
            ));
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
        fn verbatim_volume_and_device_are_kept() {
            assert_eq!(
                n(r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Music\Set"),
                r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Music\Set"
            );
            assert_eq!(n(r"\\.\COM1"), r"\\.\COM1");
        }

        #[test]
        fn rooted_without_drive_and_drive_relative() {
            // `\foo` — на текущем диске, `C:foo` — относительно текущей папки диска C.
            let cwd = std::env::current_dir().unwrap();
            let cwd_s = cwd.to_str().unwrap();
            let drive = cwd_s[..2].to_ascii_uppercase();
            let drive = drive.as_str();
            let r = n(r"\foo\bar");
            assert!(r.starts_with(drive) && r.ends_with(r"\foo\bar"), "{r}");
            let d = n(&format!("{drive}rel\\x"));
            assert!(d.starts_with(drive), "{d}");
            assert!(d.ends_with(r"rel\x"), "{d}");
            assert!(Path::new(&d).is_absolute());
        }

        #[test]
        fn drive_root_and_cyrillic() {
            assert_eq!(n(r"d:\"), r"D:\");
            assert_eq!(n(r"d:\Музыка\Разогрев\"), r"D:\Музыка\Разогрев");
        }
    }
}
