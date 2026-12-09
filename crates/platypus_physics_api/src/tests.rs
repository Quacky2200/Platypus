// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of the physics components (`M9-API-200..`): they work on `comp.rs` and the kinds
//! directly; the compiled-program tests are in `tools/platypus_ts_tests/tests/engine/physics.rs`.

use crate::comp::{self, ColShape};
use crate::{add_collider, reset, step, take_contacts};
use glam::{Quat, Vec3};
use platypus_math::{V2, V3};
use platypus_scene::{ObjectId, Scene};
use serde_json::{Map, json};
use ts_api::Handle;

fn make(name: &str) -> ObjectId {
    platypus_scene::api::with_scene(|s| s.create(name)).unwrap()
}

fn place(o: ObjectId, x: f32, y: f32, z: f32) {
    platypus_scene::api::with_scene(|s| s.set_world(o, Vec3::new(x, y, z), Quat::IDENTITY));
}

fn pos(o: ObjectId) -> Vec3 {
    platypus_scene::api::with_scene(|s| s.world(o).position).unwrap()
}

fn run(n: usize) {
    for _ in 0..n {
        step();
    }
}

fn floor() {
    add_collider(0, "box", vec![10.0, 0.5, 10.0], None);
}

fn unit_box() -> ColShape {
    ColShape::Box {
        size: V3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        },
    }
}

/// A fresh world and scene for one test.
fn setup() -> Scene {
    reset();
    Scene::new()
}

// M9-API-200
//
// A Rigidbody with a BoxCollider falls under gravity, rests on a floor and carries its object.
#[test]
fn a_rigidbody_with_a_box_rests_on_the_floor() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let o = make("box");
    place(o, 0.0, 4.0, 0.0);
    comp::rb_attach(o, false);
    comp::col_attach(o, unit_box());
    run(240);
    let y = pos(o).y;
    assert!((y - 1.0).abs() < 0.05, "rests at {y}");
}

// M8-PHY-03
//
// `Physics.snapshot` / `restore`: the objects on bodies go back with the world, a restore can be
// repeated, stepping on repeats the same steps, and a freed or unknown snapshot is refused.
#[test]
fn restoring_a_snapshot_rewinds_the_objects_and_stepping_on_repeats() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let boxes: Vec<ObjectId> = (0..4)
        .map(|i| {
            let o = make("box");
            place(o, 0.2 * i as f32, 1.0 + 1.1 * i as f32, 0.0);
            comp::rb_attach(o, false);
            comp::col_attach(o, unit_box());
            o
        })
        .collect();
    let at = |boxes: &[ObjectId]| boxes.iter().map(|&o| pos(o)).collect::<Vec<_>>();
    run(20);
    let snap = crate::physics_api::snapshot();
    assert_eq!(snap, 1.0);
    assert_eq!(crate::physics_api::snapshot_count(), 1.0);
    let then = at(&boxes);
    run(100);
    let later = at(&boxes);
    assert_ne!(then, later, "the stack moves on");

    assert!(crate::physics_api::restore(snap));
    assert_eq!(at(&boxes), then, "the objects went back with the bodies");
    run(100);
    assert_eq!(at(&boxes), later, "stepping on repeats the same steps");
    // Again, from the same snapshot.
    assert!(crate::physics_api::restore(snap));
    assert_eq!(at(&boxes), then);

    crate::physics_api::drop_snapshot(snap);
    assert_eq!(crate::physics_api::snapshot_count(), 0.0);
    assert!(
        !crate::physics_api::restore(snap),
        "a freed snapshot is refused"
    );
    assert!(!crate::physics_api::restore(0.0) && !crate::physics_api::restore(99.0));
    // The freed place is used again.
    assert_eq!(crate::physics_api::snapshot(), 1.0);
}

// M9-API-201
//
// Moving the GameObject of a kinematic body from a script carries the body there.
#[test]
fn moving_a_kinematic_object_moves_its_body() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let o = make("platform");
    let rb = comp::rb_attach(o, false);
    comp::rb_set_kind(rb, "kinematic");
    comp::col_attach(o, unit_box());
    place(o, 3.0, 2.0, 0.0);
    run(3);
    let body = comp::body_of(o);
    let (p, _) = crate::st(|s| s.physics.pose(body)).unwrap();
    assert!(
        (p[0] - 3.0).abs() < 0.01 && (p[1] - 2.0).abs() < 0.01,
        "{p:?}"
    );
    // The object is where the script put it.
    assert!((pos(o).x - 3.0).abs() < 0.01);
}

// M9-API-202
//
// A collider is remade at the object's world scale when the scale changes.
#[test]
fn colliders_follow_the_object_scale() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let o = make("wall");
    comp::col_attach(o, unit_box());
    run(1);
    let ray = |x: f64| {
        crate::do_raycast(
            V3 { x, y: 5.0, z: 0.0 },
            V3 {
                x: 0.0,
                y: -1.0,
                z: 0.0,
            },
            20.0,
        )
    };
    assert_eq!(ray(1.2), 0, "a 1 m box is not at x = 1.2");
    platypus_scene::api::with_scene(|s| {
        let t = s.local(o).unwrap();
        s.set_local(
            o,
            platypus_scene::Transform {
                scale: Vec3::splat(3.0),
                ..t
            },
        );
    });
    run(1);
    assert_ne!(ray(1.2), 0, "a 3 m box is");
}

