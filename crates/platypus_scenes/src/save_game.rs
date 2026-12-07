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
//!
//! Also (`M11-SAV-03..05`): a save of chosen objects only (`persist(object)`, `saveObjects`: their
//! subtrees in `objects`, replacing the persistent objects when loaded), the play time in every
//! save's header (`playTime`, carried on by a load), a picture of the screen beside a slot
//! (`screenshots`: the host captures the frame after the save as `saves/<slot>.png`;
//! `screenshotOf` gives it as a data URL for an `<image>`), and slots kept in a cloud store as
//! well (`cloud`: Steam Cloud through the host's [`SlotStore`]; the newer copy wins on a read).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use platypus_scene::ObjectId;
use serde_json::{Value, json};
use ts_api::ts_api;

const FORMAT: &str = "platypus.save";

/// Somewhere else slots are kept (Steam Remote Storage), set by the host.
pub trait SlotStore {
    fn write(&mut self, name: &str, text: &str) -> bool;
    fn read(&mut self, name: &str) -> Option<String>;
    fn delete(&mut self, name: &str) -> bool;
    /// The names of the files kept.
    fn names(&self) -> Vec<String>;
}

/// A [`SlotStore`] in memory (tests, and hosts without one).
#[derive(Default)]
pub struct MemoryStore(pub BTreeMap<String, String>);

impl SlotStore for MemoryStore {
    fn write(&mut self, name: &str, text: &str) -> bool {
        self.0.insert(name.to_owned(), text.to_owned());
        true
    }
    fn read(&mut self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }
    fn delete(&mut self, name: &str) -> bool {
        self.0.remove(name).is_some()
    }
    fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
}

/// Steam Remote Storage (the `Steam` API's backend): the store used when the host set none and
/// Steam Cloud is on for the game.
struct SteamStore;

impl SlotStore for SteamStore {
    fn write(&mut self, name: &str, text: &str) -> bool {
        steam::cloud_write(name, text)
    }
    fn read(&mut self, name: &str) -> Option<String> {
        Some(steam::cloud_read(name)).filter(|t| !t.is_empty())
    }
    fn delete(&mut self, name: &str) -> bool {
        steam::cloud_delete(name)
    }
    fn names(&self) -> Vec<String> {
        serde_json::from_str::<Value>(&steam::cloud_files())
            .ok()
            .and_then(|v| {
                v.as_array().map(|a| {
                    a.iter()
                        .filter_map(|f| f["name"].as_str().map(str::to_owned))
                        .collect()
                })
            })
            .unwrap_or_default()
    }
}

use platypus_engine_api::steam::steam_api as steam;

/// Runs `f` with the cloud store when `cloud` is on: the host's, else Steam's when it has Cloud.
fn with_cloud<R>(f: impl FnOnce(&mut dyn SlotStore) -> R) -> Option<R> {
    let (on, has_own) = st(|s| (s.cloud, s.cloud_store.is_some()));
    if !on {
        return None;
    }
    if has_own {
        // Taken out while it runs: `f` may not reach the state, but the store may.
        let mut store = st(|s| s.cloud_store.take())?;
        let r = f(store.as_mut());
        st(|s| s.cloud_store = Some(store));
        return Some(r);
    }
    steam::cloud_enabled().then(|| f(&mut SteamStore))
}

