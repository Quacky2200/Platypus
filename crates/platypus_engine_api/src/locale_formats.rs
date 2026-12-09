// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Numbers and dates written as a locale writes them (`M11-LOC-05..06`): decimal and grouping
//! separators, percent signs, and date and time patterns with month and weekday names, after
//! CLDR's for English (US and the rest), French, German, Spanish, Italian, Portuguese, Dutch,
//! Russian, Polish, Japanese, Chinese and Korean. Other languages use US English's. A pattern is
//! CLDR's skeleton letters: `y` year (`yy` two digits), `M` / `MM` month number, `MMM` / `MMMM`
//! its name, `d` / `dd` day, `EEEE` weekday, `H` / `HH` 24-hour, `h` 12-hour, `mm`, `ss`, `a` the
//! half of the day, and text in single quotes.

/// How a locale writes numbers.
struct NumberStyle {
    decimal: &'static str,
    group: &'static str,
    /// Digits the whole part must have before it is grouped (Spanish and Polish: 5).
    min_grouping: usize,
    /// Lakh grouping: the last three digits, then twos (Hindi, English in India).
    lakh: bool,
    /// The percent pattern around the number (`{}`).
    percent: &'static str,
}

/// How a locale writes dates and times.
#[derive(Clone, Copy)]
struct DateStyle {
    short: &'static str,
    medium: &'static str,
    long: &'static str,
    full: &'static str,
    time: &'static str,
    time_seconds: &'static str,
    months: [&'static str; 12],
    months_short: [&'static str; 12],
    weekdays: [&'static str; 7],
    am_pm: [&'static str; 2],
}

const NNBSP: &str = "\u{202F}";
const NBSP: &str = "\u{00A0}";

fn split(locale: &str) -> (String, String) {
    let mut parts = locale.split(['-', '_']);
    let lang = parts.next().unwrap_or("").to_ascii_lowercase();
    let region = parts
        .find(|p| p.len() == 2 || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
        .unwrap_or("")
        .to_ascii_uppercase();
    (lang, region)
}

fn number_style(locale: &str) -> NumberStyle {
    let (lang, region) = split(locale);
    let style = |decimal, group, percent| NumberStyle {
        decimal,
        group,
        min_grouping: 1,
        lakh: false,
        percent,
    };
    match (lang.as_str(), region.as_str()) {
        ("en", "IN") | ("hi", _) => NumberStyle {
            lakh: true,
            ..style(".", ",", "{}%")
        },
        ("de", "CH") => style(".", "\u{2019}", "{}%"),
        ("fr", "CH") => style(",", NNBSP, "{}%"),
        ("fr", _) => style(",", NNBSP, "{}\u{202F}%"),
        ("de" | "nl" | "id" | "da", _) => style(",", ".", "{}\u{00A0}%"),
        ("it", _) => style(",", ".", "{}%"),
        ("pt", "PT") => style(",", NBSP, "{}%"),
        ("pt", _) => style(",", ".", "{}%"),
        ("tr", _) => style(",", ".", "%{}"),
        ("es", _) => NumberStyle {
            min_grouping: 2,
            ..style(",", ".", "{}\u{00A0}%")
        },
        ("pl", _) => NumberStyle {
            min_grouping: 2,
            ..style(",", NBSP, "{}%")
        },
        ("ru" | "uk" | "cs" | "sk" | "sv" | "nb" | "no" | "fi", _) => {
            style(",", NBSP, "{}\u{00A0}%")
        }
        _ => style(".", ",", "{}%"),
    }
}

/// `whole` (digits only) with the locale's group separators.
fn group(whole: &str, s: &NumberStyle) -> String {
    let n = whole.len();
    if n < 4 || n < 3 + s.min_grouping {
        return whole.to_owned();
    }
    // Where each group starts, from the right: three, then threes (or twos for lakhs).
    let mut cuts = vec![n - 3];
    let step = if s.lakh { 2 } else { 3 };
    while let Some(&last) = cuts.last() {
        if last <= step {
            break;
        }
        cuts.push(last - step);
    }
    let mut out = String::new();
    let mut start = 0;
    for cut in cuts.into_iter().rev() {
        out.push_str(&whole[start..cut]);
        out.push_str(s.group);
        start = cut;
    }
    out.push_str(&whole[start..]);
    out
}

/// `value` as `locale` writes it, with `decimals` digits after the point (NaN: as many as needed,
/// up to three, as `Intl.NumberFormat` does).
pub fn format_number(value: f64, decimals: f64, locale: &str) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-∞" } else { "∞" }.to_owned();
    }
    let s = number_style(locale);
    let fixed = if decimals.is_nan() {
        let t = format!("{:.3}", value.abs());
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        format!("{:.*}", decimals.clamp(0.0, 20.0) as usize, value.abs())
    };
    let (whole, frac) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let mut out = String::new();
    // A value that rounds to zero loses its sign, as `Intl` writes 0 for -0.0001.
    if value < 0.0 && fixed.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.push('-');
    }
    out.push_str(&group(whole, &s));
    if !frac.is_empty() {
        out.push_str(s.decimal);
        out.push_str(frac);
    }
    out
}

/// `fraction` (0.5 is half) as a percentage, `decimals` after the point (NaN: none).
pub fn format_percent(fraction: f64, decimals: f64, locale: &str) -> String {
    let d = if decimals.is_nan() { 0.0 } else { decimals };
    let n = format_number(fraction * 100.0, d, locale);
    number_style(locale).percent.replace("{}", &n)
}

const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const EN_WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const NUMBERED: [&str; 12] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
];
const CJK_WEEKDAYS_JA: [&str; 7] = [
    "日曜日",
    "月曜日",
    "火曜日",
    "水曜日",
    "木曜日",
    "金曜日",
    "土曜日",
];

fn date_style(locale: &str) -> DateStyle {
    let (lang, region) = split(locale);
    let en = DateStyle {
        short: "M/d/y",
        medium: "MMM d, y",
        long: "MMMM d, y",
        full: "EEEE, MMMM d, y",
        time: "h:mm a",
        time_seconds: "h:mm:ss a",
        months: EN_MONTHS,
        months_short: EN_MONTHS_SHORT,
        weekdays: EN_WEEKDAYS,
        am_pm: ["AM", "PM"],
    };
    let day_first = |short, medium, long, full, time, time_seconds| DateStyle {
        short,
        medium,
        long,
        full,
        time,
        time_seconds,
        ..en
    };
    match lang.as_str() {
        "en" if region.is_empty() || matches!(region.as_str(), "US" | "PH" | "CA") => {
            if region == "CA" {
                // English Canada writes ISO short dates.
                DateStyle {
                    short: "y-MM-dd",
                    ..en
                }
            } else {
                en
            }
        }
        "en" => day_first(
            "dd/MM/y",
            "d MMM y",
            "d MMMM y",
            "EEEE d MMMM y",
            "HH:mm",
            "HH:mm:ss",
        ),
        "fr" => DateStyle {
            months: [
                "janvier",
                "février",
                "mars",
                "avril",
                "mai",
                "juin",
                "juillet",
                "août",
                "septembre",
                "octobre",
                "novembre",
                "décembre",
            ],
            months_short: [
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ],
            weekdays: [
                "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
            ],
            ..day_first(
                "dd/MM/y",
                "d MMM y",
                "d MMMM y",
                "EEEE d MMMM y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "de" => DateStyle {
            months: [
                "Januar",
                "Februar",
                "März",
                "April",
                "Mai",
                "Juni",
                "Juli",
                "August",
                "September",
                "Oktober",
                "November",
                "Dezember",
            ],
            weekdays: [
                "Sonntag",
                "Montag",
                "Dienstag",
                "Mittwoch",
                "Donnerstag",
                "Freitag",
                "Samstag",
            ],
            ..day_first(
                "dd.MM.y",
                "dd.MM.y",
                "d. MMMM y",
                "EEEE, d. MMMM y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "es" => DateStyle {
            months: [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre",
            ],
            months_short: [
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
            ],
            weekdays: [
                "domingo",
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
            ],
            ..day_first(
                "d/M/y",
                "d MMM y",
                "d 'de' MMMM 'de' y",
                "EEEE, d 'de' MMMM 'de' y",
                "H:mm",
                "H:mm:ss",
            )
        },
        "it" => DateStyle {
            months: [
                "gennaio",
                "febbraio",
                "marzo",
                "aprile",
                "maggio",
                "giugno",
                "luglio",
                "agosto",
                "settembre",
                "ottobre",
                "novembre",
                "dicembre",
            ],
            months_short: [
                "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
            ],
            weekdays: [
                "domenica",
                "lunedì",
                "martedì",
                "mercoledì",
                "giovedì",
                "venerdì",
                "sabato",
            ],
            ..day_first(
                "dd/MM/y",
                "d MMM y",
                "d MMMM y",
                "EEEE d MMMM y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "pt" => DateStyle {
            months: [
                "janeiro",
                "fevereiro",
                "março",
                "abril",
                "maio",
                "junho",
                "julho",
                "agosto",
                "setembro",
                "outubro",
                "novembro",
                "dezembro",
            ],
            months_short: [
                "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.",
                "nov.", "dez.",
            ],
            weekdays: [
                "domingo",
                "segunda-feira",
                "terça-feira",
                "quarta-feira",
                "quinta-feira",
                "sexta-feira",
                "sábado",
            ],
            ..day_first(
                "dd/MM/y",
                "d 'de' MMM 'de' y",
                "d 'de' MMMM 'de' y",
                "EEEE, d 'de' MMMM 'de' y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "nl" => DateStyle {
            months: [
                "januari",
                "februari",
                "maart",
                "april",
                "mei",
                "juni",
                "juli",
                "augustus",
                "september",
                "oktober",
                "november",
                "december",
            ],
            months_short: [
                "jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
            ],
            weekdays: [
                "zondag",
                "maandag",
                "dinsdag",
                "woensdag",
                "donderdag",
                "vrijdag",
                "zaterdag",
            ],
            ..day_first(
                "dd-MM-y",
                "d MMM y",
                "d MMMM y",
                "EEEE d MMMM y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        // Russian and Polish dates take the month's genitive ("9 декабря").
        "ru" => DateStyle {
            months: [
                "января",
                "февраля",
                "марта",
                "апреля",
                "мая",
                "июня",
                "июля",
                "августа",
                "сентября",
                "октября",
                "ноября",
                "декабря",
            ],
            months_short: [
                "янв.",
                "февр.",
                "мар.",
                "апр.",
                "мая",
                "июн.",
                "июл.",
                "авг.",
                "сент.",
                "окт.",
                "нояб.",
                "дек.",
            ],
            weekdays: [
                "воскресенье",
                "понедельник",
                "вторник",
                "среда",
                "четверг",
                "пятница",
                "суббота",
            ],
            ..day_first(
                "dd.MM.y",
                "d MMM y 'г.'",
                "d MMMM y 'г.'",
                "EEEE, d MMMM y 'г.'",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "pl" => DateStyle {
            months: [
                "stycznia",
                "lutego",
                "marca",
                "kwietnia",
                "maja",
                "czerwca",
                "lipca",
                "sierpnia",
                "września",
                "października",
                "listopada",
                "grudnia",
            ],
            months_short: [
                "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
            ],
            weekdays: [
                "niedziela",
                "poniedziałek",
                "wtorek",
                "środa",
                "czwartek",
                "piątek",
                "sobota",
            ],
            ..day_first(
                "d.MM.y",
                "d MMM y",
                "d MMMM y",
                "EEEE, d MMMM y",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "ja" => DateStyle {
            months: NUMBERED,
            months_short: NUMBERED,
            weekdays: CJK_WEEKDAYS_JA,
            ..day_first(
                "y/MM/dd",
                "y/MM/dd",
                "y年M月d日",
                "y年M月d日EEEE",
                "H:mm",
                "H:mm:ss",
            )
        },
        "zh" => DateStyle {
            months: NUMBERED,
            months_short: NUMBERED,
            weekdays: [
                "星期日",
                "星期一",
                "星期二",
                "星期三",
                "星期四",
                "星期五",
                "星期六",
            ],
            ..day_first(
                "y/M/d",
                "y年M月d日",
                "y年M月d日",
                "y年M月d日EEEE",
                "HH:mm",
                "HH:mm:ss",
            )
        },
        "ko" => DateStyle {
            months: NUMBERED,
            months_short: NUMBERED,
            weekdays: [
                "일요일",
                "월요일",
                "화요일",
                "수요일",
                "목요일",
                "금요일",
                "토요일",
            ],
            am_pm: ["오전", "오후"],
            ..day_first(
                "yy. M. d.",
                "y. M. d.",
                "y년 M월 d일",
                "y년 M월 d일 EEEE",
                "a h:mm",
                "a h:mm:ss",
            )
        },
        _ => en,
    }
}

/// A date and time's fields, as the calendar shows them.
#[derive(Clone, Copy, Debug)]
pub struct Fields {
    pub year: i64,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    /// 0 (Sunday) to 6.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `f` written by `pattern` in `style`'s names.
fn write(pattern: &str, f: &Fields, style: &DateStyle) -> String {
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // Quoted text, up to the next quote.
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let mut run = 1;
        while i + run < chars.len() && chars[i + run] == c {
            run += 1;
        }
        let two = |n: u32| format!("{n:02}");
        let h12 = if f.hour.is_multiple_of(12) {
            12
        } else {
            f.hour % 12
        };
        match (c, run) {
            ('y', 2) => out.push_str(&format!("{:02}", f.year.rem_euclid(100))),
            ('y', _) => out.push_str(&f.year.to_string()),
            ('M', 1) => out.push_str(&f.month.to_string()),
            ('M', 2) => out.push_str(&two(f.month)),
            ('M', 3) => out.push_str(style.months_short[(f.month as usize + 11) % 12]),
            ('M', _) => out.push_str(style.months[(f.month as usize + 11) % 12]),
            ('d', 1) => out.push_str(&f.day.to_string()),
            ('d', _) => out.push_str(&two(f.day)),
            ('E', _) => out.push_str(style.weekdays[f.weekday as usize % 7]),
            ('H', 1) => out.push_str(&f.hour.to_string()),
            ('H', _) => out.push_str(&two(f.hour)),
            ('h', 1) => out.push_str(&h12.to_string()),
            ('h', _) => out.push_str(&two(h12)),
            ('m', _) => out.push_str(&two(f.minute)),
            ('s', _) => out.push_str(&two(f.second)),
            ('a', _) => out.push_str(style.am_pm[usize::from(f.hour >= 12)]),
            _ => {
                for _ in 0..run {
                    out.push(c);
                }
            }
        }
        i += run;
    }
    out
}

/// The date of `f` in `locale`: `style` is `short`, `medium` (the default), `long` or `full`.
pub fn format_date(f: &Fields, style: &str, locale: &str) -> String {
    let d = date_style(locale);
    let pattern = match style {
        "short" => d.short,
        "long" => d.long,
        "full" => d.full,
        _ => d.medium,
    };
    write(pattern, f, &d)
}

/// The time of day of `f` in `locale` (12- or 24-hour as it writes them), with seconds if asked.
pub fn format_time(f: &Fields, seconds: bool, locale: &str) -> String {
    let d = date_style(locale);
    write(if seconds { d.time_seconds } else { d.time }, f, &d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-LOC-05
    #[test]
    fn numbers_take_each_locales_separators_grouping_and_percent_sign() {
        let n = 1234567.891;
        assert_eq!(format_number(n, f64::NAN, "en-US"), "1,234,567.891");
        assert_eq!(format_number(n, 2.0, "de-DE"), "1.234.567,89");
        assert_eq!(format_number(n, 1.0, "fr"), "1\u{202F}234\u{202F}567,9");
        assert_eq!(format_number(n, 0.0, "ru"), "1\u{A0}234\u{A0}568");
        assert_eq!(format_number(n, 0.0, "en-IN"), "12,34,568", "lakhs");
        assert_eq!(format_number(n, 0.0, "de-CH"), "1\u{2019}234\u{2019}568");
        assert_eq!(
            format_number(1234.0, 0.0, "es"),
            "1234",
            "Spanish groups from five digits"
        );
        assert_eq!(format_number(12345.0, 0.0, "es"), "12.345");
        assert_eq!(format_number(-0.5, f64::NAN, "en"), "-0.5");
        assert_eq!(
            format_number(-0.0001, f64::NAN, "en"),
            "0",
            "no sign on a rounded zero"
        );
        assert_eq!(format_number(2.5, f64::NAN, "ja"), "2.5");
        assert_eq!(format_number(999.0, 0.0, "fr"), "999");
        assert_eq!(format_number(f64::INFINITY, 0.0, "en"), "∞");
        assert_eq!(format_percent(0.256, f64::NAN, "en"), "26%");
        assert_eq!(format_percent(0.256, 1.0, "fr"), "25,6\u{202F}%");
        assert_eq!(format_percent(0.5, f64::NAN, "de"), "50\u{A0}%");
        assert_eq!(format_percent(0.5, f64::NAN, "tr"), "%50");
        assert_eq!(
            format_number(1234.5, 1.0, "xx"),
            "1,234.5",
            "unknown: US English"
        );
    }

    // M11-LOC-06
    #[test]
    fn dates_and_times_follow_each_locales_order_names_and_clock() {
        // Wednesday 9 December 2026, 15:05:09.
        let f = Fields {
            year: 2026,
            month: 12,
            day: 9,
            weekday: 3,
            hour: 15,
            minute: 5,
            second: 9,
        };
        assert_eq!(format_date(&f, "short", "en-US"), "12/9/2026");
        assert_eq!(format_date(&f, "short", "en-GB"), "09/12/2026");
        assert_eq!(format_date(&f, "short", "en-CA"), "2026-12-09");
        assert_eq!(format_date(&f, "medium", "en"), "Dec 9, 2026");
        assert_eq!(format_date(&f, "full", "en"), "Wednesday, December 9, 2026");
        assert_eq!(format_date(&f, "long", "en-AU"), "9 December 2026");
        assert_eq!(format_date(&f, "short", "de"), "09.12.2026");
        assert_eq!(
            format_date(&f, "full", "de-AT"),
            "Mittwoch, 9. Dezember 2026"
        );
        assert_eq!(format_date(&f, "long", "fr-FR"), "9 décembre 2026");
        assert_eq!(format_date(&f, "medium", "fr"), "9 déc. 2026");
        assert_eq!(format_date(&f, "long", "es"), "9 de diciembre de 2026");
        assert_eq!(format_date(&f, "long", "ru"), "9 декабря 2026 г.");
        assert_eq!(format_date(&f, "full", "pl"), "środa, 9 grudnia 2026");
        assert_eq!(format_date(&f, "long", "ja"), "2026年12月9日");
        assert_eq!(format_date(&f, "full", "zh-CN"), "2026年12月9日星期三");
        assert_eq!(format_date(&f, "short", "ko"), "26. 12. 9.");
        assert_eq!(format_time(&f, false, "en-US"), "3:05 PM");
        assert_eq!(format_time(&f, true, "en-US"), "3:05:09 PM");
        assert_eq!(format_time(&f, false, "en-GB"), "15:05");
        assert_eq!(format_time(&f, false, "ko"), "오후 3:05");
        assert_eq!(format_time(&f, false, "es"), "15:05");
        let midnight = Fields { hour: 0, ..f };
        assert_eq!(format_time(&midnight, false, "en"), "12:05 AM");
        assert_eq!(format_time(&midnight, false, "ja"), "0:05");
    }
}