// M9-API-203
//
// A collider's center offsets the shape; a trigger reports a sensor contact that maps back to its
// component and object.
#[test]
fn centers_and_triggers_report_through_collider_info() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let zone = make("zone");
    place(zone, 0.0, 2.0, 0.0);
    let zc = comp::col_attach(zone, unit_box());
    comp::col_set_sensor(zc, true);
    comp::col_set_center(
        zc,
        V3 {
            x: 4.0,
            y: 0.0,
            z: 0.0,
        },
    );
    let ball = make("ball");
    place(ball, 4.0, 6.0, 0.0);
    comp::rb_attach(ball, false);
    comp::col_attach(ball, ColShape::Sphere { radius: 0.3 });
    run(120);
    let contacts = take_contacts();
    let enter = contacts
        .iter()
        .find(|c| c.started && c.sensor)
        .expect("the ball entered the trigger");
    let sides: Vec<_> = [enter.a, enter.b]
        .iter()
        .filter_map(|c| comp::collider_info(*c))
        .collect();
    assert!(
        sides
            .iter()
            .any(|i| i.object == zone && i.class == "BoxCollider")
    );
    assert!(
        sides
            .iter()
            .any(|i| i.object == ball && i.class == "SphereCollider" && i.rigidbody != 0)
    );
    assert!(crate::object_of_collider(enter.a).is_some());
}

// M9-API-204
//
// A fixed joint holds a body where it hangs; a rope joint stops it at its length.
#[test]
fn joints_hold_bodies() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let anchor = make("anchor");
    place(anchor, 0.0, 5.0, 0.0);
    let arb = comp::rb_attach(anchor, false);
    comp::rb_set_kind(arb, "kinematic");
    comp::col_attach(anchor, unit_box());

    let held = make("held");
    place(held, 0.0, 3.5, 0.0);
    comp::rb_attach(held, false);
    comp::col_attach(held, ColShape::Sphere { radius: 0.2 });
    let j = comp::add_comp(held, comp::Data::Joint(comp::Jt::new("fixed")));
    comp::with_joint(j, |j| j.connected = arb);
    comp::joint_build(j);

    let swing = make("swing");
    place(swing, 3.0, 5.0, 0.0);
    let srb = comp::rb_attach(swing, false);
    let _ = srb;
    comp::col_attach(swing, ColShape::Sphere { radius: 0.2 });
    let anchor2 = make("anchor2");
    place(anchor2, 3.0, 5.0, 0.0);
    let a2 = comp::rb_attach(anchor2, false);
    comp::rb_set_kind(a2, "kinematic");
    comp::col_attach(anchor2, ColShape::Sphere { radius: 0.1 });
    let rj = comp::add_comp(swing, comp::Data::Joint(comp::Jt::new("rope")));
    comp::with_joint(rj, |j| {
        j.connected = a2;
        j.max_distance = 1.0;
    });
    comp::joint_build(rj);

    run(180);
    assert!((pos(held).y - 3.5).abs() < 0.05, "held at {}", pos(held).y);
    let d = (pos(swing) - pos(anchor2)).length();
    assert!(d < 1.1, "rope length {d}");
    assert!(pos(swing).y < 4.2, "it hangs: {}", pos(swing).y);
}

// M9-API-205
//
// A Rope makes its links on the first step and hangs from where it is.
#[test]
fn a_rope_hangs_from_its_object() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let o = make("rope");
    place(o, 0.0, 5.0, 0.0);
    let r = comp::add_comp(o, comp::Data::Rope(comp::rope_new()));
    comp::with_rope(r, |r| {
        r.length = 2.0;
        r.segments = 4.0;
    });
    run(60);
    let pts = comp::rope_points(r);
    assert_eq!(pts.len(), 5);
    assert!((pts[0].y - 5.0).abs() < 0.05, "{:?}", pts[0]);
    assert!((pts[4].y - 3.0).abs() < 0.3, "{:?}", pts[4]);
    comp::rope_destroy(r);
    assert!(comp::rope_points(r).is_empty());
}

// M9-API-206
//
// A character controller drops onto the floor, reports grounded and carries its object.
#[test]
fn a_character_walks_on_the_floor() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let o = make("hero");
    place(o, 0.0, 3.0, 0.0);
    let c = crate::components::character_attach(o);
    for _ in 0..90 {
        crate::components::character_move(
            c,
            V3 {
                x: 0.02,
                y: -0.1,
                z: 0.0,
            },
        );
        step();
    }
    assert!(crate::components::is_grounded(c));
    let p = pos(o);
    assert!((p.y - 1.5).abs() < 0.1, "{p:?}");
    assert!(p.x > 1.0, "{p:?}");
}

// M9-API-207
//
// 2D bodies fall in the XY plane (z stays) and rest on a 2D floor; a 2D ray names the object hit.
#[test]
fn two_d_bodies_keep_their_z() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let ground = make("ground");
    comp::col_attach(
        ground,
        ColShape::Box2D {
            size: V2 { x: 20.0, y: 1.0 },
        },
    );
    let o = make("ball");
    place(o, 0.0, 5.0, 0.7);
    comp::rb_attach(o, true);
    comp::col_attach(o, ColShape::Circle2D { radius: 0.5 });
    run(240);
    let p = pos(o);
    assert!((p.y - 1.0).abs() < 0.06, "rests at {p:?}");
    assert!((p.z - 0.7).abs() < 1e-3, "z locked: {p:?}");
    let hit = crate::do_raycast(
        V3 {
            x: 5.0,
            y: 5.0,
            z: 0.0,
        },
        V3 {
            x: 0.0,
            y: -1.0,
            z: 0.0,
        },
        100.0,
    );
    assert_ne!(hit, 0);
    let cid = crate::st(|s| s.hits[hit as usize - 1].collider);
    assert_eq!(comp::collider_info(cid).map(|i| i.object), Some(ground));
    assert!(comp::collider_info(cid).unwrap().two_d);
}

