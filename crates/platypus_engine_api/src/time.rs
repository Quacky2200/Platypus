// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Time`: game time, scaled by `timeScale`. The host calls [`advance`] once per frame with the
//! real frame length; scripts read the rest.

use std::cell::Cell;
use ts_api::ts_api;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeState {
    pub time: f64,
    pub unscaled_time: f64,
    pub delta_time: f64,
    pub unscaled_delta_time: f64,
    pub frame_count: u32,
    pub time_scale: f64,
}

const START: TimeState = TimeState {
    time: 0.0,
    unscaled_time: 0.0,
    delta_time: 0.0,
    unscaled_delta_time: 0.0,
    frame_count: 0,
    time_scale: 1.0,
};

thread_local! {
    static STATE: Cell<TimeState> = const { Cell::new(START) };
    /// When the thread first looked at the clock: `realtimeSinceStartup` counts from here.
    static STARTED: std::time::Instant = std::time::Instant::now();
}

/// Starts a frame `unscaled_dt` seconds long: `deltaTime` is that times `timeScale`.
pub fn advance(unscaled_dt: f64) {
    STATE.with(|s| {
        let mut t = s.get();
        t.unscaled_delta_time = unscaled_dt;
        t.delta_time = unscaled_dt * t.time_scale;
        t.unscaled_time += unscaled_dt;
        t.time += t.delta_time;
        t.frame_count += 1;
        s.set(t);
    });
    // The engine tick also starts the input frame (`input.ts` listens to it), then the input
    // actions read it.
    crate::input::tick();
    crate::input_actions::update();
    // Tweens move their objects before the frame's `onUpdate` sees them.
    let t = state();
    crate::tween::update(t.delta_time, t.unscaled_delta_time);
    crate::timeline::update(t.delta_time);
    // `await Time.wait(..)` code carries on (its continuation runs with the microtasks).
    resolve_waits();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    // M11-WAIT-01
    #[test]
    fn waits_resolve_on_game_time_real_time_and_the_next_frame() {
        reset();
        let log = Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
        let cb = |name: &'static str| {
            let l = log.clone();
            ts_api::Callback::from_fn(move |()| l.borrow_mut().push(name))
        };
        let nothing = || ts_api::Callback::from_fn(|(_,): (String,)| {});
        time_api::wait(1.0, cb("game"), nothing());
        time_api::wait_realtime(1.0, cb("real"), nothing());
        time_api::next_frame(cb("frame"), nothing());
        advance(0.5);
        assert_eq!(*log.borrow(), ["frame"]);
        // Paused: real time goes on, game time doesn't.
        time_api::set_time_scale(0.0);
        advance(0.6);
        assert_eq!(*log.borrow(), ["frame", "real"]);
        time_api::set_time_scale(1.0);
        advance(0.5);
        assert_eq!(*log.borrow(), ["frame", "real", "game"]);
        assert_eq!(pending_waits(), 0);
        reset();
    }
}

pub fn state() -> TimeState {
    STATE.with(Cell::get)
}

/// Puts back what a reload saved (the clock keeps running across a code reload).
pub fn restore(time: f64, unscaled_time: f64, frame_count: u32, time_scale: f64) {
    STATE.with(|s| {
        let mut t = s.get();
        t.time = time;
        t.unscaled_time = unscaled_time;
        t.frame_count = frame_count;
        t.time_scale = time_scale;
        s.set(t);
    });
}

/// Back to the start (a new game, or a test).
pub fn reset() {
    STATE.with(|s| s.set(START));
    WAITS.with(|w| w.borrow_mut().clear());
}

/// What a wait (`Time.wait`, `waitRealtime`, `nextFrame`) waits for (`M11-WAIT-01`).
enum Until {
    /// Game time reaches this.
    Time(f64),
    /// Unscaled time reaches this.
    Realtime(f64),
    /// The frame count passes this.
    Frame(u32),
}

