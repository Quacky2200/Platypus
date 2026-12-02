// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Tween` (`M11-TWN-*`): things eased from where they are to where they should be, as DOTween
//! does. `Tween.move(go, to, 0.5)` slides an object, `rotate`, `scale` and their local forms turn
//! and grow it, `Tween.value(from, to, seconds, v => ..)` eases any number. A tween starts from the
//! value it finds when its delay ends, eases with one of the usual curves, can loop (restart or
//! back and forth) and calls `onComplete` when it ends. Tweens run once a frame as the frame starts
//! ([`update`], after the input actions), on scaled time unless `unscaled()`; one whose object is
//! destroyed ends quietly.

use std::cell::RefCell;

use platypus_math::{Q, V3};
use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::callback::Callback;
use ts_api::{Handle, ts_api};

/// The easing curves (Robert Penner's, as DOTween and CSS name them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    InCubic,
    OutCubic,
    InOutCubic,
    InSine,
    OutSine,
    InOutSine,
    InExpo,
    OutExpo,
    InOutExpo,
    InBack,
    OutBack,
    InOutBack,
    OutElastic,
    OutBounce,
}

/// The eased share (0 at the start, 1 at the end; `Back` and `Elastic` overshoot) at `t`, 0 to 1.
pub fn eased(ease: Ease, t: f64) -> f64 {
    use std::f64::consts::PI;
    let t = t.clamp(0.0, 1.0);
    let out_bounce = |t: f64| {
        let (n, d) = (7.5625, 2.75);
        if t < 1.0 / d {
            n * t * t
        } else if t < 2.0 / d {
            let t = t - 1.5 / d;
            n * t * t + 0.75
        } else if t < 2.5 / d {
            let t = t - 2.25 / d;
            n * t * t + 0.9375
        } else {
            let t = t - 2.625 / d;
            n * t * t + 0.984375
        }
    };
    let (c1, c2) = (1.70158, 1.70158 * 1.525);
    match ease {
        Ease::Linear => t,
        Ease::InQuad => t * t,
        Ease::OutQuad => 1.0 - (1.0 - t) * (1.0 - t),
        Ease::InOutQuad => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
            }
        }
        Ease::InCubic => t * t * t,
        Ease::OutCubic => 1.0 - (1.0 - t).powi(3),
        Ease::InOutCubic => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            }
        }
        Ease::InSine => 1.0 - (t * PI / 2.0).cos(),
        Ease::OutSine => (t * PI / 2.0).sin(),
        Ease::InOutSine => -((PI * t).cos() - 1.0) / 2.0,
        Ease::InExpo => {
            if t == 0.0 {
                0.0
            } else {
                2f64.powf(10.0 * t - 10.0)
            }
        }
        Ease::OutExpo => {
            if t == 1.0 {
                1.0
            } else {
                1.0 - 2f64.powf(-10.0 * t)
            }
        }
        Ease::InOutExpo => {
            if t == 0.0 || t == 1.0 {
                t
            } else if t < 0.5 {
                2f64.powf(20.0 * t - 10.0) / 2.0
            } else {
                (2.0 - 2f64.powf(-20.0 * t + 10.0)) / 2.0
            }
        }
        Ease::InBack => (c1 + 1.0) * t * t * t - c1 * t * t,
        Ease::OutBack => 1.0 + (c1 + 1.0) * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2),
        Ease::InOutBack => {
            if t < 0.5 {
                (2.0 * t).powi(2) * ((c2 + 1.0) * 2.0 * t - c2) / 2.0
            } else {
                ((2.0 * t - 2.0).powi(2) * ((c2 + 1.0) * (t * 2.0 - 2.0) + c2) + 2.0) / 2.0
            }
        }
        Ease::OutElastic => {
            if t == 0.0 || t == 1.0 {
                t
            } else {
                2f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * (2.0 * PI / 3.0)).sin() + 1.0
            }
        }
        Ease::OutBounce => out_bounce(t),
    }
}

/// How a looping tween repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopKind {
    /// From the start again.
    Restart,
    /// Back the way it came, then forward again.
    Yoyo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prop {
    Position,
    LocalPosition,
    LocalScale,
    Rotation,
    LocalRotation,
    Value,
}

/// A tween by number (1-based: 0 is "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TweenRef(pub u32);

impl Handle for TweenRef {
    fn to_raw(self) -> u64 {
        u64::from(self.0)
    }
    fn from_raw(raw: u64) -> Self {
        TweenRef(raw as u32)
    }
}