#[derive(Default)]
struct State {
    /// Where slots are files (`None`: kept in `memory`).
    folder: Option<PathBuf>,
    memory: BTreeMap<String, String>,
    /// The game's save version, written into new saves.
    version: f64,
    /// The data string of the save last loaded.
    data: String,
    /// The objects `saveObjects` writes.
    persistent: Vec<ObjectId>,
    /// Play time before `play_since` (from the save last loaded, or set).
    play_base: f64,
    play_since: Option<Instant>,
    /// Whether every save asks the host for a picture of the screen.
    screenshots: bool,
    /// Slots whose picture the host should take (file names).
    shots: Vec<String>,
    cloud_store: Option<Box<dyn SlotStore>>,
    /// Whether slots go to the cloud store too.
    cloud: bool,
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
/// The folder and the cloud store stay (they are the host's).
pub fn reset() {
    st(|s| {
        s.memory.clear();
        s.version = 1.0;
        s.data.clear();
        s.persistent.clear();
        s.play_base = 0.0;
        s.play_since = None;
        s.screenshots = false;
        s.shots.clear();
        s.cloud = false;
    });
}

/// The cloud store slots can be kept in (`None`: none, `SaveGame.cloudAvailable` is false).
pub fn set_cloud_store(store: Option<Box<dyn SlotStore>>) {
    st(|s| s.cloud_store = store);
}

/// The slots whose picture the host should take now, as file paths (`saves/<slot>.png`); the
/// host writes the frame there. Empty without a slot folder.
pub fn take_screenshot_requests() -> Vec<PathBuf> {
    st(|s| {
        let names = std::mem::take(&mut s.shots);
        match &s.folder {
            Some(f) => names
                .into_iter()
                .map(|n| f.join(format!("{n}.png")))
                .collect(),
            None => Vec::new(),
        }
    })
}

/// Seconds played: the loaded save's play time plus the time since (real time).
pub fn play_time() -> f64 {
    st(|s| {
        let since = s.play_since.get_or_insert_with(Instant::now);
        s.play_base + since.elapsed().as_secs_f64()
    })
}

fn set_play_time(seconds: f64) {
    st(|s| {
        s.play_base = seconds.max(0.0);
        s.play_since = Some(Instant::now());
    });
}

/// The `saved` time of a save's text (0 when it has none).
fn saved_time(text: &str) -> f64 {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|d| d.get("saved").and_then(Value::as_f64))
        .unwrap_or(0.0)
}

fn cloud_name(name: &str) -> String {
    format!("saves/{name}.json")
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
    let name = file_name(slot);
    if with_cloud(|c| c.write(&cloud_name(&name), &text)) == Some(false) {
        crate::warn(format!(
            "SaveGame: slot `{slot}` was not written to the cloud"
        ));
    }
    st(|s| {
        if s.screenshots {
            s.shots.push(name.clone());
        }
    });
    write_local(slot, text)
}

