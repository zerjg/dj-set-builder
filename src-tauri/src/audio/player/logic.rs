//! Чистая логика плеера (PLY-01…04, PLY-06, PLY-08…10, D-21, D-22) поверх абстрактного бэкенда.
//! Не знает ни про Tauri, ни про rodio: события возвращаются в буфер `Out`, звук — через `Backend`.
//!
//! Модель: у плеера не более одного трека (`Track`), у трека — «голос» (`Voice`), запущенное
//! воспроизведение. Голос отсутствует (`None`), если трек доигран или выход закрыт по простою:
//! тогда позиция хранится в `Track::position`, а продолжение требует заново открыть файл.
//!
//! Открытие файла (`Backend::prepare`) выполняется вне движка. Движку приходят два сообщения с
//! номером запроса: `begin_load` (сразу `loading = true`, предыдущий трек остановлен) и
//! `finish_load` с готовым декодером. Любой новый play/seek/stop увеличивает номер, и устаревший
//! результат отбрасывается ошибкой `Superseded`.

use std::time::{Duration, Instant};

use crate::audio::{AudioDevice, PlayerStateEvent};
use crate::model::{AppError, AppErrorCode, TrackId};

/// Закрыть выход после столько простоя (D-21).
pub const IDLE_CLOSE: Duration = Duration::from_secs(30);

/// Запущенное воспроизведение одного трека.
pub trait Voice {
    /// Фактически проигранная позиция, секунды (по кадрам, взятым из декодера, а не по таймеру).
    fn position(&self) -> f64;
    /// Источник исчерпан: трек доигран.
    fn is_finished(&self) -> bool;
    /// Декодер запаниковал: трек оборван.
    fn has_failed(&self) -> bool;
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
    /// Открытый файл с декодером, стоящим на нужной позиции; пересылается между потоками.
    type Prepared: Send + 'static;

    /// Открыть файл и подготовить декодер на `start`. Не требует выхода; вызывается вне движка.
    fn prepare(path: &str, start: f64) -> Result<Self::Prepared, AppError>;
    fn prepared_duration(prepared: &Self::Prepared) -> Option<f64>;
    /// Запустить подготовленный декодер (при необходимости открыв выход).
    fn start(
        &mut self,
        prepared: Self::Prepared,
        start: f64,
        paused: bool,
        volume: f32,
    ) -> Result<Loaded<Self::Voice>, AppError>;
    fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError>;
    /// Переоткрыть выход на устройстве `name` (`None` — системное). `NotFound`, если такого нет.
    fn open_device(&mut self, name: Option<&str>) -> Result<(), AppError>;
    fn is_open(&self) -> bool;
    /// Закрыть выход (простой, D-21). Все голоса при этом умирают.
    fn close_output(&mut self);
    /// Забыть выбранное устройство, не открывая поток (следующее открытие — системное).
    fn forget_device_choice(&mut self);
    /// Имя устройства, на котором сейчас открыт поток.
    fn active_device(&self) -> Option<String>;
    /// Поток сообщил об ошибке (устройство исчезло и т. п.). Флаг не сбрасывается.
    fn stream_error_pending(&self) -> bool;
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
    voice: Option<V>,
    paused: bool,
    /// Трек доигран (PLY-06).
    ended: bool,
    /// Позиция, когда голоса нет (после конца, при закрытом выходе, на паузе после простоя).
    position: f64,
}

/// Что делать после `toggle`: если нужно заново открыть файл — вызвать play с этой позиции.
pub type OpenPlan = Option<(TrackId, f64)>;

pub struct PlayerCore<B: Backend> {
    backend: B,
    track: Option<Track<B::Voice>>,
    /// Файл открывается (PLY-10): трек, стартовая позиция.
    loading: Option<(TrackId, f64)>,
    /// Номер последнего play/seek/stop (D-22).
    request: u64,
    volume: f32,
    /// Выбранное пользователем устройство; `None` — системное.
    selected_device: Option<String>,
    out: Vec<Out>,
    idle_since: Option<Instant>,
}

fn sanitize_position(position: f64) -> f64 {
    if position.is_finite() && position > 0.0 {
        position
    } else {
        0.0
    }
}

pub fn superseded() -> AppError {
    AppError::new(AppErrorCode::Superseded, "Запрос устарел")
}

impl<B: Backend> PlayerCore<B> {
    /// PLY-09: при создании плеер пуст и остановлен.
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            track: None,
            loading: None,
            request: 0,
            volume: 1.0,
            selected_device: None,
            out: Vec::new(),
            idle_since: None,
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

    /// Позиция по фактически проигранным кадрам (D-20): длительностью из контейнера не ограничивается.
    fn position_of(track: &Track<B::Voice>) -> f64 {
        if track.ended {
            return track.position;
        }
        match &track.voice {
            Some(v) => v.position(),
            None => track.position,
        }
    }

