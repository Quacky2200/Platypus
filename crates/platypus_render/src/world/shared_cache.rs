// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! What the renderer keeps from frame to frame for the host's shared meshes
//! ([`super::SharedMeshes`]): each entry's world box, batch key and instance record, worked out
//! again only when the host rewrote the entry (its stamp changed) or its mesh arrived since.
//! Views read them instead of transforming boxes, keying and building records for every shown
//! mesh every frame.
//!
//! Shared meshes are rigid and, in the frames that use them, no view has reflection probes
//! (those frames flatten the shared meshes into each view): so an entry's record and key are
//! the same for every view.

use super::{GpuMesh, MeshBuffers, MeshInstance, OpaqueKey, RenderMode, SharedMeshes};
use super::{cull, gpu_mesh_record};
use platypus_core::glam::Vec3;
use std::sync::Arc;

/// Entries rebuilt in one frame from which the work goes on the worker pool.
const PARALLEL_REBUILD: usize = 2048;

#[derive(Default)]
pub(super) struct SharedCache {
    /// The address of the stamps list the copies were made from this frame (views with the same
    /// list may use them). Not the `Arc` itself: holding it would make the host copy the list
    /// on its next write.
    source: Option<usize>,
    stamps: Vec<u64>,
    /// Per place: the world box (`None`: the mesh is not uploaded yet), the batch key, the
    /// record.
    pub boxes: Vec<Option<(Vec3, Vec3)>>,
    pub keys: Vec<OpaqueKey>,
    pub records: Vec<GpuMesh>,
    /// Per place: see-through (drawn back to front by the CPU, never in a batch).
    blended: Vec<bool>,
    /// Per place: its layer, plus `CASTER` when it casts shadows (what shadow-map culling keeps).
    pub flags: Vec<u32>,
    /// Places whose record changed since the GPU copy was last brought up to date.
    dirty: Vec<usize>,
    /// Per place: its batch (`NO_BATCH`: see-through, or its mesh isn't uploaded yet).
    pub batch_of: Vec<u32>,
    /// The opaque entries grouped by key: what GPU culling draws one indirect draw each for.
    pub batches: Vec<Batch>,
    /// The batches were made again since the GPU copy of `batch_of` was written.
    pub batches_changed: bool,
}

/// `SharedCache::batch_of` of an entry no batch draws.
pub(super) const NO_BATCH: u32 = u32::MAX;

/// `SharedCache::flags` of a shadow caster (the low bits are the layer).
pub(super) const CASTER: u32 = 256;

/// Shared opaque entries with one key: one indirect draw per view.
#[derive(Clone, Copy, Debug)]
pub(super) struct Batch {
    pub key: OpaqueKey,
    /// Where its part of a view's culled list starts, and how many entries it has (the most
    /// a view can show of it).
    pub base: u32,
    pub count: u32,
}

/// What one entry's copies are made of.
struct Made {
    bounds: Option<(Vec3, Vec3)>,
    key: OpaqueKey,
    record: GpuMesh,
    blended: bool,
    flags: u32,
}

/// One entry's copies.
fn work_out(m: &MeshInstance, meshes: &rustc_hash::FxHashMap<u32, MeshBuffers>) -> Made {
    let bounds = meshes
        .get(&m.mesh)
        .map(|b| cull::transform_aabb(b.bounds.0, b.bounds.1, m.model));
    let key = (
        m.mesh,
        m.material_key(),
        m.double_sided,
        m.mode == RenderMode::Cutout,
        false,
        None,
    );
    Made {
        bounds,
        key,
        record: gpu_mesh_record(m, None, 0.0),
        blended: m.blended(),
        flags: u32::from(m.layer & 31)
            | if m.cast_shadows { CASTER } else { 0 }
            | super::mesh_lod::flag_bits(m.lod_bias, m.lod_level),
    }
}

