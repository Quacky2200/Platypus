// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Timeline panel's model (editor/src/timeline-edit.ts).

import {
  addKey,
  blendOf,
  newTimeline,
  newTrack,
  parseTimeline,
  setBlend,
  timelineLength,
  timelineText,
  trackSummary,
} from "../src/timeline-edit.ts";
import { eq, report, same, test, yes } from "./check.ts";

export function run(): string {
  test("a new timeline gets tracks, keys in order and blends", () => {
    const t = newTimeline();
    const pos = newTrack("position", "Hero");
    t.tracks.push(pos);
    eq(pos.keys.length, 1, "one key at the start");
    eq(addKey(pos, 2), 1, "a key at 2 s goes last");
    eq(addKey(pos, 1), 1, "a key at 1 s goes between");
    eq(pos.keys[2].time, 2, "kept in time order");
    same(trackSummary(pos), "position Hero: 3 keys to 2 s", "the list's line");
    t.tracks.push(newTrack("event", "ignored"));
    same(t.tracks[1].object, "", "events name no object");
    same(trackSummary(t.tracks[1]), "event: event at 0 s", "an event's line");
    eq(timelineLength(t), 2, "as long as its last key");
    t.duration = 5;
    eq(timelineLength(t), 5, "unless set");
    setBlend(t, "Hero", 0.5, 0);
    eq(blendOf(t, "Hero").blendIn, 0.5, "blended in");
    setBlend(t, "Hero", 0, 0);
    eq(t.blends.length, 0, "zeros remove it");
  });

  test("a file round-trips: rotations as Euler or quaternion, unknown tracks left out", () => {
    const text = `{
      "duration": 4, "speed": 2, "looping": true,
      "tracks": [
        { "type": "rotation", "object": "Stage/Door", "keys": [{ "time": 0, "euler": [0, 90, 0] }, { "time": 1, "value": [0, 0, 0, 1], "ease": "linear" }] },
        { "type": "clip", "object": "Hero", "clip": "Wave", "start": 1, "end": 3, "speed": 0.5 },
        { "type": "state", "object": "Hero", "state": "Run", "time": 2 },
        { "type": "sound", "time": 0.5, "path": "door.ogg", "volume": 0.8 },
        { "type": "teleport", "object": "Hero" }
      ],
      "blends": [{ "object": "Hero", "in": 0.25, "out": 0.5 }]
    }`;
    const t = parseTimeline(text);
    yes(t !== null, "parsed");
    if (t === null) return;
    eq(t.tracks.length, 4, "the unknown track is left out");
    same(t.tracks[0].keys[0].value, "0, 90, 0", "Euler degrees as text");
    same(t.tracks[0].keys[1].value, "0, 0, 0, 1", "a quaternion as text");
    same(t.tracks[1].clip, "Wave", "the clip's name");
    eq(t.tracks[1].speed, 0.5, "its speed");
    yes(t.looping, "looping");
    eq(blendOf(t, "Hero").blendOut, 0.5, "the blend");
    const saved = timelineText(t);
    yes(saved.includes(`"euler": [0, 90, 0]`), "three numbers save as Euler");
    yes(saved.includes(`"value": [0, 0, 0, 1], "ease": "linear"`), "four as a quaternion, with its ease");
    const again = parseTimeline(saved);
    yes(again !== null && timelineText(again) === saved, "saved, loaded and saved again: the same text");
    yes(parseTimeline("not json") === null, "not JSON: null");
  });

  return report();
}
