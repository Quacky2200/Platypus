// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The IK components on a scene's hierarchy (`M11-IK-04`), and the `SpriteAnimator` flipbook
//! (`M11-SPR-01`).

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
    let forward = scene::rotation(head).rotate(v3(0.0, 0.0, -1.0));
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

/// Ground for the foot tests: flat at 0 for x < 1, a 0.3 m step up for x >= 1 whose top slopes
/// (its normal leaning towards -x).
fn stepped_ground(origin: V3, dir: V3, max: f64, _mask: u32) -> Option<(V3, V3)> {
    let (y, normal) = if origin.x < 1.0 {
        (0.0, V3::UP)
    } else {
        (0.3, v3(-0.2, 1.0, 0.0).normalized())
    };
    let d = origin.y - y;
    (dir.y < 0.0 && d >= 0.0 && d <= max).then(|| (v3(origin.x, y, origin.z), normal))
}

// M11-IK-06
#[test]
fn foot_placement_puts_the_foot_on_the_ground_under_it_keeping_the_steps_lift() {
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    set_ground_ray(Some(stepped_ground));
    // A leg hanging from a hip 1 m up, the knee a little forward: hip, knee, ankle 0.08 m over
    // the figure's ground (y 0).
    let leg = chain(3);
    for (j, (x, y)) in leg.iter().zip([(1.5, 1.0), (1.55, 0.55), (1.5, 0.08)]) {
        scene::set_position(*j, v3(x, y, 0.0));
    }
    let figure = scene::create();
    let target = scene::create();
    let rig = scene::create();
    let ik = attach_two_bone_ik(rig);
    with_two_bone_ik(ik, |d| {
        (d.root, d.mid, d.tip, d.target, d.hint) =
            (Some(leg[0]), Some(leg[1]), Some(leg[2]), Some(target), None);
        d.match_target_rotation = true;
    });
    let feet = attach_foot_placement(rig);
    with_foot_placement(feet, |d| {
        (d.target, d.ground) = (Some(target), Some(figure));
    });
    late_update_ik();
    // On the step: the ankle 0.08 m over the sloped top (along its normal), the foot turned.
    let n = v3(-0.2, 1.0, 0.0).normalized();
    let want = v3(1.5, 0.3, 0.0).add(n.scale(0.08));
    assert!(
        near(scene::position(target), want),
        "target {:?}",
        scene::position(target)
    );
    assert!(
        near(scene::position(leg[2]), want),
        "{:?}",
        scene::position(leg[2])
    );
    let up = scene::rotation(leg[2]).rotate(V3::UP);
    assert!(near(up, n), "turned with the slope: {up:?}");
    // The animation lifts the foot 0.2 m (a step in the air): it stays 0.2 m above the step.
    with_two_bone_ik(ik, |d| d.weight = 0.0);
    late_update_ik();
    scene::set_position(leg[2], v3(1.5, 0.28, 0.0));
    with_two_bone_ik(ik, |d| d.weight = 1.0);
    late_update_ik();
    assert!(
        (scene::position(leg[2]).y - (want.y + 0.2)).abs() < 1e-3,
        "{:?}",
        scene::position(leg[2])
    );
    // No ground in reach: the target follows the animated foot.
    set_ground_ray(None);
    late_update_ik();
    assert!(near(scene::position(target), scene::position(leg[2])));
}

// M11-SPR-01
#[test]
fn a_sprite_animator_steps_through_its_sheet_and_stops_at_the_end_when_not_looping() {
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    // A 64 x 32 sheet of 4 x 2 cells of 16 px, loaded.
    let sheet = load_texture("sheet.png", "", "", false, f64::NAN, false);
    texture_loaded(sheet, 64, 32);
    let o = scene::create();
    let sr = attach_sprite_renderer(o);
    let a = attach_sprite_animator(o);
    with_sprite_animator(a, |d| {
        d.texture = sheet.0;
        (d.columns, d.rows, d.fps) = (4.0, 2.0, 10.0);
    });
    let rect = || {
        let sprite = with_sprite_renderer(sr, |d| d.sprite).unwrap();
        with_sprite(SpriteRef(sprite), |d| d.rect).unwrap()
    };
    update_sprite_animators(0.05);
    assert_eq!(rect(), [0.0, 16.0, 16.0, 16.0], "cell 0: top left");
    update_sprite_animators(0.1);
    assert_eq!(rect(), [16.0, 16.0, 16.0, 16.0], "cell 1");
    // Past the top row: cell 4 is the bottom row's first.
    update_sprite_animators(0.3);
    assert_eq!(rect(), [0.0, 0.0, 16.0, 16.0]);
    // Looping: after 8 cells it starts over.
    update_sprite_animators(0.4);
    assert_eq!(rect(), [0.0, 16.0, 16.0, 16.0]);
    // Cells 5 to 7 once: it stops on 7.
    a.play(5.0, 3.0, f64::NAN);
    with_sprite_animator(a, |d| d.looping = false);
    update_sprite_animators(1.0);
    assert_eq!(rect(), [48.0, 0.0, 16.0, 16.0], "the last cell");
    assert!(!with_sprite_animator(a, |d| d.playing).unwrap(), "finished");
}

