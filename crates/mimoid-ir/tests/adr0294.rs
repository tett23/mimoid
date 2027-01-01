//! ADR 0294: `validate` checks the argument counts of direct calls and the captures of closures.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendHandler,
    FrontendRecBinding, HandlerKind, InlineHint, IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
    lower_frontend_core,
};
use std::collections::BTreeSet;

fn func(name: &str, params: usize, body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: (0..params).map(|i| format!("p{i}")).collect(),
        param_types: vec![ValType::Scalar; params],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

/// `main` with the body, beside the functions `f0` to `f3`, which take 0 to 3 arguments.
fn module(body: E) -> FrontendCoreModule {
    let mut funcs: Vec<_> = (0..4)
        .map(|n| func(&format!("f{n}"), n, E::IntLit(7)))
        .collect();
    funcs.push(func("main", 0, body));
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn call(name: &str, args: usize) -> E {
    E::App {
        func: name.to_owned(),
        args: vec![E::IntLit(1); args],
        is_tail: false,
    }
}

fn closure(name: &str, captures: usize) -> E {
    E::Closure {
        func: name.to_owned(),
        captures: vec![E::IntLit(1); captures],
    }
}

fn boxed(e: E) -> Box<E> {
    Box::new(e)
}

fn one() -> Box<E> {
    boxed(E::IntLit(1))
}

/// The expression at every place where an expression can hold another one.
fn places(e: &E) -> Vec<(&'static str, E)> {
    let b = || boxed(e.clone());
    let x = || "x".to_owned();
    let case = |scrutinee, body, default| E::Case {
        scrutinee,
        alts: vec![FrontendAlt {
            tag: 0,
            ctor_name: "C".to_owned(),
            bindings: Vec::new(),
            body,
        }],
        default: Some(default),
    };
    let handle = |body, arm, ret| E::Handle {
        body,
        handlers: vec![FrontendHandler {
            op: "op".to_owned(),
            effect_match: None,
            params: Vec::new(),
            kind: HandlerKind::TailResumptive,
            body: arm,
        }],
        ret: Some((x(), ret)),
    };
    let rec = |value, body| E::LetRec {
        bindings: vec![FrontendRecBinding {
            name: x(),
            cycle_mode: CycleMode::Blackhole,
            value,
        }],
        body,
    };
    let let_ = |value, body| E::Let {
        name: x(),
        value,
        body,
        purity: None,
    };
    let thunk = |value, body| E::LetThunk {
        name: x(),
        cycle_mode: CycleMode::Blackhole,
        value,
        body,
    };
    let join = |body, cont| E::Join {
        name: x(),
        params: Vec::new(),
        body,
        cont,
    };
    let if_ = |cond, then_br, else_br| E::If {
        cond,
        then_br,
        else_br,
    };
    let catch = |body, handler| E::TryCatch {
        body,
        catch_var: x(),
        handler,
    };
    let record_set = |record, value| E::RecordSet {
        record,
        label: x(),
        value,
    };
    vec![
        ("the body", e.clone()),
        ("a bound value", let_(b(), one())),
        ("the body of a let", let_(one(), b())),
        ("a thunk", thunk(b(), one())),
        ("the body of a thunk", thunk(one(), b())),
        ("a recursive binding", rec(b(), one())),
        ("the body of a recursive binding", rec(one(), b())),
        ("force", E::Force(b())),
        ("a join point", join(b(), one())),
        ("after a join point", join(one(), b())),
        (
            "a jump",
            E::Jump {
                name: x(),
                args: vec![e.clone()],
            },
        ),
        (
            "a primitive",
            E::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![E::IntLit(1), e.clone()],
            },
        ),
        (
            "a field",
            E::MakeCon {
                tag: 0,
                ctor_name: "C".to_owned(),
                fields: vec![e.clone()],
            },
        ),
        ("a scrutinee", case(b(), E::IntLit(1), one())),
        ("an arm of a case", case(one(), e.clone(), one())),
        ("the default of a case", case(one(), E::IntLit(1), b())),
        ("a condition", if_(b(), one(), one())),
        ("then", if_(one(), b(), one())),
        ("else", if_(one(), one(), b())),
        (
            "an argument of a call",
            E::App {
                func: "f1".to_owned(),
                args: vec![e.clone()],
                is_tail: false,
            },
        ),
        (
            "an argument of a builtin",
            E::BuiltinCall {
                name: x(),
                args: vec![e.clone()],
            },
        ),
        (
            "a capture",
            E::Closure {
                func: "f1".to_owned(),
                captures: vec![e.clone()],
            },
        ),
        (
            "a called closure",
            E::CallClosure {
                closure: b(),
                args: Vec::new(),
                is_tail: false,
            },
        ),
        (
            "an argument of a closure",
            E::CallClosure {
                closure: one(),
                args: vec![e.clone()],
                is_tail: false,
            },
        ),
        (
            "an argument of a host call",
            E::HostCall {
                eff: None,
                op: x(),
                args: vec![e.clone()],
            },
        ),
        (
            "an argument of an operation",
            E::Perform {
                eff: None,
                op: x(),
                effect_key: None,
                args: vec![e.clone()],
            },
        ),
        ("a handled body", handle(b(), E::IntLit(1), one())),
        ("an arm of a handler", handle(one(), e.clone(), one())),
        ("the return of a handler", handle(one(), E::IntLit(1), b())),
        ("resume", E::Resume(b())),
        (
            "the condition of a loop",
            E::While {
                cond: b(),
                body: one(),
            },
        ),
        (
            "the body of a loop",
            E::While {
                cond: one(),
                body: b(),
            },
        ),
        ("throw", E::Throw(b())),
        ("a tried body", catch(b(), one())),
        ("a catch", catch(one(), b())),
        (
            "a record",
            E::RecordMake {
                fields: vec![(x(), e.clone())],
            },
        ),
        (
            "a read record",
            E::RecordGet {
                record: b(),
                label: x(),
            },
        ),
        ("a changed record", record_set(b(), one())),
        ("a new value of a record", record_set(one(), b())),
    ]
}

fn wrong_call(name: &str, got: usize, takes: usize) -> Result<(), String> {
    Err(format!(
        "func 'main' calls '{name}' with {got} argument(s), but it takes {takes}"
    ))
}

/// Makes modules from a seed. The call number `wrong` gets one argument too many or too few;
/// everything else depends on the seed only.
struct Gen {
    state: u64,
    calls: usize,
    wrong: Option<(usize, bool)>,
}

impl Gen {
    fn next(&mut self, below: usize) -> usize {
        // SplitMix64
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % below as u64) as usize
    }

    fn expr(&mut self, depth: usize) -> E {
        if depth == 0 {
            return E::IntLit(1);
        }
        match self.next(3) {
            0 => {
                let inner = self.expr(depth - 1);
                let mut all = places(&E::Var("hole".to_owned()));
                let at = self.next(all.len());
                fill(&mut all.swap_remove(at).1, inner)
            }
            _ => {
                let takes = self.next(4);
                let mut args: Vec<E> = (0..takes).map(|_| self.expr(depth - 1)).collect();
                if let Some((at, more)) = self.wrong
                    && at == self.calls
                {
                    if more || args.is_empty() {
                        args.push(E::IntLit(1));
                    } else {
                        args.pop();
                    }
                }
                self.calls += 1;
                E::App {
                    func: format!("f{takes}"),
                    args,
                    is_tail: false,
                }
            }
        }
    }
}

