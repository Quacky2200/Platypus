// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Behaviour trees and utility brains (`bench/ai.ts` over the engine's `ai_facade.ts`), in the
//! normal, stress GC and collection-off modes. IDs are in TESTS.md (M11-BT-*).
use platypus_ts_tests::ai_t::*;
use ts_rt::{Str, link_anchor, ts_rt_gc_enable, ts_rt_gc_stress};

fn in_every_gc_mode(f: impl Fn()) {
    let _serial = platypus_ts_tests::serial();
    assert_ne!(link_anchor(), 0);
    assert_ne!(platypus_ts_tests::engine_api_anchor(), 0);
    let run = || {
        unsafe { ts_ai_init() };
        f();
    };
    run();
    ts_rt_gc_stress(true);
    run();
    ts_rt_gc_stress(false);
    ts_rt_gc_enable(false);
    run();
    ts_rt_gc_enable(true);
}

fn text(p: *mut u8) -> String {
    assert!(!p.is_null());
    String::from_utf16_lossy(&unsafe { Str::from_raw(p as *const Str) }.to_utf16())
}

// M11-BT-01
#[test]
fn a_selector_falls_through_to_the_first_branch_that_works_and_a_guard_interrupts() {
    in_every_gc_mode(|| unsafe {
        assert_eq!(
            text(ts_ai_selectorFallsThroughAndInterrupts()),
            "patrol,chase,chase,search,search,patrol,chase"
        );
    });
}

// M11-BT-02
#[test]
fn a_sequence_resumes_its_running_child_and_waits_for_its_time() {
    in_every_gc_mode(|| unsafe {
        assert_eq!(
            text(ts_ai_sequenceResumesAndWaits()),
            "running,running,failure,running,running,success,running,running|walk,walk,enter,walk"
        );
    });
}

// M11-BT-03
#[test]
fn decorators_invert_repeat_cool_down_and_parallels_need_all_or_one() {
    in_every_gc_mode(|| unsafe {
        assert_eq!(
            text(ts_ai_decorators()),
            "running,running,success|3|success|2|success|running"
        );
    });
}

// M11-BT-04
#[test]
fn a_utility_brain_picks_the_best_score_and_sticks_over_a_near_tie() {
    in_every_gc_mode(|| unsafe {
        assert_eq!(
            text(ts_ai_utilityBrainPicksAndSticks()),
            "eat,flee,flee,eat|+flee,-flee|0.5|0.75|0.25|0.5"
        );
    });
}

// M11-BT-05
#[test]
fn the_debug_view_shows_what_each_node_said_in_the_last_tick() {
    in_every_gc_mode(|| unsafe {
        assert_eq!(
            text(ts_ai_debugViewShowsTheLastTick()),
            "selector: running\n  sequence \"hunt\": failure\n    condition \"sees player\": failure\n    action \"chase\": idle\n  action \"patrol\": running\
             |selector: running\n  sequence \"hunt\": running\n    condition \"sees player\": success\n    action \"chase\": running\n  action \"patrol\": idle\
             |5,2,condition"
        );
    });
}