struct TweenData {
    object: Option<ObjectId>,
    prop: Prop,
    /// Where it starts: taken when its delay ends (a value tween's is given).
    from: Option<[f64; 4]>,
    to: [f64; 4],
    duration: f64,
    delay: f64,
    elapsed: f64,
    ease: Ease,
    /// Times it plays (-1: for ever).
    loops: i32,
    loop_kind: LoopKind,
    playing: bool,
    unscaled: bool,
    on_update: Option<Callback<(f64,)>>,
    on_complete: Option<Callback<()>>,
}

#[derive(Default)]
struct State {
    tweens: Vec<Option<TweenData>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every tween (a new run).
pub fn reset() {
    st(|s| s.tweens.clear());
}

fn with<R>(t: TweenRef, f: impl FnOnce(&mut TweenData) -> R) -> Option<R> {
    st(|s| {
        s.tweens
            .get_mut((t.0 as usize).checked_sub(1)?)?
            .as_mut()
            .map(f)
    })
}

fn add(d: TweenData) -> TweenRef {
    st(|s| {
        let slot = s.tweens.iter().position(Option::is_none);
        match slot {
            Some(i) => {
                s.tweens[i] = Some(d);
                TweenRef(i as u32 + 1)
            }
            None => {
                s.tweens.push(Some(d));
                TweenRef(s.tweens.len() as u32)
            }
        }
    })
}

fn object_tween(
    object: ObjectId,
    prop: Prop,
    to: [f64; 4],
    seconds: f64,
    ease: Option<Ease>,
) -> TweenRef {
    add(TweenData {
        object: Some(object),
        prop,
        from: None,
        to,
        duration: seconds.max(0.0),
        delay: 0.0,
        elapsed: 0.0,
        ease: ease.unwrap_or(Ease::OutQuad),
        loops: 1,
        loop_kind: LoopKind::Restart,
        playing: true,
        unscaled: false,
        on_update: None,
        on_complete: None,
    })
}

fn v4(v: V3) -> [f64; 4] {
    [v.x, v.y, v.z, 0.0]
}

fn q4(q: Q) -> [f64; 4] {
    [q.x, q.y, q.z, q.w]
}

fn read(object: ObjectId, prop: Prop) -> [f64; 4] {
    match prop {
        Prop::Position => v4(scene::position(object)),
        Prop::LocalPosition => v4(scene::local_position(object)),
        Prop::LocalScale => v4(scene::local_scale(object)),
        Prop::Rotation => q4(scene::rotation(object)),
        Prop::LocalRotation => q4(scene::local_rotation(object)),
        Prop::Value => [0.0; 4],
    }
}

fn write(object: ObjectId, prop: Prop, from: [f64; 4], to: [f64; 4], k: f64) {
    let lerp = |i: usize| from[i] + (to[i] - from[i]) * k;
    let v = V3 {
        x: lerp(0),
        y: lerp(1),
        z: lerp(2),
    };
    let q = || {
        let a = Q {
            x: from[0],
            y: from[1],
            z: from[2],
            w: from[3],
        };
        let b = Q {
            x: to[0],
            y: to[1],
            z: to[2],
            w: to[3],
        };
        // `slerp` clamps to 0..1: overshooting curves stop at the target for rotations.
        a.slerp(b, k)
    };
    match prop {
        Prop::Position => scene::set_position(object, v),
        Prop::LocalPosition => scene::set_local_position(object, v),
        Prop::LocalScale => scene::set_local_scale(object, v),
        Prop::Rotation => scene::set_rotation(object, q()),
        Prop::LocalRotation => scene::set_local_rotation(object, q()),
        Prop::Value => {}
    }
}

/// Where a tween is at `elapsed` seconds past its delay: the eased share, and whether it has
/// finished.
fn position(d: &TweenData, elapsed: f64) -> (f64, bool) {
    if d.duration <= 0.0 {
        return (eased(d.ease, 1.0), true);
    }
    let t = elapsed / d.duration;
    let cycle = t.floor();
    if d.loops >= 0 && cycle >= f64::from(d.loops.max(1)) {
        // The end of the last loop: a yoyo with an even count ends back at the start.
        let back = d.loop_kind == LoopKind::Yoyo && d.loops.max(1) % 2 == 0;
        return (eased(d.ease, if back { 0.0 } else { 1.0 }), true);
    }
    let mut local = t - cycle;
    if d.loop_kind == LoopKind::Yoyo && (cycle as i64) % 2 == 1 {
        local = 1.0 - local;
    }
    (eased(d.ease, local), false)
}

/// Moves every tween on: `dt` scaled seconds, `unscaled_dt` real ones. The host calls it once a
/// frame (`time::advance`).
pub fn update(dt: f64, unscaled_dt: f64) {
    let mut calls: Vec<(Option<Callback<(f64,)>>, f64)> = Vec::new();
    let mut done: Vec<Callback<()>> = Vec::new();
    let count = st(|s| s.tweens.len());
    for i in 0..count {
        let step = st(|s| {
            let slot = &mut s.tweens[i];
            let d = slot.as_mut()?;
            if !d.playing {
                return None;
            }
            if let Some(o) = d.object
                && !platypus_scene::api::with_scene(|sc| sc.contains(o)).unwrap_or(false)
            {
                *slot = None;
                return None;
            }
            d.elapsed += if d.unscaled { unscaled_dt } else { dt };
            if d.elapsed < d.delay {
                return None;
            }
            if d.from.is_none() {
                d.from = Some(d.object.map_or([0.0; 4], |o| read(o, d.prop)));
            }
            let (k, finished) = position(d, d.elapsed - d.delay);
            let from = d.from.unwrap_or_default();
            let value = from[0] + (d.to[0] - from[0]) * k;
            let out = (
                d.object,
                d.prop,
                from,
                d.to,
                k,
                value,
                d.on_update.clone(),
                finished,
            );
            if finished {
                if let Some(c) = d.on_complete.take() {
                    done.push(c);
                }
                *slot = None;
            }
            Some(out)
        });
        let Some((object, prop, from, to, k, value, on_update, _)) = step else {
            continue;
        };
        if let Some(o) = object {
            write(o, prop, from, to, k);
        }
        if on_update.is_some() {
            calls.push((on_update, value));
        }
    }
    // Script code runs outside the state: it may start or stop tweens.
    for (cb, v) in calls {
        if let Some(cb) = cb {
            cb.call((v,));
        }
    }
    for cb in done {
        cb.call(());
    }
}

/// Live tweens.
pub fn count() -> usize {
    st(|s| s.tweens.iter().flatten().count())
}

/// Eases things over time (DOTween in small): `Tween.move(go, to, 0.4).ease("outBack")`,
/// `Tween.value(0, 1, 2, v => ...)`. A tween starts from the value it finds when its delay ends.
/// See docs/platypus-api.md, "Tweens".
#[ts_api(
    namespace = "Tween",
    facade = "tween_facade.ts",
    handles(Tween = TweenRef, GameObject = ObjectId),
    values(
        Vector3 = V3 [x: f64, y: f64, z: f64],
        Quaternion = Q [x: f64, y: f64, z: f64, w: f64]
    ),
    enums(
        /// How a tween eases (`outQuad` unless set).
        Ease = Ease [
            Linear, InQuad, OutQuad, InOutQuad, InCubic, OutCubic, InOutCubic, InSine, OutSine,
            InOutSine, InExpo, OutExpo, InOutExpo, InBack, OutBack, InOutBack, OutElastic,
            OutBounce
        ],
        /// How a looping tween repeats: `restart` from the start, `yoyo` back and forth.
        TweenLoop = LoopKind [Restart, Yoyo]
    )
)]
pub mod tween_api {
    use super::*;

