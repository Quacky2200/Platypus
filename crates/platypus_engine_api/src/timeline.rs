// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Timeline` (`M11-TL-*`): a cutscene on one clock, as Unity's Timeline in small. Its tracks are
//! keyframes for objects' positions and rotations (eased between keys), activations (an object on
//! between two times: a prop, or a `VirtualCamera` to cut to a shot), sounds and events (a
//! function at a time). `play()` runs it on game time; setting `time` scrubs to a moment (keys and
//! activations follow, events and sounds don't fire), as an editor would. Timelines run once a
//! frame in `time::advance`, after the tweens.

use std::cell::RefCell;

use platypus_math::{Q, V3};
use platypus_scene::ObjectId;
use platypus_scene::api::scene_api as scene;
use ts_api::callback::Callback;
use ts_api::{Handle, ts_api};

use crate::tween::{Ease, eased};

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
}

impl Track {
    /// When the track's last moment is.
    fn end(&self) -> f64 {
        match self {
            Track::Position(_, k) => k.last().map_or(0.0, |k| k.0),
            Track::Rotation(_, k) => k.last().map_or(0.0, |k| k.0),
            Track::Active(_, _, end) => *end,
            Track::Event(t, _) | Track::Sound(t, _, _) => *t,
        }
    }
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

/// Puts every object where the timeline says at `t` (keys and activations; not events or sounds).
fn evaluate(tracks: &[Track], t: f64) {
    for track in tracks {
        match track {
            Track::Position(o, keys) if alive(*o) => {
                if let Some(p) = sample(keys, t, |a, b, k| a.add(b.sub(a).scale(k))) {
                    scene::set_position(*o, p);
                }
            }
            Track::Rotation(o, keys) if alive(*o) => {
                if let Some(q) = sample(keys, t, |a: Q, b, k| a.slerp(b, k)) {
                    scene::set_rotation(*o, q);
                }
            }
            Track::Active(o, start, end) if alive(*o) => {
                let on = t >= *start && t < *end;
                if scene::enabled(*o) != on {
                    scene::set_enabled(*o, on);
                }
            }
            _ => {}
        }
    }
}

/// Fires the events and sounds of the stretch after `from` up to `to` (both within one pass).
fn fire(tracks: &[Track], from: f64, to: f64, calls: &mut Vec<Callback<()>>) {
    for track in tracks {
        match track {
            Track::Event(at, f) if *at > from && *at <= to => calls.push(f.clone()),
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
            Some((d.tracks.clone(), from, to, wrapped, length, done))
        });
        let Some((tracks, from, to, wrapped, length, done)) = step else {
            continue;
        };
        if wrapped {
            fire(&tracks, from, length, &mut calls);
            fire(&tracks, -1.0, to, &mut calls);
        } else {
            // The very start counts: an event at 0 fires on the first frame.
            fire(
                &tracks,
                if from <= 0.0 { -1.0 } else { from },
                to,
                &mut calls,
            );
        }
        evaluate(&tracks, to);
        if let Some(f) = done {
            calls.push(f);
        }
    }
    // Script code runs outside the state: it may start or change timelines.
    for f in calls {
        f.call(());
    }
}

/// A cutscene on one clock (Unity's Timeline in small): keys for objects' positions and
/// rotations, activations, sounds and events. See docs/animation-3d.md, "Timelines".
#[ts_api(
    namespace = "Timeline",
    handles(Timeline = TimelineRef, GameObject = ObjectId),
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
            st(|s| {
                s.timelines.push(Some(TimelineData {
                    tracks: Vec::new(),
                    time: 0.0,
                    duration: f64::NAN,
                    speed: 1.0,
                    playing: false,
                    looping: false,
                    on_finished: None,
                }));
                TimelineRef(s.timelines.len() as u32)
            })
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
            let tracks = with(self, |d| {
                if d.time >= d.length() {
                    d.time = 0.0;
                }
                d.playing = true;
                d.tracks.clone()
            });
            if let Some(t) = tracks {
                let at = with(self, |d| d.time).unwrap_or(0.0);
                evaluate(&t, at);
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
                d.tracks.clone()
            }) {
                evaluate(&t, 0.0);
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
                (d.tracks.clone(), d.time)
            }) {
                evaluate(&t.0, t.1);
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
}
