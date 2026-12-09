// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Raycast vehicles (`M11-VEH-*`): rapier's `DynamicRayCastVehicleController` over a dynamic
//! body. Each wheel is a ray down from where it joins the chassis, held up by a spring; wheels push
//! the chassis with their engine force, slow it with their brake and turn by their steering angle.
//! The chassis's forward is the engine's (-z), so a positive engine force drives it forward.

use rapier3d::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d::prelude::*;

use crate::{Physics, ScriptId};

/// A wheel as the frame left it, for scripts (drawing the wheels, skid sounds).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelState {
    pub grounded: bool,
    /// Where the wheel's centre is, world space.
    pub center: [f32; 3],
    /// How far it has turned about its axle, radians.
    pub spin: f32,
    /// How far the spring is out, metres.
    pub suspension: f32,
    /// How fast the tyre slides sideways over the ground, metres a second (0 off the ground): the
    /// chassis's velocity at the contact along the axle. Skid sounds and marks start past a few.
    pub side_slip: f32,
}

/// An anti-roll bar: two wheels (one axle's) whose springs it ties together.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AntiRoll {
    pub left: usize,
    pub right: usize,
    /// Newtons per metre of difference between the two springs.
    pub stiffness: f32,
}

pub(crate) struct Vehicle {
    pub body: ScriptId,
    pub controller: DynamicRayCastVehicleController,
    pub anti_roll: Vec<AntiRoll>,
}

/// The settings of one wheel.
#[derive(Clone, Copy, Debug)]
pub struct WheelSpec {
    /// Where it joins the chassis, in the chassis's space.
    pub at: [f32; 3],
    pub radius: f32,
    /// The spring's length at rest.
    pub rest: f32,
    pub stiffness: f32,
    /// Grip: how much sideways and forward force the tyre takes before it slides.
    pub friction: f32,
}

impl Physics {
    /// Makes body `body` (dynamic) a vehicle with id `id` (no wheels yet).
    pub fn add_vehicle(&mut self, id: ScriptId, body: ScriptId) -> Result<(), String> {
        let handle = *self
            .bodies
            .get(&body)
            .ok_or_else(|| format!("vehicle {id}: no body {body}"))?;
        let mut controller = DynamicRayCastVehicleController::new(handle);
        // Rapier's forward is +x by default; the engine's is along z.
        controller.index_forward_axis = 2;
        self.vehicles.insert(
            id,
            Vehicle {
                body,
                controller,
                anti_roll: Vec::new(),
            },
        );
        Ok(())
    }

    /// Ties wheels `left` and `right` (one axle) with an anti-roll bar of `stiffness` newtons per
    /// metre: when one spring is further out than the other (the body leaning in a turn), it pushes
    /// that wheel's side down and the other's up, keeping the body level. False for a wheel it
    /// hasn't.
    pub fn add_anti_roll_bar(
        &mut self,
        id: ScriptId,
        left: usize,
        right: usize,
        stiffness: f32,
    ) -> bool {
        let Some(v) = self.vehicles.get_mut(&id) else {
            return false;
        };
        let count = v.controller.wheels().len();
        if left >= count || right >= count || left == right {
            return false;
        }
        v.anti_roll.push(AntiRoll {
            left,
            right,
            stiffness: stiffness.max(0.0),
        });
        true
    }

    pub fn remove_vehicle(&mut self, id: ScriptId) -> bool {
        self.vehicles.remove(&id).is_some()
    }

    /// Adds a wheel; its index.
    pub fn add_wheel(&mut self, id: ScriptId, w: WheelSpec) -> Result<usize, String> {
        let v = self
            .vehicles
            .get_mut(&id)
            .ok_or_else(|| format!("no vehicle {id}"))?;
        let tuning = WheelTuning {
            suspension_stiffness: w.stiffness,
            friction_slip: w.friction,
            ..WheelTuning::default()
        };
        v.controller.add_wheel(
            Vector::new(w.at[0], w.at[1], w.at[2]),
            -Vector::Y,
            -Vector::X,
            w.rest,
            w.radius,
            &tuning,
        );
        Ok(v.controller.wheels().len() - 1)
    }

    fn wheel_mut(&mut self, id: ScriptId, wheel: usize) -> Option<&mut rapier3d::control::Wheel> {
        self.vehicles
            .get_mut(&id)
            .and_then(|v| v.controller.wheels_mut().get_mut(wheel))
    }