    impl TweenRef {
        /// Slides an object to `to` (world) over `seconds`.
        #[js_name = "move"]
        #[optional(ease)]
        pub fn move_to(object: ObjectId, to: V3, seconds: f64, ease: Option<Ease>) -> TweenRef {
            object_tween(object, Prop::Position, v4(to), seconds, ease)
        }

        /// Slides an object to `to` in its parent's space.
        #[optional(ease)]
        pub fn move_local(object: ObjectId, to: V3, seconds: f64, ease: Option<Ease>) -> TweenRef {
            object_tween(object, Prop::LocalPosition, v4(to), seconds, ease)
        }

        /// Turns an object to `to` (world).
        #[js_name = "rotate"]
        #[optional(ease)]
        pub fn rotate_to(object: ObjectId, to: Q, seconds: f64, ease: Option<Ease>) -> TweenRef {
            object_tween(object, Prop::Rotation, q4(to), seconds, ease)
        }

        /// Turns an object to `to` in its parent's space.
        #[optional(ease)]
        pub fn rotate_local(object: ObjectId, to: Q, seconds: f64, ease: Option<Ease>) -> TweenRef {
            object_tween(object, Prop::LocalRotation, q4(to), seconds, ease)
        }

        /// Grows or shrinks an object to `to` (its local scale).
        #[js_name = "scale"]
        #[optional(ease)]
        pub fn scale_to(object: ObjectId, to: V3, seconds: f64, ease: Option<Ease>) -> TweenRef {
            object_tween(object, Prop::LocalScale, v4(to), seconds, ease)
        }

