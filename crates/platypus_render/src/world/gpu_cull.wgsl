// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Culling of the host's shared meshes on the GPU (`gpu_cull.rs`): each view's shown entries are
// tested against its frustum and the fog's reach, and the ones in view are written into their
// batch's part of the view's list in `mesh_index`; then each batch's indirect draw arguments
// are written. A batch whose mesh has generated LODs has a slot per level, and each entry goes
// to the level `mesh_lod::LodPick::level` picks. A device's storage buffer limit per stage is
// 4: the cull pass uses 4, the args pass 2.

struct Place {
    // The world box; `lo.w` is the batch (a u32's bits), all ones for no batch; `hi.w`'s bits
    // are the layer (0 to 31) plus 256 for a shadow caster.
    lo: vec4<f32>,
    hi: vec4<f32>,
};

struct View {
    planes: array<vec4<f32>, 6>,
    // xyz: the eye; w: the fog's reach (negative: no fog culling).
    eye: vec4<f32>,
    // xyz: the view direction; w: 1 for an orthographic camera.
    forward: vec4<f32>,
    // x: the first candidate, y: how many, z: the view's list's start in `mesh_index`,
    // w: the view's first slot.
    cand: vec4<u32>,
    // x: how many slots.
    batches: vec4<u32>,
    // x: the LOD scale (an f32's bits, 0: full meshes only); y: the layers kept (a bit each);
    // z: 1 to keep only shadow casters; w: 1 to leave the near plane out (a shadow map's
    // casters between the light and its near plane still cast).
    extra: vec4<u32>,
};

struct Slot {
    count: atomic<u32>,
    // Where the slot's part of the view's list starts, and its level's indices.
    base: u32,
    index_count: u32,
    first_index: u32,
    // A further level's error over its mesh's local box diagonal.
    error: f32,
    // A batch's first slot: how many levels, and its second level's slot.
    levels: u32,
    more: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> places: array<Place>;
@group(0) @binding(2) var<storage, read> candidates: array<u32>;
@group(0) @binding(3) var<storage, read_write> slots: array<Slot>;
@group(0) @binding(4) var<storage, read_write> out: array<u32>;
@group(0) @binding(5) var<storage, read_write> args_out: array<u32>;

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= view.cand.y) {
        return;
    }
    let p = candidates[view.cand.x + id.x];
    let place = places[p];
    let batch = bitcast<u32>(place.lo.w);
    if (batch == 0xffffffffu) {
        return;
    }
    let flags = bitcast<u32>(place.hi.w);
    if (((view.extra.y >> (flags & 31u)) & 1u) == 0u) {
        return;
    }
    if (view.extra.z == 1u && (flags & 256u) == 0u) {
        return;
    }
    let lo = place.lo.xyz;
    let hi = place.hi.xyz;
    // Any of the box inside every plane (its corner farthest along each normal); plane 4 is
    // the near one.
    for (var i = 0u; i < 6u; i++) {
        if (i == 4u && view.extra.w == 1u) {
            continue;
        }
        let n = view.planes[i];
        let far = select(lo, hi, n.xyz >= vec3<f32>(0.0));
        if (dot(n.xyz, far) + n.w < 0.0) {
            return;
        }
    }
    // All of it past the fog's reach (`cull::FogReach::hides`).
    let reach = view.eye.w;
    if (reach >= 0.0) {
        if (view.forward.w > 0.5) {
            let centre = (lo + hi) * 0.5;
            let half = (hi - lo) * 0.5;
            let depth = dot(centre - view.eye.xyz, view.forward.xyz)
                - dot(half, abs(view.forward.xyz));
            if (depth > reach) {
                return;
            }
        } else {
            let d = clamp(view.eye.xyz, lo, hi) - view.eye.xyz;
            if (dot(d, d) > reach * reach) {
                return;
            }
        }
    }
    var s = view.cand.w + batch;
    // The coarsest level whose error on screen stays under the allowed one.
    let levels = slots[s].levels;
    let scale = bitcast<f32>(view.extra.x);
    if (levels > 1u && scale > 0.0) {
        let diag = length(hi - lo);
        var size = diag * scale;
        if (view.forward.w <= 0.5) {
            let d = length(clamp(view.eye.xyz, lo, hi) - view.eye.xyz);
            size = diag * scale / max(d, 1e-6);
        }
        let more = view.cand.w + slots[s].more;
        var pick = s;
        for (var l = 1u; l < levels; l++) {
            let t = more + l - 1u;
            if (slots[t].error * size > 1.0) {
                break;
            }
            pick = t;
        }
        s = pick;
    }
    let k = atomicAdd(&slots[s].count, 1u);
    out[view.cand.z + slots[s].base + k] = p;
}

// One slot's `draw_indexed_indirect` arguments: index count, instance count, first index,
// base vertex, first instance (its part of the view's list).
@compute @workgroup_size(64)
fn args(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= view.batches.x) {
        return;
    }
    let s = view.cand.w + id.x;
    let a = s * 5u;
    args_out[a] = slots[s].index_count;
    args_out[a + 1u] = atomicLoad(&slots[s].count);
    args_out[a + 2u] = slots[s].first_index;
    args_out[a + 3u] = 0u;
    args_out[a + 4u] = view.cand.z + slots[s].base;
}
