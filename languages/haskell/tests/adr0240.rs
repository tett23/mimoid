//! ADR 0240: drop unreachable dictionaries in a build whose entry defines `main`, and keep
//! the dictionary of every instance when the caller asks for it.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDict, HaskellDictError, HaskellInstanceSig,
    compile_program, compile_program_with_options,
};
use mimoid_hs::types::{Pred, Ty, list, tcon, tuple};
use mimoid_lang_common::cli::SourceText;
use std::collections::{BTreeMap, BTreeSet};

/// The module `M` of the test of ADR 0166 I5.
const M: &str = "module M (Color(..)) where\n\nimport Data.Map.Strict (Map)\n\n\
                 data Color = Red | Green deriving (Eq, Ord, Show)\n";
/// The module `Main` of the test of ADR 0166 I5.
const MAIN: &str = "module Main where\n\nimport M\n\nmain :: IO ()\nmain = print (Red == Green)\n";
/// `M` without the import of `Data.Map.Strict`, with `main`.
const M_WITH_MAIN: &str = "module M (Color(..)) where\n\n\
                           data Color = Red | Green deriving (Eq, Ord, Show)\n\n\
                           main :: IO ()\nmain = print (Red == Green)\n";
/// `M_WITH_MAIN` without `main`.
const M_WITHOUT_MAIN: &str = "module M (Color(..)) where\n\n\
                              data Color = Red | Green deriving (Eq, Ord, Show)\n";
/// The sample of ADR 0178.
const SAMPLE: &str = "main :: IO ()\nmain = print (foldr (+) 0 (replicate 20000 (1 :: Int)))\n";

fn compile(files: &[(&str, &str)], keep_all_instances: bool) -> HaskellCompileOutput {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(name, code)| SourceText::utf8(name, *code))
        .collect();
    compile_program_with_options(
        &sources,
        &HaskellCompileOptions {
            keep_all_instances,
            ..HaskellCompileOptions::default()
        },
    )
    .expect("the program should compile")
}

fn has_entry(out: &HaskellCompileOutput) -> bool {
    out.core.funcs.iter().any(|f| f.name == "mimoid_entry")
}

fn defined(core: &FrontendCoreModule) -> BTreeMap<&str, usize> {
    core.funcs
        .iter()
        .map(|f| (f.name.as_str(), f.params.len()))
        .collect()
}

/// I1: every instance of `instances` has its dictionary function in `core`.
fn assert_instances_defined(out: &HaskellCompileOutput) {
    let defined = defined(&out.core);
    assert!(!out.interface.instances.is_empty());
    for inst in &out.interface.instances {
        assert_eq!(
            defined.get(inst.core_symbol.as_str()),
            Some(&inst.context.len()),
            "{} {:?}",
            inst.class,
            inst.heads
        );
    }
}

/// I4: every `core_symbol` of the dictionary is defined in `core`.
fn assert_dict_defined(d: &HaskellDict, defined: &BTreeMap<&str, usize>) {
    assert_eq!(defined.get(d.core_symbol.as_str()), Some(&d.args.len()));
    d.args.iter().for_each(|a| assert_dict_defined(a, defined));
}

fn is_eq_int(i: &HaskellInstanceSig) -> bool {
    i.class == "Prelude.Eq" && i.heads == [tcon("Prelude.Int")]
}

fn dictionary_functions(out: &HaskellCompileOutput) -> BTreeSet<String> {
    let defined = defined(&out.core);
    out.interface
        .instances
        .iter()
        .map(|i| i.core_symbol.clone())
        .filter(|s| defined.contains_key(s.as_str()))
        .collect()
}

#[test]
fn adr0240_i1_i2_library_without_main_keeps_every_instance() {
    let default = compile(&[("M.hs", M)], false);
    let kept = compile(&[("M.hs", M)], true);
    assert!(!has_entry(&default));
    assert_instances_defined(&default);
    assert_instances_defined(&kept);
    assert_eq!(default.interface.instances, kept.interface.instances);
    assert!(default.interface.instances.iter().any(is_eq_int));
}

