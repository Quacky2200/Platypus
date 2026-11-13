// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `PLATYPUS_WORLD_TIMES=1`: where the world pass's CPU time goes. `mark(name)` adds the time
//! since the last mark (or `begin`) to `name`; every 300 frames the averages in milliseconds are
//! printed to stderr. Costs one relaxed load per mark when off.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Instant;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PLATYPUS_WORLD_TIMES").is_some())
}

#[derive(Default)]
struct Totals {
    last: Option<Instant>,
    parts: Vec<(&'static str, f64)>,
    frames: u32,
}

thread_local! {
    static TOTALS: RefCell<Totals> = RefCell::new(Totals::default());
}

/// Starts timing a frame's first part.
pub fn begin() {
    if on() {
        TOTALS.with(|t| t.borrow_mut().last = Some(Instant::now()));
    }
}

/// Ends the part that began at the last mark.
pub fn mark(name: &'static str) {
    if !on() {
        return;
    }
    TOTALS.with(|t| {
        let mut t = t.borrow_mut();
        let now = Instant::now();
        let Some(last) = t.last.replace(now) else {
            return;
        };
        let ms = (now - last).as_secs_f64() * 1000.0;
        match t.parts.iter_mut().find(|(n, _)| *n == name) {
            Some(p) => p.1 += ms,
            None => t.parts.push((name, ms)),
        }
    });
}

/// Counts a frame, and prints the averages every 300.
pub fn end_frame() {
    if !on() {
        return;
    }
    TOTALS.with(|t| {
        let mut t = t.borrow_mut();
        t.frames += 1;
        if t.frames < 300 {
            return;
        }
        let n = f64::from(t.frames);
        let line: Vec<String> = t
            .parts
            .iter()
            .map(|(name, ms)| format!("{name} {:.3}", ms / n))
            .collect();
        eprintln!("world times (ms/frame): {}", line.join(", "));
        t.parts.clear();
        t.frames = 0;
    });
}
