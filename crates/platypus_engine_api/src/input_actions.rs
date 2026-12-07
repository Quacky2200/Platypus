// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! `InputActions`: actions bound to controls, in maps that switch on and off (Unity's Input System
//! in small). A game says what the player does ("Jump", "Move") and which keys, buttons and sticks
//! do it; the player can rebind them, and the changes save as text the game keeps in
//! `PlayerPrefs`.
//!
//! Controls are paths read by [`crate::input::control`]: `key:Space`, `mouse:Left`,
//! `mouse:DeltaX`, `pad:South`, `pad:LeftStickX`. Bindings are a path (with a `scale`, -1 to
//! invert), a 1D axis of two paths (`negative`, `positive`), a 2D vector of four (`up`, `down`,
//! `left`, `right`), or a stick (`pad:LeftStick` / `pad:RightStick`, both axes with a radial dead
//! zone).
//!
//! The actions file (`docs/input-and-events.md`, "Input actions"):
//!
//! ```json
//! { "format": "platypus.inputactions", "version": 1, "maps": [
//!   { "name": "Player", "actions": [
//!     { "name": "Move", "type": "vector2", "bindings": [
//!       { "up": "key:KeyW", "down": "key:KeyS", "left": "key:KeyA", "right": "key:KeyD" },
//!       { "path": "pad:LeftStick" } ] },
//!     { "name": "Jump", "type": "button", "bindings": [ { "path": "key:Space" }, { "path": "pad:South" } ] } ] } ] }
//! ```
//!
//! Each frame, after the input tick, [`update`] reads every enabled action: the binding pushed
//! furthest wins. A button is pressed past half way; `started` and `performed` fire as it goes
//! down and `canceled` as it comes up. A value or vector starts when it leaves zero, performs each
//! frame it changes, and is canceled when it returns to zero.

use crate::input_interaction::{Interaction, Tracker};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use ts_api::callback::{Callback, Listeners, emit};
use ts_api::ts_api;

/// What an action gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Pressed or not (`isPressed`, `wasPressedThisFrame`).
    Button,
    /// One number (`readValue`).
    Value,
    /// Two numbers (`readVector2`).
    Vector2,
}

impl ActionKind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "button" => Some(Self::Button),
            "value" | "axis" => Some(Self::Value),
            "vector2" => Some(Self::Vector2),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Value => "value",
            Self::Vector2 => "vector2",
        }
    }
}

/// Where a binding's parts are: a lone path is the part `""`.
const PATH: &str = "";
const AXIS_PARTS: [&str; 2] = ["negative", "positive"];
const VECTOR_PARTS: [&str; 4] = ["up", "down", "left", "right"];

/// A stick's dead zone (Unity's defaults): pushes under the first read 0, over the second 1,
/// and those between are spread over 0 to 1.
const DEAD_MIN: f64 = 0.125;
const DEAD_MAX: f64 = 0.925;

/// Past half way, a button is pressed.
const PRESS_POINT: f64 = 0.5;

/// One binding: its kind and its parts' paths (as the file has them; overrides apply on top).
#[derive(Clone, Debug, PartialEq)]
struct Binding {
    /// `PATH` (one control), `"axis"` (negative / positive) or `"vector2"` (up / down / left /
    /// right).
    shape: &'static str,
    parts: BTreeMap<String, String>,
    scale: f64,
    /// Controls that must be held for the binding to read at all (a chord: `key:ShiftLeft` with
    /// `key:KeyS`); each may list alternatives, `key:ShiftLeft|key:ShiftRight`.
    modifiers: Vec<String>,
}

impl Binding {
    fn parse(v: &Value) -> Result<Self, String> {
        let mut b = Self::parse_parts(v)?;
        b.modifiers = v["modifiers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m.as_str().map(str::to_owned))
            .collect();
        Ok(b)
    }

    fn parse_parts(v: &Value) -> Result<Self, String> {
        let scale = v["scale"].as_f64().unwrap_or(1.0);
        let take = |names: &[&str]| -> Option<BTreeMap<String, String>> {
            names
                .iter()
                .map(|n| Some(((*n).to_string(), v[*n].as_str()?.to_string())))
                .collect()
        };
        if let Some(path) = v["path"].as_str() {
            let parts = BTreeMap::from([(PATH.to_string(), path.to_string())]);
            return Ok(Self {
                shape: PATH,
                parts,
                scale,
                modifiers: Vec::new(),
            });
        }
        if let Some(parts) = take(&VECTOR_PARTS) {
            return Ok(Self {
                shape: "vector2",
                parts,
                scale,
                modifiers: Vec::new(),
            });
        }
        if let Some(parts) = take(&AXIS_PARTS) {
            return Ok(Self {
                shape: "axis",
                parts,
                scale,
                modifiers: Vec::new(),
            });
        }
        Err(format!(
            "a binding needs `path`, `negative` and `positive`, or `up`, `down`, `left` and `right`: {v}"
        ))
    }

    fn to_json(&self) -> Value {
        let mut o = serde_json::Map::new();
        for (part, path) in &self.parts {
            let key = if part.is_empty() { "path" } else { part };
            o.insert(key.to_string(), Value::String(path.clone()));
        }
        if self.scale != 1.0 {
            o.insert("scale".into(), json!(self.scale));
        }
        if !self.modifiers.is_empty() {
            o.insert("modifiers".into(), json!(self.modifiers));
        }
        Value::Object(o)
    }
}

/// An action and what it read last.
struct Action {
    map: usize,
    name: String,
    kind: ActionKind,
    bindings: Vec<Binding>,
    /// Paths the player chose, by (binding, part).
    overrides: BTreeMap<(usize, String), String>,
    value: [f64; 2],
    pressed: bool,
    pressed_now: bool,
    released_now: bool,
    started: Listeners<()>,
    performed: Listeners<()>,
    canceled: Listeners<()>,
    /// How a press becomes the action: the file's, else `press` for buttons and none (the
    /// value as it changes) for values and vectors.
    interaction: Option<Interaction>,
    tracker: Tracker,
}

/// The override key of a binding's modifiers (the player's chord, `M11-INP-12`); its value
/// lists them joined by `,` (`""`: none).
const MODS: &str = "$modifiers";

/// Whether every modifier is held.
fn chord_held(modifiers: &[String], control: &dyn Fn(&str) -> f64) -> bool {
    modifiers
        .iter()
        .all(|m| m.split('|').any(|p| control(p.trim()) > PRESS_POINT))
}

impl Action {
    fn path(&self, binding: usize, part: &str) -> Option<&str> {
        self.overrides
            .get(&(binding, part.to_string()))
            .or_else(|| self.bindings.get(binding)?.parts.get(part))
            .map(String::as_str)
    }

