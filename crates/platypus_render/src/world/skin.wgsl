// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Compute skinning (`skinning.rs`): one job per skinned mesh a frame draws, each vertex moved by
// its bones into the frame's skinned vertex buffer, which every pass then draws as a rigid mesh
// placed by an identity matrix. The same sums as `vs_mesh_skinned`.

struct Job {
    // Where the mesh's vertices start in `out` (in floats: `out` is the job's window of the
    // skinned vertices), how many, and its first bone.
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
@group(0) @binding(4) var<storage, read_write> out: array<f32>;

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
    let o = job.first + i * 12u;
    out[o] = position.x;
    out[o + 1u] = position.y;
    out[o + 2u] = position.z;
    out[o + 3u] = normal.x;
    out[o + 4u] = normal.y;
    out[o + 5u] = normal.z;
    out[o + 6u] = src[s + 6u];
    out[o + 7u] = src[s + 7u];
    out[o + 8u] = tangent.x;
    out[o + 9u] = tangent.y;
    out[o + 10u] = tangent.z;
    out[o + 11u] = src[s + 11u];
}
