//! Натуральная сортировка имён (LIB-02): «Track 2» < «Track 10», без учёта регистра.
//!
//! Своя реализация (около 50 строк) вместо крейта: нужен Unicode-регистр, корректный порядок
//! «ё» в кириллице и детерминированный итог при равенстве; готовые крейты этого не дают без обвязки.

use std::cmp::Ordering;
use std::iter::Peekable;

/// Ключ символа для сравнения: нижний регистр; «ё» ставится между «е» и «ж».
fn key(c: char) -> u32 {
    if c == 'ё' {
        'е' as u32 * 2 + 1
    } else {
        c as u32 * 2
    }
}

fn lower_chars(s: &str) -> Peekable<impl Iterator<Item = char> + '_> {
    s.chars().flat_map(char::to_lowercase).peekable()
}

fn take_digits<I: Iterator<Item = char>>(it: &mut Peekable<I>) -> String {
    let mut s = String::new();
    while let Some(&c) = it.peek() {
        if c.is_ascii_digit() {
            s.push(c);
            it.next();
        } else {
            break;
        }
    }
    s
}

/// Сравнивает две строки «по-человечески». При полном равенстве (с точностью до регистра и
/// ведущих нулей) порядок определяется исходными строками, поэтому он стабилен.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = lower_chars(a);
    let mut ib = lower_chars(b);
    loop {
        match (ia.peek().copied(), ib.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) if ca.is_ascii_digit() && cb.is_ascii_digit() => {
                let da = take_digits(&mut ia);
                let db = take_digits(&mut ib);
                let ta = da.trim_start_matches('0');
                let tb = db.trim_start_matches('0');
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(ca), Some(cb)) => {
                let ord = key(ca).cmp(&key(cb));
                if ord != Ordering::Equal {
                    return ord;
                }
                ia.next();
                ib.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut v: Vec<&str>) -> Vec<&str> {
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }

    #[test]
    fn numbers_are_numeric() {
        assert_eq!(
            sorted(vec!["Track 10", "Track 2", "Track 1"]),
            ["Track 1", "Track 2", "Track 10"]
        );
        assert_eq!(
            sorted(vec!["a10b", "a9b", "a100b"]),
            ["a9b", "a10b", "a100b"]
        );
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(sorted(vec!["b", "A", "a", "B"]), ["A", "a", "B", "b"]);
        assert_eq!(natural_cmp("track 1", "TRACK 2"), Ordering::Less);
    }

    #[test]
    fn cyrillic() {
        assert_eq!(
            sorted(vec!["Яблоко", "бас", "Ёлка", "Жара", "ехо", "Арт"]),
            ["Арт", "бас", "ехо", "Ёлка", "Жара", "Яблоко"]
        );
        assert_eq!(natural_cmp("ТРЕК 2", "трек 10"), Ordering::Less);
    }

    #[test]
    fn ties_are_stable_by_original() {
        assert_eq!(natural_cmp("a", "A"), Ordering::Greater); // 'a' (0x61) > 'A' (0x41)
        assert_eq!(natural_cmp("A", "a"), Ordering::Less);
        assert_eq!(natural_cmp("a01", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
    }

    #[test]
    fn prefix_is_smaller() {
        assert_eq!(natural_cmp("Track", "Track 1"), Ordering::Less);
        assert_eq!(natural_cmp("Track 1 b.mp3", "Track 1.mp3"), Ordering::Less);
    }
}
