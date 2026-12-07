// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `DataAssets`: typed data kept in files, shared by everything that loads it (Unity's
//! `ScriptableObject`, Unreal's `DataAsset`). A data asset is a component class of the game with
//! `@property` fields (`class Weapon extends Component { @property damage = 10 }`); its file is a
//! prefab file (`platypus.prefab`) of one object holding it, which `DataAssets.toJSON(object)`
//! writes and the editor will later edit.
//!
//! `DataAssets.load(path)` reads a file once: its object goes under a hidden holder that is
//! switched off and kept across scene loads, so the component's `onAwake` runs but no update
//! hook does, and nothing in the hierarchy or a saved scene shows it. Later loads of the same path
//! give the same object; `getComponent(Weapon)` on it is the typed data.

use crate::data::{load_objects, sc};
use crate::manager::{self, KEEP};
use platypus_scene::ObjectId;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use ts_api::callback::HandleArg;
use ts_api::{Callback, Handle, ts_api};

/// `HideFlags.HideAndDontSave`: out of the hierarchy, never saved, never unloaded.
const HIDDEN: u32 = 61;

type Waiter = (Callback<(HandleArg<ObjectId>,)>, Callback<(String,)>);

#[derive(Default)]
struct State {
    /// The switched-off root every data asset sits under, once made.
    holder: Option<ObjectId>,
    loaded: BTreeMap<String, ObjectId>,
    /// Loads under way, with everyone waiting for each.
    waiting: HashMap<String, Vec<Waiter>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every data asset (a new game; the scene reset).
pub fn reset() {
    let old = STATE.with(|s| std::mem::take(&mut *s.borrow_mut()));
    drop(old);
}

/// The path a data asset is kept under: `guid:<guid>` becomes the file's path (`Assets.guidToPath`),
/// so a load by GUID and one by path give the same object (`M11-DAT-04`).
fn key(path: &str) -> String {
    platypus_engine_api::assets::resolve(path)
}

/// The path of the loaded data asset whose object is `raw`.
pub(crate) fn path_of(raw: u64) -> Option<String> {
    st(|s| {
        s.loaded
            .iter()
            .find(|(_, o)| o.to_raw() == raw)
            .map(|(p, _)| p.clone())
    })
}

/// The path of the loaded data asset holding component `handle` of `kind`.
pub(crate) fn path_of_component(kind: &str, handle: u64) -> Option<String> {
    let loaded: Vec<(String, ObjectId)> =
        st(|s| s.loaded.iter().map(|(p, o)| (p.clone(), *o)).collect());
    loaded.into_iter().find_map(|(p, o)| {
        crate::data::components_of(o.to_raw())
            .iter()
            .any(|(k, h)| k.name == kind && *h == handle)
            .then_some(p)
    })
}

/// `{"$data": path}` in a file as a placeholder: the loaded data asset's first component (with
/// `"object": true`, its object). Null, with a warning, when it isn't loaded.
pub(crate) fn reference(o: &serde_json::Map<String, serde_json::Value>) -> serde_json::Value {
    let path = o
        .get("$data")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let Some(object) = get(path) else {
        crate::warn(format!(
            "data asset {path} is not loaded; the reference is null"
        ));
        return serde_json::Value::Null;
    };
    if o.get("object").and_then(serde_json::Value::as_bool) == Some(true) {
        return platypus_kinds::object_ref(object.to_raw());
    }
    match crate::data::components_of(object.to_raw()).first() {
        Some((kind, h)) => platypus_kinds::component_ref(&kind.name, *h),
        None => serde_json::Value::Null,
    }
}

/// The data asset paths a file refers to (`{"$data": path}`), each once.
fn data_refs(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Array(a) => a.iter().for_each(|x| data_refs(x, out)),
        serde_json::Value::Object(o) => {
            if let Some(p) = o.get("$data").and_then(serde_json::Value::as_str) {
                if !out.iter().any(|x| x == p) {
                    out.push(p.to_owned());
                }
            } else {
                o.values().for_each(|x| data_refs(x, out));
            }
        }
        _ => {}
    }
}

/// The data asset of `path` (or `guid:<guid>`), if it is loaded and still there.
pub fn get(path: &str) -> Option<ObjectId> {
    let path = key(path);
    let o = st(|s| s.loaded.get(&path).copied())?;
    if sc(|s| s.contains(o)).unwrap_or(false) {
        Some(o)
    } else {
        st(|s| s.loaded.remove(&path));
        None
    }
}

/// The holder, made the first time (a root kept across scene loads, off and hidden).
fn holder() -> Option<ObjectId> {
    if let Some(h) = st(|s| s.holder).filter(|h| sc(|s| s.contains(*h)).unwrap_or(false)) {
        return Some(h);
    }
    let h = sc(|s| {
        let h = s.create("Data Assets");
        s.set_tag(h, KEEP);
        s.set_enabled(h, false);
        s.set_hide_flags(h, HIDDEN);
        h
    })?;
    st(|s| s.holder = Some(h));
    Some(h)
}