        /// Eases a number from `from` to `to`, calling `onUpdate(value)` each frame.
        #[optional(ease)]
        pub fn value(
            from: f64,
            to: f64,
            seconds: f64,
            on_update: Callback<(f64,)>,
            ease: Option<Ease>,
        ) -> TweenRef {
            let t = add(TweenData {
                object: None,
                prop: Prop::Value,
                from: Some([from, 0.0, 0.0, 0.0]),
                to: [to, 0.0, 0.0, 0.0],
                duration: seconds.max(0.0),
                delay: 0.0,
                elapsed: 0.0,
                ease: ease.unwrap_or(Ease::OutQuad),
                loops: 1,
                loop_kind: LoopKind::Restart,
                playing: true,
                unscaled: false,
                on_update: None,
                on_complete: None,
            });
            with(t, |d| d.on_update = Some(on_update));
            t
        }

        /// Waits `seconds` before starting; returns the tween.
        pub fn delay(self, seconds: f64) -> TweenRef {
            with(self, |d| d.delay = seconds.max(0.0));
            self
        }

        /// Its easing curve; returns the tween.
        pub fn ease(self, ease: Ease) -> TweenRef {
            with(self, |d| d.ease = ease);
            self
        }

        /// Plays it `count` times (-1: for ever), restarting or back and forth; returns the tween.
        #[optional(kind)]
        pub fn loops(self, count: f64, kind: Option<LoopKind>) -> TweenRef {
            with(self, |d| {
                d.loops = if count < 0.0 {
                    -1
                } else {
                    count.max(1.0) as i32
                };
                d.loop_kind = kind.unwrap_or(LoopKind::Restart);
            });
            self
        }

        /// Runs on real time, so it plays while `Time.timeScale` is 0 (a pause menu); returns
        /// the tween.
        pub fn unscaled(self) -> TweenRef {
            with(self, |d| d.unscaled = true);
            self
        }

        /// Calls `f` when it finishes (not when killed); returns the tween.
        pub fn on_complete(self, f: Callback<()>) -> TweenRef {
            with(self, |d| d.on_complete = Some(f));
            self
        }

        /// Stops it where it is (its `onComplete` doesn't run).
        pub fn kill(self) {
            st(|s| {
                if let Some(slot) = s.tweens.get_mut((self.0 as usize).wrapping_sub(1)) {
                    *slot = None;
                }
            });
        }

        pub fn pause(self) {
            with(self, |d| d.playing = false);
        }

        pub fn play(self) {
            with(self, |d| d.playing = true);
        }

        /// Whether it is still going (not finished or killed).
        #[property]
        pub fn active(self) -> bool {
            with(self, |_| ()).is_some()
        }

        /// How long it plays, every loop of it, not counting its delay (Infinity for ever; 0 once
        /// gone).
        #[property]
        pub fn duration(self) -> f64 {
            with(self, |d| {
                if d.loops < 0 {
                    f64::INFINITY
                } else {
                    d.duration * f64::from(d.loops.max(1))
                }
            })
            .unwrap_or(0.0)
        }

        /// How long it waits before starting (`delay`).
        #[property]
        pub fn delay_seconds(self) -> f64 {
            with(self, |d| d.delay).unwrap_or(0.0)
        }

        /// How far through it is, 0 to 1 (1 once finished).
        #[property]
        pub fn progress(self) -> f64 {
            with(self, |d| {
                if d.duration <= 0.0 {
                    1.0
                } else {
                    ((d.elapsed - d.delay) / d.duration).clamp(0.0, 1.0)
                }
            })
            .unwrap_or(1.0)
        }

        /// Kills every tween of an object (none: every tween); how many.
        pub fn kill_all(object: ObjectId) -> f64 {
            st(|s| {
                let mut n = 0;
                for slot in s.tweens.iter_mut() {
                    if slot
                        .as_ref()
                        .is_some_and(|d| object.to_raw() == 0 || d.object == Some(object))
                    {
                        *slot = None;
                        n += 1;
                    }
                }
                f64::from(n)
            })
        }

