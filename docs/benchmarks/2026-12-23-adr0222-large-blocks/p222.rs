use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple, TrapMode};
use mimoid_native::emit_native_with_options;


fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        Some(TargetTriple::X86_64PcWindowsMsvc)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some(TargetTriple::X86_64PcWindowsGnu)
    } else {
        None
    }
}
use std::collections::{BTreeMap, BTreeSet};
fn make_func(name: &str, is_pub: bool, params: Vec<usize>, blocks: Vec<SsaBlock>) -> SsaFunc {
    let mut max_vreg = params.iter().copied().max().map_or(0, |m| m + 1);
    for b in &blocks {
        for &p in &b.params {
            max_vreg = max_vreg.max(p + 1);
        }
        for inst in &b.insts {
            match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. }
                | SsaInst::UnOp { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::ExcTake { dst }
                | SsaInst::ThunkYield { dst, .. } => {
                    max_vreg = max_vreg.max(*dst + 1);
                }
                _ => {}
            }
        }
    }
    SsaFunc {
        name: name.to_owned(),
        is_pub,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs: max_vreg,
        vreg_types: vec![ValType::Unknown; max_vreg],
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn prog(funcs: Vec<SsaFunc>) -> SsaProgram {
    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

fn yield_add1_pair(prefix: &str) -> (SsaFunc, SsaFunc) {
    let t_name = format!("__mimoid_thunk_{prefix}");
    let c_name = format!("__mimoid_thunk_{prefix}__cont");
    let thunk = make_func(
        &t_name,
        false,
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::ThunkYield {
                    dst: 2,
                    thunk_self: 0,
                    child: 1,
                    cont_func: c_name.clone(),
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let cont = make_func(
        &c_name,
        false,
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 2, val: 2 },
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Add,
                    lhs: 1,
                    rhs: 2,
                },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    (thunk, cont)
}

fn tail_step_thunk(name: &str) -> SsaFunc {
    make_func(
        name,
        false,
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::Dup { src: 1 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    )
}

fn lib_opts(concurrency: ConcurrencyMode) -> CompileOptions {
    let target = host_target().expect("unsupported host target");
    CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        optimize: false,
        concurrency,
        ..CompileOptions::default()
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[2] == "exe" {
        let mut insts = vec![SsaInst::ConstStr { dst: 0, text: "0123456789abcdef".into() }];
        for i in 1..=6 { insts.push(SsaInst::BinOp { dst: i, op: PrimOp::Append, lhs: i - 1, rhs: i - 1 }); }
        let mut f = make_func("main", true, vec![], vec![SsaBlock { id: 0, params: vec![], insts, term: SsaTerm::Return { val: 6 } }]);
        f.ret_type = ValType::HeapPtr; f.num_vregs = 7; f.vreg_types = vec![ValType::HeapPtr; 7];
        let o = CompileOptions { target: host_target().unwrap(), emit: EmitKind::Exe, ..CompileOptions::default() };
        std::fs::write(&a[1], emit_native_with_options(&prog(vec![f]), &o, &AbiManifest::default()).unwrap()).unwrap();
        return;
    }
    let (t, c) = yield_add1_pair("add1");
    let tail = tail_step_thunk("__mimoid_thunk_tail");
    let id = make_func("run_id", true, vec![0], vec![SsaBlock { id: 0, params: vec![], insts: vec![
        SsaInst::ConstInt { dst: 1, val: 1 }, SsaInst::AllocThunk { dst: 2, func: "__mimoid_thunk_add1".into(), captures: vec![1], result_traced: false },
        SsaInst::Force { dst: 3, src: 2 } ], term: SsaTerm::Return { val: 3 } }]);
    let thunks = a[2] != "plain";
    let p = if thunks { prog(vec![t, c, tail, id]) } else {
        prog(vec![make_func("run_id", true, vec![0], vec![SsaBlock { id: 0, params: vec![], insts: vec![], term: SsaTerm::Return { val: 0 } }])]) };
    let mut o = lib_opts(if a.get(3).is_some_and(|x| x == "mt") { ConcurrencyMode::MultiThread } else { ConcurrencyMode::SingleThread });
    o.optimize = true;
    if a.get(4).is_some_and(|x| x == "limit") { o.limits.heap_limit_bytes = Some(1 << 20); o.limits.metering = MeteringMode::Exact; o.limits.trap_mode = TrapMode::StructuredError; }
    std::fs::write(&a[1], emit_native_with_options(&p, &o, &AbiManifest::default()).unwrap()).unwrap();
}
