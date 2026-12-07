// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Interactions of button actions (`M11-INP-09`): how a press becomes the action, as in Unity's
//! Input System. `press` (the default) performs as the button goes down; `hold` performs once it
//! has been held `duration` seconds (canceled if let go sooner); `tap` performs when it is let go
//! within `duration` (canceled when held longer); `multiTap` performs on the `count`th tap, each
//! held at most `tap` seconds with at most `gap` seconds between them (`doubleTap` is two).
//!
//! `started` fires when an interaction begins (the first press), `performed` when it succeeds and
//! `canceled` when it fails, or when a performed `press` / `hold` is let go. Times are unscaled
//! seconds, so a paused game (`timeScale` 0) still reads holds.
//!
//! Value and vector actions take them too (`M11-INP-11`), read from how far the control is pushed
//! (past half way counts as down), and one of their own: `flick` performs when a stick goes from
//! rest to past `threshold` within `duration` seconds (a quick push, not a slow lean), canceled
//! when it comes back or takes too long; it must come back to rest before the next.

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Interaction {
    Press,
    Hold { duration: f64 },
    Tap { duration: f64 },
    MultiTap { count: u32, tap: f64, gap: f64 },
    Flick { threshold: f64, duration: f64 },
}

const HOLD: f64 = 0.4;
const TAP: f64 = 0.2;
const GAP: f64 = 0.3;
const FLICK: f64 = 0.15;
const FLICK_THRESHOLD: f64 = 0.9;
/// Below this a stick is at rest (for `flick`).
const REST: f64 = 0.2;
/// Past this a value counts as down (the action's press point).
const PRESS_POINT: f64 = 0.5;

impl Interaction {
    /// From an action's `interaction`: a name (`"hold"`) or an object (`{ "type": "hold",
    /// "duration": 0.6 }`); absent is `press`.
    pub fn parse(v: &Value) -> Result<Self, String> {
        let (name, o) = match v {
            Value::Null => return Ok(Self::Press),
            Value::String(s) => (s.as_str(), None),
            Value::Object(o) => (o.get("type").and_then(Value::as_str).unwrap_or(""), Some(o)),
            other => return Err(format!("an interaction is a name or an object: {other}")),
        };
        let num = |k: &str, d: f64| {
            o.and_then(|o| o.get(k))
                .and_then(Value::as_f64)
                .map_or(d, |v| v.max(0.0))
        };
        Ok(match name {
            "press" => Self::Press,
            "hold" => Self::Hold {
                duration: num("duration", HOLD),
            },
            "tap" => Self::Tap {
                duration: num("duration", TAP),
            },
            "doubleTap" | "multiTap" => Self::MultiTap {
                count: if name == "doubleTap" {
                    2
                } else {
                    num("count", 2.0).max(1.0) as u32
                },
                tap: num("tap", TAP),
                gap: num("gap", GAP),
            },
            "flick" => Self::Flick {
                threshold: num("threshold", FLICK_THRESHOLD).clamp(REST, 1.0),
                duration: num("duration", FLICK),
            },
            other => return Err(format!("unknown interaction `{other}`")),
        })
    }

    /// As the file has it (`None` for `press`).
    pub fn to_json(self) -> Option<Value> {
        Some(match self {
            Self::Press => return None,
            Self::Hold { duration } => json!({ "type": "hold", "duration": duration }),
            Self::Tap { duration } => json!({ "type": "tap", "duration": duration }),
            Self::MultiTap { count, tap, gap } => {
                json!({ "type": "multiTap", "count": count, "tap": tap, "gap": gap })
            }
            Self::Flick {
                threshold,
                duration,
            } => json!({ "type": "flick", "threshold": threshold, "duration": duration }),
        })
    }
}

/// What a frame gave: the phases to fire, in order, and the action's flags.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Step {
    pub started: bool,
    pub performed: bool,
    pub canceled: bool,
    /// `isPressed`: performed and still held (`press`, `hold`), or the frame a tap performed.
    pub pressed: bool,
    pub pressed_now: bool,
    pub released_now: bool,
}

/// One action's interaction in progress.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    down: bool,
    /// Started and not yet performed or canceled.
    active: bool,
    /// Performed and still held (`press`, `hold`).
    held: bool,
    timer: f64,
    taps: u32,
}

impl Tracker {
    /// Advances by a frame of `dt` seconds with a value or stick pushed `amount` (0 to 1): `flick`
    /// reads the amount, the others whether it is past the press point.
    pub fn step_amount(&mut self, interaction: Interaction, amount: f64, dt: f64) -> Step {
        let Interaction::Flick {
            threshold,
            duration,
        } = interaction
        else {
            return self.step(interaction, amount > PRESS_POINT, dt);
        };
        let mut s = Step::default();
        // `down`: off rest. `held`: flicked, waiting for rest.
        let off = amount > REST;
        let left_rest = off && !self.down;
        self.down = off;
        if !off {
            if self.active {
                s.canceled = true;
            }
            if self.held {
                s.released_now = true;
            }
            self.active = false;
            self.held = false;
            return s;
        }
        if left_rest && !self.held {
            s.started = true;
            self.active = true;
            self.timer = 0.0;
        }
        if self.active {
            self.timer += dt;
            if amount >= threshold {
                s.performed = true;
                s.pressed_now = true;
                s.pressed = true;
                self.active = false;
                self.held = true;
            } else if self.timer > duration {
                s.canceled = true;
                self.active = false;
                // Too slow: no flick until it is back at rest.
                self.held = true;
            }
        }
        s
    }