/// Places a loaded prefab under the holder as the data asset of `path`.
fn place(path: &str, prefab: u32) -> Result<ObjectId, String> {
    // Brought back meanwhile (a script hot reload's restore): that one stays.
    if let Some(o) = get(path) {
        return Ok(o);
    }
    let (root, assets) =
        manager::prefab_parts(prefab).ok_or_else(|| format!("data asset {path}: no prefab"))?;
    let parent = holder().ok_or("data assets need a scene")?;
    let object = load_objects(&[root], Some(parent), KEEP, assets.as_ref())
        .into_iter()
        .next()
        .ok_or_else(|| format!("data asset {path}: the file has no object"))?;
    sc(|s| s.set_hide_flags(object, HIDDEN));
    st(|s| s.loaded.insert(path.to_owned(), object));
    Ok(object)
}

/// Data from text (a prefab file's) as the data asset of `path`, replacing one loaded before.
pub fn load_text(path: &str, text: &str) -> Result<ObjectId, String> {
    let path = &key(path);
    unload(path);
    let prefab = manager::prefab_from_data(text, Some(path))?;
    place(path, prefab)
}

/// A data asset's file changed on disk (`text`): the loaded object keeps its components, which
/// take the file's new values (`M11-DAT-04`). False when `path` isn't a loaded data asset.
pub fn reload_text(path: &str, text: &str) -> Result<bool, String> {
    let Some(object) = get(path) else {
        return Ok(false);
    };
    let d: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("data asset {path}: {e}"))?;
    let format = d.get("format").and_then(serde_json::Value::as_str);
    if !matches!(format, Some("platypus.prefab" | "iron.prefab")) {
        return Err(format!("data asset {path}: not prefab data"));
    }
    let assets = d.get("assets").and_then(serde_json::Value::as_object);
    crate::data::reload_components(object, &d["root"], assets);
    Ok(true)
}

/// The file text of a loaded data asset's object, or `None`. Its object is flagged don't-save
/// (so scenes leave it out), which the saver would skip: the flag is lifted while it writes.
pub fn file_json(object: ObjectId) -> Option<serde_json::Value> {
    let flags = sc(|s| s.hide_flags(object))?;
    sc(|s| s.set_hide_flags(object, 0));
    let data = manager::prefab_file_json(object);
    sc(|s| s.set_hide_flags(object, flags));
    data
}

/// Every loaded data asset as (path, file text), for a script hot reload to bring back with
/// [`restore_all`] (`platypus_scenes::reset` forgets them, and scenes don't save them).
pub fn save_all() -> Vec<(String, String)> {
    loaded()
        .into_iter()
        .filter_map(|p| {
            let o = get(&p)?;
            Some((p, file_json(o)?.to_string()))
        })
        .collect()
}

/// Loads what [`save_all`] gave, the data assets a file refers to before it (a cycle in the
/// order given). Errors as (path, message).
pub fn restore_all(saved: &[(String, String)]) -> Vec<(String, String)> {
    let mut left: Vec<(&String, &String, Vec<String>)> = saved
        .iter()
        .map(|(p, t)| {
            let mut refs = Vec::new();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
                data_refs(&v, &mut refs);
            }
            refs.retain(|r| r != p);
            (p, t, refs)
        })
        .collect();
    let mut errors = Vec::new();
    while !left.is_empty() {
        let ready = left
            .iter()
            .position(|(_, _, refs)| {
                refs.iter()
                    .all(|r| get(r).is_some() || !saved.iter().any(|(p, _)| p == r))
            })
            .unwrap_or(0);
        let (path, text, _) = left.remove(ready);
        if let Err(e) = load_text(path, text) {
            errors.push((path.clone(), e));
        }
    }
    errors
}

/// Loads `path` (or finds it loaded) and calls `resolve` with its object, or `reject`.
pub fn load(path: &str, resolve: Callback<(HandleArg<ObjectId>,)>, reject: Callback<(String,)>) {
    let path = &key(path);
    if let Some(o) = get(path) {
        resolve.call((HandleArg(o),));
        return;
    }
    let first = st(|s| {
        let list = s.waiting.entry(path.to_owned()).or_default();
        list.push((resolve, reject));
        list.len() == 1
    });
    if !first {
        return;
    }
    let (ok_path, err_path) = (path.to_owned(), path.to_owned());
    let done = Callback::from_fn(move |(prefab,): (HandleArg<manager::PrefabRef>,)| {
        after_refs(&ok_path, prefab.0.0);
    });
    let failed = Callback::from_fn(move |(e,): (String,)| finish(&err_path, Err(e)));
    manager::load_prefab_promise(path, done, failed);
}

