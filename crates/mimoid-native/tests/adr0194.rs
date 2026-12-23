//! Root ADR 0194: the single-threaded libraries of every native target import the thread
//! identifier and `abort`; multithreaded ones do not.
//!
//! The runtime checks, which build a Haskell library and call it from C threads, are in
//! `languages/haskell/tests/adr0194.rs`.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::{entry, func, int, library, lower, var};
use mimoid_ir::builtins::ValType;
use mimoid_ir::mssa::ConcurrencyMode;
use mimoid_ir::{AbiManifest, CompileOptions, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;

fn compile_lib(
    target: TargetTriple,
    concurrency: ConcurrencyMode,
    run_stack_bytes: u64,
) -> Vec<u8> {
    let module = library(vec![
        func(
            "add_one",
            &[("n", ValType::SmallInt)],
            ValType::SmallInt,
            var("n"),
        ),
        entry(int(1)),
    ]);
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts.concurrency = concurrency;
    opts.run_stack_bytes = run_stack_bytes;
    let ssa = lower(&module, &opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_native_with_options(&ssa, &opts, &abi).expect("emit native")
}

fn has(bytes: &[u8], name: &str) -> bool {
    let mut needle = name.as_bytes().to_vec();
    needle.push(0);
    bytes.windows(needle.len()).any(|w| w == needle.as_slice())
}

#[test]
fn adr0194_i1_single_thread_libraries_import_thread_id_and_abort() {
    let cases = [
        (TargetTriple::Aarch64AppleDarwin, "_pthread_self", "_abort"),
        (
            TargetTriple::Aarch64UnknownLinuxGnu,
            "pthread_self",
            "abort",
        ),
        (TargetTriple::X86_64UnknownLinuxGnu, "pthread_self", "abort"),
        (
            TargetTriple::X86_64PcWindowsMsvc,
            "GetCurrentThreadId",
            "abort",
        ),
        (
            TargetTriple::X86_64PcWindowsGnu,
            "GetCurrentThreadId",
            "abort",
        ),
    ];
    for (target, tid, abort) in cases {
        for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
            let st = compile_lib(target, ConcurrencyMode::SingleThread, stack);
            assert!(has(&st, tid), "{target:?} {stack}: no `{tid}`");
            assert!(has(&st, abort), "{target:?} {stack}: no `{abort}`");
        }
        let mt = compile_lib(
            target,
            ConcurrencyMode::MultiThread,
            DEFAULT_RUN_STACK_BYTES,
        );
        assert!(!has(&mt, tid), "{target:?}: multithreaded imports `{tid}`");
    }
}