thread_local! {
    /// Promises waiting on the clock, so `async` code can pause like a coroutine.
    static WAITS: std::cell::RefCell<Vec<(Until, ts_api::Callback<()>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn wait_until(until: Until, resolve: ts_api::Callback<()>) {
    WAITS.with(|w| w.borrow_mut().push((until, resolve)));
}

/// Resolves the waits that are due (called as each frame starts, after the clock moved).
fn resolve_waits() {
    let t = state();
    let due: Vec<ts_api::Callback<()>> = WAITS.with(|w| {
        let mut w = w.borrow_mut();
        let (ready, left): (Vec<_>, Vec<_>) =
            std::mem::take(&mut *w)
                .into_iter()
                .partition(|(u, _)| match u {
                    Until::Time(at) => t.time >= *at,
                    Until::Realtime(at) => t.unscaled_time >= *at,
                    Until::Frame(f) => t.frame_count > *f,
                });
        *w = left;
        ready.into_iter().map(|(_, r)| r).collect()
    });
    for r in due {
        r.call(());
    }
}

/// Drops the pending waits (a code reload: the old program's promises go with it; the clock
/// keeps running).
pub fn clear_waits() {
    WAITS.with(|w| w.borrow_mut().clear());
}

/// Waits still pending (tests).
pub fn pending_waits() -> usize {
    WAITS.with(|w| w.borrow().len())
}

#[ts_api(namespace = "Time")]
pub mod time_api {
    use super::{STARTED, STATE, Until, wait_until};
    use ts_api::Callback;

    /// A promise that resolves once `seconds` of game time have passed (a coroutine's
    /// `WaitForSeconds`: `await Time.wait(1)`); stretched by `timeScale`, held while it is 0.
    #[promise]
    pub fn wait(seconds: f64, resolve: Callback<()>, reject: Callback<(String,)>) {
        drop(reject);
        let now = STATE.with(|s| s.get().time);
        wait_until(Until::Time(now + seconds.max(0.0)), resolve);
    }

    /// A promise that resolves once `seconds` of real time have passed (`WaitForSecondsRealtime`).
    #[promise]
    pub fn wait_realtime(seconds: f64, resolve: Callback<()>, reject: Callback<(String,)>) {
        drop(reject);
        let now = STATE.with(|s| s.get().unscaled_time);
        wait_until(Until::Realtime(now + seconds.max(0.0)), resolve);
    }

    /// A promise that resolves as the next frame starts (`yield return null`).
    #[promise]
    pub fn next_frame(resolve: Callback<()>, reject: Callback<(String,)>) {
        drop(reject);
        let frame = STATE.with(|s| s.get().frame_count);
        wait_until(Until::Frame(frame), resolve);
    }

    /// Seconds of game time since the start (scaled by `timeScale`).
    #[property]
    pub fn time() -> f64 {
        STATE.with(|s| s.get().time)
    }

    /// Seconds since the start, ignoring `timeScale`.
    #[property]
    pub fn unscaled_time() -> f64 {
        STATE.with(|s| s.get().unscaled_time)
    }

    /// This frame's length in seconds, scaled by `timeScale` (what `onUpdate` gets).
    #[property]
    pub fn delta_time() -> f64 {
        STATE.with(|s| s.get().delta_time)
    }

    #[property]
    pub fn unscaled_delta_time() -> f64 {
        STATE.with(|s| s.get().unscaled_delta_time)
    }

    /// The fixed tick length (1/60 s): what `onFixedUpdate` gets.
    #[property]
    pub fn fixed_delta_time() -> f64 {
        1.0 / 60.0
    }

    /// Wall-clock seconds since the game started (the first look at the clock).
    #[property]
    pub fn realtime_since_startup() -> f64 {
        STARTED.with(|t| t.elapsed().as_secs_f64())
    }

    /// Frames run so far.
    #[property]
    pub fn frame_count() -> u32 {
        STATE.with(|s| s.get().frame_count)
    }

    /// Speed of game time: 0 pauses `deltaTime`, 0.5 is slow motion.
    #[property]
    pub fn time_scale() -> f64 {
        STATE.with(|s| s.get().time_scale)
    }

    pub fn set_time_scale(scale: f64) {
        STATE.with(|s| {
            let mut t = s.get();
            t.time_scale = if scale.is_finite() && scale >= 0.0 {
                scale
            } else {
                1.0
            };
            s.set(t);
        });
    }
}
