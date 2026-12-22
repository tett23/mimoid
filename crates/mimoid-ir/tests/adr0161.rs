//! ADR 0161: `CycleMode::BlackholeAt` carries a frontend origin through optimization,
//! SSA lowering, and the binary mcore-ir format.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint, MCORE_BIN_FLAG_CAFS_V2,
    MCORE_BIN_FLAG_ORIGINS_V2, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, OriginId,
    RuntimeOrigin, lower_frontend_core,
};
use mimoid_ir::mcore::{
    CoreExpr, OptimizationStats, optimize_core_program_profiled, sink_conditional_thunks,
};
use mimoid_ir::mssa::{SsaInst, SsaProgram, lower_to_ssa_profiled_with_worklist_and_simd};
use std::collections::BTreeSet;

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn force(e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Force(Box::new(e))
}

fn if_(c: FrontendExpr, t: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}

fn func(name: &str, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn module(funcs: Vec<FrontendFunc>, origins: Vec<RuntimeOrigin>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins,
        cafs: Vec::new(),
    }
}

fn origin(msg: &str) -> RuntimeOrigin {
    RuntimeOrigin {
        cyclic_message: msg.to_owned(),
    }
}

/// `helper c = (x = c ? 1 : x; c ? x : 0)` called from `main = helper False`.
/// The helper is inlined into `main` and the thunk is sunk into the `then` branch.
fn cyclic_module(mode: CycleMode) -> FrontendCoreModule {
    let helper = func(
        "helper",
        &["c"],
        FrontendExpr::LetThunk {
            name: "x".to_owned(),
            cycle_mode: mode,
            value: Box::new(if_(var("c"), FrontendExpr::IntLit(1), force(var("x")))),
            body: Box::new(if_(var("c"), force(var("x")), FrontendExpr::IntLit(0))),
        },
    );
    let main = func(
        "main",
        &[],
        FrontendExpr::App {
            func: "helper".to_owned(),
            args: vec![FrontendExpr::BoolLit(false)],
            is_tail: true,
        },
    );
    module(vec![helper, main], vec![origin("cyclic x\n")])
}

fn lower_ssa(m: &FrontendCoreModule) -> SsaProgram {
    let core = lower_frontend_core(m).expect("lower frontend core");
    let (core, mut stats) = optimize_core_program_profiled(core, true, None);
    lower_to_ssa_profiled_with_worklist_and_simd(&core, true, &mut stats, None, true, None)
        .expect("lower to SSA")
}

fn collect_cycle_modes(e: &CoreExpr, out: &mut Vec<CycleMode>) {
    // Debug output names every LetThunk/LetRec mode; parse is unnecessary for the assertions.
    let text = format!("{e:?}");
    for (idx, _) in text.match_indices("BlackholeAt(OriginId(") {
        let rest = &text[idx + "BlackholeAt(OriginId(".len()..];
        let n: u32 = rest[..rest.find(')').expect("closing paren")]
            .parse()
            .expect("origin id");
        out.push(CycleMode::BlackholeAt(OriginId(n)));
    }
}

#[test]
fn adr0161_i4_blackhole_at_survives_optimization() {
    let m = cyclic_module(CycleMode::BlackholeAt(OriginId(0)));

    // Thunk sinking keeps the origin.
    let core = lower_frontend_core(&m).expect("lower frontend core");
    let helper = core
        .funcs
        .iter()
        .find(|f| f.name == "helper")
        .expect("helper");
    let mut stats = OptimizationStats::default();
    let sunk = sink_conditional_thunks(helper.body.clone(), &mut stats);
    let mut modes = Vec::new();
    collect_cycle_modes(&sunk, &mut modes);
    assert_eq!(modes, vec![CycleMode::BlackholeAt(OriginId(0))]);

    // Inlining and the full optimization pipeline keep the origin.
    let (opt, _) = optimize_core_program_profiled(core, true, None);
    let mut modes = Vec::new();
    for f in &opt.funcs {
        collect_cycle_modes(&f.body, &mut modes);
    }
    assert!(!modes.is_empty(), "optimized core lost the thunk: {opt}");
    assert!(
        modes
            .iter()
            .all(|m| *m == CycleMode::BlackholeAt(OriginId(0)))
    );

    // SSA for BlackholeAt is identical to Blackhole, and the lifted thunk records its origin.
    let with_origin = lower_ssa(&m);
    let without_origin = lower_ssa(&cyclic_module(CycleMode::Blackhole));
    assert_eq!(with_origin.to_string(), without_origin.to_string());
    assert!(without_origin.thunk_origins.is_empty());
    let thunk_names: BTreeSet<&str> = with_origin
        .funcs
        .iter()
        .flat_map(|f| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .filter_map(|i| match i {
            SsaInst::AllocThunk { func, .. } => Some(func.as_str()),
            _ => None,
        })
        .collect();
    assert!(!thunk_names.is_empty());
    for name in thunk_names {
        assert_eq!(
            with_origin.thunk_origins.get(name),
            Some(&OriginId(0)),
            "thunk {name} has no origin: {:?}",
            with_origin.thunk_origins
        );
    }
    assert_eq!(with_origin.origins, vec![origin("cyclic x\n")]);
}

#[test]
fn adr0161_i4_i5_binary_roundtrip() {
    // BlackholeAt and origins round-trip through the binary format with the new flag.
    let m = cyclic_module(CycleMode::BlackholeAt(OriginId(0)));
    let bytes = m.to_binary_bytes();
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_eq!(
        u32::from(u16::from_le_bytes([bytes[4], bytes[5]])),
        MCORE_IR_SCHEMA_VERSION_V2
    );
    assert_ne!(flags & MCORE_BIN_FLAG_ORIGINS_V2, 0);
    assert_eq!(flags & MCORE_BIN_FLAG_CAFS_V2, 0);
    let decoded = FrontendCoreModule::from_binary_bytes(&bytes).expect("decode");
    assert_eq!(decoded.origins, m.origins);
    assert_eq!(decoded.funcs, m.funcs);
    assert_eq!(decoded.to_binary_bytes(), bytes);

    // A module without origins and BlackholeAt keeps the previous v1 byte stream.
    let plain = module(
        vec![func(
            "main",
            &[],
            FrontendExpr::LetThunk {
                name: "x".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(FrontendExpr::IntLit(7)),
                body: Box::new(force(var("x"))),
            },
        )],
        Vec::new(),
    );
    // Bytes produced by origin/main (68d88ab) for the same module.
    let expected: &[u8] = &[
        77, 67, 79, 82, 1, 0, 0, 0, 3, 4, 101, 109, 101, 116, 4, 109, 97, 105, 110, 1, 120, 1, 0,
        0, 0, 1, 1, 1, 0, 0, 3, 0, 0, 0, 7, 2, 1, 1, 14, 8, 0, 2,
    ];
    let plain_bytes = plain.to_binary_bytes();
    assert_eq!(plain_bytes, expected, "{plain_bytes:?}");
    assert_eq!(
        FrontendCoreModule::from_binary_bytes(&plain_bytes).expect("decode"),
        plain
    );

    // BlackholeAt without the flag is rejected, and out-of-range origins fail validation.
    let mut forged = bytes.clone();
    let cleared = flags & !MCORE_BIN_FLAG_ORIGINS_V2;
    forged[6..8].copy_from_slice(&cleared.to_le_bytes());
    assert!(FrontendCoreModule::from_binary_bytes(&forged).is_err());
    let mut out_of_range = m.clone();
    out_of_range.origins.clear();
    assert!(out_of_range.validate().is_err());
}
