// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The engine's worker pool: one per process, shared by animation, physics (rapier's
//! `parallel` solver), particles and culling, so they don't each start threads and fight over
//! the cores. It is rayon's global pool, set up once by [`init`] with named threads; work that
//! runs before `init` gets rayon's default pool, which is the same size.
//!
//! The game thread is not one of the workers: it waits while a [`scope`] or [`par_chunks_mut`]
//! runs, so the pool takes every core.

mod background;

pub use background::{Background, Ticket};
pub use rayon;

use std::sync::OnceLock;

static THREADS: OnceLock<usize> = OnceLock::new();

/// The most workers the pool starts, whatever the machine has (more gain little for a frame's
/// work and cost memory).
pub const MAX_THREADS: usize = 32;

/// The pool's size from `PLATYPUS_JOBS` (a number; 1 runs the work in turn on one worker), else
/// the machine's threads up to [`MAX_THREADS`].
pub fn threads_from_env() -> usize {
    std::env::var("PLATYPUS_JOBS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(default_threads)
        .min(MAX_THREADS)
}

fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Starts the pool with `threads` workers (named `platypus-job-N`). Only the first call counts;
/// the size it settled on is returned every time. Fails quietly (keeping rayon's own pool) if
/// something else already started rayon's global pool.
pub fn init(threads: usize) -> usize {
    *THREADS.get_or_init(|| {
        let n = threads.clamp(1, MAX_THREADS);
        let built = rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .thread_name(|i| format!("platypus-job-{i}"))
            .build_global();
        match built {
            Ok(()) => n,
            Err(_) => rayon::current_num_threads(),
        }
    })
}

/// How many workers the pool has (rayon's default if [`init`] has not run).
pub fn threads() -> usize {
    THREADS
        .get()
        .copied()
        .unwrap_or_else(rayon::current_num_threads)
}

/// Runs `f` with a scope whose spawned jobs all finish before it returns.
pub fn scope<'s, R: Send>(f: impl FnOnce(&rayon::Scope<'s>) -> R + Send) -> R {
    rayon::scope(f)
}

/// Runs `a` and `b`, possibly at the same time, and returns both results.
pub fn join<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    rayon::join(a, b)
}

/// Calls `f(chunk_index, chunk)` for chunks of at most `chunk` items, spread over the pool.
/// Fewer items than one chunk run on the calling thread, without waking the pool.
pub fn par_chunks_mut<T: Send>(
    items: &mut [T],
    chunk: usize,
    f: impl Fn(usize, &mut [T]) + Sync + Send,
) {
    use rayon::prelude::*;
    let chunk = chunk.max(1);
    if items.len() <= chunk {
        if !items.is_empty() {
            f(0, items);
        }
        return;
    }
    items
        .par_chunks_mut(chunk)
        .enumerate()
        .for_each(|(i, c)| f(i, c));
}

/// Maps each item to a result on the pool, keeping the order. Short lists run on the calling
/// thread.
pub fn par_map<T: Sync, R: Send>(
    items: &[T],
    min_parallel: usize,
    f: impl Fn(&T) -> R + Sync + Send,
) -> Vec<R> {
    use rayon::prelude::*;
    if items.len() < min_parallel.max(2) {
        return items.iter().map(f).collect();
    }
    items.par_iter().map(f).collect()
}

/// Turns owned parts into results on the pool, keeping the order (each part is one job).
pub fn map_parts<P: Send, R: Send>(parts: Vec<P>, f: impl Fn(P) -> R + Sync + Send) -> Vec<R> {
    use rayon::prelude::*;
    if parts.len() < 2 {
        return parts.into_iter().map(f).collect();
    }
    parts.into_par_iter().map(f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Mutex;

    // M11-JOB-01: the pool starts once, with named workers, and keeps its first size.
    #[test]
    fn pool_starts_once_with_named_workers() {
        let n = init(3);
        assert_eq!(init(7), n, "a second init keeps the first size");
        assert_eq!(threads(), n);
        let names = Mutex::new(HashSet::new());
        scope(|s| {
            for _ in 0..32 {
                s.spawn(|_| {
                    let name = std::thread::current().name().unwrap_or("").to_string();
                    names.lock().unwrap().insert(name);
                });
            }
        });
        let names = names.into_inner().unwrap();
        assert!(
            names.iter().all(|n| n.starts_with("platypus-job-")),
            "{names:?}"
        );
    }

    // M11-JOB-02: chunked work covers every item once and keeps chunk indices in order.
    #[test]
    fn chunks_cover_every_item_once() {
        init(3);
        let mut items: Vec<u32> = (0..1000).collect();
        let seen = Mutex::new(Vec::new());
        par_chunks_mut(&mut items, 64, |i, c| {
            assert_eq!(c[0], i as u32 * 64, "chunk {i} starts at its own items");
            c.iter_mut().for_each(|v| *v *= 2);
            seen.lock().unwrap().push(i);
        });
        assert!(items.iter().enumerate().all(|(i, &v)| v == i as u32 * 2));
        let mut seen = seen.into_inner().unwrap();
        seen.sort_unstable();
        assert_eq!(seen, (0..16).collect::<Vec<_>>());
        let mut few = vec![1, 2, 3];
        par_chunks_mut(&mut few, 64, |i, c| {
            assert_eq!(i, 0);
            c.iter_mut().for_each(|v| *v += 1);
        });
        assert_eq!(few, [2, 3, 4]);
    }

    // M11-JOB-03: mapped results keep the input order, short and long lists alike.
    #[test]
    fn maps_keep_order() {
        init(3);
        let long: Vec<u64> = (0..5000).collect();
        assert_eq!(
            par_map(&long, 64, |v| v * v),
            long.iter().map(|v| v * v).collect::<Vec<_>>()
        );
        assert_eq!(par_map(&[5u64], 64, |v| v + 1), [6]);
        let parts = vec![vec![1, 2], vec![3], vec![4, 5, 6]];
        assert_eq!(map_parts(parts, |p| p.iter().sum::<i32>()), [3, 3, 15]);
    }

    // M11-JOB-04: PLATYPUS_JOBS picks the size, bad values fall back, the cap holds.
    #[test]
    fn size_from_the_environment() {
        // Only this test touches the variable.
        unsafe { std::env::set_var("PLATYPUS_JOBS", "2") };
        assert_eq!(threads_from_env(), 2);
        unsafe { std::env::set_var("PLATYPUS_JOBS", "0") };
        assert!(threads_from_env() >= 1);
        unsafe { std::env::set_var("PLATYPUS_JOBS", "999") };
        assert_eq!(threads_from_env(), MAX_THREADS);
        unsafe { std::env::remove_var("PLATYPUS_JOBS") };
        assert!((1..=MAX_THREADS).contains(&threads_from_env()));
    }
}
