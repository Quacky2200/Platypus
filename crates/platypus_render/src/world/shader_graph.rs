// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! Shader graphs (`M11-SHD-06`): a material's shader made of nodes instead of WGSL. A
//! `.shadergraph` file (JSON) lists the material's properties and textures, the nodes, and which
//! node feeds each output (the surface's albedo, emission, alpha, smoothness, metallic, and a
//! vertex offset); [`compile`] turns it into the WGSL a game would write (`Properties`,
//! `surface`, `vertex`, the textures at bindings 10 and 11), which then goes through
//! [`super::shader`] like any custom shader. The editor's Shader Graph panel edits these files.
//!
//! ```json
//! { "format": "platypus.shadergraph", "version": 1,
//!   "properties": [{ "name": "tint", "type": "color", "default": [1, 0.5, 0.2, 1] }],
//!   "textures": ["noise"],
//!   "nodes": [
//!     { "id": "n", "type": "sample", "texture": "noise", "uv": "uv" },
//!     { "id": "c", "type": "multiply", "a": "n", "b": "tint" }
//!   ],
//!   "outputs": { "albedo": "c" } }
//! ```
//!
//! Every value is a `vec4<f32>`. An input names a node, a property, one of the built-in inputs
//! (`uv`, `world`, `object`, `normal`, `view`, `time`, `color`, `screen`) or is a number or a list
//! of up to four. Outputs read what they need of it (`albedo` its rgb, `alpha` its x).

use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write;

/// The outputs a graph can feed, the surface field (or vertex offset) each sets, and how much
/// of the value it takes.
const OUTPUTS: &[(&str, &str)] = &[
    ("albedo", "rgb"),
    ("emission", "rgb"),
    ("alpha", "x"),
    ("smoothness", "x"),
    ("metallic", "x"),
    ("occlusion", "x"),
    ("vertexOffset", "xyz"),
];

/// Node types and their inputs, in the order their WGSL takes them.
const NODES: &[(&str, &[&str])] = &[
    ("add", &["a", "b"]),
    ("subtract", &["a", "b"]),
    ("multiply", &["a", "b"]),
    ("divide", &["a", "b"]),
    ("mix", &["a", "b", "t"]),
    ("power", &["a", "b"]),
    ("min", &["a", "b"]),
    ("max", &["a", "b"]),
    ("step", &["edge", "x"]),
    ("smoothstep", &["low", "high", "x"]),
    ("sin", &["x"]),
    ("cos", &["x"]),
    ("fract", &["x"]),
    ("floor", &["x"]),
    ("abs", &["x"]),
    ("saturate", &["x"]),
    ("oneMinus", &["x"]),
    ("negate", &["x"]),
    ("length", &["x"]),
    ("normalize", &["x"]),
    ("dot", &["a", "b"]),
    ("swizzle", &["x"]),
    ("combine", &["x", "y", "z", "w"]),
    ("noise", &["uv"]),
    ("sample", &["uv"]),
    ("fresnel", &["power"]),
];

/// The inputs every graph can read, as WGSL in the surface and in the vertex function.
fn builtin(name: &str, vertex: bool) -> Option<&'static str> {
    Some(match (name, vertex) {
        ("uv", false) => "vec4<f32>(in.uv, 0.0, 0.0)",
        ("uv", true) => "vec4<f32>(v.uv, 0.0, 0.0)",
        ("world", false) => "vec4<f32>(in.world, 1.0)",
        ("world", true) => "vec4<f32>(v.world, 1.0)",
        ("object", false) => "vec4<f32>(in.world, 1.0)",
        ("object", true) => "vec4<f32>(v.object, 1.0)",
        ("normal", false) => "vec4<f32>(in.normal, 0.0)",
        ("normal", true) => "vec4<f32>(v.normal, 0.0)",
        ("view", false) => "vec4<f32>(normalize(g.camera.xyz - in.world), 0.0)",
        ("view", true) => "vec4<f32>(normalize(g.camera.xyz - v.world), 0.0)",
        ("time", _) => "vec4<f32>(g.time.x)",
        ("color", false) => "in.color",
        ("color", true) => "vec4<f32>(1.0)",
        ("screen", false) => "vec4<f32>(in.screen, 0.0, 0.0)",
        ("screen", true) => "vec4<f32>(0.0)",
        _ => return None,
    })
}

struct Graph<'a> {
    nodes: HashMap<&'a str, &'a serde_json::Map<String, Value>>,
    properties: Vec<(String, String)>,
    textures: Vec<String>,
}

