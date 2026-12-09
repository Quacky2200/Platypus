// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Timeline` (`M11-TL-*`): a cutscene on one clock, as Unity's Timeline in small. Its tracks are
//! keyframes for objects' positions and rotations (eased between keys), activations (an object on
//! between two times: a prop, or a `VirtualCamera` to cut to a shot), animation clips posing an
//! object, `Animator` states, sounds and events (a function, or a name answered by `onEvent`).
//! A keyed object can blend in from and back out to where gameplay left it (`blend`). `play()`
//! runs it on game time; setting `time` scrubs to a moment (keys, activations and clips follow;
//! events, states and sounds don't fire), as an editor would. `.timeline` files are `file.rs`.
//! Timelines run once a frame in `time::advance`, after the tweens.

use std::cell::RefCell;

use platypus_math::{Q, V3};
use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::callback::Callback;
use ts_api::{Handle, ts_api};

use crate::animation::ClipRef;
use crate::tween::{Ease, eased};

mod file;

/// A timeline by number (1-based: 0 is "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimelineRef(pub u32);

impl Handle for TimelineRef {
    fn to_raw(self) -> u64 {
        u64::from(self.0)
    }
    fn from_raw(raw: u64) -> Self {
        TimelineRef(raw as u32)
    }
}

#[derive(Clone)]
enum Track {
    /// Position keys (time, position, the ease into it).
    Position(ObjectId, Vec<(f64, V3, Ease)>),
    Rotation(ObjectId, Vec<(f64, Q, Ease)>),
    /// On from `start` until `end`.
    Active(ObjectId, f64, f64),
    Event(f64, Callback<()>),
    Sound(f64, String, f64),
    /// A clip posing the object from `start` until `end`, `speed` times as fast (`M11-TL-02`).
    Clip(ObjectId, ClipRef, f64, f64, f64),
    /// The object's `Animator` jumps to a state at a time.
    State(ObjectId, String, f64),
    /// A named event (`onEvent`), as a file names them.
    Named(f64, String),
}

impl Track {
    /// When the track's last moment is.
    fn end(&self) -> f64 {
        match self {
            Track::Position(_, k) => k.last().map_or(0.0, |k| k.0),
            Track::Rotation(_, k) => k.last().map_or(0.0, |k| k.0),
            Track::Active(_, _, end) | Track::Clip(_, _, _, end, _) => *end,
            Track::Event(t, _)
            | Track::Sound(t, _, _)
            | Track::State(_, _, t)
            | Track::Named(t, _) => *t,
        }
    }
}

/// How a keyed object blends with its own transform (`M11-TL-03`): over `blend_in` seconds after
/// its first key and `blend_out` before its last it mixes towards the pose it had when the
/// timeline started playing (`rest`), so a cutscene eases in from where gameplay left it and back.
#[derive(Clone)]
struct Blend {
    object: ObjectId,
    blend_in: f64,
    blend_out: f64,
    rest: Option<(V3, Q)>,
}

struct TimelineData {
    tracks: Vec<Track>,
    time: f64,
    /// Set by the script (NaN: the last moment of any track).
    duration: f64,
    speed: f64,
    playing: bool,
    looping: bool,
    on_finished: Option<Callback<()>>,
    blends: Vec<Blend>,
    /// Handlers of named events.
    handlers: Vec<(String, Callback<()>)>,
}

impl TimelineData {
    fn length(&self) -> f64 {
        if self.duration.is_nan() {
            self.tracks.iter().map(Track::end).fold(0.0, f64::max)
        } else {
            self.duration
        }
    }
}

