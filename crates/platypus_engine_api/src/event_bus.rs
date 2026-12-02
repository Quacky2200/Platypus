// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `EventBus` (`M11-BUS-*`): a game-wide message board, so the parts of a game that don't know
//! each other can still talk (the score text hears "coinCollected" without the coin knowing the
//! UI). `EventBus.on(name, fn)` listens, `emit(name, data)` calls every listener of the name at once
//! with the data (a string: JSON for anything bigger), `once` listens for one call and `off(token)`
//! stops. Listeners added while an event goes out hear the next one.

use std::cell::RefCell;
use std::collections::HashMap;

use ts_api::callback::Callback;
use ts_api::ts_api;

struct Listener {
    token: u32,
    name: String,
    once: bool,
    f: Callback<(String,)>,
}

#[derive(Default)]
struct State {
    listeners: Vec<Listener>,
    next: u32,
    /// Times each name went out (for `count`).
    sent: HashMap<String, u64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every listener (a new run).
pub fn reset() {
    st(|s| *s = State::default());
}

fn add(name: &str, f: Callback<(String,)>, once: bool) -> u32 {
    st(|s| {
        s.next += 1;
        let token = s.next;
        s.listeners.push(Listener {
            token,
            name: name.to_owned(),
            once,
            f,
        });
        token
    })
}

/// Calls every listener of `name` with `data`; how many heard it.
pub fn emit(name: &str, data: &str) -> usize {
    let hearers: Vec<Callback<(String,)>> = st(|s| {
        *s.sent.entry(name.to_owned()).or_default() += 1;
        let out = s
            .listeners
            .iter()
            .filter(|l| l.name == name)
            .map(|l| l.f.clone())
            .collect();
        s.listeners.retain(|l| !(l.once && l.name == name));
        out
    });
    // Outside the state: listeners may listen, stop or emit in turn.
    for f in &hearers {
        f.call((data.to_owned(),));
    }
    hearers.len()
}

/// A game-wide message board: `EventBus.on("coinCollected", d => ..)`, `EventBus.emit("coinCollected", "5")`.
/// See docs/input-and-events.md, "Event bus".
#[ts_api(namespace = "EventBus")]
pub mod event_bus_api {
    use super::*;

    /// Calls `f(data)` each time `name` goes out; a token for `off`.
    pub fn on(name: &str, f: Callback<(String,)>) -> u32 {
        super::add(name, f, false)
    }

    /// Calls `f(data)` the next time `name` goes out, then stops.
    pub fn once(name: &str, f: Callback<(String,)>) -> u32 {
        super::add(name, f, true)
    }

    /// Stops a listener; false when the token is unknown (or a `once` already heard).
    pub fn off(token: u32) -> bool {
        st(|s| {
            let before = s.listeners.len();
            s.listeners.retain(|l| l.token != token);
            s.listeners.len() != before
        })
    }

    /// Sends `name` with `data` (a string; JSON for anything bigger) to its listeners at once;
    /// how many heard it.
    #[optional(data)]
    pub fn emit(name: &str, data: &str) -> f64 {
        super::emit(name, data) as f64
    }

    /// Listeners of `name`.
    pub fn listener_count(name: &str) -> f64 {
        st(|s| s.listeners.iter().filter(|l| l.name == name).count() as f64)
    }

    /// Times `name` has gone out.
    pub fn sent(name: &str) -> f64 {
        st(|s| s.sent.get(name).copied().unwrap_or(0) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    // M11-BUS-01
    #[test]
    fn listeners_hear_their_events_once_listeners_stop_and_off_works() {
        reset();
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let l1 = log.clone();
        let t = event_bus_api::on(
            "coin",
            Callback::from_fn(move |(d,): (String,)| l1.borrow_mut().push(format!("a{d}"))),
        );
        let l2 = log.clone();
        event_bus_api::once(
            "coin",
            Callback::from_fn(move |(d,): (String,)| l2.borrow_mut().push(format!("b{d}"))),
        );
        let l3 = log.clone();
        event_bus_api::on(
            "door",
            Callback::from_fn(move |(d,): (String,)| l3.borrow_mut().push(format!("c{d}"))),
        );
        assert_eq!(emit("coin", "1"), 2);
        assert_eq!(emit("coin", "2"), 1, "the once listener heard one");
        assert!(event_bus_api::off(t));
        assert_eq!(emit("coin", "3"), 0);
        assert_eq!(emit("door", "x"), 1);
        assert_eq!(*log.borrow(), ["a1", "b1", "a2", "cx"]);
        assert_eq!(event_bus_api::sent("coin"), 3.0);
        assert!(!event_bus_api::off(t));
    }
}