/// Binds the hole of a place: `let hole = inner in place`.
fn fill(place: &mut E, inner: E) -> E {
    E::Let {
        name: "hole".to_owned(),
        value: boxed(inner),
        body: boxed(std::mem::replace(place, E::UnitLit)),
        purity: None,
    }
}

#[test]
fn adr0294_i1_direct_calls_pass_every_argument() {
    for takes in 0..4 {
        let name = format!("f{takes}");
        for got in 0..5 {
            let want = if got == takes {
                Ok(())
            } else {
                wrong_call(&name, got, takes)
            };
            for (place, body) in places(&call(&name, got)) {
                assert_eq!(module(body).validate(), want, "{name}, {got}, in {place}");
            }
        }
    }
    // The compiler stops with the same message.
    let err = lower_frontend_core(&module(call("f2", 1))).expect_err("one argument is missing");
    assert!(
        err.to_string()
            .contains("func 'main' calls 'f2' with 1 argument(s), but it takes 2"),
        "{err}"
    );

    // An erased parameter counts: the calls lose it after the validation.
    let mut erased = module(call("f2", 2));
    erased.funcs[2].erased_params.insert(0);
    assert_eq!(erased.validate(), Ok(()));
    lower_frontend_core(&erased).expect("lower a call with an erased argument");
    erased.funcs[4].body = call("f2", 1);
    assert_eq!(erased.validate(), wrong_call("f2", 1, 2));

    // The function of another module is known only after both are linked.
    let mut caller = module(call("f2", 3));
    let callees: Vec<_> = caller.funcs.drain(..4).collect();
    assert_eq!(caller.validate_structural(), Ok(()));
    assert_eq!(caller.validate(), Ok(()));
    caller.funcs.extend(callees);
    assert_eq!(caller.validate(), wrong_call("f2", 3, 2));

    // One argument less or more in any call of a module is found.
    let mut found = 0;
    for seed in 0..200 {
        let make = |wrong| {
            let mut g = Gen {
                state: seed,
                calls: 0,
                wrong,
            };
            let body = g.expr(5);
            (module(body), g.calls)
        };
        let (valid, calls) = make(None);
        assert_eq!(valid.validate(), Ok(()), "seed {seed}");
        for at in 0..calls {
            for more in [false, true] {
                let err = make(Some((at, more)))
                    .0
                    .validate()
                    .expect_err("a call has a wrong number of arguments");
                assert!(err.contains("argument(s), but it takes"), "{err}");
                found += 1;
            }
        }
    }
    assert!(found > 1000, "{found} wrong calls");
}

