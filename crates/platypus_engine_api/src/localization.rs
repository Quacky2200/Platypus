// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Localization` (`M11-LOC-*`): a game in several languages. String tables come as JSON, one
//! object per locale (`{ "en": { "start": "Start" }, "fr": { "start": "Commencer" } }`), and can be
//! loaded in parts (one file per language). `get(key)` answers in the current `locale`, falling
//! back from a regional locale to its language (`fr-CA` to `fr`) and then to `defaultLocale`; a key
//! nobody has comes back as itself, so a missing string shows rather than vanishing. `format` fills
//! `{0}`, `{1}` or `{name}` placeholders, `plural(key, n)` picks `key.zero`, `key.one` or
//! `key.other` (English-style rules: other languages' plural forms are still to come). The locale
//! starts as the player's system language; `onChanged` listeners hear a switch, so the UI can
//! redraw. `fontFor(locale)` names the font family a language wants (CJK text, say).

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::Value;
use ts_api::callback::{Callback, Listeners, emit};
use ts_api::ts_api;

#[derive(Default)]
struct State {
    /// locale -> key -> text.
    tables: BTreeMap<String, BTreeMap<String, String>>,
    /// Empty: not chosen yet (the system language until set).
    locale: String,
    default_locale: String,
    fonts: BTreeMap<String, String>,
    listeners: Listeners<(String,)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every table and setting (a new run).
pub fn reset() {
    st(|s| *s = State::default());
}

/// Adds the strings of a JSON table (`{ locale: { key: text } }`); keys already there are replaced.
pub fn load(json: &str) -> Result<usize, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("localization: {e}"))?;
    let locales = v
        .as_object()
        .ok_or("localization: a table is an object of locales")?;
    let mut added = 0;
    st(|s| {
        for (locale, strings) in locales {
            let table = s.tables.entry(locale.clone()).or_default();
            for (k, text) in strings.as_object().into_iter().flatten() {
                if let Some(t) = text.as_str() {
                    table.insert(k.clone(), t.to_owned());
                    added += 1;
                }
            }
        }
    });
    Ok(added)
}

/// The locale in use: the one set, or the system's.
pub fn locale() -> String {
    let set = st(|s| s.locale.clone());
    if set.is_empty() {
        crate::app::system_language()
    } else {
        set
    }
}

/// Where to look for a key, in order: the locale, its language, the default.
fn chain(locale: &str) -> Vec<String> {
    let mut out = vec![locale.to_owned()];
    if let Some((lang, _)) = locale.split_once(['-', '_']) {
        out.push(lang.to_owned());
    }
    let default = st(|s| s.default_locale.clone());
    let default = if default.is_empty() {
        "en".to_owned()
    } else {
        default
    };
    if !out.contains(&default) {
        out.push(default);
    }
    out
}

/// The text of `key` in the current locale (falling back), or the key itself.
pub fn get(key: &str) -> String {
    lookup(key).unwrap_or_else(|| key.to_owned())
}

fn lookup(key: &str) -> Option<String> {
    let chain = chain(&locale());
    st(|s| {
        chain
            .iter()
            .find_map(|l| s.tables.get(l).and_then(|t| t.get(key)).cloned())
    })
}

/// Fills `{0}`, `{1}`, .. from `values` by place, and `{name}` from `name=value` entries.
pub fn fill(text: &str, values: &[String]) -> String {
    let mut out = text.to_owned();
    for (i, v) in values.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), v);
        if let Some((name, value)) = v.split_once('=') {
            out = out.replace(&format!("{{{name}}}"), value);
        }
    }
    out
}

/// `key.zero` (when it exists) for 0, `key.one` for 1, `key.other` otherwise, with `{0}` the count.
pub fn plural(key: &str, count: f64) -> String {
    // A `.zero` string, when the table has one, always reads "none" for 0; otherwise the
    // language's own form (`plurals.rs`), falling back to `.other`.
    let locale = st(|s| s.locale.clone());
    let form = if count == 0.0 && lookup(&format!("{key}.zero")).is_some() {
        "zero"
    } else {
        crate::plurals::category(&locale, count)
    };
    let text = lookup(&format!("{key}.{form}"))
        .or_else(|| lookup(&format!("{key}.other")))
        .unwrap_or_else(|| key.to_owned());
    let n = if count.fract() == 0.0 {
        format!("{}", count as i64)
    } else {
        count.to_string()
    };
    fill(&text, &[n])
}

/// Makes `locale` current; the listeners hear it (once per change).
pub fn set_locale(locale: &str) {
    let changed = st(|s| {
        let was = s.locale.clone();
        s.locale = locale.to_owned();
        (was != locale).then(|| s.listeners.snapshot())
    });
    if let Some(cbs) = changed {
        emit(&cbs, (locale.to_owned(),));
    }
}