    /// A binding's modifiers now: the player's chord, or the file's.
    fn modifiers(&self, binding: usize) -> Vec<String> {
        match self.overrides.get(&(binding, MODS.to_string())) {
            Some(m) => m
                .split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            None => self
                .bindings
                .get(binding)
                .map(|b| b.modifiers.clone())
                .unwrap_or_default(),
        }
    }

    /// The controls of this action's chords that are held with their chord now: a plain
    /// binding to one of them steps aside (Unity's `ignoreOtherBindings`).
    fn chorded(&self, control: &dyn Fn(&str) -> f64, out: &mut Vec<String>) {
        for (i, b) in self.bindings.iter().enumerate() {
            let mods = self.modifiers(i);
            if mods.is_empty() || !chord_held(&mods, control) {
                continue;
            }
            out.extend(
                b.parts
                    .keys()
                    .filter_map(|p| self.path(i, p).map(str::to_owned)),
            );
        }
    }

    /// Every binding's reading, the furthest pushed kept. A plain binding's control in `taken`
    /// (held as part of another binding's chord) reads nothing.
    fn read(&self, control: &dyn Fn(&str) -> f64, taken: &[String]) -> [f64; 2] {
        let mut best = [0.0, 0.0];
        let mut best_len = 0.0;
        for (i, b) in self.bindings.iter().enumerate() {
            let mods = self.modifiers(i);
            if !chord_held(&mods, control) {
                continue;
            }
            let plain = mods.is_empty();
            let at = |part: &str| {
                self.path(i, part)
                    .filter(|p| !(plain && taken.iter().any(|t| t == p)))
                    .map_or(0.0, control)
            };
            let v = match b.shape {
                "axis" => [(at("positive") - at("negative")) * b.scale, 0.0],
                "vector2" => {
                    let v = [at("right") - at("left"), at("up") - at("down")];
                    // Diagonals are as long as straight lines.
                    let len = v[0].hypot(v[1]);
                    let n = if len > 1.0 { len } else { 1.0 };
                    [v[0] / n * b.scale, v[1] / n * b.scale]
                }
                _ if plain
                    && self
                        .path(i, PATH)
                        .is_some_and(|p| taken.iter().any(|t| t == p)) =>
                {
                    [0.0, 0.0]
                }
                _ => {
                    let path = self.path(i, PATH).unwrap_or_default();
                    match stick_axes(path) {
                        Some((x, y)) => {
                            let v = dead_zone([control(&x), control(&y)]);
                            [v[0] * b.scale, v[1] * b.scale]
                        }
                        None => [control(path) * b.scale, 0.0],
                    }
                }
            };
            let len = v[0].hypot(v[1]);
            if len > best_len {
                best = v;
                best_len = len;
            }
        }
        if self.kind != ActionKind::Vector2 {
            best[1] = 0.0;
        }
        best
    }
}

/// `pad:LeftStick` as its two axes (`pad:LeftStickX`, `pad:LeftStickY`).
fn stick_axes(path: &str) -> Option<(String, String)> {
    matches!(path, "pad:LeftStick" | "pad:RightStick")
        .then(|| (format!("{path}X"), format!("{path}Y")))
}

/// A stick's radial dead zone.
fn dead_zone(v: [f64; 2]) -> [f64; 2] {
    let len = v[0].hypot(v[1]);
    if len < DEAD_MIN {
        return [0.0, 0.0];
    }
    let scaled = ((len - DEAD_MIN) / (DEAD_MAX - DEAD_MIN)).min(1.0);
    [v[0] / len * scaled, v[1] / len * scaled]
}

struct Map {
    name: String,
    enabled: bool,
}

/// A rebind waiting for the player's next press.
struct Rebind {
    action: usize,
    binding: usize,
    part: String,
    done: Callback<(String,)>,
    /// Whether held modifiers become the binding's chord.
    modifiers: bool,
}

#[derive(Default)]
struct Set {
    maps: Vec<Map>,
    actions: Vec<Action>,
    rebind: Option<Rebind>,
}

thread_local! {
    static SET: RefCell<Set> = RefCell::new(Set::default());
}

/// Forgets every action (a new game).
pub fn reset() {
    let old = SET.with(|s| std::mem::take(&mut *s.borrow_mut()));
    drop(old);
}

/// Replaces the actions with those of an actions file (JSON text). Maps start enabled unless
/// they say `"enabled": false`. Handles of the old actions stop working.
pub fn load(text: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("input actions: {e}"))?;
    if v["format"] != "platypus.inputactions" {
        return Err("input actions: `format` must be \"platypus.inputactions\"".into());
    }
    let mut set = Set::default();
    for (m, map) in v["maps"].as_array().into_iter().flatten().enumerate() {
        let name = map["name"]
            .as_str()
            .ok_or("input actions: a map needs a name")?;
        set.maps.push(Map {
            name: name.to_string(),
            enabled: map["enabled"].as_bool().unwrap_or(true),
        });
        for a in map["actions"].as_array().into_iter().flatten() {
            let action = a["name"]
                .as_str()
                .ok_or("input actions: an action needs a name")?;
            let kind = a["type"].as_str().unwrap_or("button");
            let kind = ActionKind::parse(kind)
                .ok_or_else(|| format!("input actions: `{action}` has an unknown type `{kind}`"))?;
            let bindings = a["bindings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(Binding::parse)
                .collect::<Result<Vec<_>, _>>()?;
            let interaction = match &a["interaction"] {
                Value::Null => None,
                v => Some(
                    Interaction::parse(v).map_err(|e| format!("input actions: `{action}`: {e}"))?,
                ),
            };
            set.actions.push(Action {
                map: m,
                name: action.to_string(),
                kind,
                bindings,
                overrides: BTreeMap::new(),
                value: [0.0, 0.0],
                pressed: false,
                pressed_now: false,
                released_now: false,
                started: Listeners::default(),
                performed: Listeners::default(),
                canceled: Listeners::default(),
                interaction,
                tracker: Tracker::default(),
            });
        }
    }
    let old = SET.with(|s| std::mem::replace(&mut *s.borrow_mut(), set));
    drop(old);
    Ok(())
}

/// The actions as a file again (bindings as loaded, without the player's overrides).
pub fn to_json() -> String {
    SET.with(|s| {
        let s = s.borrow();
        let maps: Vec<Value> = s
            .maps
            .iter()
            .enumerate()
            .map(|(m, map)| {
                let actions: Vec<Value> = s
                    .actions
                    .iter()
                    .filter(|a| a.map == m)
                    .map(|a| {
                        let mut o = json!({
                            "name": a.name,
                            "type": a.kind.name(),
                            "bindings": a.bindings.iter().map(Binding::to_json).collect::<Vec<_>>(),
                        });
                        if let Some(i) = a.interaction.and_then(Interaction::to_json) {
                            o["interaction"] = i;
                        }
                        o
                    })
                    .collect();
                json!({ "name": map.name, "actions": actions })
            })
            .collect();
        json!({ "format": "platypus.inputactions", "version": 1, "maps": maps }).to_string()
    })
}

/// An action by `"Map/Action"` (or a bare name, the first action of that name): its index plus
/// one, 0 when there is none.
pub fn find(name: &str) -> u32 {
    SET.with(|s| {
        let s = s.borrow();
        let (map, action) = match name.split_once('/') {
            Some((m, a)) => (Some(m), a),
            None => (None, name),
        };
        s.actions
            .iter()
            .position(|a| a.name == action && map.is_none_or(|m| s.maps[a.map].name == m))
            .map_or(0, |i| i as u32 + 1)
    })
}

fn with<R>(action: u32, f: impl FnOnce(&mut Action) -> R) -> Option<R> {
    SET.with(|s| {
        let mut s = s.borrow_mut();
        s.actions.get_mut((action as usize).checked_sub(1)?).map(f)
    })
}

/// Turns a map on or off; false when there is no such map. An action turned off reads zero
/// (canceled if it was in use).
pub fn set_map_enabled(name: &str, on: bool) -> bool {
    SET.with(|s| {
        let mut s = s.borrow_mut();
        match s.maps.iter_mut().find(|m| m.name == name) {
            Some(m) => {
                m.enabled = on;
                true
            }
            None => false,
        }
    })
}

pub fn map_enabled(name: &str) -> bool {
    SET.with(|s| s.borrow().maps.iter().any(|m| m.name == name && m.enabled))
}

/// Reads every action for this frame and runs their listeners. Call once a frame after the input
/// tick ([`crate::time::advance`] does).
pub fn update() {
    update_with(
        &crate::input::control,
        crate::time::time_api::unscaled_delta_time(),
    );
    finish_rebind(crate::input::pressed_controls(), &crate::input::control);
}

/// [`update`] with controls read through `control` and a frame of `dt` unscaled seconds (tests).
fn update_with(control: &dyn Fn(&str) -> f64, dt: f64) {
    let mut fire: Vec<Vec<Callback<()>>> = Vec::new();
    SET.with(|s| {
        let mut s = s.borrow_mut();
        let Set { maps, actions, .. } = &mut *s;
        // Controls held as part of a chord, across every map that is on.
        let mut taken = Vec::new();
        for a in actions.iter().filter(|a| maps[a.map].enabled) {
            a.chorded(control, &mut taken);
        }
        for a in actions.iter_mut() {
            let on = maps[a.map].enabled;
            let value = if on {
                a.read(control, &taken)
            } else {
                [0.0, 0.0]
            };
            let (was, now) = (a.value, value);
            let len = |v: [f64; 2]| v[0].hypot(v[1]);
            a.value = value;
            a.pressed_now = false;
            a.released_now = false;
            let interaction = match (a.kind, a.interaction) {
                (_, Some(i)) => Some(i),
                (ActionKind::Button, None) => Some(Interaction::Press),
                _ => None,
            };
            match interaction {
                Some(interaction) => {
                    let step = a.tracker.step_amount(interaction, len(now), dt);
                    a.pressed_now = step.pressed_now;
                    a.released_now = step.released_now;
                    a.pressed = step.pressed;
                    if step.started {
                        fire.push(a.started.snapshot());
                    }
                    if step.performed {
                        fire.push(a.performed.snapshot());
                    }
                    if step.canceled {
                        fire.push(a.canceled.snapshot());
                    }
                }
                None => {
                    let (from, to) = (len(was) > 0.0, len(now) > 0.0);
                    a.pressed_now = to && !from;
                    a.released_now = from && !to;
                    a.pressed = to;
                    if a.pressed_now {
                        fire.push(a.started.snapshot());
                    }
                    if to && now != was {
                        fire.push(a.performed.snapshot());
                    }
                    if a.released_now {
                        fire.push(a.canceled.snapshot());
                    }
                }
            }
        }
    });
    // Listeners run outside the borrow: they may read actions.
    for cbs in fire {
        emit(&cbs, ());
    }
}

/// What an action read this frame.
pub fn value(action: u32) -> [f64; 2] {
    with(action, |a| a.value).unwrap_or_default()
}

pub fn is_pressed(action: u32) -> bool {
    with(action, |a| a.pressed).unwrap_or(false)
}

pub fn pressed_this_frame(action: u32) -> bool {
    with(action, |a| a.pressed_now).unwrap_or(false)
}

pub fn released_this_frame(action: u32) -> bool {
    with(action, |a| a.released_now).unwrap_or(false)
}

/// Which listeners: `started`, `performed` or `canceled`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Started,
    Performed,
    Canceled,
}

