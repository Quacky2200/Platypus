// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Compute skinning (`skinning.rs`): one job per skinned mesh a frame draws, each vertex moved by
// its bones into the frame's skinned vertex buffer, which every pass then draws as a rigid mesh
// placed by an identity matrix. The same sums as `vs_mesh_skinned`.
//
// A mesh's skinned vertices are two blocks (`M11-SKN-02`): its positions (3 floats each: all a
// shadow pass reads), then its shading (6 words each: the normal and the tangent with its side
// as snorm16 x 4, the uv as 2 floats), 36 bytes a vertex in all instead of 48.

struct Job {
    // Where the mesh's positions start in `out` (in words: `out` is the job's window of the
    // skinned vertices), how many vertices, and its first bone. Its shading follows the positions.
    first: u32,
    count: u32,
    bone: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> job: Job;
// Vertices: position (3), normal (3), uv (2), tangent (4) floats each.
@group(0) @binding(1) var<storage, read> src: array<f32>;
// Per vertex: four bone indices, then four weights (an f32's bits).
@group(0) @binding(2) var<storage, read> skin: array<u32>;
@group(0) @binding(3) var<storage, read> bones: array<mat4x4<f32>>;
@group(0) @binding(4) var<storage, read_write> out: array<u32>;

// A unit direction (or zero) safe to pack.
fn unit(v: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    return select(vec3<f32>(0.0, 0.0, 1.0), v / l, l > 1e-8);
}

@compute @workgroup_size(64)
fn skin_vertices(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= job.count) {
        return;
    }
    let s = i * 12u;
    let k = i * 8u;
    let joints = vec4<u32>(skin[k], skin[k + 1u], skin[k + 2u], skin[k + 3u]);
    let weights = vec4<f32>(
        bitcast<f32>(skin[k + 4u]),
        bitcast<f32>(skin[k + 5u]),
        bitcast<f32>(skin[k + 6u]),
        bitcast<f32>(skin[k + 7u]),
    );
    let m = bones[job.bone + joints.x] * weights.x
        + bones[job.bone + joints.y] * weights.y
        + bones[job.bone + joints.z] * weights.z
        + bones[job.bone + joints.w] * weights.w;
    let position = (m * vec4<f32>(src[s], src[s + 1u], src[s + 2u], 1.0)).xyz;
    let normal = (m * vec4<f32>(src[s + 3u], src[s + 4u], src[s + 5u], 0.0)).xyz;
    let tangent = (m * vec4<f32>(src[s + 8u], src[s + 9u], src[s + 10u], 0.0)).xyz;
    let p = job.first + i * 3u;
    out[p] = bitcast<u32>(position.x);
    out[p + 1u] = bitcast<u32>(position.y);
    out[p + 2u] = bitcast<u32>(position.z);
    let n = unit(normal);
    let t = unit(tangent);
    let o = job.first + job.count * 3u + i * 6u;
    out[o] = pack2x16snorm(n.xy);
    out[o + 1u] = pack2x16snorm(vec2<f32>(n.z, 0.0));
    out[o + 2u] = bitcast<u32>(src[s + 6u]);
    out[o + 3u] = bitcast<u32>(src[s + 7u]);
    out[o + 4u] = pack2x16snorm(t.xy);
    out[o + 5u] = pack2x16snorm(vec2<f32>(t.z, sign(src[s + 11u])));
}