    pub fn state(&self) -> PlayerStateEvent {
        if let Some((id, pos)) = &self.loading {
            return PlayerStateEvent {
                track_id: Some(id.clone()),
                playing: false,
                loading: true,
                position: *pos,
                duration: None,
            };
        }
        match &self.track {
            None => PlayerStateEvent {
                track_id: None,
                playing: false,
                loading: false,
                position: 0.0,
                duration: None,
            },
            Some(t) => PlayerStateEvent {
                track_id: Some(t.id.clone()),
                playing: !t.paused && !t.ended,
                loading: false,
                position: Self::position_of(t),
                // D-20: длительность не меньше позиции (контейнер может занижать, например AAC).
                duration: t.duration.map(|d| d.max(Self::position_of(t))),
            },
        }
    }

    fn push_state(&mut self) {
        let state = self.state();
        self.out.push(Out::State(state));
    }

    fn new_request(&mut self) -> u64 {
        self.request += 1;
        self.request
    }

    /// PLY-02, PLY-10, D-05: начало открытия `id`. Предыдущий трек останавливается, плеер
    /// сразу сообщает `loading = true`. Возвращает номер запроса для `finish_load`.
    pub fn begin_load(&mut self, id: &TrackId, position: f64) -> u64 {
        let req = self.new_request();
        self.track = None;
        self.loading = Some((id.clone(), sanitize_position(position)));
        self.push_state();
        req
    }