#[derive(Default)]
struct State {
    timelines: Vec<Option<TimelineData>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every timeline (a new run, a code reload).
pub fn reset() {
    st(|s| s.timelines.clear());
}

fn with<R>(t: TimelineRef, f: impl FnOnce(&mut TimelineData) -> R) -> Option<R> {
    st(|s| {
        s.timelines
            .get_mut((t.0 as usize).checked_sub(1)?)?
            .as_mut()
            .map(f)
    })
}

fn alive(o: ObjectId) -> bool {
    platypus_scene::api::with_scene(|s| s.contains(o)).unwrap_or(false)
}

/// Where a key track is at `t`: before the first key at it, after the last at it, between two
/// eased from one to the next with the later key's ease.
fn sample<T: Copy>(keys: &[(f64, T, Ease)], t: f64, mix: impl Fn(T, T, f64) -> T) -> Option<T> {
    let first = keys.first()?;
    if t <= first.0 {
        return Some(first.1);
    }
    for w in keys.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if t <= b.0 {
            let span = b.0 - a.0;
            let k = if span <= 0.0 {
                1.0
            } else {
                eased(b.2, (t - a.0) / span)
            };
            return Some(mix(a.1, b.1, k));
        }
    }
    keys.last().map(|k| k.1)
}

/// How much of a keyed object's pose is the timeline's at `t` (1: all), its blend in after its
/// first key at `first` and out before its last at `last`.
fn blend_weight(b: &Blend, t: f64, first: f64, last: f64) -> f64 {
    let ramp = |x: f64| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let mut w = 1.0;
    if b.blend_in > 0.0 {
        w = f64::min(w, ramp((t - first) / b.blend_in));
    }
    if b.blend_out > 0.0 {
        w = f64::min(w, ramp((last - t) / b.blend_out));
    }
    w
}

/// Puts every object where the timeline says at `t` (keys, activations and clips; not events,
/// sounds or Animator states), blending keyed objects with their rest poses where asked.
fn evaluate(tracks: &[Track], blends: &[Blend], t: f64) {
    let blend_of = |o: ObjectId| blends.iter().find(|b| b.object == o && b.rest.is_some());
    for track in tracks {
        match track {
            Track::Position(o, keys) if alive(*o) => {
                if let Some(mut p) = sample(keys, t, |a, b, k| a.add(b.sub(a).scale(k))) {
                    if let (Some(b), Some(f), Some(l)) = (blend_of(*o), keys.first(), keys.last()) {
                        let rest = b.rest.map_or(p, |r| r.0);
                        p = rest.add(p.sub(rest).scale(blend_weight(b, t, f.0, l.0)));
                    }
                    scene::set_position(*o, p);
                }
            }
            Track::Rotation(o, keys) if alive(*o) => {
                if let Some(mut q) = sample(keys, t, |a: Q, b, k| a.slerp(b, k)) {
                    if let (Some(b), Some(f), Some(l)) = (blend_of(*o), keys.first(), keys.last()) {
                        let rest = b.rest.map_or(q, |r| r.1);
                        q = rest.slerp(q, blend_weight(b, t, f.0, l.0));
                    }
                    scene::set_rotation(*o, q);
                }
            }
            Track::Active(o, start, end) if alive(*o) => {
                let on = t >= *start && t < *end;
                if scene::enabled(*o) != on {
                    scene::set_enabled(*o, on);
                }
            }
            Track::Clip(o, clip, start, end, speed) if alive(*o) && t >= *start && t <= *end => {
                clip.sample_animation(*o, (t - start) * speed);
            }
            _ => {}
        }
    }
}

