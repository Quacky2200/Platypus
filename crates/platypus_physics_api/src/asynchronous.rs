// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `Physics.asyncSimulation` (`M11-JOB-07`): a fixed tick's step runs on a worker of the job pool
//! while the game thread goes on with `onUpdate`, animation and drawing the frame (which shows the
//! last finished step). The world is moved out of the state for the step (an empty one stands in)
//! and back when it [`finish`]es: before the next tick or at the first physics call, so every read
//! and write still sees a whole, stepped world. The step itself is the same work in the same
//! order, so the poses are those of a synchronous run. On `examples/threads` (1,440 crates) a frame
//! went from 10.6–11.1 ms to 9.3–9.5 ms, the step hidden behind drawing.

use std::cell::{Cell, RefCell};
use std::panic::AssertUnwindSafe;
use std::sync::mpsc::{Receiver, channel};

use platypus_physics::Physics;

type Stepped = std::thread::Result<Physics>;

thread_local! {
    /// On, off, or not set yet (`PLATYPUS_ASYNC_PHYSICS=1` starts it on, for comparing runs).
    static ON: Cell<Option<bool>> = const { Cell::new(None) };
    /// The step running on a worker: the world comes back through it.
    static RUNNING: RefCell<Option<Receiver<Stepped>>> = const { RefCell::new(None) };
    /// The empty world that stands in while one steps (kept, not made each tick).
    static SPARE: RefCell<Option<Physics>> = const { RefCell::new(None) };
}

pub(crate) fn enabled() -> bool {
    ON.get().unwrap_or_else(|| {
        let on = std::env::var("PLATYPUS_ASYNC_PHYSICS").is_ok_and(|v| v == "1");
        ON.set(Some(on));
        on
    })
}

pub(crate) fn set_enabled(on: bool) {
    if !on {
        finish();
    }
    ON.set(Some(on));
}

/// Starts the world's step on a worker.
pub(crate) fn start() {
    let spare = SPARE.take().unwrap_or_default();
    let mut physics = super::STATE.with(|s| std::mem::replace(&mut s.borrow_mut().physics, spare));
    let (tx, rx) = channel();
    platypus_jobs::rayon::spawn(move || {
        let stepped = std::panic::catch_unwind(AssertUnwindSafe(move || {
            physics.step();
            physics
        }));
        // The game may have been reset meanwhile: the world is dropped.
        let _ = tx.send(stepped);
    });
    RUNNING.set(Some(rx));
}

/// Waits for the running step, puts its world back and does what follows a step. False when none
/// was running. A panic in the step goes on here, as it would have on the game thread.
pub(crate) fn finish() -> bool {
    let Some(rx) = RUNNING.take() else {
        return false;
    };
    let physics = match rx.recv() {
        Ok(Ok(physics)) => physics,
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        Err(_) => unreachable!("the step's worker always sends the world back"),
    };
    let spare = super::STATE.with(|s| std::mem::replace(&mut s.borrow_mut().physics, physics));
    SPARE.set(Some(spare));
    super::finish_world(true);
    super::after_step_callbacks();
    true
}

/// Waits for a running step and drops its world, and steps in turn again (the game starts over).
pub(crate) fn discard() {
    if let Some(rx) = RUNNING.take() {
        let _ = rx.recv();
    }
    ON.set(None);
}
