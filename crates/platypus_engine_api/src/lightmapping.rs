// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Lightmapping` (Unity's name): baking the scene's static lighting into a grid of light
//! probes. Scripts set the box, spacing and quality and call `bake()`; the host takes the
//! request with [`take_request`], runs `platypus_bake` on a thread, reports progress with
//! [`set_status`] and lights surfaces from the result. Lights with `bakeMode = "baked"` are
//! part of the bake instead of drawn live; MeshRenderers with `contributeGi` block and bounce
//! light in it. Design: docs/baking.md.

use platypus_math::V3;
use std::cell::RefCell;
use ts_api::ts_api;

/// What to bake, as scripts set it.
#[derive(Clone, Debug, PartialEq)]
pub struct BakeSettings {
    pub min: V3,
    pub max: V3,
    /// Metres between probes.
    pub spacing: f64,
    /// Rays per cube face and probe.
    pub samples: u32,
    /// Times light may bounce.
    pub bounces: u32,
}

impl Default for BakeSettings {
    fn default() -> Self {
        Self {
            min: V3 {
                x: -10.0,
                y: -1.0,
                z: -10.0,
            },
            max: V3 {
                x: 10.0,
                y: 8.0,
                z: 10.0,
            },
            spacing: 1.0,
            samples: 64,
            bounces: 2,
        }
    }
}

/// What the host should do next.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Bake(BakeSettings),
    Clear,
}

/// How the bake stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    /// Nothing baked.
    #[default]
    Idle,
    /// Running, the share done (0 to 1).
    Running(f32),
    /// Baked: the lit scene uses it.
    Baked,
    /// The last bake failed, and why.
    Failed(String),
}

#[derive(Default)]
struct State {
    settings: BakeSettings,
    request: Option<Request>,
    status: Status,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The settings and request a script made, once (the host acts on it).
pub fn take_request() -> Option<Request> {
    STATE.with(|s| s.borrow_mut().request.take())
}

/// Reports how the bake stands (the host's, as it runs and when it ends).
pub fn set_status(status: Status) {
    STATE.with(|s| s.borrow_mut().status = status);
}

pub fn status() -> Status {
    STATE.with(|s| s.borrow().status.clone())
}

/// Back to defaults (a test, or a reload).
pub fn reset() {
    STATE.with(|s| *s.borrow_mut() = State::default());
}

fn change(f: impl FnOnce(&mut BakeSettings)) {
    STATE.with(|s| f(&mut s.borrow_mut().settings));
}

/// Baking static lighting into light probes: a grid over a box, each probe holding the light
/// reaching it from every side (direct light from baked lights, sky light and bounces off
/// the scene). Surfaces take their ambient light from it, so a baked scene costs one texture
/// read. Dynamic objects are lit by the same grid.
#[ts_api(namespace = "Lightmapping", values(Vector3 = V3 [x: f64, y: f64, z: f64]))]
pub mod lightmapping_api {
    use super::{Request, STATE, Status, change};
    use platypus_math::V3;

    /// The box the probes cover.
    pub fn set_bounds(min: V3, max: V3) {
        change(|s| {
            s.min = min;
            s.max = max;
        });
    }

    #[property]
    pub fn bounds_min() -> V3 {
        STATE.with(|s| s.borrow().settings.min)
    }

    #[property]
    pub fn bounds_max() -> V3 {
        STATE.with(|s| s.borrow().settings.max)
    }

    /// Metres between probes (finer is sharper and slower; at least 0.05).
    #[property]
    pub fn spacing() -> f64 {
        STATE.with(|s| s.borrow().settings.spacing)
    }

    pub fn set_spacing(metres: f64) {
        change(|s| {
            s.spacing = if metres.is_finite() {
                metres.max(0.05)
            } else {
                s.spacing
            }
        });
    }

    /// Rays per cube face and probe: more is smoother and slower (1 to 4096).
    #[property]
    pub fn samples() -> i32 {
        STATE.with(|s| s.borrow().settings.samples as i32)
    }

    pub fn set_samples(count: i32) {
        change(|s| s.samples = count.clamp(1, 4096) as u32);
    }

    /// How many times light may bounce (0 to 8; 0 is direct and sky light only).
    #[property]
    pub fn bounces() -> i32 {
        STATE.with(|s| s.borrow().settings.bounces as i32)
    }

    pub fn set_bounces(count: i32) {
        change(|s| s.bounces = count.clamp(0, 8) as u32);
    }

    /// Starts a bake with these settings, replacing any earlier one. Watch `isBaking`.
    pub fn bake() {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.request = Some(Request::Bake(s.settings.clone()));
        });
    }

    /// Throws the bake away: surfaces go back to the ambient colour or the sky.
    pub fn clear() {
        STATE.with(|s| s.borrow_mut().request = Some(Request::Clear));
    }

    #[property]
    pub fn is_baking() -> bool {
        STATE.with(|s| matches!(s.borrow().status, Status::Running(_)))
    }

    /// Whether a finished bake is lighting the scene.
    #[property]
    pub fn is_baked() -> bool {
        STATE.with(|s| s.borrow().status == Status::Baked)
    }

    /// How far a running bake has got, 0 to 1 (1 once done, 0 when idle).
    #[property]
    pub fn progress() -> f64 {
        STATE.with(|s| match s.borrow().status {
            Status::Running(p) => f64::from(p),
            Status::Baked => 1.0,
            _ => 0.0,
        })
    }

    /// Why the last bake failed (empty when it did not).
    #[property]
    pub fn error() -> String {
        STATE.with(|s| match &s.borrow().status {
            Status::Failed(why) => why.clone(),
            _ => String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // M7-BAKE-09
    #[test]
    fn scripts_ask_for_a_bake_and_the_host_reports_it() {
        reset();
        lightmapping_api::set_spacing(0.5);
        lightmapping_api::set_samples(10_000);
        lightmapping_api::set_bounces(-3);
        assert_eq!(lightmapping_api::samples(), 4096, "clamped");
        assert_eq!(lightmapping_api::bounces(), 0);
        lightmapping_api::set_spacing(f64::NAN);
        assert_eq!(lightmapping_api::spacing(), 0.5, "NaN ignored");
        assert_eq!(take_request(), None);
        lightmapping_api::bake();
        let Some(Request::Bake(s)) = take_request() else {
            panic!("no bake asked for");
        };
        assert_eq!((s.spacing, s.samples, s.bounces), (0.5, 4096, 0));
        assert_eq!(take_request(), None, "taken once");
        set_status(Status::Running(0.25));
        assert!(lightmapping_api::is_baking());
        assert_eq!(lightmapping_api::progress(), 0.25);
        set_status(Status::Baked);
        assert!(lightmapping_api::is_baked() && !lightmapping_api::is_baking());
        set_status(Status::Failed("too many probes".into()));
        assert_eq!(lightmapping_api::error(), "too many probes");
        lightmapping_api::clear();
        assert_eq!(take_request(), Some(Request::Clear));
        reset();
        assert_eq!(status(), Status::Idle);
    }
}
