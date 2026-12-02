// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Plural forms per language (`M11-LOC-02`): which of CLDR's cardinal categories (`zero`, `one`,
//! `two`, `few`, `many`, `other`) a count takes in a language, so `Localization.plural` picks
//! `coins.few` for 3 in Russian and `coins.many` for 5. The rules are CLDR's for the language
//! families games are most often translated into; a language not listed uses English's (`one` for
//! exactly 1, else `other`).

/// The parts of a number CLDR's rules use: its integer part, how many fraction digits it shows,
/// and whether it has a fraction at all.
struct Operands {
    n: f64,
    i: u64,
    /// Visible fraction digits (0 for whole numbers).
    v: u32,
}

fn operands(count: f64) -> Operands {
    let n = count.abs();
    let i = n.trunc() as u64;
    let v = if n.fract() == 0.0 {
        0
    } else {
        // As many digits as the shortest form that reads back the same.
        let text = format!("{n}");
        text.split('.').nth(1).map_or(0, |f| f.len() as u32)
    };
    Operands { n, i, v }
}

fn between(x: u64, lo: u64, hi: u64) -> bool {
    (lo..=hi).contains(&x)
}

/// The cardinal category `count` takes in language `lang` (a locale; its language part is used).
pub fn category(lang: &str, count: f64) -> &'static str {
    let lang = lang
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let o = operands(count);
    let (n, i, v) = (o.n, o.i, o.v);
    let whole = v == 0;
    match lang.as_str() {
        // No plural forms.
        "ja" | "zh" | "ko" | "th" | "vi" | "id" | "ms" | "lo" | "my" => "other",
        // 0 and 1 are singular (Portuguese as Brazil's, CLDR's `pt`).
        "fr" | "pt" | "hy" | "kab" => {
            if i <= 1 {
                "one"
            } else {
                "other"
            }
        }
        "ru" | "uk" | "be" => {
            if !whole {
                "other"
            } else if i % 10 == 1 && i % 100 != 11 {
                "one"
            } else if between(i % 10, 2, 4) && !between(i % 100, 12, 14) {
                "few"
            } else {
                "many"
            }
        }
        "hr" | "sr" | "bs" => {
            if whole && i % 10 == 1 && i % 100 != 11 {
                "one"
            } else if whole && between(i % 10, 2, 4) && !between(i % 100, 12, 14) {
                "few"
            } else {
                "other"
            }
        }
        "pl" => {
            if whole && i == 1 {
                "one"
            } else if whole && between(i % 10, 2, 4) && !between(i % 100, 12, 14) {
                "few"
            } else if whole {
                "many"
            } else {
                "other"
            }
        }
        "cs" | "sk" => {
            if whole && i == 1 {
                "one"
            } else if whole && between(i, 2, 4) {
                "few"
            } else if !whole {
                "many"
            } else {
                "other"
            }
        }
        "ar" => {
            let n100 = i % 100;
            if !whole {
                "other"
            } else if i == 0 {
                "zero"
            } else if i == 1 {
                "one"
            } else if i == 2 {
                "two"
            } else if between(n100, 3, 10) {
                "few"
            } else if between(n100, 11, 99) {
                "many"
            } else {
                "other"
            }
        }
        "he" => {
            if whole && i == 1 || i == 0 && !whole {
                "one"
            } else if whole && i == 2 {
                "two"
            } else {
                "other"
            }
        }
        "lt" => {
            if !whole {
                "many"
            } else if i % 10 == 1 && !between(i % 100, 11, 19) {
                "one"
            } else if between(i % 10, 2, 9) && !between(i % 100, 11, 19) {
                "few"
            } else {
                "other"
            }
        }
        "lv" => {
            if whole && (i % 10 == 0 || between(i % 100, 11, 19)) {
                "zero"
            } else if whole && i % 10 == 1 && i % 100 != 11 {
                "one"
            } else {
                "other"
            }
        }
        "ro" => {
            if whole && i == 1 {
                "one"
            } else if !whole || i == 0 || between(i % 100, 2, 19) {
                "few"
            } else {
                "other"
            }
        }
        // English and most of Europe: exactly 1 is singular.
        _ => {
            if whole && i == 1 && n == 1.0 {
                "one"
            } else {
                "other"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms(lang: &str, counts: &[f64]) -> Vec<&'static str> {
        counts.iter().map(|&c| category(lang, c)).collect()
    }

    // M11-LOC-02
    #[test]
    fn counts_take_their_languages_plural_forms() {
        assert_eq!(
            forms("en-GB", &[0.0, 1.0, 2.0, 1.5]),
            ["other", "one", "other", "other"]
        );
        assert_eq!(
            forms("fr", &[0.0, 1.0, 1.5, 2.0]),
            ["one", "one", "one", "other"]
        );
        assert_eq!(forms("ja", &[1.0, 2.0]), ["other", "other"]);
        assert_eq!(
            forms("ru", &[1.0, 2.0, 5.0, 11.0, 21.0, 22.0, 25.0, 112.0, 1.5]),
            [
                "one", "few", "many", "many", "one", "few", "many", "many", "other"
            ]
        );
        assert_eq!(
            forms("pl", &[1.0, 2.0, 5.0, 12.0, 22.0, 101.0]),
            ["one", "few", "many", "many", "few", "many"]
        );
        assert_eq!(
            forms("cs", &[1.0, 3.0, 5.0, 0.5]),
            ["one", "few", "other", "many"]
        );
        assert_eq!(
            forms("ar", &[0.0, 1.0, 2.0, 3.0, 11.0, 100.0, 103.0]),
            ["zero", "one", "two", "few", "many", "other", "few"]
        );
        assert_eq!(forms("he", &[1.0, 2.0, 3.0]), ["one", "two", "other"]);
        assert_eq!(
            forms("lt", &[1.0, 2.0, 11.0, 0.5]),
            ["one", "few", "other", "many"]
        );
        assert_eq!(
            forms("lv", &[0.0, 1.0, 11.0, 2.0]),
            ["zero", "one", "zero", "other"]
        );
        assert_eq!(forms("ro", &[1.0, 2.0, 20.0]), ["one", "few", "other"]);
        assert_eq!(
            forms("xx", &[1.0, 3.0]),
            ["one", "other"],
            "unknown: English's"
        );
    }
}
