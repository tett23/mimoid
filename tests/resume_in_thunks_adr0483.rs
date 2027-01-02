//! Root ADR 0483: a `resume` in a thunk or a closure of a clause runs where the thunk is requested
//! or the closure is called.
//!
//! The Emet evaluator gives the expected values, except for the one that has a comment.

#[path = "support/effects.rs"]
mod effects;

use effects::*;
use mimoid::frontend_ir::{FrontendExpr as E, FrontendFunc, lower_frontend_core};
use mimoid::mcore::optimize_core_program;
use std::process::Command;

/// A lazy argument.
fn delay(value: E) -> E {
    lazy("t", value, var("t"))
}

/// `f (lazy (resume 3)) b`
fn resume_3(f: &str, b: i64) -> E {
    app(f, vec![delay(resume(int(3))), int(b)])
}

fn late(a: E, b: E) -> E {
    app("late", vec![delay(a), b])
}

/// `f (\y -> resume y)`
fn closure_resumes(f: &str) -> E {
    app(f, vec![closure("again", vec![])])
}

fn when(c: E, f: &str) -> E {
    app("when", vec![c, closure(f, vec![])])
}

fn sum_map(f: E, items: &[i64]) -> E {
    let items = list(items.iter().copied().map(int).collect());
    app("sum", vec![app("map", vec![f, items])])
}

fn library() -> Vec<FrontendFunc> {
    let far = || gt(var("b"), 100);
    let apply = |arg| call(var("f"), vec![arg]);
    let second = uncons(var("t"), "h2", "t2", var("h2"));
    vec![
        // late (lazy a) b = b > 100 ? a + 0 : b + 0
        func("late", &["a", "b"], if_(far(), force("a"), var("b"))),
        func(
            "twice",
            &["a", "b"],
            if_(far(), add(force("a"), force("a")), var("b")),
        ),
        // The result holds the thunk.
        func("keep", &["a", "b"], list(vec![var("a"), var("b")])),
        func("first", &["l"], uncons(var("l"), "h", "t", force("h"))),
        func("second", &["l"], uncons(var("l"), "h", "t", second)),
        func(
            "big",
            &["a", "b"],
            if_(far(), gt(force("a"), 1), gt(var("b"), 1)),
        ),
        func("call", &["f", "a"], apply(var("a"))),
        func("both", &["f"], add(apply(int(2)), apply(int(3)))),
        func(
            "when",
            &["c", "f"],
            if_(gt(var("c"), 0), apply(int(4)), int(8)),
        ),
        func("drops", &["f"], int(7)),
        map_func(),
        sum_func(),
        func("again", &["y"], resume(var("y"))),
        func("again_late", &["y"], late(resume(var("y")), int(9))),
        func("again_sum", &["y", "z"], resume(add(var("z"), var("y")))),
        func(
            "again_nested",
            &["y"],
            app("call", vec![closure("again_sum", vec![var("y")]), int(2)]),
        ),
        func("again_after_handler", &["y"], {
            let body = add(get(), perform("Pick.pick", int(1)));
            let clause = general("Src.get", late(resume(int(3)), int(9)));
            resume(add(var("y"), handle(body, vec![clause])))
        }),
        func(
            "again_big",
            &["i"],
            if_(gt(var("i"), 1), resume(var("i")), int(5)),
        ),
        func(
            "again_or_n",
            &["x", "n", "y"],
            if_(gt(var("x"), 5), resume(var("y")), force("n")),
        ),
    ]
}

/// `handle (handle g 1 with { Pick.pick a -> pick }) with { Src.get a -> resume 55 }`, where
/// `g x = handle body with { Src.get a -> clause }`.
fn program(name: &'static str, body: E, clause: E, pick: E, expected: impl ToString) -> Case {
    let g = handle(body, vec![general("Src.get", clause)]);
    let main = handle(
        handle(app("g", vec![int(1)]), vec![general("Pick.pick", pick)]),
        vec![tail("Src.get", int(55))],
    );
    let mut funcs = library();
    funcs.push(func("g", &["x"], g));
    case(name, funcs, main, expected)
}

/// The operation is in the body of the handler: `perform Src.get 1 + 1`.
fn direct(name: &'static str, clause: E, expected: impl ToString) -> Case {
    program(name, add(get(), int(1)), clause, int(0), expected)
}

/// The operation suspends the evaluation of `n = perform Src.get 1`: `n + 1`.
fn suspended(name: &'static str, clause: E, expected: impl ToString) -> Case {
    let mut c = program(name, add(force("n"), int(1)), clause, int(0), expected);
    for g in c.funcs.iter_mut().filter(|f| f.name == "g") {
        g.body = lazy("n", get(), g.body.clone());
    }
    c
}

/// The rest of the body performs for an outer clause: `perform Src.get 1 + perform Pick.pick 1`.
fn picks(name: &'static str, clause: E, pick: E, expected: impl ToString) -> Case {
    let body = add(get(), perform("Pick.pick", int(1)));
    program(name, body, clause, pick, expected)
}