/// Places the data asset of `path` once the data assets its file refers to are loaded (each
/// read once; one that fails leaves its reference null). A reference back to a file still
/// loading (a cycle) is not waited for: it stays null.
fn after_refs(path: &str, prefab: u32) {
    let mut refs = Vec::new();
    if let Some((root, assets)) = manager::prefab_parts(prefab) {
        data_refs(&root, &mut refs);
        if let Some(a) = assets {
            a.values().for_each(|v| data_refs(v, &mut refs));
        }
    }
    refs.retain(|p| get(p).is_none() && !st(|s| s.waiting.contains_key(p)));
    if refs.is_empty() {
        finish(path, place(path, prefab));
        return;
    }
    let left = std::rc::Rc::new(std::cell::Cell::new(refs.len()));
    for r in refs {
        let (left, path) = (left.clone(), path.to_owned());
        let one_done = std::rc::Rc::new(move || {
            left.set(left.get() - 1);
            if left.get() == 0 {
                finish(&path, place(&path, prefab));
            }
        });
        let on_ok = one_done.clone();
        let ok = Callback::from_fn(move |(_,): (HandleArg<ObjectId>,)| on_ok());
        let failed = Callback::from_fn(move |(_,): (String,)| one_done());
        load(&r, ok, failed);
    }
}

/// The data assets `data` (a scene file) names that aren't loaded yet.
pub(crate) fn missing(data: &serde_json::Value) -> Vec<String> {
    let mut refs = Vec::new();
    data_refs(data, &mut refs);
    refs.retain(|p| get(p).is_none());
    refs
}

/// Loads `paths` (each once, as `load`) and calls `then` when every one has loaded or failed:
/// a scene file waits for the data assets it names (`M11-DAT-05`).
pub(crate) fn when_loaded(paths: Vec<String>, then: impl FnOnce() + 'static) {
    let then = std::rc::Rc::new(RefCell::new(Some(then)));
    let left = std::rc::Rc::new(std::cell::Cell::new(paths.len()));
    for p in paths {
        let (left, then) = (left.clone(), then.clone());
        let one_done = std::rc::Rc::new(move || {
            left.set(left.get() - 1);
            if left.get() == 0
                && let Some(f) = then.borrow_mut().take()
            {
                f();
            }
        });
        let on_ok = one_done.clone();
        let ok = Callback::from_fn(move |(_,): (HandleArg<ObjectId>,)| on_ok());
        let failed = Callback::from_fn(move |(_,): (String,)| one_done());
        load(&p, ok, failed);
    }
}

fn finish(path: &str, result: Result<ObjectId, String>) {
    let waiters = st(|s| s.waiting.remove(path)).unwrap_or_default();
    for (resolve, reject) in waiters {
        match &result {
            Ok(o) => resolve.call((HandleArg(*o),)),
            Err(e) => reject.call((e.clone(),)),
        }
    }
}

/// Drops a loaded data asset (its object is destroyed); false when it was not loaded.
pub fn unload(path: &str) -> bool {
    let path = key(path);
    let Some(o) = st(|s| s.loaded.remove(&path)) else {
        return false;
    };
    sc(|s| s.destroy(o));
    true
}

/// The paths of the loaded data assets, sorted.
pub fn loaded() -> Vec<String> {
    let paths: Vec<String> = st(|s| s.loaded.keys().cloned().collect());
    paths.into_iter().filter(|p| get(p).is_some()).collect()
}

/// Typed data in files, shared by reference: `const sword = (await DataAssets.load("data/sword.json")).getComponent(Weapon)!`.
/// A data asset's file is a prefab file of one object holding the data component
/// (`DataAssets.toJSON(object)` writes one). See docs/scene-and-objects.md, "Data assets".
#[ts_api(namespace = "DataAssets", handles(GameObject = ObjectId))]
pub mod data_assets_api {
    use super::*;

    fn none() -> ObjectId {
        ObjectId::from_raw(0)
    }

    /// Reads the data asset file at `path` once and resolves with its object (the same object
    /// every time); rejects with an `Error` when the file is missing or not a prefab file.
    #[promise]
    pub fn load(
        path: &str,
        resolve: Callback<(HandleArg<ObjectId>,)>,
        reject: Callback<(String,)>,
    ) {
        super::load(path, resolve, reject);
    }

    /// The object of a loaded data asset; `null` when it is not loaded.
    pub fn get(path: &str) -> ObjectId {
        super::get(path).unwrap_or_else(none)
    }

    /// Makes a data asset from a file's text (as if it were the file at `path`), replacing one
    /// loaded for that path; `null` (and a warning) for bad text.
    pub fn from_json(path: &str, json: &str) -> ObjectId {
        match super::load_text(path, json) {
            Ok(o) => o,
            Err(e) => {
                crate::warn(e);
                none()
            }
        }
    }

    pub fn is_loaded(path: &str) -> bool {
        super::get(path).is_some()
    }

    /// Drops a data asset; a later `load` reads the file again. False when it was not loaded.
    pub fn unload(path: &str) -> bool {
        super::unload(path)
    }

    /// The paths of the loaded data assets.
    pub fn loaded() -> Vec<String> {
        super::loaded()
    }

    /// An object and its components as a data asset file (a prefab file: its assets in the
    /// file's `assets` table, references outside it dropped); `""` for a part of a model.
    #[js_name = "toJSON"]
    pub fn to_json(object: ObjectId) -> String {
        super::file_json(object)
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}
