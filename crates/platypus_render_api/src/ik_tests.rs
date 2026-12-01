// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The IK components on a scene's hierarchy (`M11-IK-04`).

use crate::*;
use platypus_math::{V3, v3};
use platypus_scene::api::scene_api as scene;

/// A chain of `n` joints a metre apart straight up from the origin, each the child of the last.
fn chain(n: usize) -> Vec<platypus_scene::ObjectId> {
    let mut joints = Vec::new();
    for i in 0..n {
        let j = scene::create();
        if let Some(&parent) = joints.last() {
            scene::set_parent(j, parent, false);
        }
        scene::set_position(j, v3(0.0, i as f64, 0.0));
        joints.push(j);
    }
    joints
}

fn near(a: V3, b: V3) -> bool {
    a.sub(b).magnitude() < 1e-4
}

// M11-IK-04
#[test]
fn ik_components_move_their_joints_to_reach_and_aim() {
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    // A two-bone arm reaching for a target, its elbow towards a hint.
    let arm = chain(3);
    let target = scene::create();
    scene::set_position(target, v3(1.2, 0.8, 0.3));
    let hint = scene::create();
    scene::set_position(hint, v3(0.0, 1.0, 2.0));
    let rig = scene::create();
    let ik = attach_two_bone_ik(rig);
    with_two_bone_ik(ik, |d| {
        (d.root, d.mid, d.tip, d.target, d.hint) = (
            Some(arm[0]),
            Some(arm[1]),
            Some(arm[2]),
            Some(target),
            Some(hint),
        );
    });
    // A five-joint tail reaching with FABRIK.
    let tail = chain(5);
    for j in &tail {
        let p = scene::position(*j);
        scene::set_position(*j, p.add(v3(5.0, 0.0, 0.0)));
    }
    let tail_target = scene::create();
    scene::set_position(tail_target, v3(7.0, 2.0, 1.0));
    let c = attach_chain_ik(rig);
    with_chain_ik(c, |d| {
        (d.root, d.tip, d.target) = (Some(tail[0]), Some(tail[4]), Some(tail_target))
    });
    // A head looking at something to its right.
    let head = scene::create();
    let thing = scene::create();
    scene::set_position(thing, v3(-10.0, 0.0, 0.0));
    let a = attach_aim_ik(head);
    with_aim_ik(a, |d| d.target = Some(thing));

    late_update_ik();
    assert!(
        near(scene::position(arm[2]), v3(1.2, 0.8, 0.3)),
        "{:?}",
        scene::position(arm[2])
    );
    assert!(
        scene::position(arm[1]).z > 0.2,
        "the elbow towards the hint"
    );
    assert!(
        near(scene::position(tail[4]), v3(7.0, 2.0, 1.0)),
        "{:?}",
        scene::position(tail[4])
    );
    assert!(
        near(scene::position(tail[0]), v3(5.0, 0.0, 0.0)),
        "the chain's root stays"
    );
    let forward = scene::rotation(head).rotate(v3(0.0, 0.0, 1.0));
    assert!(near(forward, v3(-1.0, 0.0, 0.0)), "{forward:?}");
    // Solving again from the same pose gives the same answer (it starts from the pose under it,
    // not from last frame's).
    late_update_ik();
    assert!(near(scene::position(arm[2]), v3(1.2, 0.8, 0.3)));
    // Weight 0: the arm goes back to the pose under the IK (straight up), not last frame's.
    with_two_bone_ik(ik, |d| d.weight = 0.0);
    late_update_ik();
    assert!(
        near(scene::position(arm[2]), v3(0.0, 2.0, 0.0)),
        "{:?}",
        scene::position(arm[2])
    );
    // Half weight: half way between.
    with_two_bone_ik(ik, |d| d.weight = 0.5);
    late_update_ik();
    let half = scene::position(arm[2]);
    assert!(
        !near(half, v3(0.0, 2.0, 0.0)) && !near(half, v3(1.2, 0.8, 0.3)),
        "{half:?}"
    );
    // Something else (an animator) turns the shoulder: that is the new pose under the IK.
    with_two_bone_ik(ik, |d| d.weight = 0.0);
    late_update_ik();
    scene::set_local_rotation(
        arm[0],
        platypus_math::Q::angle_axis(90.0, v3(0.0, 0.0, 1.0)),
    );
    late_update_ik();
    assert!(
        near(scene::position(arm[2]), v3(-2.0, 0.0, 0.0)),
        "{:?}",
        scene::position(arm[2])
    );
}
