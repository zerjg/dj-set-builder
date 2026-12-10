//! Проверка геометрии окна после восстановления состояния (UI-05).
//!
//! Плагин window-state восстанавливает размер без оглядки на мониторы, а позицию
//! — только если окно хоть чем-то пересекается с монитором (даже нижним углом).
//! Здесь проверяется, что полоса заголовка окна достижима мышью, иначе окно
//! уменьшается до рабочей области монитора и центрируется.
//!
//! Вся геометрия — в физических пикселях; логика не зависит от Tauri и
//! покрыта unit-тестами.

use tauri::{Manager, Runtime, WebviewWindow};

/// Высота полосы заголовка в логических пикселях.
pub const TITLE_BAR_LOGICAL_PX: f64 = 40.0;
/// Минимальная ширина видимой части полосы заголовка в логических пикселях.
pub const MIN_VISIBLE_WIDTH_LOGICAL_PX: f64 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl Rect {
    pub fn new(x: i64, y: i64, w: i64, h: i64) -> Self {
        Self { x, y, w, h }
    }

    fn right(&self) -> i64 {
        self.x + self.w
    }

    fn bottom(&self) -> i64 {
        self.y + self.h
    }

    /// Пересечение; `None`, если оно пусто.
    fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }
}

/// Полоса заголовка окна `win` достижима хотя бы в одной рабочей области:
/// по высоте видно не меньше половины полосы (допуск на вылет рамки окна за
/// монитор: на Windows это ≈8 px при 100 %, а полоса — 40 px, то есть допуск
/// масштабируется вместе с DPI), а по ширине — не меньше
/// `min(100 лог. px, ширина окна)`.
pub fn title_bar_reachable(win: Rect, work_areas: &[Rect], scale: f64) -> bool {
    let bar_h = ((TITLE_BAR_LOGICAL_PX * scale).round() as i64).min(win.h);
    let need_w = ((MIN_VISIBLE_WIDTH_LOGICAL_PX * scale).round() as i64).min(win.w);
    if win.w <= 0 || bar_h <= 0 {
        return false;
    }
    let min_h = (bar_h + 1) / 2;
    let bar = Rect::new(win.x, win.y, win.w, bar_h);
    work_areas.iter().any(|area| {
        bar.intersection(area)
            .is_some_and(|i| i.h >= min_h && i.w >= need_w)
    })
}

/// Ограничивает размер окна рабочей областью.
pub fn clamp_size(size: (i64, i64), area: Rect) -> (i64, i64) {
    (size.0.min(area.w), size.1.min(area.h))
}

/// Левый верхний угол окна размера `size`, отцентрированного в `area`.
pub fn centered_origin(size: (i64, i64), area: Rect) -> (i64, i64) {
    (
        area.x + (area.w - size.0) / 2,
        area.y + (area.h - size.1) / 2,
    )
}

/// Результат проверки: куда поставить окно (внешние размеры и позиция).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub position: (i64, i64),
    pub size: (i64, i64),
}

/// Возвращает `None`, если окно можно оставить как есть, иначе — новое
/// положение внутри `target`.
pub fn fix_placement(
    win: Rect,
    work_areas: &[Rect],
    target: Rect,
    scale: f64,
) -> Option<Placement> {
    if title_bar_reachable(win, work_areas, scale) {
        return None;
    }
    let size = clamp_size((win.w, win.h), target);
    Some(Placement {
        position: centered_origin(size, target),
        size,
    })
}

fn area_rect(area: &tauri::PhysicalRect<i32, u32>) -> Rect {
    Rect::new(
        area.position.x as i64,
        area.position.y as i64,
        area.size.width as i64,
        area.size.height as i64,
    )
}

/// Проверяет окно после восстановления состояния и показывает его.
pub fn ensure_visible<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    // Развёрнутое/полноэкранное окно не трогаем: на Windows его рамка выходит
    // за монитор, а set_size/set_position сняли бы флаг «развёрнуто».
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return Ok(());
    }
    let monitors = window.available_monitors()?;
    let areas: Vec<Rect> = monitors.iter().map(|m| area_rect(m.work_area())).collect();
    let pos = window.outer_position()?;
    let outer = window.outer_size()?;
    let inner = window.inner_size()?;
    let scale = window.scale_factor()?;
    let win = Rect::new(
        pos.x as i64,
        pos.y as i64,
        outer.width as i64,
        outer.height as i64,
    );

    let target = window
        .current_monitor()?
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| monitors.first().cloned())
        .map(|m| area_rect(m.work_area()));

    if let Some(target) = target {
        if let Some(p) = fix_placement(win, &areas, target, scale) {
            // set_size задаёт внутренний размер: вычитаем рамку/заголовок.
            let dw = outer.width as i64 - inner.width as i64;
            let dh = outer.height as i64 - inner.height as i64;
            window.set_size(tauri::PhysicalSize::new(
                (p.size.0 - dw).max(1) as u32,
                (p.size.1 - dh).max(1) as u32,
            ))?;
            window.set_position(tauri::PhysicalPosition::new(
                p.position.0 as i32,
                p.position.1 as i32,
            ))?;
        }
    }
    Ok(())
}

