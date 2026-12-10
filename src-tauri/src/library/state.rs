//! Управляемое состояние библиотеки: последний принятый `scan_id` (D-18), отмена фоновых
//! задач, пул тегов, флаг открытого диалога.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rayon::ThreadPool;

use super::meta::build_pool;
use crate::model::{AppError, AppErrorCode};

struct Inner {
    /// Последний принятый `scan_id` (0 — ещё ничего не принято).
    accepted: u32,
    root: Option<String>,
    /// Флаг отмены текущих загрузки тегов и слежения.
    cancel: Arc<AtomicBool>,
}

pub struct LibraryState {
    inner: Mutex<Inner>,
    pool: Option<Arc<ThreadPool>>,
    dialog_open: AtomicBool,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self::new()
    }
}

fn superseded(scan_id: u32, accepted: u32) -> AppError {
    AppError::new(
        AppErrorCode::Superseded,
        format!("Запрос {scan_id} устарел: уже принят {accepted}"),
    )
}

/// Сбрасывает флаг открытого диалога при выходе из области видимости (в том числе если
/// колбэк диалога так и не вызван).
pub struct DialogGuard<'a>(&'a AtomicBool);

impl Drop for DialogGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl LibraryState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                accepted: 0,
                root: None,
                cancel: Arc::new(AtomicBool::new(false)),
            }),
            pool: build_pool(),
            dialog_open: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn pool(&self) -> Option<Arc<ThreadPool>> {
        self.pool.clone()
    }

    pub(crate) fn active_root(&self) -> Option<String> {
        self.lock().root.clone()
    }

    /// Быстрая проверка до всего остального: `scan_id` должен быть больше последнего принятого.
    pub fn check_fresh(&self, scan_id: u32) -> Result<(), AppError> {
        let accepted = self.lock().accepted;
        if scan_id <= accepted {
            return Err(superseded(scan_id, accepted));
        }
        Ok(())
    }

    /// Принимает `scan_id` (проверка повторяется под локом): отменяет предыдущие загрузку
    /// тегов и слежение, возвращает новый флаг отмены.
    pub fn accept(&self, scan_id: u32, root: Option<String>) -> Result<Arc<AtomicBool>, AppError> {
        let mut g = self.lock();
        if scan_id <= g.accepted {
            return Err(superseded(scan_id, g.accepted));
        }
        g.cancel.store(true, Ordering::Relaxed);
        g.accepted = scan_id;
        g.root = root;
        g.cancel = Arc::new(AtomicBool::new(false));
        Ok(Arc::clone(&g.cancel))
    }

    /// D-18: новая загрузка страницы — новая сессия UI. Отменяет загрузку тегов, слежение и
    /// опрос недоступного корня, счётчик принятых `scan_id` обнуляется.
    pub fn reset(&self) {
        let mut g = self.lock();
        g.cancel.store(true, Ordering::Relaxed);
        g.accepted = 0;
        g.root = None;
        g.cancel = Arc::new(AtomicBool::new(false));
    }

    /// `scan_id` всё ещё последний принятый (во время обхода мог прийти более новый).
    pub fn is_current(&self, scan_id: u32) -> bool {
        self.lock().accepted == scan_id
    }

    /// Помечает диалог выбора папки открытым. `None`, если он уже открыт.
    pub fn begin_dialog(&self) -> Option<DialogGuard<'_>> {
        (!self.dialog_open.swap(true, Ordering::SeqCst)).then_some(DialogGuard(&self.dialog_open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_cancels_previous() {
        let s = LibraryState::new();
        let ca = s.accept(1, None).unwrap();
        let cb = s.accept(2, None).unwrap();
        assert!(ca.load(Ordering::Relaxed));
        assert!(!cb.load(Ordering::Relaxed));
        assert!(s.is_current(2) && !s.is_current(1));
    }

    #[test]
    fn stale_and_equal_ids_are_superseded() {
        let s = LibraryState::new();
        assert_eq!(s.check_fresh(0).unwrap_err().code, AppErrorCode::Superseded);
        let c5 = s.accept(5, None).unwrap();
        for id in [5, 4, 1] {
            assert_eq!(
                s.check_fresh(id).unwrap_err().code,
                AppErrorCode::Superseded
            );
            assert_eq!(
                s.accept(id, None).unwrap_err().code,
                AppErrorCode::Superseded
            );
        }
        // Отклонённый запрос ничего не отменяет.
        assert!(!c5.load(Ordering::Relaxed));
        assert!(s.is_current(5));
        assert!(s.check_fresh(6).is_ok());
    }

    #[test]
    fn accept_rechecks_under_lock() {
        // Между check_fresh и accept мог прийти более новый запрос.
        let s = LibraryState::new();
        assert!(s.check_fresh(3).is_ok());
        s.accept(4, None).unwrap();
        assert_eq!(
            s.accept(3, None).unwrap_err().code,
            AppErrorCode::Superseded
        );
        assert!(s.is_current(4));
    }

    #[test]
    fn reset_cancels_and_restarts_counter() {
        let s = LibraryState::new();
        let c = s.accept(7, Some("library".into())).unwrap();
        assert_eq!(s.active_root().as_deref(), Some("library"));
        s.reset();
        assert!(c.load(Ordering::Relaxed), "фоновые задачи отменены");
        assert!(!s.is_current(7));
        assert!(s.active_root().is_none());
        // Новая страница начинает с 1; старые запросы в полёте не проходят is_current.
        assert!(s.check_fresh(1).is_ok());
        let c1 = s.accept(1, None).unwrap();
        assert!(!c1.load(Ordering::Relaxed));
        assert!(s.is_current(1));
        // Повторный сброс без принятых запросов безопасен.
        s.reset();
        s.reset();
        assert!(c1.load(Ordering::Relaxed));
        assert!(s.accept(1, None).is_ok());
    }

    #[test]
    fn dialog_guard_is_exclusive_and_resets() {
        let s = LibraryState::new();
        let g = s.begin_dialog().expect("первый вход");
        assert!(s.begin_dialog().is_none());
        drop(g);
        assert!(s.begin_dialog().is_some());
    }
}