/// Adds a listener; the token is for [`off`]. 0 for a bad action.
pub fn on(action: u32, phase: Phase, f: Callback<()>) -> u32 {
    with(action, |a| match phase {
        Phase::Started => a.started.add(f),
        Phase::Performed => a.performed.add(f),
        Phase::Canceled => a.canceled.add(f),
    })
    .unwrap_or(0)
}

pub fn off(action: u32, token: u32) -> bool {
    with(action, |a| {
        a.started.remove(token) | a.performed.remove(token) | a.canceled.remove(token)
    })
    .unwrap_or(false)
}

/// An action's name, map name and kind.
pub fn describe(action: u32) -> Option<(String, String, ActionKind)> {
    SET.with(|s| {
        let s = s.borrow();
        let a = s.actions.get((action as usize).checked_sub(1)?)?;
        Some((a.name.clone(), s.maps[a.map].name.clone(), a.kind))
    })
}

pub fn binding_count(action: u32) -> u32 {
    with(action, |a| a.bindings.len() as u32).unwrap_or(0)
}

/// A binding's parts (`[""]` for one path, the axis or vector parts otherwise).
pub fn binding_parts(action: u32, binding: u32) -> Vec<String> {
    with(action, |a| {
        a.bindings
            .get(binding as usize)
            .map(|b| b.parts.keys().cloned().collect())
    })
    .flatten()
    .unwrap_or_default()
}

/// The path a binding's part reads now (the player's choice, or the file's).
pub fn binding_path(action: u32, binding: u32, part: &str) -> String {
    with(action, |a| {
        a.path(binding as usize, part)
            .unwrap_or_default()
            .to_string()
    })
    .unwrap_or_default()
}

/// Binds a part to another control (`""` puts the file's back). False for a binding or part
/// the action does not have.
pub fn rebind(action: u32, binding: u32, part: &str, path: &str) -> bool {
    with(action, |a| {
        let b = binding as usize;
        if !a
            .bindings
            .get(b)
            .is_some_and(|x| x.parts.contains_key(part))
        {
            return false;
        }
        let key = (b, part.to_string());
        if path.is_empty() || a.bindings[b].parts.get(part).is_some_and(|p| p == path) {
            a.overrides.remove(&key);
        } else {
            a.overrides.insert(key, path.to_string());
        }
        true
    })
    .unwrap_or(false)
}

