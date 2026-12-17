//! Показ файла или папки в Finder/Explorer (SES-07, CFG-04, EXP-07).

use std::path::Path;

use crate::model::{AppError, AppErrorCode};

/// Что показать: выделить элемент в его папке или открыть саму папку.
pub enum Reveal<'a> {
    Select(&'a Path),
    Open(&'a Path),
}

pub fn reveal(target: Reveal<'_>) -> Result<(), AppError> {
    let error = |e: std::io::Error| AppError::new(AppErrorCode::Io, e.to_string());
    let mut command;
    #[cfg(target_os = "macos")]
    {
        command = std::process::Command::new("open");
        match target {
            Reveal::Select(path) => command.arg("-R").arg(path),
            Reveal::Open(dir) => command.arg(dir),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command = std::process::Command::new("explorer");
        match target {
            // Explorer разбирает `/select,"путь"` сам: стандартное экранирование Rust ломает пути с пробелами.
            Reveal::Select(path) => command.raw_arg(format!("/select,\"{}\"", path.display())),
            Reveal::Open(dir) => command.arg(dir),
        };
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        command = std::process::Command::new("xdg-open");
        match target {
            Reveal::Select(path) => command.arg(path.parent().unwrap_or(path)),
            Reveal::Open(dir) => command.arg(dir),
        };
    }
    // Explorer возвращает ненулевой код и при успехе: ждём только запуска процесса.
    command.spawn().map(|_| ()).map_err(error)
}
