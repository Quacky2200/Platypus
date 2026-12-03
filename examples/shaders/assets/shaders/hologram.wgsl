// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// Hologram: a glow along the silhouette (where the surface turns away from the eye) and scan
// lines climbing it.

struct Properties {
    rim: vec4<f32>,
    power: f32,
};

fn surface(in: SurfaceIn, s: Surface) -> Surface {
    var o = s;
    let v = normalize(g.camera.xyz - in.world);
    let edge = pow(1.0 - max(dot(in.normal, v), 0.0), props.power);
    let scan = 0.5 + 0.5 * sin(in.world.y * 40.0 - g.time.x * 4.0);
    o.albedo *= 0.2;
    o.emission += props.rim.rgb * (edge * 3.0 + scan * 0.2);
    return o;
}