    /// Завершение `begin_load`: запустить готовый декодер или сообщить об ошибке открытия.
    /// Устаревший запрос (`Superseded`) состояние не меняет.
    pub fn finish_load(
        &mut self,
        req: u64,
        id: &TrackId,
        position: f64,
        prepared: Result<B::Prepared, AppError>,
    ) -> Result<(), AppError> {
        if req != self.request {
            return Err(superseded());
        }
        self.loading = None;
        let result = prepared.and_then(|p| {
            let duration = B::prepared_duration(&p);
            let mut start = sanitize_position(position);
            if let Some(d) = duration {
                start = start.min(d);
            }
            self.backend
                .start(p, start, false, self.volume)
                .map(|l| Track {
                    id: id.clone(),
                    duration: l.duration,
                    voice: Some(l.voice),
                    paused: false,
                    ended: false,
                    position: start,
                })
        });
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

    /// Синхронный play (тесты и ручные прогоны; в приложении открытие идёт вне движка).
    #[cfg(test)]
    pub fn play(&mut self, id: &TrackId, position: f64) -> Result<(), AppError> {
        let req = self.begin_load(id, position);
        let prepared = B::prepare(id, sanitize_position(position));
        self.finish_load(req, id, position, prepared)
    }

    /// PLY-04: пауза / продолжение. Если нужно заново открыть файл (трек доигран или выход был
    /// закрыт по простою), возвращает `Some((id, позиция))` — вызывающий запускает play.
    pub fn toggle(&mut self) -> OpenPlan {
        if let Some((id, position)) = self.loading.take() {
            // PLY-10: ⏸ во время загрузки отменяет ожидание (файл не заиграет), трек остаётся
            // текущим на паузе с позиции запуска: ▶ откроет его снова.
            self.new_request();
            self.track = Some(Track {
                id,
                duration: None,
                voice: None,
                paused: true,
                ended: false,
                position,
            });
            self.push_state();
            return None;
        }
        let track = self.track.as_mut()?;
        if track.ended {
            return Some((track.id.clone(), 0.0));
        }
        let Some(voice) = track.voice.as_mut() else {
            // Выход закрыт по простою: пауза → продолжение требует открыть файл.
            return Some((track.id.clone(), track.position));
        };
        track.paused = !track.paused;
        voice.set_paused(track.paused);
        self.push_state();
        None
    }

    /// PLY-03: перемотка. Если у трека есть голос, возвращает `Some((запрос, id, позиция))` —
    /// вызывающий готовит декодер вне движка и зовёт `finish_seek`. Без голоса (пауза после простоя
    /// или трек доигран) позиция меняется сразу, пауза сохраняется.
    pub fn begin_seek(&mut self, position: f64) -> Option<(u64, TrackId, f64)> {
        let track = self.track.as_mut()?;
        let mut target = sanitize_position(position);
        if let Some(d) = track.duration {
            target = target.min(d);
        }
        if track.voice.is_none() {
            // После конца перемотка оставляет остановку: toggle продолжит с новой позиции.
            track.position = target;
            track.ended = false;
            track.paused = true;
            self.push_state();
            return None;
        }
        let id = track.id.clone();
        let req = self.new_request();
        Some((req, id, target))
    }

    pub fn finish_seek(
        &mut self,
        req: u64,
        target: f64,
        prepared: Result<B::Prepared, AppError>,
    ) -> Result<(), AppError> {
        if req != self.request {
            return Err(superseded());
        }
        let Some(old) = self.track.as_mut() else {
            return Ok(());
        };
        if old.voice.is_none() {
            // Гонка: трек доиграл (tick) между begin_seek и finish_seek. Seek применяется как для
            // трека без голоса: позиция меняется, трек остаётся на паузе, `ended` сбрасывается.
            old.position = target;
            old.ended = false;
            old.paused = true;
            self.push_state();
            return Ok(());
        }
        let prepared = prepared?;
        let paused = old.paused;
        let loaded = self.backend.start(prepared, target, paused, self.volume)?;
        // Новый голос готов — старый отбрасывается (затухает за несколько миллисекунд).
        if let Some(t) = self.track.as_mut() {
            t.voice = Some(loaded.voice);
            t.duration = loaded.duration.or(t.duration);
            t.position = target;
        }
        self.push_state();
        Ok(())
    }

    #[cfg(test)]
    pub fn seek(&mut self, position: f64) -> Result<(), AppError> {
        if let Some((req, id, target)) = self.begin_seek(position) {
            let prepared = B::prepare(&id, target);
            self.finish_seek(req, target, prepared)?;
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        self.new_request();
        self.loading = None;
        self.track = None;
        self.push_state();
    }

    /// PLY-07: 0…1, применяется сразу и к следующим трекам.
    pub fn set_volume(&mut self, volume: f64) {
        if volume.is_nan() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0) as f32;
        if let Some(v) = self.track.as_mut().and_then(|t| t.voice.as_mut()) {
            v.set_volume(self.volume);
        }
    }

    /// Периодический шаг (~10 раз/с): конец трека, событие позиции, закрытие выхода по простою.
    pub fn tick(&mut self, now: Instant) {
        if let Some(track) = self.track.as_mut() {
            if let (false, false, Some(voice)) = (track.ended, track.paused, track.voice.as_ref()) {
                if voice.has_failed() {
                    // Паника декодера: трек обрывается и забывается.
                    self.track = None;
                    self.push_state();
                } else if voice.is_finished() {
                    // D-20: длительность — фактически декодированные кадры. При естественном конце
                    // она равна позиции: оценка контейнера (MP3 без Xing) бывает и завышенной.
                    let pos = voice.position();
                    track.ended = true;
                    track.position = pos;
                    track.duration = Some(pos);
                    track.voice = None;
                    let id = track.id.clone();
                    self.push_state();
                    self.out.push(Out::Ended(id));
                } else {
                    self.push_state();
                }
            }
        }
        self.update_idle(now);
    }

    fn update_idle(&mut self, now: Instant) {
        let active = self.loading.is_some()
            || self
                .track
                .as_ref()
                .is_some_and(|t| !t.paused && !t.ended && t.voice.is_some());
        if active {
            self.idle_since = None;
            return;
        }
        let since = *self.idle_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= IDLE_CLOSE && self.backend.is_open() {
            if let Some(t) = self.track.as_mut() {
                if let Some(v) = t.voice.take() {
                    t.position = v.position();
                }
            }
            self.backend.close_output();
        }
    }

    pub fn list_devices(&mut self) -> Result<Vec<AudioDevice>, AppError> {
        self.backend.list_devices()
    }

    /// Пересоздать голос текущего трека на текущем выходе с той же позиции и состоянием паузы.
    /// Файл открывается в потоке движка: трек уже играл, файл локален (в отличие от первого открытия).
    fn resume_on_current_output(&mut self) -> Result<(), AppError> {
        let Some(old) = self.track.as_ref() else {
            return Ok(());
        };
        if old.voice.is_none() {
            return Ok(());
        }
        let id = old.id.clone();
        let paused = old.paused;
        let pos = Self::position_of(old);
        let result =
            B::prepare(&id, pos).and_then(|p| self.backend.start(p, pos, paused, self.volume));
        match result {
            Ok(loaded) => {
                if let Some(t) = self.track.as_mut() {
                    t.voice = Some(loaded.voice);
                    t.position = pos;
                }
                Ok(())
            }
            Err(e) => {
                self.track = None;
                Err(e)
            }
        }
    }

    /// PLY-08: выбрать устройство (`None` — системное), продолжить трек с той же позиции.
    /// Закрытый по простою выход открывается заново.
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

    /// PLY-08: опрос устройств. Возвращает `false`, если устройств нет вовсе (или перечисление не
    /// удалось): вызывающий увеличивает интервал опроса.
    ///
    /// - Выбранное устройство пропало из списка — переход на системное и `DeviceLost` (выбор сброшен).
    /// - Выбранное есть, но не открылось (занято) — остаёмся на текущем или системном без события,
    ///   выбор сохраняется, повторная попытка при следующем опросе.
    /// - Сменился системный по умолчанию или поток сообщил об ошибке — переоткрытие без события.
    /// - При закрытом выходе (простой) только отслеживается пропажа выбранного, без открытия.
    pub fn check_devices(&mut self) -> bool {
        let stream_error = self.backend.stream_error_pending();
        let list = self.backend.list_devices().unwrap_or_default();
        if list.is_empty() {
            return false;
        }
        let open = self.backend.is_open();
        let mut changed = false;
        let mut lost: Option<String> = None;

        if let Some(selected) = self.selected_device.clone() {
            if !list.iter().any(|d| d.name == selected) {
                lost = Some(selected);
            } else if open
                && (stream_error || self.backend.active_device().as_deref() != Some(&selected))
            {
                self.backend.clear_stream_error();
                match self.backend.open_device(Some(&selected)) {
                    Ok(()) => changed = true,
                    Err(_) => {
                        // Занято или недоступно сейчас: работаем на системном, выбор не трогаем.
                        if (stream_error || self.backend.active_device().is_none())
                            && self.backend.open_device(None).is_ok()
                        {
                            changed = true;
                        }
                    }
                }
            }
        } else if open {
            let default = list.iter().find(|d| d.is_default).map(|d| d.name.clone());
            if stream_error || (default.is_some() && self.backend.active_device() != default) {
                self.backend.clear_stream_error();
                changed = self.backend.open_device(None).is_ok();
            }
        }

        if let Some(name) = lost {
            self.backend.clear_stream_error();
            if !open {
                self.backend.forget_device_choice();
                self.selected_device = None;
                self.out.push(Out::DeviceLost(name));
            } else if self.backend.open_device(None).is_ok() {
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
        true
    }

    /// D-18: новая сессия UI — стоп, трек забыт, выбранное устройство сброшено на системное.
    pub fn reset(&mut self) {
        self.new_request();
        self.loading = None;
        self.track = None;
        let was_selected = self.selected_device.take().is_some();
        self.backend.forget_device_choice();
        // Переоткрывать выход нужно, только если играем не на системном устройстве.
        if self.backend.is_open() {
            let on_system = !was_selected
                && match (self.backend.active_device(), self.backend.list_devices()) {
                    (Some(active), Ok(list)) => {
                        list.iter().any(|d| d.is_default && d.name == active)
                    }
                    _ => false,
                };
            if !on_system {
                let _ = self.backend.open_device(None);
            }
        }
        self.push_state();
    }

    /// Отмена ожидания `finish_load` (таймаут команды): сбросить `loading`, если запрос ещё актуален.
    pub fn cancel_load(&mut self, req: u64) {
        if req == self.request && self.loading.take().is_some() {
            self.push_state();
        }
    }

    /// После паники в движке: трек сброшен, движок продолжает работать.
    pub fn recover_from_panic(&mut self) {
        self.new_request();
        self.loading = None;
        self.track = None;
        self.push_state();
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
        voices: Vec<Rc<VoiceState>>,
        /// (путь, позиция, пауза) для каждого запуска `start`.
        starts: Vec<(f64, bool)>,
        devices: Vec<AudioDevice>,
        active: Option<String>,
        open: bool,
        stream_error: bool,
        fail_start: bool,
        busy: Vec<String>,
        opens: usize,
    }

    struct VoiceState {
        pos: Cell<f64>,
        finished: Cell<bool>,
        failed: Cell<bool>,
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
        fn has_failed(&self) -> bool {
            self.0.failed.get()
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
        type Prepared = Option<f64>;

        fn prepare(path: &str, _start: f64) -> Result<Option<f64>, AppError> {
            match path {
                "/fail" => Err(AppError::new(AppErrorCode::NotFound, "Файл не найден")),
                "/nodur" => Ok(None),
                _ => Ok(Some(100.0)),
            }
        }
        fn prepared_duration(p: &Option<f64>) -> Option<f64> {
            *p
        }
        fn start(
            &mut self,
            prepared: Option<f64>,
            start: f64,
            paused: bool,
            volume: f32,
        ) -> Result<Loaded<FakeVoice>, AppError> {
            let mut s = self.0.borrow_mut();
            if s.fail_start {
                return Err(AppError::new(AppErrorCode::Io, "нет устройства"));
            }
            if !s.open {
                s.open = true;
                s.opens += 1;
                s.active = s
                    .devices
                    .iter()
                    .find(|d| d.is_default)
                    .map(|d| d.name.clone());
            }
            s.starts.push((start, paused));
            let st = Rc::new(VoiceState {
                pos: Cell::new(start),
                finished: Cell::new(false),
                failed: Cell::new(false),
                paused: Cell::new(paused),
                volume: Cell::new(volume),
                alive: Cell::new(true),
            });
            s.voices.push(st.clone());
            Ok(Loaded {
                voice: FakeVoice(st),
                duration: prepared,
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
                Some(d) if s.busy.contains(&d.name) => {
                    Err(AppError::new(AppErrorCode::Io, "устройство занято"))
                }
                Some(d) => {
                    s.active = Some(d.name);
                    s.open = true;
                    s.opens += 1;
                    Ok(())
                }
                None => Err(AppError::new(
                    AppErrorCode::NotFound,
                    "Аудиоустройство не найдено",
                )),
            }
        }
        fn is_open(&self) -> bool {
            self.0.borrow().open
        }
        fn close_output(&mut self) {
            let mut s = self.0.borrow_mut();
            s.open = false;
            s.active = None;
        }
        fn forget_device_choice(&mut self) {}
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
            devices: vec![dev("Built-in", true), dev("USB", false)],
            active: Some("Built-in".into()),
            open: true,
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
        assert!(!s.playing && !s.loading);
    }

    #[test]
    fn play_starts_from_position_and_clamps() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 12.5).unwrap();
        let s = last_state(&mut core);
        assert_eq!(s.track_id.as_deref(), Some("/a"));
        assert!(s.playing && !s.loading);
        assert_eq!(s.position, 12.5);
        assert_eq!(s.duration, Some(100.0));
        core.play(&id("/a"), 500.0).unwrap();
        assert_eq!(last_state(&mut core).position, 100.0);
        core.play(&id("/a"), -3.0).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
        core.play(&id("/a"), f64::NAN).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
        assert_eq!(sh.borrow().starts.len(), 4);
    }

    #[test]
    fn begin_load_reports_loading_and_stops_previous() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        let _req = core.begin_load(&id("/b"), 7.0);
        let s = last_state(&mut core);
        assert_eq!(s.track_id.as_deref(), Some("/b"));
        assert!(s.loading && !s.playing);
        assert_eq!(s.position, 7.0);
        assert!(
            !sh.borrow().voices[0].alive.get(),
            "прежний трек остановлен"
        );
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
    fn stale_load_is_superseded_and_dropped() {
        let (mut core, sh) = setup();
        let r1 = core.begin_load(&id("/a"), 0.0);
        let r2 = core.begin_load(&id("/b"), 0.0);
        let e = core
            .finish_load(r1, &id("/a"), 0.0, Fake::prepare("/a", 0.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        assert!(sh.borrow().voices.is_empty());
        core.take_events();
        core.finish_load(r2, &id("/b"), 0.0, Fake::prepare("/b", 0.0))
            .unwrap();
        assert_eq!(last_state(&mut core).track_id.as_deref(), Some("/b"));
    }

    #[test]
    fn toggle_during_loading_pauses_at_start_position() {
        let (mut core, sh) = setup();
        let r = core.begin_load(&id("/a"), 42.0);
        assert!(core.toggle().is_none());
        let s = last_state(&mut core);
        assert!(!s.loading && !s.playing);
        assert_eq!(s.track_id.as_deref(), Some("/a"));
        assert_eq!(s.position, 42.0);
        let e = core
            .finish_load(r, &id("/a"), 42.0, Fake::prepare("/a", 42.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        assert!(
            sh.borrow().voices.is_empty(),
            "отменённая загрузка не играет"
        );
        // ▶ открывает файл снова с той же позиции.
        assert_eq!(core.toggle(), Some((id("/a"), 42.0)));
    }

    #[test]
    fn stop_during_loading_cancels_it() {
        let (mut core, sh) = setup();
        let r = core.begin_load(&id("/a"), 0.0);
        core.stop();
        let s = last_state(&mut core);
        assert!(!s.loading && s.track_id.is_none());
        let e = core
            .finish_load(r, &id("/a"), 0.0, Fake::prepare("/a", 0.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        assert!(
            sh.borrow().voices.is_empty(),
            "после стопа файл не заиграет"
        );
    }

    #[test]
    fn load_error_clears_loading_when_current_but_is_silent_when_stale() {
        let (mut core, _) = setup();
        let r1 = core.begin_load(&id("/fail"), 0.0);
        core.take_events();
        let e = core
            .finish_load(r1, &id("/fail"), 0.0, Fake::prepare("/fail", 0.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::NotFound);
        let s = last_state(&mut core);
        assert!(!s.loading && s.track_id.is_none());
        // Устаревшая ошибка открытия не сбрасывает чужой loading и возвращает Superseded.
        let r1 = core.begin_load(&id("/fail"), 0.0);
        let _r2 = core.begin_load(&id("/b"), 0.0);
        let e = core
            .finish_load(r1, &id("/fail"), 0.0, Fake::prepare("/fail", 0.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        assert!(core.state().loading);
    }

    #[test]
    fn play_failure_stops_previous_and_returns_error() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        let err = core.play(&id("/fail"), 0.0).unwrap_err();
        assert_eq!(err.code, AppErrorCode::NotFound);
        assert_eq!(last_state(&mut core).track_id, None);
        assert!(!sh.borrow().voices[0].alive.get());
    }

    #[test]
    fn start_failure_without_device_returns_error() {
        let (mut core, sh) = setup();
        sh.borrow_mut().fail_start = true;
        assert!(core.play(&id("/a"), 0.0).is_err());
        let s = last_state(&mut core);
        assert!(!s.loading && s.track_id.is_none());
    }

    #[test]
    fn ply04_toggle_pauses_and_resumes_keeping_position() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 10.0).unwrap();
        sh.borrow().voices[0].pos.set(20.0);
        assert!(core.toggle().is_none());
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 20.0);
        assert!(sh.borrow().voices[0].paused.get());
        assert!(core.toggle().is_none());
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 20.0);
        assert!(!sh.borrow().voices[0].paused.get());
    }

    #[test]
    fn toggle_without_track_is_noop() {
        let (mut core, _) = setup();
        assert!(core.toggle().is_none());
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
        assert_eq!(sh.borrow().starts[1], (40.0, false));
        core.toggle();
        core.seek(70.0).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing, "на паузе остаётся пауза");
        assert_eq!(s.position, 70.0);
        assert_eq!(sh.borrow().starts[2], (70.0, true));
        core.seek(1000.0).unwrap();
        assert_eq!(last_state(&mut core).position, 100.0);
        core.seek(-5.0).unwrap();
        assert_eq!(last_state(&mut core).position, 0.0);
    }

    #[test]
    fn stale_seek_is_superseded() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        let (r1, _, t1) = core.begin_seek(10.0).unwrap();
        let (r2, _, t2) = core.begin_seek(20.0).unwrap();
        let e = core
            .finish_seek(r1, t1, Fake::prepare("/a", t1))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        core.finish_seek(r2, t2, Fake::prepare("/a", t2)).unwrap();
        assert_eq!(core.state().position, 20.0);
        assert_eq!(sh.borrow().starts.len(), 2);
        // play, пришедший во время подготовки seek, делает seek устаревшим.
        let (r3, _, t3) = core.begin_seek(30.0).unwrap();
        core.play(&id("/b"), 0.0).unwrap();
        let e = core
            .finish_seek(r3, t3, Fake::prepare("/a", t3))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
        assert_eq!(core.state().track_id.as_deref(), Some("/b"));
    }

    #[test]
    fn seek_failure_keeps_current_track() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 3.0).unwrap();
        let (r, _, t) = core.begin_seek(50.0).unwrap();
        assert!(core
            .finish_seek(r, t, Err(AppError::new(AppErrorCode::Io, "x")))
            .is_err());
        sh.borrow().voices[0].pos.set(4.0);
        assert_eq!(core.state().position, 4.0);
        assert!(sh.borrow().voices[0].alive.get());
    }

    #[test]
    fn seek_without_track_is_noop() {
        let (mut core, sh) = setup();
        core.seek(10.0).unwrap();
        assert!(sh.borrow().starts.is_empty());
    }

    #[test]
    fn ply06_ended_then_state_stopped_at_duration() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        let now = Instant::now();
        sh.borrow().voices[0].pos.set(50.0);
        core.tick(now);
        assert_eq!(core.take_events().len(), 1, "пока играет: одно состояние");
        sh.borrow().voices[0].pos.set(100.0);
        sh.borrow().voices[0].finished.set(true);
        core.tick(now);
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
        core.tick(now);
        assert!(core.take_events().is_empty());
    }

    #[test]
    fn ply04_toggle_after_end_asks_to_restart_from_zero() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].finished.set(true);
        core.tick(Instant::now());
        core.take_events();
        assert_eq!(core.toggle(), Some((id("/a"), 0.0)));
    }