/// Every action of map `map` (but `except`) a control is bound to now, as `"Map/Action"`: what a
/// rebinding menu warns about.
pub fn conflicts(map: &str, path: &str, except: u32) -> Vec<String> {
    SET.with(|s| {
        let s = s.borrow();
        s.actions
            .iter()
            .enumerate()
            .filter(|(i, a)| *i as u32 + 1 != except && s.maps[a.map].name == map)
            .filter(|(_, a)| {
                (0..a.bindings.len()).any(|b| {
                    a.bindings[b]
                        .parts
                        .keys()
                        .any(|p| a.path(b, p) == Some(path))
                })
            })
            .map(|(_, a)| format!("{map}/{}", a.name))
            .collect()
    })
}

/// The player's rebindings as text (`{"Map/Action": {"0/up": "key:ArrowUp"}}`), for
/// `PlayerPrefs`.
pub fn save_overrides() -> String {
    SET.with(|s| {
        let s = s.borrow();
        let mut out = serde_json::Map::new();
        for a in s.actions.iter().filter(|a| !a.overrides.is_empty()) {
            let o: serde_json::Map<String, Value> = a
                .overrides
                .iter()
                .map(|((b, p), path)| (format!("{b}/{p}"), Value::String(path.clone())))
                .collect();
            out.insert(
                format!("{}/{}", s.maps[a.map].name, a.name),
                Value::Object(o),
            );
        }
        Value::Object(out).to_string()
    })
}

/// Puts back what [`save_overrides`] wrote (over the file's bindings; earlier choices dropped).
/// Entries for actions or bindings that no longer exist are skipped. False for text that is not
/// an overrides object.
pub fn load_overrides(text: &str) -> bool {
    let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    SET.with(|s| {
        s.borrow_mut()
            .actions
            .iter_mut()
            .for_each(|a| a.overrides.clear())
    });
    for (name, parts) in saved {
        let action = find(&name);
        for (key, path) in parts.as_object().into_iter().flatten() {
            let (Some((b, p)), Some(path)) = (key.split_once('/'), path.as_str()) else {
                continue;
            };
            if let Ok(b) = b.parse() {
                if p == MODS {
                    let mods: Vec<String> = path
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    set_modifiers(action, b, &mods);
                } else {
                    rebind(action, b, p, path);
                }
            }
        }
    }
    true
}

/// Waits for the player's next press (a key, mouse button or pad button) and binds it to the
/// part, then calls `done` with the path. Escape cancels (`done` gets `""`). A rebind started
/// while another waits replaces it (the old one is canceled).
///
/// With `modifiers`, Ctrl, Shift, Alt and Meta alone don't finish it: the next other press does,
/// and the ones held with it become the binding's chord (none held: no chord) (`M11-INP-12`).
pub fn start_rebind(
    action: u32,
    binding: u32,
    part: &str,
    done: Callback<(String,)>,
    modifiers: bool,
) -> bool {
    if !binding_parts(action, binding).iter().any(|p| p == part) {
        return false;
    }
    let old = SET.with(|s| {
        s.borrow_mut().rebind.replace(Rebind {
            action: action as usize,
            binding: binding as usize,
            part: part.to_string(),
            done,
            modifiers,
        })
    });
    if let Some(old) = old {
        old.done.call((String::new(),));
    }
    true
}

pub fn rebinding() -> bool {
    SET.with(|s| s.borrow().rebind.is_some())
}

/// The modifier keys, each as its chord entry (both sides).
const MODIFIER_KEYS: [(&str, &str); 4] = [
    ("key:ControlLeft", "key:ControlRight"),
    ("key:ShiftLeft", "key:ShiftRight"),
    ("key:AltLeft", "key:AltRight"),
    ("key:MetaLeft", "key:MetaRight"),
];

fn is_modifier(path: &str) -> bool {
    MODIFIER_KEYS.iter().any(|(l, r)| path == *l || path == *r)
}

/// Finishes a waiting rebind with this frame's presses (`control` reads what is held).
fn finish_rebind(pressed: Vec<String>, control: &dyn Fn(&str) -> f64) {
    if pressed.is_empty() || !rebinding() {
        return;
    }
    let Some(r) = SET.with(|s| s.borrow_mut().rebind.take()) else {
        return;
    };
    let path = if pressed.iter().any(|p| p == "key:Escape") {
        String::new()
    } else if r.modifiers {
        let Some(key) = pressed.iter().find(|p| !is_modifier(p)).cloned() else {
            // Only a modifier went down: wait for the key.
            SET.with(|s| s.borrow_mut().rebind = Some(r));
            return;
        };
        let held: Vec<String> = MODIFIER_KEYS
            .iter()
            .filter(|(l, rt)| control(l) > PRESS_POINT || control(rt) > PRESS_POINT)
            .map(|(l, rt)| format!("{l}|{rt}"))
            .collect();
        rebind(r.action as u32, r.binding as u32, &r.part, &key);
        set_modifiers(r.action as u32, r.binding as u32, &held);
        key
    } else {
        let path = pressed[0].clone();
        rebind(r.action as u32, r.binding as u32, &r.part, &path);
        path
    };
    r.done.call((path,));
}

/// Sets a binding's chord (the player's choice; the file's own puts the override away). False
/// for a binding the action does not have.
pub fn set_modifiers(action: u32, binding: u32, modifiers: &[String]) -> bool {
    with(action, |a| {
        let b = binding as usize;
        let Some(file) = a.bindings.get(b).map(|x| x.modifiers.clone()) else {
            return false;
        };
        let key = (b, MODS.to_string());
        if file == modifiers {
            a.overrides.remove(&key);
        } else {
            a.overrides.insert(key, modifiers.join(","));
        }
        true
    })
    .unwrap_or(false)
}

/// A binding's chord now (the player's, or the file's).
pub fn binding_modifiers(action: u32, binding: u32) -> Vec<String> {
    with(action, |a| a.modifiers(binding as usize)).unwrap_or_default()
}

/// A part's prompt with its chord first: `Ctrl+Shift+S`.
pub fn binding_display_name(action: u32, binding: u32, part: &str) -> String {
    let mut names: Vec<String> = binding_modifiers(action, binding)
        .iter()
        .map(|m| {
            let first = m.split('|').next().unwrap_or_default();
            match first {
                "key:ControlLeft" | "key:ControlRight" => "Ctrl".to_owned(),
                "key:ShiftLeft" | "key:ShiftRight" => "Shift".to_owned(),
                "key:AltLeft" | "key:AltRight" => "Alt".to_owned(),
                "key:MetaLeft" | "key:MetaRight" => "Meta".to_owned(),
                other => display_name(other),
            }
        })
        .collect();
    names.push(display_name(&binding_path(action, binding, part)));
    names.join("+")
}