// M9-API-208
//
// Component kinds save and load their properties and list what is on an object.
#[test]
fn kinds_save_and_load_physics_components() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    platypus_kinds::clear();
    crate::register_kinds();
    let a = make("a");
    let b = make("b");
    let bx = platypus_kinds::get("BoxCollider").unwrap();
    let h = (bx.create)(a.to_raw()).unwrap();
    let mut props = Map::new();
    props.insert(
        "size".into(),
        json!({ "$type": "Vector3", "value": [2.0, 1.0, 4.0] }),
    );
    props.insert("isTrigger".into(), json!(true));
    props.insert(
        "material".into(),
        json!({ "dynamicFriction": 0.2, "bounciness": 0.7 }),
    );
    assert!((bx.load)(h, &props).is_empty());
    let saved = (bx.save)(h);
    assert_eq!(saved["size"]["value"], json!([2.0, 1.0, 4.0]));
    assert_eq!(saved["isTrigger"], json!(true));
    assert_eq!(saved["material"]["bounciness"], json!(0.7));
    // Copy to another object.
    let h2 = (bx.create)(b.to_raw()).unwrap();
    assert!((bx.load)(h2, &saved).is_empty());
    assert_eq!((bx.save)(h2), saved);
    assert_eq!((bx.on)(b.to_raw()), vec![h2]);

    // A joint's reference to a Rigidbody keeps its placeholder.
    let rb = platypus_kinds::get("Rigidbody").unwrap();
    let r = (rb.create)(a.to_raw()).unwrap();
    let hinge = platypus_kinds::get("HingeJoint").unwrap();
    let j = (hinge.create)(b.to_raw()).unwrap();
    let mut jp = Map::new();
    jp.insert(
        "connectedBody".into(),
        json!({ "$ref": "Component", "kind": "Rigidbody", "handle": r }),
    );
    jp.insert("limits".into(), json!({ "min": -30.0, "max": 45.0 }));
    jp.insert("useLimits".into(), json!(true));
    assert!((hinge.load)(j, &jp).is_empty());
    let js = (hinge.save)(j);
    assert_eq!(js["connectedBody"]["handle"], json!(r));
    assert_eq!(js["limits"]["max"], json!(45.0));

    // Destroying a component through its kind removes its collider.
    (bx.destroy)(h);
    assert!((bx.on)(a.to_raw()).is_empty());
}

// M9-API-209
//
// Destroying an object's physics removes its body and colliders from the world.
#[test]
fn destroying_an_object_removes_its_physics() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let o = make("rock");
    comp::rb_attach(o, false);
    comp::col_attach(o, unit_box());
    let down = |_: ()| {
        crate::do_raycast(
            V3 {
                x: 0.0,
                y: 5.0,
                z: 0.0,
            },
            V3 {
                x: 0.0,
                y: -1.0,
                z: 0.0,
            },
            50.0,
        )
    };
    assert_ne!(down(()), 0);
    crate::object_destroyed(o);
    assert_eq!(down(()), 0);
    // An object removed from the scene loses its physics at the next step.
    let p = make("pebble");
    comp::col_attach(p, unit_box());
    platypus_scene::api::with_scene(|s| s.destroy(p));
    run(1);
    assert_eq!(down(()), 0);
}

// M9-API-210
//
// A raycast answers the GameObject it hit, only counts colliders on the layers of its mask, and
// skips a collider the origin starts inside (as Unity does).
#[test]
fn raycasts_filter_by_layer_and_name_the_hit_object() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let far = make("far");
    place(far, 10.0, 0.0, 0.0);
    comp::col_attach(far, unit_box());
    let near = make("near");
    place(near, 5.0, 0.0, 0.0);
    comp::col_attach(near, unit_box());
    platypus_scene::api::with_scene(|s| s.set_layer(near, 3));
    run(1);
    let cast = |x: f64, mask: u32| {
        let n = crate::do_raycast_masked(
            V3 { x, y: 0.0, z: 0.0 },
            V3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            100.0,
            mask,
        );
        let hit = crate::st(|s| s.hits.get(n as usize - 1).map(|h| (h.object, h.distance)));
        hit.map(|(o, d)| (o.unwrap(), (d * 100.0).round() / 100.0))
    };
    // Every layer: the near box, its face at 4.5 m.
    assert_eq!(cast(0.0, u32::MAX), Some((near, 4.5)));
    // Layer 0 only (Default): the far box, at 9.5 m.
    assert_eq!(cast(0.0, 1), Some((far, 9.5)));
    // Layer 3 only: the near box again.
    assert_eq!(cast(0.0, 1 << 3), Some((near, 4.5)));
    // Starting inside the near box skips it, so the far box is the hit.
    assert_eq!(cast(5.0, u32::MAX), Some((far, 4.5)));
    // An infinite distance (the default) reaches far targets.
    let far_ray = |dist: f64| {
        crate::do_raycast_masked(
            V3 {
                x: -1.0e6,
                y: 0.0,
                z: 0.0,
            },
            V3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            dist,
            u32::MAX,
        )
    };
    assert_ne!(far_ray(f64::INFINITY), 0);
    assert_ne!(far_ray(1.0e30), 0);
    assert_eq!(far_ray(100.0), 0);
    // A mask that matches nothing is a miss.
    assert_eq!(
        crate::do_raycast_masked(
            V3 {
                x: 0.0,
                y: 0.0,
                z: 0.0
            },
            V3 {
                x: 1.0,
                y: 0.0,
                z: 0.0
            },
            100.0,
            1 << 7
        ),
        0
    );
}

