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

use platypus_render::MeshInstance;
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
        }
    }

    /// Adds or replaces a renderer's entry. Writes in place when no view still holds last
    /// frame's list (the usual case), else copies it once.
    pub fn put(&mut self, entry: Entry, instance: MeshInstance) {
        self.set_outside(entry.id, false);
        let stamp = NEXT_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let list = Arc::make_mut(&mut self.list);
        let stamps = Arc::make_mut(&mut self.stamps);
        match self.index.get(&entry.id) {
            Some(&i) => {
                list[i] = instance;
                stamps[i] = stamp;
                self.entries[i] = entry;
            }
            None => {
                self.index.insert(entry.id, list.len());
                list.push(instance);
                stamps.push(stamp);
                self.entries.push(entry);
            }
        }
    }

    /// Drops a renderer's entry (the last one takes its place).
    pub fn remove(&mut self, id: u32) {
        let Some(i) = self.index.remove(&id) else {
            return;
        };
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
    pub fn check(&self, c: &Check) -> Vec<(u32, Verdict)> {
        let verdict = |e: &Entry| -> Option<(u32, Verdict)> {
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
        };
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

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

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
