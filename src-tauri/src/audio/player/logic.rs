//! Чистая логика плеера (PLY-01…04, PLY-06, PLY-08, PLY-09) поверх абстрактного бэкенда вывода.
//! Не знает ни про Tauri, ни про rodio: события возвращаются в буфер `Out`, звук — через `Backend`.
//!
//! Модель: у плеера не более одного трека (`Track`), у трека — «голос» (`Voice`) — запущенное
//! воспроизведение. Перемотка и смена устройства создают новый голос на нужной позиции
//! (бэкенд сам открывает файл и делает seek до старта), старый голос отбрасывается после того,
//! как новый готов.

use crate::audio::{AudioDevice, PlayerStateEvent};
use crate::model::{AppError, AppErrorCode, TrackId};

/// Запущенное воспроизведение одного трека.
pub trait Voice {
    /// Фактически проигранная позиция, секунды (по данным вывода, а не по таймеру).
    fn position(&self) -> f64;
    /// Источник исчерпан: трек доигран.
    fn is_finished(&self) -> bool;
    fn set_paused(&mut self, paused: bool);
    fn set_volume(&mut self, volume: f32);
}

pub struct Loaded<V> {
    pub voice: V,
    /// Длительность из декодера, если известна.
    pub duration: Option<f64>,
}

/// Вывод звука: открытие файлов, устройства.
pub trait Backend {
    type Voice: Voice;

    /// Открыть файл, встать на `start` секунд и начать (или, при `paused`, приготовить) воспроизведение.
    fn load(
        &mut self,
        path: &str,
        start: f64,
        paused: bool,
        volume: f32,
    ) -> Result<Loaded<Self::Voice>, AppError>;
    fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError>;
    /// Переоткрыть выход на устройстве `name` (`None` — системное). `NotFound`, если такого нет.
    fn open_device(&mut self, name: Option<&str>) -> Result<(), AppError>;
    /// Имя устройства, на котором сейчас открыт поток.
    fn active_device(&self) -> Option<String>;
    /// Поток сообщил об ошибке (устройство исчезло и т. п.). Флаг не сбрасывается.
    fn stream_error_pending(&self) -> bool;
    /// Сбросить флаг ошибки потока (вызывается при переоткрытии).
    fn clear_stream_error(&mut self);
}

/// Исходящие сообщения, которые движок превращает в события Tauri.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    State(PlayerStateEvent),
    Ended(TrackId),
    DeviceLost(String),
}

struct Track<V> {
    id: TrackId,
    duration: Option<f64>,
    voice: V,
    paused: bool,
    /// Трек доигран (PLY-06): голос завершён, позиция зафиксирована.
    ended: bool,
    end_position: f64,
}

pub struct PlayerCore<B: Backend> {
    backend: B,
    track: Option<Track<B::Voice>>,
    volume: f32,
    /// Выбранное пользователем устройство; `None` — системное.
    selected_device: Option<String>,
    out: Vec<Out>,
}

fn sanitize_position(position: f64) -> f64 {
    if position.is_finite() && position > 0.0 {
        position
    } else {
        0.0
    }
}

