//! Root ADR 0472: a thunk that performs an effect is evaluated at the place of the request.
//! Root ADR 0477: it stops the program only when it performs outside its handlers.

#[path = "support/busy_exe.rs"]
mod busy_exe;
#[path = "../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::{app, if_, int, lazy, let_, module, prim, var};
use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, FrontendAlt, FrontendCoreModule,
    FrontendCtor, FrontendExpr as E, FrontendFunc, FrontendHandler, FrontendRecBinding,
    HandlerKind, InlineHint, lower_frontend_core,
};
use mimoid::mcore::{CycleMode, TAG_EFF_RAW_CTX, optimize_core_program};
use mimoid::{CompileOptions, EmitKind, PrimOp, TargetTriple, compile_frontend_core};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const CYCLE: &str = "mimoid: runtime error 3: cyclic thunk";

fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, vec![a, b])
}

fn gt(a: E, b: i64) -> E {
    prim(PrimOp::Gt, vec![a, int(b)])
}

fn force(name: &str) -> E {
    E::Force(Box::new(var(name)))
}

fn perform(op: &str, arg: E) -> E {
    E::Perform {
        eff: op.split('.').next().map(str::to_owned),
        op: op.to_owned(),
        effect_key: None,
        args: vec![arg],
    }
}

fn get() -> E {
    perform("Src.get", int(1))
}

fn resume(value: E) -> E {
    E::Resume(Box::new(value))
}

fn throw(value: E) -> E {
    E::Throw(Box::new(value))
}

fn catch(body: E, handler: E) -> E {
    E::TryCatch {
        body: Box::new(body),
        catch_var: "e".to_owned(),
        handler: Box::new(handler),
    }
}

fn closure(func: &str, captures: Vec<E>) -> E {
    E::Closure {
        func: func.to_owned(),
        captures,
    }
}

fn call(f: E, args: Vec<E>) -> E {
    E::CallClosure {
        closure: Box::new(f),
        args,
        is_tail: false,
    }
}

fn clause(op: &str, kind: HandlerKind, params: &[&str], body: E) -> FrontendHandler {
    FrontendHandler {
        op: op.to_owned(),
        effect_match: None,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        kind,
        body,
    }
}

fn abort(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::Abortive, &["a"], body)
}

fn tail(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::TailResumptive, &["a"], resume(body))
}

fn general(op: &str, body: E) -> FrontendHandler {
    clause(op, HandlerKind::GeneralCont, &["a"], body)
}

fn handle(body: E, handlers: Vec<FrontendHandler>) -> E {
    E::Handle {
        body: Box::new(body),
        handlers,
        ret: None,
    }
}

fn member(name: &str, value: E) -> FrontendRecBinding {
    FrontendRecBinding {
        name: name.to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(value),
    }
}

fn list(items: Vec<E>) -> E {
    items.into_iter().rev().fold(
        E::MakeCon {
            tag: 0,
            ctor_name: "Nil".to_owned(),
            fields: vec![],
        },
        |rest, item| E::MakeCon {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            fields: vec![item, rest],
        },
    )
}

/// `case list of { Cons h t -> body }`
fn uncons(scrutinee: E, h: &str, t: &str, body: E) -> E {
    E::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![FrontendAlt {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            bindings: vec![h.to_owned(), t.to_owned()],
            body,
        }],
        default: Some(Box::new(int(0))),
    }
}

fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
    let params: Vec<_> = params.iter().map(|p| (*p, ValType::Unknown)).collect();
    FrontendFunc {
        inline_hint: InlineHint::None,
        ..cases::func(name, &params, ValType::Unknown, body)
    }
}

/// A program of ADR 0472 and what it writes.
struct Case {
    name: &'static str,
    funcs: Vec<FrontendFunc>,
    main: E,
    expected: String,
}

fn case(name: &'static str, funcs: Vec<FrontendFunc>, main: E, expected: impl ToString) -> Case {
    Case {
        name,
        funcs,
        main,
        expected: expected.to_string(),
    }
}

/// `g x = body where { n = perform Src.get 1 }`, and `main` with `g arg`.
fn with_n(
    name: &'static str,
    body: E,
    main: impl FnOnce(E) -> E,
    arg: i64,
    expected: impl ToString,
) -> Case {
    let g = func("g", &["x"], lazy("n", get(), body));
    case(name, vec![g], main(app("g", vec![int(arg)])), expected)
}

fn ir(c: &Case) -> FrontendCoreModule {
    let main = cases::func("main", &[], ValType::Scalar, c.main.clone());
    let mut m = module(c.funcs.iter().cloned().chain([main]).collect());
    let fields = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    m.ctors.extend([
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 0,
            arity: 0,
            field_names: vec![],
            field_types: vec![],
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_names: fields(&["h", "t"]),
            field_types: vec![ValType::Unknown, ValType::Unknown],
        },
        FrontendCtor {
            name: "__EffRawCtx".to_owned(),
            tag: TAG_EFF_RAW_CTX,
            arity: 2,
            field_names: fields(&["deep", "shallow"]),
            field_types: vec![ValType::HeapPtr, ValType::HeapPtr],
        },
    ]);
    m
}

