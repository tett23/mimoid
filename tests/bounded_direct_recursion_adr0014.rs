use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{IntKind, PrimOp};
use mimoid::{CompileOptions, EmitKind, TailCallMode, TargetTriple, compile_mcore_binary};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const DIRECT_DEPTH_LIMIT: i64 = 64;

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0014_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn host_native_target() -> Option<TargetTriple> {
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

fn run_obj_with_cc(obj_bytes: &[u8], c_src: &str, cc_flags: &[&str], tag: &str) -> String {
    let dir = temp_dir(tag);
    let obj_path = dir.join("prog.o");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&obj_path, obj_bytes).expect("write obj");
    fs::write(&c_path, c_src).expect("write driver.c");

    let mut cmd = Command::new("cc");
    for flag in cc_flags {
        cmd.arg(flag);
    }
    let cc_out = cmd
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}, flags={cc_flags:?}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let run_out = Command::new(&exe_path).output().expect("execute runner");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "native execution failed ({tag}, flags={cc_flags:?}): status={:?}, stdout={}, stderr={}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn run_node_wasm_if_available(wasm: &[u8], expr: &str, expected: i64) {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let dir = temp_dir("node");
    let wasm_path = dir.join("mod.wasm");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let script = format!(
        "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
         if(!WebAssembly.validate(b))throw new Error('invalid wasm');\
         WebAssembly.instantiate(b).then(({{instance}})=>{{const r=instance.exports.{expr};\
         if(r!=={expected}n)throw new Error('got '+r+' expected {expected}');}});"
    );
    let out = Command::new("node")
        .arg("-e")
        .arg(&script)
        .arg(&wasm_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node wasm execution failed for {expr}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn make_func(
    name: &str,
    is_pub: bool,
    params: &[(&str, ValType)],
    ret_type: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, t)| *t).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn bounded_test_module() -> FrontendCoreModule {
    let funcs = vec![
        // sum_non_tail(n) = if n <= 0 then 0 else n + sum_non_tail(n - 1)
        make_func(
            "sum_non_tail",
            true,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("n".to_owned()),
                        FrontendExpr::App {
                            func: "sum_non_tail".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // fib(n) = if n <= 1 then n else fib(n - 1) + fib(n - 2)
        make_func(
            "fib",
            true,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                }),
                then_br: Box::new(FrontendExpr::Var("n".to_owned())),
                else_br: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::App {
                            func: "fib".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                        FrontendExpr::App {
                            func: "fib".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(2),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // mk_tree(d) = if d <= 0 then Leaf(2) else Node(mk_tree(d-1), mk_tree(d-1))
        make_func(
            "mk_tree",
            false,
            &[("d", ValType::Scalar)],
            ValType::HeapPtr,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("d".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::MakeCon {
                    tag: 0,
                    ctor_name: "Leaf".to_owned(),
                    fields: vec![FrontendExpr::IntLit(2)],
                }),
                else_br: Box::new(FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Node".to_owned(),
                    fields: vec![
                        FrontendExpr::App {
                            func: "mk_tree".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("d".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                        FrontendExpr::App {
                            func: "mk_tree".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("d".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // flip_tree(t) = case t of Leaf(x) -> Leaf(x) | Node(l, r) -> Node(flip_tree(r), flip_tree(l))
        make_func(
            "flip_tree",
            false,
            &[("t", ValType::HeapPtr)],
            ValType::HeapPtr,
            FrontendExpr::Case {
                scrutinee: Box::new(FrontendExpr::Var("t".to_owned())),
                alts: vec![
                    FrontendAlt {
                        tag: 0,
                        ctor_name: "Leaf".to_owned(),
                        bindings: vec!["x".to_owned()],
                        body: FrontendExpr::MakeCon {
                            tag: 0,
                            ctor_name: "Leaf".to_owned(),
                            fields: vec![FrontendExpr::Var("x".to_owned())],
                        },
                    },
                    FrontendAlt {
                        tag: 1,
                        ctor_name: "Node".to_owned(),
                        bindings: vec!["l".to_owned(), "r".to_owned()],
                        body: FrontendExpr::MakeCon {
                            tag: 1,
                            ctor_name: "Node".to_owned(),
                            fields: vec![
                                FrontendExpr::App {
                                    func: "flip_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("r".to_owned())],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "flip_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("l".to_owned())],
                                    is_tail: false,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            },
        ),
        // sum_tree(t) = case t of Leaf(x) -> x | Node(l, r) -> sum_tree(l) + sum_tree(r)
        make_func(
            "sum_tree",
            false,
            &[("t", ValType::HeapPtr)],
            ValType::Scalar,
            FrontendExpr::Case {
                scrutinee: Box::new(FrontendExpr::Var("t".to_owned())),
                alts: vec![
                    FrontendAlt {
                        tag: 0,
                        ctor_name: "Leaf".to_owned(),
                        bindings: vec!["x".to_owned()],
                        body: FrontendExpr::Var("x".to_owned()),
                    },
                    FrontendAlt {
                        tag: 1,
                        ctor_name: "Node".to_owned(),
                        bindings: vec!["l".to_owned(), "r".to_owned()],
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::App {
                                    func: "sum_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("l".to_owned())],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "sum_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("r".to_owned())],
                                    is_tail: false,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            },
        ),
        // tree_bench(d) = sum_tree(flip_tree(mk_tree(d)))
        make_func(
            "tree_bench",
            true,
            &[("d", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::App {
                func: "sum_tree".to_owned(),
                args: vec![FrontendExpr::App {
                    func: "flip_tree".to_owned(),
                    args: vec![FrontendExpr::App {
                        func: "mk_tree".to_owned(),
                        args: vec![FrontendExpr::Var("d".to_owned())],
                        is_tail: false,
                    }],
                    is_tail: false,
                }],
                is_tail: false,
            },
        ),
        // mutual_non_tail(n): f_nt(n) = if n <= 0 then 0 else 1 + g_nt(n - 1)
        //                     g_nt(n) = if n <= 0 then 0 else 2 + f_nt(n - 1)
        make_func(
            "f_nt",
            true,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::IntLit(1),
                        FrontendExpr::App {
                            func: "g_nt".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        make_func(
            "g_nt",
            false,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::IntLit(2),
                        FrontendExpr::App {
                            func: "f_nt".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // sum_acc(n, acc) = if n <= 0 then acc else sum_acc(n - 1, acc + n)
        make_func(
            "sum_acc",
            true,
            &[("n", ValType::Scalar), ("acc", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                else_br: Box::new(FrontendExpr::App {
                    func: "sum_acc".to_owned(),
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("acc".to_owned()),
                                FrontendExpr::Var("n".to_owned()),
                            ],
                        },
                    ],
                    is_tail: true,
                }),
            },
        ),
    ];

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0014-test".to_owned()),
        ctors: vec![
            FrontendCtor {
                name: "Leaf".to_owned(),
                tag: 0,
                arity: 1,
                field_names: vec!["val".to_owned()],
                field_types: vec![ValType::Scalar],
            },
            FrontendCtor {
                name: "Node".to_owned(),
                tag: 1,
                arity: 2,
                field_names: vec!["left".to_owned(), "right".to_owned()],
                field_types: vec![ValType::HeapPtr, ValType::HeapPtr],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

fn tail_only_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0014-tail-only".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            make_func(
                "sum_acc",
                true,
                &[("n", ValType::Scalar), ("acc", ValType::Scalar)],
                ValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Le,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                    else_br: Box::new(FrontendExpr::App {
                        func: "sum_acc".to_owned(),
                        args: vec![
                            FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            },
                            FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("acc".to_owned()),
                                    FrontendExpr::Var("n".to_owned()),
                                ],
                            },
                        ],
                        is_tail: true,
                    }),
                },
            ),
            make_func(
                "is_even",
                true,
                &[("n", ValType::Scalar)],
                ValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(1)),
                    else_br: Box::new(FrontendExpr::App {
                        func: "is_odd".to_owned(),
                        args: vec![FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            ),
            make_func(
                "is_odd",
                false,
                &[("n", ValType::Scalar)],
                ValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(0)),
                    else_br: Box::new(FrontendExpr::App {
                        func: "is_even".to_owned(),
                        args: vec![FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            ),
        ],
    }
}

#[test]
fn adr0014_i1_shallow_non_tail_and_tree_bench_zero_trampoline_allocs() {
    let bin = bounded_test_module().to_binary_bytes();
    let wasm_out =
        compile_mcore_binary(&bin, &CompileOptions::default()).expect("wasm compile succeeds");
    assert!(wasm_out.mcore_ir.contains("__1direct"));
    assert!(wasm_out.mssa_ir.contains("__1direct"));

    run_node_wasm_if_available(&wasm_out.wasm, "sum_non_tail(0n)", 0);
    run_node_wasm_if_available(&wasm_out.wasm, "tree_bench(0n)", 2);
    run_node_wasm_if_available(&wasm_out.wasm, "tree_bench(10n)", 2048);
    run_node_wasm_if_available(&wasm_out.wasm, "fib(20n)", 6765);
    let expected_limit = DIRECT_DEPTH_LIMIT * (DIRECT_DEPTH_LIMIT + 1) / 2;
    run_node_wasm_if_available(
        &wasm_out.wasm,
        &format!("sum_non_tail({DIRECT_DEPTH_LIMIT}n)"),
        expected_limit,
    );

    if let Some(target) = host_native_target() {
        let obj_out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("host obj compile succeeds");

        let driver_c = format!(
            r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int64_t sum_non_tail(int64_t n);
extern int64_t fib(int64_t n);
extern int64_t tree_bench(int64_t d);

#define ARENA_BYTES (64u * 1024u * 1024u)
#define TAG_CLOSURE 0x434C4F53u
#define TAG_TRAMP_MORE 0x54524D52u
#define TAG_TRAMP_PACK 0x54524D50u
#define TAG_TRAMP_DONE 0x54524D44u

static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t allocs = 0;
static uint64_t tramp_or_closure_frees = 0;

void *calloc(size_t n, size_t size) {{
    size_t total = n * size;
    total = (total + 15u) & ~((size_t)15u);
    if (total == 0) total = 16;
    if (arena_off + total > ARENA_BYTES) abort();
    void *ptr = (void *)&arena[arena_off];
    arena_off += total;
    allocs += 1;
    memset(ptr, 0, total);
    return ptr;
}}

void free(void *ptr) {{
    if (!ptr) return;
    uint32_t tag = *(uint32_t *)ptr;
    if (tag == TAG_CLOSURE || tag == TAG_TRAMP_MORE || tag == TAG_TRAMP_PACK || tag == TAG_TRAMP_DONE) {{
        tramp_or_closure_frees += 1;
    }}
}}

int main(void) {{
    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_zero = sum_non_tail(0);
    uint64_t alloc_zero = allocs;

    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_fib = fib(20);
    uint64_t alloc_fib = allocs;

    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_50 = sum_non_tail(50);
    uint64_t alloc_50 = allocs;

    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_limit = sum_non_tail({DIRECT_DEPTH_LIMIT});
    uint64_t alloc_limit = allocs;

    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_tree0 = tree_bench(0);
    uint64_t alloc_tree0 = allocs;
    uint64_t tramp_tree0 = tramp_or_closure_frees;

    allocs = 0; tramp_or_closure_frees = 0;
    int64_t r_tree10 = tree_bench(10);
    uint64_t alloc_tree10 = allocs;
    uint64_t tramp_tree10 = tramp_or_closure_frees;

    printf("%lld:%llu %lld:%llu %lld:%llu %lld:%llu %lld:%llu:%llu %lld:%llu:%llu\n",
        (long long)r_zero, (unsigned long long)alloc_zero,
        (long long)r_fib, (unsigned long long)alloc_fib,
        (long long)r_50, (unsigned long long)alloc_50,
        (long long)r_limit, (unsigned long long)alloc_limit,
        (long long)r_tree0, (unsigned long long)alloc_tree0, (unsigned long long)tramp_tree0,
        (long long)r_tree10, (unsigned long long)alloc_tree10, (unsigned long long)tramp_tree10);
    return 0;
}}
"#
        );
        let stdout = run_obj_with_cc(&obj_out.artifact, &driver_c, &["-O2"], "i1_allocs");
        let parts: Vec<&str> = stdout.trim().split(' ').collect();
        assert_eq!(parts.len(), 6, "unexpected stdout: {stdout}");
        assert_eq!(parts[0], "0:0", "sum_non_tail(0) must have 0 allocs");
        assert_eq!(parts[1], "6765:0", "fib(20) must have 0 allocs");
        assert_eq!(parts[2], "1275:0", "sum_non_tail(50) must have 0 allocs");
        let lim: Vec<u64> = parts[3]
            .split(':')
            .map(|s| s.parse().expect("parse limit"))
            .collect();
        assert_eq!(lim[0], expected_limit as u64);
        assert!(
            lim[1] <= 8,
            "sum_non_tail(DIRECT_DEPTH_LIMIT) boundary must allocate at most leaf transition, got {}",
            lim[1]
        );
        let t0: Vec<u64> = parts[4]
            .split(':')
            .map(|s| s.parse().expect("parse t0"))
            .collect();
        assert_eq!(t0[0], 2);
        assert!(t0[1] <= 2, "tree_bench(0) allocs too high: {}", t0[1]);
        assert_eq!(
            t0[2], 0,
            "tree_bench(0) must have 0 trampoline/closure frees"
        );

        let t10: Vec<u64> = parts[5]
            .split(':')
            .map(|s| s.parse().expect("parse t10"))
            .collect();
        assert_eq!(t10[0], 2048);
        assert!(
            t10[1] <= 4094,
            "tree_bench(10) must only allocate tree nodes (<= 4094), got {}",
            t10[1]
        );
        assert_eq!(
            t10[2], 0,
            "tree_bench(10) must have 0 trampoline/closure allocations"
        );
    }
}

#[test]
fn adr0014_i2_deep_non_tail_and_mutual_fallback_to_cps_trampoline() {
    let bin = bounded_test_module().to_binary_bytes();
    let wasm_out =
        compile_mcore_binary(&bin, &CompileOptions::default()).expect("wasm compile succeeds");
    assert!(wasm_out.stats.cps_functions_converted >= 6);
    assert!(wasm_out.stats.trampolines_lowered >= 1);

    let over_limit = DIRECT_DEPTH_LIMIT + 1;
    let expected_over = over_limit * (over_limit + 1) / 2;
    run_node_wasm_if_available(
        &wasm_out.wasm,
        &format!("sum_non_tail({over_limit}n)"),
        expected_over,
    );
    run_node_wasm_if_available(&wasm_out.wasm, "sum_non_tail(100000n)", 5_000_050_000);
    run_node_wasm_if_available(&wasm_out.wasm, "f_nt(50000n)", 75_000);

    if let Some(target) = host_native_target() {
        let obj_out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("host obj compile succeeds");
        let driver_c = format!(
            r#"
#include <stdint.h>
#include <stdio.h>

extern int64_t sum_non_tail(int64_t n);
extern int64_t f_nt(int64_t n);

int main(void) {{
    printf("%lld %lld %lld\n",
        (long long)sum_non_tail({over_limit}),
        (long long)sum_non_tail(100000),
        (long long)f_nt(50000));
    return 0;
}}
"#
        );
        let stdout = run_obj_with_cc(&obj_out.artifact, &driver_c, &["-O2"], "i2_deep");
        assert_eq!(stdout.trim(), format!("{expected_over} 5000050000 75000"));
    }
}

#[test]
fn adr0014_i3_tail_recursion_keeps_zero_cps_and_no_depth_counter() {
    let bin = tail_only_module().to_binary_bytes();
    let out = compile_mcore_binary(&bin, &CompileOptions::default()).expect("tail-only compiles");
    assert_eq!(out.stats.cps_functions_converted, 0);
    assert_eq!(out.stats.trampolines_lowered, 0);
    assert!(out.stats.loops_lowered >= 1);
    assert!(!out.mcore_ir.contains("__1direct"));
    assert!(!out.mcore_ir.contains("__depth_rem"));
    assert!(!out.mssa_ir.contains("__1direct"));
    assert!(!out.mssa_ir.contains("__depth_rem"));

    run_node_wasm_if_available(&out.wasm, "sum_acc(100000n, 0n)", 5_000_050_000);
    run_node_wasm_if_available(&out.wasm, "is_even(100000n)", 1);
}

#[test]
fn adr0014_i4_all_targets_compile_and_plain_call_preserves_safety() {
    let bin = bounded_test_module().to_binary_bytes();
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
                mimoid::EmitKind::Obj
            }
            _ => mimoid::EmitKind::Auto,
        };
        let out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("target {} failed: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
    }

    let plain_out = compile_mcore_binary(
        &bin,
        &CompileOptions {
            tail_call_mode: TailCallMode::PlainCall,
            ..CompileOptions::default()
        },
    )
    .expect("plain-call wasm compiles");
    assert!(plain_out.stats.trampolines_lowered >= 1);
    run_node_wasm_if_available(&plain_out.wasm, "tree_bench(10n)", 2048);
    run_node_wasm_if_available(&plain_out.wasm, "sum_non_tail(100000n)", 5_000_050_000);
    run_node_wasm_if_available(&plain_out.wasm, "f_nt(50000n)", 75_000);
    run_node_wasm_if_available(&plain_out.wasm, "sum_acc(100000n, 0n)", 5_000_050_000);
}
