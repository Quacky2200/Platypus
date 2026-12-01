// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `VertexAnimation`: a skinned model's clip baked into every vertex's position and normal at a
//! frame rate (`M11-VAT-*`), for crowds: a `MeshRenderer` of the model's mesh that plays it
//! (`vertexAnimation`, `vertexAnimationSpeed`, `vertexAnimationOffset`) animates in its vertex
//! shaders, with no bones, no `Animator` and nothing to do per frame.
//!
//! `VertexAnimation.bake(root, renderer, clip, fps)` asks for one; the host bakes it before the
//! next frame draws (it poses `root` with the clip frame by frame and skins `renderer`'s mesh on
//! the CPU: [`take_bakes`], then [`baked`]), and `isBaked` turns true.

use super::*;
use platypus_engine_api::animation::ClipRef;

numbered_handle!(
    /// A baked vertex animation by number (1-based: 0 is "none").
    VertexAnimationRef
);

/// What a bake was asked for and how it went.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexAnimationInfo {
    pub root: ObjectId,
    pub renderer: SkinnedMeshRendererRef,
    pub clip: ClipRef,
    pub fps: f64,
    /// Set by the host: frames baked (0 until it is).
    pub frames: u32,
    /// Why the host could not bake it ("" when it could or hasn't tried).
    pub error: String,
}

#[derive(Default)]
struct State {
    bakes: Vec<VertexAnimationInfo>,
    waiting: Vec<VertexAnimationRef>,
}

thread_local! {
    static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every bake (a new game, or a test).
pub fn reset_vertex_animations() {
    st(|s| *s = State::default());
}

/// The bakes asked for since the last call, for the host to make.
pub fn take_bakes() -> Vec<(VertexAnimationRef, VertexAnimationInfo)> {
    st(|s| {
        let waiting = std::mem::take(&mut s.waiting);
        waiting
            .into_iter()
            .filter_map(|r| Some((r, s.bakes.get((r.0 as usize).checked_sub(1)?)?.clone())))
            .collect()
    })
}

/// The host made bake `r` with `frames` frames, or could not (`error`).
pub fn baked(r: VertexAnimationRef, frames: u32, error: &str) {
    st(|s| {
        if let Some(b) = s.bakes.get_mut((r.0 as usize).wrapping_sub(1)) {
            b.frames = frames;
            b.error = error.to_owned();
        }
    });
}

fn read<R>(r: VertexAnimationRef, f: impl FnOnce(&VertexAnimationInfo) -> R) -> Option<R> {
    st(|s| s.bakes.get((r.0 as usize).wrapping_sub(1)).map(f))
}

#[ts_api(
    namespace = "VertexAnimation",
    handles(VertexAnimation = VertexAnimationRef, GameObject = ObjectId,
        SkinnedMeshRenderer = SkinnedMeshRendererRef, AnimationClip = ClipRef)
)]
pub mod vertex_animation_api {
    use super::*;

    impl VertexAnimationRef {
        /// Bakes `clip` played on `root` (the model's top object, which the clip animates) into
        /// every vertex of `renderer`'s mesh, `fps` frames a second, relative to `root`: a
        /// `MeshRenderer` of that mesh which plays it then moves as the model did. The host bakes
        /// it before the next frame draws (`isBaked`); `root`'s pose is left at the clip's end.
        #[optional(fps = 30.0)]
        pub fn bake(
            root: ObjectId,
            renderer: SkinnedMeshRendererRef,
            clip: ClipRef,
            fps: f64,
        ) -> VertexAnimationRef {
            st(|s| {
                s.bakes.push(VertexAnimationInfo {
                    root,
                    renderer,
                    clip,
                    fps: if fps.is_finite() && fps > 0.0 {
                        fps
                    } else {
                        30.0
                    },
                    frames: 0,
                    error: String::new(),
                });
                let r = VertexAnimationRef(s.bakes.len() as u32);
                s.waiting.push(r);
                r
            })
        }

        /// Whether the host has baked it.
        #[property]
        pub fn is_baked(self) -> bool {
            read(self, |b| b.frames > 0).unwrap_or(false)
        }

        /// How many frames it holds (0 until baked).
        #[property]
        pub fn frame_count(self) -> f64 {
            read(self, |b| f64::from(b.frames)).unwrap_or(0.0)
        }

        /// Frames a second.
        #[property]
        pub fn fps(self) -> f64 {
            read(self, |b| b.fps).unwrap_or(0.0)
        }

        /// Seconds it lasts before it loops (0 until baked).
        #[property]
        pub fn length(self) -> f64 {
            read(self, |b| f64::from(b.frames) / b.fps).unwrap_or(0.0)
        }

        /// Why it could not be baked ("" when it was, or isn't yet).
        #[property]
        pub fn error(self) -> String {
            read(self, |b| b.error.clone()).unwrap_or_default()
        }
    }
}