impl<B: Backend> PlayerCore<B> {
    /// PLY-09: при создании плеер пуст и остановлен.
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            track: None,
            volume: 1.0,
            selected_device: None,
            out: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Забрать накопленные события.
    pub fn take_events(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    #[cfg(test)]
    pub fn volume(&self) -> f32 {
        self.volume
    }

    #[cfg(test)]
    pub fn selected_device(&self) -> Option<&str> {
        self.selected_device.as_deref()
    }

    fn position_of(track: &Track<B::Voice>) -> f64 {
        if track.ended {
            return track.end_position;
        }
        let pos = track.voice.position();
        match track.duration {
            Some(d) => pos.min(d),
            None => pos,
        }
    }

    pub fn state(&self) -> PlayerStateEvent {
        match &self.track {
            None => PlayerStateEvent {
                loading: false,
                track_id: None,
                playing: false,
                position: 0.0,
                duration: None,
            },
            Some(t) => PlayerStateEvent {
                loading: false,
                track_id: Some(t.id.clone()),
                playing: !t.paused && !t.ended,
                position: Self::position_of(t),
                duration: t.duration,
            },
        }
    }

    fn push_state(&mut self) {
        let state = self.state();
        self.out.push(Out::State(state));
    }

    fn load_track(
        &mut self,
        id: &TrackId,
        position: f64,
        paused: bool,
    ) -> Result<Track<B::Voice>, AppError> {
        let mut start = sanitize_position(position);
        let loaded = self.backend.load(id, start, paused, self.volume)?;
        if let Some(d) = loaded.duration {
            start = start.min(d);
        }
        Ok(Track {
            id: id.clone(),
            duration: loaded.duration,
            voice: loaded.voice,
            paused,
            ended: false,
            end_position: start,
        })
    }

    /// PLY-02, D-05: запустить `id` с `position`; предыдущий трек останавливается.
    pub fn play(&mut self, id: &TrackId, position: f64) -> Result<(), AppError> {
        let result = self.load_track(id, position, false);
        // Предыдущий трек останавливается в любом случае, в том числе если новый не открылся.
        self.track = None;
        match result {
            Ok(track) => {
                self.track = Some(track);
                self.push_state();
                Ok(())
            }
            Err(e) => {
                self.push_state();
                Err(e)
            }
        }
    }

    /// PLY-04: пауза / продолжение. Доигранный трек запускается с начала.
    pub fn toggle(&mut self) -> Result<(), AppError> {
        let Some(track) = self.track.as_mut() else {
            return Ok(());
        };
        if track.ended {
            let id = track.id.clone();
            return self.play(&id, 0.0);
        }
        track.paused = !track.paused;
        let paused = track.paused;
        track.voice.set_paused(paused);
        self.push_state();
        Ok(())
    }

    /// PLY-03: перемотка. На паузе остаётся пауза; у доигранного трека остаётся остановка
    /// (после перемотки он уже не «в конце»: `toggle` продолжит с новой позиции).
    pub fn seek(&mut self, position: f64) -> Result<(), AppError> {
        let Some(old) = self.track.as_ref() else {
            return Ok(());
        };
        let id = old.id.clone();
        let paused = old.paused || old.ended;
        let mut target = sanitize_position(position);
        if let Some(d) = old.duration {
            target = target.min(d);
        }
        // Новый голос готовим до отбрасывания старого: при ошибке трек не теряется.
        let track = self.load_track(&id, target, paused)?;
        self.track = Some(track);
        self.push_state();
        Ok(())
    }

    pub fn stop(&mut self) {
        self.track = None;
        self.push_state();
    }

    /// PLY-07: 0…1, применяется сразу и к следующим трекам.
    pub fn set_volume(&mut self, volume: f64) {
        if volume.is_nan() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0) as f32;
        if let Some(t) = self.track.as_mut() {
            t.voice.set_volume(self.volume);
        }
    }

    /// Периодический шаг (~10 раз/с): конец трека и событие позиции во время воспроизведения.
    pub fn tick(&mut self) {
        let Some(track) = self.track.as_mut() else {
            return;
        };
        if track.ended || track.paused {
            return;
        }
        if track.voice.is_finished() {
            let pos = match track.duration {
                Some(d) => d,
                None => track.voice.position(),
            };
            track.ended = true;
            track.end_position = pos;
            let id = track.id.clone();
            self.push_state();
            self.out.push(Out::Ended(id));
        } else {
            self.push_state();
        }
    }

    pub fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError> {
        self.backend.list_devices()
    }

