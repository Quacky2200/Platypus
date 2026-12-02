// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Pool` (`M11-POL-*`): copies of a prefab used again instead of made and destroyed (bullets,
//! sparks, enemies of a wave). `Pool.get(prefab)` gives a switched-on copy: one put back before,
//! or a new one; `Pool.release(go)` switches it off and keeps it for the next `get`. The copies
//! get `onDisable` / `onEnable` as they go and come back, so a component resets itself there.
//! Copies destroyed meanwhile (a scene unloaded under them) are skipped.

use std::cell::RefCell;
use std::collections::HashMap;

use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::{Handle, ts_api};

use crate::manager::{self, PrefabRef};

#[derive(Default)]
struct State {
    /// Copies waiting, by prefab.
    free: HashMap<u32, Vec<ObjectId>>,
    /// Which prefab each copy came from.
    owner: HashMap<ObjectId, u32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every pool (a new run, a reset).
pub fn reset() {
    st(|s| *s = State::default());
}

fn alive(o: ObjectId) -> bool {
    platypus_scene::api::with_scene(|s| s.contains(o)).unwrap_or(false)
}

fn make(prefab: u32) -> Option<ObjectId> {
    let o = manager::instantiate_prefab(prefab, None, None, None)?;
    st(|s| s.owner.insert(o, prefab));
    Some(o)
}

/// A switched-on copy of `prefab`: one released before, or a new one.
pub fn get(prefab: u32) -> Option<ObjectId> {
    loop {
        let Some(o) = st(|s| s.free.get_mut(&prefab).and_then(Vec::pop)) else {
            return make(prefab);
        };
        if alive(o) {
            scene::set_enabled(o, true);
            return Some(o);
        }
        st(|s| s.owner.remove(&o));
    }
}

/// Switches a copy off and keeps it for the next `get`; false when it didn't come from a pool
/// (or is already back).
pub fn release(o: ObjectId) -> bool {
    let Some(prefab) = st(|s| s.owner.get(&o).copied()) else {
        return false;
    };
    let back = st(|s| s.free.get(&prefab).is_some_and(|f| f.contains(&o)));
    if back || !alive(o) {
        return false;
    }
    scene::set_enabled(o, false);
    st(|s| s.free.entry(prefab).or_default().push(o));
    true
}

/// Makes copies until `count` wait (switched off).
pub fn prewarm(prefab: u32, count: usize) {
    while free_count(prefab) < count {
        let Some(o) = make(prefab) else {
            return;
        };
        scene::set_enabled(o, false);
        st(|s| s.free.entry(prefab).or_default().push(o));
    }
}

/// Copies of `prefab` waiting (alive ones).
pub fn free_count(prefab: u32) -> usize {
    let list = st(|s| s.free.get(&prefab).cloned().unwrap_or_default());
    list.into_iter().filter(|&o| alive(o)).count()
}

/// Copies of prefabs used again instead of made and destroyed: `const b = Pool.get(bullet)`, later
/// `Pool.release(b)`. See docs/scene-and-objects.md, "Pools".
#[ts_api(namespace = "Pool", handles(Prefab = PrefabRef, GameObject = ObjectId))]
pub mod pool_api {
    use super::*;

    fn none() -> ObjectId {
        ObjectId::from_raw(0)
    }

    /// A switched-on copy of `prefab`: one released before, or a new one (place it yourself).
    pub fn get(prefab: PrefabRef) -> ObjectId {
        super::get(prefab.0).unwrap_or_else(none)
    }

    /// Switches a copy off and keeps it for the next `get` (its `onDisable` runs); false when it
    /// didn't come from a pool or is already back.
    pub fn release(object: ObjectId) -> bool {
        super::release(object)
    }

    /// Makes copies until `count` wait, so the first `get`s don't make them mid-game.
    pub fn prewarm(prefab: PrefabRef, count: f64) {
        super::prewarm(prefab.0, count.max(0.0) as usize);
    }

    /// Copies of `prefab` waiting.
    pub fn free_count(prefab: PrefabRef) -> f64 {
        super::free_count(prefab.0) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BULLET: &str = r#"{"format":"platypus.prefab","version":1,"name":"Bullet","root":{"id":1,"name":"Bullet","components":[]}}"#;

    // M11-POL-01
    #[test]
    fn a_pool_hands_back_released_copies_before_making_new_ones() {
        manager::reset();
        let mut s = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut s);
        let prefab = manager::prefab_from_data(BULLET, None).unwrap();
        prewarm(prefab, 2);
        assert_eq!(free_count(prefab), 2);
        let a = get(prefab).unwrap();
        let b = get(prefab).unwrap();
        assert!(scene::enabled(a) && scene::enabled(b) && a != b);
        assert_eq!(free_count(prefab), 0);
        let c = get(prefab).unwrap();
        assert!(c != a && c != b, "a new copy when none wait");
        assert!(release(a));
        assert!(!release(a), "already back");
        assert!(!scene::enabled(a));
        assert_eq!(get(prefab), Some(a), "the released copy comes back");
        assert!(scene::enabled(a));
        // A copy destroyed while waiting is skipped.
        assert!(release(b));
        platypus_scene::api::with_scene(|sc| sc.destroy(b));
        let d = get(prefab).unwrap();
        assert!(d != b);
        let not_pooled = scene::create();
        assert!(!release(not_pooled));
    }
}