fn write_local(slot: &str, text: String) -> Result<(), String> {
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

/// A slot's text, if there is one: with `cloud` on, the cloud's copy when it was saved later
/// than this machine's (another machine played on), which then replaces the local one.
pub fn read(slot: &str) -> Option<String> {
    let local = read_local(slot);
    let remote = with_cloud(|c| c.read(&cloud_name(&file_name(slot)))).flatten();
    match (local, remote) {
        (Some(l), Some(r)) if saved_time(&r) > saved_time(&l) => {
            let _ = write_local(slot, r.clone());
            Some(r)
        }
        (None, Some(r)) => {
            let _ = write_local(slot, r.clone());
            Some(r)
        }
        (l, _) => l,
    }
}

fn read_local(slot: &str) -> Option<String> {
    match st(|s| s.folder.clone()) {
        Some(folder) => {
            std::fs::read_to_string(folder.join(format!("{}.json", file_name(slot)))).ok()
        }
        None => st(|s| s.memory.get(&file_name(slot)).cloned()),
    }
}

/// Every slot, by name (with `cloud` on, the cloud's too).
pub fn slots() -> Vec<String> {
    let mut names = slots_local();
    let remote = with_cloud(|c| c.names()).unwrap_or_default();
    for n in remote {
        if let Some(slot) = n
            .strip_prefix("saves/")
            .and_then(|n| n.strip_suffix(".json"))
            && !names.iter().any(|x| x == slot)
        {
            names.push(slot.to_owned());
        }
    }
    names.sort();
    names
}

fn slots_local() -> Vec<String> {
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

/// Removes a slot (its picture and cloud copy too); whether there was one.
pub fn delete(slot: &str) -> bool {
    let name = file_name(slot);
    let remote = with_cloud(|c| c.delete(&cloud_name(&name))).unwrap_or(false);
    let local = match st(|s| s.folder.clone()) {
        Some(folder) => {
            let _ = std::fs::remove_file(folder.join(format!("{name}.png")));
            std::fs::remove_file(folder.join(format!("{name}.json"))).is_ok()
        }
        None => st(|s| s.memory.remove(&name).is_some()),
    };
    local || remote
}

/// A slot's picture (`screenshots`) as a `data:image/png;base64,` URL, or "".
pub fn screenshot_of(slot: &str) -> String {
    use base64::Engine;
    let Some(folder) = st(|s| s.folder.clone()) else {
        return String::new();
    };
    match std::fs::read(folder.join(format!("{}.png", file_name(slot)))) {
        Ok(bytes) => format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ),
        Err(_) => String::new(),
    }
}

/// Marks `object` (and what is under it) as saved by `saveObjects`, or not.
pub fn persist(object: ObjectId, keep: bool) {
    st(|s| {
        s.persistent.retain(|o| *o != object);
        if keep {
            s.persistent.push(object);
        }
    });
}

/// The persistent objects still in the scene.
fn persistent() -> Vec<ObjectId> {
    let list = st(|s| s.persistent.clone());
    let alive: Vec<ObjectId> = list
        .into_iter()
        .filter(|o| crate::data::sc(|s| s.contains(*o)).unwrap_or(false))
        .collect();
    st(|s| s.persistent = alive.clone());
    alive
}

/// The save of `data` and only the persistent objects, as text (`objects` and their `assets`).
pub fn save_objects_text(data: &str) -> String {
    crate::ensure_kinds();
    crate::manager::sync();
    let objects = persistent();
    let mut saver = crate::data::Saver::new(false);
    saver.number(&objects);
    let saved: Vec<Value> = objects
        .iter()
        .filter_map(|o| saver.save_object(*o))
        .collect();
    let mut doc = header(data);
    doc["objects"] = Value::Array(saved);
    let assets = saver.take_assets();
    if !assets.is_empty() {
        doc["assets"] = Value::Object(assets);
    }
    serde_json::to_string(&doc).unwrap_or_default()
}

/// What every save starts with: format, version, when, play time and the game's data.
fn header(data: &str) -> Value {
    let saved = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    json!({
        "format": FORMAT,
        "version": st(|s| s.version),
        "saved": saved,
        "playTime": play_time(),
        "data": data,
    })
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
    let mut doc = header(data);
    doc["scenes"] = Value::Array(scenes);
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
    // Chosen objects: the persistent ones now are replaced by the saved ones, in the active scene.
    if let Some(objects) = doc.get("objects").and_then(Value::as_array) {
        for o in persistent() {
            crate::data::sc(|s| s.destroy(o));
        }
        crate::manager::sync();
        let assets = doc.get("assets").and_then(Value::as_object);
        let made = crate::data::load_objects(objects, None, crate::manager::active(), assets);
        st(|s| s.persistent = made);
    }
    if let Some(t) = doc.get("playTime").and_then(Value::as_f64) {
        set_play_time(t);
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

/// A slot's save version, when it was saved (seconds since 1970) and its play time, if it holds
/// a save.
pub fn info(slot: &str) -> Option<(f64, f64, f64)> {
    let doc = document(&read(slot)?).ok()?;
    let num = |k: &str| doc.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    Some((num("version"), num("saved"), num("playTime")))
}

#[ts_api(namespace = "SaveGame", handles(GameObject = ObjectId))]
pub mod save_game_api {
    use platypus_scene::ObjectId;

    /// Marks `object` (with what is under it) as saved by `saveObjects`; `keep = false` unmarks it.
    #[optional(keep = true)]
    pub fn persist(object: ObjectId, keep: bool) {
        super::persist(object, keep);
    }

    /// Whether `object` is marked by `persist`.
    pub fn is_persistent(object: ObjectId) -> bool {
        super::st(|s| s.persistent.contains(&object))
    }

    /// Saves only the objects marked with `persist` (and `data`) into `slot`, not whole scenes;
    /// loading it replaces the marked objects with the saved ones in the active scene.
    #[optional(data)]
    pub fn save_objects(slot: &str, data: &str) -> bool {
        super::write(slot, super::save_objects_text(data))
            .map_err(|e| crate::warn(format!("SaveGame.saveObjects: {e}")))
            .is_ok()
    }

    /// Seconds played (real time): carried on from the save last loaded, written into every
    /// save's header. Settable (a new game sets 0).
    #[property]
    pub fn play_time() -> f64 {
        super::play_time()
    }

    pub fn set_play_time(seconds: f64) {
        super::set_play_time(seconds);
    }

    /// The play time a slot was saved with (0 for none).
    pub fn play_time_of(slot: &str) -> f64 {
        super::info(slot).map_or(0.0, |i| i.2)
    }

    /// Whether every save also keeps a picture of the screen beside its slot (taken from the
    /// next frame; not in screenshot or bench runs, which keep slots in memory).
    #[property]
    pub fn screenshots() -> bool {
        super::st(|s| s.screenshots)
    }

    pub fn set_screenshots(on: bool) {
        super::st(|s| s.screenshots = on);
    }

    /// A slot's picture as a data URL for an `<image src>`; "" when it has none.
    pub fn screenshot_of(slot: &str) -> String {
        super::screenshot_of(slot)
    }

    /// Whether there is a cloud store for slots (Steam Cloud, when Steam is running and the game
    /// has it on).
    pub fn cloud_available() -> bool {
        super::st(|s| s.cloud_store.is_some()) || super::steam::cloud_enabled()
    }

    /// Whether slots are kept in the cloud store too: saves write both, a read takes the copy
    /// saved last (and keeps it here), `slots` lists both.
    #[property]
    pub fn cloud() -> bool {
        super::st(|s| s.cloud)
    }

    pub fn set_cloud(on: bool) {
        super::st(|s| s.cloud = on);
    }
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

    // M11-SAV-03
    #[test]
    fn a_save_of_chosen_objects_replaces_only_them() {
        manager::reset();
        reset();
        set_folder(None);
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        manager::load_scene(LEVEL, false).unwrap();
        let chest = crate::data::sc(|s| s.find("Chest")).flatten().unwrap();
        persist(chest, true);
        write("chosen", save_objects_text("{}")).unwrap();
        // The chest moves away and a barrel comes; the door goes.
        crate::data::sc(|s| {
            s.set_name(chest, "Moved Chest");
            s.create("Barrel");
            let door = s.find("Door").unwrap();
            s.destroy(door);
        });
        load("chosen").unwrap();
        let mut got = names();
        got.sort();
        assert_eq!(
            got,
            ["Barrel", "Chest"],
            "the chest as saved; the rest as it is now"
        );
        let back = crate::data::sc(|s| s.find("Chest")).flatten().unwrap();
        assert!(st(|s| s.persistent.contains(&back)), "still persistent");
        persist(back, false);
        assert!(st(|s| s.persistent.is_empty()));
    }

    // M11-SAV-04
    #[test]
    fn saves_carry_the_play_time_and_ask_for_a_picture() {
        manager::reset();
        reset();
        let dir = std::env::temp_dir().join(format!("platypus-saves-shot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        set_folder(Some(dir.clone()));
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        set_play_time(3600.0);
        st(|s| s.screenshots = true);
        save("one", "", false).unwrap();
        assert!(info("one").is_some_and(|i| (3600.0..3700.0).contains(&i.2)));
        let shots = take_screenshot_requests();
        assert_eq!(shots, [dir.join("one.png")]);
        assert!(take_screenshot_requests().is_empty(), "taken once");
        assert_eq!(screenshot_of("one"), "", "not taken yet");
        std::fs::write(&shots[0], [137, 80, 78, 71]).unwrap();
        assert_eq!(screenshot_of("one"), "data:image/png;base64,iVBORw==");
        // A load carries the play time on from the save's.
        set_play_time(5.0);
        load("one").unwrap();
        assert!(play_time() >= 3600.0);
        assert!(delete("one"));
        assert!(!shots[0].exists(), "the picture goes with its slot");
        set_folder(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // M11-SAV-05
    #[test]
    fn cloud_slots_are_written_both_ways_and_the_newer_copy_wins() {
        manager::reset();
        reset();
        set_folder(None);
        set_cloud_store(Some(Box::new(MemoryStore::default())));
        let mut scene = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut scene);
        st(|s| s.cloud = true);
        save("a", r#"{"here":1}"#, false).unwrap();
        let in_cloud = st(|s| s.cloud_store.as_mut().unwrap().read("saves/a.json"));
        assert!(in_cloud.is_some_and(|t| t.contains("here")));
        // Another machine saved later, and a slot only it has.
        let mut later: Value = serde_json::from_str(&save_text(r#"{"there":2}"#, false)).unwrap();
        later["saved"] = json!(9_999_999_999.0);
        let later = later.to_string();
        st(|s| {
            let store = s.cloud_store.as_mut().unwrap();
            store.write("saves/a.json", &later);
            store.write("saves/b.json", &later);
        });
        assert_eq!(slots(), ["a", "b"]);
        load("a").unwrap();
        assert_eq!(st(|s| s.data.clone()), r#"{"there":2}"#);
        assert!(
            read_local("a").is_some_and(|t| t.contains("there")),
            "kept here too"
        );
        // Off: only this machine's slots.
        st(|s| s.cloud = false);
        assert_eq!(
            slots(),
            ["a"],
            "b was listed, never read, so not copied here"
        );
        set_cloud_store(None);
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
