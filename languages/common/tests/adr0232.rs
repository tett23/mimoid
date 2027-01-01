//! ADR 0232: an operation that the argument of a host call performs reaches its handler.

use mimoid::frontend_ir::{FrontendExpr, FrontendHandler, HandlerKind, PrimOp};
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_lang_common::ir::{
    CtorRegistry, app, call_closure, closure, handle_expr, int, let_in, make_mimoid_entry,
    make_module, perform, prim, resume_expr, rt_putstr, simple_fn, str_lit, var,
};

fn add(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    prim(PrimOp::Add, vec![a, b])
}

/// Write the number `n`, a separator, and go on with `rest`.
fn write(n: FrontendExpr, rest: FrontendExpr) -> FrontendExpr {
    let text = prim(PrimOp::IntToStr, vec![n]);
    let line = prim(PrimOp::Append, vec![text, str_lit("\n")]);
    let_in("_written", rt_putstr(line), rest)
}

#[test]
fn adr0232_i1_operations_in_host_call_arguments_reach_their_handler() {
    let ask = |n| perform(None, "ask", vec![n]);
    let ten_times = || resume_expr(prim(PrimOp::Mul, vec![var("n"), int(10)]));
    let clauses = [
        (HandlerKind::TailResumptive, ten_times(), Some(100)),
        (
            HandlerKind::GeneralCont,
            add(ten_times(), int(1)),
            Some(102),
        ),
        (HandlerKind::Abortive, add(var("n"), int(5)), None),
    ];
    // `asks y = y + ask y`. The argument performs `ask`, or calls `asks` by its name, as a closure,
    // or as a closure in a parameter. `body` calls `asks` once more after the host call, so that
    // each program runs it in the handler.
    let arguments = [
        (ask(int(1)), 10),
        (app("asks", vec![int(1)]), 11),
        (call_closure(closure("asks", vec![]), vec![int(1)]), 11),
        (call_closure(var("f"), vec![int(1)]), 11),
    ];
    for (kind, clause, end) in &clauses {
        for (argument, written) in &arguments {
            let handler = FrontendHandler {
                op: "ask".to_owned(),
                effect_match: None,
                params: vec!["n".to_owned()],
                kind: *kind,
                body: clause.clone(),
            };
            let run = handle_expr(app("body", vec![var("f")]), vec![handler], None);
            let funcs = vec![
                simple_fn(
                    "asks",
                    false,
                    vec!["y".to_owned()],
                    add(var("y"), ask(var("y"))),
                ),
                simple_fn(
                    "body",
                    false,
                    vec!["f".to_owned()],
                    write(argument.clone(), add(app("asks", vec![int(0)]), int(100))),
                ),
                simple_fn("run", false, vec!["f".to_owned()], write(run, int(0))),
                simple_fn(
                    "start",
                    false,
                    vec![],
                    app("run", vec![closure("asks", vec![])]),
                ),
                make_mimoid_entry("start"),
            ];
            let module = make_module("test", CtorRegistry::default(), funcs);
            let expected = match end {
                Some(end) => format!("{written}\n{end}\n"),
                None => "6\n".to_owned(),
            };
            assert_e2e_without_and_with_optimization(&[module], &expected);
        }
    }
}

/// A closure of a program with a handler gets fewer arguments than it takes, or more.
#[test]
fn adr0232_i1_closures_take_their_arguments_in_any_number_of_calls() {
    let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
    let ask = |n| perform(None, "ask", vec![n]);
    let digits = |n: FrontendExpr| add(prim(PrimOp::Mul, vec![var("a"), int(10)]), n);
    let ten_times = || resume_expr(prim(PrimOp::Mul, vec![var("n"), int(10)]));
    let clauses = [
        (HandlerKind::TailResumptive, ten_times(), 10),
        (HandlerKind::GeneralCont, add(ten_times(), int(100)), 410),
    ];
    // Each of `one_by_one f`, `both f`, and `first f` computes `f 4 2` for a curried `f`.
    let callers = ["one_by_one", "both", "first"];
    for (kind, clause, asked) in &clauses {
        for caller in callers {
            let call = |f| app(caller, vec![closure(f, vec![])]);
            let body = [
                call("plain"),
                call("asks"),
                call("returns"),
                call("asks_returns"),
            ]
            .into_iter()
            .fold(ask(int(1)), add);
            let handler = FrontendHandler {
                op: "ask".to_owned(),
                effect_match: None,
                params: names(&["n"]),
                kind: *kind,
                body: clause.clone(),
            };
            let funcs = vec![
                simple_fn("plain", false, names(&["a", "b"]), digits(var("b"))),
                simple_fn(
                    "asks",
                    false,
                    names(&["a", "b"]),
                    add(digits(var("b")), ask(int(0))),
                ),
                simple_fn(
                    "returns",
                    false,
                    names(&["a"]),
                    closure("plain", vec![var("a")]),
                ),
                simple_fn(
                    "asks_returns",
                    false,
                    names(&["a"]),
                    let_in(
                        "x",
                        ask(int(0)),
                        closure("asks", vec![add(var("a"), var("x"))]),
                    ),
                ),
                simple_fn(
                    "one_by_one",
                    false,
                    names(&["f"]),
                    let_in(
                        "p",
                        call_closure(var("f"), vec![int(4)]),
                        call_closure(var("p"), vec![int(2)]),
                    ),
                ),
                simple_fn(
                    "both",
                    false,
                    names(&["f"]),
                    call_closure(var("f"), vec![int(4), int(2)]),
                ),
                simple_fn(
                    "first",
                    false,
                    names(&["f"]),
                    call_closure(closure("both", vec![]), vec![var("f")]),
                ),
                simple_fn("body", false, vec![], body),
                simple_fn(
                    "start",
                    false,
                    vec![],
                    write(
                        handle_expr(app("body", vec![]), vec![handler], None),
                        int(0),
                    ),
                ),
                make_mimoid_entry("start"),
            ];
            let module = make_module("test", CtorRegistry::default(), funcs);
            // The clause runs four times: for `body`, once in `asks`, and twice in `asks_returns`.
            let end = 4 * 42 + asked;
            assert_e2e_without_and_with_optimization(&[module], &format!("{end}\n"));
        }
    }
}