fn temp_file(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("mimoid_adr0472_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    dir.join(format!("{}_{name}", NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn targets() -> Vec<TargetTriple> {
    let wasmtime = Command::new("wasmtime").arg("--version").output().is_ok();
    host_target()
        .into_iter()
        .chain(wasmtime.then_some(TargetTriple::Wasm32Wasip1))
        .collect()
}

/// The output of `c`, or its first error line.
fn run(c: &Case, target: TargetTriple, optimize: bool) -> String {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        optimize,
        ..CompileOptions::default()
    };
    let exe = match compile_frontend_core(&ir(c), &opts) {
        Ok(out) => out.artifact,
        Err(e) => return format!("compile: {e:?}"),
    };
    let path = temp_file(c.name);
    fs::write(&path, exe).expect("write the program");
    let mut command = if target == TargetTriple::Wasm32Wasip1 {
        let mut wasmtime = Command::new("wasmtime");
        wasmtime.arg("run").arg(&path);
        wasmtime
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        Command::new(&path)
    };
    let out = busy_exe::output(&mut command);
    let _ = fs::remove_file(&path);
    let text = if out.status.success() {
        out.stdout
    } else {
        out.stderr
    };
    let text = String::from_utf8_lossy(&text);
    text.lines().next().unwrap_or_default().to_owned()
}