// M11-SPR-02
#[test]
fn named_flipbook_clips_play_and_their_frame_events_fire_once_per_cell_entered() {
    use std::{cell::RefCell, rc::Rc};
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    let sheet = load_texture("sheet.png", "", "", false, f64::NAN, false);
    texture_loaded(sheet, 64, 32);
    let o = scene::create();
    let sr = attach_sprite_renderer(o);
    let a = attach_sprite_animator(o);
    with_sprite_animator(a, |d| {
        d.texture = sheet.0;
        (d.columns, d.rows) = (4.0, 2.0);
    });
    let cell = || {
        let sprite = with_sprite_renderer(sr, |d| d.sprite).unwrap();
        let r = with_sprite(SpriteRef(sprite), |d| d.rect).unwrap();
        // Cells left to right, top row (y 16) first.
        (r[0] / 16.0) as usize + if r[1] == 0.0 { 4 } else { 0 }
    };
    a.add_clip("idle".into(), 0.0, 2.0, 4.0, true);
    a.add_clip("walk".into(), 4.0, 4.0, 10.0, true);
    let steps = Rc::new(RefCell::new(Vec::new()));
    let any = Rc::new(RefCell::new(0));
    let s2 = steps.clone();
    a.on_clip_frame(
        "walk".into(),
        2.0,
        ts_api::Callback::from_fn(move |(c,)| s2.borrow_mut().push(c)),
    );
    let any2 = any.clone();
    a.on_frame(
        0.0,
        ts_api::Callback::from_fn(move |_| *any2.borrow_mut() += 1),
    );
    assert!(!a.play_clip("run".into()), "no such clip");
    assert!(a.play_clip("walk".into()));
    assert_eq!(a.clip(), "walk");
    update_sprite_animators(0.0);
    assert_eq!(cell(), 4, "the walk's first cell");
    assert_eq!(*any.borrow(), 1, "cell 0 entered");
    // 0.25 s at 10 fps: cells 1 and 2 entered in one long frame; the walk's cell 2 fires once.
    update_sprite_animators(0.25);
    assert_eq!(cell(), 6);
    assert_eq!(*steps.borrow(), [2.0]);
    update_sprite_animators(0.01);
    assert_eq!(*steps.borrow(), [2.0], "not again while it stays");
    // Round the loop (cells 3, 0, 1, 2): cell 0 and cell 2 again.
    update_sprite_animators(0.4);
    assert_eq!(*steps.borrow(), [2.0, 2.0]);
    assert_eq!(*any.borrow(), 2);
    // The idle clip: its cell 0 fires the any-clip event; the walk's event doesn't.
    a.play_clip("idle".into());
    update_sprite_animators(0.0);
    update_sprite_animators(0.6);
    assert_eq!(cell(), 0, "idle at 4 fps: cell 2 of 2 is round to 0");
    assert_eq!(*steps.borrow(), [2.0, 2.0]);
    // Clips save and load with the component.
    let saved = save_sprite_animator(a);
    assert_eq!(saved["clip"], "idle");
    assert_eq!(saved["clips"][1]["name"], "walk");
    let copy = attach_sprite_animator(scene::create());
    assert!(load_sprite_animator(copy, &saved).is_empty());
    assert!(copy.play_clip("walk".into()), "the copy has the clips");
}