/// Fires the events, sounds and Animator states of the stretch after `from` up to `to` (both
/// within one pass).
fn fire(
    tracks: &[Track],
    handlers: &[(String, Callback<()>)],
    from: f64,
    to: f64,
    calls: &mut Vec<Callback<()>>,
) {
    for track in tracks {
        match track {
            Track::Event(at, f) if *at > from && *at <= to => calls.push(f.clone()),
            Track::Named(at, name) if *at > from && *at <= to => {
                calls.extend(
                    handlers
                        .iter()
                        .filter(|h| h.0 == *name)
                        .map(|h| h.1.clone()),
                );
            }
            Track::State(o, state, at) if *at > from && *at <= to && alive(*o) => {
                let a = crate::animator::AnimatorRef::find_on(*o);
                if a.0 != 0 {
                    a.play(state, 0.0);
                }
            }
            Track::Sound(at, path, volume) if *at > from && *at <= to => {
                let sound = crate::audio::cached_sound(path);
                crate::audio::play_sound(
                    sound,
                    crate::audio::PlayOptions {
                        volume: *volume,
                        ..Default::default()
                    },
                );
            }
            _ => {}
        }
    }
}

/// Moves every playing timeline on by `dt` game seconds. The host calls it once a frame
/// (`time::advance`).
pub fn update(dt: f64) {
    let count = st(|s| s.timelines.len());
    let mut calls: Vec<Callback<()>> = Vec::new();
    for i in 0..count {
        let step = st(|s| {
            let d = s.timelines[i].as_mut()?;
            if !d.playing {
                return None;
            }
            let length = d.length();
            let from = d.time;
            let mut to = from + dt * d.speed;
            let mut wrapped = false;
            let mut finished = false;
            if to >= length {
                if d.looping && length > 0.0 {
                    to %= length;
                    wrapped = true;
                } else {
                    to = length;
                    d.playing = false;
                    finished = true;
                }
            }
            d.time = to;
            let done = if finished {
                d.on_finished.clone()
            } else {
                None
            };
            Some((
                (d.tracks.clone(), d.blends.clone(), d.handlers.clone()),
                from,
                to,
                wrapped,
                length,
                done,
            ))
        });
        let Some(((tracks, blends, handlers), from, to, wrapped, length, done)) = step else {
            continue;
        };
        if wrapped {
            fire(&tracks, &handlers, from, length, &mut calls);
            fire(&tracks, &handlers, -1.0, to, &mut calls);
        } else {
            // The very start counts: an event at 0 fires on the first frame.
            fire(
                &tracks,
                &handlers,
                if from <= 0.0 { -1.0 } else { from },
                to,
                &mut calls,
            );
        }
        evaluate(&tracks, &blends, to);
        if let Some(f) = done {
            calls.push(f);
        }
    }
    // Script code runs outside the state: it may start or change timelines.
    for f in calls {
        f.call(());
    }
}

fn new_timeline(tracks: Vec<Track>) -> TimelineRef {
    st(|s| {
        s.timelines.push(Some(TimelineData {
            tracks,
            time: 0.0,
            duration: f64::NAN,
            speed: 1.0,
            playing: false,
            looping: false,
            on_finished: None,
            blends: Vec::new(),
            handlers: Vec::new(),
        }));
        TimelineRef(s.timelines.len() as u32)
    })
}

/// Records where each blended object is now: the pose a cutscene eases in from and back to.
fn capture_rests(d: &mut TimelineData) {
    for b in &mut d.blends {
        b.rest = alive(b.object).then(|| (scene::position(b.object), scene::rotation(b.object)));
    }
}

/// A cutscene on one clock (Unity's Timeline in small): keys for objects' positions and
/// rotations, activations, clips, Animator states, sounds and events, saved as `.timeline` files.
/// See docs/animation-3d.md, "Timelines".
#[ts_api(
    namespace = "Timeline",
    handles(Timeline = TimelineRef, GameObject = ObjectId, AnimationClip = ClipRef),
    values(
        Vector3 = V3 [x: f64, y: f64, z: f64],
        Quaternion = Q [x: f64, y: f64, z: f64, w: f64]
    )
)]
pub mod timeline_api {
    use super::*;

    fn ease_of(name: &str) -> Ease {
        crate::tween::tween_api::ease_parse(name).unwrap_or(Ease::InOutSine)
    }

    impl TimelineRef {
        /// An empty timeline, stopped at 0.
        pub fn create() -> TimelineRef {
            new_timeline(Vec::new())
        }

