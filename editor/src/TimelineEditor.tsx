// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Timeline panel (`M11-TL-05`): a `.timeline` file opened from the Project browser. The list on
// the left is its tracks (position and rotation keys, activations, clips, Animator states, sounds,
// named events); the form on the right edits the selected one, its keys and its object's blend
// with gameplay. Objects and clips are typed by name ("Hero", or "Stage/Door" from a root). Save
// writes the file, which a game plays with `Timeline.load(path)`; the model is `timeline-edit.ts`.

import { Choice, TextInput } from "./Inspector.tsx";
import { closeModal, pushModal } from "./modal.ts";
import { Button, Modal } from "./Modal.tsx";
import {
  addKey,
  blendOf,
  hasObject,
  newTimeline,
  newTrack,
  parseTimeline,
  setBlend,
  sortKeys,
  type TimelineDoc,
  type TimelineTrack,
  timelineLength,
  timelineText,
  TRACK_TYPES,
  trackSummary,
} from "./timeline-edit.ts";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <box className="platypus-inspector-row">
      <Text className="platypus-inspector-label">{label}</Text>
      <box className="platypus-inspector-value">{children}</box>
    </box>
  );
}

/** A number field: commits only numbers at or above `min`. */
function NumberField({ value, min, onCommit }: { value: number; min: number; onCommit: (v: number) => void }) {
  return (
    <TextInput
      value={`${value}`}
      onCommit={(v) => {
        const n = parseFloat(v);
        if (Number.isFinite(n) && n >= min) onCommit(n);
      }}
    />
  );
}

/** The fields of one track. */
function TrackForm({ doc, track, changed }: { doc: TimelineDoc; track: TimelineTrack; changed: () => void }) {
  const rows: ReactNode[] = [];
  if (hasObject(track.type)) {
    rows.push(
      <Row key="object" label="Object">
        <TextInput
          value={track.object}
          onCommit={(v) => {
            track.object = v.trim();
            changed();
          }}
        />
      </Row>,
    );
  }
  const span = track.type === "active" || track.type === "clip";
  if (span) {
    rows.push(
      <Row key="start" label="Start (s)">
        <NumberField value={track.start} min={0} onCommit={(v) => ((track.start = v), changed())} />
      </Row>,
      <Row key="end" label="End (s)">
        <NumberField value={track.end} min={track.start} onCommit={(v) => ((track.end = v), changed())} />
      </Row>,
    );
  } else if (track.type !== "position" && track.type !== "rotation") {
    rows.push(
      <Row key="time" label="Time (s)">
        <NumberField value={track.time} min={0} onCommit={(v) => ((track.time = v), changed())} />
      </Row>,
    );
  }
  if (track.type === "clip") {
    rows.push(
      <Row key="clip" label="Clip">
        <TextInput value={track.clip} onCommit={(v) => ((track.clip = v.trim()), changed())} />
      </Row>,
      <Row key="speed" label="Speed">
        <NumberField value={track.speed} min={0} onCommit={(v) => ((track.speed = v), changed())} />
      </Row>,
    );
  }
  if (track.type === "state") {
    rows.push(
      <Row key="state" label="State">
        <TextInput value={track.state} onCommit={(v) => ((track.state = v.trim()), changed())} />
      </Row>,
    );
  }
  if (track.type === "sound") {
    rows.push(
      <Row key="path" label="Sound file">
        <TextInput value={track.path} onCommit={(v) => ((track.path = v.trim()), changed())} />
      </Row>,
      <Row key="volume" label="Volume">
        <NumberField value={track.volume} min={0} onCommit={(v) => ((track.volume = v), changed())} />
      </Row>,
    );
  }
  if (track.type === "event") {
    rows.push(
      <Row key="name" label="Name">
        <TextInput value={track.name} onCommit={(v) => ((track.name = v.trim()), changed())} />
      </Row>,
    );
  }
  if (track.type === "position" || track.type === "rotation") {
    const label = track.type === "position" ? "x, y, z" : "Euler x, y, z";
    track.keys.forEach((k, i) => {
      rows.push(
        <box key={`k${i}`} style={{ flexDirection: "row", alignItems: "center" }}>
          <box style={{ width: 60 }}>
            <NumberField
              value={k.time}
              min={0}
              onCommit={(v) => {
                k.time = v;
                sortKeys(track, i);
                changed();
              }}
            />
          </box>
          <box style={{ flexGrow: 1, marginLeft: 4 }}>
            <TextInput value={k.value} onCommit={(v) => ((k.value = v), changed())} />
          </box>
          <box style={{ width: 90, marginLeft: 4 }}>
            <TextInput value={k.ease} onCommit={(v) => ((k.ease = v.trim()), changed())} />
          </box>
          <Button
            label="x"
            onClick={() => {
              track.keys.splice(i, 1);
              changed();
            }}
          />
        </box>,
      );
    });
    rows.push(
      <Text key="keyhelp" className="platypus-inspector-label">{`Keys: time, ${label}, ease (inOutSine when empty)`}</Text>,
      <Button
        key="addkey"
        label="Add key"
        onClick={() => {
          addKey(track, trackEndOf(track) + 1);
          changed();
        }}
      />,
    );
    const b = blendOf(doc, track.object);
    rows.push(
      <Row key="bin" label="Blend in (s)">
        <NumberField value={b.blendIn} min={0} onCommit={(v) => (setBlend(doc, track.object, v, b.blendOut), changed())} />
      </Row>,
      <Row key="bout" label="Blend out (s)">
        <NumberField value={b.blendOut} min={0} onCommit={(v) => (setBlend(doc, track.object, b.blendIn, v), changed())} />
      </Row>,
    );
  }
  return <box className="platypus-settings">{rows}</box>;
}