    /// Пересоздать голос текущего трека на текущем выходе с той же позиции и состоянием паузы.
    fn resume_on_current_output(&mut self) -> Result<(), AppError> {
        let Some(old) = self.track.as_ref() else {
            return Ok(());
        };
        if old.ended {
            return Ok(());
        }
        let id = old.id.clone();
        let paused = old.paused;
        let pos = Self::position_of(old);
        match self.load_track(&id, pos, paused) {
            Ok(track) => {
                self.track = Some(track);
                Ok(())
            }
            Err(e) => {
                self.track = None;
                Err(e)
            }
        }
    }

    /// PLY-08: выбрать устройство (`None` — системное), продолжить трек с той же позиции.
    pub fn set_device(&mut self, name: Option<String>) -> Result<(), AppError> {
        self.backend.open_device(name.as_deref())?;
        self.selected_device = name;
        let result = self.resume_on_current_output();
        self.push_state();
        result
    }

    /// Нужна ли проверка устройств вне расписания (поток сообщил об ошибке).
    pub fn needs_device_check(&self) -> bool {
        self.backend.stream_error_pending()
    }

    /// PLY-08: опрос устройств. Пропало выбранное — переходим на системное и шлём `DeviceLost`.
    /// Сменился системный по умолчанию (или поток сообщил об ошибке) — переоткрываем без события.
    pub fn check_devices(&mut self) {
        let stream_error = self.backend.stream_error_pending();
        let list = self.backend.list_devices().unwrap_or_default();
        if list.is_empty() {
            // Устройств нет вовсе (или перечисление не удалось): переключаться некуда.
            return;
        }
        let mut changed = false;
        let mut lost: Option<String> = None;

        if let Some(selected) = self.selected_device.clone() {
            if !list.iter().any(|d| d.name == selected) {
                lost = Some(selected);
            } else if stream_error || self.backend.active_device().as_deref() != Some(&selected) {
                self.backend.clear_stream_error();
                match self.backend.open_device(Some(&selected)) {
                    Ok(()) => changed = true,
                    Err(_) => lost = Some(selected),
                }
            }
        } else {
            let default = list.iter().find(|d| d.is_default).map(|d| d.name.clone());
            if stream_error || (default.is_some() && self.backend.active_device() != default) {
                self.backend.clear_stream_error();
                changed = self.backend.open_device(None).is_ok();
            }
        }

        if let Some(name) = lost {
            self.backend.clear_stream_error();
            if self.backend.open_device(None).is_ok() {
                self.selected_device = None;
                self.out.push(Out::DeviceLost(name));
                changed = true;
            }
        }
        if changed {
            // Ошибка возобновления (файл пропал) стирает трек; состояние сообщаем в любом случае.
            let _ = self.resume_on_current_output();
            self.push_state();
        }
    }
}