        /// A timeline from the text of a `.timeline` file: objects found by name, or by a path of
        /// names from a root (`"Stage/Hero"`), clips by name. Tracks whose object or clip isn't
        /// there are left out (logged). Events in the file are named: answer them with `onEvent`.
        pub fn from_json(text: &str) -> TimelineRef {
            match file::parse(text) {
                Ok(parsed) => {
                    let t = new_timeline(parsed.tracks);
                    with(t, |d| {
                        d.blends = parsed.blends;
                        d.duration = parsed.duration;
                        d.speed = parsed.speed;
                        d.looping = parsed.looping;
                    });
                    t
                }
                Err(e) => {
                    eprintln!("Timeline: {e}");
                    new_timeline(Vec::new())
                }
            }
        }

        /// A timeline from a `.timeline` asset (empty, logged, when it can't be read).
        pub fn load(src: &str) -> TimelineRef {
            let path = crate::assets::resolve(src);
            match platypus_core::read_asset_string(std::path::Path::new("."), &path) {
                Ok(text) => TimelineRef::from_json(&text),
                Err(e) => {
                    eprintln!("Timeline {src}: {e}");
                    new_timeline(Vec::new())
                }
            }
        }

        /// The timeline as `.timeline` text (functions given to `event` aren't saved; named events
        /// are).
        pub fn to_json(self) -> String {
            with(self, |d| file::write(d)).unwrap_or_default()
        }

        /// `object` is posed by `clip` from `start` until `end` (seconds), the clip `speed` times as
        /// fast (1 unless given), as a clip on an animation track.
        #[optional(speed = 1)]
        pub fn clip(
            self,
            object: ObjectId,
            clip: ClipRef,
            start: f64,
            end: f64,
            speed: f64,
        ) -> TimelineRef {
            with(self, |d| {
                let start = start.max(0.0);
                d.tracks
                    .push(Track::Clip(object, clip, start, end.max(start), speed))
            });
            self
        }

        /// `object`'s `Animator` plays `state` from its start when playing reaches `time`.
        pub fn animator_state(self, object: ObjectId, state: &str, time: f64) -> TimelineRef {
            with(self, |d| {
                d.tracks
                    .push(Track::State(object, state.to_owned(), time.max(0.0)))
            });
            self
        }

        /// Blends `object`'s keys with where it was when playing began: over `blend_in` seconds
        /// after its first key the timeline takes it over from gameplay, and over `blend_out`
        /// before its last it hands it back.
        pub fn blend(self, object: ObjectId, blend_in: f64, blend_out: f64) -> TimelineRef {
            with(self, |d| {
                d.blends.retain(|b| b.object != object);
                d.blends.push(Blend {
                    object,
                    blend_in: blend_in.max(0.0),
                    blend_out: blend_out.max(0.0),
                    rest: None,
                });
            });
            self
        }

        /// A named event at `time`: the functions given to `onEvent` with that name run there.
        pub fn named_event(self, time: f64, name: &str) -> TimelineRef {
            with(self, |d| {
                d.tracks.push(Track::Named(time.max(0.0), name.to_owned()))
            });
            self
        }

        /// Calls `f` whenever playing passes a named event called `name`.
        pub fn on_event(self, name: &str, f: Callback<()>) -> TimelineRef {
            with(self, |d| d.handlers.push((name.to_owned(), f)));
            self
        }

