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

/// The data asset of `path`, if it is loaded and still there.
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

pub fn get(path: &str) -> Option<ObjectId> {
    let o = st(|s| s.loaded.get(path).copied())?;
    if sc(|s| s.contains(o)).unwrap_or(false) {
        Some(o)
    } else {
        st(|s| s.loaded.remove(path));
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
    unload(path);
    let prefab = manager::prefab_from_data(text, Some(path))?;
    place(path, prefab)
}

/// Loads `path` (or finds it loaded) and calls `resolve` with its object, or `reject`.
pub fn load(path: &str, resolve: Callback<(HandleArg<ObjectId>,)>, reject: Callback<(String,)>) {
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
    let Some(o) = st(|s| s.loaded.remove(path)) else {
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
        manager::prefab_file_json(object)
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}
