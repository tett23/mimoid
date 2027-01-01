//! Root ADR 0224: `Dup` and `Drop` of values that are known to be immediates are removed.

mod rc_support;

use mimoid::Purity;
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, check_rc_balance,
    check_rc_balance_without_immediates, elide_immediate_rc,
};
use mimoid::{IntKind, PrimOp as P};
use rc_support::*;
use std::collections::BTreeSet;

/// These bits of the argument of a form make `x` and `y` large.
const BIG_X: i64 = 1 << 40;
const BIG_Y: i64 = 1 << 41;

fn is_small(x: &str) -> E {
    prim(P::ExactIsSmall, vec![var(x)])
}

fn both_small(x: &str, y: &str) -> E {
    prim(P::BitAnd, vec![is_small(x), is_small(y)])
}

fn raw(x: &str) -> E {
    prim(P::ExactSmallVal, vec![var(x)])
}

fn fast_add(x: &str, y: &str) -> E {
    if_(
        both_small(x, y),
        exact_from_small(add(raw(x), raw(y))),
        add(var(x), var(y)),
    )
}

/// `n`, for a value `n + k * 2^100` with `k` at most 2.
fn low(x: E) -> E {
    let minus = |v: &str| sub(var(v), exact_2_100());
    let_(
        "l0",
        x,
        if_(
            is_small("l0"),
            raw("l0"),
            let_(
                "l1",
                minus("l0"),
                if_(is_small("l1"), raw("l1"), exact_to_small(minus("l1"))),
            ),
        ),
    )
}

/// Tests, merges, loops, and constants. Each form takes `s` and reads `x` and `y`, which are
/// immediates or boxes depending on the bits of `s`.
fn forms() -> (FrontendCoreModule, Vec<&'static str>) {
    let mut funcs = vec![
        func(
            "pick",
            false,
            &[("n", Scalar), ("big", Scalar)],
            SmallInt,
            if_(
                prim(P::Eq, vec![var("big"), int(0)]),
                exact_from_small(var("n")),
                add(exact_2_100(), exact_from_small(var("n"))),
            ),
        ),
        func(
            "add_times",
            false,
            &[("k", Scalar), ("a", SmallInt), ("y", SmallInt)],
            SmallInt,
            if_(
                prim(P::Le, vec![var("k"), int(0)]),
                var("a"),
                let_(
                    "b",
                    fast_add("a", "y"),
                    tail_call("add_times", vec![sub(var("k"), int(1)), var("b"), var("y")]),
                ),
            ),
        ),
        func(
            "replace_times",
            false,
            &[("k", Scalar), ("a", SmallInt)],
            SmallInt,
            if_(
                prim(P::Le, vec![var("k"), int(0)]),
                var("a"),
                tail_call(
                    "replace_times",
                    vec![
                        sub(var("k"), int(1)),
                        exact_from_small(add(var("k"), int(1))),
                    ],
                ),
            ),
        ),
        func("low_of", false, &[("a", SmallInt)], Scalar, low(var("a"))),
    ];
    let low_of = |x: &str| call("low_of", vec![var(x)]);
    let is_high = || prim(P::Gt, vec![var("n"), int(4)]);
    let forms = [
        ("sum", low(fast_add("x", "y"))),
        (
            "sum_then_use",
            let_(
                "r",
                fast_add("x", "y"),
                add(low(var("r")), add(low(var("x")), low(var("y")))),
            ),
        ),
        (
            "one_tested",
            if_(
                is_small("x"),
                add(raw("x"), low(var("y"))),
                add(low(var("x")), low(var("y"))),
            ),
        ),
        (
            "kept_in_both",
            let_(
                "c",
                if_(
                    both_small("x", "y"),
                    con(2, vec![var("x"), var("y")]),
                    con(2, vec![var("y"), var("x")]),
                ),
                split(var("c"), &["p", "q"], add(low(var("p")), low(var("q")))),
            ),
        ),
        (
            "small_merge",
            let_(
                "r",
                if_(
                    both_small("x", "y"),
                    exact_from_small(add(raw("x"), int(1))),
                    exact(&[7]),
                ),
                low(var("r")),
            ),
        ),
        (
            "mixed_merge",
            let_(
                "r",
                if_(is_small("x"), var("y"), exact(&[7])),
                add(low(var("r")), low_of("r")),
            ),
        ),
        (
            "select_large",
            let_(
                "r",
                if_(is_high(), var("x"), exact(&[7])),
                add(low(var("r")), low(var("r"))),
            ),
        ),
        (
            "select_literals",
            let_(
                "r",
                if_(is_high(), exact(&[3]), exact(&[7])),
                add(low(var("r")), low_of("r")),
            ),
        ),
        (
            "loop_grows",
            low(call("add_times", vec![int(2), exact(&[0]), var("x")])),
        ),
        (
            "loop_replaces",
            low(call("replace_times", vec![int(9), var("y")])),
        ),
        (
            "twice",
            let_(
                "r",
                if_(
                    is_small("x"),
                    add(var("x"), var("x")),
                    add(var("x"), exact(&[1])),
                ),
                low(var("r")),
            ),
        ),
    ];
    let mut names = Vec::new();
    for (name, body) in forms {
        let bit = |n: i64| prim(P::BitAnd, vec![var("s"), int(n)]);
        let pick = |n: E, big: i64| call("pick", vec![n, bit(big)]);
        let body = let_(
            "n",
            bit(1023),
            let_(
                "x",
                pick(var("n"), BIG_X),
                let_("y", pick(add(var("n"), int(1)), BIG_Y), body),
            ),
        );
        funcs.push(func(name, true, &[("s", Scalar)], Scalar, body));
        names.push(name);
    }
    (module(funcs), names)
}

