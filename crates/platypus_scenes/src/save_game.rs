// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `SaveGame`: save slots (`M11-SAV-*`). A save holds every loaded scene as scene data (what
//! `Scene.toJSON` gives, the active one first) and a string the game chooses (`data`), with the
//! game's save version (`SaveGame.version`) and when it was saved:
//!
//! ```json
//! { "format": "platypus.save", "version": 2, "saved": 1764612345.6, "data": "..", "scenes": [..] }
//! ```
//!
//! Slots are files in the player's data folder (`saves/<slot>.json`, written by a temporary file and
//! a rename), set by the host ([`set_folder`]); without one (screenshot and bench runs, tests) they
//! are kept in memory. Loading replaces the loaded scenes with the saved ones (objects kept with
//! `dontDestroyOnLoad` stay as they are).
//!
//! Migrations are the game's: `SaveGame.versionOf(slot)` says how old a save is, `SaveGame.read(slot)`
//! gives its text, and `SaveGame.loadText(text)` loads what the game made of it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use ts_api::ts_api;

const FORMAT: &str = "platypus.save";

#[derive(Default)]
struct State {
    /// Where slots are files (`None`: kept in `memory`).
    folder: Option<PathBuf>,
    memory: BTreeMap<String, String>,
    /// The game's save version, written into new saves.
    version: f64,
    /// The data string of the save last loaded.
    data: String,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { version: 1.0, ..Default::default() });
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// The folder slots are kept in (`None`: in memory).
pub fn set_folder(folder: Option<PathBuf>) {
    st(|s| s.folder = folder);
}

/// Forgets the version, the last data and the slots kept in memory (a new game, or a test).
pub fn reset() {
    st(|s| {
        s.memory.clear();
        s.version = 1.0;
        s.data.clear();
    });
}

/// A slot's name as a file name: letters, digits, `-` and `_` kept, the rest `_`.
fn file_name(slot: &str) -> String {
    let name: String = slot
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() { "save".into() } else { name }
}

fn write(slot: &str, text: String) -> Result<(), String> {
    match st(|s| s.folder.clone()) {
        Some(folder) => {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            let path = folder.join(format!("{}.json", file_name(slot)));
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
        }
        None => {
            st(|s| s.memory.insert(file_name(slot), text));
            Ok(())
        }
    }
}

/// A slot's text, if there is one.
pub fn read(slot: &str) -> Option<String> {
    match st(|s| s.folder.clone()) {
        Some(folder) => {
            std::fs::read_to_string(folder.join(format!("{}.json", file_name(slot)))).ok()
        }
        None => st(|s| s.memory.get(&file_name(slot)).cloned()),
    }
}

/// Every slot, by name.
pub fn slots() -> Vec<String> {
    match st(|s| s.folder.clone()) {
        Some(folder) => {
            let mut names: Vec<String> = std::fs::read_dir(folder)
                .map(|d| {
                    d.flatten()
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().into_owned();
                            name.strip_suffix(".json").map(str::to_owned)
                        })
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            names
        }
        None => st(|s| s.memory.keys().cloned().collect()),
    }
}

/// Removes a slot; whether there was one.
pub fn delete(slot: &str) -> bool {
    match st(|s| s.folder.clone()) {
        Some(folder) => {
            std::fs::remove_file(folder.join(format!("{}.json", file_name(slot)))).is_ok()
        }
        None => st(|s| s.memory.remove(&file_name(slot)).is_some()),
    }
}

/// The save of `data` and (with `scenes`) the loaded scenes, as text.
pub fn save_text(data: &str, scenes: bool) -> String {
    let active = crate::manager::active();
    let mut order: Vec<u32> = (0..crate::manager::scene_count())
        .map(crate::manager::scene_at)
        .filter(|&h| h != 0 && scenes)
        .collect();
    // The active scene first: it is the one a load makes active.
    order.sort_by_key(|&h| h != active);
    let scenes: Vec<Value> = order
        .into_iter()
        .filter_map(crate::manager::serialize)
        .filter_map(|text| serde_json::from_str(&text).ok())
        .collect();
    let saved = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let doc = json!({
        "format": FORMAT,
        "version": st(|s| s.version),
        "saved": saved,
        "data": data,
        "scenes": scenes,
    });
    serde_json::to_string(&doc).unwrap_or_default()
}

