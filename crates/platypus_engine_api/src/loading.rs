// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The loads in flight, for load screens (`Assets.pending`, `Assets.progress`,
//! `Assets.whenAllLoaded()`, `M11-ASY-08`). Whatever reads a file in the background says so with
//! [`begin`] and [`end`] under a key of its own (`"texture:3"`, `"prefab:7"`); a key already in
//! flight counts once and ending an unknown key does nothing, so a load dropped twice (freed, then
//! failed) is harmless.
//!
//! Loads come in batches: the first [`begin`] after everything finished starts a new one, so
//! `progress` runs from 0 to 1 for each wave of loads a load screen waits on, not over the whole run.

use std::cell::RefCell;
use std::collections::BTreeSet;

use ts_api::Callback;

#[derive(Default)]
struct State {
    in_flight: BTreeSet<String>,
    /// Loads asked for in this batch, finished, and failed.
    asked: u32,
    done: u32,
    failed: u32,
    /// `whenAllLoaded()` promises waiting for the batch to end.
    waiters: Vec<Callback<()>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every load and waiter (a new run).
pub fn reset() {
    st(|s| *s = State::default());
}

/// A load started under `key` (counted once while it is in flight).
pub fn begin(key: impl Into<String>) {
    st(|s| {
        if s.in_flight.is_empty() {
            s.asked = 0;
            s.done = 0;
            s.failed = 0;
        }
        if s.in_flight.insert(key.into()) {
            s.asked += 1;
        }
    });
}

/// The load under `key` finished (`ok`) or failed; when it was the last one, the waiters hear it.
pub fn end(key: &str, ok: bool) {
    let waiters = st(|s| {
        if !s.in_flight.remove(key) {
            return Vec::new();
        }
        s.done += 1;
        s.failed += u32::from(!ok);
        if s.in_flight.is_empty() {
            std::mem::take(&mut s.waiters)
        } else {
            Vec::new()
        }
    });
    // Outside the state: the promises run script code, which may start loads.
    for w in waiters {
        w.call(());
    }
}

/// Loads in flight.
pub fn pending() -> u32 {
    st(|s| s.in_flight.len() as u32)
}

/// The share of this batch's loads that finished (1 when nothing is loading).
pub fn progress() -> f64 {
    st(|s| {
        if s.in_flight.is_empty() || s.asked == 0 {
            1.0
        } else {
            f64::from(s.done) / f64::from(s.asked)
        }
    })
}

/// Loads of this batch that failed.
pub fn failed() -> u32 {
    st(|s| s.failed)
}

/// Calls `done` once nothing is loading (at once when nothing is).
pub fn when_all_loaded(done: Callback<()>) {
    let now = st(|s| {
        if s.in_flight.is_empty() {
            Some(done)
        } else {
            s.waiters.push(done);
            None
        }
    });
    if let Some(done) = now {
        done.call(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    // M11-ASY-08
    #[test]
    fn progress_counts_a_batch_and_the_waiters_hear_its_end() {
        reset();
        assert_eq!((pending(), progress()), (0, 1.0));
        let heard = Rc::new(Cell::new(0));
        let h = heard.clone();
        when_all_loaded(Callback::from_fn(move |()| h.set(h.get() + 1)));
        assert_eq!(heard.get(), 1, "nothing loading: at once");

        begin("texture:1");
        begin("texture:2");
        begin("texture:2");
        begin("prefab:1");
        assert_eq!(pending(), 3, "a key in flight counts once");
        let h = heard.clone();
        when_all_loaded(Callback::from_fn(move |()| h.set(h.get() + 10)));
        end("texture:1", true);
        end("texture:1", true);
        end("nothing", false);
        assert_eq!(pending(), 2);
        assert!((progress() - 1.0 / 3.0).abs() < 1e-9);
        end("prefab:1", false);
        assert_eq!(heard.get(), 1, "still one loading");
        end("texture:2", true);
        assert_eq!(heard.get(), 11, "the batch ended");
        assert_eq!((pending(), progress(), failed()), (0, 1.0, 1));

        // The next load starts a new batch.
        begin("model:4");
        assert_eq!((progress(), failed()), (0.0, 0));
        reset();
    }

    // M11-ASY-10
    #[test]
    fn a_sound_is_pending_until_the_host_has_it_ready() {
        reset();
        crate::audio::reset();
        let s = crate::audio::load_sound("sfx/hit.wav", Some(false));
        assert_eq!(pending(), 1);
        crate::audio::sound_loaded(s.0, true);
        assert_eq!((pending(), failed()), (0, 0));
        crate::audio::reset();
        reset();
    }
}
