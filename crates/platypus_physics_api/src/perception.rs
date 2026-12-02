// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Perception` (`M11-PER-*`): what a guard can see. A target is seen when it is within `range`,
//! inside the eye's view cone (`fov` degrees wide around the eye's forward, `transform.forward`),
//! and no collider on `layerMask` stands between the eye and it (colliders of the eye's and the
//! target's own objects and children don't count). `inCone` leaves out the walls.

use platypus_math::V3;
use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::ts_api;

/// How an eye looks: its view cone and how far it reaches.
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    /// The cone's full width in degrees (360: all round).
    pub fov: f64,
    pub range: f64,
    pub layer_mask: u32,
}

fn forward(eye: ObjectId) -> V3 {
    scene::rotation(eye).rotate(V3 {
        x: 0.0,
        y: 0.0,
        z: -1.0,
    })
}

/// Whether `point` is within reach and inside the eye's cone (walls aside).
pub fn in_cone(eye: ObjectId, point: V3, fov: f64, range: f64) -> bool {
    let to = point.sub(scene::position(eye));
    let d = to.magnitude();
    if d > range {
        return false;
    }
    if d < 1e-6 || fov >= 360.0 {
        return true;
    }
    let cos = to.dot(forward(eye)) / d;
    cos >= (fov.to_radians() / 2.0).cos()
}

/// Whether `o` is `root` or under it.
fn under(o: ObjectId, root: ObjectId) -> bool {
    let mut at = Some(o);
    let mut steps = 0;
    while let Some(x) = at {
        if x == root {
            return true;
        }
        steps += 1;
        if steps > 256 {
            return false;
        }
        at = platypus_scene::api::with_scene(|s| s.parent(x)).flatten();
    }
    false
}

/// Whether the eye sees `target`: in its cone, within reach, nothing in the way.
pub fn can_see(eye: ObjectId, target: ObjectId, sight: Sight) -> bool {
    let alive = |o| platypus_scene::api::with_scene(|s| s.contains(o)).unwrap_or(false);
    if !alive(eye) || !alive(target) {
        return false;
    }
    let (from, to) = (scene::position(eye), scene::position(target));
    if !in_cone(eye, to, sight.fov, sight.range) {
        return false;
    }
    crate::segment_objects(from, to, sight.layer_mask)
        .into_iter()
        .all(|o| under(o, target) || under(o, eye))
}

/// What a character can see: `Perception.canSee(guard, player, 90, 20)`. See
/// docs/physics-and-audio.md, "Perception".
#[ts_api(namespace = "Perception", handles(GameObject = ObjectId), values(Vector3 = V3 [x: f64, y: f64, z: f64]))]
pub mod perception_api {
    use super::*;

    /// Whether `eye` sees `target`: within `range` metres, inside a cone `fov` degrees wide
    /// around the eye's forward, and no collider on `layerMask` in the way (the eye's and the
    /// target's own colliders don't block).
    #[optional(fov = 90, range = 20, layer_mask = 4294967295)]
    pub fn can_see(eye: ObjectId, target: ObjectId, fov: f64, range: f64, layer_mask: f64) -> bool {
        super::can_see(
            eye,
            target,
            Sight {
                fov,
                range,
                layer_mask: layer_mask as u32,
            },
        )
    }

    /// The targets `eye` sees, in the order given.
    #[optional(fov = 90, range = 20, layer_mask = 4294967295)]
    pub fn seen(
        eye: ObjectId,
        targets: &[ObjectId],
        fov: f64,
        range: f64,
        layer_mask: f64,
    ) -> Vec<ObjectId> {
        let sight = Sight {
            fov,
            range,
            layer_mask: layer_mask as u32,
        };
        targets
            .iter()
            .copied()
            .filter(|&t| super::can_see(eye, t, sight))
            .collect()
    }

    /// Whether `point` is within `range` and inside the eye's cone, walls left out.
    #[optional(fov = 90, range = 20)]
    pub fn in_cone(eye: ObjectId, point: V3, fov: f64, range: f64) -> bool {
        super::in_cone(eye, point, fov, range)
    }
}