/// Saves `data` and (with `scenes`) the loaded scenes into `slot`.
pub fn save(slot: &str, data: &str, scenes: bool) -> Result<(), String> {
    write(slot, save_text(data, scenes))
}

/// A save's document, checked.
fn document(text: &str) -> Result<Value, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("not a save: {e}"))?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a save (format isn't platypus.save)".into());
    }
    Ok(doc)
}

/// Loads a save's text: its scenes, if it has any, replace the loaded ones (the first becomes
/// active), and its data becomes `SaveGame.data`.
pub fn load_text(text: &str) -> Result<(), String> {
    let doc = document(text)?;
    let scenes = doc
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut first = None;
    for (k, scene) in scenes.iter().enumerate() {
        let handle = crate::manager::load_scene(&scene.to_string(), k > 0)?;
        first.get_or_insert(handle);
    }
    if let Some(h) = first {
        crate::manager::set_active(h);
    }
    let data = doc
        .get("data")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    st(|s| s.data = data);
    Ok(())
}

/// Loads `slot`.
pub fn load(slot: &str) -> Result<(), String> {
    let text = read(slot).ok_or_else(|| format!("no save in slot `{slot}`"))?;
    load_text(&text)
}

/// A slot's save version and when it was saved (seconds since 1970), if it holds a save.
pub fn info(slot: &str) -> Option<(f64, f64)> {
    let doc = document(&read(slot)?).ok()?;
    Some((
        doc.get("version").and_then(Value::as_f64).unwrap_or(0.0),
        doc.get("saved").and_then(Value::as_f64).unwrap_or(0.0),
    ))
}

#[ts_api(namespace = "SaveGame")]
pub mod save_game_api {
    /// Saves every loaded scene (the active one first) and `data` (a string of the game's: JSON,
    /// say) into `slot`; false (with a log line) when it can't be written.
    #[optional(data)]
    pub fn save(slot: &str, data: &str) -> bool {
        super::save(slot, data, true)
            .map_err(|e| crate::warn(format!("SaveGame.save: {e}")))
            .is_ok()
    }

    /// Saves only `data` into `slot` (no scenes: a game that rebuilds its world from its own
    /// data); loading it sets `SaveGame.data` and leaves the scenes as they are.
    pub fn save_data(slot: &str, data: &str) -> bool {
        super::save(slot, data, false)
            .map_err(|e| crate::warn(format!("SaveGame.saveData: {e}")))
            .is_ok()
    }

    /// Loads `slot`: its scenes replace the loaded ones and its data is `SaveGame.data`; false
    /// (with a log line) when there is none or it isn't a save. A save older than
    /// `SaveGame.version` loads as it is: migrate it first with `read` and `loadText`.
    pub fn load(slot: &str) -> bool {
        super::load(slot)
            .map_err(|e| crate::warn(format!("SaveGame.load: {e}")))
            .is_ok()
    }

    /// Loads a save's text (`read`'s, perhaps migrated by the game).
    pub fn load_text(text: &str) -> bool {
        super::load_text(text)
            .map_err(|e| crate::warn(format!("SaveGame.loadText: {e}")))
            .is_ok()
    }

    /// A slot's text ("" for none), to migrate or copy.
    pub fn read(slot: &str) -> String {
        super::read(slot).unwrap_or_default()
    }

    /// The save version a slot was written with (0 for none).
    pub fn version_of(slot: &str) -> f64 {
        super::info(slot).map_or(0.0, |i| i.0)
    }

    /// When a slot was saved, in seconds since 1970 (0 for none).
    pub fn saved_at(slot: &str) -> f64 {
        super::info(slot).map_or(0.0, |i| i.1)
    }

