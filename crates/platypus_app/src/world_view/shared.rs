// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Mesh renderers kept from frame to frame (`M11-GPU-*`): a rigid renderer outside any LOD
//! group and not a mirror has one entry here, rewritten only when its component changes or its
//! object moves, changes layer or animation-culling key; each camera then lists the entries it
//! shows ([`platypus_render::SharedMeshes`]) instead of copying every mesh every frame.

use platypus_render::MeshInstance;
use platypus_scene::ObjectId;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What an entry was made from, to tell when it is out of date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Entry {
    pub id: u32,
    pub object: ObjectId,
    /// The scene's epoch when it was made: a move since makes it stale.
    pub epoch: u64,
    pub active: bool,
    pub layer: u8,
    pub key: u32,
}

#[derive(Default)]
pub(crate) struct SharedStore {
    list: Arc<Vec<MeshInstance>>,
    entries: Vec<Entry>,
    index: HashMap<u32, usize>,
    /// Renderers whose component was set or removed since the last frame.
    changed: HashSet<u32>,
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
    pub fn take_changed(&mut self) -> HashSet<u32> {
        std::mem::take(&mut self.changed)
    }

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
        let list = Arc::make_mut(&mut self.list);
        match self.index.get(&entry.id) {
            Some(&i) => {
                list[i] = instance;
                self.entries[i] = entry;
            }
            None => {
                self.index.insert(entry.id, list.len());
                list.push(instance);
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
        self.entries.swap_remove(i);
        if let Some(moved) = self.entries.get(i) {
            self.index.insert(moved.id, i);
        }
    }

    /// The list views share this frame.
    pub fn list(&self) -> Arc<Vec<MeshInstance>> {
        self.list.clone()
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
    }
}
