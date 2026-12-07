// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Shader Graph panel's model (`ShaderGraph.tsx`): a `.shadergraph` file (the engine's
// `platypus_render::world::shader_graph` compiles it into a material's shader) as plain data,
// edited by small steps, and written back as JSON. A node's inputs are text the panel shows as
// typed: a node or property name, a built-in input (`uv`, `time`, ...), a number or numbers
// separated by commas (`0.5, 1, 0`).

/** The inputs each node type takes, in order (the engine's `NODES`). */
export const NODE_INPUTS: Record<string, string[]> = {
  add: ["a", "b"],
  subtract: ["a", "b"],
  multiply: ["a", "b"],
  divide: ["a", "b"],
  mix: ["a", "b", "t"],
  power: ["a", "b"],
  min: ["a", "b"],
  max: ["a", "b"],
  step: ["edge", "x"],
  smoothstep: ["low", "high", "x"],
  sin: ["x"],
  cos: ["x"],
  fract: ["x"],
  floor: ["x"],
  abs: ["x"],
  saturate: ["x"],
  oneMinus: ["x"],
  negate: ["x"],
  length: ["x"],
  normalize: ["x"],
  dot: ["a", "b"],
  swizzle: ["x"],
  combine: ["x", "y", "z", "w"],
  noise: ["uv"],
  sample: ["uv"],
  fresnel: ["power"],
};

/** The node types, in the menu's order. */
export const NODE_TYPES: string[] = Object.keys(NODE_INPUTS);

/** What a graph can feed. */
export const OUTPUTS: string[] = ["albedo", "emission", "alpha", "smoothness", "metallic", "occlusion", "vertexOffset"];

/** The inputs every graph reads without a node. */
export const BUILTIN_INPUTS: string[] = ["uv", "world", "object", "normal", "view", "time", "color", "screen"];

export interface GraphProperty {
  name: string;
  /** `float` or `color`. */
  type: string;
}

export interface GraphNode {
  id: string;
  type: string;
  /** Each input's text, by input name. */
  inputs: Record<string, string>;
  /** `sample`: the texture; `swizzle`: the channels. */
  texture: string;
  channels: string;
}

export interface Graph {
  properties: GraphProperty[];
  textures: string[];
  nodes: GraphNode[];
  /** Each output's text (empty: not fed). */
  outputs: Record<string, string>;
}

/** An empty graph: albedo from the material's colour. */
export function newGraph(): Graph {
  const outputs: Record<string, string> = {};
  for (const o of OUTPUTS) outputs[o] = "";
  outputs.albedo = "color";
  return { properties: [], textures: [], nodes: [], outputs };
}

/** An input's text as the file's JSON: a list or number for numbers, else the name. */
export function inputJson(text: string): string {
  const t = text.trim();
  if (t === "") return "null";
  const parts = t.split(",").map((p) => p.trim());
  if (parts.every((p) => p !== "" && Number.isFinite(Number(p)))) {
    return parts.length === 1 ? `${Number(parts[0])}` : `[${parts.map((p) => `${Number(p)}`).join(", ")}]`;
  }
  return JSON.stringify(t);
}

/** An input's JSON value as the panel's text. */
function inputText(v: unknown): string {
  if (typeof v === "number") return `${v}`;
  if (typeof v === "string") return v;
  if (Array.isArray(v)) return v.map((x) => `${x}`).join(", ");
  return "";
}

/** A graph from a file's text; null when it isn't one. */
export function parseGraph(text: string): Graph | null {
  let doc: any;
  try {
    doc = JSON.parse(text);
  } catch {
    return null;
  }
  if (doc === null || doc.format !== "platypus.shadergraph") return null;
  const g = newGraph();
  g.outputs.albedo = "";
  for (const p of doc.properties ?? []) g.properties.push({ name: `${p.name ?? ""}`, type: p.type === "color" ? "color" : "float" });
  for (const t of doc.textures ?? []) g.textures.push(`${t}`);
  for (const n of doc.nodes ?? []) {
    const type = `${n.type ?? "add"}`;
    const inputs: Record<string, string> = {};
    for (const i of NODE_INPUTS[type] ?? []) inputs[i] = inputText(n[i]);
    g.nodes.push({ id: `${n.id ?? ""}`, type, inputs, texture: `${n.texture ?? ""}`, channels: `${n.channels ?? ""}` });
  }
  for (const o of OUTPUTS) g.outputs[o] = inputText(doc.outputs?.[o]);
  return g;
}

