//! Root ADR 0264: a trampoline writes its cells in one fixed place, and what the cells carry
//! reaches the functions that it calls.

#[path = "rc_support/closure_loops.rs"]
mod closure_loops;
mod rc_support;

use closure_loops::*;
use mimoid::frontend_ir::{FrontendExpr, FrontendFunc, FrontendHostEffect, Purity};
use mimoid::mssa::{SsaProgram, bounce_slot_bytes, lower_trampolines};
use mimoid::{ConcurrencyMode, OptimizationStats, TailCallMode, TargetTriple};
use rc_support::*;

/// The mSSA that a single-threaded WebAssembly module is made from.
fn lowered(funcs: Vec<FrontendFunc>, tail: TailCallMode) -> SsaProgram {
    let mut ssa = counted_ssa(&module(funcs), false);
    ssa.closure_cycles.bounce_slot = true;
    lower_trampolines(
        &mut ssa,
        TargetTriple::Wasm32UnknownUnknown,
        tail,
        false,
        &mut OptimizationStats::default(),
    );
    ssa
}

/// Two functions that tail-call each other `n` times and allocate nothing themselves.
fn ping_pong() -> Vec<FrontendFunc> {
    let half = |name: &str, other: &str| {
        func(
            name,
            false,
            &[("n", Scalar), ("acc", Scalar)],
            Scalar,
            if_(
                zero("n"),
                var("acc"),
                tail_call(other, vec![dec("n"), add(var("acc"), int(1))]),
            ),
        )
    };
    vec![
        half("ping", "pong"),
        half("pong", "ping"),
        go(call("ping", vec![var("n"), int(0)])),
    ]
}

#[test]
fn adr0264_i1_rounds_do_not_allocate_cells() {
    let module = module(ping_pong());
    // A large block comes from memory that nothing has used yet, so its address tells how much
    // the loop has allocated.
    let used = |n: i64, threads| {
        let mut used = 0;
        with_modes(TailCallMode::PlainCall, threads, || {
            let body = format!(
                "const top = async (n) => {{\n  \
                 const m = (await WebAssembly.instantiate(wasm, {{}})).instance.exports;\n  \
                 if (n >= 0n && m.go(n) !== n) throw new Error('wrong value');\n  \
                 return Number(m.__mimoid_alloc(1024));\n}};\n\
                 console.log(await top({n}n) - await top(-1n));\n"
            );
            let out = run_with_js(&module, false, &body, "adr0264");
            used = out.trim().parse().expect("a number of bytes");
        });
        used
    };
    for n in [0, 1, LONG] {
        assert_eq!(used(n, ConcurrencyMode::SingleThread), 0, "{n} rounds");
    }
    // The other setting shows that the test sees the cells.
    assert!(used(LONG, ConcurrencyMode::MultiThread) > 0);
}

/// `count` around another loop: `next_outer` adds `inner` in every round. The inner loop returns
/// `base` at its end.
fn nested(base: E, inner: E) -> Vec<FrontendFunc> {
    let mut funcs = count(Unknown, base);
    for mut f in count(Unknown, var("z")) {
        if f.name == "prev" {
            continue;
        }
        f.name = format!("{}_outer", f.name);
        f.body = match f.name.as_str() {
            "count_outer" => tail_call(
                "maybe_outer",
                vec![
                    var("acc"),
                    closure("next_outer", vec![var("acc")]),
                    call("prev", vec![var("n")]),
                ],
            ),
            "next_outer" => tail_call(
                "count_outer",
                vec![add(var("acc"), inner.clone()), var("m")],
            ),
            _ => f.body,
        };
        funcs.push(f);
    }
    funcs
}

/// The outer loop starts from a value that needs a heap block.
fn outer() -> E {
    let start = call("opaque", vec![int(WIDE)]);
    sub(call("count_outer", vec![start, var("n")]), int(WIDE))
}

