#![no_main]

use arbitrary::{Arbitrary, Result as ArbResult, Unstructured};
use libfuzzer_sys::fuzz_target;
use mimoid::frontend_ir::{
    BuiltinKind, ConstraintPred, CycleMode, FrontendAlt, FrontendBuiltin, FrontendCoreModule,
    FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler, FrontendHostEffect,
    FrontendRecBinding, FrontendValType, HandlerKind, IntKind, MCORE_IR_SCHEMA_VERSION,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity, parse_frontend_core_binary,
};
use mimoid::{
    CompileErrorKind, CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits,
    TargetTriple, TrapMode, compile_frontend_core, compile_frontend_cores, link_frontend_modules,
};
use std::collections::BTreeSet;

const MAX_EXPR_GEN_DEPTH: usize = 5;

const IDENT_POOL: &[&str] = &[
    "main", "f0", "f1", "x", "y", "z", "k", "j0", "C0", "C1", "eff", "op", "div", "s",
];

fn arb_ident(u: &mut Unstructured<'_>) -> ArbResult<String> {
    let idx: usize = u.int_in_range(0..=IDENT_POOL.len())?;
    if idx < IDENT_POOL.len() {
        Ok(IDENT_POOL[idx].to_owned())
    } else {
        u.arbitrary()
    }
}

fn arb_val_type(u: &mut Unstructured<'_>) -> ArbResult<FrontendValType> {
    let idx: u8 = u.int_in_range(0..=5)?;
    Ok(match idx {
        0 => FrontendValType::Scalar,
        1 => FrontendValType::HeapPtr,
        2 => FrontendValType::SmallInt,
        3 => FrontendValType::HostOpaque,
        4 => FrontendValType::Float64,
        _ => FrontendValType::Unknown,
    })
}

fn arb_purity(u: &mut Unstructured<'_>) -> ArbResult<Purity> {
    let idx: u8 = u.int_in_range(0..=3)?;
    Ok(match idx {
        0 => Purity::TotalPure,
        1 => Purity::PartialPure,
        2 => Purity::ReadOnlyEffect,
        _ => Purity::MutOrHostEffect,
    })
}

/// The kind of an integer operation; the other ones have none (root ADR 0471). Most operations
/// get no kind, because a wrong one stops the build before the rest of the pipeline runs.
fn arb_int_kind(u: &mut Unstructured<'_>, op: PrimOp) -> ArbResult<IntKind> {
    if !op.has_int_kind() || !u.ratio(1, 8)? {
        return Ok(IntKind::Unresolved);
    }
    Ok(if u.arbitrary()? {
        IntKind::Wrap64
    } else {
        IntKind::Exact
    })
}

fn arb_cycle_mode(u: &mut Unstructured<'_>) -> ArbResult<CycleMode> {
    if u.arbitrary()? {
        Ok(CycleMode::StrictCycleError)
    } else {
        Ok(CycleMode::Blackhole)
    }
}

fn arb_handler_kind(u: &mut Unstructured<'_>) -> ArbResult<HandlerKind> {
    let idx: u8 = u.int_in_range(0..=2)?;
    Ok(match idx {
        0 => HandlerKind::TailResumptive,
        1 => HandlerKind::Abortive,
        _ => HandlerKind::GeneralCont,
    })
}

fn arb_constraint_pred(u: &mut Unstructured<'_>) -> ArbResult<ConstraintPred> {
    let var = arb_ident(u)?;
    let idx: u8 = u.int_in_range(0..=2)?;
    Ok(match idx {
        0 => ConstraintPred::GtZero(var),
        1 => ConstraintPred::GeZero(var),
        _ => ConstraintPred::NeZero(var),
    })
}