        /// `object` is at `position` at `time` (seconds), eased in from the key before with
        /// `ease` (a `Tween` ease name; `inOutSine` unless given). Returns the timeline.
        #[optional(ease)]
        pub fn position_key(
            self,
            object: ObjectId,
            time: f64,
            position: V3,
            ease: &str,
        ) -> TimelineRef {
            let e = if ease.is_empty() {
                Ease::InOutSine
            } else {
                ease_of(ease)
            };
            with(self, |d| {
                let i = d
                    .tracks
                    .iter()
                    .position(|t| matches!(t, Track::Position(o, _) if *o == object));
                let i = i.unwrap_or_else(|| {
                    d.tracks.push(Track::Position(object, Vec::new()));
                    d.tracks.len() - 1
                });
                if let Track::Position(_, keys) = &mut d.tracks[i] {
                    keys.push((time.max(0.0), position, e));
                    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
                }
            });
            self
        }

        /// `object` is turned to `rotation` at `time`, eased in from the key before.
        #[optional(ease)]
        pub fn rotation_key(
            self,
            object: ObjectId,
            time: f64,
            rotation: Q,
            ease: &str,
        ) -> TimelineRef {
            let e = if ease.is_empty() {
                Ease::InOutSine
            } else {
                ease_of(ease)
            };
            with(self, |d| {
                let i = d
                    .tracks
                    .iter()
                    .position(|t| matches!(t, Track::Rotation(o, _) if *o == object));
                let i = i.unwrap_or_else(|| {
                    d.tracks.push(Track::Rotation(object, Vec::new()));
                    d.tracks.len() - 1
                });
                if let Track::Rotation(_, keys) = &mut d.tracks[i] {
                    keys.push((time.max(0.0), rotation, e));
                    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
                }
            });
            self
        }

        /// `object` is switched on from `start` until `end` and off otherwise (a prop, or a
        /// `VirtualCamera`'s object to cut to its shot).
        pub fn active(self, object: ObjectId, start: f64, end: f64) -> TimelineRef {
            with(self, |d| {
                d.tracks.push(Track::Active(object, start, end.max(start)))
            });
            self
        }

        /// Calls `f` when playing reaches `time` (not when scrubbing).
        pub fn event(self, time: f64, f: Callback<()>) -> TimelineRef {
            with(self, |d| d.tracks.push(Track::Event(time.max(0.0), f)));
            self
        }

        /// Plays the sound file at `path` when playing reaches `time`.
        #[optional(volume = 1)]
        pub fn sound(self, time: f64, path: &str, volume: f64) -> TimelineRef {
            with(self, |d| {
                d.tracks
                    .push(Track::Sound(time.max(0.0), path.to_owned(), volume))
            });
            self
        }

        /// Calls `f` when it plays to its end (not while looping).
        pub fn on_finished(self, f: Callback<()>) -> TimelineRef {
            with(self, |d| d.on_finished = Some(f));
            self
        }

        /// Plays from where it is (from the start again once it has finished).
        pub fn play(self) {
            let state = with(self, |d| {
                if d.time >= d.length() {
                    d.time = 0.0;
                }
                if !d.playing {
                    capture_rests(d);
                }
                d.playing = true;
                (d.tracks.clone(), d.blends.clone(), d.time)
            });
            if let Some((tracks, blends, at)) = state {
                evaluate(&tracks, &blends, at);
            }
        }

        pub fn pause(self) {
            with(self, |d| d.playing = false);
        }

        /// Stops and goes back to the start (the objects put where the start says).
        pub fn stop(self) {
            if let Some(t) = with(self, |d| {
                d.playing = false;
                d.time = 0.0;
                (d.tracks.clone(), d.blends.clone())
            }) {
                evaluate(&t.0, &t.1, 0.0);
            }
        }

        /// Forgets it.
        pub fn destroy(self) {
            st(|s| {
                if let Some(slot) = s.timelines.get_mut((self.0 as usize).wrapping_sub(1)) {
                    *slot = None;
                }
            });
        }

        /// Seconds in. Setting it scrubs: keys and activations follow, events and sounds don't fire.
        #[property]
        pub fn time(self) -> f64 {
            with(self, |d| d.time).unwrap_or(0.0)
        }

