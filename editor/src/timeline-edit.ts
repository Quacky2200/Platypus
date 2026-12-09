// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Timeline panel's model (`TimelineEditor.tsx`, `M11-TL-05`): a `.timeline` file (what the
// engine's `Timeline.load` reads, `platypus_engine_api/src/timeline/file.rs`) as plain data, edited
// by small steps and written back as JSON. Objects are names, or paths of names from a root
// ("Stage/Door"); clips are names. A key's value is text: "x, y, z" (a position, or a rotation as
// Euler degrees) or "x, y, z, w" (a rotation as a quaternion).

/** The kinds of track, in the menu's order. */
export const TRACK_TYPES: string[] = ["position", "rotation", "active", "clip", "state", "sound", "event"];

/** The track types that name an object. */
const WITH_OBJECT = ["position", "rotation", "active", "clip", "state"];

export interface TimelineKey {
  time: number;
  /** Numbers separated by commas. */
  value: string;
  /** A `Tween` ease name ("" for the default, `inOutSine`). */
  ease: string;
}

export interface TimelineTrack {
  type: string;
  object: string;
  /** `active` and `clip`: the span. */
  start: number;
  end: number;
  /** `state`, `sound` and `event`: the moment. */
  time: number;
  /** `clip` */
  clip: string;
  speed: number;
  /** `state` */
  state: string;
  /** `sound` */
  path: string;
  volume: number;
  /** `event` */
  name: string;
  /** `position` and `rotation` */
  keys: TimelineKey[];
}

export interface TimelineBlend {
  object: string;
  blendIn: number;
  blendOut: number;
}

export interface TimelineDoc {
  /** Seconds; negative: as long as its last track. */
  duration: number;
  speed: number;
  looping: boolean;
  tracks: TimelineTrack[];
  blends: TimelineBlend[];
}

/** An empty timeline. */
export function newTimeline(): TimelineDoc {
  return { duration: -1, speed: 1, looping: false, tracks: [], blends: [] };
}

/** A new track of `type` with a span or moment at 0..1 s and, for key tracks, one key at 0. */
export function newTrack(type: string, object: string): TimelineTrack {
  const keys: TimelineKey[] = [];
  if (type === "position") keys.push({ time: 0, value: "0, 0, 0", ease: "" });
  if (type === "rotation") keys.push({ time: 0, value: "0, 0, 0", ease: "" });
  return {
    type,
    object: WITH_OBJECT.includes(type) ? object : "",
    start: 0,
    end: 1,
    time: 0,
    clip: "",
    speed: 1,
    state: "",
    path: "",
    volume: 1,
    name: type === "event" ? "event" : "",
    keys,
  };
}

/** Does a track of this type name an object? */
export function hasObject(type: string): boolean {
  return WITH_OBJECT.includes(type);
}