fn arb_prim_op(u: &mut Unstructured<'_>) -> ArbResult<PrimOp> {
    const ALL_OPS: &[PrimOp] = &[
        PrimOp::Add,
        PrimOp::Sub,
        PrimOp::Mul,
        PrimOp::Div,
        PrimOp::Mod,
        PrimOp::Neg,
        PrimOp::Eq,
        PrimOp::Ne,
        PrimOp::Lt,
        PrimOp::Le,
        PrimOp::Gt,
        PrimOp::Ge,
        PrimOp::Append,
        PrimOp::StrEq,
        PrimOp::BitAnd,
        PrimOp::BitOr,
        PrimOp::BitXor,
        PrimOp::BitNot,
        PrimOp::Shl,
        PrimOp::AShr,
        PrimOp::LShr,
        PrimOp::UDiv,
        PrimOp::UMod,
        PrimOp::ULt,
        PrimOp::ULe,
        PrimOp::UGt,
        PrimOp::UGe,
        PrimOp::FAdd,
        PrimOp::FSub,
        PrimOp::FMul,
        PrimOp::FDiv,
        PrimOp::FNeg,
        PrimOp::FSqrt,
        PrimOp::FAbs,
        PrimOp::FEq,
        PrimOp::FNe,
        PrimOp::FLt,
        PrimOp::FLe,
        PrimOp::FGt,
        PrimOp::FGe,
        PrimOp::IntToFloat,
        PrimOp::FloatToInt,
        PrimOp::FRound32,
        PrimOp::FloatToBits,
        PrimOp::BitsToFloat,
        PrimOp::StrLen,
        PrimOp::StrByteAt,
        PrimOp::CharToStr,
        PrimOp::IntToStr,
        PrimOp::StrSlice,
        PrimOp::RefNew,
        PrimOp::RefGet,
        PrimOp::RefSet,
        PrimOp::ArrayNew,
        PrimOp::ArrayLen,
        PrimOp::ArrayGet,
        PrimOp::ArraySet,
        PrimOp::BytesNew,
        PrimOp::BytesLen,
        PrimOp::BytesGet,
        PrimOp::BytesSet,
    ];
    let idx = u.int_in_range(0..=ALL_OPS.len() - 1)?;
    Ok(ALL_OPS[idx])
}

fn arb_expr_vec(
    u: &mut Unstructured<'_>,
    depth: usize,
    max_len: usize,
) -> ArbResult<Vec<FrontendExpr>> {
    let len = u.int_in_range(0..=max_len)?;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(arb_expr(u, depth)?);
    }
    Ok(out)
}

fn arb_ident_vec(u: &mut Unstructured<'_>, max_len: usize) -> ArbResult<Vec<String>> {
    let len = u.int_in_range(0..=max_len)?;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(arb_ident(u)?);
    }
    Ok(out)
}