function trackEndOf(t: TimelineTrack): number {
  let end = 0;
  for (const k of t.keys) end = Math.max(end, k.time);
  return end;
}

function TimelineForm({ path, done }: { path: string; done: () => void }) {
  const [doc] = useState<TimelineDoc>(() => parseTimeline(Editor.readText(path)) ?? newTimeline());
  const [, setVersion] = useState(0);
  const [selected, setSelected] = useState(0);
  const [adding, setAdding] = useState("position");
  const [message, setMessage] = useState("");
  const changed = (): void => setVersion((v) => v + 1);
  const save = (): void => {
    if (Editor.writeText(path, timelineText(doc))) setMessage("Saved");
    else setMessage(Editor.lastError);
  };
  const current = selected < doc.tracks.length ? doc.tracks[selected] : null;
  const list = doc.tracks.map((t, i) => (
    <box
      key={`t${i}`}
      className={i === selected ? "platypus-timeline-track selected" : "platypus-timeline-track"}
      onClick={() => setSelected(i)}
    >
      <Text>{trackSummary(t)}</Text>
    </box>
  ));
  return (
    <Modal title={`Timeline: ${path}`} width={760} onCancel={done}>
      <box style={{ flexDirection: "row" }}>
        <box style={{ flexDirection: "column", width: 320 }}>
          {list}
          <box style={{ flexDirection: "row", marginTop: 8 }}>
            <Choice value={adding} title="track type" options={TRACK_TYPES} onChange={(v) => setAdding(v)} />
            <Button
              label="Add track"
              onClick={() => {
                const object = current !== null ? current.object : "";
                doc.tracks.push(newTrack(adding, object));
                setSelected(doc.tracks.length - 1);
                changed();
              }}
            />
            <Button
              label="Remove"
              onClick={() => {
                if (current === null) return;
                doc.tracks.splice(selected, 1);
                setSelected(Math.max(0, selected - 1));
                changed();
              }}
            />
          </box>
          <Row label="Length">
            <Text>{`${timelineLength(doc)} s`}</Text>
          </Row>
          <Row label="Duration (s)">
            <TextInput
              value={doc.duration >= 0 ? `${doc.duration}` : ""}
              onCommit={(v) => {
                const d = parseFloat(v);
                doc.duration = Number.isFinite(d) && d >= 0 ? d : -1;
                changed();
              }}
            />
          </Row>
          <Row label="Speed">
            <NumberField value={doc.speed} min={0} onCommit={(v) => ((doc.speed = v), changed())} />
          </Row>
          <Row label="Looping">
            <Choice
              value={doc.looping ? "yes" : "no"}
              title="looping"
              options={["no", "yes"]}
              onChange={(v) => ((doc.looping = v === "yes"), changed())}
            />
          </Row>
        </box>
        <box style={{ flexGrow: 1, marginLeft: 12 }}>
          {current !== null ? <TrackForm doc={doc} track={current} changed={changed} /> : <Text>No tracks yet.</Text>}
        </box>
      </box>
      <Text className="platypus-modal-problem">{message}</Text>
      <box className="platypus-modal-buttons">
        <Button label="Save" onClick={save} />
        <box style={{ flexGrow: 1 }} />
        <Button label="Close" primary onClick={done} />
      </box>
    </Modal>
  );
}

/** Shows the Timeline panel for the project file `path` until closed. */
export function timelineEditor(path: string): void {
  let id = 0;
  id = pushModal(() => <TimelineForm path={path} done={() => closeModal(id)} />);
}

/** Makes a new, empty timeline file in `dir`; its path, "" when it failed. */
export function newTimelineFile(dir: string): string {
  const path = Editor.freeName(dir, "New Timeline.timeline");
  if (!path) return "";
  if (!Editor.writeText(path, timelineText(newTimeline()))) return "";
  Editor.ensureMeta(path);
  return path;
}