impl SharedCache {
    /// Brings the copies up to date with `shared`: entries whose stamp changed, and boxes of
    /// meshes uploaded since.
    pub fn refresh(
        &mut self,
        shared: &SharedMeshes,
        meshes: &rustc_hash::FxHashMap<u32, MeshBuffers>,
    ) {
        let (list, stamps) = (&shared.list, &shared.stamps);
        let n = list.len().min(stamps.len());
        let mut regroup = n != self.stamps.len();
        self.stamps.resize(n, 0);
        self.boxes.resize(n, None);
        self.keys.resize(n, Default::default());
        self.records.resize(n, bytemuck::Zeroable::zeroed());
        self.blended.resize(n, false);
        self.flags.resize(n, 0);
        let stale: Vec<usize> = (0..n)
            .filter(|&i| {
                self.stamps[i] != stamps[i]
                    || (self.boxes[i].is_none() && meshes.contains_key(&list[i].mesh))
            })
            .collect();
        let made =
            platypus_jobs::par_map(&stale, PARALLEL_REBUILD, |&i| work_out(&list[i], meshes));
        for (&i, m) in stale.iter().zip(made) {
            // A moved entry keeps its batch; a new key, look or mesh regroups them.
            regroup |= m.key != self.keys[i]
                || m.blended != self.blended[i]
                || m.bounds.is_some() != self.boxes[i].is_some();
            self.stamps[i] = stamps[i];
            self.boxes[i] = m.bounds;
            self.keys[i] = m.key;
            self.records[i] = m.record;
            self.blended[i] = m.blended;
            self.flags[i] = m.flags;
        }
        self.dirty.extend_from_slice(&stale);
        if regroup {
            self.regroup();
        }
        self.source = Some(Arc::as_ptr(stamps) as usize);
    }

    /// Groups the opaque entries whose mesh is uploaded by key: their batches, in key order,
    /// and each entry's batch.
    fn regroup(&mut self) {
        let mut keyed: Vec<(OpaqueKey, u32)> = (0..self.keys.len())
            .filter(|&i| self.boxes[i].is_some() && !self.blended[i])
            .map(|i| (self.keys[i], i as u32))
            .collect();
        keyed.sort_unstable_by_key(|&(k, i)| (k, i));
        self.batch_of.clear();
        self.batch_of.resize(self.keys.len(), NO_BATCH);
        self.batches.clear();
        for (key, place) in keyed {
            match self.batches.last_mut() {
                Some(b) if b.key == key => b.count += 1,
                _ => {
                    let base = self.batches.last().map_or(0, |b| b.base + b.count);
                    self.batches.push(Batch {
                        key,
                        base,
                        count: 1,
                    });
                }
            }
            self.batch_of[place as usize] = (self.batches.len() - 1) as u32;
        }
        self.batches_changed = true;
    }

    /// How many entries the batches hold together (the most one view can draw of them).
    pub fn batched(&self) -> u32 {
        self.batches.last().map_or(0, |b| b.base + b.count)
    }

    /// The places whose record changed since the last call, as runs of neighbours (within the
    /// list), for writing the GPU copy.
    pub fn take_dirty(&mut self) -> Vec<std::ops::Range<usize>> {
        let mut places = std::mem::take(&mut self.dirty);
        places.sort_unstable();
        places.dedup();
        let n = self.records.len();
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        for p in places.into_iter().filter(|&p| p < n) {
            match runs.last_mut() {
                Some(r) if r.end == p => r.end += 1,
                _ => runs.push(p..p + 1),
            }
        }
        runs
    }

    /// A frame without shared meshes: no view may use the copies (they stay for later frames).
    pub fn forget(&mut self) {
        self.source = None;
    }

    /// Whether the copies are of this view's shared meshes (made this frame).
    pub fn serves(&self, shared: &SharedMeshes) -> bool {
        self.source == Some(Arc::as_ptr(&shared.stamps) as usize)
    }
}
