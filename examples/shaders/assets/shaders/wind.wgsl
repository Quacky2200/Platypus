// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Wind: grass blades sway, their tops further than their roots, in gusts that roll across the field.
// Only `vertex` is given: the material's own surface is kept, and the shadows sway too.

struct Properties {
    strength: f32,
    speed: f32,
};

fn vertex(v: VertexIn) -> vec3<f32> {
    // A blade is a unit cube stretched upwards: its root at y = -0.5 stays put.
    let h = clamp(v.object.y + 0.5, 0.0, 1.0);
    let gust = 0.6 + 0.4 * sin(g.time.x * 0.7 + v.world.x * 0.15);
    let phase = g.time.x * props.speed + v.world.x * 0.8 + v.world.z * 0.5;
    let sway = sin(phase) * props.strength * gust * h * h;
    return v.world + vec3<f32>(sway, -abs(sway) * 0.3, sway * 0.4);
}
