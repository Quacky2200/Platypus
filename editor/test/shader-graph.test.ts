// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The Shader Graph panel's model (editor/src/shader-graph.ts).

import {
  addNode,
  graphText,
  inputJson,
  newGraph,
  parseGraph,
  removeNode,
  renameNode,
  setNodeType,
  unknownInputs,
} from "../src/shader-graph.ts";
import { eq, report, same, test, yes } from "./check.ts";

export function run(): string {
  test("inputs are names, numbers or lists of numbers", () => {
    same(inputJson("uv"), `"uv"`, "a name");
    same(inputJson(" 0.5 "), "0.5", "a number");
    same(inputJson("1, 0.5,0"), "[1, 0.5, 0]", "numbers");
    same(inputJson(""), "null", "empty");
    same(inputJson("1, x"), `"1, x"`, "not all numbers: a name");
  });

  test("a graph is built, renamed, retyped and written as the engine reads it", () => {
    const g = newGraph();
    g.properties.push({ name: "tint", type: "color" });
    g.textures.push("noise");
    const s = addNode(g, "sample");
    same(s, "n1", "first id");
    g.nodes[0]!.inputs.uv = "uv";
    const m = addNode(g, "multiply");
    g.nodes[1]!.inputs.a = s;
    g.nodes[1]!.inputs.b = "tint";
    g.outputs.albedo = m;
    g.outputs.smoothness = "0.2";
    yes(renameNode(g, "n1", "grain"), "renamed");
    same(g.nodes[1]!.inputs.a!, "grain", "its reader follows");
    yes(!renameNode(g, "grain", "n2"), "not to a name in use");
    setNodeType(g, "n2", "mix");
    eq(Object.keys(g.nodes[1]!.inputs), ["a", "b", "t"], "mix's inputs");
    same(g.nodes[1]!.inputs.a!, "grain", "kept");
    eq(unknownInputs(g), [], "all known");
    g.nodes[1]!.inputs.t = "nothing";
    eq(unknownInputs(g), ["n2.t"], "what to fix");
    g.nodes[1]!.inputs.t = "0.5";
    const text = graphText(g);
    yes(text.includes(`"format": "platypus.shadergraph"`), "format");
    yes(text.includes(`"texture": "noise"`), "the sample's texture");
    yes(text.includes(`"smoothness": 0.2`), "a number output");
    // Read back: the same graph.
    const back = parseGraph(text)!;
    same(graphText(back), text, "round trip");
    removeNode(back, "grain");
    same(back.nodes[0]!.inputs.a!, "", "a removed node's readers are emptied");
    yes(parseGraph("{}") === null, "not a graph");
    yes(parseGraph("nope") === null, "not JSON");
  });

  return report();
}