fn is_rc_of(inst: &SsaInst, v: usize) -> bool {
    matches!(inst, SsaInst::Dup { src } | SsaInst::Drop { src } if *src == v)
}

fn rc_count(ssa: &SsaProgram) -> usize {
    ssa.funcs
        .iter()
        .flat_map(insts)
        .filter(|i| matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. }))
        .count()
}

#[test]
fn adr0224_i1_i4_values_and_heap_match_unoptimized() {
    let (module, names) = forms();
    let calls: Vec<(String, i64)> = names
        .iter()
        .flat_map(|n| [0, BIG_X, BIG_Y, BIG_X | BIG_Y].map(|big| ((*n).to_owned(), 5 + big)))
        .collect();
    let plain = observe_wasm(&module, false, &calls, 1000, "adr0224");
    assert_eq!(plain.len(), calls.len());
    for (call, seen) in calls.iter().zip(&plain) {
        assert_eq!(seen.heap, 0, "{call:?} {seen:?}");
    }
    let optimized = Some(observe_wasm(&module, true, &calls, 1000, "adr0224"));
    let native = [false, true].map(|o| observe_native(&module, o, &calls, 1000, "adr0224"));
    for seen in native.into_iter().chain([optimized]).flatten() {
        let wrong: Vec<_> = calls
            .iter()
            .zip(seen.iter().zip(&plain))
            .filter(|(_, (a, b))| a != b)
            .collect();
        assert!(wrong.is_empty() && seen.len() == plain.len(), "{wrong:#?}");
    }
}

#[test]
fn adr0224_i3_counts_balance_after_elision() {
    // `adr0174_i1` applies the same checks to the shapes of ADR 0174.
    let mut ssa = with_local_allocs(counted_ssa(&forms().0, true));
    assert_eq!(check_rc_balance(&ssa).errors, Vec::<String>::new());
    assert!(elide_immediate_rc(&mut ssa) > 0);
    assert_eq!(
        check_rc_balance_without_immediates(&ssa).errors,
        Vec::<String>::new()
    );
}

/// The values that `cond` shows to be immediates, by the definitions in `func`.
fn tested_by(func: &SsaFunc, cond: usize) -> Vec<usize> {
    insts(func)
        .flat_map(|i| match i {
            SsaInst::UnOp {
                dst,
                op: P::ExactIsSmall,
                arg,
                ..
            } if *dst == cond => vec![*arg],
            SsaInst::BinOp {
                dst,
                op: P::BitAnd,
                lhs,
                rhs,
                ..
            } if *dst == cond => [tested_by(func, *lhs), tested_by(func, *rhs)].concat(),
            _ => Vec::new(),
        })
        .collect()
}

/// `Dup` and `Drop` of results that are immediates, and of tested values in the block after
/// the test.
fn known_immediate_rc(ssa: &SsaProgram) -> [usize; 2] {
    let mut counts = [0, 0];
    for func in &ssa.funcs {
        for inst in insts(func) {
            let known = match inst {
                SsaInst::BigIntLit { dst, words, .. } if words.len() <= 1 => *dst,
                SsaInst::UnOp {
                    dst,
                    op: P::ExactFromSmall,
                    ..
                } => *dst,
                _ => continue,
            };
            counts[0] += insts(func).filter(|i| is_rc_of(i, known)).count();
        }
        for block in &func.blocks {
            let SsaTerm::CondBr {
                cond, then_target, ..
            } = &block.term
            else {
                continue;
            };
            for v in tested_by(func, *cond) {
                let then = &func.blocks[*then_target];
                counts[1] += then.insts.iter().filter(|i| is_rc_of(i, v)).count();
            }
        }
    }
    counts
}

