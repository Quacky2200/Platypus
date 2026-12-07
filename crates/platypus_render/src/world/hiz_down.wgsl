// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Hi-Z's next level (`hiz.rs`): each texel the farthest of the 2x2 under it in the level before
// (3 at an odd edge, so nothing is missed).

struct Params {
    size: vec2<u32>,
    samples: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn down(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= params.size)) {
        return;
    }
    let below = textureDimensions(src);
    var n = vec2<u32>(2u, 2u);
    if (id.x == params.size.x - 1u && below.x > id.x * 2u + 2u) {
        n.x = 3u;
    }
    if (id.y == params.size.y - 1u && below.y > id.y * 2u + 2u) {
        n.y = 3u;
    }
    var far = 0.0;
    for (var y = 0u; y < n.y; y++) {
        for (var x = 0u; x < n.x; x++) {
            let p = min(id.xy * 2u + vec2<u32>(x, y), below - 1u);
            far = max(far, textureLoad(src, p, 0).r);
        }
    }
    textureStore(dst, id.xy, vec4<f32>(far, 0.0, 0.0, 0.0));
}