/// Запускает проверку для главного окна, если оно есть.
pub fn ensure_main_visible<R: Runtime>(app: &tauri::App<R>) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(err) = ensure_visible(&window) {
            eprintln!("не удалось проверить положение окна: {err}");
        }
        // Показываем всегда, даже при сбое проверки: окно не должно остаться скрытым.
        if let Err(err) = window.show() {
            eprintln!("не удалось показать окно: {err}");
        }
        if let Err(err) = window.set_focus() {
            eprintln!("не удалось сфокусировать окно: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };

    #[test]
    fn normal_window_is_kept() {
        let win = Rect::new(100, 100, 1400, 900);
        assert!(title_bar_reachable(win, &[MON], 1.0));
        assert_eq!(fix_placement(win, &[MON], MON, 1.0), None);
    }

    #[test]
    fn window_on_disconnected_monitor_is_moved() {
        let win = Rect::new(3000, 100, 1400, 900);
        let p = fix_placement(win, &[MON], MON, 1.0).unwrap();
        assert_eq!(p.size, (1400, 900));
        assert_eq!(p.position, (260, 90));
    }

    #[test]
    fn only_bottom_corner_on_monitor_is_moved() {
        // Окно выше монитора: на экране лишь нижний левый угол, заголовка нет.
        let win = Rect::new(1800, -800, 1400, 900);
        assert!(!title_bar_reachable(win, &[MON], 1.0));
        assert!(fix_placement(win, &[MON], MON, 1.0).is_some());
    }

    #[test]
    fn title_bar_above_monitor_is_moved() {
        let win = Rect::new(100, -300, 1400, 900);
        assert!(!title_bar_reachable(win, &[MON], 1.0));
    }

    #[test]
    fn narrow_title_bar_overlap_is_moved_wide_is_kept() {
        let left_edge = Rect::new(-1350, 100, 1400, 900); // виден 50 px
        assert!(!title_bar_reachable(left_edge, &[MON], 1.0));
        let wider = Rect::new(-1300, 100, 1400, 900); // виден 100 px
        assert!(title_bar_reachable(wider, &[MON], 1.0));
    }

    #[test]
    fn window_larger_than_monitor_is_clamped_and_centered() {
        let small = Rect::new(0, 0, 1280, 720);
        let win = Rect::new(-200, -100, 2000, 1200);
        let p = fix_placement(win, &[small], small, 1.0).unwrap();
        assert_eq!(p.size, (1280, 720));
        assert_eq!(p.position, (0, 0));
    }

    #[test]
    fn window_spanning_two_monitors_is_kept() {
        let second = Rect::new(1920, 0, 1920, 1080);
        let win = Rect::new(1500, 100, 1400, 900);
        assert!(title_bar_reachable(win, &[MON, second], 1.0));
    }

    #[test]
    fn hidpi_scale_is_respected() {
        // При масштабе 2 полоса — 80 px, видимая ширина — 200 px.
        let win = Rect::new(-2601, 100, 2800, 1800);
        assert!(!title_bar_reachable(
            win,
            &[Rect::new(0, 0, 3840, 2160)],
            2.0
        ));
        let win = Rect::new(-2600, 100, 2800, 1800);
        assert!(title_bar_reachable(
            win,
            &[Rect::new(0, 0, 3840, 2160)],
            2.0
        ));
    }

    #[test]
    fn frame_overhang_of_maximized_rect_is_reachable() {
        // Windows: развёрнутое окно выходит за рабочую область на 8 px со всех сторон.
        let work = Rect::new(0, 0, 1920, 1040);
        let win = Rect::new(-8, -8, 1936, 1056);
        assert!(title_bar_reachable(win, &[work], 1.0));
        assert!(title_bar_reachable(
            Rect::new(-12, -12, 2904, 1584),
            &[Rect::new(0, 0, 2880, 1560)],
            1.5
        ));
    }

    #[test]
    fn negative_coordinate_monitors() {
        // Второй монитор слева и сверху от основного.
        let left_top = Rect::new(-1920, -1080, 1920, 1080);
        let areas = [MON, left_top];
        assert!(title_bar_reachable(
            Rect::new(-1800, -900, 1400, 800),
            &areas,
            1.0
        ));
        // «Дыра» между мониторами: справа от левого верхнего и сверху от основного.
        assert!(!title_bar_reachable(
            Rect::new(100, -900, 1400, 800),
            &areas,
            1.0
        ));
        assert!(!title_bar_reachable(
            Rect::new(-1500, -1500, 1400, 300),
            &areas,
            1.0
        ));
    }

    #[test]
    fn no_monitors_means_unreachable() {
        assert!(!title_bar_reachable(Rect::new(0, 0, 800, 600), &[], 1.0));
    }
}
