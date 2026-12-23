//! Root ADR 0237: a loop made of direct tail calls and tail calls of closures runs in constant
//! stack, whatever the closures carry and whatever the functions return.

mod rc_support;

use mimoid::PrimOp::{self, Eq, FEq};
use mimoid::ValType::{Float64, HeapPtr, Scalar, Unknown};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc};
use mimoid::mssa::{SsaInst, check_rc_balance};
use mimoid::{ConcurrencyMode, TailCallMode, ValType};
use rc_support::*;

const LONG: i64 = 200_000;
const WIDE: i64 = 1 << 62;

fn closure(func: &str, captures: Vec<E>) -> E {
    FrontendExpr::Closure {
        func: func.into(),
        captures,
    }
}

fn apply(closure: E, args: Vec<E>, is_tail: bool) -> E {
    FrontendExpr::CallClosure {
        closure: Box::new(closure),
        args,
        is_tail,
    }
}

fn is(value: E, expected: E, op: PrimOp) -> E {
    if_(prim(op, vec![value, expected]), int(1), int(0))
}

fn zero(name: &str) -> E {
    prim(Eq, vec![var(name), int(0)])
}

fn dec(name: &str) -> E {
    sub(var(name), int(1))
}

fn go(body: E) -> FrontendFunc {
    func("go", true, &[("n", Scalar)], Scalar, body)
}

/// Runs `go` with each argument, with and without optimization, natively and in WebAssembly, in
/// every tail-call and concurrency mode.
fn check(what: &str, funcs: Vec<FrontendFunc>, calls: &[(i64, i64)]) {
    let module = module(funcs);
    let args: Vec<(String, i64)> = calls.iter().map(|(n, _)| ("go".into(), *n)).collect();
    let want: Vec<Observed> = calls
        .iter()
        .map(|&(_, value)| Observed { value, heap: 0 })
        .collect();
    for (tail, threads) in [
        (TailCallMode::ReturnCall, ConcurrencyMode::SingleThread),
        (TailCallMode::PlainCall, ConcurrencyMode::SingleThread),
        (TailCallMode::ReturnCall, ConcurrencyMode::MultiThread),
    ] {
        for optimize in [false, true] {
            let at = format!("{what}, {tail:?}, {threads:?}, optimize {optimize}");
            with_modes(tail, threads, || {
                let wasm = observe_wasm(&module, optimize, &args, 2, "adr0237");
                assert_eq!(wasm, want, "{at}, wasm");
                if let Some(native) = observe_native(&module, optimize, &args, 2, "adr0237") {
                    assert_eq!(native, want, "{at}, native");
                }
            });
        }
    }
}

/// `count acc n = maybe acc (\m -> count (acc + 1) m) (prev n)`, where every function on the loop
/// returns `ret` and `maybe` returns `base` at the end.
fn count(ret: ValType, base: E) -> Vec<FrontendFunc> {
    let alt = |tag: u32, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: format!("C{tag}"),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    vec![
        func(
            "maybe",
            false,
            &[("z", Unknown), ("k", HeapPtr), ("o", HeapPtr)],
            ret,
            FrontendExpr::Case {
                scrutinee: Box::new(var("o")),
                alts: vec![
                    alt(0, &[], base),
                    alt(1, &["x"], apply(var("k"), vec![var("x")], true)),
                ],
                default: None,
            },
        ),
        func(
            "next",
            false,
            &[("acc", Unknown), ("m", Unknown)],
            ret,
            tail_call("count", vec![add(var("acc"), int(1)), var("m")]),
        ),
        func(
            "count",
            false,
            &[("acc", Unknown), ("n", Unknown)],
            ret,
            tail_call(
                "maybe",
                vec![
                    var("acc"),
                    closure("next", vec![var("acc")]),
                    call("prev", vec![var("n")]),
                ],
            ),
        ),
        func(
            "prev",
            false,
            &[("n", Unknown)],
            HeapPtr,
            if_(zero("n"), con(0, vec![]), con(1, vec![dec("n")])),
        ),
    ]
}

fn run_count() -> E {
    call("count", vec![int(0), var("n")])
}

#[test]
fn adr0237_i1_i3_loop_through_a_closure_uses_constant_stack() {
    let mut funcs = count(Unknown, var("z"));
    funcs.push(go(run_count()));
    check("count", funcs, &[(0, 0), (3, 3), (LONG, LONG)]);
}

#[test]
fn adr0237_i1_i2_raw_results_are_kept() {
    let mut float = count(Float64, FrontendExpr::FloatLit(1.5));
    float.push(go(is(run_count(), FrontendExpr::FloatLit(1.5), FEq)));
    check("Float64", float, &[(3, 1), (LONG, 1)]);
    let mut wide = count(Scalar, int(WIDE));
    wide.push(go(is(run_count(), int(WIDE), Eq)));
    check("full width Scalar", wide, &[(3, 1), (LONG, 1)]);
}

