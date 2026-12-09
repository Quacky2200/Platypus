// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The `.timeline` file (`M11-TL-04`): JSON naming objects by name or by a path of names from a
//! root, and clips by name, so a cutscene saved in the editor loads into the scene it was made for.
//!
//! ```json
//! { "duration": 4, "speed": 1, "looping": false,
//!   "tracks": [
//!     { "type": "position", "object": "Hero", "keys": [{ "time": 0, "value": [0, 0, 0], "ease": "linear" }] },
//!     { "type": "rotation", "object": "Stage/Door", "keys": [{ "time": 1, "euler": [0, 90, 0] }] },
//!     { "type": "active", "object": "ShotA", "start": 0, "end": 2 },
//!     { "type": "clip", "object": "Hero", "clip": "Wave", "start": 1, "end": 3, "speed": 1 },
//!     { "type": "state", "object": "Hero", "state": "Run", "time": 3 },
//!     { "type": "sound", "time": 0.5, "path": "sounds/door.ogg", "volume": 1 },
//!     { "type": "event", "time": 4, "name": "done" } ],
//!   "blends": [{ "object": "Hero", "in": 0.5, "out": 0.5 }] }
//! ```
//!
//! A rotation key is a quaternion (`value`, four numbers) or Euler angles in degrees (`euler`).

use platypus_animation::{ClipId, with_world};
use platypus_math::{Q, V3, q, v3};
use platypus_scene::ObjectId;
use serde_json::{Map, Value, json};

use super::{Blend, TimelineData, Track};
use crate::animation::ClipRef;
use crate::tween::{Ease, tween_api};

/// What a file holds, ready for a new timeline.
pub(super) struct Parsed {
    pub tracks: Vec<Track>,
    pub blends: Vec<Blend>,
    pub duration: f64,
    pub speed: f64,
    pub looping: bool,
}

fn num(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn numbers(v: Option<&Value>) -> Vec<f64> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default()
}

fn ease(v: &Value) -> Ease {
    tween_api::ease_parse(text(v, "ease")).unwrap_or(Ease::InOutSine)
}

/// The object a file names: a single name anywhere in the scene, or a path from a root.
fn object(path: &str) -> Option<ObjectId> {
    platypus_scene::api::with_scene(|s| {
        let names: Vec<&str> = path.split('/').filter(|n| !n.is_empty()).collect();
        match names.as_slice() {
            [] => None,
            [one] => s.find(one),
            [first, rest @ ..] => {
                let mut at = s
                    .roots()
                    .iter()
                    .copied()
                    .find(|r| s.name(*r) == Some(*first))?;
                for n in rest {
                    at = s
                        .children(at)
                        .iter()
                        .copied()
                        .find(|c| s.name(*c) == Some(*n))?;
                }
                Some(at)
            }
        }
    })
    .flatten()
}

/// How a file names `o`: its name when that finds it, else its path from its root.
fn path_of(o: ObjectId) -> String {
    platypus_scene::api::with_scene(|s| {
        let name = s.name(o).unwrap_or("");
        if s.find(name) == Some(o) {
            return name.to_owned();
        }
        let mut names = vec![name];
        let mut at = o;
        while let Some(p) = s.parent(at) {
            names.push(s.name(p).unwrap_or(""));
            at = p;
        }
        names.reverse();
        names.join("/")
    })
    .unwrap_or_default()
}

fn clip_named(name: &str) -> Option<ClipRef> {
    with_world(|w| {
        (1u32..)
            .map(ClipId)
            .take_while(|id| w.clip(*id).is_some())
            .find(|id| w.clip(*id).is_some_and(|c| c.name == name))
            .map(|id| ClipRef(u64::from(id.0)))
    })
}

