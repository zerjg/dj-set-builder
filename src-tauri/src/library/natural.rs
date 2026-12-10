//! Натуральная сортировка имён (LIB-02): «Track 2» < «Track 10», без учёта регистра.
//!
//! Своя реализация (около 50 строк) вместо крейта: нужен Unicode-регистр, корректный порядок
//! «ё» в кириллице и детерминированный итог при равенстве; готовые крейты этого не дают без обвязки.
//!
//! Сравнение идёт по NFC-представлению: имена с macOS (HFS+) приходят в NFD («й» = «и» + U+0306),
//! и без нормализации «й»/«ё» сортировались бы как «и»/«е» с лишним символом. Сами имена и
//! идентификаторы не меняются.

use std::cmp::Ordering;
use std::iter::Peekable;

use unicode_normalization::UnicodeNormalization;

/// Ключ символа для сравнения: нижний регистр; «ё» ставится между «е» и «ж».
fn key(c: char) -> u32 {
    if c == 'ё' {
        'е' as u32 * 2 + 1
    } else {
        c as u32 * 2
    }
}

fn lower_chars(s: &str) -> Peekable<impl Iterator<Item = char> + '_> {
    s.nfc().flat_map(char::to_lowercase).peekable()
}

/// Сравнивает числовые группы без аллокаций: ведущие нули пропускаются, больше значащих цифр —
/// больше число, при равной длине решает первая различающаяся цифра.
fn cmp_digit_runs<I: Iterator<Item = char>>(
    ia: &mut Peekable<I>,
    ib: &mut Peekable<I>,
) -> Ordering {
    fn skip_zeros<I: Iterator<Item = char>>(it: &mut Peekable<I>) {
        while it.peek() == Some(&'0') {
            it.next();
        }
    }
    skip_zeros(ia);
    skip_zeros(ib);
    let mut first_diff = Ordering::Equal;
    loop {
        let da = ia.peek().copied().filter(char::is_ascii_digit);
        let db = ib.peek().copied().filter(char::is_ascii_digit);
        match (da, db) {
            (Some(x), Some(y)) => {
                if first_diff == Ordering::Equal {
                    first_diff = x.cmp(&y);
                }
                ia.next();
                ib.next();
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return first_diff,
        }
    }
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
                let ord = cmp_digit_runs(&mut ia, &mut ib);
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
    fn nfd_sorts_like_nfc() {
        // NFD: «й» = и + U+0306, «ё» = е + U+0308.
        let nfd_y = "\u{0438}\u{0306}";
        let nfd_yo = "\u{0435}\u{0308}";
        // Порядок как у NFC: «ий» < «к», «ё» между «е» и «ж», «й» после «и» и до «к».
        let mut nfd = [nfd_y, "я", "ж", nfd_yo, "е", "к", "и"];
        let mut nfc = ["й", "я", "ж", "ё", "е", "к", "и"];
        nfd.sort_by(|a, b| natural_cmp(a, b));
        nfc.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(nfc, ["е", "ё", "ж", "и", "й", "к", "я"]);
        let nfd_as_nfc: Vec<String> = nfd.iter().map(|s| s.nfc().collect()).collect();
        assert_eq!(nfd_as_nfc, nfc);
        // Внутри имени: «й» (NFD) между «и» и «к».
        let name = format!("Трек {nfd_y}");
        assert_eq!(natural_cmp(&name, "Трек к"), Ordering::Less);
        assert_eq!(natural_cmp(&name, "Трек и"), Ordering::Greater);
    }

    #[test]
    fn nfd_equal_to_nfc_is_stable_by_original() {
        // Эквивалентные строки: ничья решается исходными строками, порядок детерминирован.
        let nfd = "\u{0438}\u{0306}";
        assert_eq!(natural_cmp(nfd, "й"), nfd.cmp("й"));
        assert_eq!(natural_cmp("й", nfd), "й".cmp(nfd));
        let mut v = vec!["й", nfd, "й", nfd];
        v.sort_by(|a, b| natural_cmp(a, b));
        let mut w = vec![nfd, "й", nfd, "й"];
        w.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, w);
    }

    #[test]
    fn huge_numbers_and_leading_zeros() {
        let big = "9".repeat(200);
        let bigger = format!("1{}", "0".repeat(200));
        let a = format!("x{big}y");
        let b = format!("x{bigger}y");
        assert_eq!(natural_cmp(&a, &b), Ordering::Less);
        assert_eq!(natural_cmp(&b, &a), Ordering::Greater);
        let padded = format!("x{}{}y", "0".repeat(300), big);
        // Равны численно: решает исходная строка, порядок полный и антисимметричный.
        assert_eq!(natural_cmp(&padded, &a), padded.cmp(&a));
        assert_eq!(natural_cmp(&a, &padded), a.cmp(&padded));
        assert_eq!(natural_cmp(&padded, &b), Ordering::Less);
        assert_eq!(natural_cmp("a000", "a0"), "a000".cmp("a0"));
        assert_eq!(natural_cmp("a0001b", "a2b"), Ordering::Less);
        assert_eq!(natural_cmp("a10", "a09"), Ordering::Greater);
        assert_eq!(natural_cmp("a1a", "a1b"), Ordering::Less);
    }

    #[test]
    fn prefix_is_smaller() {
        assert_eq!(natural_cmp("Track", "Track 1"), Ordering::Less);
        assert_eq!(natural_cmp("Track 1 b.mp3", "Track 1.mp3"), Ordering::Less);
    }
}