// M9-API-214
//
// `raycastAll` answers every collider on the ray nearest first (honouring the layer mask and the
// start-inside rule); `overlapSphere` answers the colliders a sphere touches, by layer.
#[test]
fn raycast_all_and_overlap_sphere_list_every_collider() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let far = make("far");
    place(far, 10.0, 0.0, 0.0);
    comp::col_attach(far, unit_box());
    let near = make("near");
    place(near, 5.0, 0.0, 0.0);
    comp::col_attach(near, unit_box());
    platypus_scene::api::with_scene(|s| s.set_layer(near, 3));
    let off = make("off");
    place(off, 0.0, 20.0, 0.0);
    comp::col_attach(off, unit_box());
    run(1);
    let x_axis = V3 {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    let at = |x: f64, y: f64| V3 { x, y, z: 0.0 };
    let all = |from: V3, mask: u32| -> Vec<(Option<ObjectId>, f64)> {
        crate::do_raycast_all(from, x_axis, 1.0e30, mask)
            .into_iter()
            .map(|n| {
                crate::st(|s| {
                    let h = &s.hits[n as usize - 1];
                    (h.object, (h.distance * 100.0).round() / 100.0)
                })
            })
            .collect()
    };
    // Both boxes, nearest first.
    assert_eq!(
        all(at(0.0, 0.0), u32::MAX),
        vec![(Some(near), 4.5), (Some(far), 9.5)]
    );
    // The layer mask drops one; starting inside the near box skips it.
    assert_eq!(all(at(0.0, 0.0), 1), vec![(Some(far), 9.5)]);
    assert_eq!(all(at(5.0, 0.0), u32::MAX), vec![(Some(far), 4.5)]);
    assert!(all(at(0.0, 5.0), u32::MAX).is_empty());

    // A sphere at the origin of radius 5 reaches the near box (face at 4.5) but not the far one.
    let touched = |center: V3, radius: f64, mask: u32| -> Vec<Option<ObjectId>> {
        crate::do_overlap_sphere(center, radius, mask)
            .into_iter()
            .map(crate::object_of_collider)
            .collect()
    };
    assert_eq!(touched(at(0.0, 0.0), 5.0, u32::MAX), vec![Some(near)]);
    assert_eq!(touched(at(0.0, 0.0), 10.0, u32::MAX).len(), 2);
    // Centred inside a box counts as touching it.
    assert_eq!(touched(at(10.0, 0.0), 0.1, u32::MAX), vec![Some(far)]);
    // The layer mask keeps only layer 0 or only layer 3.
    assert_eq!(touched(at(0.0, 0.0), 10.0, 1), vec![Some(far)]);
    assert_eq!(touched(at(0.0, 0.0), 10.0, 1 << 3), vec![Some(near)]);
    assert!(touched(at(0.0, 0.0), 2.0, u32::MAX).is_empty());
}

// RDY-PHY-01
//
// Two ignored colliders pass through each other, also after one is rebuilt; lifting it restores
// the contact.
#[test]
fn ignored_collider_components_fall_through_each_other() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let ground = make("ground");
    place(ground, 0.0, 0.0, 0.0);
    let gc = comp::col_attach(ground, unit_box());
    let o = make("box");
    place(o, 0.0, 3.0, 0.0);
    comp::rb_attach(o, false);
    let bc = comp::col_attach(o, unit_box());
    comp::set_ignored(gc, bc, true);
    // A rebuilt collider keeps being ignored.
    comp::col_edit(bc, |s| *s = unit_box());
    run(120);
    assert!(pos(o).y < -2.0, "fell to {}", pos(o).y);
    comp::set_ignored(gc, bc, false);
    place(o, 0.0, 3.0, 0.0);
    run(240);
    assert!((pos(o).y - 1.0).abs() < 0.05, "rests at {}", pos(o).y);
}

// RDY-PHY-04
//
// A 2D impulse changes the velocity a script reads at once, not after the next step.
#[test]
fn an_impulse_changes_the_velocity_at_once() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let o = make("ball");
    let rb = comp::rb_attach(o, true);
    comp::col_attach(o, ColShape::Circle2D { radius: 0.5 });
    let h = crate::Rigidbody2DRef(rb);
    run(2);
    h.add_force(V2 { x: 0.0, y: 5.0 }, 1.0);
    assert!(h.velocity().y > 1.0, "{:?}", h.velocity());
}

// RDY-PHY-02, RDY-PHY-05
//
// A collider-less Rigidbody2D hung from a HingeJoint2D (limits -45..225 degrees) swings out when
// pushed: it has the inertia of the box its scale stands for.
#[test]
fn a_hinge_joint_2d_lets_a_collider_less_body_swing() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let frame = make("frame");
    place(frame, 0.0, 0.0, 0.0);
    let frame_rb = comp::rb_attach(frame, true);
    comp::rb_set_kind(frame_rb, "fixed");
    let seat = make("seat");
    place(seat, 0.0, -1.5, 0.0);
    platypus_scene::api::with_scene(|s| {
        let mut t = s.local(seat).unwrap();
        t.scale = Vec3::new(0.05, 3.0, 1.0);
        s.set_local(seat, t);
    });
    let rb = comp::rb_attach(seat, true);
    let joint = crate::HingeJoint2DRef::attach(seat);
    joint.set_connected_body(crate::Rigidbody2DRef(frame_rb));
    joint.set_anchor(V2 { x: 0.0, y: 0.5 });
    joint.set_use_limits(true);
    joint.set_limits_min(-45.0);
    joint.set_limits_max(225.0);
    crate::Rigidbody2DRef(rb).add_force(V2 { x: 8.0, y: 0.0 }, 1.0);
    let mut far = 0.0f32;
    for _ in 0..90 {
        step();
        far = far.max(pos(seat).x);
    }
    assert!(far > 0.8, "the seat swung out {far} m");
}

