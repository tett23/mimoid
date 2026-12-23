//! Root ADR 0228: registers of large Wasm functions share locals.

#[path = "support/capped.rs"]
mod capped;
mod rc_support;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::mssa::SsaInst;
use mimoid::{CompileOptions, EmitKind, PrimOp, TargetTriple, ValType, compile_frontend_core};
use rc_support::*;
use std::fs;
use std::process::Command;

const STEPS: u64 = 400;
const BIG: i128 = 1 << 100;

/// `mix(n, a, b)` runs a long chain of additions with branches on `a`, swaps the two values,
/// and calls itself in tail position. The first value needs a heap cell.
fn mix_module() -> FrontendCoreModule {
    let name = |i: u64| format!("v{i}");
    let next = tail_call(
        "mix",
        vec![sub(var("n"), int(1)), var("b"), var(&name(STEPS))],
    );
    let chain = (1..=STEPS).rev().fold(next, |body, i| {
        let previous = || var(&name(i - 1));
        let value = if i % 4 == 0 {
            if_(
                prim(
                    PrimOp::Eq,
                    vec![prim(PrimOp::Mod, vec![var("n"), int(2)]), int(0)],
                ),
                add(previous(), exact(&[i])),
                sub(previous(), exact(&[i + 7])),
            )
        } else {
            add(previous(), exact(&[i]))
        };
        let_(&name(i), value, body)
    });
    let mix = if_(
        prim(PrimOp::Le, vec![var("n"), int(0)]),
        exact_to_small(sub(sub(var("a"), exact_2_100()), add(var("b"), var("b")))),
        let_("v0", var("a"), chain),
    );
    module(vec![
        func(
            "mix",
            false,
            &[("n", Scalar), ("a", SmallInt), ("b", SmallInt)],
            Scalar,
            mix,
        ),
        func(
            "run",
            true,
            &[("n", Scalar)],
            Scalar,
            call(
                "mix",
                vec![var("n"), exact_2_100(), exact_from_small(var("n"))],
            ),
        ),
    ])
}

/// `n` is even, so that the large value ends in `a`.
fn mix_value(n: i64) -> i64 {
    assert_eq!(n % 2, 0);
    let (mut a, mut b) = (BIG, i128::from(n));
    for round in (1..=n).rev() {
        let v = (1..=i128::from(STEPS)).fold(a, |v, i| {
            if i % 4 == 0 && round % 2 != 0 {
                v - (i + 7)
            } else {
                v + i
            }
        });
        (a, b) = (b, v);
    }
    i64::try_from(a - BIG - 2 * b).expect("the result fits")
}

/// Registers times blocks and counted values, as the Wasm backend counts them.
fn product(module: &FrontendCoreModule, optimize: bool) -> usize {
    let ssa = counted_ssa(module, optimize);
    ssa.funcs
        .iter()
        .map(|f| {
            let tests = insts(f)
                .filter(|inst| match inst {
                    SsaInst::Dup { src } | SsaInst::Drop { src } => matches!(
                        f.vreg_types.get(*src),
                        None | Some(ValType::SmallInt | ValType::Unknown)
                    ),
                    _ => false,
                })
                .count();
            f.num_vregs * (f.blocks.len() + tests)
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn adr0228_i1_large_functions_match_native() {
    let module = mix_module();
    let expected: Vec<String> = [0, 2, 6].map(|n| mix_value(n).to_string()).to_vec();
    for optimize in [true, false] {
        let product = product(&module, optimize);
        assert!(product > 1 << 20, "optimize={optimize}: {product}");

        let options = CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            optimize,
            ..CompileOptions::for_embedding()
        };
        let compile = || {
            compile_frontend_core(&module, &options)
                .expect("compile to wasm")
                .artifact
        };
        let wasm = compile();
        assert_eq!(wasm, compile(), "the output changed (I5)");
        let dir = TempDir::new("adr0228_i1");
        fs::write(dir.0.join("m.wasm"), &wasm).expect("write wasm");
        let script = "const m = new WebAssembly.Module(require('fs').readFileSync(process.argv[1]));\
                      const { run, __mimoid_heap_in_use: heap } = new WebAssembly.Instance(m).exports;\
                      const before = heap();\
                      console.log([0n, 2n, 6n].map(run).join(' '), String(heap() - before));";
        let (out, _) = capped::output_below(
            Command::new("node")
                .args(["-e", script])
                .arg(dir.0.join("m.wasm")),
            1000,
        );
        let from_wasm = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let errors = String::from_utf8_lossy(&out.stderr);
        let wanted = format!("{} 0", expected.join(" "));
        assert_eq!(from_wasm, wanted, "wasm optimize={optimize} {errors}");

        let c_src = "#include <stdint.h>\n#include <stdio.h>\nint64_t run(int64_t);\n\
                     int main(void) { printf(\"%lld %lld %lld\", (long long)run(0),\n\
                     (long long)run(2), (long long)run(6)); return 0; }\n";
        if let Some(native) = run_with_c(&module, optimize, c_src, "adr0228_i1") {
            assert_eq!(native, expected.join(" "), "native optimize={optimize}");
        }
    }
}
