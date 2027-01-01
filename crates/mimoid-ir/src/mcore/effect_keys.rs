//! Runtime representation of effect identity witnesses (root ADR 0456).

use super::*;
use crate::frontend_ir::{
    EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, LiteralIdentity, LiteralKind,
};

const TAG_KEY: u32 = 0x454b_4559;
const TAG_TYPE: u32 = 0x454b_5459;
const TAG_NIL: u32 = 0x454b_4e49;
const TAG_CONS: u32 = 0x454b_434f;
const TAG_INT: u32 = 0x454b_494e;
const TAG_RATIONAL: u32 = 0x454b_5241;
const TAG_CHAR: u32 = 0x454b_4348;
const TAG_STRING: u32 = 0x454b_5354;
const TAG_SYMBOL: u32 = 0x454b_5359;
const TAG_TUPLE: u32 = 0x454b_5455;

fn ensure_ctors(program: &mut CoreProgram) {
    let ptr = ValType::HeapPtr;
    for (name, tag, fields) in [
        ("__EffectKey", TAG_KEY, vec![("effect", ptr), ("args", ptr)]),
        (
            "__EffectType",
            TAG_TYPE,
            vec![("origin", ptr), ("name", ptr), ("args", ptr)],
        ),
        ("__EffectNil", TAG_NIL, vec![]),
        ("__EffectCons", TAG_CONS, vec![("head", ptr), ("tail", ptr)]),
        ("__EffectInt", TAG_INT, vec![("value", ptr)]),
        ("__EffectRational", TAG_RATIONAL, vec![("value", ptr)]),
        ("__EffectChar", TAG_CHAR, vec![("value", ptr)]),
        ("__EffectString", TAG_STRING, vec![("value", ptr)]),
        ("__EffectSymbol", TAG_SYMBOL, vec![("value", ptr)]),
        ("__EffectTuple", TAG_TUPLE, vec![("items", ptr)]),
    ] {
        let id = program.syms.intern(name);
        assert!(
            !program.ctors.contains_key(id),
            "reserved effect witness constructor name collision: {name}"
        );
        assert!(
            !program.ctors.iter().any(|(_, info)| info.tag == tag),
            "reserved effect witness constructor tag collision: {tag}"
        );
        program.ctors.insert(
            id,
            CtorInfo {
                tag,
                arity: fields.len(),
                field_names: fields.iter().map(|(name, _)| (*name).to_owned()).collect(),
                field_types: fields.iter().map(|(_, ty)| *ty).collect(),
            },
        );
    }
}

fn con(syms: &mut SymTable, name: &str, tag: u32, fields: Vec<CoreExpr>) -> CoreExpr {
    CoreExpr::MakeCon {
        tag,
        ctor_name: syms.intern(name),
        fields,
    }
}

fn list(syms: &mut SymTable, items: Vec<CoreExpr>) -> CoreExpr {
    items
        .into_iter()
        .rev()
        .fold(con(syms, "__EffectNil", TAG_NIL, vec![]), |tail, head| {
            con(syms, "__EffectCons", TAG_CONS, vec![head, tail])
        })
}

fn literal(syms: &mut SymTable, value: &LiteralIdentity) -> CoreExpr {
    let (name, tag, field) = match value {
        LiteralIdentity::Int(v) => ("__EffectInt", TAG_INT, v.clone()),
        LiteralIdentity::Rational(v) => ("__EffectRational", TAG_RATIONAL, v.clone()),
        LiteralIdentity::Char(v) => ("__EffectChar", TAG_CHAR, v.to_string()),
        LiteralIdentity::String(v) => ("__EffectString", TAG_STRING, v.clone()),
        LiteralIdentity::Symbol(v) => ("__EffectSymbol", TAG_SYMBOL, v.clone()),
        LiteralIdentity::Tuple(items) => {
            let items = items.iter().map(|item| literal(syms, item)).collect();
            let items = list(syms, items);
            return con(syms, "__EffectTuple", TAG_TUPLE, vec![items]);
        }
    };
    con(syms, name, tag, vec![CoreExpr::StrLit(field)])
}

