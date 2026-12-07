// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Shader Graph panel (`M11-SHD-07`): a `.shadergraph` file opened from the Project browser,
// as a form. Properties and textures at the top, then the nodes in order (each a type and its
// inputs: a node, property or input name, or numbers), then what feeds each output. Save writes
// the file; a material whose `shader` names it draws with it (the engine compiles the graph and
// reloads it when the file changes). The model is `shader-graph.ts`.

import { Choice, TextInput } from "./Inspector.tsx";
import { closeModal, pushModal } from "./modal.ts";
import { Button, Modal } from "./Modal.tsx";
import {
  addNode,
  type Graph,
  graphText,
  newGraph,
  NODE_INPUTS,
  NODE_TYPES,
  OUTPUTS,
  parseGraph,
  removeNode,
  renameNode,
  setNodeType,
  unknownInputs,
} from "./shader-graph.ts";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <box className="platypus-inspector-row">
      <Text className="platypus-inspector-label">{label}</Text>
      <box className="platypus-inspector-value">{children}</box>
    </box>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <box className="platypus-inspector-section">
      <box className="platypus-inspector-title">
        <Text>{title}</Text>
      </box>
      <box className="platypus-inspector-fields">{children}</box>
    </box>
  );
}

function GraphForm({ path, done }: { path: string; done: () => void }) {
  const [graph] = useState<Graph>(() => parseGraph(Editor.readText(path)) ?? newGraph());
  const [, setVersion] = useState(0);
  const [message, setMessage] = useState("");
  const changed = (): void => setVersion((v) => v + 1);
  const save = (): void => {
    const bad = unknownInputs(graph);
    if (Editor.writeText(path, graphText(graph))) {
      setMessage(bad.length > 0 ? `Saved; unknown inputs: ${bad.join(", ")}` : "Saved");
    } else {
      setMessage(Editor.lastError);
    }
  };
  return (
    <Modal title={`Shader Graph: ${path}`} width={680} onCancel={done}>
      <box className="platypus-settings">
        <Section title="Properties">
          {graph.properties.map((p, i) => (
            <Row key={`p${i}`} label={`Property ${i + 1}`}>
              <TextInput
                value={p.name}
                onCommit={(v) => {
                  p.name = v.trim();
                  changed();
                }}
              />
              <Choice
                value={p.type}
                title="type"
                options={["float", "color"]}
                onChange={(v) => {
                  p.type = v;
                  changed();
                }}
              />
              <Button
                label="Remove"
                onClick={() => {
                  graph.properties.splice(i, 1);
                  changed();
                }}
              />
            </Row>
          ))}
          <Button
            label="Add property"
            onClick={() => {
              graph.properties.push({ name: `value${graph.properties.length + 1}`, type: "float" });
              changed();
            }}
          />
        </Section>
        <Section title="Textures (Material.setTexture)">
          {graph.textures.map((t, i) => (
            <Row key={`t${i}`} label={`Texture ${i + 1}`}>
              <TextInput
                value={t}
                onCommit={(v) => {
                  graph.textures[i] = v.trim();
                  changed();
                }}
              />
              <Button
                label="Remove"
                onClick={() => {
                  graph.textures.splice(i, 1);
                  changed();
                }}
              />
            </Row>
          ))}
          {graph.textures.length < 2 ? (
            <Button
              label="Add texture"
              onClick={() => {
                graph.textures.push(`texture${graph.textures.length + 1}`);
                changed();
              }}
            />
          ) : null}
        </Section>
        <Section title="Nodes">
          {graph.nodes.map((n) => (
            <box key={n.id} className="platypus-inspector-fields">
              <Row label="Node">
                <TextInput
                  value={n.id}
                  onCommit={(v) => {
                    if (renameNode(graph, n.id, v.trim())) changed();
                  }}
                />
                <Choice
                  value={n.type}
                  title="type"
                  options={NODE_TYPES}
                  onChange={(v) => {
                    setNodeType(graph, n.id, v);
                    changed();
                  }}
                />
                <Button
                  label="Remove"
                  onClick={() => {
                    removeNode(graph, n.id);
                    changed();
                  }}
                />
              </Row>
              {(NODE_INPUTS[n.type] ?? []).map((input) => (
                <Row key={input} label={`  ${input}`}>
                  <TextInput
                    value={n.inputs[input] ?? ""}
                    onCommit={(v) => {
                      n.inputs[input] = v;
                      changed();
                    }}
                  />
                </Row>
              ))}
              {n.type === "sample" ? (
                <Row label="  texture">
                  <Choice
                    value={n.texture}
                    title="texture"
                    options={graph.textures.length > 0 ? graph.textures : [""]}
                    onChange={(v) => {
                      n.texture = v;
                      changed();
                    }}
                  />
                </Row>
              ) : null}
              {n.type === "swizzle" ? (
                <Row label="  channels">
                  <TextInput
                    value={n.channels}
                    onCommit={(v) => {
                      n.channels = v.trim();
                      changed();
                    }}
                  />
                </Row>
              ) : null}
            </box>
          ))}
          <Button
            label="Add node"
            onClick={() => {
              addNode(graph, "multiply");
              changed();
            }}
          />
        </Section>
        <Section title="Outputs">
          {OUTPUTS.map((o) => (
            <Row key={o} label={o}>
              <TextInput
                value={graph.outputs[o] ?? ""}
                onCommit={(v) => {
                  graph.outputs[o] = v;
                  changed();
                }}
              />
            </Row>
          ))}
        </Section>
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

/** Shows the Shader Graph panel for the project file `path` until closed. */
export function shaderGraph(path: string): void {
  let id = 0;
  id = pushModal(() => <GraphForm path={path} done={() => closeModal(id)} />);
}

/** Makes a new shader graph file in `dir` (an empty graph: the material's colour); its path, "" when it failed. */
export function newShaderGraphFile(dir: string): string {
  const path = Editor.freeName(dir, "New Shader Graph.shadergraph");
  if (!path || !Editor.writeText(path, graphText(newGraph()))) return "";
  Editor.ensureMeta(path);
  return path;
}