fn arb_expr(u: &mut Unstructured<'_>, depth: usize) -> ArbResult<FrontendExpr> {
    if depth >= MAX_EXPR_GEN_DEPTH {
        let leaf: u8 = u.int_in_range(0..=8)?;
        return Ok(match leaf {
            0 => FrontendExpr::Var(arb_ident(u)?),
            1 => FrontendExpr::IntLit(u.arbitrary()?),
            2 => FrontendExpr::BoolLit(u.arbitrary()?),
            3 => FrontendExpr::StrLit(arb_ident(u)?),
            4 => FrontendExpr::HostOpaqueLit {
                type_tag: arb_ident(u)?,
                handle: u.arbitrary()?,
            },
            5 => {
                let len = u.int_in_range(0..=4)?;
                let mut words = Vec::with_capacity(len);
                for _ in 0..len {
                    words.push(u.arbitrary()?);
                }
                FrontendExpr::BigIntLit {
                    neg: u.arbitrary()?,
                    words,
                }
            }
            6 => FrontendExpr::FloatLit(u.arbitrary()?),
            7 => FrontendExpr::UnitLit,
            _ => FrontendExpr::Erased,
        });
    }

    let next = depth + 1;
    let kind: u8 = u.int_in_range(0..=29)?;
    Ok(match kind {
        0 => FrontendExpr::Var(arb_ident(u)?),
        1 => FrontendExpr::IntLit(u.arbitrary()?),
        2 => FrontendExpr::BoolLit(u.arbitrary()?),
        3 => FrontendExpr::StrLit(u.arbitrary()?),
        4 => FrontendExpr::HostOpaqueLit {
            type_tag: arb_ident(u)?,
            handle: u.arbitrary()?,
        },
        5 => {
            let len = u.int_in_range(0..=4)?;
            let mut words = Vec::with_capacity(len);
            for _ in 0..len {
                words.push(u.arbitrary()?);
            }
            FrontendExpr::BigIntLit {
                neg: u.arbitrary()?,
                words,
            }
        }
        6 => FrontendExpr::FloatLit(u.arbitrary()?),
        7 => FrontendExpr::UnitLit,
        8 => FrontendExpr::Erased,
        9 => FrontendExpr::Let {
            name: arb_ident(u)?,
            value: Box::new(arb_expr(u, next)?),
            body: Box::new(arb_expr(u, next)?),
            purity: if u.arbitrary()? {
                Some(arb_purity(u)?)
            } else {
                None
            },
        },
        10 => FrontendExpr::LetThunk {
            name: arb_ident(u)?,
            cycle_mode: arb_cycle_mode(u)?,
            value: Box::new(arb_expr(u, next)?),
            body: Box::new(arb_expr(u, next)?),
        },
        11 => {
            let len = u.int_in_range(0..=3)?;
            let mut bindings = Vec::with_capacity(len);
            for _ in 0..len {
                bindings.push(FrontendRecBinding {
                    name: arb_ident(u)?,
                    cycle_mode: arb_cycle_mode(u)?,
                    value: Box::new(arb_expr(u, next)?),
                });
            }
            FrontendExpr::LetRec {
                bindings,
                body: Box::new(arb_expr(u, next)?),
            }
        }
        12 => FrontendExpr::Force(Box::new(arb_expr(u, next)?)),
        13 => FrontendExpr::Join {
            name: arb_ident(u)?,
            params: arb_ident_vec(u, 3)?,
            body: Box::new(arb_expr(u, next)?),
            cont: Box::new(arb_expr(u, next)?),
        },
        14 => FrontendExpr::Jump {
            name: arb_ident(u)?,
            args: arb_expr_vec(u, next, 3)?,
        },
        15 => {
            let op = arb_prim_op(u)?;
            FrontendExpr::Prim {
                op,
                kind: arb_int_kind(u, op)?,
                args: arb_expr_vec(u, next, 3)?,
            }
        }
        16 => FrontendExpr::MakeCon {
            tag: u.int_in_range(0..=3)?,
            ctor_name: arb_ident(u)?,
            fields: arb_expr_vec(u, next, 3)?,
        },
        17 => {
            let len = u.int_in_range(0..=3)?;
            let mut alts = Vec::with_capacity(len);
            for _ in 0..len {
                alts.push(FrontendAlt {
                    tag: u.int_in_range(0..=3)?,
                    ctor_name: arb_ident(u)?,
                    bindings: arb_ident_vec(u, 3)?,
                    body: arb_expr(u, next)?,
                });
            }
            let default = if u.arbitrary()? {
                Some(Box::new(arb_expr(u, next)?))
            } else {
                None
            };
            FrontendExpr::Case {
                scrutinee: Box::new(arb_expr(u, next)?),
                alts,
                default,
            }
        }
        18 => FrontendExpr::If {
            cond: Box::new(arb_expr(u, next)?),
            then_br: Box::new(arb_expr(u, next)?),
            else_br: Box::new(arb_expr(u, next)?),
        },
        19 => FrontendExpr::App {
            func: arb_ident(u)?,
            args: arb_expr_vec(u, next, 3)?,
            is_tail: u.arbitrary()?,
        },
        20 => FrontendExpr::BuiltinCall {
            name: arb_ident(u)?,
            args: arb_expr_vec(u, next, 3)?,
        },
        21 => FrontendExpr::Closure {
            func: arb_ident(u)?,
            captures: arb_expr_vec(u, next, 3)?,
        },
        22 => FrontendExpr::CallClosure {
            closure: Box::new(arb_expr(u, next)?),
            args: arb_expr_vec(u, next, 3)?,
            is_tail: u.arbitrary()?,
        },
        23 => FrontendExpr::Perform {
            effect_key: None,
            eff: if u.arbitrary()? {
                Some(arb_ident(u)?)
            } else {
                None
            },
            op: arb_ident(u)?,
            args: arb_expr_vec(u, next, 3)?,
        },
        24 => {
            let len = u.int_in_range(0..=2)?;
            let mut handlers = Vec::with_capacity(len);
            for _ in 0..len {
                handlers.push(FrontendHandler {
                    effect_match: None,
                    op: arb_ident(u)?,
                    params: arb_ident_vec(u, 2)?,
                    kind: arb_handler_kind(u)?,
                    body: arb_expr(u, next)?,
                });
            }
            let ret = if u.arbitrary()? {
                Some((arb_ident(u)?, Box::new(arb_expr(u, next)?)))
            } else {
                None
            };
            FrontendExpr::Handle {
                body: Box::new(arb_expr(u, next)?),
                handlers,
                ret,
            }
        }
        25 => FrontendExpr::Resume(Box::new(arb_expr(u, next)?)),
        26 => FrontendExpr::Assume {
            pred: arb_constraint_pred(u)?,
            body: Box::new(arb_expr(u, next)?),
        },
        27 => FrontendExpr::While {
            cond: Box::new(arb_expr(u, next)?),
            body: Box::new(arb_expr(u, next)?),
        },
        28 => FrontendExpr::Throw(Box::new(arb_expr(u, next)?)),
        _ => FrontendExpr::TryCatch {
            body: Box::new(arb_expr(u, next)?),
            catch_var: arb_ident(u)?,
            handler: Box::new(arb_expr(u, next)?),
        },
    })
}