#[test]
fn adr0224_i5_known_immediates_have_no_rc() {
    let mut ssa = with_local_allocs(counted_ssa(&forms().0, true));
    let before = known_immediate_rc(&ssa);
    assert!(before.iter().all(|n| *n > 0), "{before:?}");
    elide_immediate_rc(&mut ssa);
    assert_eq!(known_immediate_rc(&ssa), [0, 0]);
}

// --- functions made by hand ---

fn block(id: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params: vec![],
        insts,
        term,
    }
}

/// A function of the integers `v0` and `v1` and the scalar `v2`. The other registers are
/// scalars from `v3`, except `v9`, which is an integer.
fn program(blocks: Vec<SsaBlock>) -> SsaProgram {
    let mut vreg_types = vec![Scalar; 10];
    for v in [0, 1, 9] {
        vreg_types[v] = SmallInt;
    }
    let f = SsaFunc {
        name: "f".to_owned(),
        is_pub: true,
        params: vec![0, 1, 2],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs: vreg_types.len(),
        vreg_types,
        ret_type: Scalar,
        purity: Purity::TotalPure,
    };
    SsaProgram {
        funcs: vec![f],
        ..counted_ssa(&module(vec![]), true)
    }
}

fn test_small(dst: usize, arg: usize) -> SsaInst {
    SsaInst::UnOp {
        dst,
        op: P::ExactIsSmall,
        kind: IntKind::Unresolved,
        arg,
    }
}

fn bit_and(dst: usize, lhs: usize, rhs: usize) -> SsaInst {
    SsaInst::BinOp {
        dst,
        op: P::BitAnd,
        kind: IntKind::Unresolved,
        lhs,
        rhs,
    }
}

fn drops(values: &[usize]) -> Vec<SsaInst> {
    values.iter().map(|&src| SsaInst::Drop { src }).collect()
}

fn br(target: usize) -> SsaTerm {
    SsaTerm::Br {
        target,
        args: vec![],
    }
}

fn cond_br(cond: usize, then_target: usize, else_target: usize) -> SsaTerm {
    SsaTerm::CondBr {
        cond,
        then_target,
        then_args: vec![],
        else_target,
        else_args: vec![],
    }
}

const RETURN: SsaTerm = SsaTerm::Return { val: 2 };

/// The values that each block of the function drops.
fn dropped(ssa: &SsaProgram) -> Vec<Vec<usize>> {
    let drop_of = |i: &SsaInst| match i {
        SsaInst::Drop { src } => Some(*src),
        _ => None,
    };
    ssa.funcs[0]
        .blocks
        .iter()
        .map(|b| b.insts.iter().filter_map(drop_of).collect())
        .collect()
}

fn assert_elides(mut ssa: SsaProgram, want: &[&[usize]]) {
    let no_errors = Vec::<String>::new();
    assert_eq!(check_rc_balance(&ssa).errors, no_errors);
    let (counts, others) = (
        rc_count(&ssa),
        insts(&ssa.funcs[0]).count() - rc_count(&ssa),
    );
    let removed = elide_immediate_rc(&mut ssa);
    assert_eq!(dropped(&ssa), want);
    assert_eq!(rc_count(&ssa), counts - removed);
    assert_eq!(insts(&ssa.funcs[0]).count() - rc_count(&ssa), others);
    assert_eq!(check_rc_balance_without_immediates(&ssa).errors, no_errors);
}

/// Both arguments are tested in block 0, and dropped in blocks 1 and 2.
fn two_tests() -> SsaProgram {
    let tests = vec![test_small(3, 0), test_small(4, 1), bit_and(5, 3, 4)];
    program(vec![
        block(0, tests, cond_br(5, 1, 2)),
        block(1, drops(&[0, 1]), RETURN),
        block(2, drops(&[0, 1]), RETURN),
    ])
}

