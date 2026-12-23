//! ADR 0209: what the cycle collection changes in the native code, and what it does not.

use mimoid_ir::builtins::ValType;
use mimoid_ir::cycle_rt::CycleSettings;
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::aarch64::emit_aarch64_program_with_options;
use mimoid_native::x86_64::emit_x86_64_program_with_options;
use mimoid_native::{NativeObject, NativeOsKind, emit_native_with_options};
use std::collections::BTreeSet;

const TARGETS: [TargetTriple; 6] = [
    TargetTriple::Aarch64AppleDarwin,
    TargetTriple::Aarch64UnknownLinuxGnu,
    TargetTriple::X86_64UnknownLinuxGnu,
    TargetTriple::X86_64UnknownLinuxMusl,
    TargetTriple::X86_64PcWindowsGnu,
    TargetTriple::X86_64PcWindowsMsvc,
];

fn func(name: &str, params: Vec<usize>, types: Vec<ValType>, insts: Vec<SsaInst>) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::HeapPtr,
        num_vregs: types.len(),
        vreg_types: types,
        step_func: None,
        returns_bounce: false,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts,
            term: SsaTerm::Return { val: 0 },
        }],
    }
}

/// `keep` counts an ordinary cell up and down. `cycle` makes a candidate.
fn program(with_candidate: bool) -> SsaProgram {
    let mut funcs = vec![func(
        "keep",
        vec![0],
        vec![ValType::HeapPtr],
        vec![SsaInst::Dup { src: 0 }, SsaInst::Drop { src: 0 }],
    )];
    if with_candidate {
        funcs.push(func(
            "cycle",
            vec![1],
            vec![ValType::HeapPtr, ValType::HeapPtr],
            vec![
                SsaInst::AllocCon {
                    dst: 0,
                    tag: 1,
                    fields: vec![1],
                    is_local: false,
                },
                SsaInst::MakeCyclic { obj: 0 },
            ],
        ));
    }
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    }
}

fn options(target: TargetTriple, emit: EmitKind) -> CompileOptions {
    CompileOptions {
        target,
        emit,
        cycle_settings: CycleSettings::DEFAULT,
        // The public functions then run on the stack of the caller.
        run_stack_bytes: 0,
        ..CompileOptions::default()
    }
}

fn is_aarch64(target: TargetTriple) -> bool {
    matches!(
        target,
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu
    )
}

fn object(target: TargetTriple, with_candidate: bool) -> NativeObject {
    let os = match target {
        TargetTriple::Aarch64AppleDarwin => NativeOsKind::Darwin,
        TargetTriple::X86_64UnknownLinuxMusl => NativeOsKind::LinuxMusl,
        TargetTriple::X86_64PcWindowsGnu => NativeOsKind::WindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc => NativeOsKind::WindowsMsvc,
        _ => NativeOsKind::LinuxGnu,
    };
    let opts = options(target, EmitKind::StaticLib);
    let program = program(with_candidate);
    if is_aarch64(target) {
        emit_aarch64_program_with_options(&program, os, &opts, false).expect("aarch64")
    } else {
        emit_x86_64_program_with_options(&program, os, &opts, false).expect("x86_64")
    }
}

fn text<'a>(obj: &'a NativeObject, name: &str) -> &'a [u8] {
    let start = obj
        .symbols
        .iter()
        .find(|s| s.name.trim_start_matches('_') == name.trim_start_matches('_'))
        .unwrap_or_else(|| panic!("no symbol {name}"))
        .offset;
    let end = obj
        .symbols
        .iter()
        .map(|s| s.offset)
        .filter(|&at| at > start)
        .min()
        .unwrap_or(obj.text.len());
    &obj.text[start..end]
}

/// The AArch64 instructions up to store number `stores` of a count, without the targets of the
/// branches. An ordinary cell that stays alive takes none of those branches.
fn aarch64_until_store(text: &[u8], stores: usize) -> Vec<u32> {
    let mut out = Vec::new();
    let mut seen = 0;
    for word in text.as_chunks::<4>().0 {
        let word = u32::from_le_bytes(*word);
        let is_cond_branch = word & 0xFF00_0010 == 0x5400_0000;
        let is_zero_branch = word & 0x7E00_0000 == 0x3400_0000;
        out.push(if is_cond_branch {
            word & 0xFF00_000F
        } else if is_zero_branch {
            word & 0xFF00_001F
        } else {
            word
        });
        if word & 0xFFC0_0000 == 0xB900_0000 {
            seen += 1;
            if seen == stores {
                return out;
            }
        }
    }
    panic!("no store of the count");
}

