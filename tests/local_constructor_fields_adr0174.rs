//! Root ADR 0174: fields of a local constructor stay alive until their last use, and
//! `SmallInt` values are reference counted.

mod rc_support;

use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendFunc, parse_frontend_core_binary,
};
use mimoid::mssa::{
    RcBalance, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, check_rc_balance,
    check_rc_balance_without_immediates, elide_immediate_rc,
};
use mimoid::{PrimOp, Purity, ValType};
use rc_support::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The shapes are split into this many modules, which are checked in parallel.
const PARTS: usize = 24;
const BIG: i64 = 1 << 62;
/// The functions throw for this argument when the case uses exceptions.
const THROWS: i64 = 3;
const PLAIN: i64 = 5;
const CAUGHT: i64 = 70_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Thunk,
    Boxed,
    Strict,
    Con,
    Borrowed,
    ExactSmall,
    ExactBig,
    Immortal,
}

const KINDS: [Kind; 8] = [
    Kind::Thunk,
    Kind::Boxed,
    Kind::Strict,
    Kind::Con,
    Kind::Borrowed,
    Kind::ExactSmall,
    Kind::ExactBig,
    Kind::Immortal,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Passing {
    Direct,
    BlockParam,
    Select,
    BorrowingCall,
    OwningCall,
    Captured,
    Throwing,
}

const PASSINGS: [Passing; 7] = [
    Passing::Direct,
    Passing::BlockParam,
    Passing::Select,
    Passing::BorrowingCall,
    Passing::OwningCall,
    Passing::Captured,
    Passing::Throwing,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reads {
    First,
    All,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    Compare,
    TwoCons,
    OneBranch,
    Return,
}

#[derive(Debug, Clone)]
struct Shape {
    fields: Vec<Kind>,
    passing: Passing,
    forces: usize,
    reads: Reads,
    after: After,
    in_loop: bool,
}

/// All combinations of the test design. One read field equals all fields for arity 1, and
/// nothing can be returned when no field is read.
fn shapes() -> Vec<Shape> {
    let mut fields: Vec<Vec<Kind>> = Vec::new();
    for (i, &k) in KINDS.iter().enumerate() {
        let next = KINDS[(i + 1) % KINDS.len()];
        fields.extend([
            vec![k],
            vec![k, k],
            vec![k, next],
            vec![k, k, k],
            vec![k, next, k],
        ]);
    }
    let mut out = Vec::new();
    for fields in fields {
        for passing in PASSINGS {
            for forces in 0..=2 {
                for reads in [Reads::First, Reads::All, Reads::None] {
                    if fields.len() == 1 && reads == Reads::First {
                        continue;
                    }
                    for after in [
                        After::Compare,
                        After::TwoCons,
                        After::OneBranch,
                        After::Return,
                    ] {
                        if reads == Reads::None && after == After::Return {
                            continue;
                        }
                        for in_loop in [false, true] {
                            out.push(Shape {
                                fields: fields.clone(),
                                passing,
                                forces,
                                reads,
                                after,
                                in_loop,
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

/// Binds `name` to a field value that reads back as `s + offset` (`t` holds `s + 50`).
fn bind_field(kind: Kind, name: &str, offset: i64, body: E) -> E {
    let value = add(var("s"), int(offset));
    match kind {
        Kind::Thunk => lazy(name, call("opaque", vec![value]), body),
        Kind::Boxed => let_(name, call("boxed", vec![value]), body),
        Kind::Strict => let_(name, value, body),
        Kind::Con => let_(name, call("cell", vec![value]), body),
        Kind::Borrowed => let_(name, var("t"), body),
        Kind::ExactSmall => let_(name, call("exact_small", vec![value]), body),
        Kind::ExactBig => let_(name, call("exact_big", vec![value]), body),
        Kind::Immortal => let_cyclic_cell(name, value, body),
    }
}

fn read_field(kind: Kind, field: E) -> E {
    match kind {
        Kind::Thunk | Kind::Borrowed => force(field),
        Kind::Boxed => sub(field, int(BIG)),
        Kind::Strict => field,
        Kind::Con => split(field, &["inner"], var("inner")),
        Kind::ExactSmall => exact_to_small(field),
        Kind::ExactBig => exact_to_small(sub(add(field, exact(&[0])), exact_2_100())),
        Kind::Immortal => split(field, &["head", "tail"], var("head")),
    }
}

fn field_value(kind: Kind, s: i64, offset: i64) -> i64 {
    s + if kind == Kind::Borrowed { 50 } else { offset }
}

impl Shape {
    fn build(&self, name: &str, base: i64, body: E) -> E {
        let names: Vec<String> = (0..self.fields.len())
            .map(|i| format!("{name}_{i}"))
            .collect();
        let cell = con(names.len(), names.iter().map(|n| var(n)).collect());
        // The fields are bound inside the value and a `Force` wraps it, as the Haskell
        // front end does. The optimiser of mCore then keeps the constructor.
        let value = self
            .fields
            .iter()
            .zip(&names)
            .enumerate()
            .rev()
            .fold(cell, |rest, (i, (&k, n))| {
                bind_field(k, n, base + i as i64, rest)
            });
        let_(name, self.force(value), body)
    }

    fn force(&self, value: E) -> E {
        (0..self.forces).fold(value, |e, _| force(e))
    }

    fn read_count(&self) -> usize {
        match self.reads {
            Reads::First => 1,
            Reads::All => self.fields.len(),
            Reads::None => 0,
        }
    }

    /// Takes `scrutinee` apart and combines the read fields.
    fn take(&self, scrutinee: E, after: After) -> E {
        let scrutinee = self.force(scrutinee);
        let names: Vec<String> = (0..self.fields.len()).map(|i| format!("r{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let sum = self.fields[..self.read_count()]
            .iter()
            .zip(&names)
            .fold(int(1), |acc, (&k, n)| add(acc, read_field(k, var(n))));
        let body = match after {
            After::Compare => if_(
                prim(PrimOp::Eq, vec![sum, int(self.sum(PLAIN, 10))]),
                int(1000),
                int(2000),
            ),
            After::TwoCons => sum,
            After::OneBranch => if_(prim(PrimOp::Gt, vec![var("s"), int(4)]), sum, int(-7)),
            After::Return => {
                let rest = self.fields[1..self.read_count()]
                    .iter()
                    .zip(&names[1..])
                    .fold(int(0), |acc, (&k, n)| add(acc, read_field(k, var(n))));
                if_(
                    prim(PrimOp::Eq, vec![rest, int(-1)]),
                    call("opaque", vec![var(&names[0])]),
                    var(&names[0]),
                )
            }
        };
        split(scrutinee, &refs, body)
    }

    fn sum(&self, s: i64, base: i64) -> i64 {
        1 + self.fields[..self.read_count()]
            .iter()
            .enumerate()
            .map(|(i, &k)| field_value(k, s, base + i as i64))
            .sum::<i64>()
    }

    /// One evaluation of the case, with `s` and `t` in scope.
    fn once(&self) -> E {
        let small = || prim(PrimOp::Gt, vec![var("s"), int(4)]);
        let first = match self.passing {
            Passing::Direct => self.build("p", 10, self.take(var("p"), self.after)),
            Passing::BlockParam => let_(
                "p",
                if_(
                    small(),
                    self.build("p1", 10, var("p1")),
                    self.build("p2", 10, call("opaque", vec![var("p2")])),
                ),
                self.take(var("p"), self.after),
            ),
            Passing::Select => self.build(
                "p1",
                10,
                self.build(
                    "p2",
                    20,
                    let_(
                        "p",
                        if_(small(), var("p1"), var("p2")),
                        self.take(var("p"), self.after),
                    ),
                ),
            ),
            Passing::BorrowingCall => self.build(
                "p",
                10,
                let_(
                    "n",
                    call(&format!("peek{}", self.fields.len()), vec![var("p")]),
                    let_("q", self.take(var("p"), self.after), {
                        if_(
                            prim(PrimOp::Eq, vec![var("n"), int(self.fields.len() as i64)]),
                            var("q"),
                            int(-1),
                        )
                    }),
                ),
            ),
            Passing::OwningCall => self.build(
                "p",
                10,
                let_(
                    "p3",
                    call("opaque", vec![var("p")]),
                    self.take(var("p3"), self.after),
                ),
            ),
            Passing::Captured => self.build(
                "p",
                10,
                lazy(
                    "later",
                    self.take(var("p"), self.after),
                    force(call("opaque", vec![var("later")])),
                ),
            ),
            Passing::Throwing => self.build(
                "p",
                10,
                E::TryCatch {
                    body: Box::new(let_(
                        "g",
                        call("guard", vec![var("s")]),
                        let_("q", self.take(var("p"), self.after), {
                            if_(prim(PrimOp::Eq, vec![var("g"), int(0)]), var("q"), int(-1))
                        }),
                    )),
                    catch_var: "caught".to_owned(),
                    handler: Box::new(if self.after == After::Return {
                        self.take(var("p"), self.after)
                    } else {
                        int(CAUGHT)
                    }),
                },
            ),
        };
        if self.after == After::TwoCons {
            let_(
                "first",
                first,
                self.build(
                    "z",
                    30,
                    add(var("first"), self.take(var("z"), After::TwoCons)),
                ),
            )
        } else {
            first
        }
    }

    fn expected(&self, s: i64) -> i64 {
        // The second constructor of `Select` holds other values, so no two calls are equal.
        let base = if self.passing == Passing::Select && s <= 4 {
            20
        } else {
            10
        };
        let caught = self.passing == Passing::Throwing && s == THROWS;
        let once = match self.after {
            After::Return => field_value(self.fields[0], s, base),
            _ if caught && self.after == After::TwoCons => CAUGHT + self.sum(s, 30),
            _ if caught => CAUGHT,
            After::Compare if self.sum(s, base) == self.sum(PLAIN, 10) => 1000,
            After::Compare => 2000,
            After::TwoCons => self.sum(s, base) + self.sum(s, 30),
            After::OneBranch if s > 4 => self.sum(s, base),
            After::OneBranch => -7,
        };
        if self.in_loop && self.after != After::Return {
            3 * once
        } else {
            once
        }
    }

    /// An exported function `name(s)` and the functions it needs.
    fn funcs(&self, name: &str) -> Vec<FrontendFunc> {
        let returns = self.after == After::Return;
        let ret = if returns { Unknown } else { Scalar };
        let args = [("s", Scalar), ("t", Unknown)];
        let inner = format!("{name}_in");
        let mut out = Vec::new();
        let start = if self.in_loop {
            let step = if returns {
                self.once()
            } else {
                add(var("acc"), self.once())
            };
            out.push(func(
                &inner,
                true,
                &[args[0], args[1], ("k", Scalar), ("acc", ret)],
                ret,
                if_(
                    prim(PrimOp::Eq, vec![var("k"), int(0)]),
                    var("acc"),
                    let_(
                        "next",
                        step,
                        tail_call(
                            &inner,
                            vec![var("s"), var("t"), sub(var("k"), int(1)), var("next")],
                        ),
                    ),
                ),
            ));
            call(&inner, vec![var("s"), var("t"), int(3), int(0)])
        } else {
            out.push(func(&inner, true, &args, ret, self.once()));
            call(&inner, vec![var("s"), var("t")])
        };
        let result = if returns {
            let_("r", start, read_field(self.fields[0], var("r")))
        } else {
            start
        };
        out.push(func(
            name,
            true,
            &[("s", Scalar)],
            Scalar,
            lazy("t", add(call("opaque", vec![var("s")]), int(50)), result),
        ));
        out
    }
}

fn helpers() -> Vec<FrontendFunc> {
    let peek = |n: usize| {
        let names: Vec<String> = (0..n).map(|i| format!("a{i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        func(
            &format!("peek{n}"),
            false,
            &[("p", HeapPtr)],
            Scalar,
            split(var("p"), &refs, int(n as i64)),
        )
    };
    vec![
        func(
            "boxed",
            false,
            &[("n", Scalar)],
            Unknown,
            add(var("n"), int(BIG)),
        ),
        func(
            "cell",
            false,
            &[("n", Scalar)],
            HeapPtr,
            con(1, vec![var("n")]),
        ),
        func(
            "exact_small",
            false,
            &[("n", Scalar)],
            SmallInt,
            exact_from_small(var("n")),
        ),
        func(
            "exact_big",
            false,
            &[("n", Scalar)],
            SmallInt,
            add(exact_2_100(), exact_from_small(var("n"))),
        ),
        func(
            "guard",
            false,
            &[("n", Scalar)],
            Scalar,
            if_(
                prim(PrimOp::Eq, vec![var("n"), int(THROWS)]),
                E::Throw(Box::new(int(0))),
                int(0),
            ),
        ),
        peek(0),
        peek(1),
        peek(2),
        peek(3),
    ]
}

/// The shapes of one part, one exported function each.
fn differential_module(part: usize) -> (FrontendCoreModule, Vec<(String, Shape)>) {
    let cases: Vec<(String, Shape)> = shapes()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % PARTS == part)
        .map(|(i, s)| (format!("case_{i}"), s))
        .collect();
    let mut funcs = helpers();
    funcs.extend(cases.iter().flat_map(|(n, s)| s.funcs(n)));
    (module(funcs), cases)
}

fn check_differential(part: usize) {
    let (module, cases) = differential_module(part);
    for optimize in [false, true] {
        let ssa = counted_ssa(&module, optimize);
        assert_balanced(&ssa, &format!("optimize={optimize}"));
        if optimize {
            let mut ssa = with_local_allocs(ssa);
            let locals = ssa.funcs.iter().flat_map(is_local).filter(|l| *l).count();
            assert!(locals > cases.len() / 4, "only {locals} local constructors");
            assert_balanced(&ssa, "after analyze_local_allocs");
            // ADR 0224 I3.
            elide_immediate_rc(&mut ssa);
            let balance = check_rc_balance_without_immediates(&ssa);
            assert_eq!(balance.errors, Vec::<String>::new());
        }
    }
    let calls: Vec<(String, i64)> = cases
        .iter()
        .flat_map(|(n, _)| [(n.clone(), PLAIN), (n.clone(), THROWS)])
        .collect();
    let mut wrong = Vec::new();
    for optimize in [false, true] {
        let native = observe_native(&module, optimize, &calls, 1000, "adr0174_diff");
        let wasm = observe_wasm(&module, optimize, &calls, 0, "adr0174_diff");
        for (host, seen) in [("native", native), ("wasm", Some(wasm))] {
            let Some(seen) = seen else { continue };
            assert_eq!(seen.len(), calls.len(), "{host} stopped early");
            for (i, (got, (name, arg))) in seen.iter().zip(&calls).enumerate() {
                let shape = &cases[i / 2].1;
                let leaks = got.heap != 0 && !shape.fields.contains(&Kind::Immortal);
                if got.value != shape.expected(*arg) || leaks {
                    wrong.push(format!(
                        "{host} optimize={optimize} {name}({arg}) = {got:?}, expected {}: {shape:?}",
                        shape.expected(*arg)
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong results, first:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(12)].join("\n")
    );
}

/// Checks the balance of `ssa` and shows the first function that fails.
fn assert_balanced(ssa: &SsaProgram, what: &str) -> RcBalance {
    let balance = check_rc_balance(ssa);
    let first = balance.errors.first().map(|e| {
        let name = e.split(':').next().unwrap_or_default();
        format!("{:#?}", ssa_func(ssa, name))
    });
    assert!(
        balance.errors.is_empty(),
        "{what}: {} errors:\n{}\n{}",
        balance.errors.len(),
        balance.errors[..balance.errors.len().min(12)].join("\n"),
        first.unwrap_or_default()
    );
    balance
}

#[test]
fn adr0174_i1_optimized_and_unoptimized_values_agree() {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(PARTS) {
            scope.spawn(|| {
                loop {
                    let part = next.fetch_add(1, Ordering::Relaxed);
                    if part >= PARTS {
                        break;
                    }
                    check_differential(part);
                }
            });
        }
    });
}

// --- single forms ---

/// `p = C2(boxed(s), s)` with `body` in scope. The `Force` hides the constructor from the
/// optimiser of mCore.
fn owned_pair(body: E) -> E {
    let_(
        "p",
        force(let_(
            "b",
            call("boxed", vec![var("s")]),
            con(2, vec![var("b"), var("s")]),
        )),
        body,
    )
}

fn read_pair(name: &str) -> E {
    split(
        var(name),
        &["l", "r"],
        add(read_field(Kind::Boxed, var("l")), var("r")),
    )
}

fn is_local(func: &SsaFunc) -> Vec<bool> {
    insts(func)
        .filter_map(|i| match i {
            SsaInst::AllocCon { is_local, .. } => Some(*is_local),
            _ => None,
        })
        .collect()
}

fn module_with_helpers(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    let mut all = helpers();
    all.extend(funcs);
    module(all)
}

fn scalar_func(name: &str, body: E) -> FrontendFunc {
    func(name, true, &[("s", Scalar)], Scalar, body)
}

/// Runs every exported `name(5)` natively and as wasm, with and without optimisation, and
/// compares the value and the heap after 1000 more calls.
fn check_values(module: &FrontendCoreModule, expected: &[(&str, i64)], tag: &str) {
    let calls: Vec<(String, i64)> = expected
        .iter()
        .map(|(n, _)| ((*n).to_owned(), PLAIN))
        .collect();
    let want: Vec<Observed> = expected
        .iter()
        .map(|&(_, value)| Observed { value, heap: 0 })
        .collect();
    for optimize in [false, true] {
        if let Some(seen) = observe_native(module, optimize, &calls, 1000, tag) {
            assert_eq!(seen, want, "native optimize={optimize} {calls:?}");
        }
        let seen = observe_wasm(module, optimize, &calls, 1000, tag);
        assert_eq!(seen, want, "wasm optimize={optimize} {calls:?}");
    }
}

/// The number of `Dup` and `Drop` of each value read from a constructor.
fn loaded_counts(func: &SsaFunc) -> BTreeMap<usize, (usize, usize)> {
    let mut out: BTreeMap<usize, (usize, usize)> = insts(func)
        .filter_map(|i| match i {
            SsaInst::LoadField { dst, .. } => Some((*dst, (0, 0))),
            _ => None,
        })
        .collect();
    for inst in insts(func) {
        match inst {
            SsaInst::Dup { src } => {
                if let Some(c) = out.get_mut(src) {
                    c.0 += 1;
                }
            }
            SsaInst::Drop { src } => {
                if let Some(c) = out.get_mut(src) {
                    c.1 += 1;
                }
            }
            _ => {}
        }
    }
    out
}

/// `f(v0, v1)` builds `v2 = C2(v1, v0)` and runs `rest`, then ends with `term`. `borrows`
/// and `owns` take one constructor.
fn pair_ssa(rest: Vec<SsaInst>, term: SsaTerm, types: &[ValType]) -> SsaProgram {
    let block = |id, params, insts, term| SsaBlock {
        id,
        params,
        insts,
        term,
    };
    let base = SsaFunc {
        name: "borrows".to_owned(),
        is_pub: false,
        params: vec![0],
        borrowed_params: BTreeSet::from([0]),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![block(
            0,
            vec![],
            vec![SsaInst::LoadTag { dst: 1, src: 0 }],
            SsaTerm::Return { val: 1 },
        )],
        num_vregs: 2,
        vreg_types: vec![HeapPtr, Scalar],
        ret_type: Scalar,
        purity: Purity::TotalPure,
    };
    let owns = SsaFunc {
        name: "owns".to_owned(),
        borrowed_params: BTreeSet::new(),
        ..base.clone()
    };
    let mut body = vec![SsaInst::AllocCon {
        dst: 2,
        tag: 2,
        fields: vec![1, 0],
        is_local: false,
    }];
    body.extend(rest);
    let mut vreg_types = vec![Unknown, Unknown, HeapPtr];
    vreg_types.extend_from_slice(types);
    // Block 1 takes one value and returns it.
    let param = vreg_types.len();
    vreg_types.push(HeapPtr);
    let f = SsaFunc {
        name: "f".to_owned(),
        params: vec![0, 1],
        borrowed_params: BTreeSet::new(),
        blocks: vec![
            block(0, vec![], body, term),
            block(1, vec![param], vec![], SsaTerm::Return { val: param }),
        ],
        num_vregs: vreg_types.len(),
        vreg_types,
        ..base.clone()
    };
    SsaProgram {
        closure_cycles: Default::default(),
        funcs: vec![f, base, owns],
        ..counted_ssa(&module(vec![]), true)
    }
}

#[test]
fn adr0174_i2_aliased_owner_is_not_local() {
    let drop_pair = || SsaInst::Drop { src: 2 };
    let load = |dst, src| SsaInst::LoadField { dst, src, index: 1 };
    let call = |func: &str| SsaInst::Call {
        dst: 3,
        func: func.to_owned(),
        args: vec![2],
    };
    let ret = || SsaTerm::Return { val: 0 };
    let kept = [
        (
            "LoadTag",
            vec![SsaInst::LoadTag { dst: 3, src: 2 }, drop_pair()],
            Scalar,
        ),
        ("LoadField", vec![load(3, 2), drop_pair()], Unknown),
        ("borrowing call", vec![call("borrows"), drop_pair()], Scalar),
    ];
    for (what, rest, ty) in kept {
        let ssa = with_local_allocs(pair_ssa(rest, ret(), &[ty]));
        assert_eq!(is_local(ssa_func(&ssa, "f")), [true], "{what}");
    }
    let alias = |inst| vec![inst, load(4, 3), load(5, 2)];
    let moved: Vec<(&str, Vec<SsaInst>, SsaTerm)> = vec![
        ("owning call", vec![call("owns")], ret()),
        ("unknown callee", vec![call("missing")], ret()),
        (
            "Dup",
            vec![SsaInst::Dup { src: 2 }, drop_pair(), drop_pair()],
            ret(),
        ),
        ("Force", alias(SsaInst::Force { dst: 3, src: 2 }), ret()),
        ("Copy", alias(SsaInst::Copy { dst: 3, src: 2 }), ret()),
        (
            "Select",
            alias(SsaInst::Select {
                dst: 3,
                cond: 0,
                then_val: 2,
                else_val: 2,
            }),
            ret(),
        ),
        (
            "thunk capture",
            vec![SsaInst::AllocThunk {
                dst: 3,
                func: "owns".to_owned(),
                captures: vec![2],
                result_traced: false,
            }],
            ret(),
        ),
        (
            "field of another constructor",
            vec![SsaInst::AllocCon {
                dst: 3,
                tag: 1,
                fields: vec![2],
                is_local: false,
            }],
            ret(),
        ),
        (
            "StoreField target",
            vec![SsaInst::StoreField {
                obj: 2,
                byte_offset: 16,
                val: 0,
            }],
            ret(),
        ),
        (
            "StoreField value",
            vec![SsaInst::StoreField {
                obj: 0,
                byte_offset: 16,
                val: 2,
            }],
            ret(),
        ),
        ("return", vec![], SsaTerm::Return { val: 2 }),
        (
            "block argument",
            vec![],
            SsaTerm::Br {
                target: 1,
                args: vec![2],
            },
        ),
        (
            "tail call",
            vec![],
            SsaTerm::TailCall {
                func: "owns".to_owned(),
                args: vec![2],
            },
        ),
        (
            "tail call of a closure",
            vec![],
            SsaTerm::TailApplyClosure {
                closure: 0,
                args: vec![2],
            },
        ),
    ];
    for (what, rest, term) in moved {
        let ssa = with_local_allocs(pair_ssa(rest, term, &[HeapPtr, Unknown, Unknown]));
        assert!(!is_local(ssa_func(&ssa, "f"))[0], "{what} is an alias");
    }
}

/// Lazy pair, no `Force`, and two-level reads of constructors that are never freed.
fn local_forms() -> FrontendCoreModule {
    let lazy_pair = |forces: usize| {
        let cell = lazy(
            "a",
            add(call("opaque", vec![var("s")]), int(1)),
            con(2, vec![var("a"), var("s")]),
        );
        let_(
            "p",
            (0..forces).fold(cell, |e, _| force(e)),
            split(var("p"), &["l", "r"], add(force(var("l")), var("r"))),
        )
    };
    module_with_helpers(vec![
        scalar_func("lazy_pair", lazy_pair(1)),
        scalar_func("no_force", lazy_pair(0)),
        scalar_func("double_force", lazy_pair(2)),
        scalar_func("boxed_pair", owned_pair(read_pair("p"))),
        scalar_func(
            "no_fields",
            add(call("peek0", vec![con(0, vec![])]), add(var("s"), int(1))),
        ),
        scalar_func(
            "immortal_field",
            let_(
                "p",
                let_cyclic_cell("c", var("s"), con(1, vec![var("c")])),
                split(
                    var("p"),
                    &["x"],
                    split(
                        var("x"),
                        &["h", "t"],
                        split(var("t"), &["h2", "t2"], { add(var("h"), var("h2")) }),
                    ),
                ),
            ),
        ),
    ])
}

#[test]
fn adr0174_i3_loaded_field_counts_are_kept() {
    let before = counted_ssa(&local_forms(), true);
    let after = with_local_allocs(before.clone());
    let mut kept = 0;
    for f in &before.funcs {
        let counts = loaded_counts(f);
        assert_eq!(
            counts,
            loaded_counts(ssa_func(&after, &f.name)),
            "{}",
            f.name
        );
        kept += counts.values().map(|(dups, _)| dups).sum::<usize>();
    }
    assert!(kept > 0, "no loaded value has a Dup");
    for name in ["lazy_pair", "no_force", "immortal_field"] {
        assert!(
            loaded_counts(ssa_func(&after, name))
                .values()
                .any(|&(dups, drops)| dups > 0 && drops > 0),
            "{name}: {:#?}",
            ssa_func(&after, name)
        );
    }
}

#[test]
fn adr0174_i4_unknown_and_borrowed_fields_are_released() {
    let module = module_with_helpers(vec![
        scalar_func("boxed_pair", owned_pair(read_pair("p"))),
        func(
            "borrowed_in",
            true,
            &[("s", Scalar), ("t", Unknown)],
            Scalar,
            let_(
                "p",
                force(let_(
                    "b",
                    call("boxed", vec![var("s")]),
                    con(2, vec![var("t"), var("b")]),
                )),
                split(
                    var("p"),
                    &["l", "r"],
                    add(force(var("l")), read_field(Kind::Boxed, var("r"))),
                ),
            ),
        ),
        scalar_func(
            "borrowed_pair",
            lazy(
                "t",
                add(call("opaque", vec![var("s")]), int(50)),
                call("borrowed_in", vec![var("s"), var("t")]),
            ),
        ),
    ]);
    let ssa = with_local_allocs(counted_ssa(&module, true));
    for name in ["boxed_pair", "borrowed_in"] {
        assert_eq!(is_local(ssa_func(&ssa, name)), [true], "{name}");
    }
    check_values(
        &module,
        &[("boxed_pair", 2 * PLAIN), ("borrowed_pair", 2 * PLAIN + 50)],
        "adr0174_i4",
    );
}

#[test]
fn adr0174_i5_unaliased_constructor_stays_local() {
    let ssa = with_local_allocs(counted_ssa(&local_forms(), true));
    for name in [
        "lazy_pair",
        "no_force",
        "double_force",
        "boxed_pair",
        "no_fields",
    ] {
        let local = is_local(ssa_func(&ssa, name));
        assert_eq!(local, [true], "{name}: {:#?}", ssa_func(&ssa, name));
    }
    check_values(
        &local_forms(),
        &[
            ("lazy_pair", 2 * PLAIN + 1),
            ("no_force", 2 * PLAIN + 1),
            ("double_force", 2 * PLAIN + 1),
            ("boxed_pair", 2 * PLAIN),
            ("no_fields", PLAIN + 1),
        ],
        "adr0174_i5",
    );
}

/// `case force (C1(lazy call)) of C1(a) -> a == 7`, as Haskell lowers `case Just x of Just 7`:
/// the thunk is built inside the forced expression and is only owned by the constructor.
#[test]
fn adr0174_i1_lazy_call_in_a_forced_constructor_is_kept() {
    let matches_seven = |callee: E| {
        let_(
            "p",
            force(lazy("t", force(callee), con(1, vec![var("t")]))),
            split(
                var("p"),
                &["a"],
                if_(
                    prim(PrimOp::Eq, vec![force(var("a")), int(7)]),
                    int(1),
                    int(0),
                ),
            ),
        )
    };
    let count_down = if_(
        prim(PrimOp::Gt, vec![var("n"), int(100)]),
        call("count_down", vec![sub(var("n"), int(1))]),
        var("n"),
    );
    let forms = module(vec![
        func("seven", true, &[], ValType::Unknown, int(7)),
        func(
            "count_down",
            true,
            &[("n", ValType::Unknown)],
            ValType::Unknown,
            count_down,
        ),
        scalar_func("constant", matches_seven(call("seven", vec![]))),
        scalar_func("recursive", matches_seven(call("count_down", vec![int(7)]))),
    ]);
    check_values(
        &forms,
        &[("constant", 1), ("recursive", 1)],
        "adr0174_i1_lazy_call",
    );
}

/// `SmallInt` as borrowed and owned arguments, block parameters, and tail-call arguments.
fn small_int_forms() -> FrontendCoreModule {
    let x = [("n", Scalar), ("x", SmallInt)];
    let done = || prim(PrimOp::Le, vec![var("n"), int(0)]);
    let next = || vec![sub(var("n"), int(1)), add(var("x"), exact(&[1]))];
    let step = |callee: &str| if_(done(), var("x"), tail_call(callee, next()));
    module_with_helpers(vec![
        func("own_loop", false, &x, SmallInt, step("own_loop")),
        func("pub_loop", true, &x, SmallInt, step("pub_loop")),
        func("even", false, &x, SmallInt, step("odd")),
        func("odd", false, &x, SmallInt, step("even")),
        func("to_pub", false, &x, SmallInt, step("pub_loop")),
        func("to_private", true, &x, SmallInt, step("own_loop")),
        func(
            "borrow_compare",
            false,
            &[("x", SmallInt), ("y", SmallInt)],
            Scalar,
            prim(PrimOp::Lt, vec![var("x"), var("y")]),
        ),
        func(
            "joined",
            true,
            &x,
            SmallInt,
            let_(
                "y",
                if_(
                    done(),
                    add(var("x"), exact(&[1])),
                    add(var("x"), exact(&[2])),
                ),
                if_(
                    call("borrow_compare", vec![var("x"), var("y")]),
                    add(var("y"), var("x")),
                    var("y"),
                ),
            ),
        ),
        func(
            "body",
            false,
            &[("k", Unknown), ("x", SmallInt)],
            SmallInt,
            add(var("x"), exact(&[3])),
        ),
        func(
            "to_closure_body",
            true,
            &[("k", Unknown), ("x", SmallInt)],
            SmallInt,
            tail_call("body", vec![var("k"), add(var("x"), exact(&[1]))]),
        ),
        func(
            "apply",
            true,
            &[("f", HeapPtr), ("x", SmallInt)],
            SmallInt,
            E::CallClosure {
                closure: Box::new(var("f")),
                args: vec![add(var("x"), exact(&[1]))],
                is_tail: true,
            },
        ),
        func(
            "make_and_apply",
            true,
            &x,
            SmallInt,
            let_(
                "f",
                E::Closure {
                    func: "body".to_owned(),
                    captures: vec![var("n")],
                },
                call("apply", vec![var("f"), var("x")]),
            ),
        ),
    ])
}

/// The matrix is checked in `check_differential`, next to its values.
/// `MIMOID_RC_CHECK_MCOR` names further `mcore-ir` files, such as the peg-hs parser.
#[test]
fn adr0174_i4_rc_operations_balance_on_every_path() {
    let mut modules = vec![
        ("SmallInt forms".to_owned(), small_int_forms()),
        ("local forms".to_owned(), local_forms()),
    ];
    if let Some(files) = std::env::var_os("MIMOID_RC_CHECK_MCOR") {
        for path in std::env::split_paths(&files) {
            let bytes = std::fs::read(&path).expect("read mcore-ir");
            let module = parse_frontend_core_binary(&bytes).expect("decode mcore-ir");
            modules.push((path.display().to_string(), module));
        }
    }
    for (what, module) in &modules {
        for optimize in [false, true] {
            let ssa = counted_ssa(module, optimize);
            let known = assert_balanced(&ssa, &format!("{what}, optimize={optimize}")).known_leaks;
            if what == "SmallInt forms" {
                assert!(known > 0, "the closure tail call leaves its argument");
            }
            if optimize {
                let after = assert_balanced(
                    &with_local_allocs(ssa),
                    &format!("{what}, after analyze_local_allocs"),
                );
                assert_eq!(after.known_leaks, known, "{what}");
            }
        }
    }
}

#[test]
fn adr0174_i4_checker_reports_unbalanced_operations() {
    let errors = |rest: Vec<SsaInst>| {
        let mut insts = vec![SsaInst::LoadTag { dst: 3, src: 2 }];
        insts.extend(rest);
        let ssa = pair_ssa(insts, SsaTerm::Return { val: 3 }, &[Scalar, Unknown]);
        let mut errors = check_rc_balance(&ssa).errors;
        errors.retain(|e| e.starts_with("f:"));
        errors
    };
    let drop = |src| SsaInst::Drop { src };
    let load = SsaInst::LoadField {
        dst: 4,
        src: 2,
        index: 0,
    };
    assert_eq!(errors(vec![drop(2)]), Vec::<String>::new());
    let cases = [
        (vec![], "leaves 1 reference(s) of v2"),
        (vec![drop(2), drop(2)], "releases v2 without owning it"),
        (vec![drop(2), load.clone()], "uses v2 after it was released"),
        (
            vec![load, drop(4), drop(2)],
            "releases v4 without owning it",
        ),
    ];
    for (rest, want) in cases {
        let seen = errors(rest.clone());
        assert!(seen.iter().any(|e| e.contains(want)), "{rest:?}: {seen:?}");
    }
}

/// Continuation-passing loops. The continuation receives an exact integer.
fn continuation_forms() -> FrontendCoreModule {
    let done = |n: &str| prim(PrimOp::Le, vec![var(n), int(0)]);
    let apply = |k: &str, args| E::CallClosure {
        closure: Box::new(var(k)),
        args,
        is_tail: true,
    };
    let closure = |func: &str, captures| E::Closure {
        func: func.to_owned(),
        captures,
    };
    module(vec![
        func("same", false, &[("r", SmallInt)], SmallInt, var("r")),
        func(
            "plus",
            false,
            &[("k", HeapPtr), ("n", SmallInt), ("r", SmallInt)],
            SmallInt,
            apply("k", vec![add(var("r"), var("n"))]),
        ),
        func(
            "sumk",
            false,
            &[("n", SmallInt), ("z", SmallInt), ("k", HeapPtr)],
            SmallInt,
            if_(
                prim(PrimOp::Le, vec![var("n"), exact(&[0])]),
                apply("k", vec![var("z")]),
                tail_call(
                    "sumk",
                    vec![
                        sub(var("n"), exact(&[1])),
                        var("z"),
                        closure("plus", vec![var("k"), var("n")]),
                    ],
                ),
            ),
        ),
        func(
            "succ",
            false,
            &[("k", HeapPtr), ("r", SmallInt)],
            SmallInt,
            apply("k", vec![add(var("r"), exact(&[1]))]),
        ),
        func(
            "cells",
            false,
            &[("n", Scalar), ("xs", HeapPtr)],
            HeapPtr,
            if_(
                done("n"),
                var("xs"),
                tail_call(
                    "cells",
                    vec![sub(var("n"), int(1)), con(2, vec![var("n"), var("xs")])],
                ),
            ),
        ),
        func(
            "lenk",
            false,
            &[("xs", HeapPtr), ("k", HeapPtr)],
            SmallInt,
            E::Case {
                scrutinee: Box::new(var("xs")),
                alts: vec![
                    FrontendAlt {
                        tag: 0,
                        ctor_name: "C0".to_owned(),
                        bindings: vec![],
                        body: apply("k", vec![exact(&[0])]),
                    },
                    FrontendAlt {
                        tag: 2,
                        ctor_name: "C2".to_owned(),
                        bindings: vec!["h".to_owned(), "t".to_owned()],
                        body: tail_call("lenk", vec![var("t"), closure("succ", vec![var("k")])]),
                    },
                ],
                default: None,
            },
        ),
        scalar_func(
            "sum_deep",
            exact_to_small(call(
                "sumk",
                vec![
                    exact_from_small(var("s")),
                    exact(&[0]),
                    closure("same", vec![]),
                ],
            )),
        ),
        scalar_func(
            "list_deep",
            exact_to_small(call(
                "lenk",
                vec![
                    call("cells", vec![var("s"), con(0, vec![])]),
                    closure("same", vec![]),
                ],
            )),
        ),
        scalar_func(
            "sum_deep_big",
            exact_to_small(sub(
                call(
                    "sumk",
                    vec![
                        exact_from_small(var("s")),
                        exact_2_100(),
                        closure("same", vec![]),
                    ],
                ),
                exact_2_100(),
            )),
        ),
    ])
}

#[test]
fn adr0174_i7_deep_continuations_keep_tail_calls() {
    let mut module = continuation_forms();
    let big_box = add(exact_2_100(), exact_from_small(var("n")));
    module
        .funcs
        .push(func("big_box", true, &[("n", Scalar)], SmallInt, big_box));
    let depth: i64 = 1_000_000;
    let sum = depth * (depth + 1) / 2;
    let calls = ["sum_deep", "list_deep", "sum_deep_big", "big_box"].map(|n| (n.to_owned(), depth));
    for optimize in [false, true] {
        let native = observe_native(&module, optimize, &calls, 0, "adr0174_i7");
        let wasm = observe_wasm(&module, optimize, &calls, 0, "adr0174_i7");
        for (host, seen) in [("native", native), ("wasm", Some(wasm))] {
            let Some(seen) = seen else { continue };
            let what = format!("{host} optimize={optimize} {seen:?}");
            assert_eq!(
                seen[0],
                Observed {
                    value: sum,
                    heap: 0
                },
                "{what}"
            );
            assert_eq!(
                seen[1],
                Observed {
                    value: depth,
                    heap: 0
                },
                "{what}"
            );
            assert_eq!(seen[2].value, sum, "{what}");
            // One integer per tail call of a closure; two before root ADR 0174. `big_box` leaves
            // one integer, whose size depends on the allocator and on root ADR 0185.
            let one = seen[3].heap;
            assert!((32..=64).contains(&one), "{what}");
            assert!(seen[2].heap <= one * (depth + 1), "{what}");
        }
    }
}

#[test]
fn adr0174_i8_c_callers_keep_small_int_arguments() {
    let x = [("x", SmallInt)];
    let loop_params = [("n", Scalar), ("x", SmallInt)];
    let module = module(vec![
        func("inc2", true, &x, SmallInt, add(var("x"), exact(&[2]))),
        func("ident", true, &x, SmallInt, var("x")),
        func(
            "inc3",
            true,
            &x,
            SmallInt,
            tail_call("inc2", vec![add(var("x"), exact(&[1]))]),
        ),
        func(
            "count",
            true,
            &loop_params,
            SmallInt,
            if_(
                prim(PrimOp::Le, vec![var("n"), int(0)]),
                var("x"),
                tail_call(
                    "count",
                    vec![sub(var("n"), int(1)), add(var("x"), exact(&[1]))],
                ),
            ),
        ),
        func(
            "count1",
            true,
            &x,
            SmallInt,
            tail_call("count", vec![int(20), var("x")]),
        ),
    ]);
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
int64_t inc2(int64_t), ident(int64_t), inc3(int64_t), count1(int64_t);
int64_t __mimoid_heap_in_use(void);
void __mimoid_drop(int64_t);
int main(void) {
  int64_t (*fs[])(int64_t) = {inc2, ident, inc3, count1};
  for (int i = 0; i < 4; i++) {
    int64_t b = inc2((int64_t)(((uint64_t)INT64_MAX >> 1) * 2 + 1)); /* 2^62 + 1 */
    int64_t before = __mimoid_heap_in_use();
    int64_t passed = inc2(b); /* as large as the value `inc3` passes on */
    int64_t box = __mimoid_heap_in_use() - before;
    __mimoid_drop(passed);
    for (int k = 0; k < 1000; k++) __mimoid_drop(fs[i](b));
    int64_t left = __mimoid_heap_in_use() - before;
    printf("%d rc=%u boxes=%lld rest=%lld\n", i, *(uint32_t *)b, (long long)(left / box),
           (long long)(left % box));
    __mimoid_drop(b);
  }
  return 0;
}
"#;
    for optimize in [false, true] {
        let Some(out) = run_with_c(&module, optimize, c_src, "adr0174_i8") else {
            return;
        };
        // `inc3` leaves the value it passes on (exception of I6): one per call, as before.
        assert_eq!(
            out,
            "0 rc=1 boxes=0 rest=0\n1 rc=1 boxes=0 rest=0\n\
             2 rc=1 boxes=1000 rest=0\n3 rc=1 boxes=0 rest=0\n",
            "optimize={optimize}"
        );
    }
}

const STEPS: u64 = 1500;

/// `n + 1 + 2 + ... + STEPS` in one function.
fn many_additions() -> FrontendCoreModule {
    let name = |i: u64| format!("b{i}");
    let sum = (1..=STEPS)
        .rev()
        .fold(exact_to_small(var(&name(STEPS))), |body, i| {
            let_(&name(i), add(var(&name(i - 1)), exact(&[i])), body)
        });
    module(vec![func(
        "sum",
        true,
        &[("n", Scalar)],
        Scalar,
        let_("b0", exact_from_small(var("n")), sum),
    )])
}

/// Prints `sum(5)` and the largest resident memory of node in MiB. On Linux, `maxRSS` starts at
/// the size of the process that ran node, which is this test with the compiler in it.
const SUM_AND_PEAK: &str = "
const v = ex.sum(5n);
let kib = process.resourceUsage().maxRSS;
if (process.platform === 'linux') {
  kib = Number(/VmHWM:\\s*(\\d+) kB/.exec(fs.readFileSync('/proc/self/status', 'utf8'))[1]);
}
console.log(`${v} ${kib >> 10}`);
";

/// A function with many counted integers must not make V8 take gigabytes: a branch for each
/// `Drop` costs memory for every local of the function.
#[test]
fn adr0174_a2_large_wasm_function_compiles_in_little_memory() {
    let module = many_additions();
    let out = run_with_js(&module, true, SUM_AND_PEAK, "adr0174_large");
    let (value, mib) = out.trim().split_once(' ').expect("two numbers");
    assert_eq!(value, (5 + STEPS * (STEPS + 1) / 2).to_string());
    let mib: u64 = mib.parse().expect("MiB");
    println!("node used {mib} MiB");
    assert!(mib < 200, "node used {mib} MiB");
}

/// The optimizing compiler of V8 needs gigabytes for thousands of branches to one loop, and
/// Node 24 stopped after the function had returned (root ADR 0228).
#[test]
fn adr0174_a2_large_wasm_function_optimizes_in_little_memory() {
    let flags = ["--no-liftoff", "--no-wasm-tier-up"];
    let out = run_with_js_flags(
        &many_additions(),
        true,
        &flags,
        SUM_AND_PEAK,
        "adr0174_optimized",
    );
    let (value, mib) = out.trim().split_once(' ').expect("two numbers");
    assert_eq!(value, (5 + STEPS * (STEPS + 1) / 2).to_string());
    let mib: u64 = mib.parse().expect("MiB");
    println!("node used {mib} MiB");
    assert!(mib < 400, "node used {mib} MiB");
}

/// A binary tree with a number in each leaf.
#[derive(Debug, Clone)]
enum Tree {
    Leaf,
    Node(Box<Tree>, Box<Tree>),
}

/// Every shape with `leaves` leaves.
fn trees(leaves: usize) -> Vec<Tree> {
    if leaves == 1 {
        return vec![Tree::Leaf];
    }
    let mut out = Vec::new();
    for left in 1..leaves {
        for l in trees(left) {
            for r in trees(leaves - left) {
                out.push(Tree::Node(Box::new(l.clone()), Box::new(r)));
            }
        }
    }
    out
}

impl Tree {
    /// The tree whose leaves are `s + 1`, `s + 2`, and so on from the left.
    fn build(&self, next: &mut i64) -> E {
        match self {
            Tree::Leaf => {
                *next += 1;
                con(1, vec![add(var("s"), int(*next))])
            }
            Tree::Node(l, r) => {
                let l = l.build(next);
                con(2, vec![l, r.build(next)])
            }
        }
    }

    /// Takes `scrutinee` apart to its leaves, whose names are added to `leaves`, then `body`.
    fn take(&self, scrutinee: E, leaves: &mut Vec<String>, body: Next<'_>) -> E {
        let n = leaves.len();
        match self {
            Tree::Leaf => {
                let x = format!("x{n}");
                leaves.push(x.clone());
                split(force(scrutinee), &[&x], body(leaves))
            }
            Tree::Node(l, r) => {
                let (a, b) = (format!("l{n}_{self:p}"), format!("r{n}_{self:p}"));
                let rest = l.take(var(&a), leaves, &mut |leaves| r.take(var(&b), leaves, body));
                split(force(scrutinee), &[&a, &b], rest)
            }
        }
    }
}

type Next<'a> = &'a mut dyn FnMut(&mut Vec<String>) -> E;

/// The leaves as the digits of a number in base 100, the leftmost first.
fn digits(leaves: &[String]) -> E {
    leaves.iter().fold(int(0), |acc, x| {
        add(prim(PrimOp::Mul, vec![acc, int(100)]), force(var(x)))
    })
}

fn assert_values(m: &FrontendCoreModule, calls: &[(String, i64)], expected: &[i64], tag: &str) {
    for optimize in [false, true] {
        let values = |found: Vec<Observed>| found.into_iter().map(|o| o.value).collect::<Vec<_>>();
        let wasm = values(observe_wasm(m, optimize, calls, 2, tag));
        assert_eq!(
            wasm, expected,
            "{tag} on wasm, optimize={optimize}: {calls:?}"
        );
        if let Some(native) = observe_native(m, optimize, calls, 2, tag) {
            let native = values(native);
            assert_eq!(
                native, expected,
                "{tag} on native, optimize={optimize}: {calls:?}"
            );
        }
    }
}

/// A leaf stays intact while a node outside the stack refers to it. The left tree of three
/// leaves is the pattern `P (P (M a) (M b)) (M c)`, which gave `c` for `a`.
#[test]
fn adr0174_i1_nested_constructors_keep_their_fields() {
    let mut funcs = Vec::new();
    let mut calls = Vec::new();
    let mut expected = Vec::new();
    for leaves in 2..=5 {
        for (i, tree) in trees(leaves).iter().enumerate() {
            let name = format!("t{leaves}_{i}");
            let read = format!("read_{name}");
            let body = tree.take(var("x"), &mut Vec::new(), &mut |xs| digits(xs));
            funcs.push(func(&read, false, &[("x", Unknown)], Scalar, body));
            let built = tree.build(&mut 0);
            let body = call(&read, vec![built]);
            funcs.push(func(&name, true, &[("s", Scalar)], Scalar, body));
            calls.push((name, 10));
            expected.push((1..=leaves as i64).fold(0, |acc, k| acc * 100 + 10 + k));
        }
    }
    assert_eq!(calls.len(), 1 + 2 + 5 + 14);
    assert_values(&module(funcs), &calls, &expected, "nested");
}

/// The same for a thunk that refers to the constructor, and for one of an earlier turn of a loop.
#[test]
fn adr0174_i1_constructors_live_as_long_as_their_users() {
    // Numbers known at compile time are not counted, so the cells can be on the stack.
    let leaf = |n: i64| con(1, vec![int(n)]);
    let read = |x: &str| call("read", vec![var(x)]);
    let thunk = let_(
        "a",
        leaf(1),
        lazy(
            "t",
            add(read("a"), int(1000)),
            let_(
                "b",
                leaf(2),
                let_(
                    "c",
                    leaf(3),
                    let_(
                        "bc",
                        add(prim(PrimOp::Mul, vec![read("b"), int(100)]), read("c")),
                        add(
                            prim(PrimOp::Mul, vec![force(var("t")), int(10_000)]),
                            var("bc"),
                        ),
                    ),
                ),
            ),
        ),
    );
    let turn = let_(
        "b",
        leaf(7),
        let_(
            "v",
            add(read("b"), read("p")),
            tail_call(
                "go",
                vec![
                    leaf(9),
                    sub(var("n"), int(1)),
                    add(prim(PrimOp::Mul, vec![var("acc"), int(3)]), var("v")),
                ],
            ),
        ),
    );
    let go = if_(
        prim(PrimOp::Eq, vec![var("n"), int(0)]),
        add(var("acc"), read("p")),
        turn,
    );
    let m = module(vec![
        func(
            "read",
            false,
            &[("x", Unknown)],
            Scalar,
            split(force(var("x")), &["f"], force(var("f"))),
        ),
        func("thunk", true, &[("s", Scalar)], Scalar, thunk),
        func(
            "go",
            false,
            &[("p", Unknown), ("n", Scalar), ("acc", Scalar)],
            Scalar,
            go,
        ),
        func(
            "turns",
            true,
            &[("s", Scalar)],
            Scalar,
            call("go", vec![leaf(50), var("s"), int(0)]),
        ),
    ]);
    let mut acc = 0;
    let mut p = 50;
    for _ in 0..6 {
        acc = acc * 3 + 7 + p;
        p = 9;
    }
    let calls = [("thunk".to_owned(), 10), ("turns".to_owned(), 6)];
    assert_values(&m, &calls, &[10_010_203, acc + p], "users");
}