/// One function being written: the `let`s made so far, by node.
struct Emit<'a> {
    graph: &'a Graph<'a>,
    vertex: bool,
    body: String,
    done: HashMap<String, String>,
    visiting: Vec<String>,
}

fn ident(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("n_{clean}")
}

fn number(x: f64) -> String {
    let s = format!("{x}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

impl Emit<'_> {
    /// The WGSL of an input: a literal, a built-in, a property or a node (written first).
    fn value(&mut self, v: &Value) -> Result<String, String> {
        match v {
            Value::Number(n) => Ok(format!("vec4<f32>({})", number(n.as_f64().unwrap_or(0.0)))),
            Value::Array(a) => {
                let mut c: Vec<String> = a
                    .iter()
                    .take(4)
                    .map(|x| number(x.as_f64().unwrap_or(0.0)))
                    .collect();
                while c.len() < 4 {
                    c.push(if c.len() == 3 {
                        "1.0".into()
                    } else {
                        "0.0".into()
                    });
                }
                Ok(format!("vec4<f32>({})", c.join(", ")))
            }
            Value::String(name) => self.named(name),
            Value::Null => Ok("vec4<f32>(0.0)".into()),
            other => Err(format!(
                "an input is a node, property, input or number: {other}"
            )),
        }
    }

    fn named(&mut self, name: &str) -> Result<String, String> {
        if let Some(n) = self.done.get(name) {
            return Ok(n.clone());
        }
        if let Some(b) = builtin(name, self.vertex) {
            return Ok(b.into());
        }
        if let Some((_, ty)) = self.graph.properties.iter().find(|(n, _)| n == name) {
            return Ok(if ty == "float" {
                format!("vec4<f32>(props.{name})")
            } else {
                format!("props.{name}")
            });
        }
        let Some(node) = self.graph.nodes.get(name).copied() else {
            return Err(format!("`{name}` is not a node, property or input"));
        };
        if self.visiting.iter().any(|v| v == name) {
            return Err(format!("node `{name}` feeds itself"));
        }
        self.visiting.push(name.to_owned());
        let expr = self.node(name, node)?;
        self.visiting.pop();
        let id = ident(name);
        let _ = writeln!(self.body, "    let {id} = {expr};");
        self.done.insert(name.to_owned(), id.clone());
        Ok(id)
    }

    fn node(&mut self, name: &str, n: &serde_json::Map<String, Value>) -> Result<String, String> {
        let ty = n.get("type").and_then(Value::as_str).unwrap_or_default();
        let Some((_, inputs)) = NODES.iter().find(|(t, _)| *t == ty) else {
            return Err(format!("node `{name}`: unknown type `{ty}`"));
        };
        let mut args = Vec::with_capacity(inputs.len());
        for i in *inputs {
            args.push(self.value(n.get(*i).unwrap_or(&Value::Null))?);
        }
        let a = |k: usize| args[k].clone();
        Ok(match ty {
            "add" => format!("({} + {})", a(0), a(1)),
            "subtract" => format!("({} - {})", a(0), a(1)),
            "multiply" => format!("({} * {})", a(0), a(1)),
            "divide" => format!(
                "({} / max(abs({1}), vec4<f32>(1e-6)) * sign({1}))",
                a(0),
                a(1)
            ),
            "mix" => format!("mix({}, {}, {})", a(0), a(1), a(2)),
            "power" => format!("pow(max({}, vec4<f32>(0.0)), {})", a(0), a(1)),
            "min" => format!("min({}, {})", a(0), a(1)),
            "max" => format!("max({}, {})", a(0), a(1)),
            "step" => format!("step({}, {})", a(0), a(1)),
            "smoothstep" => format!("smoothstep({}, {}, {})", a(0), a(1), a(2)),
            "saturate" => format!("clamp({}, vec4<f32>(0.0), vec4<f32>(1.0))", a(0)),
            "oneMinus" => format!("(vec4<f32>(1.0) - {})", a(0)),
            "negate" => format!("(-{})", a(0)),
            "length" => format!("vec4<f32>(length({}.xyz))", a(0)),
            "normalize" => format!("vec4<f32>(normalize({}.xyz), 0.0)", a(0)),
            "dot" => format!("vec4<f32>(dot({}.xyz, {}.xyz))", a(0), a(1)),
            "swizzle" => {
                let ch = n.get("channels").and_then(Value::as_str).unwrap_or("xyzw");
                let ok =
                    !ch.is_empty() && ch.len() <= 4 && ch.chars().all(|c| "xyzwrgba".contains(c));
                if !ok {
                    return Err(format!("node `{name}`: channels are up to four of xyzw"));
                }
                let mut c: Vec<String> = ch.chars().map(|c| format!("{}.{c}", a(0))).collect();
                while c.len() < 4 {
                    c.push(c.last().cloned().unwrap_or_default());
                }
                format!("vec4<f32>({})", c.join(", "))
            }
            "combine" => format!("vec4<f32>({}.x, {}.x, {}.x, {}.x)", a(0), a(1), a(2), a(3)),
            "noise" => format!("vec4<f32>(graph_noise({}.xy))", a(0)),
            "fresnel" => format!(
                "vec4<f32>(pow(1.0 - clamp(dot({}, {}), 0.0, 1.0), max({}.x, 0.0)))",
                builtin("normal", self.vertex)
                    .unwrap_or_default()
                    .to_owned()
                    + ".xyz",
                builtin("view", self.vertex).unwrap_or_default().to_owned() + ".xyz",
                a(0)
            ),
            "sample" => {
                let texture = n.get("texture").and_then(Value::as_str).unwrap_or_default();
                if !self.graph.textures.iter().any(|t| t == texture) {
                    return Err(format!(
                        "node `{name}`: texture `{texture}` isn't one of the graph's"
                    ));
                }
                // The vertex stage has no derivatives: it reads the full-size level.
                if self.vertex {
                    format!("textureSampleLevel({texture}, samp, {}.xy, 0.0)", a(0))
                } else {
                    format!("textureSample({texture}, samp, {}.xy)", a(0))
                }
            }
            _ => format!("{}({})", ty, a(0)),
        })
    }
}

/// The WGSL of a shader graph (the text of a `.shadergraph` file); `path` names it in errors.
pub fn compile(text: &str, path: &str) -> Result<String, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("{path}: {e}"))?;
    if doc["format"] != "platypus.shadergraph" {
        return Err(format!(
            "{path}: not a shader graph (`format` isn't platypus.shadergraph)"
        ));
    }
    let mut properties = Vec::new();
    for p in doc["properties"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or_default();
        let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(format!("{path}: property name `{name}` isn't a plain name"));
        }
        let ty = match p["type"].as_str().unwrap_or("float") {
            "float" => "float",
            "color" | "vector" => "vector",
            other => return Err(format!("{path}: property `{name}`: unknown type `{other}`")),
        };
        properties.push((name.to_owned(), ty.to_owned()));
    }
    let textures: Vec<String> = doc["textures"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(str::to_owned))
        .collect();
    if textures.len() > super::shader::TEXTURE_BINDINGS.len() {
        return Err(format!("{path}: a graph has at most two textures"));
    }
    let mut nodes = HashMap::new();
    for n in doc["nodes"].as_array().into_iter().flatten() {
        let (Some(id), Some(o)) = (n["id"].as_str(), n.as_object()) else {
            return Err(format!("{path}: a node needs an id"));
        };
        if nodes.insert(id, o).is_some() {
            return Err(format!("{path}: two nodes are called `{id}`"));
        }
    }
    let graph = Graph {
        nodes,
        properties,
        textures,
    };
    let outputs = doc["outputs"].as_object().cloned().unwrap_or_default();
    for k in outputs.keys() {
        if !OUTPUTS.iter().any(|(o, _)| o == k) {
            return Err(format!("{path}: unknown output `{k}`"));
        }
    }
    let mut out = String::from("// Made from a shader graph (`shader_graph.rs`).\n\n");
    if !graph.properties.is_empty() {
        out.push_str("struct Properties {\n");
        for (name, ty) in &graph.properties {
            let wgsl = if ty == "float" { "f32" } else { "vec4<f32>" };
            let _ = writeln!(out, "    {name}: {wgsl},");
        }
        out.push_str("};\n\n");
    }
    for (t, binding) in graph.textures.iter().zip(super::shader::TEXTURE_BINDINGS) {
        let _ = writeln!(
            out,
            "@group(1) @binding({binding}) var {t}: texture_2d<f32>;"
        );
    }
    out.push_str(
        "\nfn graph_noise(p: vec2<f32>) -> f32 {\n    let i = floor(p);\n    let f = fract(p);\n    let u = f * f * (3.0 - 2.0 * f);\n    let h = vec4<f32>(dot(i, vec2<f32>(127.1, 311.7)), dot(i + vec2<f32>(1.0, 0.0), vec2<f32>(127.1, 311.7)), dot(i + vec2<f32>(0.0, 1.0), vec2<f32>(127.1, 311.7)), dot(i + vec2<f32>(1.0, 1.0), vec2<f32>(127.1, 311.7)));\n    let r = fract(sin(h) * 43758.5453);\n    return mix(mix(r.x, r.y, u.x), mix(r.z, r.w, u.x), u.y);\n}\n",
    );
    let surface_outputs: Vec<_> = OUTPUTS
        .iter()
        .filter(|(o, _)| *o != "vertexOffset" && outputs.get(*o).is_some_and(|v| !v.is_null()))
        .collect();
    if !surface_outputs.is_empty() {
        let mut e = Emit {
            graph: &graph,
            vertex: false,
            body: String::new(),
            done: HashMap::new(),
            visiting: Vec::new(),
        };
        let mut sets = String::new();
        for (o, take) in surface_outputs {
            let v = e
                .value(&outputs[*o])
                .map_err(|err| format!("{path}: {err}"))?;
            let _ = writeln!(sets, "    o.{o} = {v}.{take};");
        }
        let _ = write!(
            out,
            "\nfn surface(in: SurfaceIn, s: Surface) -> Surface {{\n{}    var o = s;\n{sets}    return o;\n}}\n",
            e.body
        );
    }
    if let Some(v) = outputs.get("vertexOffset").filter(|v| !v.is_null()) {
        let mut e = Emit {
            graph: &graph,
            vertex: true,
            body: String::new(),
            done: HashMap::new(),
            visiting: Vec::new(),
        };
        let off = e.value(v).map_err(|err| format!("{path}: {err}"))?;
        let _ = write!(
            out,
            "\nfn vertex(v: VertexIn) -> vec3<f32> {{\n{}    return v.world + {off}.xyz;\n}}\n",
            e.body
        );
    }
    Ok(out)
}

