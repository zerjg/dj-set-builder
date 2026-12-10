//! Управляемое состояние библиотеки: счётчик `scan_id`, отмена, слежение, пул тегов.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rayon::ThreadPool;

use super::meta::build_pool;
use super::watch::Watcher;

struct Inner {
    scan_id: u32,
    cancel: Arc<AtomicBool>,
    watcher: Option<Watcher>,
}

pub struct LibraryState {
    inner: Mutex<Inner>,
    pool: Option<Arc<ThreadPool>>,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                scan_id: 0,
                cancel: Arc::new(AtomicBool::new(false)),
                watcher: None,
            }),
            pool: build_pool(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn pool(&self) -> Option<Arc<ThreadPool>> {
        self.pool.clone()
    }

    /// Начинает новое сканирование: отменяет предыдущие загрузку тегов и слежение,
    /// возвращает новый `scan_id` и флаг отмены.
    pub fn begin(&self) -> (u32, Arc<AtomicBool>) {
        let mut g = self.lock();
        g.cancel.store(true, Ordering::Relaxed);
        g.watcher = None;
        g.scan_id = g.scan_id.wrapping_add(1).max(1);
        g.cancel = Arc::new(AtomicBool::new(false));
        (g.scan_id, Arc::clone(&g.cancel))
    }

    pub fn is_current(&self, scan_id: u32) -> bool {
        self.lock().scan_id == scan_id
    }

    pub fn set_watcher(&self, scan_id: u32, watcher: Watcher) {
        let mut g = self.lock();
        if g.scan_id == scan_id {
            g.watcher = Some(watcher);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_cancels_previous() {
        let s = LibraryState::new();
        let (a, ca) = s.begin();
        let (b, cb) = s.begin();
        assert!(b > a);
        assert!(ca.load(Ordering::Relaxed));
        assert!(!cb.load(Ordering::Relaxed));
        assert!(s.is_current(b) && !s.is_current(a));
    }
}