    /// Advances by a frame of `dt` seconds with the button `down` or not.
    pub fn step(&mut self, interaction: Interaction, down: bool, dt: f64) -> Step {
        if matches!(interaction, Interaction::Flick { .. }) {
            // A button is all or nothing: it flicks whenever pressed.
            return self.step_amount(interaction, if down { 1.0 } else { 0.0 }, dt);
        }
        let mut s = Step::default();
        let (pressed, released) = (down && !self.down, !down && self.down);
        self.down = down;
        match interaction {
            Interaction::Press => {
                if pressed {
                    s.started = true;
                    s.performed = true;
                    s.pressed_now = true;
                    self.held = true;
                } else if released {
                    s.canceled = true;
                    s.released_now = true;
                    self.held = false;
                }
            }
            Interaction::Hold { duration } => {
                if pressed {
                    s.started = true;
                    self.active = true;
                    self.timer = 0.0;
                } else if released {
                    s.canceled = self.active || self.held;
                    s.released_now = self.held;
                    self.active = false;
                    self.held = false;
                }
                if down && self.active {
                    self.timer += dt;
                    if self.timer >= duration {
                        s.performed = true;
                        s.pressed_now = true;
                        self.active = false;
                        self.held = true;
                    }
                }
            }
            Interaction::Tap { duration } => {
                if pressed {
                    s.started = true;
                    self.active = true;
                    self.timer = 0.0;
                } else if released && self.active {
                    s.performed = true;
                    s.pressed_now = true;
                    self.active = false;
                    // The frame it performs, it reads as pressed.
                    s.pressed = true;
                }
                if down && self.active {
                    self.timer += dt;
                    if self.timer > duration {
                        s.canceled = true;
                        self.active = false;
                    }
                }
            }
            Interaction::MultiTap { count, tap, gap } => {
                if pressed {
                    if !self.active {
                        s.started = true;
                        self.active = true;
                        self.taps = 0;
                    }
                    self.timer = 0.0;
                } else if released && self.active {
                    self.taps += 1;
                    self.timer = 0.0;
                    if self.taps >= count {
                        s.performed = true;
                        s.pressed_now = true;
                        s.pressed = true;
                        self.active = false;
                    }
                }
                if self.active && !pressed && !released {
                    self.timer += dt;
                    let limit = if down { tap } else { gap };
                    if self.timer > limit {
                        s.canceled = true;
                        self.active = false;
                    }
                }
            }
            Interaction::Flick { .. } => {}
        }
        s.pressed |= self.held;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steps through frames of `dt`, the button down while `down(frame)`; the frames where it
    /// performed, and the ones where it was canceled.
    fn run(
        i: Interaction,
        frames: usize,
        down: impl Fn(usize) -> bool,
    ) -> (Vec<usize>, Vec<usize>) {
        let mut t = Tracker::default();
        let (mut performed, mut canceled) = (Vec::new(), Vec::new());
        for f in 0..frames {
            let s = t.step(i, down(f), 0.1);
            if s.performed {
                performed.push(f);
            }
            if s.canceled {
                canceled.push(f);
            }
        }
        (performed, canceled)
    }

    // M11-INP-09
    #[test]
    fn hold_tap_and_double_tap_perform_or_cancel_on_time() {
        let hold = Interaction::parse(&json!({ "type": "hold", "duration": 0.3 })).unwrap();
        // Held for 5 frames of 0.1 s: performs on the third, canceled when let go.
        assert_eq!(run(hold, 8, |f| f < 5), (vec![2], vec![5]));
        // Let go after two frames: never performs, canceled.
        assert_eq!(run(hold, 6, |f| f < 2), (vec![], vec![2]));

        let tap = Interaction::parse(&json!("tap")).unwrap();
        // Down one frame, up: a tap.
        assert_eq!(run(tap, 4, |f| f == 0), (vec![1], vec![]));
        // Held past 0.2 s: canceled while still down, nothing on release.
        assert_eq!(run(tap, 6, |f| f < 4), (vec![], vec![2]));

        let double = Interaction::parse(&json!("doubleTap")).unwrap();
        // Tap, gap of one frame, tap: performs on the second release.
        assert_eq!(run(double, 6, |f| f == 0 || f == 2), (vec![3], vec![]));
        // The second tap comes too late: canceled in the gap.
        assert_eq!(run(double, 8, |f| f == 0 || f == 6), (vec![], vec![4]));

        let press = Interaction::parse(&Value::Null).unwrap();
        assert_eq!(run(press, 4, |f| f < 2), (vec![0], vec![2]));
        assert_eq!(
            hold.to_json(),
            Some(json!({ "type": "hold", "duration": 0.3 }))
        );
        assert!(Interaction::parse(&json!("wiggle")).is_err());
    }
}