/// Whether a material's shader path is a shader graph.
pub fn is_graph(path: &str) -> bool {
    path.ends_with(".shadergraph")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAPH: &str = r#"{ "format": "platypus.shadergraph", "version": 1,
      "properties": [{ "name": "tint", "type": "color" }, { "name": "speed", "type": "float" }],
      "textures": ["noise"],
      "nodes": [
        { "id": "t", "type": "multiply", "a": "time", "b": "speed" },
        { "id": "moved", "type": "add", "a": "uv", "b": "t" },
        { "id": "n", "type": "sample", "texture": "noise", "uv": "moved" },
        { "id": "c", "type": "multiply", "a": "n", "b": "tint" },
        { "id": "wave", "type": "sin", "x": "t" },
        { "id": "up", "type": "combine", "x": 0, "y": "wave", "z": 0, "w": 0 }
      ],
      "outputs": { "albedo": "c", "smoothness": 0.2, "vertexOffset": "up" } }"#;

    // M11-SHD-06
    #[test]
    fn a_graph_compiles_to_a_shader_the_engine_checks() {
        let wgsl = compile(GRAPH, "flag.shadergraph").unwrap();
        assert!(wgsl.contains("struct Properties"), "{wgsl}");
        assert!(wgsl.contains("@binding(10) var noise"), "{wgsl}");
        assert!(
            wgsl.contains("fn surface") && wgsl.contains("fn vertex"),
            "{wgsl}"
        );
        // The vertex function samples nothing here; the surface's sample is plain.
        assert!(wgsl.contains("textureSample(noise"), "{wgsl}");
        // naga takes it as a custom shader, with its properties.
        let props = super::super::shader::shader_info(&wgsl, "flag.shadergraph").unwrap();
        let names: Vec<&str> = props.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["tint", "speed"]);
        assert_eq!(
            super::super::shader::texture_names(&wgsl),
            [Some("noise".to_string()), None]
        );
    }

    // M11-SHD-06
    #[test]
    fn broken_graphs_say_what_is_wrong() {
        let bad = |nodes: &str, outputs: &str| {
            compile(
                &format!(r#"{{ "format": "platypus.shadergraph", "nodes": {nodes}, "outputs": {outputs} }}"#),
                "g",
            )
            .unwrap_err()
        };
        assert!(bad("[]", r#"{ "albedo": "nope" }"#).contains("`nope`"));
        assert!(
            bad(r#"[{ "id": "a", "type": "warp" }]"#, r#"{ "albedo": "a" }"#)
                .contains("unknown type")
        );
        assert!(
            bad(r#"[{ "id": "a", "type": "add", "a": "b" }, { "id": "b", "type": "add", "a": "a" }]"#, r#"{ "albedo": "a" }"#)
                .contains("feeds itself")
        );
        assert!(bad("[]", r#"{ "glow": 1 }"#).contains("unknown output"));
        assert!(
            compile("{}", "g")
                .unwrap_err()
                .contains("not a shader graph")
        );
    }
}
