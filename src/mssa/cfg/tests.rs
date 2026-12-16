use super::compact_func;
use crate::builtins::ValType;
use crate::mcore::Purity;
use crate::mssa::{SsaBlock, SsaFunc, SsaInst, SsaTerm, VReg};

fn block(id: usize, params: &[VReg], insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params: params.to_vec(),
        insts,
        term,
    }
}

fn function(blocks: Vec<SsaBlock>) -> SsaFunc {
    SsaFunc {
        name: "cfg".to_owned(),
        is_pub: true,
        params: vec![0, 1, 2],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs: 16,
        vreg_types: vec![ValType::Scalar; 16],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
    }
}

fn br(target: usize, args: &[VReg]) -> SsaTerm {
    SsaTerm::Br {
        target,
        args: args.to_vec(),
    }
}

#[test]
fn adr0034_i1_i2_i3_compact_cfg_preserves_edges_and_removes_dead_blocks() {
    let mut single = function(vec![block(0, &[], vec![], SsaTerm::Return { val: 1 })]);
    compact_func(&mut single);
    assert!(matches!(single.blocks[0].term, SsaTerm::Return { val: 1 }));

    let mut func = function(vec![
        block(0, &[], vec![SsaInst::Dup { src: 1 }], br(2, &[1, 2])),
        block(1, &[], vec![SsaInst::ExcThrow { val: 0 }], SsaTerm::Trap),
        block(2, &[3, 4], vec![SsaInst::Drop { src: 3 }], br(3, &[4, 3])),
        block(
            3,
            &[5, 6],
            vec![],
            SsaTerm::CondBr {
                cond: 0,
                then_target: 4,
                then_args: vec![5],
                else_target: 4,
                else_args: vec![6],
            },
        ),
        block(4, &[7], vec![], br(5, &[7])),
        block(5, &[8], vec![], SsaTerm::Return { val: 8 }),
    ]);
    compact_func(&mut func);
    assert_eq!(func.blocks.len(), 2);
    assert_eq!(func.blocks[1].id, 1);
    assert!(matches!(
        func.blocks[0].insts.as_slice(),
        [SsaInst::Dup { src: 1 }, SsaInst::Drop { src: 1 }]
    ));
    match &func.blocks[0].term {
        SsaTerm::CondBr {
            then_target,
            then_args,
            else_target,
            else_args,
            ..
        } => {
            assert_eq!((*then_target, *else_target), (1, 1));
            assert_eq!(then_args, &[2]);
            assert_eq!(else_args, &[1]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(func.blocks[1].params, vec![8]);
    assert!(matches!(func.blocks[1].term, SsaTerm::Return { val: 8 }));

    let mut cycle = function(vec![
        block(0, &[], vec![], br(1, &[1])),
        block(1, &[3], vec![], br(2, &[3])),
        block(2, &[4], vec![], br(1, &[4])),
    ]);
    compact_func(&mut cycle);
    assert_eq!(cycle.blocks.len(), 3);
    assert!(matches!(
        cycle.blocks[1].term,
        SsaTerm::Br { target: 2, .. }
    ));
    assert!(matches!(
        cycle.blocks[2].term,
        SsaTerm::Br { target: 1, .. }
    ));

    let mut self_loop = function(vec![
        block(0, &[], vec![], br(1, &[1])),
        block(1, &[3], vec![], br(1, &[3])),
    ]);
    compact_func(&mut self_loop);
    assert_eq!(self_loop.blocks.len(), 2);
    assert!(matches!(
        self_loop.blocks[1].term,
        SsaTerm::Br { target: 1, .. }
    ));

    let mut entry_loop = function(vec![
        block(0, &[], vec![], br(1, &[])),
        block(1, &[], vec![], br(0, &[])),
    ]);
    compact_func(&mut entry_loop);
    assert_eq!(entry_loop.blocks.len(), 1);
    assert!(matches!(
        entry_loop.blocks[0].term,
        SsaTerm::Br { target: 0, .. }
    ));
    let program = crate::mssa::SsaProgram {
        funcs: vec![entry_loop],
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    };
    assert!(crate::wasm::emit_wasm(&program, crate::TailCallMode::ReturnCall).is_ok());

    let mut downstream = function(vec![
        block(0, &[], vec![], br(1, &[1])),
        block(
            1,
            &[3],
            vec![],
            SsaTerm::CondBr {
                cond: 2,
                then_target: 2,
                then_args: vec![],
                else_target: 3,
                else_args: vec![],
            },
        ),
        block(2, &[], vec![], SsaTerm::Return { val: 3 }),
        block(3, &[], vec![], SsaTerm::Return { val: 3 }),
    ]);
    compact_func(&mut downstream);
    assert_eq!(downstream.blocks.len(), 3);
    assert!(
        downstream.blocks[1..]
            .iter()
            .all(|block| matches!(block.term, SsaTerm::Return { val: 1 }))
    );

    let mut type_mismatch = function(vec![
        block(0, &[], vec![], br(1, &[1])),
        block(1, &[3], vec![], SsaTerm::Return { val: 3 }),
    ]);
    type_mismatch.vreg_types[3] = ValType::Unknown;
    compact_func(&mut type_mismatch);
    assert_eq!(type_mismatch.blocks.len(), 2);
}

#[test]
fn adr0034_i5_preserve_abi_and_wasm_host_imports() {
    use crate::mssa::SsaProgram;
    use crate::{AbiManifest, CompileOptions, TargetTriple, component, prepare_codegen_ir, wasm};

    let host = |op: &str, dst, args: Vec<VReg>| SsaInst::HostCall {
        dst,
        eff: None,
        op: op.into(),
        import_module: None,
        import_name: Some(op.into()),
        arg_types: vec![ValType::Scalar; args.len()],
        args,
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        metered: false,
    };
    let baseline = SsaProgram {
        funcs: vec![function(vec![
            block(0, &[], vec![host("first", 3, vec![0, 1])], br(2, &[])),
            block(
                1,
                &[],
                vec![
                    SsaInst::HostOpaqueLit {
                        dst: 4,
                        type_tag: "dead_token".into(),
                        handle: 0,
                    },
                    host("second", 5, vec![2]),
                ],
                SsaTerm::Return { val: 5 },
            ),
            block(
                2,
                &[],
                vec![host("third", 6, vec![])],
                SsaTerm::Return { val: 6 },
            ),
        ])],
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    };

    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
    ] {
        let opts = CompileOptions {
            target,
            host_import_module: "test_host".into(),
            ..CompileOptions::default()
        };
        let before_abi = AbiManifest::from_ssa(&baseline);
        let mut program = baseline.clone();
        let (abi, imports) = prepare_codegen_ir(&mut program, &opts, None);
        assert_eq!(program.funcs[0].blocks.len(), 1);
        assert_eq!(before_abi, abi);
        assert_eq!(abi.host_opaque_types, ["dead_token"]);

        let (before, after) = if target == TargetTriple::Wasm32Wasip2 {
            let before = component::emit_component(&baseline, opts.tail_call_mode).unwrap();
            let after =
                component::emit_component_with_imports(&program, opts.tail_call_mode, imports)
                    .unwrap();
            (
                component_core(&before).to_vec(),
                component_core(&after).to_vec(),
            )
        } else {
            (
                wasm::emit_wasm_with_options(&baseline, &opts, &before_abi).unwrap(),
                wasm::emit_wasm_with_imports(&program, &opts, &abi, imports).unwrap(),
            )
        };
        // Import entries carry type indices. Compare the type section as well as the complete,
        // ordered import list, including the import whose only call was unreachable.
        assert_eq!(section(&before, 1, 0), section(&after, 1, 0));
        assert_eq!(section(&before, 2, 0), section(&after, 2, 0));
        assert!(
            section(&after, 2, 0)
                .windows(6)
                .any(|name| name == b"second")
        );
    }
}

fn component_core(bytes: &[u8]) -> &[u8] {
    section(bytes, 1, 1)
}

fn section(bytes: &[u8], want: u8, mut skip: usize) -> &[u8] {
    let mut pos = 8;
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let mut size = 0;
        for shift in (0..35).step_by(7) {
            let byte = bytes[pos];
            pos += 1;
            size |= usize::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                break;
            }
        }
        if id == want {
            if skip == 0 {
                return &bytes[pos..pos + size];
            }
            skip -= 1;
        }
        pos += size;
    }
    panic!("missing section {want}");
}