/// Block 1 is after the test, and is also reached from block 3 without it.
fn shared_target() -> SsaProgram {
    program(vec![
        block(0, vec![], cond_br(2, 2, 3)),
        block(1, drops(&[0, 1]), RETURN),
        block(2, vec![test_small(3, 0)], cond_br(3, 1, 4)),
        block(3, vec![], br(1)),
        block(4, drops(&[0, 1]), RETURN),
    ])
}

/// The true branch of the test goes back to the entry block.
fn entry_target() -> SsaProgram {
    program(vec![
        block(0, vec![], cond_br(2, 1, 2)),
        block(1, vec![test_small(3, 0)], cond_br(3, 0, 2)),
        block(2, drops(&[0, 1]), RETURN),
    ])
}

/// The entry block drops `v0`, and the true branch of the test goes back to it with another
/// reference.
fn entry_drop() -> SsaProgram {
    let entry = [vec![SsaInst::Dup { src: 0 }], drops(&[0])].concat();
    let mut ssa = entry_target();
    ssa.funcs[0].blocks[0].insts = entry;
    ssa
}

#[test]
fn adr0224_i2_boundary_literals() {
    for (neg, word, elided) in [
        (false, (1u64 << 62) - 1, true),
        (true, 1 << 62, true),
        (false, 1 << 62, false),
        (true, (1 << 62) + 1, false),
    ] {
        for words in [vec![word], vec![word, 0]] {
            let literal = SsaInst::BigIntLit { dst: 9, neg, words };
            let insts = [vec![literal], drops(&[0, 1, 9])].concat();
            let want: &[usize] = if elided { &[0, 1] } else { &[0, 1, 9] };
            assert_elides(program(vec![block(0, insts, RETURN)]), &[want]);
        }
    }
    let wide = SsaInst::BigIntLit {
        dst: 9,
        neg: false,
        words: vec![1, 1],
    };
    let insts = [vec![wide], drops(&[0, 1, 9])].concat();
    assert_elides(program(vec![block(0, insts, RETURN)]), &[&[0, 1, 9]]);
}

#[test]
fn adr0224_i2_functions_without_rc_are_unchanged() {
    let mut ssa = program(vec![block(0, vec![test_small(3, 0)], RETURN)]);
    let before = ssa.to_string();
    assert_eq!(elide_immediate_rc(&mut ssa), 0);
    assert_eq!(ssa.to_string(), before);
}

#[test]
fn adr0224_i2_i5_tested_values_have_no_drops() {
    assert_elides(two_tests(), &[&[], &[], &[0, 1]]);
    // A block that the true branch dominates.
    let mut ssa = two_tests();
    let blocks = &mut ssa.funcs[0].blocks;
    blocks[1] = block(1, vec![], br(3));
    blocks.push(block(3, drops(&[0, 1]), RETURN));
    assert_elides(ssa, &[&[], &[], &[0, 1], &[]]);
}

#[test]
fn adr0224_i2_shared_targets_keep_drops() {
    let all: &[usize] = &[0, 1];
    assert_elides(shared_target(), &[&[], all, &[], &[], all]);
    // Both branches of the test go to block 1.
    let ssa = program(vec![
        block(0, vec![test_small(3, 0)], cond_br(3, 1, 1)),
        block(1, drops(all), RETURN),
    ]);
    assert_elides(ssa, &[&[], all]);
    assert_elides(entry_target(), &[&[], &[], all]);
    assert_elides(entry_drop(), &[&[0], &[], all]);
}

#[test]
fn adr0224_i2_i5_one_sided_bit_and() {
    for operands in [(3, 2), (2, 3)] {
        let tests = vec![test_small(3, 0), bit_and(4, operands.0, operands.1)];
        let ssa = program(vec![
            block(0, tests, cond_br(4, 1, 2)),
            block(1, drops(&[0, 1]), RETURN),
            block(2, drops(&[0, 1]), RETURN),
        ]);
        assert_elides(ssa, &[&[], &[1], &[0, 1]]);
    }
}

#[test]
fn adr0224_i3_checker_reports_wrong_elision() {
    for (what, mut ssa, at) in [
        ("false branch", two_tests(), 2),
        ("shared target", shared_target(), 1),
        ("entry block", entry_drop(), 0),
    ] {
        elide_immediate_rc(&mut ssa);
        let insts = &mut ssa.funcs[0].blocks[at].insts;
        let n = insts.len();
        insts.retain(|i| !matches!(i, SsaInst::Drop { src: 0 }));
        assert_eq!(insts.len(), n - 1, "{what}");
        let errors = check_rc_balance_without_immediates(&ssa).errors;
        assert!(!errors.is_empty(), "{what}");
    }
}