        pub fn set_time(self, seconds: f64) {
            if let Some(t) = with(self, |d| {
                d.time = seconds.clamp(0.0, d.length());
                (d.tracks.clone(), d.blends.clone(), d.time)
            }) {
                evaluate(&t.0, &t.1, t.2);
            }
        }

        /// How long it is: the last moment of any track unless set.
        #[property]
        pub fn duration(self) -> f64 {
            with(self, |d| d.length()).unwrap_or(0.0)
        }

        pub fn set_duration(self, seconds: f64) {
            with(self, |d| d.duration = seconds.max(0.0));
        }

        /// How fast it plays (1: real speed, 2: double).
        #[property]
        pub fn speed(self) -> f64 {
            with(self, |d| d.speed).unwrap_or(1.0)
        }

        pub fn set_speed(self, speed: f64) {
            with(self, |d| d.speed = speed.max(0.0));
        }

        /// Starts over at the end instead of stopping.
        #[property]
        pub fn looping(self) -> bool {
            with(self, |d| d.looping).unwrap_or(false)
        }

        pub fn set_looping(self, on: bool) {
            with(self, |d| d.looping = on);
        }

        #[property]
        pub fn playing(self) -> bool {
            with(self, |d| d.playing).unwrap_or(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platypus_math::v3;
    use std::rc::Rc;

    fn near(a: V3, b: V3) -> bool {
        a.sub(b).magnitude() < 1e-6
    }

    // M11-TL-01
    #[test]
    fn a_timeline_moves_switches_and_fires_on_its_clock_and_scrubbing_fires_nothing() {
        reset();
        let mut s = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut s);
        let actor = scene::create();
        let prop = scene::create();
        let log = Rc::new(RefCell::new(Vec::<&str>::new()));
        let cb = |name: &'static str| {
            let l = log.clone();
            Callback::from_fn(move |()| l.borrow_mut().push(name))
        };
        let t = TimelineRef::create()
            .position_key(actor, 0.0, v3(0.0, 0.0, 0.0), "")
            .position_key(actor, 2.0, v3(4.0, 0.0, 0.0), "linear")
            .active(prop, 1.0, 1.5)
            .event(0.0, cb("start"))
            .event(1.0, cb("one"))
            .on_finished(cb("end"));
        assert!((t.duration() - 2.0).abs() < 1e-9, "the last key");
        t.play();
        update(0.5);
        assert!(
            near(scene::position(actor), v3(1.0, 0.0, 0.0)),
            "a quarter of the way at 0.5 s"
        );
        assert!(!scene::enabled(prop), "not on yet");
        assert_eq!(*log.borrow(), ["start"]);
        update(0.6);
        assert!(scene::enabled(prop) && log.borrow().contains(&"one"));
        update(0.5);
        assert!(!scene::enabled(prop), "off again after 1.5 s");
        update(1.0);
        assert!(near(scene::position(actor), v3(4.0, 0.0, 0.0)) && !t.playing());
        assert_eq!(*log.borrow(), ["start", "one", "end"]);
        // Scrubbing back puts things where the time says and fires nothing.
        t.set_time(1.2);
        assert!(near(scene::position(actor), v3(2.4, 0.0, 0.0)) && scene::enabled(prop));
        assert_eq!(log.borrow().len(), 3);
        // Looping wraps and fires the events it passes again.
        t.set_looping(true);
        t.set_time(1.8);
        t.play();
        update(0.4);
        assert!((t.time() - 0.2).abs() < 1e-9 && t.playing());
        assert_eq!(*log.borrow(), ["start", "one", "end", "start"]);
        reset();
    }

    /// A figure with an arm, a `Wave` clip moving the arm's x from 0 to 2 over a second, and an
    /// Animator with `Idle` and `Run` states.
    fn figure(s: &mut platypus_scene::Scene) -> (ObjectId, ObjectId) {
        let hero = s.create("Hero");
        let arm = s.create("Arm");
        s.set_parent(arm, Some(hero), false);
        (hero, arm)
    }

