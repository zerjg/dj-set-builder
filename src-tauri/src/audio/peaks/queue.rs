//! Очередь расчёта пиков (чистая логика, §8.2): видимые впереди фоновых, без дублей.

use std::collections::{HashMap, VecDeque};

use crate::audio::PeaksPriority;

#[derive(Default)]
pub struct Queue {
    visible: VecDeque<String>,
    background: VecDeque<String>,
    /// Считаются сейчас: id → нужно ли отправить `peaks:ready` при попадании в кэш.
    in_flight: HashMap<String, bool>,
}

impl Queue {
    /// Видимые: в начало очереди, порядок внутри запроса сохраняется; повторно запрошенный id
    /// поднимается наверх; фоновый переходит в видимые. Считающийся сейчас id получает флаг
    /// «уведомить».
    pub fn push_visible(&mut self, ids: &[String]) {
        for id in ids.iter().rev() {
            if let Some(notify) = self.in_flight.get_mut(id) {
                *notify = true;
                continue;
            }
            self.visible.retain(|x| x != id);
            self.background.retain(|x| x != id);
            self.visible.push_front(id.clone());
        }
    }

    /// Фоновые: заменяют фоновую очередь целиком (видимые остаются); без дублей и без id,
    /// уже стоящих в видимых или считающихся.
    pub fn set_background(&mut self, ids: &[String]) {
        self.background.clear();
        for id in ids {
            if self.in_flight.contains_key(id)
                || self.visible.contains(id)
                || self.background.contains(id)
            {
                continue;
            }
            self.background.push_back(id.clone());
        }
    }

    /// Следующая задача: видимые раньше фоновых. Помечает id как считающийся.
    pub fn pop(&mut self) -> Option<(String, PeaksPriority)> {
        let (id, prio) = if let Some(id) = self.visible.pop_front() {
            (id, PeaksPriority::Visible)
        } else {
            (self.background.pop_front()?, PeaksPriority::Background)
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
        assert_eq!(q.pop(), Some(("vis".into(), PeaksPriority::Visible)));
        assert_eq!(q.pop(), Some(("bg1".into(), PeaksPriority::Background)));
        assert_eq!(q.pop(), Some(("bg2".into(), PeaksPriority::Background)));
        assert_eq!(q.pop(), None);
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
        assert_eq!(q.pop().map(|p| p.0), Some("a".into()));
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
}
