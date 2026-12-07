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
//!
//! A bake kept in a file (`M11-VAT-03`): `bakeCached(file, ..)` loads the game's `.vat` file when
//! it has one and else bakes and writes it there (so a game run once in its folder ships the
//! file and never poses at start); `load(file)` only loads. Such bakes save in scene files as their
//! file (the `VertexAnimation` asset kind), so a `MeshRenderer`'s `vertexAnimation` survives a
//! save and load.

use super::*;
use platypus_engine_api::animation::ClipRef;
use serde_json::{Value, json};

numbered_handle!(
    /// A baked vertex animation by number (1-based: 0 is "none").
    VertexAnimationRef
);

/// What to pose and skin for a bake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BakeSource {
    pub root: ObjectId,
    pub renderer: SkinnedMeshRendererRef,
    pub clip: ClipRef,
}

/// What a bake was asked for and how it went.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexAnimationInfo {
    /// What it bakes; `None`: it is only loaded from `src`.
    pub source: Option<BakeSource>,
    /// The `.vat` file it is kept in ("" for none): loaded when there, else written once baked.
    pub src: String,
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

/// The host made bake `r` with `frames` frames at `fps` (a loaded file's own rate), or could not
/// (`error`).
pub fn baked(r: VertexAnimationRef, frames: u32, fps: f64, error: &str) {
    st(|s| {
        if let Some(b) = s.bakes.get_mut((r.0 as usize).wrapping_sub(1)) {
            b.frames = frames;
            if fps > 0.0 {
                b.fps = fps;
            }
            b.error = error.to_owned();
        }
    });
}

fn read<R>(r: VertexAnimationRef, f: impl FnOnce(&VertexAnimationInfo) -> R) -> Option<R> {
    st(|s| s.bakes.get((r.0 as usize).wrapping_sub(1)).map(f))
}

fn ask(info: VertexAnimationInfo) -> VertexAnimationRef {
    st(|s| {
        s.bakes.push(info);
        let r = VertexAnimationRef(s.bakes.len() as u32);
        s.waiting.push(r);
        r
    })
}

fn rate(fps: f64) -> f64 {
    if fps.is_finite() && fps > 0.0 {
        fps
    } else {
        30.0
    }
}

/// Bakes kept in files save in scene files as `{"type":"VertexAnimation","src":..}` (one entry
/// per file, however many renderers play it) and load from it; others can't be saved.
pub(crate) fn vertex_animation_kind() -> platypus_kinds::AssetKind {
    platypus_kinds::AssetKind {
        name: "VertexAnimation".into(),
        also: Vec::new(),
        shared: true,
        create: Box::new(|def| {
            let src = def.get("src").and_then(Value::as_str).unwrap_or_default();
            if src.is_empty() {
                return Err("a VertexAnimation needs its src".into());
            }
            Ok(u64::from(VertexAnimationRef::load(src.to_owned()).0))
        }),
        describe: Box::new(|h| {
            read(VertexAnimationRef(h as u32), |b| b.src.clone())
                .filter(|src| !src.is_empty())
                .map(|src| json!({ "type": "VertexAnimation", "src": src }))
        }),
    }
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
            ask(VertexAnimationInfo {
                source: Some(BakeSource {
                    root,
                    renderer,
                    clip,
                }),
                src: String::new(),
                fps: rate(fps),
                frames: 0,
                error: String::new(),
            })
        }

        /// As `bake`, kept in `file` (a game asset path, `assets/walk.vat`): loaded from it when
        /// the game has it, else baked and written there, so a game run once in its folder ships
        /// the bake and never poses at start. Saved in scene files by its file.
        #[optional(fps = 30.0)]
        pub fn bake_cached(
            file: String,
            root: ObjectId,
            renderer: SkinnedMeshRendererRef,
            clip: ClipRef,
            fps: f64,
        ) -> VertexAnimationRef {
            ask(VertexAnimationInfo {
                source: Some(BakeSource {
                    root,
                    renderer,
                    clip,
                }),
                src: file,
                fps: rate(fps),
                frames: 0,
                error: String::new(),
            })
        }

        /// A bake from a `.vat` file (`bakeCached` writes them), read before the next frame draws
        /// (`isBaked`, or `error` when it can't be). A renderer playing it needs the mesh it was
        /// baked from.
        pub fn load(file: String) -> VertexAnimationRef {
            ask(VertexAnimationInfo {
                source: None,
                src: file,
                fps: 0.0,
                frames: 0,
                error: String::new(),
            })
        }

        /// The file it is kept in ("" for none).
        #[property]
        pub fn src(self) -> String {
            read(self, |b| b.src.clone()).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    // M11-VAT-03
    #[test]
    fn a_bake_kept_in_a_file_saves_as_its_file_and_loads_from_it() {
        reset_vertex_animations();
        let kind = vertex_animation_kind();
        let root = ObjectId {
            index: 1,
            generation: 0,
        };
        let (renderer, clip) = (SkinnedMeshRendererRef(1), ClipRef(1));
        let plain = VertexAnimationRef::bake(root, renderer, clip, 30.0);
        let kept =
            VertexAnimationRef::bake_cached("assets/walk.vat".into(), root, renderer, clip, 24.0);
        assert_eq!(
            (kind.describe)(u64::from(plain.0)),
            None,
            "nothing to save it by"
        );
        let def = (kind.describe)(u64::from(kept.0)).expect("its file");
        assert_eq!(
            def,
            json!({ "type": "VertexAnimation", "src": "assets/walk.vat" })
        );
        let loaded = VertexAnimationRef((kind.create)(&def).unwrap() as u32);
        assert_eq!(loaded.src(), "assets/walk.vat");
        let asked = take_bakes();
        assert_eq!(asked.len(), 3);
        assert_eq!(asked[2].1.source, None, "a load poses nothing");
        // The host read the file: its own frame rate wins.
        baked(loaded, 48, 24.0, "");
        assert!(loaded.is_baked());
        assert_eq!(loaded.length(), 2.0);
    }
}