    fn figure_animation(hero: ObjectId) -> crate::animator::AnimatorRef {
        use crate::animation::CurveRef;
        use crate::animator::{AnimatorRef, ControllerRef, NodeRef};
        let wave = ClipRef::create("Wave");
        wave.set_curve(
            "Arm",
            "Transform",
            "localPosition.x",
            CurveRef::linear(0.0, 0.0, 1.0, 2.0),
        );
        let controller = ControllerRef::create();
        controller.add_node(NodeRef::create("Idle", ClipRef::create("Idle")));
        controller.add_node(NodeRef::create("Run", ClipRef::create("Run")));
        let a = AnimatorRef::attach(hero);
        a.set_controller(controller);
        a
    }

    fn arm_x(arm: ObjectId) -> f64 {
        f64::from(platypus_scene::api::with_scene(|s| s.local(arm).unwrap().position.x).unwrap())
    }

    // M11-TL-02
    #[test]
    fn clip_tracks_pose_state_tracks_switch_the_animator_and_named_events_reach_their_handlers() {
        reset();
        crate::animation::reset();
        let mut s = platypus_scene::Scene::new();
        let (hero, arm) = figure(&mut s);
        let _scope = platypus_scene::api::enter(&mut s);
        let animator = figure_animation(hero);
        animator.play("Idle", 0.0);
        let wave = (1..).map(ClipRef).find(|c| c.name() == "Wave").unwrap();
        let heard = Rc::new(RefCell::new(0));
        let h = heard.clone();
        // The clip runs from 1 s to 3 s at half speed: it reaches its end (x 2) at 3 s.
        let t = TimelineRef::create()
            .clip(hero, wave, 1.0, 3.0, 0.5)
            .animator_state(hero, "Run", 2.0)
            .named_event(2.5, "door")
            .on_event("door", Callback::from_fn(move |()| *h.borrow_mut() += 1));
        t.play();
        update(0.5);
        assert_eq!(arm_x(arm), 0.0, "the clip hasn't started");
        update(1.5);
        assert!(
            (arm_x(arm) - 1.0).abs() < 1e-6,
            "half way at 2 s: {}",
            arm_x(arm)
        );
        assert_eq!(animator.current_state_name(), "Run", "switched at 2 s");
        assert_eq!(*heard.borrow(), 0);
        update(0.5);
        assert_eq!(*heard.borrow(), 1, "the named event at 2.5 s");
        update(1.0);
        assert!(
            (arm_x(arm) - 2.0).abs() < 1e-6,
            "the clip's end holds at 3 s"
        );
        // Scrubbing poses with the clip but doesn't switch states or fire events.
        animator.play("Idle", 0.0);
        t.set_time(1.5);
        assert!((arm_x(arm) - 0.5).abs() < 1e-6);
        assert_eq!(animator.current_state_name(), "Idle");
        assert_eq!(*heard.borrow(), 1);
        crate::animation::reset();
        reset();
    }

    // M11-TL-03
    #[test]
    fn a_blended_object_eases_from_gameplay_into_its_keys_and_back() {
        reset();
        let mut s = platypus_scene::Scene::new();
        let _scope = platypus_scene::api::enter(&mut s);
        let actor = scene::create();
        // Where gameplay left it.
        scene::set_position(actor, v3(10.0, 0.0, 0.0));
        let t = TimelineRef::create()
            .position_key(actor, 0.0, v3(0.0, 0.0, 0.0), "")
            .position_key(actor, 4.0, v3(0.0, 0.0, 0.0), "")
            .blend(actor, 1.0, 1.0);
        t.play();
        assert!(
            near(scene::position(actor), v3(10.0, 0.0, 0.0)),
            "the first frame is still gameplay's pose"
        );
        update(0.5);
        assert!(
            near(scene::position(actor), v3(5.0, 0.0, 0.0)),
            "half way through the blend in: {:?}",
            scene::position(actor)
        );
        update(1.5);
        assert!(
            near(scene::position(actor), v3(0.0, 0.0, 0.0)),
            "the keys own it"
        );
        update(1.5);
        assert!(
            near(scene::position(actor), v3(5.0, 0.0, 0.0)),
            "blending out"
        );
        update(1.0);
        assert!(
            near(scene::position(actor), v3(10.0, 0.0, 0.0)) && !t.playing(),
            "handed back where it started"
        );
        // Without a blend the keys take it at once.
        let plain = TimelineRef::create().position_key(actor, 0.0, v3(0.0, 1.0, 0.0), "");
        plain.play();
        assert!(near(scene::position(actor), v3(0.0, 1.0, 0.0)));
        reset();
    }