fn thunks() -> Vec<Case> {
    let once_more = || add(int(100), resume(int(1)));
    let sum_3_4 = add(resume(int(3)), resume(int(4)));
    vec![
        picks("not_requested", resume_3("late", 9), int(77), 9),
        picks("requested", resume_3("late", 101), int(77), 77),
        direct("value", resume_3("late", 101), 4),
        direct("requested_twice", resume_3("twice", 101), 8),
        picks(
            "performs_once",
            resume_3("twice", 101),
            add(int(1000), resume(int(5))),
            1016,
        ),
        picks(
            "two_in_a_thunk",
            app("twice", vec![delay(sum_3_4), int(101)]),
            once_more(),
            218,
        ),
        picks(
            "after_a_resume",
            add(resume(int(2)), resume_3("late", 101)),
            once_more(),
            207,
        ),
        direct(
            "before_a_resume",
            add(resume_3("late", 101), resume(int(4))),
            9,
        ),
        direct("in_the_argument", resume(resume_3("late", 101)), 5),
        direct(
            "operation_in_the_argument",
            late(resume(get()), int(101)),
            56,
        ),
        direct("in_data", app("first", vec![resume_3("keep", 4)]), 4),
        direct(
            "in_data_not_requested",
            app("second", vec![resume_3("keep", 4)]),
            4,
        ),
        suspended("n_not_requested", late(resume(force("n")), int(9)), 9),
    ]
}

fn closures() -> Vec<Case> {
    let once_more = || add(int(100), resume(int(1)));
    let each = |f| sum_map(closure(f, vec![]), &[1, 2, 3]);
    let called = |f: &str| app("call", vec![closure(f, vec![]), int(4)]);
    vec![
        direct("called", called("again"), 5),
        direct("called_twice", closure_resumes("both"), 7),
        direct("maybe_called", when(var("x"), "again"), 5),
        direct("not_called", when(int(0), "again"), 8),
        direct("thunk_in_a_closure", called("again_late"), 9),
        direct("closure_in_a_closure", called("again_nested"), 7),
        direct("handler_in_a_closure", called("again_after_handler"), 14),
        direct("each_element", each("again"), 9),
        picks("called_aborts", called("again"), int(77), 77),
        picks(
            "called_twice_performs",
            closure_resumes("both"),
            once_more(),
            207,
        ),
        picks("each_element_performs", each("again"), once_more(), 309),
    ]
}

fn requests_before_a_resume() -> Vec<Case> {
    let or_n = closure("again_or_n", vec![var("x"), var("n")]);
    vec![
        suspended("other_argument", late(resume(int(3)), force("n")), CYCLE),
        suspended("own_argument", late(resume(force("n")), int(101)), CYCLE),
        suspended(
            "before_the_thunk",
            add(force("n"), resume_3("late", 9)),
            CYCLE,
        ),
        suspended("condition", when(force("n"), "again"), CYCLE),
        // The evaluator gives 55. The compiler does not see that this path of the closure does not
        // resume.
        suspended("in_the_closure", app("call", vec![or_n, int(1)]), CYCLE),
    ]
}

fn requests_after_the_last_resume() -> Vec<Case> {
    let then_n = |e| add(e, force("n"));
    vec![
        suspended("after_late", then_n(resume_3("late", 9)), 64),
        suspended("after_a_resume", then_n(resume_3("late", 101)), 7),
        suspended(
            "after_data",
            then_n(app("second", vec![resume_3("keep", 4)])),
            59,
        ),
        suspended(
            "after_a_test",
            if_(resume_3("big", 4), force("n"), int(0)),
            55,
        ),
        suspended(
            "other_path",
            if_(gt(var("x"), 0), force("n"), resume_3("late", 9)),
            55,
        ),
        suspended("after_not_called", then_n(when(int(0), "again")), 63),
        suspended("after_called", then_n(when(var("x"), "again")), 9),
        suspended("after_dropped", then_n(closure_resumes("drops")), 62),
        suspended(
            "after_each_element",
            then_n(sum_map(closure("again_big", vec![]), &[1, 2])),
            10,
        ),
        suspended(
            "after_a_thunk_with_a_closure",
            then_n(late(
                app("call", vec![closure("again", vec![]), int(4)]),
                int(9),
            )),
            64,
        ),
    ]
}

#[test]
fn adr0483_i1_a_thunk_resumes_once_when_requested() {
    check(&thunks());
}

#[test]
fn adr0483_i2_a_closure_resumes_at_each_call() {
    check(&closures());
}

#[test]
fn adr0483_i1_i2_cells_and_closures_are_reclaimed() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let all = [thunks(), closures(), requests_after_the_last_resume()];
    for c in all.iter().flatten() {
        check_reclaims(c);
    }
}

#[test]
fn adr0483_i3_a_request_before_a_possible_resume_is_a_cycle() {
    check(&requests_before_a_resume());
}

#[test]
fn adr0483_i4_a_request_after_the_last_resume_starts_again() {
    check(&requests_after_the_last_resume());
}

#[test]
fn adr0483_i5_programs_without_such_a_resume_are_unchanged() {
    let no_handler = case(
        "no_handler",
        vec![library().swap_remove(0)],
        late(int(3), int(4)),
        4,
    );
    let clause = add(late(int(1), int(4)), resume(int(3)));
    let g = handle(add(get(), int(1)), vec![general("Src.get", clause)]);
    let only_direct = case("only_direct", vec![library().swap_remove(0)], g, 8);
    for c in [no_handler, only_direct] {
        let core = lower_frontend_core(&ir(&c)).expect("lower");
        let (core, _) = optimize_core_program(core, false);
        let text = core.to_string();
        assert!(!text.contains("__et_"), "{text}");
        check(&[c]);
    }
}