/// Ошибка «аудиодвижок недоступен».
pub fn engine_unavailable() -> AppError {
    AppError::new(AppErrorCode::Internal, "Аудиодвижок недоступен")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Default)]
    struct Shared {
        /// Позиции и флаги созданных голосов, по порядку создания.
        voices: Vec<Rc<VoiceState>>,
        loads: Vec<(String, f64, bool)>,
        devices: Vec<AudioDevice>,
        active: Option<String>,
        stream_error: bool,
        fail_load: bool,
        duration: Option<f64>,
    }

    struct VoiceState {
        pos: Cell<f64>,
        finished: Cell<bool>,
        paused: Cell<bool>,
        volume: Cell<f32>,
        alive: Cell<bool>,
    }

    struct FakeVoice(Rc<VoiceState>);
    impl Voice for FakeVoice {
        fn position(&self) -> f64 {
            self.0.pos.get()
        }
        fn is_finished(&self) -> bool {
            self.0.finished.get()
        }
        fn set_paused(&mut self, p: bool) {
            self.0.paused.set(p)
        }
        fn set_volume(&mut self, v: f32) {
            self.0.volume.set(v)
        }
    }
    impl Drop for FakeVoice {
        fn drop(&mut self) {
            self.0.alive.set(false);
        }
    }

    struct Fake(Rc<RefCell<Shared>>);
    impl Backend for Fake {
        type Voice = FakeVoice;
        fn load(
            &mut self,
            path: &str,
            start: f64,
            paused: bool,
            volume: f32,
        ) -> Result<Loaded<FakeVoice>, AppError> {
            let mut s = self.0.borrow_mut();
            s.loads.push((path.to_string(), start, paused));
            if s.fail_load {
                return Err(AppError::new(AppErrorCode::NotFound, "Файл не найден"));
            }
            let st = Rc::new(VoiceState {
                pos: Cell::new(start),
                finished: Cell::new(false),
                paused: Cell::new(paused),
                volume: Cell::new(volume),
                alive: Cell::new(true),
            });
            s.voices.push(st.clone());
            Ok(Loaded {
                voice: FakeVoice(st),
                duration: s.duration,
            })
        }
        fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError> {
            Ok(self.0.borrow().devices.clone())
        }
        fn open_device(&mut self, name: Option<&str>) -> Result<(), AppError> {
            let mut s = self.0.borrow_mut();
            let found = match name {
                Some(n) => s.devices.iter().find(|d| d.name == n).cloned(),
                None => s.devices.iter().find(|d| d.is_default).cloned(),
            };
            match found {
                Some(d) => {
                    s.active = Some(d.name);
                    Ok(())
                }
                None => Err(AppError::new(
                    AppErrorCode::NotFound,
                    "Аудиоустройство не найдено",
                )),
            }
        }
        fn active_device(&self) -> Option<String> {
            self.0.borrow().active.clone()
        }
        fn stream_error_pending(&self) -> bool {
            self.0.borrow().stream_error
        }
        fn clear_stream_error(&mut self) {
            self.0.borrow_mut().stream_error = false;
        }
    }

    fn dev(name: &str, is_default: bool) -> AudioDevice {
        AudioDevice {
            name: name.into(),
            is_default,
        }
    }

    fn setup() -> (PlayerCore<Fake>, Rc<RefCell<Shared>>) {
        let shared = Rc::new(RefCell::new(Shared {
            duration: Some(100.0),
            devices: vec![dev("Built-in", true), dev("USB", false)],
            active: Some("Built-in".into()),
            ..Default::default()
        }));
        (PlayerCore::new(Fake(shared.clone())), shared)
    }

    fn last_state(core: &mut PlayerCore<Fake>) -> PlayerStateEvent {
        core.take_events()
            .into_iter()
            .rev()
            .find_map(|o| match o {
                Out::State(s) => Some(s),
                _ => None,
            })
            .expect("есть событие состояния")
    }

    fn id(s: &str) -> TrackId {
        s.to_string()
    }

    #[test]
    fn starts_empty_ply09() {
        let (core, _) = setup();
        let s = core.state();
        assert_eq!(s.track_id, None);
        assert!(!s.playing);
    }

    #[test]
    fn play_starts_from_position_and_clamps() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 12.5).unwrap();
        let s = last_state(&mut core);
        assert_eq!(s.track_id.as_deref(), Some("/a"));
        assert!(s.playing);
        assert_eq!(s.position, 12.5);
        assert_eq!(s.duration, Some(100.0));
        core.play(&id("/a"), 500.0).unwrap();
        assert_eq!(last_state(&mut core).position, 100.0);
        core.play(&id("/a"), -3.0).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
        core.play(&id("/a"), f64::NAN).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
        assert_eq!(sh.borrow().loads.len(), 4);
    }

    #[test]
    fn ply02_play_other_track_stops_previous() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.play(&id("/b"), 5.0).unwrap();
        let s = last_state(&mut core);
        assert_eq!(s.track_id.as_deref(), Some("/b"));
        assert!(!sh.borrow().voices[0].alive.get());
        assert!(sh.borrow().voices[1].alive.get());
    }

    #[test]
    fn play_failure_stops_previous_and_returns_error() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow_mut().fail_load = true;
        let err = core.play(&id("/b"), 0.0).unwrap_err();
        assert_eq!(err.code, AppErrorCode::NotFound);
        assert_eq!(last_state(&mut core).track_id, None);
        assert!(!sh.borrow().voices[0].alive.get());
    }

    #[test]
    fn ply04_toggle_pauses_and_resumes_keeping_position() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 10.0).unwrap();
        sh.borrow().voices[0].pos.set(20.0);
        core.toggle().unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 20.0);
        assert!(sh.borrow().voices[0].paused.get());
        core.toggle().unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 20.0);
        assert!(!sh.borrow().voices[0].paused.get());
    }

    #[test]
    fn toggle_without_track_is_noop() {
        let (mut core, _) = setup();
        core.toggle().unwrap();
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn ply03_seek_while_playing_and_paused() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.seek(40.0).unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 40.0);
        assert_eq!(sh.borrow().loads[1], ("/a".to_string(), 40.0, false));
        core.toggle().unwrap();
        core.seek(70.0).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing, "на паузе остаётся пауза");
        assert_eq!(s.position, 70.0);
        assert_eq!(sh.borrow().loads[2], ("/a".to_string(), 70.0, true));
        core.seek(1000.0).unwrap();
        assert_eq!(last_state(&mut core).position, 100.0);
        core.seek(-5.0).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
    }

    #[test]
    fn seek_failure_keeps_current_track() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 3.0).unwrap();
        sh.borrow_mut().fail_load = true;
        assert!(core.seek(50.0).is_err());
        sh.borrow().voices[0].pos.set(4.0);
        assert_eq!(core.state().position, 4.0);
        assert!(sh.borrow().voices[0].alive.get());
    }

    #[test]
    fn seek_without_track_is_noop() {
        let (mut core, sh) = setup();
        core.seek(10.0).unwrap();
        assert!(sh.borrow().loads.is_empty());
    }

    #[test]
    fn ply06_ended_then_state_stopped_at_duration() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        sh.borrow().voices[0].pos.set(50.0);
        core.tick();
        let ev = core.take_events();
        assert_eq!(ev.len(), 1, "пока играет: одно событие состояния");
        sh.borrow().voices[0].finished.set(true);
        core.tick();
        let ev = core.take_events();
        assert_eq!(ev.len(), 2);
        match (&ev[0], &ev[1]) {
            (Out::State(s), Out::Ended(i)) => {
                assert_eq!(s.track_id.as_deref(), Some("/a"));
                assert!(!s.playing);
                assert_eq!(s.position, 100.0);
                assert_eq!(i, "/a");
            }
            other => panic!("неожиданные события: {other:?}"),
        }
        // Дальше тишина: ended не повторяется.
        core.tick();
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn ply04_toggle_after_end_restarts_from_zero() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].finished.set(true);
        core.tick();
        core.take_events();
        core.toggle().unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 0.0);
        assert_eq!(
            sh.borrow().loads.last().unwrap(),
            &("/a".to_string(), 0.0, false)
        );
    }

    #[test]
    fn seek_after_end_stays_paused_then_toggle_resumes_there() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].finished.set(true);
        core.tick();
        core.take_events();
        core.seek(30.0).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 30.0);
        core.toggle().unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 30.0);
    }

    #[test]
    fn ended_without_known_duration_keeps_last_position() {
        let (mut core, sh) = setup();
        sh.borrow_mut().duration = None;
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(7.0);
        sh.borrow().voices[0].finished.set(true);
        core.take_events();
        core.tick();
        assert_eq!(last_state(&mut core).position, 7.0);
    }

    #[test]
    fn tick_when_paused_emits_nothing() {
        let (mut core, _) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.toggle().unwrap();
        core.take_events();
        core.tick();
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn stop_forgets_track() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.stop();
        let s = last_state(&mut core);
        assert_eq!(s.track_id, None);
        assert!(!sh.borrow().voices[0].alive.get());
        core.tick();
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn volume_is_clamped_and_applied_to_current_and_next() {
        let (mut core, sh) = setup();
        core.set_volume(0.5);
        core.play(&id("/a"), 0.0).unwrap();
        assert_eq!(sh.borrow().voices[0].volume.get(), 0.5);
        core.set_volume(7.0);
        assert_eq!(core.volume(), 1.0);
        assert_eq!(sh.borrow().voices[0].volume.get(), 1.0);
        core.set_volume(-1.0);
        assert_eq!(core.volume(), 0.0);
        core.set_volume(f64::NAN);
        assert_eq!(core.volume(), 0.0);
        core.set_volume(0.25);
        core.play(&id("/b"), 0.0).unwrap();
        assert_eq!(sh.borrow().voices[1].volume.get(), 0.25);
    }

    #[test]
    fn set_device_keeps_position_and_pause() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.toggle().unwrap();
        sh.borrow().voices[0].pos.set(33.0);
        core.set_device(Some("USB".into())).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 33.0);
        assert_eq!(sh.borrow().active.as_deref(), Some("USB"));
        assert_eq!(
            sh.borrow().loads.last().unwrap(),
            &("/a".to_string(), 33.0, true)
        );
        assert_eq!(core.selected_device(), Some("USB"));
    }

    #[test]
    fn set_device_unknown_is_not_found_and_changes_nothing() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        let err = core.set_device(Some("Nope".into())).unwrap_err();
        assert_eq!(err.code, AppErrorCode::NotFound);
        assert_eq!(err.message, "Аудиоустройство не найдено");
        assert_eq!(core.selected_device(), None);
        assert_eq!(sh.borrow().loads.len(), 1);
    }

    #[test]
    fn selected_device_lost_falls_back_and_continues() {
        let (mut core, sh) = setup();
        core.set_device(Some("USB".into())).unwrap();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(12.0);
        core.take_events();
        sh.borrow_mut().devices = vec![dev("Built-in", true)];
        core.check_devices();
        let ev = core.take_events();
        assert_eq!(ev[0], Out::DeviceLost("USB".into()));
        match &ev[1] {
            Out::State(s) => {
                assert!(s.playing);
                assert_eq!(s.position, 12.0);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(core.selected_device(), None);
        assert_eq!(sh.borrow().active.as_deref(), Some("Built-in"));
    }

    #[test]
    fn selected_device_present_no_events() {
        let (mut core, _) = setup();
        core.set_device(Some("USB".into())).unwrap();
        core.take_events();
        core.check_devices();
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn system_default_change_reopens_silently() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(9.0);
        core.take_events();
        sh.borrow_mut().devices = vec![dev("Built-in", false), dev("Headphones", true)];
        core.check_devices();
        let ev = core.take_events();
        assert_eq!(ev.len(), 1);
        assert!(matches!(&ev[0], Out::State(s) if s.position == 9.0 && s.playing));
        assert_eq!(sh.borrow().active.as_deref(), Some("Headphones"));
    }

    #[test]
    fn stream_error_on_default_reopens() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        sh.borrow_mut().stream_error = true;
        assert!(core.needs_device_check());
        core.check_devices();
        assert!(!core.needs_device_check());
        assert_eq!(sh.borrow().loads.len(), 2);
    }

    #[test]
    fn no_devices_does_not_panic_or_change_state() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        sh.borrow_mut().devices.clear();
        core.check_devices();
        assert!(core.take_events().is_empty());
        assert!(core.state().playing);
    }

    #[test]
    fn device_switch_of_ended_track_does_not_reload() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].finished.set(true);
        core.tick();
        core.take_events();
        core.set_device(Some("USB".into())).unwrap();
        assert_eq!(sh.borrow().loads.len(), 1);
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 100.0);
    }
}