/// A control's name for a prompt: `W`, `Space`, `Left Mouse`, and for pads the face buttons as
/// the device last used shows them (`A` on Xbox, `Cross` on PlayStation, `South` otherwise).
pub fn display_name(path: &str) -> String {
    let style = pad_style(&crate::input::last_device());
    display_name_for(path, style)
}

/// Which face-button names a pad has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadStyle {
    Xbox,
    PlayStation,
    Generic,
}

/// The style of the device last used: a pad by its name, Xbox names for keyboard players (most
/// pads on PC are Xbox ones).
pub fn pad_style(device: &crate::input::Device) -> PadStyle {
    match device {
        crate::input::Device::Gamepad(name) => {
            let n = name.to_ascii_lowercase();
            if [
                "playstation",
                "dualshock",
                "dualsense",
                "ps4",
                "ps5",
                "sony",
            ]
            .iter()
            .any(|k| n.contains(k))
            {
                PadStyle::PlayStation
            } else if n.contains("xbox") || n.contains("xinput") {
                PadStyle::Xbox
            } else {
                PadStyle::Generic
            }
        }
        _ => PadStyle::Xbox,
    }
}

pub fn display_name_for(path: &str, style: PadStyle) -> String {
    let Some((device, name)) = path.split_once(':') else {
        return path.to_string();
    };
    match device {
        "key" => {
            if let Some(letter) = name.strip_prefix("Key") {
                return letter.to_string();
            }
            if let Some(digit) = name.strip_prefix("Digit") {
                return digit.to_string();
            }
            match name {
                "ArrowUp" => "Up",
                "ArrowDown" => "Down",
                "ArrowLeft" => "Left",
                "ArrowRight" => "Right",
                "ShiftLeft" => "Left Shift",
                "ShiftRight" => "Right Shift",
                "ControlLeft" => "Left Ctrl",
                "ControlRight" => "Right Ctrl",
                "AltLeft" => "Left Alt",
                "AltRight" => "Right Alt",
                "Escape" => "Esc",
                other => other,
            }
            .to_string()
        }
        "mouse" => match name {
            "Left" | "Right" | "Middle" => format!("{name} Mouse"),
            "DeltaX" | "DeltaY" => "Mouse".into(),
            "ScrollX" | "ScrollY" => "Mouse Wheel".into(),
            other => format!("Mouse {other}"),
        },
        "pad" => {
            let face = |xbox: &str, ps: &str| match style {
                PadStyle::Xbox => xbox.to_string(),
                PadStyle::PlayStation => ps.to_string(),
                PadStyle::Generic => name.to_string(),
            };
            match name {
                "South" => face("A", "Cross"),
                "East" => face("B", "Circle"),
                "West" => face("X", "Square"),
                "North" => face("Y", "Triangle"),
                "LeftBumper" => face("LB", "L1"),
                "RightBumper" => face("RB", "R1"),
                "LeftTrigger" => face("LT", "L2"),
                "RightTrigger" => face("RT", "R2"),
                "Select" => face("View", "Share"),
                "Start" => face("Menu", "Options"),
                "LeftStick" | "LeftStickX" | "LeftStickY" => "Left Stick".into(),
                "RightStick" | "RightStickX" | "RightStickY" => "Right Stick".into(),
                "DPadUp" => "D-Pad Up".into(),
                "DPadDown" => "D-Pad Down".into(),
                "DPadLeft" => "D-Pad Left".into(),
                "DPadRight" => "D-Pad Right".into(),
                other => other.to_string(),
            }
        }
        _ => path.to_string(),
    }
}

/// An action by number (1-based: 0 is none, what `find` gives for an unknown name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputActionRef(pub u32);

impl ts_api::Handle for InputActionRef {
    fn to_raw(self) -> u64 {
        u64::from(self.0)
    }
    fn from_raw(raw: u64) -> Self {
        InputActionRef(raw as u32)
    }
}

/// Actions bound to keys, buttons and sticks, in maps that switch on and off; the player can
/// rebind them. `InputActions.load(JSON.stringify(file))`, then `InputActions.find("Player/Jump")`.
/// See docs/input-and-events.md, "Input actions".
#[ts_api(namespace = "InputActions", handles(InputAction = InputActionRef))]
pub mod input_actions_api {
    use super::InputActionRef;

    /// Replaces the actions with an actions file's (`format: "platypus.inputactions"`, as JSON
    /// text). False (and a warning) for a bad file, which changes nothing.
    pub fn load(json: &str) -> bool {
        match super::load(json) {
            Ok(()) => true,
            Err(e) => {
                crate::log::emit(crate::log::Level::Warn, &e);
                false
            }
        }
    }

    /// The actions as an actions file (JSON text), without the player's rebindings.
    #[js_name = "toJSON"]
    pub fn to_json() -> String {
        super::to_json()
    }

    /// An action by `"Map/Action"` or its bare name; `action.valid` is false when there is none.
    pub fn find(name: &str) -> InputActionRef {
        InputActionRef(super::find(name))
    }

    pub fn enable_map(name: &str) -> bool {
        super::set_map_enabled(name, true)
    }

    pub fn disable_map(name: &str) -> bool {
        super::set_map_enabled(name, false)
    }

    pub fn is_map_enabled(name: &str) -> bool {
        super::map_enabled(name)
    }

    /// Every action of `map` (but `except`) a control is bound to, as `"Map/Action"`.
    pub fn conflicts(map: &str, path: &str, except: InputActionRef) -> Vec<String> {
        super::conflicts(map, path, except.0)
    }

    /// The player's rebindings as text, for `PlayerPrefs.setString`.
    pub fn save_overrides() -> String {
        super::save_overrides()
    }

    /// Puts back saved rebindings; false for text that is not one.
    pub fn load_overrides(json: &str) -> bool {
        super::load_overrides(json)
    }

    /// Whether an interactive rebind is waiting for a press.
    pub fn is_rebinding() -> bool {
        super::rebinding()
    }

    /// A control's name for a button prompt (`W`, `Left Mouse`, `A` on Xbox, `Cross` on
    /// PlayStation), for the device the player last used.
    pub fn display_name(path: &str) -> String {
        super::display_name(path)
    }

    /// The device the player last used: `"keyboard"`, `"mouse"`, `"xbox"`, `"playstation"` or
    /// `"gamepad"`.
    #[property]
    pub fn last_device() -> String {
        use crate::input::Device;
        match crate::input::last_device() {
            Device::Keyboard => "keyboard".into(),
            Device::Mouse => "mouse".into(),
            d => match super::pad_style(&d) {
                super::PadStyle::Xbox => "xbox".into(),
                super::PadStyle::PlayStation => "playstation".into(),
                super::PadStyle::Generic => "gamepad".into(),
            },
        }
    }
}

/// One action of the loaded `InputActions`.
#[ts_api(
    namespace = "InputAction",
    handles(InputAction = InputActionRef),
    values(Vector2 = V2 [x: f64, y: f64])
)]
pub mod input_action_api {
    use super::{InputActionRef, Phase};
    use platypus_math::V2;
    use ts_api::Callback;