fn check(cases: &[Case]) {
    let wrong: Vec<String> = targets()
        .into_iter()
        .flat_map(|target| [true, false].map(|optimize| (target, optimize)))
        .flat_map(|(target, optimize)| {
            cases.iter().filter_map(move |c| {
                let out = run(c, target, optimize);
                (out != c.expected).then(|| {
                    format!(
                        "{} {target:?} optimize={optimize}: {out}, expected {}",
                        c.name, c.expected
                    )
                })
            })
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn by_get(clause: fn(&str, E) -> FrontendHandler, body: E) -> impl FnOnce(E) -> E {
    move |call| handle(call, vec![clause("Src.get", body)])
}

fn requested_in_place() -> Vec<Case> {
    let x = |n| gt(var("x"), n);
    let twice = add(
        add(int(1), if_(x(0), int(7), force("n"))),
        if_(x(0), int(0), force("n")),
    );
    let sel = || {
        func(
            "sel",
            &["n", "j"],
            if_(gt(var("j"), 1), force("n"), int(50)),
        )
    };
    let sel_sum = |js: [i64; 3]| {
        let [a, b, c] = js.map(|j| app("sel", vec![var("n"), int(j)]));
        add(add(a, b), c)
    };
    let many = || add(int(1000), resume(int(50)));
    let inner = |body| handle(add(force("n"), int(1)), vec![body]);
    let with_sel = |name, js, expected| {
        let mut c = with_n(name, sel_sum(js), by_get(general, many()), 0, expected);
        c.funcs.push(sel());
        c
    };
    let hd = func("hd", &["l"], uncons(var("l"), "h", "t", force("h")));
    let second = || {
        func(
            "second",
            &["l"],
            uncons(
                var("l"),
                "h",
                "t",
                uncons(var("t"), "h2", "t2", force("h2")),
            ),
        )
    };
    let field = let_(
        "xs",
        list(vec![int(51), var("n")]),
        add(
            add(app("hd", vec![var("xs")]), app("second", vec![var("xs")])),
            app("second", vec![var("xs")]),
        ),
    );
    let mut lazyfield = with_n("lazyfield", field, by_get(general, many()), 0, 1151);
    lazyfield.funcs.extend([hd, second()]);

    let group = E::LetRec {
        bindings: vec![
            member(
                "c",
                if_(gt(app("zero", vec![int(0)]), 3), force("c"), int(2)),
            ),
            member("p", add(int(0), app("zero", vec![int(1)]))),
            member("k", closure("lam", vec![var("n")])),
            member("n", get()),
        ],
        body: Box::new(add(
            add(
                add(add(if_(x(0), force("c"), int(0)), force("n")), force("p")),
                call(var("k"), vec![int(1)]),
            ),
            force("n"),
        )),
    };
    let recmix = case(
        "recmix",
        vec![
            func("g", &["x"], group),
            func("zero", &["z"], var("z")),
            func("lam", &["n", "j"], add(force("n"), var("j"))),
        ],
        handle(
            app("g", vec![int(0)]),
            vec![general("Src.get", add(int(1001), resume(int(50))))],
        ),
        1153,
    );
    let order = with_n(
        "order",
        add(
            add(perform("Pick.pick", int(0)), if_(x(0), force("n"), int(0))),
            if_(x(1), force("n"), int(0)),
        ),
        |call| {
            handle(
                call,
                vec![abort("Src.get", int(3)), abort("Pick.pick", int(7))],
            )
        },
        1,
        7,
    );
    let argorder = case(
        "argorder",
        vec![],
        lazy(
            "x",
            get(),
            handle(
                add(
                    add(
                        handle(
                            force("x"),
                            vec![general("Src.get", add(int(1000), resume(int(3))))],
                        ),
                        get(),
                    ),
                    force("x"),
                ),
                vec![tail("Src.get", int(49))],
            ),
        ),
        1055,
    );
    // The request of a result outside the handlers does not perform, though data holds a thunk.
    let result_of_handle = {
        let mut c = with_n(
            "result_of_handle",
            app("second", vec![list(vec![int(51), var("n")])]),
            |call| {
                let_(
                    "r",
                    handle(call, vec![tail("Src.get", int(50))]),
                    add(force("r"), int(1)),
                )
            },
            0,
            51,
        );
        c.funcs.push(second());
        c
    };
    let other_field = {
        let mut c = with_n(
            "other_field",
            app("second", vec![list(vec![int(51), var("n")])]),
            |call| {
                let pair = E::MakeCon {
                    tag: 0,
                    ctor_name: "Box".to_owned(),
                    fields: vec![handle(call, vec![tail("Src.get", int(50))])],
                };
                E::Case {
                    scrutinee: Box::new(pair),
                    alts: vec![FrontendAlt {
                        tag: 0,
                        ctor_name: "Box".to_owned(),
                        bindings: vec!["r".to_owned()],
                        body: add(force("r"), int(1)),
                    }],
                    default: None,
                }
            },
            0,
            51,
        );
        c.funcs.push(second());
        c
    };
    vec![
        with_n(
            "f",
            if_(
                x(5),
                force("n"),
                if_(x(0), int(7), prim(PrimOp::Mul, vec![force("n"), int(2)])),
            ),
            by_get(abort, int(3)),
            1,
            7,
        ),
        with_n("g", twice.clone(), by_get(abort, int(3)), 1, 8),
        with_n("gcount", twice, by_get(general, many()), 0, 1101),
        with_sel("fn", [1, 2, 3], 1150),
        with_sel("fnunused", [0, 1, 0], 150),
        with_n(
            "h",
            inner(tail("Src.get", int(50))),
            |call| handle(add(int(1), call), vec![tail("Src.get", int(5))]),
            1,
            52,
        ),
        with_n(
            "hgen",
            inner(general("Src.get", many())),
            |call| {
                handle(
                    add(int(1), call),
                    vec![general("Src.get", add(int(100), resume(int(5))))],
                )
            },
            1,
            1052,
        ),
        result_of_handle,
        other_field,
        order,
        argorder,
        lazyfield,
        recmix,
    ]
}

/// `handle (n + 1) with { Src.get a -> body }` in `g 1`, which an outer clause gives 55.
fn clause_requests(name: &'static str, inner: FrontendHandler, expected: impl ToString) -> Case {
    with_n(
        name,
        handle(add(force("n"), int(1)), vec![inner]),
        by_get(tail, int(55)),
        1,
        expected,
    )
}

fn live_evaluations() -> Vec<Case> {
    let x = || gt(var("x"), 0);
    let suspended = lazy(
        "x",
        get(),
        handle(
            force("x"),
            vec![general(
                "Src.get",
                add(
                    handle(force("x"), vec![tail("Src.get", int(3))]),
                    resume(int(0)),
                ),
            )],
        ),
    );
    let cycle = E::LetRec {
        bindings: vec![member("x", add(get(), app("g", vec![var("x"), int(0)])))],
        body: Box::new(handle(
            force("x"),
            vec![general("Src.get", add(int(1), resume(int(1))))],
        )),
    };
    vec![
        case("suspended", vec![], suspended, CYCLE),
        clause_requests(
            "cc3",
            general("Src.get", add(force("n"), if_(x(), int(1), resume(int(2))))),
            CYCLE,
        ),
        clause_requests("trclause", tail("Src.get", force("n")), CYCLE),
        case(
            "cycle2",
            vec![func("g", &["x", "n"], add(force("x"), var("n")))],
            cycle,
            CYCLE,
        ),
    ]
}

/// `handle x with first + handle x with second`, where `x` performs `Src.get`.
fn requested_twice(
    name: &'static str,
    value: E,
    first: FrontendHandler,
    second: FrontendHandler,
    expected: impl ToString,
) -> Case {
    let main = lazy(
        "x",
        value,
        add(
            handle(force("x"), vec![first]),
            handle(force("x"), vec![second]),
        ),
    );
    case(name, vec![], main, expected)
}

fn dropped_evaluations() -> Vec<Case> {
    let x = || gt(var("x"), 0);
    let never = |value, other| {
        if_(
            gt(app("id", vec![int(0)]), 0),
            resume(int(value)),
            int(other),
        )
    };
    let id = || func("id", &["v"], var("v"));
    let mut dropgen = requested_twice(
        "dropgen",
        get(),
        general("Src.get", never(5, 0)),
        general("Src.get", never(7, 1)),
        1,
    );
    dropgen.funcs.push(id());
    let mut cc2 = clause_requests(
        "cc2",
        general(
            "Src.get",
            app("id", vec![if_(x(), force("n"), resume(int(2)))]),
        ),
        55,
    );
    cc2.funcs.push(id());
    let picks = |pick| handle(force("n"), vec![tail("Src.get", var("a")), pick]);
    let tworel = case(
        "tworel",
        vec![],
        lazy(
            "n",
            add(get(), perform("Pick.pick", int(1))),
            add(
                picks(abort("Pick.pick", int(3))),
                picks(tail("Pick.pick", add(var("a"), int(8)))),
            ),
        ),
        13,
    );
    vec![
        dropgen,
        clause_requests("clauseafter", abort("Src.get", add(force("n"), int(2))), 57),
        clause_requests(
            "condcont",
            general("Src.get", if_(x(), force("n"), add(int(1), resume(int(2))))),
            55,
        ),
        cc2,
        tworel,
        requested_twice(
            "lazyexpr",
            lazy("y", get(), var("y")),
            abort("Src.get", int(0)),
            abort("Src.get", int(1)),
            1,
        ),
    ]
}

fn left_by_an_exception() -> Vec<Case> {
    // `n = check (perform Src.get 1)`, and `check` throws a value under 10.
    let check = || {
        func(
            "check",
            &["v"],
            if_(gt(var("v"), 9), var("v"), throw(var("v"))),
        )
    };
    let n = |body| lazy("n", app("check", vec![get()]), body);
    let request = |handler| handle(force("n"), vec![handler]);
    let caught = |e| catch(e, add(var("e"), int(100)));
    let of = |name, body, expected| case(name, vec![check()], n(body), expected);
    let again = || request(tail("Src.get", int(20)));
    vec![
        // The evaluation does not suspend.
        of(
            "throw_tail",
            add(caught(request(tail("Src.get", int(1)))), again()),
            121,
        ),
        // The rest of a suspended evaluation throws.
        of(
            "throw_general",
            add(
                caught(request(general("Src.get", add(int(1000), resume(int(1)))))),
                request(general("Src.get", add(int(1000), resume(int(20))))),
            ),
            1121,
        ),
        // The clause throws before it resumes, so nothing can finish the evaluation.
        of(
            "throw_clause",
            add(
                caught(request(general(
                    "Src.get",
                    add(app("check", vec![int(2)]), resume(int(1))),
                ))),
                again(),
            ),
            122,
        ),
        of(
            "throw_resume_argument",
            add(
                caught(request(general(
                    "Src.get",
                    add(int(1000), resume(app("check", vec![int(3)]))),
                ))),
                again(),
            ),
            123,
        ),
        // The clause catches the exception of the rest and requests the thunk again.
        of(
            "catch_in_clause",
            handle(
                request(general(
                    "Src.get",
                    catch(add(int(1000), resume(int(1))), force("n")),
                )),
                vec![tail("Src.get", int(30))],
            ),
            30,
        ),
        // The value that an evaluation gave stays.
        of(
            "throw_after_value",
            add(
                caught(add(
                    request(tail("Src.get", int(20))),
                    app("check", vec![int(4)]),
                )),
                request(tail("Src.get", int(40))),
            ),
            124,
        ),
        // One more suspended evaluation is between the exception and the clause.
        case(
            "throw_through_two",
            vec![check()],
            n(lazy(
                "m",
                add(force("n"), int(1)),
                add(
                    caught(handle(
                        force("m"),
                        vec![general("Src.get", add(int(1000), resume(int(1))))],
                    )),
                    handle(force("m"), vec![tail("Src.get", int(20))]),
                ),
            )),
            122,
        ),
        // The catch is in the evaluation itself.
        case(
            "catch_in_value",
            vec![check()],
            lazy(
                "n",
                catch(app("check", vec![get()]), add(get(), int(1))),
                handle(
                    add(force("n"), force("n")),
                    vec![general("Src.get", add(int(1000), resume(int(5))))],
                ),
            ),
            2012,
        ),
    ]
}

fn shared_results() -> Vec<Case> {
    let after = lazy(
        "x",
        get(),
        handle(
            force("x"),
            vec![general(
                "Src.get",
                add(
                    resume(int(4)),
                    handle(force("x"), vec![tail("Src.get", int(3))]),
                ),
            )],
        ),
    );
    // `k` resumes the same computation twice, and `n` is requested only after the split.
    let twice = with_n(
        "raw_twice",
        add(perform("Pick.pick", int(0)), force("n")),
        |call| {
            handle(
                call,
                vec![
                    general("Src.get", add(int(1000), resume(int(50)))),
                    clause(
                        "Pick.pick",
                        HandlerKind::CaptureCont,
                        &["a", "k"],
                        add(call_raw(int(1)), call_raw(int(2))),
                    ),
                ],
            )
        },
        1,
        1103,
    );
    vec![case("afterresume", vec![], after, 8), twice]
}

fn src_key(name: &str) -> EffectKeyExpr<E> {
    EffectKeyExpr {
        effect: "Src".to_owned(),
        args: vec![EffectKeyArgExpr::Type {
            origin: "Emet".to_owned(),
            name: name.to_owned(),
            args: vec![],
        }],
    }
}

/// Operations with an effect key use another layout of `__EffYield`.
fn keyed_operations() -> Vec<Case> {
    let value = || E::Perform {
        eff: Some("Src".to_owned()),
        op: "Src.get".to_owned(),
        effect_key: Some(src_key("Int")),
        args: vec![int(1)],
    };
    let keyed = |key: &str, body| FrontendHandler {
        effect_match: Some(EffectKeyMatchExpr::Exact(src_key(key))),
        ..general("Src.get", body)
    };
    let other = |body| handle(body, vec![keyed("String", add(int(100), resume(int(1))))]);
    let many = lazy(
        "n",
        value(),
        handle(
            other(add(force("n"), force("n"))),
            vec![keyed("Int", add(int(1000), resume(int(50))))],
        ),
    );
    let live = lazy(
        "n",
        value(),
        handle(
            other(force("n")),
            vec![keyed("Int", add(force("n"), resume(int(50))))],
        ),
    );
    let never = |other| if_(gt(app("id", vec![int(0)]), 0), resume(int(5)), int(other));
    let again = lazy(
        "n",
        value(),
        add(
            handle(other(force("n")), vec![keyed("Int", never(0))]),
            handle(other(force("n")), vec![keyed("Int", never(1))]),
        ),
    );
    vec![
        case("keyed_many", vec![], many, 1100),
        case("keyed_live", vec![], live, CYCLE),
        case("keyed_again", vec![func("id", &["v"], var("v"))], again, 1),
    ]
}

/// The requests of `possible_requests` where the operation has a key.
fn possible_keyed_requests() -> Vec<Case> {
    let keyed = |key: &str, value| FrontendHandler {
        effect_match: Some(EffectKeyMatchExpr::Exact(src_key(key))),
        ..general("Src.get", add(int(1000), resume(int(value))))
    };
    let hd = || func("hd", &["l"], uncons(var("l"), "h", "t", force("h")));
    let seed = || {
        let get = E::Perform {
            eff: Some("Src".to_owned()),
            op: "Src.get".to_owned(),
            effect_key: Some(src_key("Int")),
            args: vec![int(1)],
        };
        let request = app("hd", vec![list(vec![var("n")])]);
        lazy("n", get, handle(request, vec![keyed("Int", 50)]))
    };
    let plain = || app("hd", vec![list(vec![int(5)])]);
    let within = |key| add(seed(), handle(plain(), vec![keyed(key, 50)]));
    vec![
        case("keyed_outside", vec![hd()], add(seed(), plain()), 1055),
        case("keyed_other", vec![hd()], within("String"), 1055),
        case("keyed_same", vec![hd()], within("Int"), 1055),
    ]
}

fn call_raw(value: E) -> E {
    E::Case {
        scrutinee: Box::new(var("k")),
        alts: vec![FrontendAlt {
            tag: TAG_EFF_RAW_CTX,
            ctor_name: "__EffRawCtx".to_owned(),
            bindings: vec!["deep".to_owned(), "shallow".to_owned()],
            body: call(var("deep"), vec![value]),
        }],
        default: None,
    }
}

#[test]
fn adr0472_i1_i2_i3_i4_requests_perform_once_in_place() {
    check(&requested_in_place());
}

#[test]
fn adr0472_i5_a_live_evaluation_is_a_cycle() {
    check(&live_evaluations());
}

#[test]
fn adr0472_i6_a_dropped_evaluation_starts_again() {
    check(&dropped_evaluations());
}

#[test]
fn adr0472_i6_an_exception_restores_the_thunk() {
    check(&left_by_an_exception());
}

#[test]
fn adr0472_i7_resumptions_share_the_result() {
    check(&shared_results());
}

#[test]
fn adr0472_i2_i3_keyed_operations_keep_the_thunk() {
    check(&keyed_operations());
}

/// Programs where a value that only could be an effectful thunk is requested. `seed` puts one
/// into a list, a cell, an array, a closure, and an exception. `plain` uses ordinary values there.
fn possible_requests() -> Vec<Case> {
    fn number(name: &str) -> E {
        E::Force(Box::new(var(name)))
    }
    fn apply(f: &str, x: E) -> E {
        E::Force(Box::new(call(var(f), vec![x])))
    }
    let ref_of = |v| {
        let cell = prim(PrimOp::RefNew, vec![v]);
        E::Force(Box::new(prim(PrimOp::RefGet, vec![cell])))
    };
    let array_of = |v| {
        let array = prim(PrimOp::ArrayNew, vec![int(2), v]);
        E::Force(Box::new(prim(PrimOp::ArrayGet, vec![array, int(1)])))
    };
    let thrown = |v| catch(app("fail", vec![v]), number("e"));
    let hd = |v| app("hd", vec![list(vec![v])]);
    let through_closure = |v| app("with", vec![closure("succ", vec![]), v]);
    let funcs = || {
        let walk = add(number("h"), app("sum", vec![var("t")]));
        let cons = |h, t| E::MakeCon {
            tag: 1,
            ctor_name: "Cons".to_owned(),
            fields: vec![h, t],
        };
        let nil = list(vec![]);
        let mut map = uncons(
            var("l"),
            "h",
            "t",
            cons(
                call(var("f"), vec![var("h")]),
                app("map", vec![var("f"), var("t")]),
            ),
        );
        if let E::Case { default, .. } = &mut map {
            *default = Some(Box::new(nil.clone()));
        }
        let up = cons(var("i"), app("up", vec![add(var("i"), int(-1))]));
        vec![
            func("hd", &["l"], uncons(var("l"), "h", "t", number("h"))),
            func("sum", &["l"], uncons(var("l"), "h", "t", walk)),
            func("map", &["f", "l"], map),
            func("up", &["i"], if_(gt(var("i"), 0), up, nil)),
            func("with", &["f", "v"], apply("f", var("v"))),
            func("succ", &["v"], add(number("v"), int(1))),
            func(
                "fail",
                &["v"],
                if_(gt(app("id", vec![int(1)]), 0), throw(var("v")), int(0)),
            ),
            func("id", &["v"], var("v")),
        ]
    };
    let seed = |kind: fn(&str, E) -> FrontendHandler, clause: E, rest: E| {
        let places = [
            hd(var("n")),
            ref_of(var("n")),
            array_of(var("n")),
            through_closure(var("n")),
            thrown(var("n")),
        ];
        let sum = places.into_iter().fold(rest, add);
        lazy("n", get(), handle(sum, vec![kind("Src.get", clause)]))
    };
    let mapped = |n: i64| {
        let up = app("up", vec![int(n)]);
        app("sum", vec![app("map", vec![closure("succ", vec![]), up])])
    };
    let plain = || {
        [
            app("sum", vec![list(vec![int(5), int(4)])]),
            ref_of(int(6)),
            array_of(int(7)),
            through_closure(int(8)),
            thrown(int(9)),
            hd(lazy(
                "m",
                app("sum", vec![app("up", vec![int(3)])]),
                var("m"),
            )),
            mapped(3),
        ]
        .into_iter()
        .fold(int(0), add)
    };
    let sum_to = |n: i64| app("sum", vec![app("up", vec![int(n)])]);
    let many = || add(int(1000), resume(int(50)));
    let other = |body, clause| handle(body, vec![clause]);
    let asks = || add(plain(), perform("Oth.ask", int(1)));
    let of = |name, main, expected: i64| case(name, funcs(), main, expected);
    // The seed gives 251, and 1251 with the general clause. `plain` gives 55.
    let deep = 100_000;
    let deep_sum = deep * (deep + 1) / 2;
    vec![
        of(
            "outside_tail",
            add(seed(tail, int(50), int(0)), plain()),
            251 + PLAIN,
        ),
        of(
            "outside_general",
            add(seed(general, many(), int(0)), plain()),
            1251 + PLAIN,
        ),
        of("inside_tail", seed(tail, int(50), plain()), 251 + PLAIN),
        of(
            "inside_general",
            seed(general, many(), plain()),
            1251 + PLAIN,
        ),
        of(
            "other_handlers",
            add(
                seed(general, many(), int(0)),
                add(
                    other(asks(), tail("Oth.ask", int(9))),
                    other(asks(), general("Oth.ask", add(int(100), resume(int(9))))),
                ),
            ),
            1251 + 2 * PLAIN + 118,
        ),
        of(
            "nested_handlers",
            seed(
                general,
                many(),
                other(asks(), general("Oth.ask", add(int(100), resume(int(9))))),
            ),
            1251 + PLAIN + 109,
        ),
        of(
            "deep_outside",
            add(
                seed(general, many(), int(0)),
                add(sum_to(deep), mapped(deep)),
            ),
            1251 + 2 * deep_sum + deep,
        ),
        of(
            "deep_inside_tail",
            seed(tail, int(50), add(sum_to(deep), mapped(deep))),
            251 + 2 * deep_sum + deep,
        ),
        of(
            "deep_inside_general",
            seed(general, many(), add(sum_to(deep), mapped(deep))),
            1251 + 2 * deep_sum + deep,
        ),
    ]
}

/// What `plain` of `possible_requests` gives.
const PLAIN: i64 = 9 + 6 + 7 + 9 + 9 + 6 + 9;

#[test]
fn adr0477_i1_i5_a_possible_request_needs_no_handler() {
    check(&possible_requests());
    check(&possible_keyed_requests());
}

/// `n` leaves its handler in a list, and then the program requests it.
fn escaped(use_it: E) -> Case {
    let hd = func("hd", &["l"], uncons(var("l"), "h", "t", force("h")));
    let kept = handle(
        let_(
            "u",
            app("hd", vec![list(vec![int(1)])]),
            list(vec![var("n")]),
        ),
        vec![tail("Src.get", int(50))],
    );
    case(
        "escaped",
        vec![hd],
        lazy("n", get(), let_("l", kept, use_it)),
        "mimoid: runtime error 14: unsupported operation",
    )
}

#[test]
fn adr0477_i2_a_real_request_outside_the_handlers_stops() {
    check(&[escaped(app("hd", vec![var("l")]))]);
    let mut unused = escaped(app("hd", vec![list(vec![int(4)])]));
    unused.expected = "4".to_owned();
    check(&[unused]);
}

#[test]
fn adr0477_i3_a_certain_request_outside_the_handlers_does_not_compile() {
    let mut c = with_n("certain", force("n"), by_get(tail, int(50)), 1, "");
    c.main = add(c.main, app("g", vec![int(1)]));
    for target in targets() {
        for optimize in [true, false] {
            let out = run(&c, target, optimize);
            assert!(
                out.contains("unhandled algebraic effect operation 'Src.get'"),
                "{target:?} optimize={optimize}: {out}"
            );
        }
    }
}

/// `n` gives a function that holds the cell of `n`.
fn holds_its_cell() -> Case {
    let value = let_("u", get(), closure("own", vec![var("n"), var("u")]));
    let body = E::LetRec {
        bindings: vec![member("n", value)],
        body: Box::new(handle(
            add(
                call(force("n"), vec![int(1)]),
                call(force("n"), vec![int(0)]),
            ),
            vec![general("Src.get", add(int(1000), resume(int(50))))],
        )),
    };
    let own = if_(gt(var("j"), 0), call(force("n"), vec![int(0)]), var("u"));
    case(
        "holds_its_cell",
        vec![func("own", &["n", "u", "j"], own)],
        body,
        1100,
    )
}

#[test]
fn adr0472_a1_cells_are_reclaimed() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let all = [
        requested_in_place(),
        dropped_evaluations(),
        left_by_an_exception(),
        shared_results(),
        keyed_operations(),
        possible_requests(),
        vec![holds_its_cell()],
    ];
    check(&[holds_its_cell()]);
    let gives_a_value = |c: &&Case| c.expected != CYCLE && !c.name.starts_with("deep");
    for c in all.iter().flatten().filter(gives_a_value) {
        for optimize in [true, false] {
            let mut m = ir(c);
            for f in m.funcs.iter_mut().filter(|f| f.name == "main") {
                f.name = "lib_entry".to_owned();
            }
            let opts = CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                optimize,
                ..CompileOptions::for_embedding()
            };
            let out = compile_frontend_core(&m, &opts).expect("compile");
            let path = temp_file("heap.wasm");
            fs::write(&path, &out.wasm).expect("write");
            let js = "const e = new WebAssembly.Instance(new WebAssembly.Module(\
                      require('fs').readFileSync(process.argv[1]))).exports;\
                      const r = e.lib_entry(); const a = e.__mimoid_heap_in_use();\
                      for (let i = 0; i < 20; i++) e.lib_entry();\
                      e.__mimoid_collect_cycles?.();\
                      console.log(`${r} ${e.__mimoid_heap_in_use() <= a}`)";
            let run = busy_exe::output(Command::new("node").arg("-e").arg(js).arg(&path));
            let _ = fs::remove_file(&path);
            assert_eq!(
                String::from_utf8_lossy(&run.stdout).trim(),
                format!("{} true", c.expected),
                "{} optimize={optimize} {}",
                c.name,
                String::from_utf8_lossy(&run.stderr)
            );
        }
    }
}

#[test]
fn adr0472_i8_programs_without_effectful_thunks_are_unchanged() {
    let pure_thunk = case(
        "pure_thunk",
        vec![func(
            "g",
            &["x"],
            lazy("p", add(var("x"), int(1)), add(get(), force("p"))),
        )],
        handle(
            app("g", vec![int(1)]),
            vec![general("Src.get", add(int(1), resume(int(2))))],
        ),
        5,
    );
    let step = app("loop", vec![add(var("i"), int(-1)), add(var("acc"), get())]);
    let perform_loop = case(
        "perform_loop",
        vec![func(
            "loop",
            &["i", "acc"],
            if_(gt(var("i"), 0), step, var("acc")),
        )],
        handle(
            app("loop", vec![int(1000), int(0)]),
            vec![tail("Src.get", int(3))],
        ),
        3000,
    );
    for c in [pure_thunk, perform_loop] {
        let core = lower_frontend_core(&ir(&c)).expect("lower");
        let (core, _) = optimize_core_program(core, false);
        let text = core.to_string();
        assert!(!text.contains("__et_") && !text.contains("__Et"), "{text}");
        check(&[c]);
    }
}

#[test]
fn adr0472_a1_backends_agree() {
    let all: Vec<Case> = [
        requested_in_place(),
        live_evaluations(),
        dropped_evaluations(),
        left_by_an_exception(),
        shared_results(),
        keyed_operations(),
        possible_requests(),
    ]
    .into_iter()
    .flatten()
    .collect();
    for c in &all {
        let outputs: Vec<String> = targets()
            .into_iter()
            .flat_map(|target| [true, false].map(|optimize| run(c, target, optimize)))
            .collect();
        assert!(
            outputs.windows(2).all(|w| w[0] == w[1]),
            "{}: {outputs:?}",
            c.name
        );
    }
}

/// `g x = handle (n + 1) with { Src.get a -> body } where { n = perform Src.get 1 }`
fn emet_clause(name: &'static str, body: E, expected: impl ToString) -> Case {
    let inner = handle(add(force("n"), int(1)), vec![general("Src.get", body)]);
    let main = |call| {
        handle(
            handle(call, vec![abort("Pick.pick", int(0))]),
            vec![tail("Src.get", int(55))],
        )
    };
    let mut c = with_n(name, inner, main, 1, expected);
    c.funcs.extend([
        func("call", &["f", "a"], call(var("f"), vec![var("a")])),
        func("add_n", &["n", "y"], add(force("n"), var("y"))),
        func("same", &["y"], var("y")),
        func(
            "map",
            &["f", "l"],
            E::Case {
                scrutinee: Box::new(var("l")),
                alts: vec![FrontendAlt {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    bindings: vec!["h".to_owned(), "t".to_owned()],
                    body: E::MakeCon {
                        tag: 1,
                        ctor_name: "Cons".to_owned(),
                        fields: vec![
                            call(var("f"), vec![var("h")]),
                            app("map", vec![var("f"), var("t")]),
                        ],
                    },
                }],
                default: Some(Box::new(list(vec![]))),
            },
        ),
        func(
            "sum",
            &["l"],
            uncons(
                var("l"),
                "h",
                "t",
                add(var("h"), app("sum", vec![var("t")])),
            ),
        ),
        func("plus", &["a", "b"], add(var("a"), var("b"))),
    ]);
    c
}

/// The clauses of Emet `tests/adr0190.rs`, named after its tests.
fn emet_adr0190() -> Vec<Case> {
    let picked = |e| if_(gt(var("x"), 0), e, resume(int(2)));
    let asked = handle(
        perform("Ask.ask", int(0)),
        vec![general("Ask.ask", add(int(1), resume(int(1))))],
    );
    let mapped = app(
        "map",
        vec![closure("add_n", vec![var("n")]), list(vec![int(1), int(2)])],
    );
    let called = app("call", vec![closure("add_n", vec![var("n")]), int(1)]);
    let i1 = "adr0190_i1_path_without_resume";
    let i2 = "adr0190_i2_before_a_resume";
    let captured = "adr0190_i1_i2_captured";
    vec![
        emet_clause(i1, picked(add(force("n"), int(0))), 55),
        emet_clause(i1, picked(add(int(0), force("n"))), 55),
        emet_clause(i1, picked(if_(gt(force("n"), 0), int(55), int(0))), 55),
        emet_clause(i1, app("plus", vec![picked(force("n")), int(1)]), 56),
        emet_clause(i1, app("plus", vec![int(1), picked(force("n"))]), 56),
        emet_clause(i1, add(picked(force("n")), int(1)), 56),
        emet_clause(
            i1,
            picked(let_("m", force("n"), add(var("m"), force("n")))),
            110,
        ),
        emet_clause(i1, picked(add(force("n"), asked)), 57),
        emet_clause(i1, picked(app("sum", vec![mapped])), 113),
        emet_clause(i2, add(force("n"), resume(int(2))), CYCLE),
        emet_clause(i2, add(int(1), resume(force("n"))), CYCLE),
        emet_clause(
            i2,
            add(if_(gt(force("n"), 0), int(1), int(2)), resume(int(2))),
            CYCLE,
        ),
        emet_clause(
            captured,
            picked(app("call", vec![closure("same", vec![]), force("n")])),
            55,
        ),
        emet_clause(
            captured,
            if_(gt(var("x"), 0), add(called, resume(int(2))), int(0)),
            CYCLE,
        ),
    ]
}

#[test]
fn emet_adr0190_clauses_agree() {
    check(&emet_adr0190());
}