fn arg(syms: &mut SymTable, params: &[String], value: &EffectKeyArgExpr<CoreExpr>) -> CoreExpr {
    match value {
        EffectKeyArgExpr::Type { origin, name, args } => {
            let args = args.iter().map(|a| arg(syms, params, a)).collect();
            let args = list(syms, args);
            con(
                syms,
                "__EffectType",
                TAG_TYPE,
                vec![
                    CoreExpr::StrLit(origin.clone()),
                    CoreExpr::StrLit(name.clone()),
                    args,
                ],
            )
        }
        EffectKeyArgExpr::Literal(value) => literal(syms, value),
        EffectKeyArgExpr::Tuple(items) => {
            let items = items.iter().map(|item| arg(syms, params, item)).collect();
            let items = list(syms, items);
            con(syms, "__EffectTuple", TAG_TUPLE, vec![items])
        }
        EffectKeyArgExpr::EvidenceParam(index) => {
            CoreExpr::Var(syms.intern(&params[*index as usize]))
        }
        EffectKeyArgExpr::RuntimeWitness(value) => *value.clone(),
        EffectKeyArgExpr::FromValue { value, kind } => {
            let value = *value.clone();
            let (name, tag, value) = match kind {
                LiteralKind::Int => (
                    "__EffectInt",
                    TAG_INT,
                    CoreExpr::Prim {
                        op: PrimOp::IntToStr,
                        kind: IntKind::Unresolved,
                        args: vec![value],
                    },
                ),
                LiteralKind::Char => (
                    "__EffectChar",
                    TAG_CHAR,
                    CoreExpr::Prim {
                        op: PrimOp::CharToStr,
                        kind: IntKind::Unresolved,
                        args: vec![value],
                    },
                ),
                LiteralKind::String => ("__EffectString", TAG_STRING, value),
                LiteralKind::Symbol => ("__EffectSymbol", TAG_SYMBOL, value),
                LiteralKind::Rational => ("__EffectRational", TAG_RATIONAL, value),
                LiteralKind::Tuple => {
                    unreachable!("unsupported dependent literal must fail frontend validation")
                }
            };
            con(syms, name, tag, vec![value])
        }
    }
}

pub(super) fn key_expr(
    syms: &mut SymTable,
    params: &[String],
    key: &EffectKeyExpr<CoreExpr>,
) -> CoreExpr {
    let args = key.args.iter().map(|a| arg(syms, params, a)).collect();
    let args = list(syms, args);
    con(
        syms,
        "__EffectKey",
        TAG_KEY,
        vec![CoreExpr::StrLit(key.effect.clone()), args],
    )
}

pub(super) fn lower_witnesses(program: &mut CoreProgram) {
    let features: Vec<_> = program
        .funcs
        .iter()
        .map(|func| scan_features(&func.body))
        .collect();
    let keyed = features.iter().any(|feature| feature.keyed);
    let present = keyed
        || program.funcs.iter().zip(&features).any(|(func, feature)| {
            func.param_types.contains(&ValType::EffectWitness) || feature.witness
        });
    if !present {
        return;
    }
    let already_lowered = program.funcs.iter().any(|func| func.name == EQ_WITNESS_FN);
    if !already_lowered {
        ensure_ctors(program);
        if keyed {
            install_witness_equality(program);
        }
    }
    for (func, feature) in program.funcs.iter_mut().zip(features) {
        let params = &func.params;
        let syms = &mut program.syms;
        if feature.keyed || feature.witness {
            func.body = resolve_expr(
                std::mem::replace(&mut func.body, CoreExpr::UnitLit),
                syms,
                params,
            );
        }
        for ty in &mut func.param_types {
            if *ty == ValType::EffectWitness {
                *ty = ValType::HeapPtr;
            }
        }
        if func.ret_type == ValType::EffectWitness {
            func.ret_type = ValType::HeapPtr;
        }
    }
}

fn resolve_arg(
    value: EffectKeyArgExpr<CoreExpr>,
    syms: &mut SymTable,
    params: &[String],
) -> EffectKeyArgExpr<CoreExpr> {
    match value {
        EffectKeyArgExpr::Type { origin, name, args } => EffectKeyArgExpr::Type {
            origin,
            name,
            args: args
                .into_iter()
                .map(|a| resolve_arg(a, syms, params))
                .collect(),
        },
        EffectKeyArgExpr::Literal(value) => EffectKeyArgExpr::Literal(value),
        EffectKeyArgExpr::Tuple(items) => EffectKeyArgExpr::Tuple(
            items
                .into_iter()
                .map(|item| resolve_arg(item, syms, params))
                .collect(),
        ),
        EffectKeyArgExpr::EvidenceParam(index) => EffectKeyArgExpr::RuntimeWitness(Box::new(
            CoreExpr::Var(syms.intern(&params[index as usize])),
        )),
        EffectKeyArgExpr::RuntimeWitness(value) => {
            EffectKeyArgExpr::RuntimeWitness(Box::new(resolve_expr(*value, syms, params)))
        }
        EffectKeyArgExpr::FromValue { value, kind } => EffectKeyArgExpr::FromValue {
            value: Box::new(resolve_expr(*value, syms, params)),
            kind,
        },
    }
}

