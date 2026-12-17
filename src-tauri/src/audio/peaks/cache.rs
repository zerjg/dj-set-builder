//! Кэш пиков на диске и LRU в памяти (§9.2, SES-09, D-15).
//!
//! Файл `<hex ключа>.peaks`: магия `DJSP`, версия формата (1 байт), `duration: f64` LE,
//! длина пути `u32` LE, путь (UTF-8, для проверки коллизий ключа), `2 × PEAK_COLUMNS` байт `i8`.
//! Ключ — FNV-1a 64 от `путь + размер + mtime` (собственная реализация: стабильна между версиями
//! Rust, в отличие от `DefaultHasher`).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::audio::PEAK_COLUMNS;

const MAGIC: &[u8; 4] = b"DJSP";
const FORMAT_VERSION: u8 = 1;
const DATA_LEN: usize = PEAK_COLUMNS * 2;
/// Размер LRU в памяти (§9.2).
pub const LRU_CAPACITY: usize = 500;

/// FNV-1a, 64 бита.
pub fn fnv1a64(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in *p {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Путь в форме для ключа: на Windows файловая система не различает регистр, и один файл может
/// прийти с разным регистром (библиотека, Explorer, сессия).
fn key_path(path: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) {
        std::borrow::Cow::Owned(path.to_lowercase())
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}

/// Ключ кэша по пути и снимку файла (размер, mtime).
pub fn key_for(path: &str, size: u64, mtime_nanos: u128) -> u64 {
    fnv1a64(&[
        key_path(path).as_bytes(),
        &[0],
        &size.to_le_bytes(),
        &mtime_nanos.to_le_bytes(),
    ])
}

/// Ключ по метаданным файла.
pub fn key_from_meta(path: &str, meta: &std::fs::Metadata) -> u64 {
    let nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    key_for(path, meta.len(), nanos)
}

pub fn file_path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("{key:016x}.peaks"))
}

