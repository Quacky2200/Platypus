// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Vehicle` (`M11-VEH-*`): a car on raycast wheels over a `Rigidbody` (rapier's raycast vehicle).
//! `Vehicle.create(body)` makes one; `addWheel(at, radius)` hangs a wheel where it joins the chassis
//! (the body's local space); each frame the game sets wheels' `engine`, `brake` and `steering`, and
//! reads `wheelPosition` / `wheelSpin` to place their meshes. Forward is the engine's (-z).

use std::cell::Cell;

use platypus_math::V3;
use platypus_physics::vehicles::WheelSpec;
use ts_api::{Handle, ts_api};

use crate::*;

/// A vehicle by number (1-based: 0 is "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VehicleRef(pub u32);

impl Handle for VehicleRef {
    fn to_raw(self) -> u64 {
        u64::from(self.0)
    }
    fn from_raw(raw: u64) -> Self {
        VehicleRef(raw as u32)
    }
}

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
}

fn wheel(v: VehicleRef, i: f64) -> Option<platypus_physics::vehicles::WheelState> {
    st(|s| s.physics.wheels(v.0).get(i as usize).copied())
}

fn v3_of(p: [f32; 3]) -> V3 {
    V3 {
        x: f64::from(p[0]),
        y: f64::from(p[1]),
        z: f64::from(p[2]),
    }
}

/// Cars on raycast wheels: `const car = Vehicle.create(body)`, `car.addWheel(new Vector3(0.8, -0.3, -1.2), 0.35)`,
/// then `car.setEngine(i, force)` each frame. See docs/physics-and-audio.md, "Vehicles".
#[ts_api(
    namespace = "Vehicle",
    handles(Vehicle = VehicleRef, Rigidbody = RigidbodyRef),
    values(Vector3 = V3 [x: f64, y: f64, z: f64])
)]
pub mod vehicle_api {
    use super::*;

    impl VehicleRef {
        /// Makes a vehicle of a dynamic `Rigidbody` (its chassis; no wheels yet). None when the
        /// body isn't made yet.
        pub fn create(body: RigidbodyRef) -> VehicleRef {
            let id = comp::rb_body(body.0);
            if id == 0 {
                return VehicleRef(0);
            }
            let v = NEXT.with(|n| {
                let v = n.get();
                n.set(v + 1);
                v
            });
            match st(|s| s.physics.add_vehicle(v, id)) {
                Ok(()) => VehicleRef(v),
                Err(e) => {
                    eprintln!("Vehicle.create: {e}");
                    VehicleRef(0)
                }
            }
        }

        /// Hangs a wheel where it joins the chassis (`at`, the body's local space): `radius`
        /// metres, a spring `suspension` metres long at rest, `stiffness` (about 20 for a car)
        /// and `grip` (how hard the tyre holds before sliding, about 10). Its index.
        #[optional(suspension = 0.3, stiffness = 20, grip = 10)]
        pub fn add_wheel(
            self,
            at: V3,
            radius: f64,
            suspension: f64,
            stiffness: f64,
            grip: f64,
        ) -> f64 {
            let spec = WheelSpec {
                at: [at.x as f32, at.y as f32, at.z as f32],
                radius: radius as f32,
                rest: suspension as f32,
                stiffness: stiffness as f32,
                friction: grip as f32,
            };
            st(|s| s.physics.add_wheel(self.0, spec)).map_or(-1.0, |i| i as f64)
        }

        /// A wheel's engine force in newtons (positive drives forward, negative backs up).
        pub fn set_engine(self, wheel: f64, force: f64) {
            st(|s| {
                s.physics
                    .set_wheel_engine(self.0, wheel as usize, force as f32)
            });
        }

        /// A wheel's brake force (0: off).
        pub fn set_brake(self, wheel: f64, force: f64) {
            st(|s| {
                s.physics
                    .set_wheel_brake(self.0, wheel as usize, force as f32)
            });
        }

        /// A wheel's steering angle in degrees (positive turns left).
        pub fn set_steering(self, wheel: f64, degrees: f64) {
            st(|s| {
                s.physics
                    .set_wheel_steering(self.0, wheel as usize, degrees.to_radians() as f32)
            });
        }

        /// Whether a wheel touches the ground.
        pub fn wheel_grounded(self, wheel: f64) -> bool {
            super::wheel(self, wheel).is_some_and(|w| w.grounded)
        }

        /// Where a wheel's centre is (world), for its mesh.
        pub fn wheel_position(self, wheel: f64) -> V3 {
            super::wheel(self, wheel).map_or(V3::ZERO, |w| v3_of(w.center))
        }

        /// How fast a wheel's tyre slides sideways over the ground, metres a second (0 off the
        /// ground): past a few, play a skid sound or leave marks.
        pub fn wheel_side_slip(self, wheel: f64) -> f64 {
            super::wheel(self, wheel).map_or(0.0, |w| f64::from(w.side_slip))
        }

        /// Ties wheels `left` and `right` (one axle) with an anti-roll bar of `stiffness` newtons
        /// per metre (a few thousand for a car): when the body leans in a turn it pushes the
        /// outside down and the inside up, so it rolls less. False for a wheel it hasn't.
        pub fn add_anti_roll_bar(self, left: f64, right: f64, stiffness: f64) -> bool {
            st(|s| {
                s.physics
                    .add_anti_roll_bar(self.0, left as usize, right as usize, stiffness as f32)
            })
        }

        /// How far a wheel has turned about its axle, in degrees (for its mesh's spin).
        pub fn wheel_spin(self, wheel: f64) -> f64 {
            super::wheel(self, wheel).map_or(0.0, |w| f64::from(w.spin).to_degrees())
        }

        /// How many wheels it has.
        #[property]
        pub fn wheel_count(self) -> f64 {
            st(|s| s.physics.wheels(self.0).len() as f64)
        }

        /// How fast it goes, metres a second.
        #[property]
        pub fn speed(self) -> f64 {
            st(|s| f64::from(s.physics.vehicle_speed(self.0)))
        }

        /// Takes the wheels off (the body stays).
        pub fn destroy(self) {
            st(|s| s.physics.remove_vehicle(self.0));
        }
    }
}
