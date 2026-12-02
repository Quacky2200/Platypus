// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Water` (`M11-WAT-*`): a sheet of moving water. It is TypeScript (`water_facade.ts`, compiled
//! with a game that uses it): a grid mesh, a `MeshRenderer` and a `Material` drawn with the
//! engine's own shader `builtin:water` (`platypus_render`'s `world/builtin/water.wgsl`), whose
//! Gerstner waves `heightAt` sums again on the script's side so things can float.

use ts_api::ts_api;

/// The facade's anchor (it calls no natives).
#[ts_api(namespace = "WaterCore", facade = "water_facade.ts")]
pub mod water_core_api {
    /// The facade's version.
    #[hidden]
    pub fn version() -> f64 {
        1.0
    }
}