    impl InputActionRef {
        /// Whether `InputActions.find` found it.
        #[property]
        pub fn valid(self) -> bool {
            super::describe(self.0).is_some()
        }

        #[property]
        pub fn name(self) -> String {
            super::describe(self.0).map(|d| d.0).unwrap_or_default()
        }

        /// The map it belongs to.
        #[property]
        pub fn map(self) -> String {
            super::describe(self.0).map(|d| d.1).unwrap_or_default()
        }

        /// `"button"`, `"value"` or `"vector2"`.
        #[property]
        pub fn kind(self) -> String {
            super::describe(self.0)
                .map(|d| d.2.name().to_string())
                .unwrap_or_default()
        }

        /// Held this frame (a value or vector: not zero).
        #[property]
        pub fn is_pressed(self) -> bool {
            super::is_pressed(self.0)
        }

        /// Pressed in this frame and not the one before.
        #[property]
        pub fn was_pressed_this_frame(self) -> bool {
            super::pressed_this_frame(self.0)
        }

        #[property]
        pub fn was_released_this_frame(self) -> bool {
            super::released_this_frame(self.0)
        }

        /// A value action's number (a button's 0 to 1, a vector's x).
        pub fn read_value(self) -> f64 {
            super::value(self.0)[0]
        }

        /// A vector action's value (up is +y).
        pub fn read_vector2(self) -> V2 {
            let [x, y] = super::value(self.0);
            V2 { x, y }
        }

        /// Runs `f` when the action starts (a button goes down, a value leaves zero); the token
        /// is for `off`.
        pub fn on_started(self, f: Callback<()>) -> u32 {
            super::on(self.0, Phase::Started, f)
        }

        /// Runs `f` when a button is pressed, and each frame a value changes while not zero.
        pub fn on_performed(self, f: Callback<()>) -> u32 {
            super::on(self.0, Phase::Performed, f)
        }

        /// Runs `f` when a button is let go, or a value returns to zero.
        pub fn on_canceled(self, f: Callback<()>) -> u32 {
            super::on(self.0, Phase::Canceled, f)
        }

        pub fn off(self, token: u32) -> bool {
            super::off(self.0, token)
        }

        #[property]
        pub fn binding_count(self) -> u32 {
            super::binding_count(self.0)
        }

        /// A binding's parts: `[""]` for one control, `["negative", "positive"]` for an axis,
        /// `["down", "left", "right", "up"]` for a vector.
        pub fn binding_parts(self, binding: u32) -> Vec<String> {
            super::binding_parts(self.0, binding)
        }

        /// The control a binding's part reads (`part` `""` for a binding of one control).
        pub fn binding_path(self, binding: u32, part: &str) -> String {
            super::binding_path(self.0, binding, part)
        }

        /// The control a part reads, named for a prompt.
        pub fn binding_display_name(self, binding: u32, part: &str) -> String {
            super::binding_display_name(self.0, binding, part)
        }

        /// A binding's chord now: the modifiers that must be held with it
        /// (`["key:ControlLeft|key:ControlRight"]`).
        pub fn binding_modifiers(self, binding: u32) -> Vec<String> {
            super::binding_modifiers(self.0, binding)
        }

        /// Sets a binding's chord (`[]`: none); kept by `saveOverrides`.
        pub fn set_binding_modifiers(self, binding: u32, modifiers: Vec<String>) -> bool {
            super::set_modifiers(self.0, binding, &modifiers)
        }

        /// Binds a part to another control (`path` `""` puts the file's back).
        pub fn rebind(self, binding: u32, part: &str, path: &str) -> bool {
            super::rebind(self.0, binding, part, path)
        }

        /// Waits for the player's next key, mouse or pad button press and binds it to the part;
        /// `done` gets the control's path, or `""` when Escape canceled it. With `modifiers`, the
        /// Ctrl / Shift / Alt / Meta keys held with the press become the binding's chord.
        #[optional(modifiers = false)]
        pub fn start_rebind(
            self,
            binding: u32,
            part: &str,
            done: Callback<(String,)>,
            modifiers: bool,
        ) -> bool {
            super::start_rebind(self.0, binding, part, done, modifiers)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const FILE: &str = r#"{ "format": "platypus.inputactions", "version": 1, "maps": [
      { "name": "Player", "actions": [
        { "name": "Move", "type": "vector2", "bindings": [
          { "up": "key:KeyW", "down": "key:KeyS", "left": "key:KeyA", "right": "key:KeyD" },
          { "path": "pad:LeftStick" } ] },
        { "name": "Jump", "type": "button", "bindings": [ { "path": "key:Space" }, { "path": "pad:South" } ] },
        { "name": "Zoom", "type": "value", "bindings": [ { "negative": "key:KeyQ", "positive": "key:KeyE" } ] },
        { "name": "Fire", "type": "button", "bindings": [ { "path": "mouse:Left" } ] } ] },
      { "name": "Menu", "enabled": false, "actions": [
        { "name": "Back", "type": "button", "bindings": [ { "path": "key:Escape" }, { "path": "pad:East" } ] } ] } ] }"#;

    fn frame(held: &[(&str, f64)]) {
        let held: HashMap<String, f64> = held.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        update_with(&|p| held.get(p).copied().unwrap_or(0.0), 1.0 / 60.0);
    }

    fn counter(action: u32, phase: Phase) -> Rc<Cell<u32>> {
        let n = Rc::new(Cell::new(0));
        let c = n.clone();
        on(
            action,
            phase,
            Callback::from_fn(move |()| c.set(c.get() + 1)),
        );
        n
    }

    // M11-INP-01
    #[test]
    fn buttons_press_for_one_frame_and_fire_their_phases() {
        load(FILE).unwrap();
        let jump = find("Player/Jump");
        assert_ne!(jump, 0);
        let (started, performed, canceled) = (
            counter(jump, Phase::Started),
            counter(jump, Phase::Performed),
            counter(jump, Phase::Canceled),
        );
        frame(&[("key:Space", 1.0)]);
        assert!(is_pressed(jump) && pressed_this_frame(jump));
        frame(&[("key:Space", 1.0)]);
        assert!(is_pressed(jump) && !pressed_this_frame(jump));
        // The pad's button held too changes nothing; letting both go releases it.
        frame(&[("key:Space", 1.0), ("pad:South", 1.0)]);
        frame(&[]);
        assert!(!is_pressed(jump) && released_this_frame(jump));
        assert_eq!((started.get(), performed.get(), canceled.get()), (1, 1, 1));
        // A trigger half pressed is not a press.
        frame(&[("pad:South", 0.4)]);
        assert!(!is_pressed(jump));
    }

