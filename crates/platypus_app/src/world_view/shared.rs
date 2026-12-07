// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Mesh renderers kept from frame to frame (`M11-GPU-*`): a rigid renderer outside any LOD
//! group and not a mirror has one entry here, rewritten only when its component changes or its
//! object moves, changes layer or animation-culling key; each camera then lists the entries it
//! shows ([`platypus_render::SharedMeshes`]) instead of copying every mesh every frame.
//!
//! Each frame checks the entries (not every renderer) against the scene, on the worker pool when
//! there are many; the renderers that can't be kept (skinned, in LOD groups, mirrors) are listed
//! apart and built per frame as before.
//!
//! When nothing but moves changed since the last check (the scene's state version and the
//! check's other inputs are the same), only the entries of the objects the scene's journal says
//! moved are checked (`M11-GPU-04`): a world of 100k still renderers with a few hundred movers
//! costs the movers, not the world.

use platypus_core::glam::Vec3;
use platypus_render::MeshInstance;
use platypus_render::world::cull::Frustum;
use platypus_scene::{ObjectId, ScriptObject, ScriptScene};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;

/// What an entry was made from, to tell when it is out of date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub id: u32,
    /// The renderer's object, as scripts and the scene name it.
    pub script: ScriptObject,
    pub object: ObjectId,
    /// The scene's epoch when it was made: a move since makes it stale.
    pub epoch: u64,
    pub active: bool,
    pub layer: u8,
    pub key: u32,
}

/// What a frame's check says of an entry that is not as it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Verdict {
    /// Only switched on or off.
    Active(bool),
    /// Moved, or changed layer or animation-culling key: made again.
    Remake,
    /// Can't be kept any more (skinned now, in a LOD group, a mirror) or its object is gone.
    Leave,
}

/// What the check reads besides the scene: whether a renderer can be kept, and its
/// animation-culling key.
pub(crate) struct Check<'a> {
    pub scene: &'a ScriptScene,
    pub keepable: &'a (dyn Fn(u32, ScriptObject) -> bool + Sync),
    pub key: &'a (dyn Fn(u32) -> u32 + Sync),
    /// A digest of what `keepable` and `key` read (their sets): the same digest as last frame
    /// lets the check walk only the moved objects.
    pub inputs: u64,
}

/// What the last check saw: the scene's state version, the inputs' digest, the epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    state: u64,
    inputs: u64,
    epoch: u64,
}

/// The entries a camera shows, by place in the list, and how many the frustum dropped: active,
/// passing `shows` (its layer mask and cull distances) and, with a `frustum`, inside it by their
/// mesh's box (`boxes`, one per mesh). On the worker pool past [`PARALLEL_CHECK`] entries, in
/// list order either way.
pub(crate) fn shown(
    store: &SharedStore,
    boxes: &FxHashMap<u32, (Vec3, Vec3)>,
    shows: &(dyn Fn(u8, Vec3) -> bool + Sync),
    frustum: Option<&Frustum>,
) -> (Vec<u32>, u32) {
    let list = &store.list;
    let part = |start: usize, entries: &[Entry]| -> (Vec<u32>, u32) {
        let (mut out, mut dropped) = (Vec::with_capacity(entries.len()), 0);
        for (k, e) in entries.iter().enumerate() {
            let i = start + k;
            let m = &list[i];
            if !e.active || !shows(e.layer, m.model.w_axis.truncate()) {
                continue;
            }
            if let Some(f) = frustum
                && boxes
                    .get(&m.mesh)
                    .is_some_and(|bx| !f.transformed(*bx, m.model))
            {
                dropped += 1;
                continue;
            }
            out.push(i as u32);
        }
        (out, dropped)
    };
    if store.entries.len() < PARALLEL_CHECK {
        return part(0, &store.entries);
    }
    use platypus_jobs::rayon::prelude::*;
    let parts: Vec<(Vec<u32>, u32)> = store
        .entries
        .par_chunks(PARALLEL_CHECK)
        .enumerate()
        .map(|(c, chunk)| part(c * PARALLEL_CHECK, chunk))
        .collect();
    let mut out = Vec::with_capacity(parts.iter().map(|p| p.0.len()).sum());
    let mut dropped = 0;
    for (p, d) in parts {
        out.extend(p);
        dropped += d;
    }
    (out, dropped)
}

