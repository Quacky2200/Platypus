// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Background tasks whose results the game thread collects: asset loads read and decode files
//! on the worker pool while frames go on, and the game thread takes what finished at a point of
//! its choosing (or waits for everything, in screenshot runs that must be the same every time).

use std::sync::mpsc::{Receiver, Sender, channel};

/// A task's number, in the order tasks were started.
pub type Ticket = u64;

/// Tasks running on the pool and the results they sent back.
pub struct Background<T> {
    tx: Sender<(Ticket, Result<T, String>)>,
    rx: Receiver<(Ticket, Result<T, String>)>,
    next: Ticket,
    pending: usize,
}

impl<T: Send + 'static> Default for Background<T> {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            next: 0,
            pending: 0,
        }
    }
}

impl<T: Send + 'static> Background<T> {
    /// Starts `task` on the worker pool. A panic in it comes back as an error instead of taking
    /// the pool down.
    pub fn spawn(&mut self, task: impl FnOnce() -> T + Send + 'static) -> Ticket {
        self.next += 1;
        self.pending += 1;
        let (ticket, tx) = (self.next, self.tx.clone());
        rayon::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                .map_err(|e| panic_text(e.as_ref()));
            // The owner may be gone (a reload made new views): the result is dropped.
            let _ = tx.send((ticket, result));
        });
        ticket
    }

    /// Tasks started and not yet taken.
    pub fn pending(&self) -> usize {
        self.pending
    }

    /// The results that came back so far, without waiting, in the order they finished.
    pub fn take_finished(&mut self) -> Vec<(Ticket, Result<T, String>)> {
        let done: Vec<_> = self.rx.try_iter().collect();
        self.pending -= done.len();
        done
    }

    /// Waits for every task started so far and returns their results in the order they were
    /// started.
    pub fn wait_all(&mut self) -> Vec<(Ticket, Result<T, String>)> {
        let mut done = Vec::with_capacity(self.pending);
        while self.pending > 0 {
            match self.rx.recv() {
                Ok(r) => {
                    self.pending -= 1;
                    done.push(r);
                }
                // Cannot happen while `self` holds a sender.
                Err(_) => break,
            }
        }
        done.sort_by_key(|(t, _)| *t);
        done
    }
}

fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| e.downcast_ref::<String>().cloned())
        .map_or_else(
            || "the task panicked".into(),
            |s| format!("the task panicked: {s}"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    // M11-ASY-01: tasks run off the calling thread and come back by ticket, panics as errors.
    #[test]
    fn tasks_come_back_by_ticket_and_panics_are_errors() {
        crate::init(3);
        let mut bg = Background::default();
        let caller = std::thread::current().id();
        let a = bg.spawn(move || std::thread::current().id() != caller);
        let b = bg.spawn(|| -> bool { panic!("bad file") });
        assert_eq!(bg.pending(), 2);
        let done = bg.wait_all();
        assert_eq!(bg.pending(), 0);
        assert_eq!(done[0].0, a);
        assert_eq!(done[0].1, Ok(true), "ran on a worker");
        assert_eq!(done[1].0, b);
        assert!(done[1].1.as_ref().unwrap_err().contains("bad file"));
        assert!(bg.take_finished().is_empty());
    }

    // M11-ASY-02: finished results can be taken while others still run.
    #[test]
    fn finished_tasks_are_taken_without_waiting_for_the_rest() {
        crate::init(3);
        let mut bg = Background::default();
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate);
        bg.spawn(|| 1);
        bg.spawn(move || {
            let _ = gate.lock().unwrap().recv();
            2
        });
        let mut got = Vec::new();
        while got.is_empty() {
            got = bg.take_finished();
            std::thread::yield_now();
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1, Ok(1));
        assert_eq!(bg.pending(), 1);
        go.send(()).unwrap();
        assert_eq!(bg.wait_all()[0].1, Ok(2));
    }
}