    // M11-TL-04
    #[test]
    fn a_timeline_file_finds_objects_by_name_and_path_and_saves_what_it_loaded() {
        reset();
        crate::animation::reset();
        let mut s = platypus_scene::Scene::new();
        let (hero, arm) = figure(&mut s);
        // A "Door" found first by name: the path picks the stage's.
        let _other = s.create("Door");
        let stage = s.create("Stage");
        let door = s.create("Door");
        s.set_parent(door, Some(stage), false);
        let _scope = platypus_scene::api::enter(&mut s);
        let animator = figure_animation(hero);
        let text = r#"{
            "speed": 2,
            "tracks": [
                { "type": "position", "object": "Hero",
                  "keys": [{ "time": 0, "value": [0, 0, 0] }, { "time": 2, "value": [4, 0, 0], "ease": "linear" }] },
                { "type": "rotation", "object": "Stage/Door", "keys": [{ "time": 0, "euler": [0, 90, 0] }] },
                { "type": "clip", "object": "Hero", "clip": "Wave", "start": 0, "end": 1 },
                { "type": "state", "object": "Hero", "state": "Run", "time": 1 },
                { "type": "event", "time": 2, "name": "end" },
                { "type": "active", "object": "Nobody", "start": 0, "end": 1 },
                { "type": "clip", "object": "Hero", "clip": "Missing", "start": 0, "end": 1 }
            ],
            "blends": [{ "object": "Hero", "in": 0, "out": 0.5 }]
        }"#;
        let t = TimelineRef::from_json(text);
        let ended = Rc::new(RefCell::new(false));
        let e = ended.clone();
        t.on_event("end", Callback::from_fn(move |()| *e.borrow_mut() = true));
        assert!((t.speed() - 2.0).abs() < 1e-9 && (t.duration() - 2.0).abs() < 1e-9);
        t.play();
        update(0.25);
        assert!(
            near(scene::position(hero), v3(1.0, 0.0, 0.0)),
            "twice as fast"
        );
        let turned = scene::rotation(door).mul(Q::euler(0.0, -90.0, 0.0));
        assert!(
            turned.w.abs() > 1.0 - 1e-6,
            "the stage's door turned 90 degrees"
        );
        assert!((arm_x(arm) - 1.0).abs() < 1e-6);
        update(1.0);
        assert!(*ended.borrow() && animator.current_state_name() == "Run");
        // Saved, the tracks that loaded come back the same; the missing ones stay out.
        let saved = t.to_json();
        let again = TimelineRef::from_json(&saved);
        assert_eq!(again.to_json(), saved);
        let v: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(v["tracks"].as_array().unwrap().len(), 5);
        assert_eq!(
            v["tracks"][1]["object"], "Stage/Door",
            "a path where the name is shared"
        );
        assert_eq!(v["tracks"][0]["object"], "Hero");
        assert_eq!(v["blends"][0]["out"], 0.5);
        // Not JSON: an empty timeline, not a panic.
        assert_eq!(TimelineRef::from_json("nope").duration(), 0.0);
        crate::animation::reset();
        reset();
    }
}