function num(v: any, fallback: number): number {
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

function str(v: any): string {
  return typeof v === "string" ? v : "";
}

function numbersText(v: any): string {
  if (!Array.isArray(v)) return "";
  return v.map((x: any) => `${num(x, 0)}`).join(", ");
}

/** A timeline from a file's text; null when it isn't JSON. */
export function parseTimeline(text: string): TimelineDoc | null {
  let doc: any;
  try {
    doc = JSON.parse(text);
  } catch {
    return null;
  }
  if (doc === null || typeof doc !== "object") return null;
  const t = newTimeline();
  t.duration = num(doc.duration, -1);
  t.speed = num(doc.speed, 1);
  t.looping = doc.looping === true;
  for (const raw of doc.tracks ?? []) {
    const type = str(raw.type);
    if (!TRACK_TYPES.includes(type)) continue;
    const track = newTrack(type, str(raw.object));
    track.keys = [];
    for (const k of raw.keys ?? []) {
      const value = k.value !== undefined ? numbersText(k.value) : numbersText(k.euler);
      track.keys.push({ time: num(k.time, 0), value, ease: str(k.ease) });
    }
    track.start = num(raw.start, 0);
    track.end = num(raw.end, track.start);
    track.time = num(raw.time, 0);
    track.clip = str(raw.clip);
    track.speed = num(raw.speed, 1);
    track.state = str(raw.state);
    track.path = str(raw.path);
    track.volume = num(raw.volume, 1);
    track.name = str(raw.name);
    t.tracks.push(track);
  }
  for (const b of doc.blends ?? []) {
    t.blends.push({ object: str(b.object), blendIn: num(b.in, 0), blendOut: num(b.out, 0) });
  }
  return t;
}

/** A key's value text as JSON numbers, and how many there are. */
function valueNumbers(text: string): number[] {
  return text
    .split(",")
    .map((p) => p.trim())
    .filter((p) => p !== "")
    .map((p) => Number(p))
    .filter((n) => Number.isFinite(n));
}

function keyJson(type: string, k: TimelineKey): string {
  const n = valueNumbers(k.value);
  // A rotation of three numbers is Euler degrees; four, a quaternion.
  const field = type === "rotation" && n.length === 3 ? "euler" : "value";
  const ease = k.ease === "" ? "" : `, "ease": ${JSON.stringify(k.ease)}`;
  return `{ "time": ${k.time}, ${JSON.stringify(field)}: [${n.join(", ")}]${ease} }`;
}

function trackJson(t: TimelineTrack): string {
  const f = [`"type": ${JSON.stringify(t.type)}`];
  if (hasObject(t.type)) f.push(`"object": ${JSON.stringify(t.object)}`);
  if (t.type === "position" || t.type === "rotation") {
    f.push(`"keys": [${t.keys.map((k) => keyJson(t.type, k)).join(", ")}]`);
  } else if (t.type === "active") {
    f.push(`"start": ${t.start}`, `"end": ${t.end}`);
  } else if (t.type === "clip") {
    f.push(`"clip": ${JSON.stringify(t.clip)}`, `"start": ${t.start}`, `"end": ${t.end}`, `"speed": ${t.speed}`);
  } else if (t.type === "state") {
    f.push(`"state": ${JSON.stringify(t.state)}`, `"time": ${t.time}`);
  } else if (t.type === "sound") {
    f.push(`"time": ${t.time}`, `"path": ${JSON.stringify(t.path)}`, `"volume": ${t.volume}`);
  } else {
    f.push(`"time": ${t.time}`, `"name": ${JSON.stringify(t.name)}`);
  }
  return `    { ${f.join(", ")} }`;
}

/** The timeline as a file's text (JSON, as `Timeline.load` reads it). */
export function timelineText(t: TimelineDoc): string {
  const lines = ["{"];
  if (t.duration >= 0) lines.push(`  "duration": ${t.duration},`);
  lines.push(`  "speed": ${t.speed},`, `  "looping": ${t.looping},`);
  const tracks = t.tracks.map(trackJson);
  const blends = t.blends.map(
    (b) => `    { "object": ${JSON.stringify(b.object)}, "in": ${b.blendIn}, "out": ${b.blendOut} }`,
  );
  lines.push(`  "tracks": [${tracks.length > 0 ? `\n${tracks.join(",\n")}\n  ` : ""}],`);
  lines.push(`  "blends": [${blends.length > 0 ? `\n${blends.join(",\n")}\n  ` : ""}]`);
  lines.push("}", "");
  return lines.join("\n");
}

/** When a track's last moment is. */
export function trackEnd(t: TimelineTrack): number {
  if (t.type === "position" || t.type === "rotation") {
    let end = 0;
    for (const k of t.keys) end = Math.max(end, k.time);
    return end;
  }
  if (t.type === "active" || t.type === "clip") return t.end;
  return t.time;
}

/** How long the timeline plays: its duration if set, else its last track's end. */
export function timelineLength(t: TimelineDoc): number {
  if (t.duration >= 0) return t.duration;
  let end = 0;
  for (const track of t.tracks) end = Math.max(end, trackEnd(track));
  return end;
}

/** A track's line in the panel's list: what it is, on what, and when. */
export function trackSummary(t: TimelineTrack): string {
  const on = hasObject(t.type) ? ` ${t.object || "(no object)"}` : "";
  if (t.type === "position" || t.type === "rotation") {
    return `${t.type}${on}: ${t.keys.length} key${t.keys.length === 1 ? "" : "s"} to ${trackEnd(t)} s`;
  }
  if (t.type === "active") return `active${on}: ${t.start} to ${t.end} s`;
  if (t.type === "clip") return `clip${on}: ${t.clip || "(no clip)"} ${t.start} to ${t.end} s`;
  if (t.type === "state") return `state${on}: ${t.state || "(no state)"} at ${t.time} s`;
  if (t.type === "sound") return `sound: ${t.path || "(no file)"} at ${t.time} s`;
  return `event: ${t.name} at ${t.time} s`;
}

/** Adds a key to a key track at `time` (after its last key's value), keeping the keys in order;
 * the new key's index. */
export function addKey(t: TimelineTrack, time: number): number {
  const last = t.keys.length > 0 ? t.keys[t.keys.length - 1].value : "0, 0, 0";
  t.keys.push({ time, value: last, ease: "" });
  return sortKeys(t, t.keys.length - 1);
}

/** Puts a track's keys in time order; where the key that was at `index` went. */
export function sortKeys(t: TimelineTrack, index: number): number {
  const moving = t.keys[index];
  t.keys.sort((a, b) => a.time - b.time);
  return t.keys.indexOf(moving);
}

/** Sets (or, with both times 0, removes) the blend of `object`. */
export function setBlend(t: TimelineDoc, object: string, blendIn: number, blendOut: number): void {
  t.blends = t.blends.filter((b) => b.object !== object);
  if (blendIn > 0 || blendOut > 0) t.blends.push({ object, blendIn, blendOut });
}

/** The blend of `object` (zeros when it has none). */
export function blendOf(t: TimelineDoc, object: string): TimelineBlend {
  for (const b of t.blends) {
    if (b.object === object) return b;
  }
  return { object, blendIn: 0, blendOut: 0 };
}