fn resolve_key(
    key: EffectKeyExpr<CoreExpr>,
    syms: &mut SymTable,
    params: &[String],
) -> EffectKeyExpr<CoreExpr> {
    EffectKeyExpr {
        effect: key.effect,
        args: key
            .args
            .into_iter()
            .map(|a| resolve_arg(a, syms, params))
            .collect(),
    }
}

fn resolve_expr(expr: CoreExpr, syms: &mut SymTable, params: &[String]) -> CoreExpr {
    match expr {
        CoreExpr::MakeEffectWitness { arg: value } => {
            let resolved = resolve_arg(value, syms, params);
            arg(syms, params, &resolved)
        }
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => CoreExpr::Perform {
            eff,
            op,
            effect_key: effect_key.map(|key| resolve_key(key, syms, params)),
            args: args
                .into_iter()
                .map(|arg| resolve_expr(arg, syms, params))
                .collect(),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => CoreExpr::Handle {
            body: Box::new(resolve_expr(*body, syms, params)),
            handlers: handlers
                .into_iter()
                .map(|h| CoreHandler {
                    op: h.op,
                    effect_match: h.effect_match.map(|matcher| match matcher {
                        EffectKeyMatchExpr::Exact(key) => {
                            EffectKeyMatchExpr::Exact(resolve_key(key, syms, params))
                        }
                        EffectKeyMatchExpr::EffectWide(effect) => {
                            EffectKeyMatchExpr::EffectWide(effect)
                        }
                    }),
                    params: h.params,
                    kind: h.kind,
                    body: resolve_expr(h.body, syms, params),
                })
                .collect(),
            ret: ret.map(|(name, body)| (name, Box::new(resolve_expr(*body, syms, params)))),
        },
        other => map_expr_children(other, &mut |child| resolve_expr(child, syms, params)),
    }
}

#[derive(Default, Clone, Copy)]
struct EffectFeatures {
    witness: bool,
    keyed: bool,
    dynamic_perform_key: bool,
}

enum ScanItem<'a> {
    Expr(&'a CoreExpr),
    Arg(&'a EffectKeyArgExpr<CoreExpr>, bool),
}

/// Scan borrowed nodes iteratively: even a deep unkeyed Let chain stays linear and stack-safe.
fn scan_features(root: &CoreExpr) -> EffectFeatures {
    let mut features = EffectFeatures::default();
    let mut stack = vec![ScanItem::Expr(root)];
    while let Some(item) = stack.pop() {
        match item {
            ScanItem::Arg(arg, perform_key) => match arg {
                EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
                    stack.extend(args.iter().map(|arg| ScanItem::Arg(arg, perform_key)));
                }
                EffectKeyArgExpr::RuntimeWitness(value)
                | EffectKeyArgExpr::FromValue { value, .. } => {
                    features.dynamic_perform_key |= perform_key;
                    stack.push(ScanItem::Expr(value));
                }
                EffectKeyArgExpr::EvidenceParam(_) => {
                    features.dynamic_perform_key |= perform_key;
                }
                EffectKeyArgExpr::Literal(_) => {}
            },
            ScanItem::Expr(expr) => match expr {
                CoreExpr::MakeEffectWitness { arg } => {
                    features.witness = true;
                    stack.push(ScanItem::Arg(arg, false));
                }
                CoreExpr::Perform {
                    effect_key, args, ..
                } => {
                    if let Some(key) = effect_key {
                        features.keyed = true;
                        stack.extend(key.args.iter().map(|arg| ScanItem::Arg(arg, true)));
                    }
                    stack.extend(args.iter().map(ScanItem::Expr));
                }
                CoreExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    stack.push(ScanItem::Expr(body));
                    for handler in handlers {
                        stack.push(ScanItem::Expr(&handler.body));
                        if let Some(matcher) = &handler.effect_match {
                            features.keyed = true;
                            if let EffectKeyMatchExpr::Exact(key) = matcher {
                                stack.extend(key.args.iter().map(|arg| ScanItem::Arg(arg, false)));
                            }
                        }
                    }
                    if let Some((_, body)) = ret {
                        stack.push(ScanItem::Expr(body));
                    }
                }
                CoreExpr::Let { value, body, .. }
                | CoreExpr::LetThunk { value, body, .. }
                | CoreExpr::Join {
                    body, cont: value, ..
                }
                | CoreExpr::While { cond: value, body }
                | CoreExpr::TryCatch {
                    body: value,
                    handler: body,
                    ..
                }
                | CoreExpr::RecordSet {
                    record: value,
                    value: body,
                    ..
                } => {
                    stack.push(ScanItem::Expr(value));
                    stack.push(ScanItem::Expr(body));
                }
                CoreExpr::LetRec { bindings, body } => {
                    stack.extend(
                        bindings
                            .iter()
                            .map(|binding| ScanItem::Expr(&binding.value)),
                    );
                    stack.push(ScanItem::Expr(body));
                }
                CoreExpr::Force(value)
                | CoreExpr::Resume(value)
                | CoreExpr::Throw(value)
                | CoreExpr::Assume { body: value, .. }
                | CoreExpr::RecordGet { record: value, .. } => stack.push(ScanItem::Expr(value)),
                CoreExpr::Prim { args, .. }
                | CoreExpr::App { args, .. }
                | CoreExpr::BuiltinCall { args, .. }
                | CoreExpr::MakeCon { fields: args, .. }
                | CoreExpr::Closure { captures: args, .. }
                | CoreExpr::HostCall { args, .. }
                | CoreExpr::Jump { args, .. } => stack.extend(args.iter().map(ScanItem::Expr)),
                CoreExpr::CallClosure { closure, args, .. } => {
                    stack.push(ScanItem::Expr(closure));
                    stack.extend(args.iter().map(ScanItem::Expr));
                }
                CoreExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    stack.push(ScanItem::Expr(cond));
                    stack.push(ScanItem::Expr(then_br));
                    stack.push(ScanItem::Expr(else_br));
                }
                CoreExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    stack.push(ScanItem::Expr(scrutinee));
                    stack.extend(alts.iter().map(|alt| ScanItem::Expr(&alt.body)));
                    if let Some(default) = default {
                        stack.push(ScanItem::Expr(default));
                    }
                }
                CoreExpr::RecordMake { fields } => {
                    stack.extend(fields.iter().map(|(_, value)| ScanItem::Expr(value)));
                }
                CoreExpr::Var(_)
                | CoreExpr::IntLit(_)
                | CoreExpr::BoolLit(_)
                | CoreExpr::StrLit(_)
                | CoreExpr::HostOpaqueLit { .. }
                | CoreExpr::BigIntLit { .. }
                | CoreExpr::FloatLit(_)
                | CoreExpr::UnitLit
                | CoreExpr::Erased => {}
            },
        }
    }
    features
}