// M11-RAG-01
//
// `Ragdoll`: a four-bone chain gets three bodies (the tip none), holds still while kinematic,
// falls onto the floor with its joints holding once limp, and goes back where it was on restore.
#[test]
fn a_ragdoll_follows_the_bones_until_it_goes_limp_and_restores() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let mut bones = Vec::new();
    for i in 0..4 {
        let b = make(&format!("bone{i}"));
        if let Some(&parent) = bones.last() {
            platypus_scene::api::with_scene(|s| s.set_parent(b, Some(parent), false));
        }
        // Leaning, so it topples once limp.
        place(b, i as f32 * 0.2, 3.0 + i as f32 * 0.5, 0.0);
        bones.push(b);
    }
    let made = crate::ragdoll::build(
        bones[0],
        crate::ragdoll::Options {
            total_mass: 10.0,
            thickness: 0.2,
            swing: 45.0,
            twist: 25.0,
        },
    );
    assert_eq!(made, 3, "the tip gets no body");
    run(30);
    assert!(
        (pos(bones[0]).y - 3.0).abs() < 1e-4,
        "kinematic: still where it was"
    );
    assert!(crate::ragdoll::set_active(bones[0], true));
    run(240);
    let ys: Vec<f32> = bones.iter().map(|&b| pos(b).y).collect();
    assert!(ys.iter().all(|&y| y < 1.0), "fallen onto the floor: {ys:?}");
    for w in bones.windows(2) {
        let d = pos(w[1]).distance(pos(w[0]));
        assert!(
            (d - 0.2f32.hypot(0.5)).abs() < 0.05,
            "the joints hold the bones together: {d}"
        );
    }
    assert!(crate::ragdoll::restore(bones[0]));
    assert!(
        (pos(bones[3]).y - 4.5).abs() < 1e-4,
        "back where it was built"
    );
    run(30);
    assert!((pos(bones[3]).y - 4.5).abs() < 1e-3, "and kinematic again");
    assert!(crate::ragdoll::remove(bones[0]));
    assert!(!crate::ragdoll::set_active(bones[0], true));
}

/// A three-bone chain straight up (bones along their local y, as exported skeletons are), its
/// root held still; the twist after spinning the middle bone about `spin` (world) for a while.
fn ragdoll_turn(spin: Vec3) -> (f32, f32) {
    use crate::{CharacterJointRef, RigidbodyRef};
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    crate::physics_api::set_gravity(V3::ZERO);
    let mut bones = Vec::new();
    for i in 0..3 {
        let b = make(&format!("bone{i}"));
        if let Some(&parent) = bones.last() {
            platypus_scene::api::with_scene(|s| s.set_parent(b, Some(parent), false));
        }
        place(b, 0.0, 1.0 + i as f32, 0.0);
        bones.push(b);
    }
    let options = crate::ragdoll::Options {
        total_mass: 10.0,
        thickness: 0.1,
        swing: 60.0,
        twist: 10.0,
    };
    crate::ragdoll::build(bones[0], options);
    let joint = CharacterJointRef::find_on(bones[1]);
    let axis = joint.twist_axis();
    assert!(
        (axis.y - 1.0).abs() < 1e-9,
        "twists along the bone: {axis:?}"
    );
    crate::ragdoll::set_active(bones[0], true);
    RigidbodyRef::find_on(bones[0]).set_is_kinematic(true);
    let mid = RigidbodyRef::find_on(bones[1]);
    mid.set_angular_velocity(V3 {
        x: f64::from(spin.x),
        y: f64::from(spin.y),
        z: f64::from(spin.z),
    });
    let mut most = (0.0f32, 0.0f32);
    for _ in 0..40 {
        step();
        let q = platypus_scene::api::with_scene(|s| s.world(bones[1]).rotation).unwrap();
        // About the bone (y), and across it.
        let twist = 2.0 * q.y.atan2(q.w).abs().to_degrees();
        let swing = (q * Vec3::Y).angle_between(Vec3::Y).to_degrees();
        most = (most.0.max(twist), most.1.max(swing));
    }
    most
}

// M11-RAG-02
//
// A ragdoll's joints twist about the bone's own length: spun about the bone, the middle bone stops
// near its 10 degree twist limit; spun across it, it swings well past 10 degrees (up to its 60).
#[test]
fn ragdoll_joints_twist_along_the_bone_and_swing_across_it() {
    let (twist, _) = ragdoll_turn(Vec3::Y * 4.0);
    assert!(twist < 16.0, "twist held near 10 degrees: {twist}");
    let (_, swing) = ragdoll_turn(Vec3::Z * 4.0);
    assert!(swing > 25.0, "swings freely across: {swing}");
}

// M11-RAG-03
//
// `Ragdoll.blendToAnimation`: a fallen ragdoll goes kinematic where it lies and blends, eased, to
// the pose the animation gives its bones, reaching it at the end.
#[test]
fn a_ragdoll_gets_up_by_blending_from_where_it_lay_to_the_animation() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let mut bones = Vec::new();
    for i in 0..3 {
        let b = make(&format!("bone{i}"));
        if let Some(&parent) = bones.last() {
            platypus_scene::api::with_scene(|s| s.set_parent(b, Some(parent), false));
        }
        place(b, i as f32 * 0.3, 2.0 + i as f32 * 0.5, 0.0);
        bones.push(b);
    }
    let options = crate::ragdoll::Options {
        total_mass: 10.0,
        thickness: 0.2,
        swing: 45.0,
        twist: 25.0,
    };
    crate::ragdoll::build(bones[0], options);
    let animated: Vec<(Vec3, Quat)> = bones
        .iter()
        .map(|&b| {
            let t = platypus_scene::api::with_scene(|s| s.local(b))
                .flatten()
                .unwrap();
            (t.position, t.rotation)
        })
        .collect();
    crate::ragdoll::set_active(bones[0], true);
    run(180);
    let lying = pos(bones[2]);
    assert!(lying.y < 1.0, "fallen: {lying}");
    assert!(crate::ragdoll::blend_to_animation(bones[0], 1.0));
    assert!(crate::ragdoll::ragdoll_api::is_getting_up(bones[0]));
    // Each frame the animator writes its pose, then the blend.
    let pose = |k: usize| {
        for (&b, (p, q)) in bones.iter().zip(&animated) {
            platypus_scene::api::with_scene(|s| {
                s.set_local(
                    b,
                    platypus_scene::Transform {
                        position: *p,
                        rotation: *q,
                        scale: Vec3::ONE,
                    },
                )
            });
        }
        for _ in 0..k {
            crate::ragdoll::late_update(0.1);
            step();
        }
    };
    pose(1);
    let first = pos(bones[2]);
    assert!(
        first.distance(lying) < 0.2,
        "starts where it lay: {first} vs {lying}"
    );
    for _ in 0..4 {
        pose(1);
    }
    let half = pos(bones[2]);
    assert!(
        half.y > lying.y + 0.3 && half.y < 3.0 - 0.3,
        "on its way up: {half}"
    );
    for _ in 0..6 {
        pose(1);
    }
    assert!(
        !crate::ragdoll::ragdoll_api::is_getting_up(bones[0]),
        "done"
    );
    let up = pos(bones[2]);
    assert!((up.y - 3.0).abs() < 0.02, "the animated pose: {up}");
    run(30);
    assert!((pos(bones[2]).y - 3.0).abs() < 0.02, "kinematic, it stays");
}