// M11-CAM-01
#[test]
fn a_camera_brain_shows_the_top_virtual_camera_blends_to_a_new_one_and_shakes() {
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    platypus_engine_api::camera::reset();
    let target = scene::create();
    scene::set_position(target, v3(0.0, 0.0, 0.0));
    // Two shots: a wide one behind the target and a close one to its side.
    let wide_go = scene::create();
    let wide = attach_virtual_camera(wide_go);
    with_virtual_camera(wide, |d| {
        (d.follow, d.look_at, d.offset, d.damping, d.field_of_view) =
            (Some(target), Some(target), v3(0.0, 4.0, 10.0), 0.0, 60.0);
    });
    let close_go = scene::create();
    let close = attach_virtual_camera(close_go);
    with_virtual_camera(close, |d| {
        (
            d.follow,
            d.look_at,
            d.offset,
            d.damping,
            d.field_of_view,
            d.priority,
        ) = (
            Some(target),
            Some(target),
            v3(3.0, 1.0, 0.0),
            0.0,
            30.0,
            5.0,
        );
    });
    let cam_go = scene::create();
    let cam = platypus_engine_api::camera::CameraRef::attach(cam_go);
    let brain = attach_camera_brain(cam_go);
    with_camera_brain(brain, |d| {
        d.blend_time = 1.0;
        d.blend_ease = "linear".into();
    });
    late_update_camera_brains(0.016);
    assert!(
        near(scene::position(cam_go), v3(0.0, 4.0, 10.0)),
        "the higher priority shot, at once"
    );
    let forward = scene::rotation(cam_go).rotate(v3(0.0, 0.0, -1.0));
    assert!(
        near(forward, v3(0.0, -4.0, -10.0).normalized()),
        "looking at the target: {forward:?}"
    );
    assert_eq!(brain.active_camera(), wide);
    // The close shot takes over: half way through the blend, half way there.
    with_virtual_camera(close, |d| d.priority = 20.0);
    late_update_camera_brains(0.5);
    assert!(brain.is_blending());
    let mid = scene::position(cam_go);
    assert!(near(mid, v3(1.5, 2.5, 5.0)), "{mid:?}");
    let fov = platypus_engine_api::camera::with_camera(cam, |c| c.fov).unwrap();
    assert!(
        (fov - 45.0).abs() < 1e-3,
        "the field of view half way too: {fov}"
    );
    late_update_camera_brains(0.5);
    assert!(near(scene::position(cam_go), v3(3.0, 1.0, 0.0)) && !brain.is_blending());
    assert_eq!(brain.active_camera(), close);
    // Switching the close shot's object off hands back to the wide one.
    scene::set_enabled(close_go, false);
    late_update_camera_brains(1.0);
    assert_eq!(brain.active_camera(), wide);
    // A shake moves the camera off its shot, then fades away.
    late_update_camera_brains(0.1);
    let rest = scene::position(cam_go);
    brain.shake(0.5, 0.6);
    late_update_camera_brains(0.016);
    assert!(
        scene::position(cam_go).sub(rest).magnitude() > 1e-4,
        "shaken"
    );
    for _ in 0..90 {
        late_update_camera_brains(0.016);
    }
    assert!(near(scene::position(cam_go), rest), "settled again");
}

// M11-CAM-02
#[test]
fn a_virtual_camera_on_a_dolly_track_rides_it_or_keeps_level_with_its_target() {
    use platypus_math::spline::{Spline, Tangent};
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    platypus_engine_api::camera::reset();
    platypus_engine_api::spline::reset();
    // A straight 10 m track along x, two metres up.
    let track = platypus_engine_api::spline::add_spline(Spline::new(
        &[v3(0.0, 2.0, 0.0), v3(10.0, 2.0, 0.0)],
        false,
        0.5,
        Tangent::Linear,
    ));
    let target = scene::create();
    scene::set_position(target, v3(3.0, 0.0, -5.0));
    let shot_go = scene::create();
    let shot = attach_virtual_camera(shot_go);
    with_virtual_camera(shot, |d| {
        (d.follow, d.look_at, d.damping, d.track_position) =
            (Some(target), Some(target), 0.0, 0.25);
    });
    shot.set_track(track);
    assert_eq!(shot.track(), track);
    let cam_go = scene::create();
    attach_camera_brain(cam_go);
    late_update_camera_brains(0.016);
    assert!(
        near(scene::position(cam_go), v3(2.5, 2.0, 0.0)),
        "a quarter of the way along: {:?}",
        scene::position(cam_go)
    );
    // Auto dolly: level with the target as it walks along.
    with_virtual_camera(shot, |d| d.auto_dolly = true);
    scene::set_position(target, v3(7.0, 0.0, -5.0));
    late_update_camera_brains(0.016);
    assert!(near(scene::position(cam_go), v3(7.0, 2.0, 0.0)));
    // A track in a container's space moves with it.
    let rig = scene::create();
    scene::set_position(rig, v3(0.0, 0.0, 4.0));
    with_virtual_camera(shot, |d| d.track_container = Some(rig));
    late_update_camera_brains(0.016);
    assert!(near(scene::position(cam_go), v3(7.0, 2.0, 4.0)));
    // Off the track: back to following at its offset.
    shot.clear_track();
    late_update_camera_brains(0.016);
    assert!(near(scene::position(cam_go), v3(7.0, 3.0, 1.0)));
    // M11-CAM-06: the track saves with the shot (the spline in the file) and loads back.
    shot.set_track(track);
    let saved = save_virtual_camera(shot);
    assert_eq!(saved["track"]["$handle"], "Spline");
    let copy = attach_virtual_camera(scene::create());
    assert!(load_virtual_camera(copy, &saved).is_empty());
    assert_eq!(copy.track(), track);
}