    /// Whether a slot holds a save.
    pub fn exists(slot: &str) -> bool {
        super::info(slot).is_some()
    }

    /// Every slot.
    pub fn slots() -> Vec<String> {
        super::slots()
    }

    /// Removes a slot; whether there was one.
    pub fn delete(slot: &str) -> bool {
        super::delete(slot)
    }

    /// The game's save version, written into new saves (1 unless set).
    #[property]
    pub fn version() -> f64 {
        super::st(|s| s.version)
    }

    pub fn set_version(version: f64) {
        super::st(|s| s.version = version);
    }

    /// The data of the save last loaded ("" before any).
    #[property]
    pub fn data() -> String {
        super::st(|s| s.data.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager;

    const LEVEL: &str = r#"{"format":"platypus.scene","version":1,"name":"Level","objects":[
        {"id":1,"name":"Chest","components":[]},{"id":2,"name":"Door","components":[]}]}"#;

    /// The names of the active scene's top objects.
    fn names() -> Vec<String> {
        let roots = manager::roots(manager::active());
        crate::data::sc(|s| {
            roots
                .iter()
                .map(|&o| s.name(o).unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
    }

    // M11-SAV-01
    #[test]
    fn a_save_brings_the_scenes_and_data_back_and_slots_are_listed() {
        manager::reset();
        reset();
        set_folder(None);
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        manager::load_scene(LEVEL, false).unwrap();
        st(|s| s.version = 3.0);
        save("slot 1", r#"{"gold":42}"#, true).unwrap();
        assert_eq!(info("slot 1").map(|i| i.0), Some(3.0));
        assert!(info("slot 1").is_some_and(|i| i.1 > 1.0e9), "saved now");
        // The world changes: the door goes, a barrel comes.
        let door = crate::data::sc(|s| s.find("Door")).flatten().unwrap();
        crate::data::sc(|s| {
            s.destroy(door);
            s.create("Barrel");
        });
        assert!(!names().contains(&"Door".to_owned()));
        load("slot 1").unwrap();
        let mut got = names();
        got.sort();
        assert_eq!(
            got,
            ["Chest", "Door"],
            "the saved scene back, not the changed one"
        );
        assert_eq!(st(|s| s.data.clone()), r#"{"gold":42}"#);
        assert_eq!(slots(), ["slot_1"]);
        assert!(load("nowhere").is_err());
        // A data-only save leaves the scenes as they are.
        crate::data::sc(|s| s.create("Barrel"));
        save("progress", r#"{"wave":4}"#, false).unwrap();
        load("progress").unwrap();
        assert!(
            names().contains(&"Barrel".to_owned()),
            "the scene untouched"
        );
        assert_eq!(st(|s| s.data.clone()), r#"{"wave":4}"#);
        assert!(delete("progress"));
        assert!(delete("slot 1"));
        assert!(!delete("slot 1"));
        assert!(slots().is_empty());
    }

    // M11-SAV-02
    #[test]
    fn an_old_save_is_migrated_by_the_game_and_slots_are_files_in_the_folder() {
        manager::reset();
        reset();
        let dir = std::env::temp_dir().join(format!("platypus-saves-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        set_folder(Some(dir.clone()));
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        manager::load_scene(LEVEL, false).unwrap();
        save("auto", r#"{"coins":7}"#, true).unwrap();
        assert!(dir.join("auto.json").is_file());
        // A newer game reads the old save, renames a field and loads what it made.
        st(|s| s.version = 2.0);
        assert_eq!(info("auto").map(|i| i.0), Some(1.0));
        let old = read("auto").unwrap();
        let migrated = old.replace(r#"\"coins\""#, r#"\"gold\""#);
        load_text(&migrated).unwrap();
        assert_eq!(st(|s| s.data.clone()), r#"{"gold":7}"#);
        assert!(load_text("{}").is_err(), "not a save");
        set_folder(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