#[test]
fn adr0264_i2_loops_inside_a_loop_keep_their_arguments() {
    let small = call("count", vec![int(0), int(3)]);
    let mut funcs = nested(var("z"), small);
    funcs.push(go(outer()));
    check("inner loop", funcs, &[(0, 0), (3, 9), (20_000, 60_000)]);

    let throw = || FrontendExpr::Throw(Box::new(int(7)));
    let catch = |body: E| FrontendExpr::TryCatch {
        body: Box::new(body),
        catch_var: "e".to_owned(),
        handler: Box::new(var("e")),
    };
    let wide = || call("count", vec![call("opaque", vec![int(WIDE)]), int(3)]);
    let mut funcs = nested(throw(), catch(wide()));
    funcs.push(go(outer()));
    check(
        "inner loop throws",
        funcs,
        &[(0, 0), (3, 21), (20_000, 140_000)],
    );

    let mut funcs = nested(throw(), wide());
    funcs.push(go(catch(outer())));
    check(
        "inner loop throws out",
        funcs,
        &[(0, 0), (3, 7), (20_000, 7)],
    );
}

#[test]
fn adr0264_i2_borrowed_arguments_are_released() {
    // Both functions only read `p`, so they borrow it.
    let half = |name: &str, other: &str| {
        let first = split(var("p"), &["a", "b"], add(var("a"), var("b")));
        func(
            name,
            false,
            &[("n", Unknown), ("p", HeapPtr)],
            Unknown,
            if_(zero("n"), first, tail_call(other, vec![dec("n"), var("p")])),
        )
    };
    let fresh = |name: &str, other: &str| {
        // A new pair in every round: the cell holds the only reference to it.
        let pair = split(
            var("p"),
            &["a", "b"],
            con(2, vec![add(var("a"), int(1)), var("b")]),
        );
        func(
            name,
            false,
            &[("n", Unknown), ("p", HeapPtr)],
            Unknown,
            if_(
                zero("n"),
                split(var("p"), &["a", "b"], var("a")),
                tail_call(other, vec![dec("n"), pair]),
            ),
        )
    };
    let start = || con(2, vec![call("opaque", vec![int(1)]), int(2)]);
    let same = vec![
        half("ping", "pong"),
        half("pong", "ping"),
        go(call("ping", vec![var("n"), start()])),
    ];
    let program = lowered(same.clone(), TailCallMode::PlainCall);
    // The function that drops what `ping` borrows is only there if `ping` borrows.
    assert!(
        program
            .funcs
            .iter()
            .any(|f| f.name == "ping__1tramp_step__own"),
        "{program}"
    );
    check("the same pair", same, &[(0, 3), (3, 3), (LONG, 3)]);
    let new = vec![
        fresh("ping", "pong"),
        fresh("pong", "ping"),
        go(call("ping", vec![var("n"), start()])),
    ];
    check("new pairs", new, &[(0, 1), (3, 4), (LONG, LONG + 1)]);
}

#[test]
fn adr0264_i2_arguments_of_every_number() {
    // The number of arguments goes from one to more than any target has registers for. The last
    // tail call has no argument at all.
    for extra in 0..=10 {
        let names: Vec<String> = (0..extra).map(|i| format!("a{i}")).collect();
        let half = |name: &str, other: &str| {
            let mut params = vec![("n", Unknown)];
            params.extend(names.iter().map(|a| (a.as_str(), Unknown)));
            // The arguments move by one place, so that a wrong order changes the value.
            let mut args = vec![dec("n")];
            args.extend(
                names
                    .iter()
                    .cycle()
                    .skip(1)
                    .take(extra)
                    .map(|a| add(var(a), int(1))),
            );
            let end = match names.first() {
                Some(a) => sub(var(a), int(WIDE)),
                None => tail_call("end", vec![]),
            };
            func(
                name,
                false,
                &params,
                Unknown,
                if_(zero("n"), end, tail_call(other, args)),
            )
        };
        let mut start = vec![var("n")];
        start.extend((0..extra).map(|i| add(call("opaque", vec![int(WIDE)]), int(100 * i as i64))));
        let funcs = vec![
            half("ping", "pong"),
            half("pong", "ping"),
            func("end", false, &[], Unknown, int(5)),
            go(call("ping", start)),
        ];
        let want = |n: i64| match extra as i64 {
            0 => 5,
            extra => n + 100 * (n % extra),
        };
        check(
            &format!("{} arguments", extra + 1),
            funcs,
            &[(0, want(0)), (3, want(3)), (1000, want(1000))],
        );
    }
}