/// Whether a speed-up is on: an environment variable set to `0` turns it off, for comparing
/// (`PLATYPUS_MOVED_CHECK`, `PLATYPUS_SHOWN_CACHE`). Read once.
pub(crate) fn switched_on(name: &'static str) -> bool {
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<FxHashMap<&'static str, bool>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *seen
        .entry(name)
        .or_insert_with(|| std::env::var(name).map_or(true, |v| v != "0"))
}

/// An order-free digest of a set of numbers (for [`Check::inputs`]): each mixed, then summed
/// and xored, with the count.
pub(crate) fn digest(items: impl IntoIterator<Item = u64>) -> u64 {
    let (mut sum, mut xor, mut n) = (0u64, 0u64, 0u64);
    for x in items {
        // splitmix64's finaliser.
        let mut z = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        sum = sum.wrapping_add(z);
        xor ^= z.rotate_left(17);
        n += 1;
    }
    sum ^ xor.wrapping_mul(31) ^ n.wrapping_mul(0x1000_0000_01b3)
}

/// Entries from which the check runs on the worker pool.
const PARALLEL_CHECK: usize = 4096;

/// The next entry stamp, for the whole process: a store made after a reload or a clear must
/// never give a stamp the renderer has kept copies for.
static NEXT_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
pub(crate) struct SharedStore {
    list: Arc<Vec<MeshInstance>>,
    /// Per place: the stamp of the last write (`SharedMeshes::stamps`).
    stamps: Arc<Vec<u64>>,
    entries: Vec<Entry>,
    index: FxHashMap<u32, usize>,
    /// Renderers whose component was set or removed since the last frame.
    changed: FxHashSet<u32>,
    /// Renderers that can't be kept (built per frame), sorted.
    outside: Vec<u32>,
    /// The renderers on each object (for the moved-only check).
    by_object: FxHashMap<ObjectId, Vec<u32>>,
    /// How many entries draw each mesh: a frame looks up each mesh's box once.
    mesh_counts: FxHashMap<u32, u32>,
    /// Bumped by every write: a camera's shown list is kept while this and the camera stay.
    version: u64,
    seen: Option<Seen>,
    /// Whether the last check walked only moved objects (tests).
    pub(crate) last_was_partial: bool,
}

impl SharedStore {
    /// A renderer component was set or removed: its entry is made again (or dropped).
    pub fn mark_changed(&mut self, id: u32) {
        self.changed.insert(id);
    }

    /// Forgets everything (every component cleared).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The renderers changed since the last call.
    pub fn take_changed(&mut self) -> FxHashSet<u32> {
        std::mem::take(&mut self.changed)
    }

    #[cfg(test)]
    pub fn entry(&self, id: u32) -> Option<&Entry> {
        self.index.get(&id).map(|&i| &self.entries[i])
    }

    /// Sets an entry's active flag without remaking it.
    pub fn set_active(&mut self, id: u32, active: bool) {
        if let Some(&i) = self.index.get(&id) {
            self.entries[i].active = active;
            self.version += 1;
        }
    }