const EQ_WITNESS_FN: &str = "__effect_witness_equal";

fn eq_strings(left: CoreExpr, right: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op: PrimOp::StrEq,
        kind: IntKind::Unresolved,
        args: vec![left, right],
    }
}

fn and_all(mut tests: Vec<CoreExpr>) -> CoreExpr {
    let Some(first) = tests.pop() else {
        return CoreExpr::BoolLit(true);
    };
    tests
        .into_iter()
        .rev()
        .fold(first, |rest, test| CoreExpr::If {
            cond: Box::new(test),
            then_br: Box::new(rest),
            else_br: Box::new(CoreExpr::BoolLit(false)),
        })
}

fn recursive_eq(syms: &mut SymTable, left: SymId, right: SymId) -> CoreExpr {
    CoreExpr::App {
        func: syms.intern(EQ_WITNESS_FN),
        args: vec![CoreExpr::Var(left), CoreExpr::Var(right)],
        is_tail: false,
    }
}

fn equality_alt(
    syms: &mut SymTable,
    name: &str,
    tag: u32,
    left: &[SymId],
    right: &[SymId],
    strings: &[usize],
) -> CoreAlt {
    let tests = left
        .iter()
        .zip(right)
        .enumerate()
        .map(|(index, (&l, &r))| {
            if strings.contains(&index) {
                eq_strings(CoreExpr::Var(l), CoreExpr::Var(r))
            } else {
                recursive_eq(syms, l, r)
            }
        })
        .collect();
    CoreAlt {
        tag,
        ctor_name: syms.intern(name),
        bindings: right.to_vec(),
        body: and_all(tests),
    }
}