/// A game in several languages: `Localization.load(json)`, then `Localization.get("start")`.
/// See docs/platypus-api.md, "Localization".
#[ts_api(
    namespace = "Localization",
    values(DateTime = Dt [epochMilliseconds: f64, utc: f64])
)]
pub mod localization_api {
    use super::*;
    use crate::datetime::Dt;
    use crate::locale_formats::Fields;

    /// `locale`, or the current one when it is empty.
    fn locale_or_current(locale: &str) -> String {
        if locale.is_empty() {
            super::locale()
        } else {
            locale.to_owned()
        }
    }

    fn fields(t: Dt) -> Fields {
        use crate::datetime::date_time_api as d;
        Fields {
            year: d::year(t) as i64,
            month: d::month(t) as u32,
            day: d::day(t) as u32,
            weekday: d::day_of_week(t) as u32,
            hour: d::hour(t) as u32,
            minute: d::minute(t) as u32,
            second: d::second(t) as u32,
        }
    }

    /// `value` as the language writes numbers: `1,234.5` in English, `1.234,5` in German,
    /// `1 234,5` in French; `decimals` digits after the point (as many as needed up to three
    /// unless given), in `locale` (the current one unless given).
    #[optional(decimals, locale)]
    pub fn format_number(value: f64, decimals: f64, locale: &str) -> String {
        crate::locale_formats::format_number(value, decimals, &locale_or_current(locale))
    }

    /// `fraction` as a percentage the language's way (`26%`, `26 %`, `%26`), `decimals` after the
    /// point (none unless given).
    #[optional(decimals, locale)]
    pub fn format_percent(fraction: f64, decimals: f64, locale: &str) -> String {
        crate::locale_formats::format_percent(fraction, decimals, &locale_or_current(locale))
    }

    /// The date of `date` the language's way: `style` `short` (`12/9/2026`, `09.12.2026`),
    /// `medium` (the default: `Dec 9, 2026`), `long` (`9 décembre 2026`) or `full` (with the
    /// weekday).
    #[optional(style, locale)]
    pub fn format_date(date: Dt, style: &str, locale: &str) -> String {
        crate::locale_formats::format_date(&fields(date), style, &locale_or_current(locale))
    }

    /// The time of day of `date` the language's way (`3:05 PM`, `15:05`), with seconds if asked.
    #[optional(seconds, locale)]
    pub fn format_time(date: Dt, seconds: bool, locale: &str) -> String {
        crate::locale_formats::format_time(&fields(date), seconds, &locale_or_current(locale))
    }

    /// Adds the strings of a JSON table (`{ "en": { "start": "Start" }, "fr": { .. } }`; keys
    /// already there are replaced); how many strings it had. False-y (0, with a log line) when
    /// the text isn't such a table.
    pub fn load(json: &str) -> f64 {
        match super::load(json) {
            Ok(n) => n as f64,
            Err(e) => {
                crate::log::log_api::warning(&e);
                0.0
            }
        }
    }

    /// Adds the strings of a JSON table file of the game (`lang/strings.json`, the same shape as
    /// `load`'s text; a mod can replace it); how many strings it had, 0 (with a log line) when it
    /// can't be read or isn't a table. Read at once: keep tables small, or one file per language.
    pub fn load_file(path: &str) -> f64 {
        let path = crate::assets::resolve(path);
        match platypus_core::read_asset_string(std::path::Path::new("."), &path) {
            Ok(text) => load(&text),
            Err(e) => {
                crate::log::log_api::warning(&format!("Localization.loadFile `{path}`: {e}"));
                0.0
            }
        }
    }

    /// The language in use (`fr`, `en-GB`): the player's system language until set.
    #[property]
    pub fn locale() -> String {
        super::locale()
    }

    pub fn set_locale(locale: &str) {
        super::set_locale(locale);
    }

    /// The language a key falls back to when the current one lacks it (`en` unless set).
    #[property]
    pub fn default_locale() -> String {
        let d = st(|s| s.default_locale.clone());
        if d.is_empty() { "en".into() } else { d }
    }

    pub fn set_default_locale(locale: &str) {
        st(|s| s.default_locale = locale.to_owned());
    }

    /// The locales the tables have, sorted.
    pub fn locales() -> Vec<String> {
        st(|s| s.tables.keys().cloned().collect())
    }

    /// The text of `key` in the current language (or its fallbacks); the key itself when none has it.
    pub fn get(key: &str) -> String {
        super::get(key)
    }

    /// Whether the current language (or a fallback) has `key`.
    pub fn has(key: &str) -> bool {
        super::lookup(key).is_some()
    }

    /// `get(key)` with `{0}`, `{1}` filled from `values` by place and `{name}` from `"name=value"`
    /// entries: `format("hello", ["name=Ada"])`.
    pub fn format(key: &str, values: Vec<String>) -> String {
        super::fill(&super::get(key), &values)
    }

    /// The form of `key` for `count` in the current language, with `{0}` the count: `key.one`,
    /// `key.few`, `key.many` ... as the language has them (CLDR's rules: Russian's 3 is `few`,
    /// its 5 `many`), else `key.other`; a `key.zero` string, when there is one, for 0.
    pub fn plural(key: &str, count: f64) -> String {
        super::plural(key, count)
    }

