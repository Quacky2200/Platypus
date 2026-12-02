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
}

pub(crate) struct Vehicle {
    pub body: ScriptId,
    pub controller: DynamicRayCastVehicleController,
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
        self.vehicles.insert(id, Vehicle { body, controller });
        Ok(())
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
        v.controller
            .wheels()
            .iter()
            .map(|w| {
                let center = w.center();
                WheelState {
                    grounded: w.raycast_info().is_in_contact,
                    center: [center.x, center.y, center.z],
                    spin: w.rotation,
                    suspension: w.raycast_info().suspension_length,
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
            // The wheels' rays see everything but the chassis itself.
            let filter = QueryFilter::default().exclude_rigid_body(chassis);
            let queries = world.broad_phase.as_query_pipeline_mut(
                world.narrow_phase.query_dispatcher(),
                &mut world.bodies,
                &mut world.colliders,
                filter,
            );
            v.controller.update_vehicle(dt, queries);
        }
    }
}