pub(super) fn install_witness_equality(program: &mut CoreProgram) {
    if program.funcs.iter().any(|func| func.name == EQ_WITNESS_FN) {
        return;
    }
    let syms = &mut program.syms;
    let left = syms.intern("__ew_left");
    let right = syms.intern("__ew_right");
    let variants: &[(&str, u32, usize, &[usize])] = &[
        ("__EffectKey", TAG_KEY, 2, &[0]),
        ("__EffectType", TAG_TYPE, 3, &[0, 1]),
        ("__EffectNil", TAG_NIL, 0, &[]),
        ("__EffectCons", TAG_CONS, 2, &[]),
        ("__EffectInt", TAG_INT, 1, &[0]),
        ("__EffectRational", TAG_RATIONAL, 1, &[0]),
        ("__EffectChar", TAG_CHAR, 1, &[0]),
        ("__EffectString", TAG_STRING, 1, &[0]),
        ("__EffectSymbol", TAG_SYMBOL, 1, &[0]),
        ("__EffectTuple", TAG_TUPLE, 1, &[]),
    ];
    let alts = variants
        .iter()
        .map(|&(name, tag, arity, strings)| {
            let left_fields: Vec<_> = (0..arity)
                .map(|i| syms.intern_owned(format!("__ew_l_{tag}_{i}")))
                .collect();
            let right_fields: Vec<_> = (0..arity)
                .map(|i| syms.intern_owned(format!("__ew_r_{tag}_{i}")))
                .collect();
            let nested = CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(right)),
                alts: vec![equality_alt(
                    syms,
                    name,
                    tag,
                    &left_fields,
                    &right_fields,
                    strings,
                )],
                default: Some(Box::new(CoreExpr::BoolLit(false))),
            };
            CoreAlt {
                tag,
                ctor_name: syms.intern(name),
                bindings: left_fields,
                body: nested,
            }
        })
        .collect();
    program.funcs.push(CoreFunc {
        name: EQ_WITNESS_FN.into(),
        is_pub: false,
        params: vec!["__ew_left".into(), "__ew_right".into()],
        param_types: vec![ValType::HeapPtr, ValType::HeapPtr],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: InlineHint::Never,
        purity: Purity::TotalPure,
        body: CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(left)),
            alts,
            default: Some(Box::new(CoreExpr::BoolLit(false))),
        },
    });
}

pub(super) fn match_key_expr(
    syms: &mut SymTable,
    params: &[String],
    performed: &EffectKeyExpr<CoreExpr>,
    handler: &crate::frontend_ir::EffectKeyMatchExpr<CoreExpr>,
) -> CoreExpr {
    match handler {
        crate::frontend_ir::EffectKeyMatchExpr::Exact(expected) => {
            if performed.args.iter().all(static_arg) && expected.args.iter().all(static_arg) {
                CoreExpr::BoolLit(performed == expected)
            } else {
                CoreExpr::App {
                    func: syms.intern(EQ_WITNESS_FN),
                    args: vec![
                        key_expr(syms, params, performed),
                        key_expr(syms, params, expected),
                    ],
                    is_tail: false,
                }
            }
        }
        crate::frontend_ir::EffectKeyMatchExpr::EffectWide(effect) => {
            CoreExpr::BoolLit(performed.effect == *effect)
        }
    }
}

pub(super) fn match_runtime_key(
    syms: &mut SymTable,
    actual: SymId,
    matcher: &EffectKeyMatchExpr<CoreExpr>,
) -> CoreExpr {
    match matcher {
        EffectKeyMatchExpr::Exact(expected) => CoreExpr::App {
            func: syms.intern(EQ_WITNESS_FN),
            args: vec![CoreExpr::Var(actual), key_expr(syms, &[], expected)],
            is_tail: false,
        },
        EffectKeyMatchExpr::EffectWide(effect) => {
            let actual_effect = syms.intern_owned("__ew_actual_effect".into());
            let args = syms.intern_owned("__ew_unused_args".into());
            CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(actual)),
                alts: vec![CoreAlt {
                    tag: TAG_KEY,
                    ctor_name: syms.intern("__EffectKey"),
                    bindings: vec![actual_effect, args],
                    body: eq_strings(
                        CoreExpr::Var(actual_effect),
                        CoreExpr::StrLit(effect.clone()),
                    ),
                }],
                default: Some(Box::new(CoreExpr::BoolLit(false))),
            }
        }
    }
}

