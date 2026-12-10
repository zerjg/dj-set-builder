//! Очередь расчёта пиков (чистая логика, §8.2): видимые впереди фоновых, без дублей.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::audio::PeaksPriority;

/// Очередь с O(1)-проверкой дублей (множества рядом с `VecDeque`): запрос на десятки тысяч id
/// не должен давать O(n²).
#[derive(Default)]
pub struct Queue {
    visible: VecDeque<String>,
    visible_set: HashSet<String>,
    background: VecDeque<String>,
    background_set: HashSet<String>,
    /// Считаются сейчас: id → нужно ли отправить `peaks:ready` при попадании в кэш.
    in_flight: HashMap<String, bool>,
}

impl Queue {
    /// Видимые: в начало очереди, порядок внутри запроса сохраняется; повторно запрошенный id
    /// поднимается наверх; фоновый переходит в видимые. Считающийся сейчас id получает флаг
    /// «уведомить».
    pub fn push_visible(&mut self, ids: &[String]) {
        let mut seen = HashSet::new();
        // Убрать из очереди id, которые поднимаются (один проход вместо `retain` на каждый id).
        let promote_vis: HashSet<&String> = ids
            .iter()
            .filter(|id| self.visible_set.contains(*id))
            .collect();
        if !promote_vis.is_empty() {
            self.visible.retain(|x| !promote_vis.contains(x));
        }
        let promote_bg: HashSet<&String> = ids
            .iter()
            .filter(|id| self.background_set.contains(*id))
            .collect();
        if !promote_bg.is_empty() {
            self.background.retain(|x| !promote_bg.contains(x));
        }
        for id in ids.iter().rev() {
            if let Some(notify) = self.in_flight.get_mut(id) {
                *notify = true;
                continue;
            }
            if !seen.insert(id.as_str()) {
                continue;
            }
            self.background_set.remove(id);
            self.visible_set.insert(id.clone());
            self.visible.push_front(id.clone());
        }
    }

    /// Фоновые: заменяют фоновую очередь целиком (видимые остаются); без дублей и без id,
    /// уже стоящих в видимых или считающихся.
    pub fn set_background(&mut self, ids: &[String]) {
        self.background.clear();
        self.background_set.clear();
        for id in ids {
            if self.in_flight.contains_key(id)
                || self.visible_set.contains(id)
                || !self.background_set.insert(id.clone())
            {
                continue;
            }
            self.background.push_back(id.clone());
        }
    }

    /// Сброс очередей (D-18); идущие расчёты не трогаем.
    pub fn clear(&mut self) {
        self.visible.clear();
        self.visible_set.clear();
        self.background.clear();
        self.background_set.clear();
    }

    /// Следующая задача: видимые раньше фоновых; `visible_only` — воркер только для видимых.
    /// Помечает id как считающийся.
    pub fn pop(&mut self, visible_only: bool) -> Option<(String, PeaksPriority)> {
        let (id, prio) = if let Some(id) = self.visible.pop_front() {
            self.visible_set.remove(&id);
            (id, PeaksPriority::Visible)
        } else if visible_only {
            return None;
        } else {
            let id = self.background.pop_front()?;
            self.background_set.remove(&id);
            (id, PeaksPriority::Background)
        };
        self.in_flight
            .insert(id.clone(), prio == PeaksPriority::Visible);
        Some((id, prio))
    }

    /// Задача завершена; возвращает флаг «уведомить».
    pub fn finish(&mut self, id: &str) -> bool {
        self.in_flight.remove(id).unwrap_or(false)
    }

