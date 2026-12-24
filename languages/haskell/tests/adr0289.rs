//! Root ADR 0289: a program that keeps every instance contains no function of the base library
//! that nothing needs.

use mimoid::frontend_ir::{FrontendExpr, FrontendFunc};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use std::collections::{BTreeMap, BTreeSet};

/// The sample of ADR 0178.
const SAMPLE: &str = "main :: IO ()\nmain = print (foldr (+) 0 (replicate 20000 (1 :: Int)))\n";

fn compile(source: &str) -> HaskellCompileOutput {
    compile_program_with_options(
        &[SourceText::utf8("Main.hs", source)],
        &HaskellCompileOptions {
            keep_all_instances: true,
            ..HaskellCompileOptions::default()
        },
    )
    .expect("the program should compile")
}

/// The functions that the body calls or puts in a closure. Both name them in a field `func`.
fn functions_in(f: &FrontendFunc) -> Vec<String> {
    let body = format!("{:?}", f.body);
    body.split("func: \"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// The functions that neither `mimoid_entry` nor the dictionary of an instance needs, without the
/// support functions of the runtime.
fn unreachable(out: &HaskellCompileOutput) -> Vec<String> {
    let funcs: BTreeMap<&str, &FrontendFunc> = out
        .core
        .funcs
        .iter()
        .map(|f| (f.name.as_str(), f))
        .collect();
    let mut stack = vec!["mimoid_entry".to_owned()];
    stack.extend(
        out.interface
            .instances
            .iter()
            .map(|i| i.core_symbol.clone()),
    );
    let mut reached = BTreeSet::new();
    while let Some(name) = stack.pop() {
        if let Some(f) = funcs.get(name.as_str())
            && reached.insert(name)
        {
            stack.extend(functions_in(f));
        }
    }
    funcs
        .into_keys()
        .filter(|n| !n.starts_with("_hs_") && !reached.contains(*n))
        .map(str::to_owned)
        .collect()
}

fn wasm(out: HaskellCompileOutput) -> Vec<u8> {
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            let options = CompileOptions {
                optimize: true,
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                ..CompileOptions::default()
            };
            compile_frontend_core(&out.core, &options)
                .unwrap_or_else(|e| panic!("lower to Wasm: {e:?}"))
                .artifact
        })
        .expect("spawn")
        .join()
        .unwrap()
}

#[test]
fn adr0289_i1_kept_functions_are_reachable() {
    let sample = compile(SAMPLE);
    assert!(sample.interface.instances.len() > 100);
    assert_eq!(unreachable(&sample), Vec::<String>::new());
    let empty = compile("main :: IO ()\nmain = return ()\n");
    assert_eq!(unreachable(&empty), Vec::<String>::new());

    let name = b"Prelude__filter";
    assert!(!wasm(sample).windows(name.len()).any(|w| w == name));
}

#[test]
fn adr0289_i1_check_finds_an_unreachable_function() {
    let mut out = compile(SAMPLE);
    let mut unused = out
        .core
        .funcs
        .iter()
        .find(|f| f.name == "mimoid_entry")
        .expect("an entry")
        .clone();
    unused.name = "Prelude__unused".to_owned();
    unused.body = FrontendExpr::UnitLit;
    out.core.funcs.push(unused);
    assert_eq!(unreachable(&out), ["Prelude__unused"]);
}