    #[test]
    fn ply03_play_of_current_ended_or_paused_track_just_starts() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.toggle();
        core.play(&id("/a"), 30.0).unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 30.0);
        sh.borrow().voices[1].finished.set(true);
        core.tick(Instant::now());
        core.take_events();
        core.play(&id("/a"), 55.0).unwrap();
        let s = last_state(&mut core);
        assert!(s.playing);
        assert_eq!(s.position, 55.0);
    }

    #[test]
    fn seek_after_end_stays_paused_then_toggle_resumes_there() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(100.0);
        sh.borrow().voices[0].finished.set(true);
        core.tick(Instant::now());
        core.take_events();
        core.seek(30.0).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 30.0);
        assert_eq!(core.toggle(), Some((id("/a"), 30.0)));
    }

    #[test]
    fn natural_end_sets_duration_to_decoded_position() {
        // D-20: контейнер завышает длительность (MP3 без Xing) — после конца она равна позиции.
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(34.2);
        sh.borrow().voices[0].finished.set(true);
        core.take_events();
        core.tick(Instant::now());
        let s = last_state(&mut core);
        assert_eq!(s.position, 34.2);
        assert_eq!(s.duration, Some(34.2));
    }

    #[test]
    fn ended_without_known_duration_keeps_last_position() {
        let (mut core, sh) = setup();
        core.play(&id("/nodur"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(7.0);
        sh.borrow().voices[0].finished.set(true);
        core.take_events();
        core.tick(Instant::now());
        assert_eq!(last_state(&mut core).position, 7.0);
    }

    #[test]
    fn decoder_failure_resets_track() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].failed.set(true);
        sh.borrow().voices[0].finished.set(true);
        core.take_events();
        core.tick(Instant::now());
        let ev = core.take_events();
        assert_eq!(ev.len(), 1, "без ложного ended");
        assert!(matches!(&ev[0], Out::State(s) if s.track_id.is_none()));
    }

    #[test]
    fn tick_when_paused_emits_nothing() {
        let (mut core, _) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.toggle();
        core.take_events();
        core.tick(Instant::now());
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
        core.tick(Instant::now());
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
        core.toggle();
        sh.borrow().voices[0].pos.set(33.0);
        core.set_device(Some("USB".into())).unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 33.0);
        assert_eq!(sh.borrow().active.as_deref(), Some("USB"));
        assert_eq!(*sh.borrow().starts.last().unwrap(), (33.0, true));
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
        assert_eq!(sh.borrow().starts.len(), 1);
    }

    #[test]
    fn selected_device_lost_falls_back_and_continues() {
        let (mut core, sh) = setup();
        core.set_device(Some("USB".into())).unwrap();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(12.0);
        core.take_events();
        sh.borrow_mut().devices = vec![dev("Built-in", true)];
        assert!(core.check_devices());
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
    fn selected_device_busy_is_not_lost_and_choice_is_kept() {
        let (mut core, sh) = setup();
        core.set_device(Some("USB".into())).unwrap();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        // Поток на USB сломался, а сам USB пока занят и не открывается.
        {
            let mut s = sh.borrow_mut();
            s.stream_error = true;
            s.busy.push("USB".into());
        }
        core.check_devices();
        let ev = core.take_events();
        assert!(!ev.iter().any(|e| matches!(e, Out::DeviceLost(_))));
        assert_eq!(core.selected_device(), Some("USB"));
        assert_eq!(sh.borrow().active.as_deref(), Some("Built-in"));
        // Пока занято, повторные опросы ничего не перезапускают.
        let starts = sh.borrow().starts.len();
        core.check_devices();
        assert_eq!(sh.borrow().starts.len(), starts);
        // Освободилось: возвращаемся на выбранное при следующем опросе.
        sh.borrow_mut().busy.clear();
        core.check_devices();
        assert_eq!(sh.borrow().active.as_deref(), Some("USB"));
        assert_eq!(core.selected_device(), Some("USB"));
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
        assert_eq!(sh.borrow().starts.len(), 2);
    }

    #[test]
    fn no_devices_reports_false_without_changes() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        sh.borrow_mut().devices.clear();
        assert!(!core.check_devices());
        assert!(core.take_events().is_empty());
        assert!(core.state().playing);
    }

    #[test]
    fn device_switch_of_ended_track_does_not_reload() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(100.0);
        sh.borrow().voices[0].finished.set(true);
        core.tick(Instant::now());
        core.take_events();
        core.set_device(Some("USB".into())).unwrap();
        assert_eq!(sh.borrow().starts.len(), 1);
        let s = last_state(&mut core);
        assert!(!s.playing);
        assert_eq!(s.position, 100.0);
    }

    #[test]
    fn idle_closes_output_after_timeout_and_play_reopens() {
        let (mut core, sh) = setup();
        let t0 = Instant::now();
        core.tick(t0);
        core.tick(t0 + IDLE_CLOSE - Duration::from_secs(1));
        assert!(sh.borrow().open);
        core.tick(t0 + IDLE_CLOSE);
        assert!(!sh.borrow().open, "нет трека 30 с — выход закрыт");
        core.play(&id("/a"), 0.0).unwrap();
        assert!(sh.borrow().open, "play открывает выход снова");
        // Играющий трек выход не закрывает.
        core.tick(t0 + IDLE_CLOSE * 3);
        assert!(sh.borrow().open);
    }

    #[test]
    fn idle_pause_closes_output_and_resume_reopens_from_same_position() {
        let (mut core, sh) = setup();
        let t0 = Instant::now();
        core.play(&id("/a"), 0.0).unwrap();
        sh.borrow().voices[0].pos.set(42.0);
        core.toggle();
        core.take_events();
        core.tick(t0);
        core.tick(t0 + IDLE_CLOSE);
        assert!(!sh.borrow().open);
        let s = core.state();
        assert!(!s.playing);
        assert_eq!(s.position, 42.0);
        // Перемотка на паузе при закрытом выходе: без открытия.
        core.seek(50.0).unwrap();
        assert!(!sh.borrow().open);
        assert_eq!(core.state().position, 50.0);
        // Продолжение требует заново открыть файл.
        assert_eq!(core.toggle(), Some((id("/a"), 50.0)));
        core.play(&id("/a"), 50.0).unwrap();
        assert!(sh.borrow().open);
        assert!(core.state().playing);
    }

    #[test]
    fn closed_output_device_poll_does_not_reopen_but_detects_loss() {
        let (mut core, sh) = setup();
        core.set_device(Some("USB".into())).unwrap();
        let t0 = Instant::now();
        core.tick(t0);
        core.tick(t0 + IDLE_CLOSE);
        assert!(!sh.borrow().open);
        let opens = sh.borrow().opens;
        assert!(core.check_devices());
        assert_eq!(sh.borrow().opens, opens);
        sh.borrow_mut().devices = vec![dev("Built-in", false), dev("Headphones", true)];
        core.check_devices();
        assert_eq!(sh.borrow().opens, opens, "смена системного — без открытия");
        sh.borrow_mut().devices = vec![dev("Built-in", true)];
        core.check_devices();
        let ev = core.take_events();
        assert!(ev.contains(&Out::DeviceLost("USB".into())));
        assert_eq!(core.selected_device(), None);
        assert!(!sh.borrow().open);
    }

    #[test]
    fn reset_stops_and_restores_system_device() {
        let (mut core, sh) = setup();
        core.set_device(Some("USB".into())).unwrap();
        core.play(&id("/a"), 0.0).unwrap();
        let r = core.begin_load(&id("/b"), 0.0);
        core.take_events();
        core.reset();
        let s = last_state(&mut core);
        assert!(s.track_id.is_none() && !s.loading && !s.playing);
        assert_eq!(core.selected_device(), None);
        assert_eq!(sh.borrow().active.as_deref(), Some("Built-in"));
        let e = core
            .finish_load(r, &id("/b"), 0.0, Fake::prepare("/b", 0.0))
            .unwrap_err();
        assert_eq!(e.code, AppErrorCode::Superseded);
    }

    #[test]
    fn panic_recovery_clears_track() {
        let (mut core, _) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        core.take_events();
        core.recover_from_panic();
        assert!(last_state(&mut core).track_id.is_none());
    }

    #[test]
    fn d20_position_not_clamped_and_duration_follows_position() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        // Декодер отдал больше кадров, чем сообщал контейнер (задержка AAC).
        sh.borrow().voices[0].pos.set(100.5);
        let s = core.state();
        assert_eq!(s.position, 100.5);
        assert_eq!(s.duration, Some(100.5));
        sh.borrow().voices[0].finished.set(true);
        core.take_events();
        core.tick(Instant::now());
        let s = last_state(&mut core);
        assert_eq!(s.position, 100.5);
        assert_eq!(s.duration, Some(100.5));
        assert!(!s.playing);
    }

    #[test]
    fn seek_race_with_end_between_begin_and_finish() {
        let (mut core, sh) = setup();
        core.play(&id("/a"), 0.0).unwrap();
        let (req, _, target) = core.begin_seek(20.0).unwrap();
        sh.borrow().voices[0].pos.set(100.0);
        sh.borrow().voices[0].finished.set(true);
        core.tick(Instant::now()); // трек доиграл
        core.take_events();
        let starts = sh.borrow().starts.len();
        core.finish_seek(req, target, Fake::prepare("/a", target))
            .unwrap();
        let s = last_state(&mut core);
        assert!(!s.playing, "после конца seek оставляет остановку");
        assert_eq!(s.position, 20.0);
        assert_eq!(sh.borrow().starts.len(), starts, "голос не создаётся");
        core.tick(Instant::now());
        assert!(core.take_events().is_empty(), "ended не повторяется");
        assert_eq!(core.toggle(), Some((id("/a"), 20.0)));
    }

    #[test]
    fn cancel_load_resets_loading_only_for_current_request() {
        let (mut core, _) = setup();
        let r1 = core.begin_load(&id("/a"), 0.0);
        let r2 = core.begin_load(&id("/b"), 0.0);
        core.take_events();
        core.cancel_load(r1);
        assert!(core.take_events().is_empty());
        assert!(core.state().loading);
        core.cancel_load(r2);
        let s = last_state(&mut core);
        assert!(!s.loading && s.track_id.is_none());
    }

    #[test]
    fn reset_on_system_device_does_not_reopen_output() {
        let (mut core, sh) = setup();
        let opens = sh.borrow().opens;
        core.reset();
        assert_eq!(sh.borrow().opens, opens);
        core.set_device(Some("USB".into())).unwrap();
        let opens = sh.borrow().opens;
        core.reset();
        assert_eq!(sh.borrow().opens, opens + 1, "был выбран USB — переоткрыть");
    }
}