// M11-PER-01
//
// `Perception`: a guard looking down -z sees a player in front within range, not one behind it,
// beside it outside its cone or too far, and not one behind a wall; its own collider and the
// player's don't block.
#[test]
fn a_guard_sees_what_is_in_its_cone_in_range_and_not_behind_a_wall() {
    use crate::perception::{Sight, can_see, in_cone};
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    let guard = make("guard");
    place(guard, 0.0, 1.0, 0.0);
    comp::col_attach(guard, unit_box());
    let player = make("player");
    place(player, 0.0, 1.0, -5.0);
    comp::col_attach(player, unit_box());
    let sight = Sight {
        fov: 90.0,
        range: 10.0,
        layer_mask: u32::MAX,
    };
    run(1);
    assert!(can_see(guard, player, sight), "in front, in range");
    place(player, 0.0, 1.0, 5.0);
    run(1);
    assert!(!can_see(guard, player, sight), "behind");
    place(player, 6.0, 1.0, -1.0);
    run(1);
    assert!(!can_see(guard, player, sight), "beside, outside the cone");
    assert!(in_cone(guard, point(-1.0, 1.0, -6.0), 90.0, 10.0));
    place(player, 0.0, 1.0, -15.0);
    run(1);
    assert!(!can_see(guard, player, sight), "too far");
    // A wall between them.
    place(player, 0.0, 1.0, -6.0);
    let wall = make("wall");
    place(wall, 0.0, 1.0, -3.0);
    comp::col_attach(wall, unit_box());
    run(1);
    assert!(!can_see(guard, player, sight), "behind a wall");
}

fn point(x: f64, y: f64, z: f64) -> V3 {
    V3 { x, y, z }
}

// M11-VEH-01
//
// `Vehicle`: a box chassis on four raycast wheels settles on its springs with every wheel on the
// floor, drives forward (-z) under engine force, turns left with the front wheels steered
// positive, and stops under the brakes.
#[test]
fn a_vehicle_rests_on_its_wheels_drives_forward_steers_left_and_brakes() {
    use crate::vehicle::VehicleRef;
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    add_collider(0, "box", vec![200.0, 0.5, 200.0], None);
    let car = make("car");
    place(car, 0.0, 1.5, 0.0);
    let rb = comp::rb_attach(car, false);
    comp::col_attach(
        car,
        ColShape::Box {
            size: V3 {
                x: 1.6,
                y: 0.4,
                z: 3.0,
            },
        },
    );
    // A car's weight: a bare box chassis is light enough to launch.
    crate::RigidbodyRef(rb).set_mass(800.0);
    run(1);
    let v = VehicleRef::create(crate::RigidbodyRef(rb));
    assert_ne!(v.0, 0);
    // Front wheels at -z (forward), rear at +z.
    for (x, z) in [(-0.8, -1.2), (0.8, -1.2), (-0.8, 1.2), (0.8, 1.2)] {
        v.add_wheel(point(x, -0.2, z), 0.35, 0.4, 20.0, 10.0);
    }
    assert_eq!(v.wheel_count(), 4.0);
    run(120);
    assert!(
        (0..4).all(|i| v.wheel_grounded(f64::from(i))),
        "all four on the floor"
    );
    let rest_y = pos(car).y;
    assert!(rest_y > 0.6 && rest_y < 1.4, "on its springs: {rest_y}");
    for i in 0..4 {
        v.set_engine(f64::from(i), 600.0);
    }
    run(120);
    let p = pos(car);
    assert!(p.z < -2.0, "forward is -z: {p:?}");
    assert!(v.speed() > 1.0, "speed {} at {p:?}", v.speed());
    // The front wheels steered positive: it turns left (towards -x while going -z).
    v.set_steering(0.0, 25.0);
    v.set_steering(1.0, 25.0);
    let before = pos(car);
    run(120);
    let after = pos(car);
    assert!(after.x < before.x - 0.5, "left: {before:?} -> {after:?}");
    // Brakes on, engine off: it stops.
    for i in 0..4 {
        v.set_engine(f64::from(i), 0.0);
        v.set_brake(f64::from(i), 40.0);
    }
    run(240);
    assert!(v.speed() < 0.3, "stopped: {}", v.speed());
}