    /// Adds or replaces a renderer's entry. Writes in place when no view still holds last
    /// frame's list (the usual case), else copies it once.
    pub fn put(&mut self, entry: Entry, instance: MeshInstance) {
        self.set_outside(entry.id, false);
        self.version += 1;
        *self.mesh_counts.entry(instance.mesh).or_default() += 1;
        let stamp = NEXT_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let list = Arc::make_mut(&mut self.list);
        let stamps = Arc::make_mut(&mut self.stamps);
        match self.index.get(&entry.id) {
            Some(&i) => {
                Self::uncount(&mut self.mesh_counts, list[i].mesh);
                list[i] = instance;
                stamps[i] = stamp;
                let old = std::mem::replace(&mut self.entries[i], entry);
                if old.object != entry.object {
                    Self::unlink(&mut self.by_object, old.object, old.id);
                    self.by_object
                        .entry(entry.object)
                        .or_default()
                        .push(entry.id);
                }
            }
            None => {
                self.index.insert(entry.id, list.len());
                list.push(instance);
                stamps.push(stamp);
                self.entries.push(entry);
                self.by_object
                    .entry(entry.object)
                    .or_default()
                    .push(entry.id);
            }
        }
    }

    fn uncount(counts: &mut FxHashMap<u32, u32>, mesh: u32) {
        if let Some(n) = counts.get_mut(&mesh) {
            *n -= 1;
            if *n == 0 {
                counts.remove(&mesh);
            }
        }
    }