    // M11-INP-02
    #[test]
    fn vectors_and_axes_read_the_binding_pushed_furthest() {
        load(FILE).unwrap();
        let (mv, zoom) = (find("Move"), find("Player/Zoom"));
        frame(&[("key:KeyW", 1.0), ("key:KeyD", 1.0)]);
        let [x, y] = value(mv);
        // A diagonal is as long as a straight line.
        assert!(
            (x - y).abs() < 1e-9 && (x.hypot(y) - 1.0).abs() < 1e-9,
            "{x}, {y}"
        );
        // The stick, pushed fully, wins over nothing; inside its dead zone it reads zero.
        frame(&[("pad:LeftStickX", -1.0)]);
        assert_eq!(value(mv), [-1.0, 0.0]);
        frame(&[("pad:LeftStickX", 0.1)]);
        assert_eq!(value(mv), [0.0, 0.0]);
        frame(&[("key:KeyQ", 1.0)]);
        assert_eq!(value(zoom), [-1.0, 0.0]);
        let canceled = counter(zoom, Phase::Canceled);
        frame(&[]);
        assert_eq!((value(zoom), canceled.get()), ([0.0, 0.0], 1));
    }

    // M11-INP-03
    #[test]
    fn maps_switch_their_actions_on_and_off() {
        load(FILE).unwrap();
        let back = find("Menu/Back");
        assert!(!map_enabled("Menu"));
        frame(&[("key:Escape", 1.0)]);
        assert!(!is_pressed(back), "the Menu map starts off");
        assert!(set_map_enabled("Menu", true));
        frame(&[("key:Escape", 1.0)]);
        assert!(pressed_this_frame(back));
        set_map_enabled("Menu", false);
        frame(&[("key:Escape", 1.0)]);
        assert!(released_this_frame(back), "turned off while held: let go");
        assert!(!set_map_enabled("Nope", true));
    }

    // M11-INP-04
    #[test]
    fn rebinding_moves_a_part_reports_conflicts_and_saves() {
        load(FILE).unwrap();
        let (mv, jump) = (find("Player/Move"), find("Player/Jump"));
        assert_eq!(binding_parts(mv, 0), ["down", "left", "right", "up"]);
        assert!(rebind(mv, 0, "up", "key:ArrowUp"));
        assert_eq!(binding_path(mv, 0, "up"), "key:ArrowUp");
        frame(&[("key:KeyW", 1.0)]);
        assert_eq!(value(mv), [0.0, 0.0], "W no longer moves");
        frame(&[("key:ArrowUp", 1.0)]);
        assert_eq!(value(mv), [0.0, 1.0]);
        assert!(!rebind(mv, 0, "sideways", "key:KeyZ"));
        assert!(!rebind(mv, 9, "up", "key:KeyZ"));
        // Space is Jump's: binding it to Move's up would clash.
        assert_eq!(conflicts("Player", "key:Space", mv), ["Player/Jump"]);
        assert!(conflicts("Player", "key:Space", jump).is_empty());
        let saved = save_overrides();
        load(FILE).unwrap();
        let mv = find("Player/Move");
        assert_eq!(
            binding_path(mv, 0, "up"),
            "key:KeyW",
            "a fresh load has the file's"
        );
        assert!(load_overrides(&saved));
        assert_eq!(binding_path(mv, 0, "up"), "key:ArrowUp");
        // Binding a part back to the file's path drops the override.
        rebind(mv, 0, "up", "key:KeyW");
        assert_eq!(save_overrides(), "{}");
        assert!(!load_overrides("[1, 2]"));
    }

    // M11-INP-05
    #[test]
    fn an_interactive_rebind_takes_the_next_press_and_escape_cancels() {
        load(FILE).unwrap();
        let jump = find("Jump");
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        let done = Callback::from_fn(move |(p,): (String,)| g.borrow_mut().push(p));
        assert!(start_rebind(jump, 0, "", done.clone(), false));
        assert!(rebinding());
        finish_rebind(vec![], &|_| 0.0);
        assert!(rebinding(), "nothing pressed yet");
        finish_rebind(vec!["pad:North".into()], &|_| 0.0);
        assert_eq!(binding_path(jump, 0, ""), "pad:North");
        assert!(start_rebind(jump, 1, "", done, false));
        finish_rebind(vec!["key:Escape".into()], &|_| 0.0);
        assert_eq!(binding_path(jump, 1, ""), "pad:South", "kept");
        assert_eq!(*got.borrow(), ["pad:North", ""]);
        assert!(!start_rebind(
            jump,
            0,
            "up",
            Callback::from_fn(|_: (String,)| {}),
            false
        ));
    }

    // M11-INP-06
    #[test]
    fn prompts_name_controls_as_the_device_shows_them() {
        assert_eq!(display_name_for("key:KeyW", PadStyle::Xbox), "W");
        assert_eq!(display_name_for("key:Space", PadStyle::Xbox), "Space");
        assert_eq!(display_name_for("mouse:Left", PadStyle::Xbox), "Left Mouse");
        assert_eq!(display_name_for("pad:South", PadStyle::Xbox), "A");
        assert_eq!(
            display_name_for("pad:South", PadStyle::PlayStation),
            "Cross"
        );
        assert_eq!(display_name_for("pad:South", PadStyle::Generic), "South");
        assert_eq!(
            pad_style(&crate::input::Device::Gamepad(
                "DualSense Wireless Controller".into()
            )),
            PadStyle::PlayStation
        );
        assert_eq!(pad_style(&crate::input::Device::Keyboard), PadStyle::Xbox);
    }