/// The same for the first store of a count in the x86_64 `__mimoid_drop`.
fn x86_64_until_store(text: &[u8]) -> Vec<u8> {
    // mov dword [rdi + 0], eax
    const STORE: [u8; 6] = [0x89, 0x87, 0, 0, 0, 0];
    let end = text
        .windows(STORE.len())
        .position(|w| w == STORE)
        .expect("a store of the count");
    let mut out = text[..end].to_vec();
    for at in 0..end.saturating_sub(5) {
        // jcc rel32
        if text[at] == 0x0F && text[at + 1] & 0xF0 == 0x80 {
            out[at + 2..at + 6].fill(0);
        }
    }
    out
}

#[test]
fn adr0209_i5_ordinary_cells_run_no_more_instructions() {
    for target in TARGETS {
        let plain = object(target, false);
        let counted = object(target, true);
        let both = |name: &'static str| (text(&counted, name), text(&plain, name));
        let (new, old) = both("__mimoid_dup");
        assert!(new.len() <= old.len(), "{target:?}");
        // The code beside each use, and the helper of `Drop`, leave the path of ordinary cells
        // for candidates only. The public symbol only checks the owner of the heap around this
        // body.
        let (new, old) = both("keep__mimoid_rs_body");
        let (new_drop, old_drop) = both("__mimoid_drop");
        if is_aarch64(target) {
            assert!(
                aarch64_until_store(new, 2).len() <= aarch64_until_store(old, 2).len(),
                "{target:?}"
            );
            assert_eq!(
                aarch64_until_store(new_drop, 1),
                aarch64_until_store(old_drop, 1),
                "{target:?}"
            );
        } else {
            assert_eq!(new.len(), old.len(), "{target:?}");
            assert_eq!(
                x86_64_until_store(new_drop),
                x86_64_until_store(old_drop),
                "{target:?}"
            );
        }
    }
}

#[test]
fn adr0209_i8_other_configurations_are_unchanged() {
    let emit = |program: &SsaProgram, opts: &CompileOptions| {
        emit_native_with_options(program, opts, &AbiManifest::default())
    };
    for target in TARGETS {
        // A Windows DLL does not release values.
        let is_windows = matches!(
            target,
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc
        );
        for (kind, collects) in [
            (EmitKind::Obj, true),
            (EmitKind::StaticLib, true),
            (EmitKind::SharedLib, !is_windows),
            (EmitKind::Exe, false),
            (EmitKind::Auto, false),
        ] {
            let opts = options(target, kind);
            assert_eq!(opts.reclaims_cycles(), collects, "{target:?} {kind:?}");
            let threads = CompileOptions {
                concurrency: ConcurrencyMode::MultiThread,
                ..opts.clone()
            };
            assert!(!threads.reclaims_cycles(), "{target:?} {kind:?}");
            for other in [&opts, &threads] {
                if other.reclaims_cycles() {
                    continue;
                }
                let err = emit(&program(true), other).expect_err("no collection here");
                assert!(err.to_string().contains("no cycle collection"), "{err}");
            }
        }
    }
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
    ] {
        for kind in [EmitKind::Exe, EmitKind::StaticLib] {
            assert!(!options(target, kind).reclaims_cycles(), "{target:?}");
        }
    }

    // Without a candidate, a library has the public function and nothing else of the collection.
    for target in TARGETS {
        let plain = object(target, false);
        let has = |obj: &NativeObject, name: &str| {
            obj.symbols
                .iter()
                .any(|s| s.name.trim_start_matches('_') == name)
        };
        assert!(has(&plain, "mimoid_collect_cycles"), "{target:?}");
        assert!(!has(&plain, "mimoid_cyc_new"), "{target:?}");
        assert!(has(&object(target, true), "mimoid_cyc_new"), "{target:?}");
    }
}