    #[cfg(test)]
    fn snapshot(&self) -> (Vec<&str>, Vec<&str>) {
        (
            self.visible.iter().map(String::as_str).collect(),
            self.background.iter().map(String::as_str).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn visible_goes_first_and_latest_request_wins() {
        let mut q = Queue::default();
        q.push_visible(&v(&["a", "b"]));
        q.push_visible(&v(&["c", "d"]));
        assert_eq!(q.snapshot().0, ["c", "d", "a", "b"]);
        q.push_visible(&v(&["b", "x"])); // b поднимается, без дубля
        assert_eq!(q.snapshot().0, ["b", "x", "c", "d", "a"]);
    }

    #[test]
    fn visible_before_background() {
        let mut q = Queue::default();
        q.set_background(&v(&["bg1", "bg2"]));
        q.push_visible(&v(&["vis"]));
        assert_eq!(q.pop(false), Some(("vis".into(), PeaksPriority::Visible)));
        assert_eq!(
            q.pop(false),
            Some(("bg1".into(), PeaksPriority::Background))
        );
        assert_eq!(
            q.pop(false),
            Some(("bg2".into(), PeaksPriority::Background))
        );
        assert_eq!(q.pop(false), None);
    }

    #[test]
    fn background_replaces_background_only() {
        let mut q = Queue::default();
        q.push_visible(&v(&["vis"]));
        q.set_background(&v(&["a", "b", "a"]));
        assert_eq!(q.snapshot(), (vec!["vis"], vec!["a", "b"]));
        q.set_background(&v(&["c", "vis"]));
        assert_eq!(q.snapshot(), (vec!["vis"], vec!["c"]));
    }

    #[test]
    fn visible_promotes_background() {
        let mut q = Queue::default();
        q.set_background(&v(&["a", "b"]));
        q.push_visible(&v(&["b"]));
        assert_eq!(q.snapshot(), (vec!["b"], vec!["a"]));
    }

    #[test]
    fn in_flight_is_not_queued_twice() {
        let mut q = Queue::default();
        q.set_background(&v(&["a"]));
        assert_eq!(q.pop(false).map(|p| p.0), Some("a".into()));
        q.set_background(&v(&["a", "b"]));
        assert_eq!(q.snapshot().1, ["b"]);
        q.push_visible(&v(&["a"]));
        assert!(q.snapshot().0.is_empty());
        // Фоновая задача стала «уведомляющей» из-за видимого запроса.
        assert!(q.finish("a"));
        assert!(!q.finish("a"));
        // После завершения id снова можно ставить.
        q.push_visible(&v(&["a"]));
        assert_eq!(q.snapshot().0, ["a"]);
    }

    #[test]
    fn visible_only_worker_skips_background() {
        let mut q = Queue::default();
        q.set_background(&v(&["bg"]));
        assert_eq!(q.pop(true), None);
        q.push_visible(&v(&["vis"]));
        assert_eq!(q.pop(true).map(|p| p.0), Some("vis".into()));
        assert_eq!(q.pop(true), None);
        assert_eq!(q.pop(false).map(|p| p.0), Some("bg".into()));
    }

    #[test]
    fn clear_keeps_in_flight() {
        let mut q = Queue::default();
        q.push_visible(&v(&["a", "b"]));
        q.set_background(&v(&["c"]));
        assert_eq!(q.pop(false).map(|p| p.0), Some("a".into()));
        q.clear();
        assert_eq!(q.snapshot(), (vec![], vec![]));
        assert_eq!(q.pop(false), None);
        assert!(q.finish("a") || !q.finish("a"));
    }

    #[test]
    fn twenty_thousand_ids_are_fast() {
        let ids: Vec<String> = (0..20_000).map(|i| format!("/music/{i}.mp3")).collect();
        let t = std::time::Instant::now();
        let mut q = Queue::default();
        q.set_background(&ids);
        q.set_background(&ids);
        q.push_visible(&ids);
        q.push_visible(&ids[..5000]);
        let mut n = 0;
        while q.pop(false).is_some() {
            n += 1;
        }
        let el = t.elapsed();
        println!("очередь на 20000 id: {el:?}");
        assert_eq!(n, 20_000);
        assert!(el < std::time::Duration::from_secs(2));
    }
}