#[test]
fn adr0294_i2_closures_do_not_capture_too_much() {
    for takes in 0..4 {
        let name = format!("f{takes}");
        for got in 0..5 {
            let want = if got <= takes {
                Ok(())
            } else {
                Err(format!(
                    "func 'main' captures {got} value(s) for '{name}', but it takes {takes}"
                ))
            };
            for (place, body) in places(&closure(&name, got)) {
                assert_eq!(module(body).validate(), want, "{name}, {got}, in {place}");
            }
        }
    }
    assert_eq!(
        module(closure("missing", 0)).validate(),
        Err("unknown closure target 'missing'".to_owned())
    );
}

#[test]
fn adr0294_i3_valid_modules_are_unchanged() {
    // What the validation does not know, it leaves to the later stages, as before.
    assert_eq!(module(call("missing", 3)).validate(), Ok(()));
    let call_closure = |args| E::CallClosure {
        closure: boxed(closure("f3", 1)),
        args: vec![E::IntLit(1); args],
        is_tail: false,
    };
    for args in 0..5 {
        assert_eq!(module(call_closure(args)).validate(), Ok(()));
    }

    // The arguments of a valid call reach the lowered program in their order.
    let args = vec![E::IntLit(11), E::IntLit(22), E::IntLit(33)];
    let program = lower_frontend_core(&module(E::App {
        func: "f3".to_owned(),
        args,
        is_tail: false,
    }))
    .expect("lower a valid module");
    let dump = format!("{program:?}");
    let at = |n: &str| dump.find(n).unwrap_or_else(|| panic!("{n} in {dump}"));
    assert!(at("IntLit(11)") < at("IntLit(22)") && at("IntLit(22)") < at("IntLit(33)"));
}