/** The graph as a file's text (JSON, as the engine reads it). */
export function graphText(g: Graph): string {
  const props = g.properties.map((p) => `    { "name": ${JSON.stringify(p.name)}, "type": ${JSON.stringify(p.type)} }`);
  const nodes = g.nodes.map((n) => {
    const fields = [`"id": ${JSON.stringify(n.id)}`, `"type": ${JSON.stringify(n.type)}`];
    for (const i of NODE_INPUTS[n.type] ?? []) fields.push(`${JSON.stringify(i)}: ${inputJson(n.inputs[i] ?? "")}`);
    if (n.type === "sample") fields.push(`"texture": ${JSON.stringify(n.texture)}`);
    if (n.type === "swizzle") fields.push(`"channels": ${JSON.stringify(n.channels || "xyzw")}`);
    return `    { ${fields.join(", ")} }`;
  });
  const outs = OUTPUTS.filter((o) => (g.outputs[o] ?? "").trim() !== "").map((o) => `${JSON.stringify(o)}: ${inputJson(g.outputs[o] ?? "")}`);
  return [
    "{",
    `  "format": "platypus.shadergraph",`,
    `  "version": 1,`,
    `  "properties": [${props.length > 0 ? `\n${props.join(",\n")}\n  ` : ""}],`,
    `  "textures": [${g.textures.map((t) => JSON.stringify(t)).join(", ")}],`,
    `  "nodes": [${nodes.length > 0 ? `\n${nodes.join(",\n")}\n  ` : ""}],`,
    `  "outputs": { ${outs.join(", ")} }`,
    "}",
    "",
  ].join("\n");
}

/** A node id not used yet (`n1`, `n2`, ...). */
export function freeId(g: Graph): string {
  let i = 1;
  while (g.nodes.some((n) => n.id === `n${i}`)) i++;
  return `n${i}`;
}

/** Adds a node of `type` with empty inputs; its id. */
export function addNode(g: Graph, type: string): string {
  const id = freeId(g);
  const inputs: Record<string, string> = {};
  for (const i of NODE_INPUTS[type] ?? []) inputs[i] = "";
  g.nodes.push({ id, type, inputs, texture: g.textures[0] ?? "", channels: "" });
  return id;
}

/** Changes a node's type, keeping the inputs both types have. */
export function setNodeType(g: Graph, id: string, type: string): void {
  const n = g.nodes.find((x) => x.id === id);
  if (!n) return;
  const inputs: Record<string, string> = {};
  for (const i of NODE_INPUTS[type] ?? []) inputs[i] = n.inputs[i] ?? "";
  n.type = type;
  n.inputs = inputs;
}

/** Renames a node and everything that reads it. */
export function renameNode(g: Graph, from: string, to: string): boolean {
  if (to === "" || to === from || g.nodes.some((n) => n.id === to)) return false;
  for (const n of g.nodes) {
    if (n.id === from) n.id = to;
    for (const k of Object.keys(n.inputs)) if (n.inputs[k] === from) n.inputs[k] = to;
  }
  for (const o of OUTPUTS) if (g.outputs[o] === from) g.outputs[o] = to;
  return true;
}

/** Removes a node; inputs and outputs that read it are emptied. */
export function removeNode(g: Graph, id: string): void {
  g.nodes = g.nodes.filter((n) => n.id !== id);
  for (const n of g.nodes) for (const k of Object.keys(n.inputs)) if (n.inputs[k] === id) n.inputs[k] = "";
  for (const o of OUTPUTS) if (g.outputs[o] === id) g.outputs[o] = "";
}

/** The names an input can read here: built-ins, properties and the nodes before or after. */
export function knownNames(g: Graph): string[] {
  return [...BUILTIN_INPUTS, ...g.properties.map((p) => p.name), ...g.nodes.map((n) => n.id)];
}

/** Inputs naming something that isn't there, as `node.input` (or `output`): what to fix. */
export function unknownInputs(g: Graph): string[] {
  const known = knownNames(g);
  const bad: string[] = [];
  const check = (text: string, where: string): void => {
    const t = text.trim();
    if (t === "" || inputJson(t) !== JSON.stringify(t)) return;
    if (!known.includes(t)) bad.push(where);
  };
  for (const n of g.nodes) for (const k of Object.keys(n.inputs)) check(n.inputs[k] ?? "", `${n.id}.${k}`);
  for (const o of OUTPUTS) check(g.outputs[o] ?? "", o);
  return bad;
}