#[test]
fn adr0240_i1_i3_program_lists_only_defined_instances() {
    for files in [
        &[("Main.hs", MAIN), ("M.hs", M)][..],
        &[("M.hs", M_WITH_MAIN)][..],
    ] {
        let default = compile(files, false);
        let kept = compile(files, true);
        assert!(has_entry(&default));
        assert_instances_defined(&default);
        assert!(!default.interface.instances.iter().any(is_eq_int));
        // I3: the instances whose dictionary stays, in the order of every instance.
        let defined = defined(&default.core);
        let expected: Vec<HaskellInstanceSig> = kept
            .interface
            .instances
            .iter()
            .filter(|i| defined.contains_key(i.core_symbol.as_str()))
            .cloned()
            .collect();
        assert_eq!(default.interface.instances, expected);
        assert!(default.interface.instances.len() < kept.interface.instances.len());
    }
}

#[test]
fn adr0240_i4_i5_resolve_reports_dropped_dictionaries() {
    let out = compile(&[("Main.hs", MAIN), ("M.hs", M)], false);
    assert_eq!(
        out.interface
            .resolve_instance("Prelude.Eq", &[tcon("Prelude.Int")]),
        Err(HaskellDictError::Dropped(Pred::new(
            "Prelude.Eq",
            tcon("Prelude.Int")
        )))
    );
    let dict = out
        .interface
        .resolve_instance("Prelude.Eq", &[tcon("M.Color")])
        .expect("the dictionary of the user module stays");
    assert_dict_defined(&dict, &defined(&out.core));
}

#[test]
fn adr0240_i1_i2_i4_keep_all_instances_with_main() {
    let out = compile(&[("Main.hs", MAIN), ("M.hs", M)], true);
    assert!(has_entry(&out));
    assert_instances_defined(&out);
    let modules: BTreeSet<&str> = out
        .interface
        .instances
        .iter()
        .map(|i| i.module.as_str())
        .collect();
    for m in ["Prelude", "Data.Map.Internal", "M"] {
        assert!(modules.contains(m), "no instance of {m}");
    }
    let defined = defined(&out.core);
    let ty: Ty = list(tuple(vec![tcon("M.Color"), tcon("Prelude.Int")]));
    for class in ["Prelude.Eq", "Prelude.Ord", "Prelude.Show"] {
        assert_dict_defined(
            &out.interface
                .resolve_instance(class, std::slice::from_ref(&ty))
                .unwrap(),
            &defined,
        );
    }
}

#[test]
fn adr0240_i2_i6_library_with_main_keeps_every_instance_on_request() {
    let with_main = compile(&[("M.hs", M_WITH_MAIN)], true);
    let without_main = compile(&[("M.hs", M_WITHOUT_MAIN)], true);
    assert!(has_entry(&with_main));
    assert!(!has_entry(&without_main));
    assert_instances_defined(&with_main);
    assert_eq!(
        with_main.interface.instances,
        without_main.interface.instances
    );
    assert_eq!(
        dictionary_functions(&with_main),
        dictionary_functions(&without_main)
    );
}

fn names(core: &FrontendCoreModule) -> Vec<&str> {
    core.funcs.iter().map(|f| f.name.as_str()).collect()
}

#[test]
fn adr0240_i3_sample_without_option_matches_adr0178() {
    let mut plain = compile_program(&[SourceText::utf8("Main.hs", SAMPLE)]).expect("compile");
    assert_eq!(plain.len(), 1);
    let plain = plain.pop().unwrap();
    let with_options = compile(&[("Main.hs", SAMPLE)], false);
    assert_eq!(names(&plain), names(&with_options.core));
}

fn lower_to_wasm(core: &FrontendCoreModule) -> Vec<u8> {
    let core = core.clone();
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || {
            compile_frontend_core(
                &core,
                &CompileOptions {
                    optimize: true,
                    target: TargetTriple::Wasm32UnknownUnknown,
                    emit: EmitKind::StaticLib,
                    ..CompileOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("lower to Wasm: {e:?}"))
            .artifact
        })
        .expect("spawn")
        .join()
        .unwrap()
}

#[test]
fn adr0240_a3_sample_with_option_has_an_upper_bound() {
    let out = compile(&[("Main.hs", SAMPLE)], true);
    let wasm = lower_to_wasm(&out.core);
    assert!(
        wasm.len() < 2_000_000,
        "sample Wasm with keep_all_instances is {} bytes",
        wasm.len()
    );
    assert!(
        !wasm
            .windows(b"Prelude__filter".len())
            .any(|w| w == b"Prelude__filter")
    );
}