#[test]
fn adr0237_i3_exception_leaves_nothing_behind() {
    let mut funcs = count(Unknown, FrontendExpr::Throw(Box::new(int(7))));
    funcs.push(go(FrontendExpr::TryCatch {
        body: Box::new(run_count()),
        catch_var: "e".to_owned(),
        handler: Box::new(var("e")),
    }));
    check("throw", funcs, &[(0, 7), (3, 7), (LONG, 7)]);
}

#[test]
fn adr0237_i3_tail_call_into_the_loop_releases_its_arguments() {
    // `enter` is outside the loop and hands over values it owns.
    let mut funcs = count(Unknown, var("z"));
    funcs.push(func(
        "enter",
        false,
        &[("n", Unknown)],
        Unknown,
        tail_call("count", vec![call("opaque", vec![int(WIDE)]), var("n")]),
    ));
    funcs.push(func(
        "direct",
        false,
        &[("n", Unknown)],
        Unknown,
        tail_call(
            "maybe",
            vec![
                call("opaque", vec![int(WIDE)]),
                closure("next", vec![call("opaque", vec![int(WIDE)])]),
                call("prev", vec![var("n")]),
            ],
        ),
    ));
    funcs.push(go(is(
        call("enter", vec![var("n")]),
        call("direct", vec![var("n")]),
        Eq,
    )));
    check("enter", funcs, &[(0, 1), (3, 1)]);
}

#[test]
fn adr0237_i1_closure_passed_to_itself() {
    let body = if_(
        zero("n"),
        add(var("acc"), var("c")),
        apply(
            var("self"),
            vec![var("self"), dec("n"), add(var("acc"), int(1))],
            true,
        ),
    );
    let funcs = vec![
        func(
            "body",
            false,
            &[
                ("c", Unknown),
                ("self", HeapPtr),
                ("n", Scalar),
                ("acc", Scalar),
            ],
            Unknown,
            body,
        ),
        func(
            "start",
            false,
            &[("f", HeapPtr), ("n", Scalar)],
            Unknown,
            apply(var("f"), vec![var("f"), var("n"), int(0)], false),
        ),
        go(call(
            "start",
            vec![
                closure("body", vec![call("opaque", vec![int(0)])]),
                var("n"),
            ],
        )),
    ];
    check("self", funcs, &[(3, 3), (LONG, LONG)]);
}

#[test]
fn adr0237_i1_closure_with_two_arguments_and_no_captures() {
    let funcs = vec![
        func(
            "step",
            false,
            &[("k", HeapPtr), ("n", Scalar), ("acc", Scalar)],
            Unknown,
            apply(var("k"), vec![dec("n"), add(var("acc"), int(1))], true),
        ),
        func(
            "walk",
            false,
            &[("n", Scalar), ("acc", Scalar)],
            Unknown,
            if_(
                zero("n"),
                call("opaque", vec![var("acc")]),
                tail_call("step", vec![closure("walk", vec![]), var("n"), var("acc")]),
            ),
        ),
        go(call("walk", vec![var("n"), int(0)])),
    ];
    check("two arguments", funcs, &[(3, 3), (LONG, LONG)]);
}

#[test]
fn adr0237_i1_chain_of_continuations() {
    // f n k = if n == 0 then k 0 else f (n - 1) (\r -> k (r + 1))
    let funcs = vec![
        func(
            "add1",
            false,
            &[("k", HeapPtr), ("r", Unknown)],
            Unknown,
            apply(var("k"), vec![add(var("r"), int(1))], true),
        ),
        func(
            "f",
            false,
            &[("n", Unknown), ("k", HeapPtr)],
            Unknown,
            if_(
                zero("n"),
                apply(var("k"), vec![int(0)], true),
                tail_call("f", vec![dec("n"), closure("add1", vec![var("k")])]),
            ),
        ),
        go(call("f", vec![var("n"), closure("opaque", vec![])])),
    ];
    check("continuations", funcs, &[(3, 3), (LONG, LONG)]);
}

