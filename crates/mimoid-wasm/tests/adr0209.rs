//! ADR 0209: which WebAssembly outputs take part in the cycle collection.

use mimoid_ir::builtins::ValType;
use mimoid_ir::cycle_rt::CycleSettings;
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::BTreeSet;

/// A function that makes a cell, and a candidate of it on request.
fn program(with_candidate: bool) -> SsaProgram {
    let mut insts = vec![SsaInst::AllocCon {
        dst: 1,
        tag: 1,
        fields: vec![0],
        is_local: false,
    }];
    if with_candidate {
        insts.push(SsaInst::MakeCyclic { obj: 1 });
    }
    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "cell".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            purity: Purity::TotalPure,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts,
                term: SsaTerm::Return { val: 1 },
            }],
            num_vregs: 2,
            vreg_types: vec![ValType::HeapPtr; 2],
            ret_type: ValType::HeapPtr,
            step_func: None,
            returns_bounce: false,
        }],
        ctors: Default::default(),
        host_effects: Vec::new(),
        reachable_ctors: None,
        closure_cycles: Default::default(),
    }
}

fn contains(wasm: &[u8], name: &str) -> bool {
    wasm.windows(name.len()).any(|w| w == name.as_bytes())
}

#[test]
fn adr0209_i8_wasm_outputs_with_the_collection() {
    let emit = |program: &SsaProgram, opts: &CompileOptions| {
        emit_wasm_with_options(program, opts, &AbiManifest::default())
    };
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
    ] {
        for (kind, is_library) in [
            (EmitKind::StaticLib, true),
            (EmitKind::SharedLib, true),
            (EmitKind::Exe, target == TargetTriple::Wasm32UnknownUnknown),
        ] {
            let opts = CompileOptions {
                target,
                emit: kind,
                cycle_settings: CycleSettings::DEFAULT,
                ..CompileOptions::default()
            };
            assert!(opts.reclaims_cycles(), "{target:?} {kind:?}");
            let plain = emit(&program(false), &opts).expect("no candidate");
            let counted = emit(&program(true), &opts).expect("a candidate");
            assert!(plain.len() < counted.len(), "{target:?} {kind:?}");
            for wasm in [&plain, &counted] {
                let exported = contains(wasm, "__mimoid_collect_cycles");
                assert_eq!(exported, is_library, "{target:?} {kind:?}");
                assert!(!contains(wasm, "__mimoid_test_cycle_state"));
            }

            let threads = CompileOptions {
                concurrency: ConcurrencyMode::MultiThread,
                ..opts
            };
            assert!(!threads.reclaims_cycles(), "{target:?} {kind:?}");
            let plain = emit(&program(false), &threads).expect("no candidate");
            assert!(!contains(&plain, "__mimoid_collect_cycles"));
            let err = emit(&program(true), &threads).expect_err("no collection here");
            assert!(err.to_string().contains("no cycle collection"), "{err}");
        }
    }
}
