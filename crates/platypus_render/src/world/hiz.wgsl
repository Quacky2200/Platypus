// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Hi-Z (`hiz.rs`): a pyramid of the world pass's depth, each texel the farthest depth under it.
// `init` makes level 0 (half the target's size) from the depth buffer; `down` each next level
// from the one before. A texel at an odd edge also covers the row or column left over, so no
// depth is missed. `DEPTH_TYPE` and `LOAD` are filled in by `hiz.rs` (single or multisampled).

struct Params {
    // The level being written's size, and the depth buffer's samples.
    size: vec2<u32>,
    samples: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var depth: DEPTH_TYPE;
@group(0) @binding(2) var dst: texture_storage_2d<r32float, write>;

fn texel(p: vec2<u32>) -> f32 {
    var far = 0.0;
    for (var s = 0u; s < params.samples; s++) {
        far = max(far, LOAD);
    }
    return far;
}

// The texels of the level below that texel `id` of a level `size` big covers: its 2x2, plus the
// last row or column when the level below is odd and this texel is at that edge.
fn footprint(id: vec2<u32>, below: vec2<u32>) -> vec2<u32> {
    var n = vec2<u32>(2u, 2u);
    if (id.x == params.size.x - 1u && below.x > id.x * 2u + 2u) {
        n.x = 3u;
    }
    if (id.y == params.size.y - 1u && below.y > id.y * 2u + 2u) {
        n.y = 3u;
    }
    return n;
}

@compute @workgroup_size(8, 8)
fn init(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= params.size)) {
        return;
    }
    let below = textureDimensions(depth);
    let n = footprint(id.xy, below);
    var far = 0.0;
    for (var y = 0u; y < n.y; y++) {
        for (var x = 0u; x < n.x; x++) {
            let p = min(id.xy * 2u + vec2<u32>(x, y), below - 1u);
            far = max(far, texel(p));
        }
    }
    textureStore(dst, id.xy, vec4<f32>(far, 0.0, 0.0, 0.0));
}