#[test]
fn adr0237_i4_calls_outside_the_loop_stay_direct() {
    // `once` calls `maybe` with a closure that never comes back.
    let mut funcs = count(Unknown, var("z"));
    funcs.push(func(
        "add1",
        false,
        &[("c", Unknown), ("x", Unknown)],
        Unknown,
        add(var("x"), var("c")),
    ));
    funcs.push(func(
        "once",
        false,
        &[("n", Unknown)],
        Unknown,
        call(
            "maybe",
            vec![
                int(0),
                closure("add1", vec![var("n")]),
                call("prev", vec![var("n")]),
            ],
        ),
    ));
    funcs.push(go(add(call("once", vec![var("n")]), run_count())));
    let program = counted_ssa(&module(funcs), false);
    let calls: Vec<&str> = insts(ssa_func(&program, "once"))
        .filter_map(|i| match i {
            SsaInst::Call { func, .. } | SsaInst::MakeClosure { func, .. } => Some(func.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, ["__wrap_add1", "prev", "maybe"]);
    let looped: Vec<&str> = program
        .funcs
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.contains("__cyc"))
        .collect();
    assert_eq!(
        looped,
        ["maybe__cyc", "next__cycl", "count__cyc", "next__cycl_entry"]
    );
    let balance = check_rc_balance(&program);
    assert!(balance.errors.is_empty(), "{:?}", balance.errors);
}

#[test]
fn adr0237_i2_recursion_through_a_known_closure_still_works() {
    let funcs = vec![
        func(
            "f",
            false,
            &[("n", Unknown)],
            Unknown,
            if_(
                zero("n"),
                int(0),
                add(apply(closure("f", vec![]), vec![dec("n")], false), int(1)),
            ),
        ),
        go(call("f", vec![var("n")])),
    ];
    check("known closure", funcs, &[(3, 3), (2000, 2000)]);
}

/// A function of the user may have any name, also one that a pass would choose for its own.
#[test]
fn adr0237_i5_names_of_user_functions_mean_nothing() {
    for name in [
        "user__cyc",
        "user__cycl",
        "count__cyc",
        "next__cycl",
        "next__cycl_entry",
        "maybe__cyc__tramp_step",
        "__tramp_loop_1",
        "__tramp_loop_step_1",
    ] {
        // name c x = if x == 0 then c else name c (x - 1) + 1
        let again = call(name, vec![var("c"), dec("x")]);
        let user = func(
            name,
            false,
            &[("c", Unknown), ("x", Unknown)],
            Unknown,
            if_(zero("x"), var("c"), add(again, int(1))),
        );
        let used = call(name, vec![int(100), int(3)]);
        let mut funcs = count(Unknown, var("z"));
        funcs.push(user.clone());
        funcs.push(go(add(used.clone(), run_count())));
        check(name, funcs, &[(3, 106)]);
        check(name, vec![user, go(add(used, var("n")))], &[(3, 106)]);
    }
}

#[test]
fn adr0237_i6_more_arguments_than_registers() {
    // `count` and `next` also carry ten cells, so no native tail call can pass them.
    let extra: Vec<String> = (0..10).map(|i| format!("p{i}")).collect();
    let params = || extra.iter().map(|p| (p.as_str(), Unknown));
    let values = || extra.iter().map(|p| var(p));
    let mut funcs = count(Unknown, var("z"));
    let next_params: Vec<_> = params().chain([("acc", Unknown), ("m", Unknown)]).collect();
    let count_args = [add(var("acc"), int(1)), var("m")];
    funcs[1] = func(
        "next",
        false,
        &next_params,
        Unknown,
        tail_call("count", count_args.into_iter().chain(values()).collect()),
    );
    let count_params: Vec<_> = [("acc", Unknown), ("n", Unknown)]
        .into_iter()
        .chain(params())
        .collect();
    let next = closure("next", values().chain([var("acc")]).collect());
    funcs[2] = func(
        "count",
        false,
        &count_params,
        Unknown,
        tail_call(
            "maybe",
            vec![var("acc"), next, call("prev", vec![var("n")])],
        ),
    );
    let cells = (0..10).map(|i| con(1, vec![int(i)]));
    funcs.push(go(call(
        "count",
        [int(0), var("n")].into_iter().chain(cells).collect(),
    )));
    check("many arguments", funcs, &[(0, 0), (3, 3), (LONG, LONG)]);
}

/// So many closures reach the call in `maybe` that the analysis stops telling them apart.
#[test]
fn adr0237_i1_many_closures_reach_one_call() {
    let name = |i: i64| format!("next{i}");
    let mut funcs = count(Unknown, var("z"));
    let next = funcs[1].clone();
    let mut pick = closure("next", vec![var("acc")]);
    for i in 0..100 {
        funcs.push(FrontendFunc {
            name: name(i),
            ..next.clone()
        });
        pick = if_(
            prim(Eq, vec![var("n"), int(i)]),
            closure(&name(i), vec![var("acc")]),
            pick,
        );
    }
    funcs[2].body = tail_call(
        "maybe",
        vec![var("acc"), pick, call("prev", vec![var("n")])],
    );
    funcs.push(go(run_count()));
    check("many closures", funcs, &[(3, 3), (LONG, LONG)]);
}