/// Where world point `p` shows on a camera at `at` turned by `rotation` (0 to 1 across and down)
/// with a vertical field of view of `fov` degrees on a 16:9 screen.
fn on_screen(at: V3, rotation: platypus_math::Q, p: V3, fov: f64) -> (f64, f64) {
    let local = rotation.inverse().rotate(p.sub(at));
    let tan_v = (fov.to_radians() / 2.0).tan();
    let tan_h = tan_v * 16.0 / 9.0;
    (
        0.5 + (local.x / -local.z) / (2.0 * tan_h),
        0.5 - (local.y / -local.z) / (2.0 * tan_v),
    )
}

// M11-CAM-03..05
#[test]
fn framing_dead_zones_2d_confiners_and_blends_per_pair_of_shots() {
    let mut s = platypus_scene::Scene::new();
    let _scope = platypus_scene::api::enter(&mut s);
    crate::reset();
    platypus_engine_api::camera::reset();
    platypus_engine_api::screen::set_size(1600, 900);
    let target = scene::create();
    let shot_go = scene::create();
    let shot = attach_virtual_camera(shot_go);
    with_virtual_camera(shot, |d| {
        (d.follow, d.look_at, d.offset, d.damping, d.field_of_view) =
            (Some(target), Some(target), v3(0.0, 0.0, 10.0), 0.0, 60.0);
        d.screen_position = platypus_math::V2 { x: 0.25, y: 0.6 };
    });
    let cam_go = scene::create();
    let brain = attach_camera_brain(cam_go);
    late_update_camera_brains(0.016);
    // M11-CAM-03: framed at a quarter across and a little below the middle.
    let at = scene::position(cam_go);
    let (sx, sy) = on_screen(at, scene::rotation(cam_go), scene::position(target), 60.0);
    assert!(
        (sx - 0.25).abs() < 1e-3 && (sy - 0.6).abs() < 1e-3,
        "framed at {sx}, {sy}"
    );
    // A dead zone: the target moving a little inside it doesn't turn the camera; past it, it
    // does. (The camera follows, so move the target across the line of sight: the shot stays.)
    // (Without `follow` the shot stands at its own object: put that where the camera is.)
    scene::set_position(shot_go, at);
    with_virtual_camera(shot, |d| {
        d.dead_zone = platypus_math::V2 { x: 0.2, y: 0.2 };
        d.follow = None;
    });
    let before = scene::rotation(cam_go);
    scene::set_position(target, v3(0.3, 0.0, 0.0));
    late_update_camera_brains(0.016);
    let after = scene::rotation(cam_go);
    assert!(
        (before.x - after.x).abs() + (before.y - after.y).abs() < 1e-9,
        "inside the dead zone: no turn"
    );
    scene::set_position(target, v3(4.0, 0.0, 0.0));
    late_update_camera_brains(0.016);
    let (sx, _) = on_screen(
        scene::position(cam_go),
        scene::rotation(cam_go),
        v3(4.0, 0.0, 0.0),
        60.0,
    );
    assert!((sx - 0.25).abs() < 1e-3, "past it: framed again at {sx}");
    // M11-CAM-04: a 2D confiner box 10 m wide keeps the camera within 5 m of its middle.
    let bounds = scene::create();
    let boxed = platypus_physics_api::BoxCollider2DRef::attach(bounds);
    boxed.set_size(platypus_math::V2 { x: 10.0, y: 6.0 });
    with_virtual_camera(shot, |d| {
        (d.follow, d.offset) = (Some(target), v3(20.0, 0.0, 10.0));
        d.confiner_2d = Some(bounds);
    });
    late_update_camera_brains(0.016);
    let p = scene::position(cam_go);
    assert!(
        (p.x - 5.0).abs() < 1e-6 && (p.z - 10.0).abs() < 1e-6,
        "confined: {p:?}"
    );
    // M11-CAM-05: a pair's own blend time: a hard cut to the second shot where `blendTime`
    // would take a second.
    let other_go = scene::create();
    let other = attach_virtual_camera(other_go);
    with_virtual_camera(other, |d| {
        (d.offset, d.priority, d.damping) = (v3(0.0, 8.0, 0.0), 5.0, 0.0);
        d.follow = Some(target);
    });
    with_virtual_camera(shot, |d| d.priority = 0.0);
    with_camera_brain(brain, |d| d.blend_time = 1.0);
    brain.set_blend(shot, other, 0.0);
    late_update_camera_brains(0.016);
    assert_eq!(brain.active_camera(), other);
    assert!(!brain.is_blending(), "cut at once");
    // Back to the first shot: no pair set that way, so `blendTime`.
    with_virtual_camera(other, |d| d.priority = -5.0);
    late_update_camera_brains(0.016);
    assert!(brain.is_blending(), "the usual blend back");
}