    /// Which plural form `count` takes in the current language: `zero`, `one`, `two`, `few`,
    /// `many` or `other`.
    pub fn plural_form(count: f64) -> String {
        let locale = st(|s| s.locale.clone());
        crate::plurals::category(&locale, count).to_owned()
    }

    /// Calls `f(locale)` when the language changes; a token for `offChanged`.
    #[subscription(off = "off_changed")]
    pub fn on_changed(f: Callback<(String,)>) -> u32 {
        st(|s| s.listeners.add(f))
    }

    pub fn off_changed(token: u32) -> bool {
        st(|s| s.listeners.remove(token))
    }

    /// The font family a language uses (for `style.fontFamily`), "" for the game's own.
    pub fn font_for(locale: &str) -> String {
        let chain = super::chain(locale);
        st(|s| {
            chain
                .iter()
                .find_map(|l| s.fonts.get(l).cloned())
                .unwrap_or_default()
        })
    }

    /// Sets the font family for a language (CJK text, a script the game's font lacks).
    pub fn set_font(locale: &str, family: &str) {
        st(|s| s.fonts.insert(locale.to_owned(), family.to_owned()));
    }

    /// The font family of the current language ("" for the game's own).
    #[property]
    pub fn font() -> String {
        font_for(&super::locale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    // M11-LOC-01
    #[test]
    fn strings_fall_back_fill_placeholders_pick_plurals_and_switching_is_heard() {
        reset();
        load(r#"{ "en": { "start": "Start", "hello": "Hello, {name}!", "coins.one": "{0} coin", "coins.other": "{0} coins", "quit": "Quit" },
                 "fr": { "start": "Commencer", "hello": "Bonjour, {name} !", "coins.zero": "aucune pièce", "coins.one": "{0} pièce", "coins.other": "{0} pièces" } }"#)
            .unwrap();
        let heard = Rc::new(RefCell::new(Vec::<String>::new()));
        let h = heard.clone();
        localization_api::on_changed(Callback::from_fn(move |(l,): (String,)| {
            h.borrow_mut().push(l)
        }));
        set_locale("fr-CA");
        assert_eq!(get("start"), "Commencer", "fr-CA falls back to fr");
        assert_eq!(get("quit"), "Quit", "then to the default, en");
        assert_eq!(get("nowhere"), "nowhere", "a missing key shows itself");
        assert_eq!(fill(&get("hello"), &["name=Ada".into()]), "Bonjour, Ada !");
        assert_eq!(plural("coins", 0.0), "aucune pièce");
        assert_eq!(plural("coins", 1.0), "1 pièce");
        assert_eq!(plural("coins", 3.0), "3 pièces");
        set_locale("en");
        assert_eq!(
            plural("coins", 0.0),
            "0 coins",
            "no zero form in English: other"
        );
        set_locale("en");
        assert_eq!(*heard.borrow(), ["fr-CA", "en"], "heard once per change");
        localization_api::set_font("ja", "Yu Gothic");
        assert_eq!(localization_api::font_for("ja-JP"), "Yu Gothic");
        assert_eq!(localization_api::font_for("en"), "");
        assert!(load("[1]").is_err());
        reset();
    }

    // M11-LOC-02
    #[test]
    fn russian_counts_pick_one_few_and_many() {
        reset();
        load(r#"{ "en": { "coins.one": "{0} coin", "coins.other": "{0} coins" },
                 "ru": { "coins.one": "{0} монета", "coins.few": "{0} монеты", "coins.many": "{0} монет", "coins.other": "{0} монеты" } }"#)
            .unwrap();
        set_locale("ru");
        assert_eq!(plural("coins", 1.0), "1 монета");
        assert_eq!(plural("coins", 3.0), "3 монеты");
        assert_eq!(plural("coins", 5.0), "5 монет");
        assert_eq!(plural("coins", 21.0), "21 монета");
        assert_eq!(localization_api::plural_form(12.0), "many");
        // English has no `few`: the same count reads `other` there.
        set_locale("en");
        assert_eq!(plural("coins", 3.0), "3 coins");
        reset();
    }

    // M11-LOC-03
    #[test]
    fn a_table_loads_from_a_file_of_the_game() {
        reset();
        let dir = std::env::temp_dir().join(format!("platypus_loc_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("strings.json"),
            r#"{ "de": { "start": "Starten" } }"#,
        )
        .unwrap();
        // The folder as the game's file system, as the app installs one.
        let fs = std::sync::Arc::new(platypus_pack::Vfs::dir(&dir));
        platypus_core::with_asset_fs(fs, || {
            assert_eq!(localization_api::load_file("strings.json"), 1.0);
            assert_eq!(localization_api::load_file("missing.json"), 0.0);
        });
        set_locale("de");
        assert_eq!(get("start"), "Starten");
        let _ = std::fs::remove_dir_all(&dir);
        reset();
    }
}
