// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Terrain panel (`M11-TER-06`): a `.terrain` file opened from the Project browser, shown as a
// map seen from above (32 x 32 cells: the ground's height, or the painted layer on top, holes
// black). Press and drag across the map with a brush: raise, lower, smooth or flatten the ground,
// paint one of the four layers, or cut and fill holes; radius and strength set how much. Save
// writes the file, which a game loads with `Terrain.load(path)`. The strokes are the engine's own
// (`Terrain.sculpt`, `paint`, `setHole`); the model is `terrain-edit.ts`.

import { Choice, TextInput } from "./Inspector.tsx";
import { closeModal, pushModal } from "./modal.ts";
import { Button, Modal } from "./Modal.tsx";
import { BRUSHES, brushNamed, cellCentre, cellsUnder, heightColour, LAYER_COLOURS } from "./terrain-edit.ts";

const CELLS = 32;
const CELL_PX = 12;

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <box className="platypus-inspector-row">
      <Text className="platypus-inspector-label">{label}</Text>
      <box className="platypus-inspector-value">{children}</box>
    </box>
  );
}

function TerrainForm({ path, done }: { path: string; done: () => void }) {
  const [terrain] = useState<Terrain>(() => Terrain.fromJson(Editor.readText(path)));
  const [, setVersion] = useState(0);
  const [brush, setBrush] = useState("Raise");
  const [radius, setRadius] = useState(6);
  const [strength, setStrength] = useState(0.5);
  const [message, setMessage] = useState("");
  const drawing = useRef(false);
  const close = (): void => {
    terrain.gameObject.destroy();
    done();
  };
  const stroke = (a: number, b: number): void => {
    const c = cellCentre(a, b, CELLS, terrain.width, terrain.length);
    const base = terrain.gameObject.transform.position;
    const x = base.x + c[0];
    const z = base.z + c[1];
    const kind = brushNamed(brush);
    if (kind.kind === "sculpt") {
      terrain.sculpt(x, z, radius, strength, kind.mode);
    } else if (kind.kind === "paint") {
      if (terrain.layerAt(x, z, 1) === 0 && terrain.layerAt(x, z, kind.layer) === 0) terrain.useLayers([], [4]);
      terrain.paint(x, z, radius, kind.layer, strength);
    } else {
      const cells = cellsUnder(c[0], c[1], radius, terrain.resolution, terrain.width, terrain.length);
      for (let j = cells[1]; j <= cells[3]; j++) {
        for (let i = cells[0]; i <= cells[2]; i++) terrain.setHole(i, j, kind.kind === "hole");
      }
      terrain.rebuild();
    }
    setVersion((v) => v + 1);
  };
  // The map's height range, for its colours.
  let low = Infinity;
  let high = -Infinity;
  const heights: number[] = [];
  for (let b = 0; b < CELLS; b++) {
    for (let a = 0; a < CELLS; a++) {
      const c = cellCentre(a, b, CELLS, terrain.width, terrain.length);
      const h = terrain.heightAt(c[0], c[1]);
      heights.push(h);
      low = Math.min(low, h);
      high = Math.max(high, h);
    }
  }
  const painting = brushNamed(brush).kind === "paint";
  const colourOf = (a: number, b: number): string => {
    const c = cellCentre(a, b, CELLS, terrain.width, terrain.length);
    const g = terrain.gridAt(c[0], c[1]);
    if (terrain.isHole(Math.floor(g[0]), Math.floor(g[1]))) return "black";
    if (painting) {
      let top = 0;
      for (let k = 1; k < 4; k++) {
        if (terrain.layerAt(c[0], c[1], k) > terrain.layerAt(c[0], c[1], top)) top = k;
      }
      return LAYER_COLOURS[top];
    }
    return heightColour(heights[b * CELLS + a], low, high);
  };
  const save = (): void => {
    if (Editor.writeText(path, terrain.toJson())) setMessage("Saved");
    else setMessage(Editor.lastError);
  };
  const rows: ReactNode[] = [];
  for (let b = 0; b < CELLS; b++) {
    const cells: ReactNode[] = [];
    for (let a = 0; a < CELLS; a++) {
      cells.push(
        <box
          key={`c${a}`}
          style={{ width: CELL_PX, height: CELL_PX, backgroundColor: colourOf(a, b) }}
          onPointerDown={() => {
            drawing.current = true;
            stroke(a, b);
          }}
          onPointerEnter={(e: PlatypusPointerEvent) => {
            if (drawing.current && e.buttons !== 0) stroke(a, b);
          }}
          onPointerUp={() => {
            drawing.current = false;
          }}
        />,
      );
    }
    rows.push(
      <box key={`r${b}`} style={{ flexDirection: "row" }}>
        {cells}
      </box>,
    );
  }
  return (
    <Modal title={`Terrain: ${path}`} width={CELLS * CELL_PX + 260} onCancel={close}>
      <box style={{ flexDirection: "row" }}>
        <box style={{ flexDirection: "column" }}>{rows}</box>
        <box className="platypus-settings" style={{ flexGrow: 1, marginLeft: 12 }}>
          <Row label="Brush">
            <Choice value={brush} title="brush" options={BRUSHES.map((b) => b.name)} onChange={(v) => setBrush(v)} />
          </Row>
          <Row label="Radius (m)">
            <TextInput
              value={`${radius}`}
              onCommit={(v) => {
                const r = parseFloat(v);
                if (r > 0) setRadius(r);
              }}
            />
          </Row>
          <Row label="Strength">
            <TextInput
              value={`${strength}`}
              onCommit={(v) => {
                const s = parseFloat(v);
                if (s > 0) setStrength(s);
              }}
            />
          </Row>
          <Row label="Size">
            <Text>{`${terrain.width} x ${terrain.length} m, ${terrain.resolution} cells`}</Text>
          </Row>
        </box>
      </box>
      <Text className="platypus-modal-problem">{message}</Text>
      <box className="platypus-modal-buttons">
        <Button label="Save" onClick={save} />
        <box style={{ flexGrow: 1 }} />
        <Button label="Close" primary onClick={close} />
      </box>
    </Modal>
  );
}

/** Shows the Terrain panel for the project file `path` until closed. */
export function terrainEditor(path: string): void {
  let id = 0;
  id = pushModal(() => <TerrainForm path={path} done={() => closeModal(id)} />);
}

/** Makes a new terrain file in `dir` (flat, 100 m square, 64 cells a side); its path, "" when it
 * failed. */
export function newTerrainFile(dir: string): string {
  const path = Editor.freeName(dir, "New Terrain.terrain");
  if (!path) return "";
  const t = Terrain.create(100, 100, 64);
  const text = t.toJson();
  t.gameObject.destroy();
  if (!Editor.writeText(path, text)) return "";
  Editor.ensureMeta(path);
  return path;
}