#[test]
fn adr0264_i2_host_calls_back_into_a_loop() {
    // Every round of the outer loop asks the host, which runs the inner loop of the same module.
    let host = FrontendExpr::Perform {
        eff: Some("Host".to_owned()),
        op: "back".to_owned(),
        effect_key: None,
        args: vec![var("m")],
    };
    let mut funcs = nested(var("z"), host);
    funcs.push(go(outer()));
    funcs.push(func(
        "inner",
        true,
        &[("n", Scalar)],
        Scalar,
        call("count", vec![int(0), var("n")]),
    ));
    let mut module = module(funcs);
    module.host_effects.push(FrontendHostEffect {
        eff: Some("Host".to_owned()),
        op: "back".to_owned(),
        params: vec![Scalar],
        ret: Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some("host".to_owned()),
        import_name: Some("back".to_owned()),
        metered: false,
    });
    let c_src = "#include <stdint.h>\n#include <stdio.h>\n\
        int64_t go(int64_t);\nint64_t inner(int64_t);\nint64_t __mimoid_heap_in_use(void);\n\
        void __mimoid_set_host_ctx(void *, void *);\n\
        static int64_t back(void *ctx, int64_t op, const int64_t *argv, int64_t argc, \
        int64_t *cost, int64_t *err) {\n  *cost = 0;\n  *err = 0;\n  return inner(argv[0]);\n}\n\
        int main(void) {\n  __mimoid_set_host_ctx(0, (void *)back);\n  \
        int64_t before = __mimoid_heap_in_use();\n  long long v = go(300);\n  \
        printf(\"%lld %lld\\n\", v, (long long)(__mimoid_heap_in_use() - before));\n  \
        return 0;\n}\n";
    let js = "const before = BigInt(ex.__mimoid_heap_in_use());\nconst v = ex.go(300n);\n\
        console.log(`${v} ${BigInt(ex.__mimoid_heap_in_use()) - before}`);\n";
    let imports = "{ host: { back: (n) => ex.inner(n) } }";
    // 0 + 1 + ... + 299
    let want = "44850 0";
    for tail in [TailCallMode::ReturnCall, TailCallMode::PlainCall] {
        for optimize in [false, true] {
            with_modes(tail, ConcurrencyMode::SingleThread, || {
                let at = format!("{tail:?}, optimize {optimize}");
                let wasm = run_with_js_imports(&module, optimize, imports, js, "adr0264");
                assert_eq!(wasm.trim(), want, "{at}, wasm");
                if let Some(native) = run_with_c(&module, optimize, c_src, "adr0264") {
                    assert_eq!(native.trim(), want, "{at}, native");
                }
            });
        }
    }
}

#[test]
fn adr0264_i3_large_bodies_are_written_once() {
    const MARK: i64 = 987_654;
    // `next` with `extra` more additions, and how often its body is in the output.
    let build = |extra: usize| {
        let mut funcs = count(Unknown, var("z"));
        for f in &mut funcs {
            if f.name == "next" {
                let mut acc = add(var("acc"), int(MARK));
                for _ in 0..extra {
                    acc = call("opaque", vec![acc]);
                }
                f.body = tail_call("count", vec![acc, var("m")]);
            }
        }
        funcs.push(go(run_count()));
        let program = lowered(funcs, TailCallMode::ReturnCall);
        let sizes: Vec<usize> = program
            .funcs
            .iter()
            .filter(|f| format!("{:?}", f.blocks).contains(&MARK.to_string()))
            .map(|f| f.blocks.iter().map(|b| b.insts.len() + 1).sum())
            .collect();
        sizes
    };
    let mut seen = Vec::new();
    for extra in 0..40 {
        let sizes = build(extra);
        seen.push(sizes.len());
        if sizes.len() == 2 && build(extra + 1).len() == 1 {
            assert!(sizes.contains(&30), "{sizes:?}");
        }
    }
    assert!(seen.is_sorted_by(|a, b| a >= b), "{seen:?}");
    assert_eq!((seen.first(), seen.last()), (Some(&2), Some(&1)));
}

#[test]
fn adr0264_i4_programs_without_trampolines_do_not_change() {
    // `return_call` runs this loop without a trampoline. The bytes of such modules are compared in
    // `symbol_interning_speed_adr0031.rs`.
    let plain = lowered(ping_pong(), TailCallMode::ReturnCall);
    assert_eq!(bounce_slot_bytes(&plain), None);
    let trampoline = lowered(ping_pong(), TailCallMode::PlainCall);
    assert_eq!(bounce_slot_bytes(&trampoline), Some(24 + 8 * 2));
}