// M11-JOB-07
//
// `Physics.asyncSimulation`: a stack stepped on a worker ends where it does stepped in turn; while
// a step runs the objects show the last one, a physics call finishes it, a script's move made
// meanwhile wins over the step's, and the contacts come when it finishes.
#[test]
fn async_steps_end_where_steps_in_turn_do_and_finish_at_the_first_physics_call() {
    let stack = |asynchronous: bool| {
        let mut scene = setup();
        let _scope = platypus_scene::api::enter(&mut scene);
        crate::physics_api::set_async_simulation(asynchronous);
        floor();
        let boxes: Vec<ObjectId> = (0..6)
            .map(|i| {
                let o = make("box");
                place(o, 0.15 * i as f32, 1.0 + 1.1 * i as f32, 0.0);
                comp::rb_attach(o, false);
                comp::col_attach(o, unit_box());
                o
            })
            .collect();
        run(90);
        crate::finish_step();
        boxes.iter().map(|&o| pos(o)).collect::<Vec<_>>()
    };
    assert_eq!(stack(true), stack(false), "the same steps, bit for bit");

    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    crate::physics_api::set_async_simulation(true);
    assert!(crate::physics_api::async_simulation());
    floor();
    let o = make("box");
    place(o, 0.0, 1.2, 0.0);
    comp::rb_attach(o, false);
    comp::col_attach(o, unit_box());
    step();
    let before = pos(o);
    assert_eq!(before.y, 1.2, "a tick behind while it runs");
    // A query finishes it first, so it sees the stepped world (and the object moves with it).
    crate::do_raycast(point(3.0, 0.9, 0.0), point(-1.0, 0.0, 0.0), 10.0);
    assert!(pos(o).y < before.y, "stepped: {}", pos(o).y);
    assert!(!crate::finish_step(), "nothing running any more");
    run(30);
    crate::finish_step();
    assert!(!take_contacts().is_empty(), "it landed");
    // Moved by a script while a step runs: the script's pose stays, and the body follows it.
    step();
    place(o, 4.0, 3.0, 0.0);
    assert!(crate::finish_step());
    assert_eq!(pos(o), Vec3::new(4.0, 3.0, 0.0));
    step();
    crate::finish_step();
    assert!(
        (pos(o).x - 4.0).abs() < 0.01 && pos(o).y < 3.0,
        "{}",
        pos(o)
    );
    reset();
    assert!(
        !crate::physics_api::async_simulation(),
        "a new game steps in turn"
    );
}

// M11-TER-03
//
// `MeshCollider.setHeightfield`: a ball dropped on a heightfield rising along +x rests on the
// ground's height there (heights row by row along z, each row across x), and the heightfield saves
// and loads with the collider.
#[test]
fn a_heightfield_collider_holds_a_ball_at_the_grounds_height_and_saves() {
    use crate::MeshColliderRef;
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    platypus_kinds::clear();
    crate::register_kinds();
    // 4 x 2 cells over 8 x 4 m: height 0, 0.5, 1, 1.5, 2 across x (x from -4 to 4), the same
    // down z (a 14 degree slope).
    let ground = make("ground");
    let mc = MeshColliderRef::attach(ground);
    let heights: Vec<f64> = (0..3)
        .flat_map(|_| (0..5).map(|i| f64::from(i) * 0.5))
        .collect();
    mc.set_heightfield(&heights, 4.0, 2.0, 8.0, 4.0);
    let ball = make("ball");
    place(ball, 1.0, 2.0, 0.5);
    comp::rb_attach(ball, false);
    // A half-metre box: it sits on the slope (friction holds it) rather than rolling off.
    comp::col_attach(
        ball,
        ColShape::Box {
            size: V3 {
                x: 0.5,
                y: 0.5,
                z: 0.5,
            },
        },
    );
    run(240);
    // At x = 1 the ground is 1.25 m up; the box may slide a little, but it rests on the surface:
    // its centre is a quarter metre off the ground along the slope's normal.
    let p = pos(ball);
    let ground_y = (p.x + 4.0) * 0.25;
    assert!(p.x > -4.0 && p.x < 4.0, "still over it: {p}");
    assert!(
        (p.y - (ground_y + 0.25 * (1.0f32 + 0.0625).sqrt())).abs() < 0.06,
        "on the slope: {p} (ground {ground_y})"
    );
    // Saved and loaded with the collider.
    let kind = platypus_kinds::get("MeshCollider").unwrap();
    let saved = (kind.save)(mc.0.into());
    assert_eq!(saved["heightfield"]["columns"], json!(4));
    assert_eq!(
        saved["heightfield"]["heights"].as_array().unwrap().len(),
        15
    );
    let copy = (kind.create)(make("copy").to_raw()).unwrap();
    assert!((kind.load)(copy, &saved).is_empty());
    assert_eq!((kind.save)(copy)["heightfield"], saved["heightfield"]);
}

/// A U-shaped trough, 4 m wide, 2 m tall and 2 m deep, open at the top: its hollow is 2.4 m wide
/// and its floor 0.6 m thick, its base at y 0. A closed mesh: the U's outline extruded along z.
fn trough() -> ColShape {
    let outline = [
        (-2.0, 0.0),
        (2.0, 0.0),
        (2.0, 2.0),
        (1.2, 2.0),
        (1.2, 0.6),
        (-1.2, 0.6),
        (-1.2, 2.0),
        (-2.0, 2.0),
    ];
    let mut points = Vec::new();
    for z in [1.0, -1.0] {
        points.extend(outline.iter().map(|&(x, y)| point(x, y, z)));
    }
    // The faces: the U split into its floor and two posts, front then back (turned round).
    let front: [[usize; 3]; 6] = [
        [0, 1, 4],
        [0, 4, 5],
        [1, 2, 3],
        [1, 3, 4],
        [0, 5, 6],
        [0, 6, 7],
    ];
    let mut tris: Vec<[usize; 3]> = front.to_vec();
    tris.extend(front.iter().map(|t| [t[0] + 8, t[2] + 8, t[1] + 8]));
    for a in 0..8 {
        let b = (a + 1) % 8;
        tris.push([a, a + 8, b + 8]);
        tris.push([a, b + 8, b]);
    }
    ColShape::Mesh {
        points,
        indices: tris.iter().flatten().map(|&i| i as f64).collect(),
        convex: false,
        heightfield: None,
    }
}