/// Reads a file. A track whose object or clip can't be found is left out and logged; a file that
/// isn't JSON is an error.
pub(super) fn parse(source: &str) -> Result<Parsed, String> {
    let root: Value = serde_json::from_str(source).map_err(|e| format!("not JSON: {e}"))?;
    let mut tracks = Vec::new();
    let find = |t: &Value| {
        let name = text(t, "object");
        let o = object(name);
        if o.is_none() {
            eprintln!("Timeline: no object {name:?}; its track is left out");
        }
        o
    };
    for t in root
        .get("tracks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let keys = || {
            t.get("keys")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let track = match text(t, "type") {
            "position" => find(t).map(|o| {
                let keys = keys()
                    .filter_map(|k| match numbers(k.get("value")).as_slice() {
                        [x, y, z] => Some((num(k, "time", 0.0).max(0.0), v3(*x, *y, *z), ease(k))),
                        _ => None,
                    })
                    .collect();
                Track::Position(o, sorted(keys))
            }),
            "rotation" => find(t).map(|o| {
                let keys = keys()
                    .filter_map(|k| {
                        let r = match (
                            numbers(k.get("value")).as_slice(),
                            numbers(k.get("euler")).as_slice(),
                        ) {
                            ([x, y, z, w], _) => q(*x, *y, *z, *w),
                            (_, [x, y, z]) => Q::euler(*x, *y, *z),
                            _ => return None,
                        };
                        Some((num(k, "time", 0.0).max(0.0), r, ease(k)))
                    })
                    .collect();
                Track::Rotation(o, sorted(keys))
            }),
            "active" => find(t).map(|o| {
                let start = num(t, "start", 0.0);
                Track::Active(o, start, num(t, "end", start).max(start))
            }),
            "clip" => find(t).and_then(|o| {
                let name = text(t, "clip");
                let Some(clip) = clip_named(name) else {
                    eprintln!("Timeline: no clip {name:?}; its track is left out");
                    return None;
                };
                let start = num(t, "start", 0.0).max(0.0);
                Some(Track::Clip(
                    o,
                    clip,
                    start,
                    num(t, "end", start).max(start),
                    num(t, "speed", 1.0),
                ))
            }),
            "state" => find(t).map(|o| {
                Track::State(o, text(t, "state").to_owned(), num(t, "time", 0.0).max(0.0))
            }),
            "sound" => Some(Track::Sound(
                num(t, "time", 0.0).max(0.0),
                text(t, "path").to_owned(),
                num(t, "volume", 1.0),
            )),
            "event" => Some(Track::Named(
                num(t, "time", 0.0).max(0.0),
                text(t, "name").to_owned(),
            )),
            other => {
                eprintln!("Timeline: unknown track type {other:?}");
                None
            }
        };
        tracks.extend(track);
    }
    let blends = root
        .get("blends")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|b| {
            Some(Blend {
                object: find(b)?,
                blend_in: num(b, "in", 0.0).max(0.0),
                blend_out: num(b, "out", 0.0).max(0.0),
                rest: None,
            })
        })
        .collect();
    Ok(Parsed {
        tracks,
        blends,
        duration: root
            .get("duration")
            .and_then(Value::as_f64)
            .map_or(f64::NAN, |d| d.max(0.0)),
        speed: num(&root, "speed", 1.0).max(0.0),
        looping: root
            .get("looping")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn sorted<T>(mut keys: Vec<(f64, T, Ease)>) -> Vec<(f64, T, Ease)> {
    keys.sort_by(|a, b| a.0.total_cmp(&b.0));
    keys
}

fn key(time: f64, value: Value, e: Ease) -> Value {
    json!({ "time": time, "value": value, "ease": tween_api::ease_name(e) })
}

fn vector(p: V3) -> Value {
    json!([p.x, p.y, p.z])
}

/// The file of a timeline. Events given as functions aren't saved (only named events are).
pub(super) fn write(d: &TimelineData) -> String {
    let tracks: Vec<Value> = d
        .tracks
        .iter()
        .filter_map(|t| {
            Some(match t {
                Track::Position(o, keys) => json!({
                    "type": "position",
                    "object": path_of(*o),
                    "keys": keys.iter().map(|k| key(k.0, vector(k.1), k.2)).collect::<Vec<_>>(),
                }),
                Track::Rotation(o, keys) => json!({
                    "type": "rotation",
                    "object": path_of(*o),
                    "keys": keys
                        .iter()
                        .map(|k| key(k.0, json!([k.1.x, k.1.y, k.1.z, k.1.w]), k.2))
                        .collect::<Vec<_>>(),
                }),
                Track::Active(o, start, end) => json!({
                    "type": "active", "object": path_of(*o), "start": start, "end": end,
                }),
                Track::Clip(o, clip, start, end, speed) => json!({
                    "type": "clip", "object": path_of(*o), "clip": clip.name(),
                    "start": start, "end": end, "speed": speed,
                }),
                Track::State(o, state, time) => json!({
                    "type": "state", "object": path_of(*o), "state": state, "time": time,
                }),
                Track::Sound(time, path, volume) => json!({
                    "type": "sound", "time": time, "path": path, "volume": volume,
                }),
                Track::Named(time, name) => json!({ "type": "event", "time": time, "name": name }),
                Track::Event(..) => return None,
            })
        })
        .collect();
    let mut root = Map::new();
    if !d.duration.is_nan() {
        root.insert("duration".into(), json!(d.duration));
    }
    root.insert("speed".into(), json!(d.speed));
    root.insert("looping".into(), json!(d.looping));
    root.insert("tracks".into(), Value::Array(tracks));
    if !d.blends.is_empty() {
        let blends = d
            .blends
            .iter()
            .map(|b| json!({ "object": path_of(b.object), "in": b.blend_in, "out": b.blend_out }))
            .collect();
        root.insert("blends".into(), Value::Array(blends));
    }
    serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default()
}