pub(super) fn match_captured_effect_key(
    syms: &mut SymTable,
    actual: SymId,
    expected: SymId,
    wide: bool,
) -> CoreExpr {
    if !wide {
        return CoreExpr::App {
            func: syms.intern(EQ_WITNESS_FN),
            args: vec![CoreExpr::Var(actual), CoreExpr::Var(expected)],
            is_tail: false,
        };
    }
    let actual_effect = syms.intern_owned("__ev_effect_actual".to_owned());
    let ignored_args = syms.intern_owned("__ev_effect_args".to_owned());
    CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(actual)),
        alts: vec![CoreAlt {
            tag: TAG_KEY,
            ctor_name: syms.intern("__EffectKey"),
            bindings: vec![actual_effect, ignored_args],
            body: CoreExpr::Prim {
                op: PrimOp::StrEq,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(actual_effect), CoreExpr::Var(expected)],
            },
        }],
        default: Some(Box::new(CoreExpr::BoolLit(false))),
    }
}

fn static_arg(arg: &EffectKeyArgExpr<CoreExpr>) -> bool {
    match arg {
        EffectKeyArgExpr::Type { args, .. } => args.iter().all(static_arg),
        EffectKeyArgExpr::Literal(_) => true,
        EffectKeyArgExpr::Tuple(items) => items.iter().all(static_arg),
        EffectKeyArgExpr::EvidenceParam(_)
        | EffectKeyArgExpr::RuntimeWitness(_)
        | EffectKeyArgExpr::FromValue { .. } => false,
    }
}

pub(super) fn contains_dynamic_effect_key(expr: &CoreExpr) -> bool {
    scan_features(expr).dynamic_perform_key
}

pub(super) fn collect_key_free_vars(key: &EffectKeyExpr<CoreExpr>, out: &mut BTreeSet<SymId>) {
    for arg in &key.args {
        collect_arg_free_vars(arg, out);
    }
}

pub(super) fn collect_match_free_vars(
    matcher: &EffectKeyMatchExpr<CoreExpr>,
    out: &mut BTreeSet<SymId>,
) {
    if let EffectKeyMatchExpr::Exact(key) = matcher {
        collect_key_free_vars(key, out);
    }
}

fn collect_arg_free_vars(arg: &EffectKeyArgExpr<CoreExpr>, out: &mut BTreeSet<SymId>) {
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for arg in args {
                collect_arg_free_vars(arg, out);
            }
        }
        EffectKeyArgExpr::RuntimeWitness(value) | EffectKeyArgExpr::FromValue { value, .. } => {
            collect_free_vars(value, out);
        }
        EffectKeyArgExpr::EvidenceParam(_) | EffectKeyArgExpr::Literal(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcore::Purity;

    #[test]
    fn feature_scan_handles_deep_let_without_cloning() {
        let mut syms = SymTable::new();
        let name = syms.intern("deep");
        let mut expr = CoreExpr::Perform {
            eff: Some(syms.intern("Ask")),
            op: syms.intern("ask"),
            args: vec![],
            effect_key: Some(EffectKeyExpr {
                effect: "Ask".into(),
                args: vec![EffectKeyArgExpr::RuntimeWitness(Box::new(CoreExpr::Var(
                    name,
                )))],
            }),
        };
        for _ in 0..3_500 {
            expr = CoreExpr::Let {
                name,
                value: Box::new(CoreExpr::IntLit(0)),
                body: Box::new(expr),
                purity: Purity::TotalPure,
            };
        }
        let features = scan_features(&expr);
        assert!(features.keyed);
        assert!(features.dynamic_perform_key);
        assert!(!features.witness);

        // Avoid recursive Drop from obscuring whether the scan used a bounded stack.
        while let CoreExpr::Let { body, .. } = expr {
            expr = *body;
        }
    }
}
