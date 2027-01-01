// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The JIT: the same code generation as the object writer, into the running process
//! (`web_ui_ts::jit`). IDs are in TESTS.md (M9-TS-1900.., M9-API-600..).
use platypus_components::NativeHost;
use platypus_scene::Scene;
use platypus_scene::api::scene_api as api;
use ts_api::Handle;
use ts_rt::link_anchor;
use web_ui_ts::jit::{JitOptions, compile_and_load};

/// Compiled programs share the thread's heap and globals: one test at a time.
fn bench(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("bench");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

// M9-TS-1900
//
// Making code generation generic over the Cranelift module type must not change the object file:
// the sizes and hashes below were taken from the output before the change (and again after the
// rename to Platypus, where each `iron_*` symbol became `platypus_*`, 4 bytes longer). The
// hashes changed again when the compiler became `web_ui_ts` (2026-11-06): the object's module
// name is the crate's, and the lengths stayed because the sections are padded. They changed once
// more when web-ui's local symbols went from `platypus_ts_local_*` to `web_ui_ts_local_*`
// (2026-11-17), 2 bytes shorter each, and when the compiler moved to ts-lang as `ts_lang`
// (2026-11-30): the module name and the local symbols (`ts_lang_local_*`) are shorter again.
// strings.ts and classes.ts changed on 2026-12-01 with the compiler's null checks at
// nullable-typed dereferences (a `TypeError`, so classes.ts now carries the error classes) and
// the registration of error structs in `ts_init`; sine.ts, which has neither, did not.
// 2026-12-01, later (ts-lang 2d3498e, bb9175c): a null check is a call of the program's one
// throwing function (`nullthrow$`) with a small constant, and a program that names no error no
// longer gets the error classes for it: classes.ts went from 24410 bytes to 17962 (16441 before
// the checks existed). The prelude's `Error` constructor reads `options?.cause`, so strings.ts,
// whose only check was that one, lost it: 31834 to 30906. sine.ts did not change.
// 2026-12-01, third round (ts-lang a986314): a dereference that a test or an earlier dereference
// already proved carries no check (`nullflow.rs`). Every check of classes.ts was such a one, so
// it is 16441 bytes again, without `nullthrow$`. With the pass off (`TS_LANG_NO_NULLFLOW=1`)
// the three files compile to the pins of before, so nothing else in ts-lang's third round moved
// them.
// 2026-12-03 (ts-lang merge-all 8a9983e, hosts-follow): with the merged lowering strings.ts went
// from 30906 bytes to 31096 and classes.ts from 16441 to 16454; sine.ts did not change.
// 2026-12-03, later (ts-lang 12ee177): the prelude's `RegExpMatchArray` gained the `indices` field
// (one more null store in its init, and its registration in `ts_init` says five fields), and
// `ts_init`'s registers were allocated differently: strings.ts went from 31096 bytes to 31080. The
// IR differs from before in those two lines only; sine.ts and classes.ts did not change. ts-lang
// final-fixes d17951f gives the class the field only in a program that reads `.indices`: strings.ts
// is 31096 bytes again, the bytes of before.
// ts-lang 9f090ac (ec76f05): the prelude's functions are lowered only as far as the program reaches
// them, so the error classes' and the regexp classes' methods strings.ts never calls are empty:
// 31096 to 29270 bytes. Its own functions are unchanged; sine.ts and classes.ts did not move.
// ts-lang 584adaf (merged into node-99 as 7fec759): `s += x` on a local string appends in place
// (`ts_rt_str_append_gc`, amortised linear) and the local is frozen where it is read
// (`ts_rt_str_freeze`): strings.ts's `concat()` has three such lines, the only IR difference (29270
// to 29369 bytes). sine.ts and classes.ts did not move.
// ts-lang 5f6a2b2 (round 8): a `number[]`'s `forEach` skips holes (the `(number | null)[]` null
// word), one test per element before the inlined callback: classes.ts's `history.forEach` is its
// only use, 16454 to 16502 bytes. With that test off the three files compile to the pins of
// before, so nothing else in round 8 moved them. sine.ts and strings.ts did not move.
// ts-lang round 9: 92fcdd9 (`forEach` skips the hole of an array of objects too, a test per
// element) moved sine.ts, 5883 to 5899 bytes; at 92fcdd9's parent (424d79d) the three files are
// the pins of before, and nothing after 92fcdd9 up to the round's end (f03862c) or c0dce88 moved
// them. The round's check, 0bd595c (holes skipped by every callback; a number array's tested
// once before the loop, a pointer array's per element in a branch laid out cold), moved sine.ts
// (same size, other bytes: the branch's layout) and classes.ts (16502 to 16844 bytes: its loops
// over numbers); strings.ts did not move.
// ts-lang 528bede: an operand of a bit operator past 2^62 or infinite is taken modulo 2^32 (a cold
// branch), `%` keeps the sign of a zero, and the prelude's `__rtThrow` knows `ReferenceError`:
// sine.ts 5899 to 6011, strings.ts 29369 to 29873, classes.ts 16844 to 16876 bytes. With `codegen.rs` and `prelude.rs` of
// before, the three files compile to the pins of before.
// ts-lang cf04efc (containers, step 2 of the design review): an array says what it holds, so the
// constant given to `ts_rt_arr_new_gc` carries the element id (8 for a `number[]`, where it was 0).
// The IR of the three files is the IR of before; sine.ts and strings.ts keep their sizes with
// other bytes, classes.ts goes from 16876 to 16892.
// ts-lang's step 5 (awaits and calls): a function pops its frame, looks for a pending exception and
// zeroes up to four pointer slots itself instead of calling the runtime: sine.ts 6011 to 6036,
// strings.ts 29873 to 29123, classes.ts 16892 to 16822 bytes. Only the code generator moved them.
// ts-lang 6b3acfb (built-ins as JavaScript has them): strings.ts 29123 to 29307 bytes.
#[test]
fn the_object_writer_output_is_unchanged_by_the_generic_codegen() {
    for (file, len, hash) in [
        ("sine.ts", 6036, 0xc6e1_9e2a_46c2_ce16),
        // strings.ts grew with the prelude's `Error.stack` getter (2026-10-29).
        ("strings.ts", 29307, 0xb716_6d48_2876_fce7),
        ("classes.ts", 16822, 0x0e59_063d_ddcd_1368),
    ] {
        let out = web_ui_ts::compile_source(&bench(file), "speed").unwrap();
        assert_eq!(out.object.len(), len, "{file}");
        assert_eq!(fnv(&out.object), hash, "{file}");
    }
}

// M9-TS-1901
//
// A plain program compiled in the process: an exported function is called through its address.
#[test]
fn a_program_compiled_in_process_runs() {
    let _serial = platypus_ts_tests::serial();
    assert_ne!(link_anchor(), 0);
    let game = compile_and_load(
        "export function add(a: number, b: number): number { return a * 2 + b; }\n\
         export function fib(n: number): number { return n < 2 ? n : fib(n - 1) + fib(n - 2); }",
        &JitOptions {
            prefix: "jit1_",
            struct_base: 90_000,
            ..Default::default()
        },
    )
    .unwrap();
    game.init().unwrap();
    let add: unsafe extern "C" fn(f64, f64) -> f64 =
        unsafe { std::mem::transmute(game.function("add").unwrap()) };
    let fib: unsafe extern "C" fn(f64) -> f64 =
        unsafe { std::mem::transmute(game.function("fib").unwrap()) };
    assert_eq!(unsafe { add(3.0, 4.0) }, 10.0);
    assert_eq!(unsafe { fib(15.0) }, 610.0);
    assert!(game.function_names().contains(&"add".to_string()));
}

// M9-TS-1902
//
// Strings, arrays and the runtime's collector work from JIT code (imports of `ts_rt_*` are
// resolved from the generated table).
#[test]
fn jit_code_uses_the_runtime() {
    let _serial = platypus_ts_tests::serial();
    let game = compile_and_load(
        "export function words(n: number): number {\n\
           const parts: string[] = [];\n\
           for (let i = 0; i < n; i++) parts.push(`w${i}`);\n\
           return parts.join(\",\").length + Math.floor(n / 3) + Math.ceil(n / 3);\n\
         }",
        &JitOptions {
            prefix: "jit2_",
            struct_base: 91_000,
            ..Default::default()
        },
    )
    .unwrap();
    game.init().unwrap();
    let f: unsafe extern "C" fn(f64) -> f64 =
        unsafe { std::mem::transmute(game.function("words").unwrap()) };
    // "w0,w1,...,w9" is 10 * 2 + 9 = 29, plus 3 and 4.
    assert_eq!(unsafe { f(10.0) }, 36.0);
}

// M9-TS-1903
//
// A missing symbol is reported by name before anything runs.
#[test]
fn an_unresolved_engine_function_is_an_error_naming_it() {
    let manifest = r#"{"namespace":"Nope","functions":[{"name":"gone","symbol":"platypus_Nope_gone","params":[],"returns":"f64"}]}"#;
    let e = compile_and_load(
        "export function f(): number { return Nope.gone(); }",
        &JitOptions {
            prefix: "jit3_",
            struct_base: 92_000,
            manifests: &[manifest.to_string()],
            ..Default::default()
        },
    );
    match e {
        Ok(_) => panic!("expected an error"),
        Err(e) => assert!(e.contains("platypus_Nope_gone"), "{e}"),
    }
}

fn scene_manifests() -> Vec<String> {
    let mut v = vec![platypus_scene::api::scene_api::MANIFEST.to_json()];
    v.extend(platypus_engine_api::platypus_math::manifests());
    v.extend(platypus_components::manifests());
    v
}

// M9-TS-1904
//
// The component program of `bench/components.ts` (engine calls into the real scene) JIT-compiled:
// the class table is read at run time and `NativeHost` drives the components.
#[test]
fn a_jit_compiled_component_table_drives_the_native_host() {
    let _serial = platypus_ts_tests::serial();
    let game = compile_and_load(
        &bench("components.ts"),
        &JitOptions {
            prefix: "jit4_",
            struct_base: 93_000,
            manifests: &scene_manifests(),
            ..Default::default()
        },
    )
    .unwrap();
    let names: Vec<_> = game.class_meta().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Mover", "Fast", "Faulty", "Physics"]);
    let mut scene = Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    game.init().unwrap();
    let classes = game.classes().unwrap();
    // The host's hook list: nine lifecycle hooks, then the contact hooks.
    let have =
        |c: usize| -> Vec<bool> { classes[c].hooks[..9].iter().map(|h| h.is_some()).collect() };
    assert_eq!(
        have(0),
        [true, true, true, true, false, false, true, false, false]
    );
    let go = api::create();
    let mut host = NativeHost::new(classes);
    let id = host.spawn("Mover", Some(go.to_raw())).unwrap();
    for _ in 0..3 {
        assert!(host.update(0.5, &|_| true).is_empty());
    }
    assert_eq!(api::local_position(go).x, 3.0);
    host.destroy(id);
    api::destroy(go);
}

// M9-API-600
//
// Reading a namespace's manifest registers the addresses of its shims, and every symbol any
// manifest names resolves: nothing is listed by hand.
#[test]
fn every_manifest_function_symbol_resolves_after_reading_the_manifests() {
    let mut all = scene_manifests();
    all.extend(platypus_engine_api::manifests());
    all.extend(platypus_scenes::manifests());
    all.extend(platypus_physics_api::manifests());
    all.extend(platypus_acoustics::manifests());
    all.extend(platypus_render_api::manifests());
    all.extend(platypus_components::manifests());
    let mut missing = Vec::new();
    let mut n = 0;
    for m in &all {
        let v: serde_json::Value = serde_json::from_str(m).unwrap();
        let mut stack = vec![&v];
        while let Some(x) = stack.pop() {
            match x {
                serde_json::Value::Object(o) => {
                    if let Some(s) = o.get("symbol").and_then(|s| s.as_str()) {
                        n += 1;
                        if ts_api::symbol(s).is_none() {
                            missing.push(s.to_string());
                        }
                    }
                    stack.extend(o.values());
                }
                serde_json::Value::Array(a) => stack.extend(a),
                _ => {}
            }
        }
    }
    assert!(n > 500, "only {n} symbols were found");
    assert!(missing.is_empty(), "{missing:?}");
}

// M9-API-601
//
// The runtime's own table (generated by its build script) holds the runtime functions.
#[test]
fn the_runtime_symbol_table_lists_its_exports() {
    let t = ts_rt::symbols();
    assert!(t.len() > 200, "{}", t.len());
    for want in ["ts_rt_obj_new", "ts_rt_str_trim_gc", "ts_rt_tan"] {
        assert!(t.iter().any(|(n, a)| *n == want && *a != 0), "{want}");
    }
}

// M9-TS-2009
//
// A component class that no `register(..)` names is still in the class table (so
// `addComponent(Class)` finds it) and is not among the classes the register calls named.
#[test]
fn an_unregistered_component_class_is_in_the_table_but_not_registered() {
    let _serial = platypus_ts_tests::serial();
    let src = "class Started extends Component { n: number = 1; onUpdate(dt: number): void { this.n++; } }\n\
               class OnlyAdded extends Started { m: number = 2; }\n\
               register({ Started });\n";
    let game = compile_and_load(
        src,
        &JitOptions {
            prefix: "jit5_",
            struct_base: 94_000,
            manifests: &scene_manifests(),
            ..Default::default()
        },
    )
    .unwrap();
    let meta: Vec<_> = game.class_meta().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(meta, ["Started", "OnlyAdded"]);
    let mut scene = Scene::new();
    let _scope = platypus_scene::api::enter(&mut scene);
    game.init().unwrap();
    // Which classes are registered is what the `register(..)` calls did when they ran.
    assert_eq!(ts_rt::registered_classes(), [("Started".to_string(), true)]);
    assert!(game.classes().is_ok());
}

// M9-TS-2874
//
// A program that imports a module of `src/modules` by its bare name runs.
#[test]
fn a_program_importing_a_src_modules_file_by_name_runs() {
    let _serial = platypus_ts_tests::serial();
    let files: std::collections::HashMap<&str, &str> = [
        (
            "src/main.ts",
            "import { lerp } from \"mathx\";\nexport function mid(a: number, b: number): number { return lerp(a, b, 0.5); }",
        ),
        (
            "src/modules/mathx/index.ts",
            "export function lerp(a: number, b: number, t: number): number { return a + (b - a) * t; }",
        ),
    ]
    .into_iter()
    .collect();
    let bundle =
        web_ui_ts::modules::bundle_with("src/main.ts", &|p| files.get(p).map(|s| s.to_string()))
            .unwrap();
    let game = compile_and_load(
        &bundle.source,
        &JitOptions {
            prefix: "jitm_",
            struct_base: 95_000,
            ..Default::default()
        },
    )
    .unwrap();
    game.init().unwrap();
    let f: unsafe extern "C" fn(f64, f64) -> f64 =
        unsafe { std::mem::transmute(game.function("mid").unwrap()) };
    assert_eq!(unsafe { f(2.0, 6.0) }, 4.0);
}

// M9-TS-2876
//
// A top-level function nothing refers to is not compiled: a construct the compiler lacks in it
// does not fail the build. One that is called (directly, through another function, or as a
// value) still fails, with its line.
#[test]
fn unused_functions_with_unsupported_constructs_do_not_fail_the_build() {
    let _serial = platypus_ts_tests::serial();
    let unused = "function unusedA(): number {\n  with (Math) { return 1; }\n}\n\
                  function unusedB(): number { return unusedA() + 1; }\n";
    let game = compile_and_load(
        &format!("{unused}export function main(): number {{ return 7; }}"),
        &JitOptions {
            prefix: "jitu_",
            struct_base: 96_000,
            ..Default::default()
        },
    )
    .unwrap();
    game.init().unwrap();
    let f: unsafe extern "C" fn() -> f64 =
        unsafe { std::mem::transmute(game.function("main").unwrap()) };
    assert_eq!(unsafe { f() }, 7.0);

    for use_it in [
        "export function main(): number { return unusedB(); }",
        "function run(g: () => number): number { return g(); }\nexport function main(): number { return run(unusedA); }",
    ] {
        let e = web_ui_ts::compile_source(&format!("{unused}{use_it}"), "speed")
            .err()
            .expect("a used function must fail");
        assert!(e.contains("unsupported statement"), "{e}");
        assert!(e.contains("line 2"), "{e}");
    }
}

/// Compiles `source` and calls its `main(): number`.
fn run_main(source: &str, prefix: &'static str, struct_base: u32) -> f64 {
    let _serial = platypus_ts_tests::serial();
    let game = compile_and_load(
        source,
        &JitOptions {
            prefix,
            struct_base,
            ..Default::default()
        },
    )
    .unwrap();
    game.init().unwrap();
    let f: unsafe extern "C" fn() -> f64 =
        unsafe { std::mem::transmute(game.function("main").unwrap()) };
    unsafe { f() }
}

// M9-TS-2890
//
// Interface method signatures are function-valued properties (optional ones may be missing),
// named tuple elements are plain elements, and an object literal's `at(t) { .. }` is the
// property `at: function (t) { .. }` with its parameters typed by the interface.
#[test]
fn method_signatures_named_tuples_and_method_shorthand_compile_and_run() {
    let src = "interface Act { name: string; at(t: number): number; show?(n: number): number }\n\
               type Cue = [t: number, run: (n: number) => number];\n\
               const act: Act = { name: \"a\", at(t) { return t + 1; } };\n\
               const cues: Cue[] = [[0.5, (n) => n * 2]];\n\
               export function main(): number {\n\
                 const shown = act.show !== undefined ? 100 : 0;\n\
                 return act.at(2) + cues[0]![1](cues[0]![0]) + shown;\n\
               }";
    assert_eq!(run_main(src, "jitm_", 97_000), 4.0);
}

// M9-TS-2891
//
// A closure inside a closure in a top-level initialiser can use the outer one's locals (the
// scan that boxes captured variables ran only for function bodies).
#[test]
fn a_closure_in_a_closure_of_a_top_level_initialiser_shares_its_locals() {
    let src = "const fs: ((n: number) => number)[] = [\n\
                 (a: number) => {\n\
                   let p = a * 2;\n\
                   const g = (b: number) => p + b;\n\
                   p += 1;\n\
                   return g(1);\n\
                 },\n\
               ];\n\
               export function main(): number { return fs[0]!(5); }";
    assert_eq!(run_main(src, "jitn_", 98_000), 12.0);
}