        /// Live tweens.
        pub fn count() -> f64 {
            super::count() as f64
        }

        /// An easing curve's value at `t` (0 to 1), for curves of your own.
        pub fn evaluate(ease: Ease, t: f64) -> f64 {
            super::eased(ease, t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platypus_math::v3;

    // M11-TWN-01
    #[test]
    fn eases_start_at_zero_end_at_one_and_shape_between() {
        for e in [
            Ease::Linear,
            Ease::InQuad,
            Ease::OutQuad,
            Ease::InOutCubic,
            Ease::OutSine,
            Ease::InOutExpo,
            Ease::OutBack,
            Ease::OutElastic,
            Ease::OutBounce,
        ] {
            assert!(eased(e, 0.0).abs() < 1e-9, "{e:?} starts at 0");
            assert!((eased(e, 1.0) - 1.0).abs() < 1e-9, "{e:?} ends at 1");
        }
        assert!(eased(Ease::InQuad, 0.5) < 0.5 && eased(Ease::OutQuad, 0.5) > 0.5);
        assert!((eased(Ease::InOutQuad, 0.5) - 0.5).abs() < 1e-9);
        assert!(
            (0..100).any(|i| eased(Ease::OutBack, f64::from(i) / 100.0) > 1.0),
            "back overshoots"
        );
    }

    // M11-TWN-02
    #[test]
    fn tweens_move_objects_from_where_they_are_loop_and_complete() {
        reset();
        let mut s = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut s);
        let o = scene::create();
        scene::set_position(o, v3(1.0, 0.0, 0.0));
        let t = TweenRef::move_to(o, v3(3.0, 0.0, 0.0), 1.0, Some(Ease::Linear)).delay(0.5);
        let finished = std::rc::Rc::new(std::cell::Cell::new(0));
        let f = finished.clone();
        t.on_complete(Callback::from_fn(move |()| f.set(f.get() + 1)));
        // Someone moves it during the delay: the tween starts from there.
        update(0.25, 0.25);
        scene::set_position(o, v3(0.0, 0.0, 0.0));
        update(0.25, 0.25);
        update(0.5, 0.5);
        assert!(
            (scene::position(o).x - 1.5).abs() < 1e-9,
            "half way from 0 to 3"
        );
        update(0.6, 0.6);
        assert!((scene::position(o).x - 3.0).abs() < 1e-9 && finished.get() == 1 && !t.active());
        // A value tween looping back and forth twice ends where it started.
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let s2 = seen.clone();
        TweenRef::value(
            0.0,
            10.0,
            1.0,
            Callback::from_fn(move |(v,): (f64,)| s2.borrow_mut().push(v)),
            Some(Ease::Linear),
        )
        .loops(2.0, Some(LoopKind::Yoyo));
        for _ in 0..4 {
            update(0.5, 0.5);
        }
        // Out to 10 and back: a yoyo of two ends where it started.
        let v = seen.borrow().clone();
        let want = [5.0, 10.0, 5.0, 0.0];
        assert!(
            v.len() == 4 && v.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{v:?}"
        );
        // Unscaled time plays while the game is paused; a destroyed object's tween ends.
        let p = TweenRef::scale_to(o, v3(2.0, 2.0, 2.0), 1.0, Some(Ease::Linear)).unscaled();
        update(0.0, 0.5);
        assert!((scene::local_scale(o).x - 1.5).abs() < 1e-9);
        assert!(p.active());
        platypus_scene::api::with_scene(|sc| sc.destroy(o));
        update(0.0, 0.1);
        assert!(!p.active() && count() == 0);
    }

    // M11-TWN-03
    #[test]
    fn a_tween_reports_its_length_over_every_loop_and_its_delay() {
        reset();
        let noop = || Callback::from_fn(|(_,): (f64,)| {});
        let t = TweenRef::value(0.0, 1.0, 0.5, noop(), None).delay(0.25);
        assert_eq!((t.duration(), t.delay_seconds()), (0.5, 0.25));
        t.loops(3.0, None);
        assert_eq!(t.duration(), 1.5);
        t.loops(-1.0, None);
        assert_eq!(t.duration(), f64::INFINITY);
        t.kill();
        update(0.0, 0.0);
        assert_eq!((t.duration(), t.delay_seconds()), (0.0, 0.0));
    }
}