    // M11-INP-11
    #[test]
    fn a_stick_flick_performs_on_a_quick_push_and_values_take_interactions() {
        load(
            r#"{ "format": "platypus.inputactions", "version": 1, "maps": [ { "name": "P", "actions": [
              { "name": "Dodge", "type": "vector2", "interaction": { "type": "flick", "threshold": 0.8, "duration": 0.05 },
                "bindings": [ { "path": "pad:LeftStick" } ] },
              { "name": "Throttle", "type": "value", "interaction": "hold",
                "bindings": [ { "path": "pad:RightTrigger" } ] } ] } ] }"#,
        )
        .unwrap();
        let (dodge, throttle) = (find("P/Dodge"), find("P/Throttle"));
        let performed = counter(dodge, Phase::Performed);
        let canceled = counter(dodge, Phase::Canceled);
        // A quick push: rest, then all the way in one frame.
        frame(&[("pad:LeftStickX", 1.0)]);
        assert_eq!(performed.get(), 1);
        assert!(pressed_this_frame(dodge));
        assert!(value(dodge)[0] > 0.9, "the value still reads");
        frame(&[("pad:LeftStickX", 1.0)]);
        assert_eq!(performed.get(), 1, "once until it is back at rest");
        frame(&[]);
        // A slow lean: off rest, under the threshold past the time.
        for x in [0.4, 0.5, 0.6, 0.7, 1.0] {
            frame(&[("pad:LeftStickX", x)]);
        }
        assert_eq!((performed.get(), canceled.get()), (1, 1), "too slow");
        frame(&[]);
        // A value action with `hold`: performs after 0.4 s past half way.
        let held = counter(throttle, Phase::Performed);
        for _ in 0..30 {
            frame(&[("pad:RightTrigger", 0.8)]);
        }
        assert_eq!(held.get(), 1);
        assert!((value(throttle)[0] - 0.8).abs() < 1e-9);
        let text = to_json();
        assert!(text.contains(r#""type":"flick""#), "{text}");
    }

    // M11-INP-12
    #[test]
    fn a_rebind_with_modifiers_records_the_chord_and_a_plain_binding_steps_aside() {
        load(
            r#"{ "format": "platypus.inputactions", "version": 1, "maps": [ { "name": "P", "actions": [
              { "name": "Reload", "type": "button", "bindings": [ { "path": "key:KeyR" } ] },
              { "name": "Respawn", "type": "button", "bindings": [ { "path": "key:KeyX" } ] } ] } ] }"#,
        )
        .unwrap();
        let (reload, respawn) = (find("P/Reload"), find("P/Respawn"));
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        let done = Callback::from_fn(move |(p,): (String,)| g.borrow_mut().push(p));
        assert!(start_rebind(respawn, 0, "", done, true));
        let ctrl = |p: &str| if p == "key:ControlLeft" { 1.0 } else { 0.0 };
        finish_rebind(vec!["key:ControlLeft".into()], &ctrl);
        assert!(rebinding(), "a modifier alone waits for the key");
        finish_rebind(vec!["key:KeyR".into()], &ctrl);
        assert_eq!(*got.borrow(), ["key:KeyR"]);
        assert_eq!(
            binding_modifiers(respawn, 0),
            ["key:ControlLeft|key:ControlRight"]
        );
        assert_eq!(binding_display_name(respawn, 0, ""), "Ctrl+R");
        // R alone reloads; Ctrl+R respawns and R steps aside.
        frame(&[("key:KeyR", 1.0)]);
        assert!(is_pressed(reload) && !is_pressed(respawn));
        frame(&[]);
        frame(&[("key:KeyR", 1.0), ("key:ControlRight", 1.0)]);
        assert!(is_pressed(respawn));
        assert!(!is_pressed(reload), "the plain binding steps aside");
        frame(&[]);
        // The chord is kept with the overrides.
        let saved = save_overrides();
        load(&to_json()).unwrap();
        assert!(binding_modifiers(respawn, 0).is_empty());
        assert!(load_overrides(&saved));
        assert_eq!(binding_display_name(respawn, 0, ""), "Ctrl+R");
        assert!(set_modifiers(respawn, 0, &[]));
        assert_eq!(binding_display_name(respawn, 0, ""), "R");
    }

    // M11-INP-07
    #[test]
    fn files_round_trip_and_bad_files_are_refused() {
        load(FILE).unwrap();
        let again = to_json();
        load(&again).unwrap();
        assert_eq!(to_json(), again);
        assert!(load(r#"{"format": "other"}"#).is_err());
        assert!(load(r#"{"format": "platypus.inputactions", "maps": [{"name": "P", "actions": [{"name": "A", "type": "nope"}]}]}"#).is_err());
        assert!(load(r#"{"format": "platypus.inputactions", "maps": [{"name": "P", "actions": [{"name": "A", "bindings": [{"up": "key:KeyW"}]}]}]}"#).is_err());
    }

    // M11-INP-10
    #[test]
    fn chords_need_their_modifiers_and_a_hold_performs_after_its_time() {
        load(
            r#"{ "format": "platypus.inputactions", "version": 1, "maps": [ { "name": "P", "actions": [
              { "name": "Save", "type": "button", "bindings": [
                { "path": "key:KeyS", "modifiers": ["key:ControlLeft|key:ControlRight"] } ] },
              { "name": "Charge", "type": "button", "interaction": { "type": "hold", "duration": 0.05 },
                "bindings": [ { "path": "key:KeyC" } ] } ] } ] }"#,
        )
        .unwrap();
        let (save, charge) = (find("P/Save"), find("P/Charge"));
        frame(&[("key:KeyS", 1.0)]);
        assert!(!is_pressed(save), "S alone is not the chord");
        frame(&[("key:KeyS", 1.0), ("key:ControlRight", 1.0)]);
        assert!(pressed_this_frame(save), "either Control with S");
        frame(&[]);
        // Frames of 1/60 s: 0.05 s has passed by the fourth, and the hold performs then.
        let performed = counter(charge, Phase::Performed);
        frame(&[("key:KeyC", 1.0)]);
        frame(&[("key:KeyC", 1.0)]);
        assert!(!is_pressed(charge) && performed.get() == 0);
        frame(&[("key:KeyC", 1.0)]);
        frame(&[("key:KeyC", 1.0)]);
        assert!(
            is_pressed(charge) && performed.get() == 1,
            "performed once, held since"
        );
        frame(&[]);
        assert!(released_this_frame(charge));
        // The file keeps both.
        let text = to_json();
        assert!(
            text.contains(r#""modifiers":["key:ControlLeft|key:ControlRight"]"#),
            "{text}"
        );
        assert!(
            text.contains(r#""interaction":{"duration":0.05,"type":"hold"}"#),
            "{text}"
        );
    }

    // M11-INP-08: the engine's controls read the input state the host reports.
    #[test]
    fn controls_read_keys_mouse_and_pads() {
        crate::input::reset();
        crate::input::key_down("KeyW", false);
        crate::input::mouse_button_event(0, true);
        crate::input::gamepad_connected(1, "Xbox Wireless Controller");
        crate::input::gamepad_button(1, "South", 1.0);
        crate::input::gamepad_axis(1, "LeftStickX", -0.75);
        crate::input::mouse_delta(4.0, -2.0);
        crate::input::tick();
        assert_eq!(crate::input::control("key:KeyW"), 1.0);
        assert_eq!(crate::input::control("key:KeyX"), 0.0);
        assert_eq!(crate::input::control("mouse:Left"), 1.0);
        assert_eq!(crate::input::control("mouse:DeltaX"), 4.0);
        assert_eq!(crate::input::control("pad:South"), 1.0);
        assert_eq!(crate::input::control("pad:LeftStickX"), -0.75);
        assert_eq!(crate::input::control("nonsense"), 0.0);
        assert_eq!(
            crate::input::pressed_controls(),
            ["key:KeyW", "mouse:Left", "pad:South"]
        );
        assert_eq!(
            crate::input::last_device(),
            crate::input::Device::Gamepad("Xbox Wireless Controller".into())
        );
        crate::input::tick();
        assert!(
            crate::input::pressed_controls().is_empty(),
            "presses last one frame"
        );
        crate::input::reset();
    }
}