pub fn encode(path: &str, duration: f64, peaks: &[i8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(17 + path.len() + peaks.len());
    out.extend_from_slice(MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&duration.to_le_bytes());
    out.extend_from_slice(&(path.len() as u32).to_le_bytes());
    out.extend_from_slice(path.as_bytes());
    out.extend(peaks.iter().map(|v| *v as u8));
    out
}

/// Разбор файла кэша. `None` — повреждён, чужой, другой версии или путь не совпал (коллизия).
pub fn decode(bytes: &[u8], expected_path: &str) -> Option<(Vec<i8>, f64)> {
    let rest = bytes.strip_prefix(MAGIC.as_slice())?;
    let (&ver, rest) = rest.split_first()?;
    if ver != FORMAT_VERSION {
        return None;
    }
    let dur = f64::from_le_bytes(rest.get(..8)?.try_into().ok()?);
    let rest = &rest[8..];
    let plen = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let rest = &rest[4..];
    let path = rest.get(..plen)?;
    let data = &rest[plen..];
    let same_path = std::str::from_utf8(path).is_ok_and(|p| key_path(p) == key_path(expected_path));
    if !same_path || data.len() != DATA_LEN {
        return None;
    }
    if !dur.is_finite() || dur < 0.0 {
        return None;
    }
    Some((data.iter().map(|b| *b as i8).collect(), dur))
}

/// Чтение записи. Попадание обновляет время изменения файла: уборка (`trim`) удаляет давно
/// не использованные записи, а не давно посчитанные (§9.2). Ошибка обновления не мешает чтению.
pub fn read(dir: &Path, key: u64, path: &str) -> Option<(Vec<i8>, f64)> {
    let file = file_path(dir, key);
    let bytes = std::fs::read(&file).ok()?;
    let decoded = decode(&bytes, path)?;
    let _ = std::fs::File::options()
        .append(true)
        .open(&file)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    Some(decoded)
}

/// Атомарная запись: временный файл + rename.
pub fn write(dir: &Path, key: u64, path: &str, duration: f64, peaks: &[i8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let target = file_path(dir, key);
    let tmp = dir.join(format!("{key:016x}.peaks.tmp"));
    let res = std::fs::write(&tmp, encode(path, duration, peaks))
        .and_then(|()| std::fs::rename(&tmp, &target));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn is_entry(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("peaks")
}

/// Уборка при запуске: если записей больше `max`, удаляются давно не использованные (по mtime, его
/// обновляет `read`). Возвращает число
/// удалённых. Ошибки отдельных файлов пропускаются.
pub fn trim(dir: &Path, max: usize) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| is_entry(&e.path()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if entries.len() <= max {
        return 0;
    }
    entries.sort();
    let excess = entries.len() - max;
    entries
        .into_iter()
        .take(excess)
        .filter(|(_, p)| std::fs::remove_file(p).is_ok())
        .count()
}

/// Очистка кэша по файлам: временные (`.tmp`, их пишет воркер) и занятые файлы (ошибки на Windows)
/// пропускаются без ошибки. Пустую папку убираем, если получилось.
pub fn clear_dir(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if is_entry(&p) {
            let _ = std::fs::remove_file(&p);
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// LRU фиксированной ёмкости с O(1) на операцию (амортизированно): порядок хранится очередью
/// пар (ключ, поколение), «обновление» кладёт в конец новую пару, а запись с устаревшим
/// поколением пропускается при вытеснении. Очередь сжимается, когда устаревших пар становится много.
pub struct Lru<V> {
    cap: usize,
    map: HashMap<String, (V, u64)>,
    order: VecDeque<(String, u64)>, // front — самый старый
    gen: u64,
}

impl<V: Clone> Lru<V> {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            map: HashMap::new(),
            order: VecDeque::new(),
            gen: 0,
        }
    }

    fn next_gen(&mut self) -> u64 {
        self.gen += 1;
        self.gen
    }

    fn compact(&mut self) {
        if self.order.len() > self.cap * 2 + 16 {
            let map = &self.map;
            self.order
                .retain(|(k, g)| map.get(k).is_some_and(|(_, cur)| cur == g));
        }
    }

    pub fn get(&mut self, k: &str) -> Option<V> {
        let g = self.next_gen();
        let (v, cur) = self.map.get_mut(k)?;
        *cur = g;
        let v = v.clone();
        self.order.push_back((k.to_string(), g));
        self.compact();
        Some(v)
    }

    pub fn put(&mut self, k: String, v: V) {
        let g = self.next_gen();
        self.map.insert(k.clone(), (v, g));
        self.order.push_back((k, g));
        while self.map.len() > self.cap {
            let Some((old, og)) = self.order.pop_front() else {
                break;
            };
            if self.map.get(&old).is_some_and(|(_, cur)| *cur == og) {
                self.map.remove(&old);
            }
        }
        self.compact();
    }

    pub fn remove(&mut self, k: &str) {
        self.map.remove(k);
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<i8> {
        (0..DATA_LEN).map(|i| (i % 255) as i64 as i8).collect()
    }

    #[test]
    fn key_is_stable() {
        // Зафиксированные значения: смена алгоритма обесценит кэш пользователей.
        assert_eq!(fnv1a64(&[b""]), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(&[b"a"]), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(&[b"foo", b"bar"]), fnv1a64(&[b"foobar"]));
        assert_eq!(key_for("/music/a.mp3", 1234, 5678), 10857136409835108793);
        assert_ne!(
            key_for("/music/a.mp3", 1234, 5678),
            key_for("/music/a.mp3", 1235, 5678)
        );
        assert_ne!(
            key_for("/music/a.mp3", 1234, 5678),
            key_for("/music/a.mp3", 1234, 5679)
        );
    }

    #[test]
    fn roundtrip_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("peaks");
        let p = sample();
        write(&sub, 42, "/a/Трек.mp3", 12.5, &p).unwrap();
        assert!(file_path(&sub, 42).ends_with("000000000000002a.peaks"));
        let (got, dur) = read(&sub, 42, "/a/Трек.mp3").unwrap();
        assert_eq!(got, p);
        assert_eq!(dur, 12.5);
        assert!(!sub.join("000000000000002a.peaks.tmp").exists());
    }

    #[test]
    fn collision_is_miss() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), 1, "/a.mp3", 1.0, &sample()).unwrap();
        assert!(read(dir.path(), 1, "/b.mp3").is_none());
    }

    #[test]
    fn corrupted_is_miss() {
        let good = encode("/a.mp3", 1.0, &sample());
        assert!(decode(&good, "/a.mp3").is_some());
        assert!(decode(&good[..good.len() - 1], "/a.mp3").is_none());
        let mut extra = good.clone();
        extra.push(0);
        assert!(decode(&extra, "/a.mp3").is_none());
        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        assert!(decode(&bad_magic, "/a.mp3").is_none());
        let mut bad_ver = good.clone();
        bad_ver[4] = 99;
        assert!(decode(&bad_ver, "/a.mp3").is_none());
        let mut nan = good.clone();
        nan[5..13].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(decode(&nan, "/a.mp3").is_none());
        assert!(decode(b"", "/a.mp3").is_none());
        assert!(decode(b"DJSP", "/a.mp3").is_none());
        // Длина пути больше файла.
        let mut huge = good;
        huge[13..17].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&huge, "/a.mp3").is_none());

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file_path(dir.path(), 7), b"garbage").unwrap();
        assert!(read(dir.path(), 7, "/a.mp3").is_none());
        // Перезапись поверх повреждённого.
        write(dir.path(), 7, "/a.mp3", 2.0, &sample()).unwrap();
        assert!(read(dir.path(), 7, "/a.mp3").is_some());
    }

    #[test]
    fn lru_evicts_oldest_and_touches() {
        let mut l: Lru<u32> = Lru::new(3);
        l.put("a".into(), 1);
        l.put("b".into(), 2);
        l.put("c".into(), 3);
        assert_eq!(l.get("a"), Some(1)); // a теперь свежий
        l.put("d".into(), 4); // вытесняется b
        assert_eq!(l.get("b"), None);
        assert_eq!(l.get("a"), Some(1));
        assert_eq!(l.get("c"), Some(3));
        l.put("a".into(), 10);
        assert_eq!(l.get("a"), Some(10));
        assert_eq!(l.len(), 3);
        l.remove("a");
        assert_eq!(l.len(), 2);
        l.clear();
        assert_eq!(l.len(), 0);
    }

    #[test]
    fn read_marks_entry_as_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
        for k in 0..3u64 {
            write(dir.path(), k, "/a", 1.0, &sample()).unwrap();
            std::fs::File::options()
                .write(true)
                .open(file_path(dir.path(), k))
                .unwrap()
                .set_modified(old + std::time::Duration::from_secs(k))
                .unwrap();
        }
        // Самая старая запись прочитана — уборка удаляет следующую по давности.
        assert!(read(dir.path(), 0, "/a").is_some());
        assert_eq!(trim(dir.path(), 2), 1);
        assert!(file_path(dir.path(), 0).exists());
        assert!(!file_path(dir.path(), 1).exists());
        // Промах (чужой путь) время не трогает.
        let before = std::fs::metadata(file_path(dir.path(), 2))
            .unwrap()
            .modified()
            .unwrap();
        assert!(read(dir.path(), 2, "/другой").is_none());
        let after = std::fs::metadata(file_path(dir.path(), 2))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn trim_removes_oldest() {
        let dir = tempfile::tempdir().unwrap();
        for k in 0..5u64 {
            write(dir.path(), k, "/a", 1.0, &sample()).unwrap();
            let f = std::fs::File::options()
                .write(true)
                .open(file_path(dir.path(), k))
                .unwrap();
            f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 + k))
                .unwrap();
        }
        std::fs::write(dir.path().join("x.peaks.tmp"), b"t").unwrap();
        assert_eq!(trim(dir.path(), 5), 0);
        assert_eq!(trim(dir.path(), 3), 2);
        assert!(read(dir.path(), 0, "/a").is_none());
        assert!(read(dir.path(), 1, "/a").is_none());
        assert!(read(dir.path(), 2, "/a").is_some());
        assert!(read(dir.path(), 4, "/a").is_some());
        assert!(dir.path().join("x.peaks.tmp").exists());
        assert_eq!(trim(&dir.path().join("none"), 1), 0);
    }

    #[test]
    fn clear_skips_tmp_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("peaks");
        write(&sub, 1, "/a", 1.0, &sample()).unwrap();
        std::fs::write(sub.join("2.peaks.tmp"), b"t").unwrap();
        clear_dir(&sub);
        assert!(read(&sub, 1, "/a").is_none());
        assert!(sub.join("2.peaks.tmp").exists());
        clear_dir(&dir.path().join("nope")); // не паникует
    }

    #[test]
    fn lru_is_fast_on_many_hits() {
        let mut l: Lru<u32> = Lru::new(20_000);
        for i in 0..20_000 {
            l.put(format!("/m/{i}"), i);
        }
        let t = std::time::Instant::now();
        for r in 0..5 {
            for i in 0..20_000 {
                assert_eq!(l.get(&format!("/m/{i}")), Some(i));
            }
            let _ = r;
        }
        let el = t.elapsed();
        println!("LRU: 100000 попаданий при 20000 записей: {el:?}");
        assert!(el < std::time::Duration::from_secs(2));
        assert_eq!(l.len(), 20_000);
        assert!(l.order.len() <= 20_000 * 2 + 16 + 1);
        l.put("new".into(), 1);
        assert_eq!(l.len(), 20_000);
        assert_eq!(l.get("/m/0"), None); // самый давний по последнему обращению
    }
}