fn arb_module(u: &mut Unstructured<'_>) -> ArbResult<FrontendCoreModule> {
    let schema_version = if u.arbitrary()? {
        MCORE_IR_SCHEMA_VERSION_V2
    } else {
        MCORE_IR_SCHEMA_VERSION
    };
    let source_lang = if u.arbitrary()? {
        Some(arb_ident(u)?)
    } else {
        None
    };

    let ctor_len = u.int_in_range(0..=3)?;
    let mut ctors = Vec::with_capacity(ctor_len);
    for _ in 0..ctor_len {
        let field_names = arb_ident_vec(u, 3)?;
        let mut field_types = Vec::with_capacity(field_names.len());
        for _ in 0..field_names.len() {
            field_types.push(arb_val_type(u)?);
        }
        ctors.push(FrontendCtor {
            name: arb_ident(u)?,
            tag: u.int_in_range(0..=7)?,
            arity: field_names.len(),
            field_names,
            field_types,
        });
    }

    let builtin_len = u.int_in_range(0..=2)?;
    let mut builtins = Vec::with_capacity(builtin_len);
    for _ in 0..builtin_len {
        builtins.push(FrontendBuiltin {
            name: arb_ident(u)?,
            arity: u.int_in_range(0..=3)?,
            kind: if u.arbitrary()? {
                BuiltinKind::Div
            } else {
                BuiltinKind::Stub
            },
        });
    }

    let he_len = u.int_in_range(0..=2)?;
    let mut host_effects = Vec::with_capacity(he_len);
    for _ in 0..he_len {
        let plen = u.int_in_range(0..=3)?;
        let mut params = Vec::with_capacity(plen);
        for _ in 0..plen {
            params.push(arb_val_type(u)?);
        }
        host_effects.push(FrontendHostEffect {
            eff: if u.arbitrary()? {
                Some(arb_ident(u)?)
            } else {
                None
            },
            op: arb_ident(u)?,
            params,
            ret: arb_val_type(u)?,
            purity: if u.arbitrary()? {
                Purity::ReadOnlyEffect
            } else {
                Purity::MutOrHostEffect
            },
            import_module: if u.arbitrary()? {
                Some(arb_ident(u)?)
            } else {
                None
            },
            import_name: if u.arbitrary()? {
                Some(arb_ident(u)?)
            } else {
                None
            },
            metered: u.arbitrary()?,
        });
    }

    let func_len = u.int_in_range(0..=4)?;
    let mut funcs = Vec::with_capacity(func_len);
    for idx in 0..func_len {
        let params = arb_ident_vec(u, 3)?;
        let mut param_types = Vec::with_capacity(params.len());
        let mut erased_params = BTreeSet::new();
        for p_idx in 0..params.len() {
            param_types.push(arb_val_type(u)?);
            if u.arbitrary()? {
                erased_params.insert(p_idx);
            }
        }
        let assume_len = u.int_in_range(0..=2)?;
        let mut assumes = Vec::with_capacity(assume_len);
        for _ in 0..assume_len {
            assumes.push(arb_constraint_pred(u)?);
        }
        let name = if idx == 0 && u.arbitrary()? {
            "main".to_owned()
        } else {
            arb_ident(u)?
        };
        funcs.push(FrontendFunc {
            name,
            is_pub: u.arbitrary()?,
            params,
            param_types,
            ret_type: arb_val_type(u)?,
            constraints: Vec::new(),
            erased_params,
            unique_params: BTreeSet::new(),
            assumes,
            inline_hint: Default::default(),
            body: arb_expr(u, 0)?,
        });
    }

    Ok(FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version,
        source_lang,
        ctors,
        builtins,
        host_effects,
        funcs,
    })
}