// M11-PHY-01
//
// A concave mesh collider on a moving body is a convex decomposition, not a triangle mesh or a
// hull: a trough made static first and then given a Rigidbody (the body turned dynamic) rests on
// the floor, and a ball dropped into it settles on its floor, inside the hollow, not on a lid
// across the top.
#[test]
fn a_concave_mesh_on_a_moving_body_keeps_its_hollow() {
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    floor();
    let tub = make("trough");
    place(tub, 0.0, 0.6, 0.0);
    comp::col_attach(tub, trough());
    comp::rb_attach(tub, false);
    crate::RigidbodyRef(comp::find_rb(tub, false)).set_mass(50.0);
    run(60);
    let base = pos(tub).y;
    assert!(
        base > 0.3 && base < 0.8,
        "the trough stands on the floor: {base}"
    );
    let ball = make("ball");
    place(ball, 0.0, base + 4.0, 0.0);
    comp::rb_attach(ball, false);
    comp::col_attach(ball, ColShape::Sphere { radius: 0.3 });
    run(240);
    let rest = pos(ball).y - base;
    assert!(
        rest < 1.5,
        "the ball sits in the hollow (its floor at 0.6 m, the rim at 2 m): {rest}"
    );
    assert!(rest > 0.5, "not through the floor: {rest}");
}

// M11-PHY-02
//
// `Rigidbody.centerOfMass`: a tall box tipped 20 degrees falls over with its centre of mass in the
// middle, but rights itself with one set near its base; the property reads back what was set, and
// `resetCenterOfMass` returns it to the middle.
#[test]
fn a_low_center_of_mass_rights_a_tall_box_that_would_fall() {
    let tipped = |low: bool| {
        let mut scene = setup();
        let _scope = platypus_scene::api::enter(&mut scene);
        floor();
        let post = make("post");
        let tilt = Quat::from_rotation_z(20f32.to_radians());
        // Its lowest edge just on the floor (top at 0.5).
        platypus_scene::api::with_scene(|s| s.set_world(post, Vec3::new(0.0, 2.0, 0.0), tilt));
        let rb = crate::RigidbodyRef(comp::rb_attach(post, false));
        comp::col_attach(
            post,
            ColShape::Box {
                size: point(0.5, 3.0, 0.5),
            },
        );
        if low {
            rb.set_center_of_mass(point(0.0, -1.4, 0.0));
            let c = rb.center_of_mass();
            assert!(
                (c.y + 1.4).abs() < 1e-4 && c.x.abs() < 1e-4,
                "reads back {c:?}"
            );
        }
        run(300);
        let up = platypus_scene::api::with_scene(|s| s.world(post).rotation * Vec3::Y).unwrap();
        let c = rb.center_of_mass();
        rb.reset_center_of_mass();
        assert!(rb.center_of_mass().y.abs() < 1e-4, "back in the middle");
        (up.y, c)
    };
    let (fallen, _) = tipped(false);
    assert!(
        fallen < 0.5,
        "a tall box tipped past its edge falls: up.y {fallen}"
    );
    let (upright, c) = tipped(true);
    assert!(
        upright > 0.95,
        "a low centre of mass rights it: up.y {upright}"
    );
    assert!(
        (c.y + 1.4).abs() < 1e-3,
        "the centre stays where it was set: {c:?}"
    );
}

/// A car of `M11-VEH-01`'s build with a tall, heavy body (it leans in turns), driven at speed into
/// a hard left turn; the most it leaned (the sine of the roll) and the most its wheels slid.
fn hard_turn(bars: bool) -> (f32, f64, f64) {
    use crate::vehicle::VehicleRef;
    let mut scene = setup();
    let _scope = platypus_scene::api::enter(&mut scene);
    add_collider(0, "box", vec![400.0, 0.5, 400.0], None);
    let car = make("car");
    place(car, 0.0, 1.8, 0.0);
    let rb = comp::rb_attach(car, false);
    comp::col_attach(
        car,
        ColShape::Box {
            size: point(1.6, 1.4, 3.0),
        },
    );
    crate::RigidbodyRef(rb).set_mass(900.0);
    run(1);
    let v = VehicleRef::create(crate::RigidbodyRef(rb));
    for (x, z) in [(-0.8, -1.2), (0.8, -1.2), (-0.8, 1.2), (0.8, 1.2)] {
        v.add_wheel(point(x, -0.6, z), 0.35, 0.4, 20.0, 10.0);
    }
    if bars {
        assert!(v.add_anti_roll_bar(0.0, 1.0, 20000.0));
        assert!(v.add_anti_roll_bar(2.0, 3.0, 20000.0));
    }
    assert!(!v.add_anti_roll_bar(0.0, 9.0, 1.0), "no wheel 9");
    run(90);
    for i in 0..4 {
        v.set_engine(f64::from(i), 1500.0);
    }
    run(150);
    let straight = (0..4)
        .map(|i| v.wheel_side_slip(f64::from(i)))
        .fold(0.0, f64::max);
    v.set_steering(0.0, 30.0);
    v.set_steering(1.0, 30.0);
    let (mut roll, mut slip) = (0.0f32, 0.0f64);
    for _ in 0..90 {
        run(1);
        let right = platypus_scene::api::with_scene(|s| s.world(car).rotation * Vec3::X).unwrap();
        roll = roll.max(right.y.abs());
        for i in 0..4 {
            slip = slip.max(v.wheel_side_slip(f64::from(i)));
        }
    }
    (roll, slip, straight)
}

// M11-VEH-02
//
// Anti-roll bars and side slip: in a hard turn at speed a tall car leans less with a bar on each
// axle than without, and its tyres report sliding sideways, where driving straight they barely do.
#[test]
fn anti_roll_bars_keep_a_car_flatter_and_wheels_report_side_slip() {
    let (free, slip, straight) = hard_turn(false);
    let (barred, _, _) = hard_turn(true);
    assert!(straight < 0.3, "driving straight, no slide: {straight}");
    assert!(slip > 0.5, "sliding in the turn: {slip}");
    assert!(free > 0.02, "it leans in the turn: {free}");
    assert!(
        barred < free * 0.7,
        "the bars keep it flatter: {barred} against {free}"
    );
}