    /// The meshes the entries draw, each once.
    pub fn meshes(&self) -> impl Iterator<Item = u32> + '_ {
        self.mesh_counts.keys().copied()
    }

    /// Changes with every write to the entries.
    pub fn version(&self) -> u64 {
        self.version
    }

    fn unlink(by_object: &mut FxHashMap<ObjectId, Vec<u32>>, object: ObjectId, id: u32) {
        if let Some(ids) = by_object.get_mut(&object) {
            ids.retain(|x| *x != id);
            if ids.is_empty() {
                by_object.remove(&object);
            }
        }
    }

    /// Drops a renderer's entry (the last one takes its place).
    pub fn remove(&mut self, id: u32) {
        let Some(i) = self.index.remove(&id) else {
            return;
        };
        Self::unlink(&mut self.by_object, self.entries[i].object, id);
        Self::uncount(&mut self.mesh_counts, self.list[i].mesh);
        self.version += 1;
        Arc::make_mut(&mut self.list).swap_remove(i);
        Arc::make_mut(&mut self.stamps).swap_remove(i);
        self.entries.swap_remove(i);
        if let Some(moved) = self.entries.get(i) {
            self.index.insert(moved.id, i);
        }
    }

    /// Lists a renderer as built per frame (`true`) or not.
    pub fn set_outside(&mut self, id: u32, outside: bool) {
        match (self.outside.binary_search(&id), outside) {
            (Err(at), true) => self.outside.insert(at, id),
            (Ok(at), false) => {
                self.outside.remove(at);
            }
            _ => {}
        }
    }

    /// The renderers built per frame, in id order.
    pub fn outside(&self) -> &[u32] {
        &self.outside
    }

    /// Checks every entry against the scene; gives (renderer, verdict) for the ones that are
    /// not as they were, in entry order.
    pub fn check(&mut self, c: &Check) -> Vec<(u32, Verdict)> {
        let s = &c.scene.scene;
        let now = Seen {
            state: s.state_version(),
            inputs: c.inputs,
            epoch: s.epoch(),
        };
        let moved = self
            .seen
            .filter(|k| {
                k.state == now.state
                    && k.inputs == now.inputs
                    && switched_on("PLATYPUS_MOVED_CHECK")
            })
            .and_then(|k| s.moved_in(k.epoch));
        self.seen = Some(now);
        self.last_was_partial = moved.is_some();
        let Some(moved) = moved else {
            return self.check_all(c);
        };
        let mut ids: Vec<u32> = moved
            .filter_map(|o| self.by_object.get(&o))
            .flatten()
            .copied()
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| self.index.get(&id).map(|&i| &self.entries[i]))
            .filter_map(|e| Self::verdict(c, e))
            .collect()
    }

    /// An entry against the scene: `None` when it is as it was.
    fn verdict(c: &Check, e: &Entry) -> Option<(u32, Verdict)> {
        let s = &c.scene.scene;
        let gone = c.scene.object(e.script) != Some(e.object);
        if gone || !(c.keepable)(e.id, e.script) {
            return Some((e.id, Verdict::Leave));
        }
        if s.layer(e.object) != e.layer
            || (c.key)(e.id) != e.key
            || s.moved_since(e.object, e.epoch)
        {
            return Some((e.id, Verdict::Remake));
        }
        let active = s.active(e.object);
        (active != e.active).then_some((e.id, Verdict::Active(active)))
    }

    /// Every entry against the scene.
    fn check_all(&self, c: &Check) -> Vec<(u32, Verdict)> {
        let verdict = |e: &Entry| Self::verdict(c, e);
        if self.entries.len() >= PARALLEL_CHECK {
            use platypus_jobs::rayon::prelude::*;
            self.entries.par_iter().filter_map(verdict).collect()
        } else {
            self.entries.iter().filter_map(verdict).collect()
        }
    }

    /// The list views share this frame.
    pub fn list(&self) -> Arc<Vec<MeshInstance>> {
        self.list.clone()
    }

    /// The stamps of the list's entries, place by place.
    pub fn stamps(&self) -> Arc<Vec<u64>> {
        self.stamps.clone()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ts_api::Handle;

    fn entry(id: u32) -> Entry {
        Entry {
            id,
            script: id,
            object: ObjectId::from_raw(u64::from(id)),
            epoch: 0,
            active: true,
            layer: 0,
            key: 0,
        }
    }

    fn mesh(mesh: u32) -> MeshInstance {
        MeshInstance {
            mesh,
            ..MeshInstance::default()
        }
    }

    // M11-GPU-04
    #[test]
    fn with_only_moves_since_the_last_check_only_the_moved_objects_are_checked() {
        let mut scene = ScriptScene::new();
        let mut store = SharedStore::default();
        let scripts: Vec<ScriptObject> = (0..5)
            .map(|i| scene.create_engine_object(&format!("o{i}")))
            .collect();
        scene.scene.update_world();
        for (i, &s) in scripts.iter().enumerate() {
            let object = scene.object(s).unwrap();
            let e = Entry {
                id: i as u32 + 1,
                script: s,
                object,
                epoch: scene.scene.epoch(),
                active: true,
                layer: 0,
                key: 0,
            };
            store.put(e, mesh(1));
        }
        let keep = |_: u32, _: ScriptObject| true;
        let key = |_: u32| 0;
        let run = |store: &mut SharedStore, scene: &ScriptScene, inputs: u64| {
            store.check(&Check {
                scene,
                keepable: &keep,
                key: &key,
                inputs,
            })
        };
        assert!(run(&mut store, &scene, 7).is_empty());
        assert!(!store.last_was_partial, "the first check walks everything");
        // One object moves: only its entry is looked at, and it is remade.
        let o2 = scene.object(scripts[2]).unwrap();
        let mut t = scene.scene.local(o2).unwrap();
        t.position.x += 1.0;
        scene.scene.set_local(o2, t);
        scene.scene.update_world();
        assert_eq!(run(&mut store, &scene, 7), [(3, Verdict::Remake)]);
        assert!(store.last_was_partial);
        // A layer change (not a move): everything again, and it is found.
        let o4 = scene.object(scripts[4]).unwrap();
        scene.scene.set_layer(o4, 3);
        assert_eq!(
            run(&mut store, &scene, 7),
            [(3, Verdict::Remake), (5, Verdict::Remake)],
            "the walk finds the layer change (and 3, which the test never remade)"
        );
        assert!(!store.last_was_partial);
        // Other inputs changed (a renderer became skinned, say): everything again.
        run(&mut store, &scene, 7);
        run(&mut store, &scene, 8);
        assert!(!store.last_was_partial);
        // A new scene (a reload) never passes for the old one.
        let fresh = ScriptScene::new();
        let verdicts = run(&mut store, &fresh, 8);
        assert!(!store.last_was_partial);
        assert_eq!(verdicts.len(), 5, "every object gone");
        // The digest doesn't care about order.
        assert_eq!(digest([1, 2, 3]), digest([3, 1, 2]));
        assert_ne!(digest([1, 2, 3]), digest([1, 2]));
    }

    // M11-GPU-05
    #[test]
    fn a_cameras_shown_list_is_the_same_on_the_pool_and_drops_what_the_frustum_misses() {
        use platypus_core::glam::Mat4;
        let mut store = SharedStore::default();
        let n = 6000u32;
        for i in 0..n {
            let e = Entry {
                active: i % 5 != 0,
                layer: (i % 4) as u8,
                ..entry(i + 1)
            };
            let m = MeshInstance {
                mesh: 7,
                model: Mat4::from_translation(Vec3::new(i as f32 * 0.01, 0.0, 0.0)),
                ..MeshInstance::default()
            };
            store.put(e, m);
        }
        assert_eq!(store.meshes().collect::<Vec<_>>(), [7]);
        let boxes: FxHashMap<u32, (Vec3, Vec3)> = [(7, (Vec3::splat(-0.5), Vec3::splat(0.5)))]
            .into_iter()
            .collect();
        let shows = |layer: u8, _: Vec3| layer != 3;
        let (got, dropped) = shown(&store, &boxes, &shows, None);
        let want: Vec<u32> = (0..n).filter(|i| i % 5 != 0 && i % 4 != 3).collect();
        assert_eq!(got, want, "in list order, from the pool");
        assert_eq!(dropped, 0);
        // A view of x from 0 to 25: the rest (boxes past 25.5) are dropped.
        let ortho = platypus_core::glam::camera::rh::proj::directx::orthographic;
        let f = Frustum::from_view_proj(ortho(0.0, 25.0, -5.0, 5.0, -5.0, 5.0));
        let (got, dropped) = shown(&store, &boxes, &shows, Some(&f));
        let inside = |i: &u32| *i as f32 * 0.01 - 0.5 <= 25.0;
        assert_eq!(got, want.iter().copied().filter(inside).collect::<Vec<_>>());
        assert_eq!(dropped as usize, want.iter().filter(|i| !inside(i)).count());
        // Writes move the version a camera's cached list is keyed on.
        let v = store.version();
        store.set_active(3, false);
        assert_ne!(store.version(), v);
    }

    // M11-GPU-01: entries are added, replaced in place, removed with the last moved into the gap.
    #[test]
    fn entries_are_kept_by_renderer_and_removed_without_holes() {
        let mut s = SharedStore::default();
        for id in 1..=3 {
            s.put(entry(id), mesh(id * 10));
        }
        s.put(entry(2), mesh(99));
        assert_eq!(s.list()[1].mesh, 99, "replaced where it was");
        // Last frame's list still held by a view: the next write copies, the old stays.
        let held = s.list();
        s.remove(1);
        assert_eq!(held.len(), 3);
        assert_eq!(s.len(), 2);
        assert_eq!(s.list()[0].mesh, 30, "the last took the gap");
        assert_eq!(s.entry(3).map(|e| e.id), Some(3));
        assert!(s.entry(1).is_none());
        s.remove(1);
        s.set_active(3, false);
        assert!(!s.entry(3).unwrap().active);
        s.mark_changed(7);
        assert!(s.take_changed().contains(&7));
        assert!(s.take_changed().is_empty());
        // Built-per-frame renderers stay sorted; an entry made for one takes it off the list.
        s.set_outside(9, true);
        s.set_outside(4, true);
        s.set_outside(9, true);
        assert_eq!(s.outside(), [4, 9]);
        s.put(entry(4), mesh(40));
        assert_eq!(s.outside(), [9]);
    }
}