    /// A wheel's engine force in newtons (positive drives forward).
    pub fn set_wheel_engine(&mut self, id: ScriptId, wheel: usize, force: f32) -> bool {
        // Forward is -z; rapier pushes along +z.
        self.wheel_mut(id, wheel)
            .map(|w| w.engine_force = -force)
            .is_some()
    }

    pub fn set_wheel_brake(&mut self, id: ScriptId, wheel: usize, force: f32) -> bool {
        self.wheel_mut(id, wheel)
            .map(|w| w.brake = force.max(0.0))
            .is_some()
    }

    /// A wheel's steering angle in radians (positive turns left).
    pub fn set_wheel_steering(&mut self, id: ScriptId, wheel: usize, radians: f32) -> bool {
        self.wheel_mut(id, wheel)
            .map(|w| w.steering = radians)
            .is_some()
    }

    /// The wheels as the last step left them.
    pub fn wheels(&self, id: ScriptId) -> Vec<WheelState> {
        let Some(v) = self.vehicles.get(&id) else {
            return Vec::new();
        };
        let body = self
            .bodies
            .get(&v.body)
            .and_then(|h| self.world.bodies.get(*h));
        v.controller
            .wheels()
            .iter()
            .map(|w| {
                let center = w.center();
                let info = w.raycast_info();
                let side_slip = match body {
                    Some(b) if info.is_in_contact => b
                        .velocity_at_point(info.contact_point_ws)
                        .dot(w.axle().normalize_or_zero())
                        .abs(),
                    _ => 0.0,
                };
                WheelState {
                    grounded: info.is_in_contact,
                    center: [center.x, center.y, center.z],
                    spin: w.rotation,
                    suspension: info.suspension_length,
                    side_slip,
                }
            })
            .collect()
    }

    /// How fast the vehicle goes, metres a second.
    pub fn vehicle_speed(&self, id: ScriptId) -> f32 {
        // Along the chassis's forward (-z): negative while backing up (rapier's own speed is
        // signed against +z).
        let Some(body) = self
            .vehicles
            .get(&id)
            .and_then(|v| self.bodies.get(&v.body))
            .and_then(|h| self.world.bodies.get(*h))
        else {
            return 0.0;
        };
        let forward = body.rotation() * -Vector::Z;
        body.linvel().dot(forward)
    }

    /// Runs every vehicle's wheels for the coming step (before the world steps).
    pub(crate) fn step_vehicles(&mut self) {
        if self.vehicles.is_empty() {
            return;
        }
        let dt = self.world.integration_parameters.dt;
        let world = &mut self.world;
        for v in self.vehicles.values_mut() {
            let Some(&chassis) = self.bodies.get(&v.body) else {
                continue;
            };
            // A parked car falls asleep, and rapier's wheels push a sleeping chassis without waking
            // it: its speed would pile up while it stood still. Driving or steering wakes it.
            let driven = v
                .controller
                .wheels()
                .iter()
                .any(|w| w.engine_force != 0.0 || w.steering != 0.0);
            if driven && let Some(body) = world.bodies.get_mut(chassis) {
                body.wake_up(true);
            }
            // The wheels' rays see everything but the chassis itself.
            let filter = QueryFilter::default().exclude_rigid_body(chassis);
            let queries = world.broad_phase.as_query_pipeline_mut(
                world.narrow_phase.query_dispatcher(),
                &mut world.bodies,
                &mut world.colliders,
                filter,
            );
            v.controller.update_vehicle(dt, queries);
            if !v.anti_roll.is_empty()
                && let Some(body) = world.bodies.get_mut(chassis)
            {
                anti_roll(v, body, dt);
            }
        }
    }
}

/// The anti-roll bars' pushes for this step: the wheel whose spring is further out is pushed down,
/// the other up, by the difference times the bar's stiffness (the Unity wiki's anti-roll bar).
fn anti_roll(v: &Vehicle, body: &mut RigidBody, dt: f32) {
    let wheels = v.controller.wheels();
    let up = body.rotation() * Vector::Y;
    for bar in &v.anti_roll {
        let (l, r) = (&wheels[bar.left], &wheels[bar.right]);
        let (li, ri) = (l.raycast_info(), r.raycast_info());
        let force = (li.suspension_length - ri.suspension_length) * bar.stiffness;
        if li.is_in_contact {
            body.apply_impulse_at_point(-up * force * dt, li.hard_point_ws, true);
        }
        if ri.is_in_contact {
            body.apply_impulse_at_point(up * force * dt, ri.hard_point_ws, true);
        }
    }
}