#[derive(Debug)]
struct StructuredFuzzInput {
    target: TargetTriple,
    emit: EmitKind,
    optimize: bool,
    metering: MeteringMode,
    trap_mode: TrapMode,
    host_dispatch: HostDispatchMode,
    modules: Vec<FrontendCoreModule>,
}

impl<'a> Arbitrary<'a> for StructuredFuzzInput {
    fn arbitrary(u: &mut Unstructured<'a>) -> ArbResult<Self> {
        let targets = TargetTriple::all();
        let target = targets[u.int_in_range(0..=targets.len() - 1)?];
        let emit = match u.int_in_range(0..=4)? {
            0 => EmitKind::Auto,
            1 => EmitKind::Exe,
            2 => EmitKind::Obj,
            3 => EmitKind::StaticLib,
            _ => EmitKind::SharedLib,
        };
        let optimize = u.arbitrary()?;
        let metering = match u.int_in_range(0..=2)? {
            0 => MeteringMode::Disabled,
            1 => MeteringMode::Aggregated,
            _ => MeteringMode::Exact,
        };
        let trap_mode = if u.arbitrary()? {
            TrapMode::WasmTrap
        } else {
            TrapMode::StructuredError
        };
        let host_dispatch = if u.arbitrary()? {
            HostDispatchMode::ContextTable
        } else {
            HostDispatchMode::DirectExtern
        };
        let mod_count = u.int_in_range(1..=3)?;
        let mut modules = Vec::with_capacity(mod_count);
        for _ in 0..mod_count {
            modules.push(arb_module(u)?);
        }
        Ok(Self {
            target,
            emit,
            optimize,
            metering,
            trap_mode,
            host_dispatch,
            modules,
        })
    }
}

fn verify_artifact_header(target: TargetTriple, artifact: &[u8]) {
    assert!(!artifact.is_empty());
    match target {
        TargetTriple::Wasm32UnknownUnknown | TargetTriple::Wasm32Wasip1 => {
            assert!(
                artifact.starts_with(b"\0asm\x01\0\0\0"),
                "core wasm output must start with wasm magic"
            );
        }
        TargetTriple::Wasm32Wasip2 => {
            assert!(
                artifact.starts_with(b"\0asm\x0d\0\x01\0"),
                "component output must start with component preamble"
            );
        }
        _ => {}
    }
}

fuzz_target!(|input: StructuredFuzzInput| {
    let opts = CompileOptions {
        target: input.target,
        emit: input.emit,
        optimize: input.optimize,
        limits: ResourceLimits {
            metering: input.metering,
            trap_mode: input.trap_mode,
            ..ResourceLimits::default()
        },
        host_dispatch: input.host_dispatch,
        ..CompileOptions::for_embedding()
    };

    if let Some(first) = input.modules.first() {
        let bin = first.to_binary_bytes();
        if first.validate().is_ok() {
            let decoded = parse_frontend_core_binary(&bin)
                .expect("validated module must roundtrip through MCOR binary");
            assert_eq!(decoded.source_lang, first.source_lang);
            assert_eq!(decoded.ctors, first.ctors);
            assert_eq!(decoded.builtins, first.builtins);
            assert_eq!(decoded.host_effects, first.host_effects);
            assert_eq!(decoded.funcs, first.funcs);
            assert_eq!(decoded.to_binary_bytes(), bin);
        }
        if let Ok(out) = compile_frontend_core(first, &opts) {
            verify_artifact_header(input.target, &out.artifact);
        }
    }

    match link_frontend_modules(&input.modules) {
        Ok(linked) => {
            if let Ok(out) = compile_frontend_cores(&input.modules, &opts) {
                verify_artifact_header(input.target, &out.artifact);
            }
            let wasm_opts = CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::Auto,
                ..opts
            };
            if let Ok(out) = compile_frontend_core(&linked, &wasm_opts) {
                verify_artifact_header(TargetTriple::Wasm32UnknownUnknown, &out.artifact);
            }
        }
        Err(err) => {
            assert_eq!(err.kind, CompileErrorKind::Validation);
        }
    }
});
