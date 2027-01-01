use super::*;
use crate::builtins::ValType;
use crate::mcore::{IntKind, PrimOp, Purity};
use crate::mssa::{SsaBlock, SsaInst, SsaTerm};

fn function(num_vregs: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaFunc {
    SsaFunc {
        name: "test".into(),
        is_pub: false,
        params: vec![0, 1],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts,
            term,
        }],
        num_vregs,
        vreg_types: vec![ValType::Scalar; num_vregs],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
    }
}

fn add(dst: usize, lhs: usize, rhs: usize) -> SsaInst {
    SsaInst::BinOp {
        dst,
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        lhs,
        rhs,
    }
}

fn assert_same_deletions(mut func: SsaFunc) -> SsaFunc {
    let mut iterative = func.clone();
    assert_eq!(eliminate_with_worklist(&mut func), dce_ssa(&mut iterative));
    assert_eq!(
        format!("{:?}", func.blocks),
        format!("{:?}", iterative.blocks)
    );
    assert!(!eliminate_with_worklist(&mut func));
    func
}

#[test]
fn adr0044_a1_optimization_witness() {
    let chain_len = 2048;
    let insts = (2..chain_len + 2).map(|dst| add(dst, dst - 1, 0)).collect();
    let func = assert_same_deletions(function(chain_len + 2, insts, SsaTerm::Return { val: 0 }));
    assert!(func.blocks[0].insts.is_empty());
}

#[test]
fn adr0044_i1_boundary_semantics() {
    let empty = assert_same_deletions(function(2, vec![], SsaTerm::Return { val: 0 }));
    assert!(empty.blocks[0].insts.is_empty());

    let func = assert_same_deletions(function(
        8,
        vec![
            add(2, 0, 1),
            add(3, 2, 2),
            SsaInst::Call {
                dst: 4,
                func: "first_effect".into(),
                args: vec![2],
            },
            add(5, 3, 2),
            SsaInst::Call {
                dst: 6,
                func: "second_effect".into(),
                args: vec![2],
            },
            add(7, 4, 6),
        ],
        SsaTerm::Return { val: 0 },
    ));
    assert!(matches!(
        &func.blocks[0].insts[..],
        [
            SsaInst::BinOp { dst: 2, .. },
            SsaInst::Call { func: first, .. },
            SsaInst::Call { func: second, .. },
        ] if first == "first_effect" && second == "second_effect"
    ));
}

#[test]
fn adr0044_i1_repeated_definitions_match_iterative_dce() {
    let func = assert_same_deletions(function(
        4,
        vec![add(2, 0, 1), add(3, 2, 0), add(3, 2, 1)],
        SsaTerm::Return { val: 0 },
    ));
    assert!(func.blocks[0].insts.is_empty());
}
