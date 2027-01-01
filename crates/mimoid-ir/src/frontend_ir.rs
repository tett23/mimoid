use crate::builtins::{
    BuiltinFnInfo, CtorInfo, UNSUPPORTED_BUILTIN, ValType, default_builtins, default_ctors,
};
use crate::mcore::{
    CoreAlt, CoreExpr, CoreFunc, CoreHandler, CoreProgram, LowerError, collect_free_vars,
    infer_expr_purity_with_syms,
};
use crate::sym::SymId;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub use crate::builtins::BuiltinKind;
pub use crate::mcore::{
    CafDecl, ConstraintPred, CoreHostEffect, CycleMode, HandlerKind, IntKind, OriginId, PrimOp,
    Purity, RuntimeOrigin,
};

pub const MCORE_IR_SCHEMA_VERSION: u32 = 1;
pub const MCORE_IR_SCHEMA_VERSION_V2: u32 = 2;
pub const MCORE_BIN_MAGIC: &[u8; 4] = b"MCOR";
pub const MCORE_BIN_FLAGS: u16 = 0;
pub const MCORE_BIN_FLAG_HOST_EFFECTS: u16 = 0x0001;
pub const MCORE_BIN_FLAG_BIGINT_LITS: u16 = 0x0002;
pub const MCORE_BIN_FLAG_LETREC: u16 = 0x0004;
pub const MCORE_BIN_FLAG_EXT_V2: u16 = 0x0008;
pub const MCORE_BIN_FLAG_MUT_EXC_V2: u16 = 0x0010;
pub const MCORE_BIN_FLAG_UNIQUE_V2: u16 = 0x0020;
pub const MCORE_BIN_FLAG_INLINE_HINT_V2: u16 = 0x0040;
pub const MCORE_BIN_FLAG_HOST_CALL_V2: u16 = 0x0080;
/// The module carries an `origins` table and may use `CycleMode::BlackholeAt` (ADR 0161).
pub const MCORE_BIN_FLAG_ORIGINS_V2: u16 = 0x0100;
/// The module carries a `cafs` table (ADR 0162).
pub const MCORE_BIN_FLAG_CAFS_V2: u16 = 0x0200;
pub const MCORE_BIN_KNOWN_FLAGS_V2: u16 = MCORE_BIN_FLAG_HOST_EFFECTS
    | MCORE_BIN_FLAG_BIGINT_LITS
    | MCORE_BIN_FLAG_LETREC
    | MCORE_BIN_FLAG_EXT_V2
    | MCORE_BIN_FLAG_MUT_EXC_V2
    | MCORE_BIN_FLAG_UNIQUE_V2
    | MCORE_BIN_FLAG_INLINE_HINT_V2
    | MCORE_BIN_FLAG_HOST_CALL_V2
    | MCORE_BIN_FLAG_ORIGINS_V2
    | MCORE_BIN_FLAG_CAFS_V2
    | MCORE_BIN_FLAG_EFFECT_KEYS_V2
    | MCORE_BIN_FLAG_INT_KINDS_V2;
pub const MCORE_MAX_EXPR_DEPTH: usize = 4096;
/// The most 64-bit words of a `BigIntLit` (root ADR 0185).
pub const MAX_EXACT_INT_WORDS: usize = 65_536;

pub type FrontendValType = ValType;
pub const MCORE_BIN_FLAG_EFFECT_KEYS_V2: u16 = 0x0400;
/// The integer operations of the module carry an [`IntKind`] (root ADR 0471).
pub const MCORE_BIN_FLAG_INT_KINDS_V2: u16 = 0x0800;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiteralIdentity {
    Int(String),
    Rational(String),
    Char(char),
    String(String),
    Symbol(String),
    Tuple(Vec<LiteralIdentity>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiteralKind {
    Int,
    Rational,
    Char,
    String,
    Symbol,
    Tuple,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EffectKeyArgExpr<E> {
    Type {
        origin: String,
        name: String,
        args: Vec<EffectKeyArgExpr<E>>,
    },
    Literal(LiteralIdentity),
    /// A tuple literal witness assembled from separately supplied element witnesses.
    Tuple(Vec<EffectKeyArgExpr<E>>),
    EvidenceParam(u32),
    FromValue {
        value: Box<E>,
        kind: LiteralKind,
    },
    /// Internal Core-only reference to an already constructed witness.
    RuntimeWitness(Box<E>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectKeyExpr<E> {
    pub effect: String,
    pub args: Vec<EffectKeyArgExpr<E>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EffectKeyMatchExpr<E> {
    Exact(EffectKeyExpr<E>),
    EffectWide(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendCtor {
    pub name: String,
    pub tag: u32,
    pub arity: usize,
    pub field_names: Vec<String>,
    pub field_types: Vec<FrontendValType>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendBuiltin {
    pub name: String,
    pub arity: usize,
    pub kind: BuiltinKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendHostEffect {
    pub eff: Option<String>,
    pub op: String,
    pub params: Vec<FrontendValType>,
    pub ret: FrontendValType,
    pub purity: Purity,
    pub import_module: Option<String>,
    pub import_name: Option<String>,
    pub metered: bool,
}

fn try_map_effect_arg<A, B, E>(
    arg: &EffectKeyArgExpr<A>,
    map_expr: &mut impl FnMut(&A) -> Result<B, E>,
) -> Result<EffectKeyArgExpr<B>, E> {
    Ok(match arg {
        EffectKeyArgExpr::Type { origin, name, args } => EffectKeyArgExpr::Type {
            origin: origin.clone(),
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| try_map_effect_arg(arg, map_expr))
                .collect::<Result<_, _>>()?,
        },
        EffectKeyArgExpr::Literal(literal) => EffectKeyArgExpr::Literal(literal.clone()),
        EffectKeyArgExpr::Tuple(items) => EffectKeyArgExpr::Tuple(
            items
                .iter()
                .map(|item| try_map_effect_arg(item, map_expr))
                .collect::<Result<_, _>>()?,
        ),
        EffectKeyArgExpr::EvidenceParam(index) => EffectKeyArgExpr::EvidenceParam(*index),
        EffectKeyArgExpr::FromValue { value, kind } => EffectKeyArgExpr::FromValue {
            value: Box::new(map_expr(value)?),
            kind: *kind,
        },
        EffectKeyArgExpr::RuntimeWitness(value) => {
            EffectKeyArgExpr::RuntimeWitness(Box::new(map_expr(value)?))
        }
    })
}

fn try_map_effect_key<A, B, E>(
    key: &EffectKeyExpr<A>,
    map_expr: &mut impl FnMut(&A) -> Result<B, E>,
) -> Result<EffectKeyExpr<B>, E> {
    Ok(EffectKeyExpr {
        effect: key.effect.clone(),
        args: key
            .args
            .iter()
            .map(|arg| try_map_effect_arg(arg, map_expr))
            .collect::<Result<_, _>>()?,
    })
}

fn try_map_effect_match<A, B, E>(
    matcher: &EffectKeyMatchExpr<A>,
    map_expr: &mut impl FnMut(&A) -> Result<B, E>,
) -> Result<EffectKeyMatchExpr<B>, E> {
    Ok(match matcher {
        EffectKeyMatchExpr::Exact(key) => {
            EffectKeyMatchExpr::Exact(try_map_effect_key(key, map_expr)?)
        }
        EffectKeyMatchExpr::EffectWide(effect) => EffectKeyMatchExpr::EffectWide(effect.clone()),
    })
}

fn map_effect_arg<A, B>(
    arg: &EffectKeyArgExpr<A>,
    map_expr: &mut impl FnMut(&A) -> B,
) -> EffectKeyArgExpr<B> {
    try_map_effect_arg(arg, &mut |expr| {
        Ok::<_, std::convert::Infallible>(map_expr(expr))
    })
    .unwrap_or_else(|never| match never {})
}

fn map_effect_key<A, B>(
    key: &EffectKeyExpr<A>,
    map_expr: &mut impl FnMut(&A) -> B,
) -> EffectKeyExpr<B> {
    try_map_effect_key(key, &mut |expr| {
        Ok::<_, std::convert::Infallible>(map_expr(expr))
    })
    .unwrap_or_else(|never| match never {})
}

fn map_effect_match<A, B>(
    matcher: &EffectKeyMatchExpr<A>,
    map_expr: &mut impl FnMut(&A) -> B,
) -> EffectKeyMatchExpr<B> {
    try_map_effect_match(matcher, &mut |expr| {
        Ok::<_, std::convert::Infallible>(map_expr(expr))
    })
    .unwrap_or_else(|never| match never {})
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendCoreModule {
    pub schema_version: u32,
    pub source_lang: Option<String>,
    pub ctors: Vec<FrontendCtor>,
    pub builtins: Vec<FrontendBuiltin>,
    pub host_effects: Vec<FrontendHostEffect>,
    pub funcs: Vec<FrontendFunc>,
    /// Runtime origin table referenced by `CycleMode::BlackholeAt` and `CafDecl::origin` (ADR 0161).
    pub origins: Vec<RuntimeOrigin>,
    /// Top-level zero-argument functions evaluated once as CAFs (ADR 0162).
    pub cafs: Vec<CafDecl>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineHint {
    #[default]
    None,
    Inlinable,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<String>,
    pub param_types: Vec<FrontendValType>,
    pub ret_type: FrontendValType,
    pub constraints: Vec<String>,
    pub erased_params: BTreeSet<usize>,
    pub unique_params: BTreeSet<usize>,
    pub assumes: Vec<ConstraintPred>,
    pub inline_hint: InlineHint,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendAlt {
    pub tag: u32,
    pub ctor_name: String,
    pub bindings: Vec<String>,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendHandler {
    pub op: String,
    pub effect_match: Option<EffectKeyMatchExpr<FrontendExpr>>,
    pub params: Vec<String>,
    pub kind: HandlerKind,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendRecBinding {
    pub name: String,
    pub cycle_mode: CycleMode,
    pub value: Box<FrontendExpr>,
}

crate::define_expr_node! {
    /// Frontend expression AST sharing the 33-variant body of [`crate::define_expr_node!`]
    /// while preserving `.mcor` v1/v2 wire compatibility (`f64` floats, `Option<Purity>`).
    #[derive(Debug, Clone)]
    pub enum FrontendExpr {
        id: String,
        float: f64,
        let_purity: Option<Purity>,
        rec_binding: FrontendRecBinding,
        alt: FrontendAlt,
        handler: FrontendHandler,
    }
}

impl PartialEq for FrontendExpr {
    fn eq(&self, other: &Self) -> bool {
        let mut stack = vec![(self, other)];
        while let Some((lhs, rhs)) = stack.pop() {
            match (lhs, rhs) {
                (Self::Var(a), Self::Var(b)) | (Self::StrLit(a), Self::StrLit(b)) => {
                    if a != b {
                        return false;
                    }
                }
                (Self::IntLit(a), Self::IntLit(b)) => {
                    if a != b {
                        return false;
                    }
                }
                (Self::FloatLit(a), Self::FloatLit(b)) => {
                    if a.to_bits() != b.to_bits() {
                        return false;
                    }
                }
                (Self::BoolLit(a), Self::BoolLit(b)) => {
                    if a != b {
                        return false;
                    }
                }
                (Self::UnitLit, Self::UnitLit) | (Self::Erased, Self::Erased) => {}
                (
                    Self::Let {
                        name: n1,
                        value: v1,
                        body: b1,
                        purity: p1,
                    },
                    Self::Let {
                        name: n2,
                        value: v2,
                        body: b2,
                        purity: p2,
                    },
                ) => {
                    if n1 != n2 || p1 != p2 {
                        return false;
                    }
                    stack.push((b1, b2));
                    stack.push((v1, v2));
                }
                (
                    Self::LetThunk {
                        name: n1,
                        cycle_mode: m1,
                        value: v1,
                        body: b1,
                    },
                    Self::LetThunk {
                        name: n2,
                        cycle_mode: m2,
                        value: v2,
                        body: b2,
                    },
                ) => {
                    if n1 != n2 || m1 != m2 {
                        return false;
                    }
                    stack.push((b1, b2));
                    stack.push((v1, v2));
                }
                (
                    Self::LetRec {
                        bindings: bs1,
                        body: b1,
                    },
                    Self::LetRec {
                        bindings: bs2,
                        body: b2,
                    },
                ) => {
                    if bs1.len() != bs2.len() {
                        return false;
                    }
                    stack.push((b1, b2));
                    for (r1, r2) in bs1.iter().zip(bs2.iter()) {
                        if r1.name != r2.name || r1.cycle_mode != r2.cycle_mode {
                            return false;
                        }
                        stack.push((&r1.value, &r2.value));
                    }
                }
                (Self::Force(a), Self::Force(b))
                | (Self::Resume(a), Self::Resume(b))
                | (Self::Throw(a), Self::Throw(b)) => {
                    stack.push((a, b));
                }
                (Self::While { cond: c1, body: b1 }, Self::While { cond: c2, body: b2 }) => {
                    stack.push((b1, b2));
                    stack.push((c1, c2));
                }
                (
                    Self::TryCatch {
                        body: b1,
                        catch_var: cv1,
                        handler: h1,
                    },
                    Self::TryCatch {
                        body: b2,
                        catch_var: cv2,
                        handler: h2,
                    },
                ) => {
                    if cv1 != cv2 {
                        return false;
                    }
                    stack.push((h1, h2));
                    stack.push((b1, b2));
                }
                (Self::RecordMake { fields: f1 }, Self::RecordMake { fields: f2 }) => {
                    if f1.len() != f2.len() {
                        return false;
                    }
                    for ((l1, v1), (l2, v2)) in f1.iter().zip(f2.iter()).rev() {
                        if l1 != l2 {
                            return false;
                        }
                        stack.push((v1, v2));
                    }
                }
                (
                    Self::RecordGet {
                        record: r1,
                        label: l1,
                    },
                    Self::RecordGet {
                        record: r2,
                        label: l2,
                    },
                ) => {
                    if l1 != l2 {
                        return false;
                    }
                    stack.push((r1, r2));
                }
                (
                    Self::RecordSet {
                        record: r1,
                        label: l1,
                        value: v1,
                    },
                    Self::RecordSet {
                        record: r2,
                        label: l2,
                        value: v2,
                    },
                ) => {
                    if l1 != l2 {
                        return false;
                    }
                    stack.push((v1, v2));
                    stack.push((r1, r2));
                }
                (
                    Self::Join {
                        name: n1,
                        params: p1,
                        body: b1,
                        cont: c1,
                    },
                    Self::Join {
                        name: n2,
                        params: p2,
                        body: b2,
                        cont: c2,
                    },
                ) => {
                    if n1 != n2 || p1 != p2 {
                        return false;
                    }
                    stack.push((c1, c2));
                    stack.push((b1, b2));
                }
                (Self::Jump { name: n1, args: a1 }, Self::Jump { name: n2, args: a2 })
                | (
                    Self::BuiltinCall { name: n1, args: a1 },
                    Self::BuiltinCall { name: n2, args: a2 },
                ) => {
                    if n1 != n2 || a1.len() != a2.len() {
                        return false;
                    }
                    for (x, y) in a1.iter().zip(a2.iter()) {
                        stack.push((x, y));
                    }
                }
                (
                    Self::Prim {
                        op: o1,
                        kind: k1,
                        args: a1,
                    },
                    Self::Prim {
                        op: o2,
                        kind: k2,
                        args: a2,
                    },
                ) => {
                    if o1 != o2 || k1 != k2 || a1.len() != a2.len() {
                        return false;
                    }
                    for (x, y) in a1.iter().zip(a2.iter()) {
                        stack.push((x, y));
                    }
                }
                (
                    Self::MakeCon {
                        tag: t1,
                        ctor_name: c1,
                        fields: f1,
                    },
                    Self::MakeCon {
                        tag: t2,
                        ctor_name: c2,
                        fields: f2,
                    },
                ) => {
                    if t1 != t2 || c1 != c2 || f1.len() != f2.len() {
                        return false;
                    }
                    for (x, y) in f1.iter().zip(f2.iter()) {
                        stack.push((x, y));
                    }
                }
                (
                    Self::Case {
                        scrutinee: s1,
                        alts: a1,
                        default: d1,
                    },
                    Self::Case {
                        scrutinee: s2,
                        alts: a2,
                        default: d2,
                    },
                ) => {
                    if a1.len() != a2.len() {
                        return false;
                    }
                    match (d1, d2) {
                        (Some(x), Some(y)) => stack.push((x, y)),
                        (None, None) => {}
                        _ => return false,
                    }
                    for (x, y) in a1.iter().zip(a2.iter()) {
                        if x.tag != y.tag || x.ctor_name != y.ctor_name || x.bindings != y.bindings
                        {
                            return false;
                        }
                        stack.push((&x.body, &y.body));
                    }
                    stack.push((s1, s2));
                }
                (
                    Self::If {
                        cond: c1,
                        then_br: t1,
                        else_br: e1,
                    },
                    Self::If {
                        cond: c2,
                        then_br: t2,
                        else_br: e2,
                    },
                ) => {
                    stack.push((e1, e2));
                    stack.push((t1, t2));
                    stack.push((c1, c2));
                }
                (
                    Self::App {
                        func: f1,
                        args: a1,
                        is_tail: t1,
                    },
                    Self::App {
                        func: f2,
                        args: a2,
                        is_tail: t2,
                    },
                ) => {
                    if f1 != f2 || t1 != t2 || a1.len() != a2.len() {
                        return false;
                    }
                    for (x, y) in a1.iter().zip(a2.iter()) {
                        stack.push((x, y));
                    }
                }
                (
                    Self::Closure {
                        func: f1,
                        captures: c1,
                    },
                    Self::Closure {
                        func: f2,
                        captures: c2,
                    },
                ) => {
                    if f1 != f2 || c1.len() != c2.len() {
                        return false;
                    }
                    for (x, y) in c1.iter().zip(c2.iter()) {
                        stack.push((x, y));
                    }
                }
                (
                    Self::CallClosure {
                        closure: c1,
                        args: a1,
                        is_tail: t1,
                    },
                    Self::CallClosure {
                        closure: c2,
                        args: a2,
                        is_tail: t2,
                    },
                ) => {
                    if t1 != t2 || a1.len() != a2.len() {
                        return false;
                    }
                    for (x, y) in a1.iter().zip(a2.iter()) {
                        stack.push((x, y));
                    }
                    stack.push((c1, c2));
                }
                (
                    Self::HostCall {
                        eff: e1,
                        op: o1,
                        args: a1,
                    },
                    Self::HostCall {
                        eff: e2,
                        op: o2,
                        args: a2,
                    },
                ) => {
                    if e1 != e2 || o1 != o2 || a1.len() != a2.len() {
                        return false;
                    }
                    stack.extend(a1.iter().zip(a2.iter()));
                }
                (
                    Self::Perform {
                        eff: e1,
                        op: o1,
                        effect_key: k1,
                        args: a1,
                    },
                    Self::Perform {
                        eff: e2,
                        op: o2,
                        effect_key: k2,
                        args: a2,
                    },
                ) => {
                    if e1 != e2 || o1 != o2 || k1 != k2 || a1.len() != a2.len() {
                        return false;
                    }
                    stack.extend(a1.iter().zip(a2.iter()));
                }
                (Self::MakeEffectWitness { arg: a1 }, Self::MakeEffectWitness { arg: a2 }) => {
                    if a1 != a2 {
                        return false;
                    }
                }
                (
                    Self::Handle {
                        body: b1,
                        handlers: h1,
                        ret: r1,
                    },
                    Self::Handle {
                        body: b2,
                        handlers: h2,
                        ret: r2,
                    },
                ) => {
                    if h1.len() != h2.len() {
                        return false;
                    }
                    match (r1, r2) {
                        (Some((v1, rb1)), Some((v2, rb2))) => {
                            if v1 != v2 {
                                return false;
                            }
                            stack.push((rb1, rb2));
                        }
                        (None, None) => {}
                        _ => return false,
                    }
                    for (x, y) in h1.iter().zip(h2.iter()) {
                        if x.op != y.op || x.params != y.params || x.kind != y.kind {
                            return false;
                        }
                        stack.push((&x.body, &y.body));
                    }
                    stack.push((b1, b2));
                }
                (
                    Self::HostOpaqueLit {
                        type_tag: t1,
                        handle: h1,
                    },
                    Self::HostOpaqueLit {
                        type_tag: t2,
                        handle: h2,
                    },
                ) => {
                    if t1 != t2 || h1 != h2 {
                        return false;
                    }
                }
                (
                    Self::BigIntLit { neg: n1, words: w1 },
                    Self::BigIntLit { neg: n2, words: w2 },
                ) => {
                    if n1 != n2 || w1 != w2 {
                        return false;
                    }
                }
                (Self::Assume { pred: p1, body: b1 }, Self::Assume { pred: p2, body: b2 }) => {
                    if p1 != p2 {
                        return false;
                    }
                    stack.push((b1, b2));
                }
                _ => return false,
            }
        }
        true
    }
}

impl Drop for FrontendExpr {
    fn drop(&mut self) {
        fn push_box(b: &mut Box<FrontendExpr>, work: &mut Vec<FrontendExpr>) {
            if !matches!(**b, FrontendExpr::UnitLit) {
                work.push(std::mem::replace(b.as_mut(), FrontendExpr::UnitLit));
            }
        }

        fn push_children(expr: &mut FrontendExpr, work: &mut Vec<FrontendExpr>) {
            match expr {
                FrontendExpr::Var(_)
                | FrontendExpr::IntLit(_)
                | FrontendExpr::BoolLit(_)
                | FrontendExpr::StrLit(_)
                | FrontendExpr::HostOpaqueLit { .. }
                | FrontendExpr::BigIntLit { .. }
                | FrontendExpr::FloatLit(_)
                | FrontendExpr::UnitLit
                | FrontendExpr::Erased => {}
                FrontendExpr::MakeEffectWitness { .. } => {}
                FrontendExpr::Let { value, body, .. }
                | FrontendExpr::LetThunk { value, body, .. } => {
                    push_box(value, work);
                    push_box(body, work);
                }
                FrontendExpr::LetRec { bindings, body } => {
                    for rb in std::mem::take(bindings) {
                        work.push(*rb.value);
                    }
                    push_box(body, work);
                }
                FrontendExpr::Force(e)
                | FrontendExpr::Resume(e)
                | FrontendExpr::Throw(e)
                | FrontendExpr::Assume { body: e, .. }
                | FrontendExpr::RecordGet { record: e, .. } => {
                    push_box(e, work);
                }
                FrontendExpr::While { cond: value, body }
                | FrontendExpr::TryCatch {
                    body: value,
                    handler: body,
                    ..
                }
                | FrontendExpr::RecordSet {
                    record: value,
                    value: body,
                    ..
                } => {
                    push_box(value, work);
                    push_box(body, work);
                }
                FrontendExpr::RecordMake { fields } => {
                    for (_, v) in std::mem::take(fields) {
                        work.push(v);
                    }
                }
                FrontendExpr::Join { body, cont, .. } => {
                    push_box(body, work);
                    push_box(cont, work);
                }
                FrontendExpr::Jump { args, .. }
                | FrontendExpr::Prim { args, .. }
                | FrontendExpr::App { args, .. }
                | FrontendExpr::BuiltinCall { args, .. }
                | FrontendExpr::HostCall { args, .. }
                | FrontendExpr::Perform { args, .. } => {
                    work.extend(std::mem::take(args));
                }
                FrontendExpr::MakeCon { fields, .. } => {
                    work.extend(std::mem::take(fields));
                }
                FrontendExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    push_box(scrutinee, work);
                    for alt in std::mem::take(alts) {
                        work.push(alt.body);
                    }
                    if let Some(mut d) = default.take() {
                        push_box(&mut d, work);
                    }
                }
                FrontendExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    push_box(cond, work);
                    push_box(then_br, work);
                    push_box(else_br, work);
                }
                FrontendExpr::Closure { captures, .. } => {
                    work.extend(std::mem::take(captures));
                }
                FrontendExpr::CallClosure { closure, args, .. } => {
                    push_box(closure, work);
                    work.extend(std::mem::take(args));
                }
                FrontendExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    push_box(body, work);
                    for h in std::mem::take(handlers) {
                        work.push(h.body);
                    }
                    if let Some((_, mut rb)) = ret.take() {
                        push_box(&mut rb, work);
                    }
                }
            }
        }

        if matches!(
            self,
            Self::Var(_)
                | Self::IntLit(_)
                | Self::BoolLit(_)
                | Self::StrLit(_)
                | Self::HostOpaqueLit { .. }
                | Self::BigIntLit { .. }
                | Self::UnitLit
                | Self::Erased
        ) {
            return;
        }
        let mut work = Vec::new();
        push_children(self, &mut work);
        while let Some(mut node) = work.pop() {
            push_children(&mut node, &mut work);
        }
    }
}

fn is_atomic_frontend_whnf(expr: &FrontendExpr) -> bool {
    matches!(
        expr,
        FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::Closure { .. }
    )
}

fn is_already_forced_frontend(expr: &FrontendExpr) -> bool {
    matches!(expr, FrontendExpr::Force(_) | FrontendExpr::MakeCon { .. })
        || matches!(
            expr,
            FrontendExpr::IntLit(_)
                | FrontendExpr::BoolLit(_)
                | FrontendExpr::StrLit(_)
                | FrontendExpr::HostOpaqueLit { .. }
                | FrontendExpr::BigIntLit { .. }
                | FrontendExpr::FloatLit(_)
                | FrontendExpr::UnitLit
                | FrontendExpr::Erased
                | FrontendExpr::Closure { .. }
        )
}

/// Wraps a non-atomic `FrontendExpr` in a `LetThunk` boundary using `cycle_mode`.
///
/// Atomic values and closures are already in WHNF and returned unchanged.
pub fn wrap_thunk_boundary(
    thunk_name: impl Into<String>,
    cycle_mode: CycleMode,
    expr: FrontendExpr,
) -> FrontendExpr {
    if is_atomic_frontend_whnf(&expr) {
        return expr;
    }
    let name = thunk_name.into();
    FrontendExpr::LetThunk {
        name: name.clone(),
        cycle_mode,
        value: Box::new(expr),
        body: Box::new(FrontendExpr::Var(name)),
    }
}

/// Forces a `FrontendExpr` at a strict consumption boundary if it is not already in WHNF.
pub fn force_thunk_boundary(expr: FrontendExpr) -> FrontendExpr {
    if is_already_forced_frontend(&expr) {
        return expr;
    }
    FrontendExpr::Force(Box::new(expr))
}

/// Calls a lazy function `func` from a strict caller by delaying non-atomic arguments
/// in `LetThunk` bindings and optionally forcing the result at the boundary.
pub fn wrap_strict_to_lazy_call(
    func: impl Into<String>,
    args: Vec<FrontendExpr>,
    cycle_mode: CycleMode,
    force_result: bool,
    temp_prefix: &str,
) -> FrontendExpr {
    let mut delayed_bindings = Vec::new();
    let mut call_args = Vec::with_capacity(args.len());
    for (idx, arg) in args.into_iter().enumerate() {
        if is_atomic_frontend_whnf(&arg) {
            call_args.push(arg);
        } else {
            let name = format!("{temp_prefix}_{idx}");
            delayed_bindings.push((name.clone(), arg));
            call_args.push(FrontendExpr::Var(name));
        }
    }
    let call = FrontendExpr::App {
        func: func.into(),
        args: call_args,
        is_tail: false,
    };
    let result = if force_result {
        force_thunk_boundary(call)
    } else {
        call
    };
    delayed_bindings
        .into_iter()
        .rev()
        .fold(result, |body, (name, value)| FrontendExpr::LetThunk {
            name,
            cycle_mode,
            value: Box::new(value),
            body: Box::new(body),
        })
}

/// Wraps a non-atomic `CoreExpr` in a `CoreExpr::LetThunk` boundary using `cycle_mode`.
pub fn core_wrap_thunk_boundary(
    thunk_name: SymId,
    cycle_mode: CycleMode,
    expr: CoreExpr,
) -> CoreExpr {
    if matches!(
        expr,
        CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::Closure { .. }
    ) {
        return expr;
    }
    CoreExpr::LetThunk {
        name: thunk_name,
        cycle_mode,
        value: Box::new(expr),
        body: Box::new(CoreExpr::Var(thunk_name)),
    }
}

/// Forces a `CoreExpr` at a strict consumption boundary if it is not already in WHNF.
pub fn core_force_boundary(expr: CoreExpr) -> CoreExpr {
    if matches!(
        expr,
        CoreExpr::Force(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased
            | CoreExpr::MakeCon { .. }
            | CoreExpr::Closure { .. }
    ) {
        return expr;
    }
    CoreExpr::Force(Box::new(expr))
}

use crate::sym::{SymIdMap, SymTable};

fn is_unsupported_call(expr: &CoreExpr, syms: &SymTable) -> bool {
    matches!(expr, CoreExpr::BuiltinCall { name, .. } if syms.resolve(*name) == UNSUPPORTED_BUILTIN)
}

pub fn core_expr_to_frontend(expr: &CoreExpr, syms: &SymTable) -> FrontendExpr {
    match expr {
        CoreExpr::Var(v) => FrontendExpr::Var(syms.resolve(*v).to_owned()),
        CoreExpr::IntLit(n) => FrontendExpr::IntLit(*n),
        CoreExpr::BoolLit(b) => FrontendExpr::BoolLit(*b),
        CoreExpr::StrLit(s) => FrontendExpr::StrLit(s.clone()),
        CoreExpr::HostOpaqueLit { type_tag, handle } => FrontendExpr::HostOpaqueLit {
            type_tag: type_tag.clone(),
            handle: *handle,
        },
        CoreExpr::BigIntLit { neg, words } => FrontendExpr::BigIntLit {
            neg: *neg,
            words: words.clone(),
        },
        CoreExpr::FloatLit(bits) => FrontendExpr::FloatLit(f64::from_bits(*bits)),
        CoreExpr::UnitLit => FrontendExpr::UnitLit,
        CoreExpr::Erased => FrontendExpr::Erased,
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => FrontendExpr::Let {
            name: syms.resolve(*name).to_owned(),
            value: Box::new(core_expr_to_frontend(value, syms)),
            body: Box::new(core_expr_to_frontend(body, syms)),
            purity: Some(*purity),
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => FrontendExpr::LetThunk {
            name: syms.resolve(*name).to_owned(),
            cycle_mode: *cycle_mode,
            value: Box::new(core_expr_to_frontend(value, syms)),
            body: Box::new(core_expr_to_frontend(body, syms)),
        },
        CoreExpr::LetRec { bindings, body } => FrontendExpr::LetRec {
            bindings: bindings
                .iter()
                .map(|b| FrontendRecBinding {
                    name: syms.resolve(b.name).to_owned(),
                    cycle_mode: b.cycle_mode,
                    value: Box::new(core_expr_to_frontend(&b.value, syms)),
                })
                .collect(),
            body: Box::new(core_expr_to_frontend(body, syms)),
        },
        CoreExpr::Force(e) => FrontendExpr::Force(Box::new(core_expr_to_frontend(e, syms))),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => FrontendExpr::Join {
            name: syms.resolve(*name).to_owned(),
            params: params.iter().map(|p| syms.resolve(*p).to_owned()).collect(),
            body: Box::new(core_expr_to_frontend(body, syms)),
            cont: Box::new(core_expr_to_frontend(cont, syms)),
        },
        CoreExpr::Jump { name, args } => FrontendExpr::Jump {
            name: syms.resolve(*name).to_owned(),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::Prim { op, kind, args } => FrontendExpr::Prim {
            op: *op,
            kind: *kind,
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => FrontendExpr::MakeCon {
            tag: *tag,
            ctor_name: syms.resolve(*ctor_name).to_owned(),
            fields: fields
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => FrontendExpr::Case {
            scrutinee: Box::new(core_expr_to_frontend(scrutinee, syms)),
            alts: alts
                .iter()
                .map(|a| FrontendAlt {
                    tag: a.tag,
                    ctor_name: syms.resolve(a.ctor_name).to_owned(),
                    bindings: a
                        .bindings
                        .iter()
                        .map(|b| syms.resolve(*b).to_owned())
                        .collect(),
                    body: core_expr_to_frontend(&a.body, syms),
                })
                .collect(),
            default: default
                .as_ref()
                .map(|d| Box::new(core_expr_to_frontend(d, syms))),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => FrontendExpr::If {
            cond: Box::new(core_expr_to_frontend(cond, syms)),
            then_br: Box::new(core_expr_to_frontend(then_br, syms)),
            else_br: Box::new(core_expr_to_frontend(else_br, syms)),
        },
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => FrontendExpr::App {
            func: syms.resolve(*func).to_owned(),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
            is_tail: *is_tail,
        },
        CoreExpr::BuiltinCall { name, args } => FrontendExpr::BuiltinCall {
            name: syms.resolve(*name).to_owned(),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::Closure { func, captures } => FrontendExpr::Closure {
            func: syms.resolve(*func).to_owned(),
            captures: captures
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => FrontendExpr::CallClosure {
            closure: Box::new(core_expr_to_frontend(closure, syms)),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
            is_tail: *is_tail,
        },
        CoreExpr::HostCall { eff, op, args } => FrontendExpr::HostCall {
            eff: eff.map(|e| syms.resolve(e).to_owned()),
            op: syms.resolve(*op).to_owned(),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => FrontendExpr::Perform {
            effect_key: effect_key
                .as_ref()
                .map(|key| map_effect_key(key, &mut |expr| core_expr_to_frontend(expr, syms))),
            eff: eff.map(|e| syms.resolve(e).to_owned()),
            op: syms.resolve(*op).to_owned(),
            args: args
                .iter()
                .map(|a| core_expr_to_frontend(a, syms))
                .collect(),
        },
        CoreExpr::MakeEffectWitness { arg } => FrontendExpr::MakeEffectWitness {
            arg: map_effect_arg(arg, &mut |expr| core_expr_to_frontend(expr, syms)),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => FrontendExpr::Handle {
            body: Box::new(core_expr_to_frontend(body, syms)),
            handlers: handlers
                .iter()
                .map(|h| FrontendHandler {
                    op: syms.resolve(h.op).to_owned(),
                    effect_match: h.effect_match.as_ref().map(|matcher| {
                        map_effect_match(matcher, &mut |expr| core_expr_to_frontend(expr, syms))
                    }),
                    params: h
                        .params
                        .iter()
                        .map(|p| syms.resolve(*p).to_owned())
                        .collect(),
                    kind: h.kind,
                    body: core_expr_to_frontend(&h.body, syms),
                })
                .collect(),
            ret: ret.as_ref().map(|(v, b)| {
                (
                    syms.resolve(*v).to_owned(),
                    Box::new(core_expr_to_frontend(b, syms)),
                )
            }),
        },
        CoreExpr::Resume(e) => FrontendExpr::Resume(Box::new(core_expr_to_frontend(e, syms))),
        CoreExpr::Assume { pred, body } => FrontendExpr::Assume {
            pred: pred.clone(),
            body: Box::new(core_expr_to_frontend(body, syms)),
        },
        CoreExpr::While { cond, body } => FrontendExpr::While {
            cond: Box::new(core_expr_to_frontend(cond, syms)),
            body: Box::new(core_expr_to_frontend(body, syms)),
        },
        // `lower_frontend_expr` gives `__unsupported` this form (root ADR 0259).
        CoreExpr::Throw(e) if is_unsupported_call(e, syms) => core_expr_to_frontend(e, syms),
        CoreExpr::Throw(e) => FrontendExpr::Throw(Box::new(core_expr_to_frontend(e, syms))),
        CoreExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => FrontendExpr::TryCatch {
            body: Box::new(core_expr_to_frontend(body, syms)),
            catch_var: syms.resolve(*catch_var).to_owned(),
            handler: Box::new(core_expr_to_frontend(handler, syms)),
        },
        CoreExpr::RecordMake { fields } => FrontendExpr::RecordMake {
            fields: fields
                .iter()
                .map(|(l, v)| (syms.resolve(*l).to_owned(), core_expr_to_frontend(v, syms)))
                .collect(),
        },
        CoreExpr::RecordGet { record, label } => FrontendExpr::RecordGet {
            record: Box::new(core_expr_to_frontend(record, syms)),
            label: syms.resolve(*label).to_owned(),
        },
        CoreExpr::RecordSet {
            record,
            label,
            value,
        } => FrontendExpr::RecordSet {
            record: Box::new(core_expr_to_frontend(record, syms)),
            label: syms.resolve(*label).to_owned(),
            value: Box::new(core_expr_to_frontend(value, syms)),
        },
    }
}

pub fn core_func_to_frontend(func: &CoreFunc, syms: &SymTable) -> FrontendFunc {
    FrontendFunc {
        name: func.name.clone(),
        is_pub: func.is_pub,
        params: func.params.clone(),
        param_types: func.param_types.clone(),
        ret_type: func.ret_type,
        constraints: func.constraints.clone(),
        erased_params: func.erased_params.clone(),
        unique_params: func.unique_params.clone(),
        assumes: func.assumes.clone(),
        inline_hint: func.inline_hint,
        body: core_expr_to_frontend(&func.body, syms),
    }
}

pub fn lower_frontend_core(module: &FrontendCoreModule) -> Result<CoreProgram, LowerError> {
    module.validate().map_err(LowerError::new)?;

    let mut syms = SymTable::with_capacity(module.funcs.len() * 4 + module.ctors.len() + 32);
    let mut raw_ctors = default_ctors();
    for c in &module.ctors {
        raw_ctors.insert(
            c.name.clone(),
            CtorInfo {
                tag: c.tag,
                arity: c.arity,
                field_names: c.field_names.clone(),
                field_types: c.field_types.clone(),
            },
        );
    }
    let mut ctors = SymIdMap::with_capacity(raw_ctors.len());
    for (name, info) in raw_ctors {
        let id = syms.intern_owned(name);
        ctors.insert(id, info);
    }

    let mut builtins = default_builtins();
    for b in &module.builtins {
        builtins.insert(
            b.name.clone(),
            BuiltinFnInfo {
                arity: b.arity,
                kind: b.kind,
            },
        );
    }

    let host_effects = module
        .host_effects
        .iter()
        .map(|h| CoreHostEffect {
            eff: h.eff.clone(),
            op: h.op.clone(),
            params: h.params.clone(),
            ret: h.ret,
            purity: h.purity,
            import_module: h.import_module.clone(),
            import_name: h.import_name.clone(),
            metered: h.metered,
        })
        .collect::<Vec<_>>();

    let (module_has_handle, handled_ops) = collect_module_handled_ops(module);
    let legacy_ctx = LegacyHostCallCtx {
        host_effects: &host_effects,
        module_has_handle,
        handled_ops: &handled_ops,
    };

    let mut funcs = Vec::with_capacity(module.funcs.len());
    let mut func_by_sym = SymIdMap::with_capacity(module.funcs.len());
    for f in &module.funcs {
        let body = lower_frontend_expr(&f.body, &builtins, &mut syms)?;
        let body = if legacy_ctx.has_any_host_effect() {
            normalize_legacy_performs(body, &legacy_ctx, &syms)
        } else {
            body
        };
        if !f.erased_params.is_empty() {
            let mut fv = BTreeSet::new();
            collect_free_vars(&body, &mut fv);
            for &idx in &f.erased_params {
                if let Some(param_name) = f.params.get(idx)
                    && let Some(param_id) = syms.get(param_name)
                    && fv.contains(&param_id)
                {
                    return Err(LowerError::new(format!(
                        "func '{}' erased parameter '{}' (index {}) is referenced in body",
                        f.name, param_name, idx
                    )));
                }
            }
        }
        let purity = infer_expr_purity_with_syms(&body, &syms);
        let func_id = syms.intern(&f.name);
        func_by_sym.insert(func_id, funcs.len());
        funcs.push(CoreFunc {
            name: f.name.clone(),
            is_pub: f.is_pub,
            params: f.params.clone(),
            param_types: f.param_types.clone(),
            ret_type: f.ret_type,
            erased_params: f.erased_params.clone(),
            unique_params: f.unique_params.clone(),
            constraints: f.constraints.clone(),
            assumes: f.assumes.clone(),
            inline_hint: f.inline_hint,
            purity,
            body,
        });
    }

    for caf in &module.cafs {
        if let Some(f) = funcs.iter_mut().find(|f| f.name == caf.func) {
            f.inline_hint = InlineHint::Never;
        }
    }

    Ok(CoreProgram {
        syms,
        funcs,
        func_by_sym,
        ctors,
        host_effects,
        origins: module.origins.clone(),
        cafs: module.cafs.clone(),
    })
}

struct LegacyHostCallCtx<'a> {
    host_effects: &'a [CoreHostEffect],
    module_has_handle: bool,
    handled_ops: &'a BTreeSet<String>,
}

impl<'a> LegacyHostCallCtx<'a> {
    fn has_any_host_effect(&self) -> bool {
        !self.host_effects.is_empty()
    }

    fn should_normalize_perform(&self, eff: Option<&str>, op: &str) -> bool {
        if self.module_has_handle && self.handled_ops.contains(op) {
            return false;
        }
        if let Some(e) = eff
            && self
                .host_effects
                .iter()
                .any(|h| h.eff.as_deref() == Some(e) && h.op == op)
        {
            return true;
        }
        self.host_effects.iter().any(|h| h.op == op)
    }
}

fn collect_module_handled_ops(module: &FrontendCoreModule) -> (bool, BTreeSet<String>) {
    let mut has_handle = false;
    let mut ops = BTreeSet::new();
    let mut stack = Vec::new();
    for f in &module.funcs {
        stack.push(&f.body);
        while let Some(expr) = stack.pop() {
            match expr {
                FrontendExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    has_handle = true;
                    for h in handlers {
                        ops.insert(h.op.clone());
                        stack.push(&h.body);
                    }
                    if let Some((_, r)) = ret {
                        stack.push(r);
                    }
                    stack.push(body);
                }
                FrontendExpr::Let { value, body, .. }
                | FrontendExpr::LetThunk { value, body, .. }
                | FrontendExpr::Join {
                    body, cont: value, ..
                }
                | FrontendExpr::While { cond: value, body }
                | FrontendExpr::TryCatch {
                    body: value,
                    handler: body,
                    ..
                } => {
                    stack.push(value);
                    stack.push(body);
                }
                FrontendExpr::LetRec { bindings, body } => {
                    for b in bindings {
                        stack.push(&b.value);
                    }
                    stack.push(body);
                }
                FrontendExpr::Force(e)
                | FrontendExpr::Resume(e)
                | FrontendExpr::Throw(e)
                | FrontendExpr::Assume { body: e, .. }
                | FrontendExpr::RecordGet { record: e, .. } => stack.push(e),
                FrontendExpr::RecordMake { fields } => {
                    for (_, v) in fields {
                        stack.push(v);
                    }
                }
                FrontendExpr::RecordSet { record, value, .. } => {
                    stack.push(record);
                    stack.push(value);
                }
                FrontendExpr::Prim { args, .. }
                | FrontendExpr::App { args, .. }
                | FrontendExpr::BuiltinCall { args, .. }
                | FrontendExpr::MakeCon { fields: args, .. }
                | FrontendExpr::Closure { captures: args, .. }
                | FrontendExpr::HostCall { args, .. }
                | FrontendExpr::Perform { args, .. }
                | FrontendExpr::Jump { args, .. } => stack.extend(args),
                FrontendExpr::CallClosure { closure, args, .. } => {
                    stack.push(closure);
                    stack.extend(args);
                }
                FrontendExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    stack.push(cond);
                    stack.push(then_br);
                    stack.push(else_br);
                }
                FrontendExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    stack.push(scrutinee);
                    for a in alts {
                        stack.push(&a.body);
                    }
                    if let Some(d) = default {
                        stack.push(d);
                    }
                }
                FrontendExpr::Var(_)
                | FrontendExpr::IntLit(_)
                | FrontendExpr::BoolLit(_)
                | FrontendExpr::StrLit(_)
                | FrontendExpr::HostOpaqueLit { .. }
                | FrontendExpr::BigIntLit { .. }
                | FrontendExpr::FloatLit(_)
                | FrontendExpr::UnitLit
                | FrontendExpr::Erased
                | FrontendExpr::MakeEffectWitness { .. } => {}
            }
        }
    }
    (has_handle, ops)
}

fn normalize_legacy_performs(
    expr: CoreExpr,
    ctx: &LegacyHostCallCtx<'_>,
    syms: &SymTable,
) -> CoreExpr {
    crate::mcore::rewrite_bottom_up(expr, &mut |e| match e {
        CoreExpr::Perform { eff, op, args, .. }
            if ctx.should_normalize_perform(eff.map(|s| syms.resolve(s)), syms.resolve(op)) =>
        {
            CoreExpr::HostCall { eff, op, args }
        }
        other => other,
    })
}

fn lower_frontend_let_spine(
    expr: &FrontendExpr,
    builtins: &BTreeMap<String, BuiltinFnInfo>,
    syms: &mut SymTable,
) -> Result<CoreExpr, LowerError> {
    let mut cursor = expr;
    let mut bindings = Vec::new();
    while let FrontendExpr::Let {
        name,
        value,
        body,
        purity,
    } = cursor
    {
        let lowered_value = lower_frontend_expr(value, builtins, syms)?;
        bindings.push((name.as_str(), lowered_value, *purity));
        cursor = body;
    }
    let mut lowered_body = lower_frontend_expr(cursor, builtins, syms)?;
    for (name, value, purity) in bindings.into_iter().rev() {
        let purity = purity.unwrap_or_else(|| infer_expr_purity_with_syms(&value, syms));
        lowered_body = CoreExpr::Let {
            name: syms.intern(name),
            value: Box::new(value),
            body: Box::new(lowered_body),
            purity,
        };
    }
    Ok(lowered_body)
}

pub(crate) fn lower_frontend_expr(
    expr: &FrontendExpr,
    builtins: &BTreeMap<String, BuiltinFnInfo>,
    syms: &mut SymTable,
) -> Result<CoreExpr, LowerError> {
    match expr {
        FrontendExpr::Var(v) => Ok(CoreExpr::Var(syms.intern(v))),
        FrontendExpr::IntLit(n) => Ok(CoreExpr::IntLit(*n)),
        FrontendExpr::BoolLit(b) => Ok(CoreExpr::BoolLit(*b)),
        FrontendExpr::StrLit(s) => Ok(CoreExpr::StrLit(s.clone())),
        FrontendExpr::HostOpaqueLit { type_tag, handle } => Ok(CoreExpr::HostOpaqueLit {
            type_tag: type_tag.clone(),
            handle: *handle,
        }),
        FrontendExpr::BigIntLit { neg, words } => Ok(CoreExpr::BigIntLit {
            neg: *neg,
            words: words.clone(),
        }),
        FrontendExpr::FloatLit(v) => Ok(CoreExpr::FloatLit(v.to_bits())),
        FrontendExpr::UnitLit => Ok(CoreExpr::UnitLit),
        FrontendExpr::Erased => Ok(CoreExpr::Erased),
        FrontendExpr::Let { .. } => lower_frontend_let_spine(expr, builtins, syms),
        FrontendExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => Ok(CoreExpr::LetThunk {
            name: syms.intern(name),
            cycle_mode: *cycle_mode,
            value: Box::new(lower_frontend_expr(value, builtins, syms)?),
            body: Box::new(lower_frontend_expr(body, builtins, syms)?),
        }),
        FrontendExpr::LetRec { bindings, body } => {
            let mut seen = BTreeSet::new();
            let mut core_bindings = Vec::with_capacity(bindings.len());
            for b in bindings {
                if b.name.is_empty() {
                    return Err(LowerError::new("empty binding name in LetRec"));
                }
                let name_id = syms.intern(&b.name);
                if !seen.insert(name_id) {
                    return Err(LowerError::new(format!(
                        "duplicate binding '{}' in LetRec",
                        b.name
                    )));
                }
                core_bindings.push(crate::mcore::CoreRecBinding {
                    name: name_id,
                    cycle_mode: b.cycle_mode,
                    value: lower_frontend_expr(&b.value, builtins, syms)?,
                });
            }
            Ok(CoreExpr::LetRec {
                bindings: core_bindings,
                body: Box::new(lower_frontend_expr(body, builtins, syms)?),
            })
        }
        FrontendExpr::Force(e) => Ok(CoreExpr::Force(Box::new(lower_frontend_expr(
            e, builtins, syms,
        )?))),
        FrontendExpr::Join {
            name,
            params,
            body,
            cont,
        } => Ok(CoreExpr::Join {
            name: syms.intern(name),
            params: params.iter().map(|p| syms.intern(p)).collect(),
            body: Box::new(lower_frontend_expr(body, builtins, syms)?),
            cont: Box::new(lower_frontend_expr(cont, builtins, syms)?),
        }),
        FrontendExpr::Jump { name, args } => Ok(CoreExpr::Jump {
            name: syms.intern(name),
            args: lower_frontend_exprs(args, builtins, syms)?,
        }),
        FrontendExpr::Prim { op, kind, args } => Ok(CoreExpr::Prim {
            op: *op,
            kind: *kind,
            args: lower_frontend_exprs(args, builtins, syms)?,
        }),
        FrontendExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => Ok(CoreExpr::MakeCon {
            tag: *tag,
            ctor_name: syms.intern(ctor_name),
            fields: lower_frontend_exprs(fields, builtins, syms)?,
        }),
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut out_alts = Vec::with_capacity(alts.len());
            for a in alts {
                out_alts.push(CoreAlt {
                    tag: a.tag,
                    ctor_name: syms.intern(&a.ctor_name),
                    bindings: a.bindings.iter().map(|b| syms.intern(b)).collect(),
                    body: lower_frontend_expr(&a.body, builtins, syms)?,
                });
            }
            let out_def = match default {
                Some(d) => Some(Box::new(lower_frontend_expr(d, builtins, syms)?)),
                None => None,
            };
            Ok(CoreExpr::Case {
                scrutinee: Box::new(lower_frontend_expr(scrutinee, builtins, syms)?),
                alts: out_alts,
                default: out_def,
            })
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => Ok(CoreExpr::If {
            cond: Box::new(lower_frontend_expr(cond, builtins, syms)?),
            then_br: Box::new(lower_frontend_expr(then_br, builtins, syms)?),
            else_br: Box::new(lower_frontend_expr(else_br, builtins, syms)?),
        }),
        FrontendExpr::App {
            func,
            args,
            is_tail,
        } => Ok(CoreExpr::App {
            func: syms.intern(func),
            args: lower_frontend_exprs(args, builtins, syms)?,
            is_tail: *is_tail,
        }),
        FrontendExpr::BuiltinCall { name, args } => {
            let lowered_args = lower_frontend_exprs(args, builtins, syms)?;
            if let Some(binfo) = builtins.get(name) {
                if binfo.arity != lowered_args.len() {
                    return Err(LowerError::new(format!(
                        "builtin '{}' expects {} args, got {}",
                        name,
                        binfo.arity,
                        lowered_args.len()
                    )));
                }
                if binfo.kind == BuiltinKind::Div && lowered_args.len() == 2 {
                    return Ok(CoreExpr::Prim {
                        op: PrimOp::Div,
                        kind: IntKind::Unresolved,
                        args: lowered_args,
                    });
                }
            }
            let call = CoreExpr::BuiltinCall {
                name: syms.intern(name),
                args: lowered_args,
            };
            // Purity is inferred without the names of builtins, so `Throw` marks this call as an
            // effect: it stops the program even if its value is unused (root ADR 0259). The
            // argument stops first, so nothing is thrown.
            Ok(if name == UNSUPPORTED_BUILTIN {
                CoreExpr::Throw(Box::new(call))
            } else {
                call
            })
        }
        FrontendExpr::Closure { func, captures } => Ok(CoreExpr::Closure {
            func: syms.intern(func),
            captures: lower_frontend_exprs(captures, builtins, syms)?,
        }),
        FrontendExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => Ok(CoreExpr::CallClosure {
            closure: Box::new(lower_frontend_expr(closure, builtins, syms)?),
            args: lower_frontend_exprs(args, builtins, syms)?,
            is_tail: *is_tail,
        }),
        FrontendExpr::HostCall { eff, op, args } => Ok(CoreExpr::HostCall {
            eff: eff.as_deref().map(|e| syms.intern(e)),
            op: syms.intern(op),
            args: lower_frontend_exprs(args, builtins, syms)?,
        }),
        FrontendExpr::Perform {
            eff,
            op,
            effect_key,
            args,
        } => Ok(CoreExpr::Perform {
            effect_key: effect_key
                .as_ref()
                .map(|key| {
                    try_map_effect_key(key, &mut |expr| lower_frontend_expr(expr, builtins, syms))
                })
                .transpose()?,
            eff: eff.as_deref().map(|e| syms.intern(e)),
            op: syms.intern(op),
            args: lower_frontend_exprs(args, builtins, syms)?,
        }),
        FrontendExpr::MakeEffectWitness { arg } => Ok(CoreExpr::MakeEffectWitness {
            arg: try_map_effect_arg(arg, &mut |expr| lower_frontend_expr(expr, builtins, syms))?,
        }),
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut out_handlers = Vec::with_capacity(handlers.len());
            for h in handlers {
                out_handlers.push(CoreHandler {
                    op: syms.intern(&h.op),
                    effect_match: h
                        .effect_match
                        .as_ref()
                        .map(|matcher| {
                            try_map_effect_match(matcher, &mut |expr| {
                                lower_frontend_expr(expr, builtins, syms)
                            })
                        })
                        .transpose()?,
                    params: h.params.iter().map(|p| syms.intern(p)).collect(),
                    kind: h.kind,
                    body: lower_frontend_expr(&h.body, builtins, syms)?,
                });
            }
            let out_ret = match ret {
                Some((v, b)) => Some((
                    syms.intern(v),
                    Box::new(lower_frontend_expr(b, builtins, syms)?),
                )),
                None => None,
            };
            Ok(CoreExpr::Handle {
                body: Box::new(lower_frontend_expr(body, builtins, syms)?),
                handlers: out_handlers,
                ret: out_ret,
            })
        }
        FrontendExpr::Resume(e) => Ok(CoreExpr::Resume(Box::new(lower_frontend_expr(
            e, builtins, syms,
        )?))),
        FrontendExpr::Assume { pred, body } => Ok(CoreExpr::Assume {
            pred: pred.clone(),
            body: Box::new(lower_frontend_expr(body, builtins, syms)?),
        }),
        FrontendExpr::While { cond, body } => Ok(CoreExpr::While {
            cond: Box::new(lower_frontend_expr(cond, builtins, syms)?),
            body: Box::new(lower_frontend_expr(body, builtins, syms)?),
        }),
        FrontendExpr::Throw(e) => Ok(CoreExpr::Throw(Box::new(lower_frontend_expr(
            e, builtins, syms,
        )?))),
        FrontendExpr::TryCatch {
            body,
            catch_var,
            handler,
        } => Ok(CoreExpr::TryCatch {
            body: Box::new(lower_frontend_expr(body, builtins, syms)?),
            catch_var: syms.intern(catch_var),
            handler: Box::new(lower_frontend_expr(handler, builtins, syms)?),
        }),
        FrontendExpr::RecordMake { fields } => {
            let mut out_fields = Vec::with_capacity(fields.len());
            for (l, v) in fields {
                out_fields.push((syms.intern(l), lower_frontend_expr(v, builtins, syms)?));
            }
            Ok(CoreExpr::RecordMake { fields: out_fields })
        }
        FrontendExpr::RecordGet { record, label } => Ok(CoreExpr::RecordGet {
            record: Box::new(lower_frontend_expr(record, builtins, syms)?),
            label: syms.intern(label),
        }),
        FrontendExpr::RecordSet {
            record,
            label,
            value,
        } => Ok(CoreExpr::RecordSet {
            record: Box::new(lower_frontend_expr(record, builtins, syms)?),
            label: syms.intern(label),
            value: Box::new(lower_frontend_expr(value, builtins, syms)?),
        }),
    }
}

fn lower_frontend_exprs(
    exprs: &[FrontendExpr],
    builtins: &BTreeMap<String, BuiltinFnInfo>,
    syms: &mut SymTable,
) -> Result<Vec<CoreExpr>, LowerError> {
    let mut out = Vec::with_capacity(exprs.len());
    for e in exprs {
        out.push(lower_frontend_expr(e, builtins, syms)?);
    }
    Ok(out)
}

impl FrontendCoreModule {
    /// Validates structural invariants of a `FrontendCoreModule` without requiring
    /// cross-module closure targets to be present in `self.funcs` (used before linking).
    pub fn validate_structural(&self) -> Result<(), String> {
        if self.schema_version != MCORE_IR_SCHEMA_VERSION
            && self.schema_version != MCORE_IR_SCHEMA_VERSION_V2
        {
            return Err(format!(
                "unsupported mcore-ir schema_version {} (expected {} or {})",
                self.schema_version, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2
            ));
        }

        for he in &self.host_effects {
            if !matches!(he.purity, Purity::ReadOnlyEffect | Purity::MutOrHostEffect) {
                return Err(format!(
                    "host effect '{}' must have ReadOnlyEffect or MutOrHostEffect purity",
                    he.op
                ));
            }
            if he.op.is_empty() {
                return Err("host effect operation name must not be empty".to_owned());
            }
        }

        for c in &self.ctors {
            if c.arity != c.field_names.len() {
                return Err(format!(
                    "ctor '{}' arity {} does not match field_names length {}",
                    c.name,
                    c.arity,
                    c.field_names.len()
                ));
            }
            if c.field_types.len() != c.arity {
                return Err(format!(
                    "ctor '{}' arity {} does not match field_types length {}",
                    c.name,
                    c.arity,
                    c.field_types.len()
                ));
            }
        }

        let has_effect_witnesses = self.funcs.iter().any(|func| {
            expr_has_effect_keys(&func.body)
                || func.param_types.contains(&FrontendValType::EffectWitness)
                || func.ret_type == FrontendValType::EffectWitness
        });
        if has_effect_witnesses {
            const RESERVED_TAGS: [u32; 10] = [
                0x454b_4559,
                0x454b_5459,
                0x454b_4e49,
                0x454b_434f,
                0x454b_494e,
                0x454b_5241,
                0x454b_4348,
                0x454b_5354,
                0x454b_5359,
                0x454b_5455,
            ];
            for ctor in &self.ctors {
                if ctor.name.starts_with("__Effect") || RESERVED_TAGS.contains(&ctor.tag) {
                    return Err(format!(
                        "constructor '{}' conflicts with the internal effect witness representation",
                        ctor.name
                    ));
                }
            }
        }

        for he in &self.host_effects {
            if he.params.contains(&FrontendValType::EffectWitness)
                || he.ret == FrontendValType::EffectWitness
            {
                return Err(format!("host effect '{}' exposes an effect witness", he.op));
            }
        }
        for ctor in &self.ctors {
            if ctor.field_types.contains(&FrontendValType::EffectWitness) {
                return Err(format!(
                    "constructor '{}' exposes an effect witness",
                    ctor.name
                ));
            }
        }
        for f in &self.funcs {
            if f.is_pub
                && (f.param_types.contains(&FrontendValType::EffectWitness)
                    || f.ret_type == FrontendValType::EffectWitness)
            {
                return Err(format!(
                    "public function '{}' exposes an effect witness",
                    f.name
                ));
            }
            if f.param_types.len() != f.params.len() {
                return Err(format!(
                    "func '{}' params length {} does not match param_types length {}",
                    f.name,
                    f.params.len(),
                    f.param_types.len()
                ));
            }
            for &idx in &f.erased_params {
                if idx >= f.params.len() {
                    return Err(format!(
                        "func '{}' erased_params index {} out of bounds for {} params",
                        f.name,
                        idx,
                        f.params.len()
                    ));
                }
            }
            for &idx in &f.unique_params {
                if idx >= f.params.len() {
                    return Err(format!(
                        "func '{}' unique_params index {} out of bounds for {} params",
                        f.name,
                        idx,
                        f.params.len()
                    ));
                }
            }
            check_expr_depth(&f.body, MCORE_MAX_EXPR_DEPTH)?;
            validate_effect_sites(&f.body, &f.param_types)?;
            check_expr_bigint_bounds(&f.body)?;
            if expr_any(
                &f.body,
                &|e| matches!(e, FrontendExpr::Prim { op, .. } if op.is_exact_library_only()),
            ) {
                return Err(format!(
                    "func '{}' uses an operation of the exact-integer library",
                    f.name
                ));
            }
            if expr_any(
                &f.body,
                &|e| matches!(e, FrontendExpr::Prim { op, kind, .. } if *kind != IntKind::Unresolved && !op.has_int_kind()),
            ) {
                return Err(format!(
                    "func '{}' has an integer kind on an operation that has none",
                    f.name
                ));
            }
        }

        Ok(())
    }

    /// Validates structural invariants, self-contained closure targets, and the argument counts of
    /// direct calls of a `FrontendCoreModule`.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_structural()?;
        let mut arity: HashMap<&str, usize> = HashMap::new();
        for f in &self.funcs {
            if arity.insert(&f.name, f.params.len()).is_some() {
                return Err(format!("func '{}' is defined twice", f.name));
            }
        }
        for f in &self.funcs {
            check_call_arity(f, &arity)?;
        }
        self.validate_cafs()
    }

    /// Whether the body of `f` itself changes state or calls a host effect that does more
    /// than read, so that `f` cannot be in `cafs` (ADR 0162). The functions that it calls
    /// do not count.
    pub fn caf_body_has_effects(&self, f: &FrontendFunc) -> Result<bool, String> {
        let builtins = default_builtins();
        let mut syms = crate::sym::SymTable::new();
        let body = lower_frontend_expr(&f.body, &builtins, &mut syms)
            .map_err(|e| format!("CAF '{}': {e}", f.name))?;
        // Host calls take the purity declared in `host_effects`; read-only ones are kept
        // as evaluations of their arguments. `Throw` is allowed: a CAF whose evaluation
        // ends in an exception rolls its cell back and evaluates again (ADR 0162 I6).
        let read_only: BTreeSet<SymId> = self
            .host_effects
            .iter()
            .filter(|h| h.purity == Purity::ReadOnlyEffect)
            .map(|h| syms.intern(&h.op))
            .collect();
        let tmp = syms.intern("__mimoid_caf_read_only_arg");
        let body = crate::mcore::rewrite_bottom_up(body, &mut |e| match e {
            CoreExpr::HostCall { op, args, .. } | CoreExpr::Perform { op, args, .. }
                if read_only.contains(&op) =>
            {
                args.into_iter()
                    .rev()
                    .fold(CoreExpr::IntLit(0), |acc, arg| CoreExpr::Let {
                        name: tmp,
                        value: Box::new(arg),
                        body: Box::new(acc),
                        purity: Purity::ReadOnlyEffect,
                    })
            }
            CoreExpr::Throw(arg) => CoreExpr::Let {
                name: tmp,
                value: arg,
                body: Box::new(CoreExpr::IntLit(0)),
                purity: Purity::TotalPure,
            },
            e => e,
        });
        Ok(infer_expr_purity_with_syms(&body, &syms) == Purity::MutOrHostEffect)
    }

    /// Rejects `CafDecl`s naming missing, parameterized, `MutOrHostEffect`, or duplicated
    /// functions, and origins outside `origins` (ADR 0162).
    fn validate_cafs(&self) -> Result<(), String> {
        let origin_count = self.origins.len();
        for f in &self.funcs {
            if expr_any(&f.body, &|e| expr_origin_out_of_range(e, origin_count)) {
                return Err(format!(
                    "func '{}' uses a BlackholeAt origin out of range for {} origin(s)",
                    f.name, origin_count
                ));
            }
        }
        let mut seen = BTreeSet::new();
        for caf in &self.cafs {
            let Some(f) = self.funcs.iter().find(|f| f.name == caf.func) else {
                return Err(format!(
                    "CAF '{}' names no function in the module",
                    caf.func
                ));
            };
            if !f.params.is_empty() {
                return Err(format!(
                    "CAF '{}' must take no parameters (has {})",
                    caf.func,
                    f.params.len()
                ));
            }
            if self.caf_body_has_effects(f)? {
                return Err(format!(
                    "CAF '{}' must not have MutOrHostEffect purity",
                    caf.func
                ));
            }
            if !seen.insert(caf.func.as_str()) {
                return Err(format!("CAF '{}' is declared more than once", caf.func));
            }
            if let Some(o) = caf.origin
                && o.0 as usize >= self.origins.len()
            {
                return Err(format!(
                    "CAF '{}' origin {} is out of range for {} origin(s)",
                    caf.func,
                    o.0,
                    self.origins.len()
                ));
            }
        }
        Ok(())
    }

    fn effective_binary_header(&self) -> (u16, u16) {
        let has_host_effects = !self.host_effects.is_empty();
        let has_bigint_lits = self.funcs.iter().any(|f| expr_has_bigint_lit(&f.body));
        let has_letrec = self.funcs.iter().any(|f| expr_has_letrec(&f.body));
        let has_ext_v2 = self
            .ctors
            .iter()
            .any(|c| c.field_types.contains(&FrontendValType::Float64))
            || self.funcs.iter().any(|f| {
                f.ret_type == FrontendValType::Float64
                    || f.param_types.contains(&FrontendValType::Float64)
                    || expr_has_ext_v2(&f.body)
            });
        let has_mut_exc_v2 = self.funcs.iter().any(|f| expr_has_mut_exc_v2(&f.body));
        let has_unique_v2 = self.funcs.iter().any(|f| !f.unique_params.is_empty());
        let has_inline_hint_v2 = self.funcs.iter().any(|f| f.inline_hint != InlineHint::None);
        let has_host_call_v2 = self.funcs.iter().any(|f| expr_has_host_call_v2(&f.body));
        let has_record_v2 = self.funcs.iter().any(|f| expr_has_record_v2(&f.body));
        let has_origins_v2 =
            !self.origins.is_empty() || self.funcs.iter().any(|f| expr_has_blackhole_at(&f.body));
        let has_cafs_v2 = !self.cafs.is_empty();
        let has_effect_keys_v2 = self.funcs.iter().any(|f| expr_has_effect_keys(&f.body))
            || self.funcs.iter().any(|f| {
                f.param_types.contains(&FrontendValType::EffectWitness)
                    || f.ret_type == FrontendValType::EffectWitness
            });
        let has_int_kinds_v2 = self.funcs.iter().any(|f| expr_has_int_kinds(&f.body));
        let has_v2_only = has_effect_keys_v2
            || has_int_kinds_v2
            || has_origins_v2
            || has_cafs_v2
            || has_host_effects
            || has_bigint_lits
            || has_letrec
            || has_ext_v2
            || has_mut_exc_v2
            || has_unique_v2
            || has_inline_hint_v2
            || has_host_call_v2
            || has_record_v2
            || self.ctors.iter().any(|c| {
                c.field_types.contains(&FrontendValType::HostOpaque)
                    || c.field_types.contains(&FrontendValType::Bytes)
            })
            || self.funcs.iter().any(|f| {
                f.ret_type == FrontendValType::HostOpaque
                    || f.ret_type == FrontendValType::Bytes
                    || f.param_types.contains(&FrontendValType::HostOpaque)
                    || f.param_types.contains(&FrontendValType::Bytes)
                    || expr_has_host_opaque_lit(&f.body)
            });
        if has_v2_only || self.schema_version == MCORE_IR_SCHEMA_VERSION_V2 {
            let mut flags = 0u16;
            if has_host_effects {
                flags |= MCORE_BIN_FLAG_HOST_EFFECTS;
            }
            if has_bigint_lits {
                flags |= MCORE_BIN_FLAG_BIGINT_LITS;
            }
            if has_letrec {
                flags |= MCORE_BIN_FLAG_LETREC;
            }
            if has_ext_v2 {
                flags |= MCORE_BIN_FLAG_EXT_V2;
            }
            if has_mut_exc_v2 {
                flags |= MCORE_BIN_FLAG_MUT_EXC_V2;
            }
            if has_unique_v2 {
                flags |= MCORE_BIN_FLAG_UNIQUE_V2;
            }
            if has_inline_hint_v2 {
                flags |= MCORE_BIN_FLAG_INLINE_HINT_V2;
            }
            if has_host_call_v2 {
                flags |= MCORE_BIN_FLAG_HOST_CALL_V2;
            }
            if has_origins_v2 {
                flags |= MCORE_BIN_FLAG_ORIGINS_V2;
            }
            if has_cafs_v2 {
                flags |= MCORE_BIN_FLAG_CAFS_V2;
            }
            if has_effect_keys_v2 {
                flags |= MCORE_BIN_FLAG_EFFECT_KEYS_V2;
            }
            if has_int_kinds_v2 {
                flags |= MCORE_BIN_FLAG_INT_KINDS_V2;
            }
            let ver = if has_v2_only {
                MCORE_IR_SCHEMA_VERSION_V2 as u16
            } else {
                MCORE_IR_SCHEMA_VERSION as u16
            };
            (ver, if ver == 2 { flags } else { MCORE_BIN_FLAGS })
        } else {
            (MCORE_IR_SCHEMA_VERSION as u16, MCORE_BIN_FLAGS)
        }
    }

    /// Encodes this `FrontendCoreModule` into the deterministic `MCOR` binary format.
    #[must_use]
    pub fn to_binary_bytes(&self) -> Vec<u8> {
        let (ver, flags) = self.effective_binary_header();
        let mut strings = StringInterner::new();
        if let Some(lang) = &self.source_lang {
            strings.intern(lang);
        }
        for c in &self.ctors {
            strings.intern(&c.name);
            for fn_name in &c.field_names {
                strings.intern(fn_name);
            }
        }
        for b in &self.builtins {
            strings.intern(&b.name);
        }
        for he in &self.host_effects {
            if let Some(eff) = &he.eff {
                strings.intern(eff);
            }
            strings.intern(&he.op);
            if let Some(m) = &he.import_module {
                strings.intern(m);
            }
            if let Some(n) = &he.import_name {
                strings.intern(n);
            }
        }
        for f in &self.funcs {
            strings.intern(&f.name);
            for p in &f.params {
                strings.intern(p);
            }
            for c in &f.constraints {
                strings.intern(c);
            }
            for a in &f.assumes {
                strings.intern(constraint_pred_var(a));
            }
            collect_expr_strings(&f.body, &mut strings);
        }
        if flags & MCORE_BIN_FLAG_ORIGINS_V2 != 0 {
            for o in &self.origins {
                strings.intern(&o.cyclic_message);
            }
        }
        if flags & MCORE_BIN_FLAG_CAFS_V2 != 0 {
            for c in &self.cafs {
                strings.intern(&c.func);
            }
        }

        let mut out = Vec::new();
        out.extend_from_slice(MCORE_BIN_MAGIC);
        out.extend_from_slice(&ver.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());

        encode_uleb128(strings.entries.len() as u64, &mut out);
        for s in &strings.entries {
            encode_uleb128(s.len() as u64, &mut out);
            out.extend_from_slice(s.as_bytes());
        }

        match &self.source_lang {
            Some(lang) => {
                out.push(1);
                encode_uleb128(strings.id(lang) as u64, &mut out);
            }
            None => out.push(0),
        }

        encode_uleb128(self.ctors.len() as u64, &mut out);
        for c in &self.ctors {
            encode_uleb128(strings.id(&c.name) as u64, &mut out);
            encode_uleb128(u64::from(c.tag), &mut out);
            encode_uleb128(c.arity as u64, &mut out);
            encode_str_slice(&c.field_names, &strings, &mut out);
            encode_uleb128(c.field_types.len() as u64, &mut out);
            for vt in &c.field_types {
                out.push(val_type_tag(*vt));
            }
        }

        encode_uleb128(self.builtins.len() as u64, &mut out);
        for b in &self.builtins {
            encode_uleb128(strings.id(&b.name) as u64, &mut out);
            encode_uleb128(b.arity as u64, &mut out);
            out.push(builtin_kind_tag(b.kind));
        }

        if ver == MCORE_IR_SCHEMA_VERSION_V2 as u16 && (flags & MCORE_BIN_FLAG_HOST_EFFECTS) != 0 {
            encode_uleb128(self.host_effects.len() as u64, &mut out);
            for he in &self.host_effects {
                match &he.eff {
                    Some(e) => {
                        out.push(1);
                        encode_uleb128(strings.id(e) as u64, &mut out);
                    }
                    None => out.push(0),
                }
                encode_uleb128(strings.id(&he.op) as u64, &mut out);
                encode_uleb128(he.params.len() as u64, &mut out);
                for vt in &he.params {
                    out.push(val_type_tag(*vt));
                }
                out.push(val_type_tag(he.ret));
                out.push(purity_tag(he.purity));
                match &he.import_module {
                    Some(m) => {
                        out.push(1);
                        encode_uleb128(strings.id(m) as u64, &mut out);
                    }
                    None => out.push(0),
                }
                match &he.import_name {
                    Some(n) => {
                        out.push(1);
                        encode_uleb128(strings.id(n) as u64, &mut out);
                    }
                    None => out.push(0),
                }
                out.push(u8::from(he.metered));
            }
        }

        encode_uleb128(self.funcs.len() as u64, &mut out);
        for f in &self.funcs {
            encode_uleb128(strings.id(&f.name) as u64, &mut out);
            out.push(u8::from(f.is_pub));
            encode_str_slice(&f.params, &strings, &mut out);
            encode_uleb128(f.param_types.len() as u64, &mut out);
            for vt in &f.param_types {
                out.push(val_type_tag(*vt));
            }
            out.push(val_type_tag(f.ret_type));
            encode_str_slice(&f.constraints, &strings, &mut out);
            encode_uleb128(f.erased_params.len() as u64, &mut out);
            for &idx in &f.erased_params {
                encode_uleb128(idx as u64, &mut out);
            }
            if ver == MCORE_IR_SCHEMA_VERSION_V2 as u16 && (flags & MCORE_BIN_FLAG_UNIQUE_V2) != 0 {
                encode_uleb128(f.unique_params.len() as u64, &mut out);
                for &idx in &f.unique_params {
                    encode_uleb128(idx as u64, &mut out);
                }
            }
            if ver == MCORE_IR_SCHEMA_VERSION_V2 as u16
                && (flags & MCORE_BIN_FLAG_INLINE_HINT_V2) != 0
            {
                let tag = match f.inline_hint {
                    InlineHint::None => 0u8,
                    InlineHint::Inlinable => 1u8,
                    InlineHint::Always => 2u8,
                    InlineHint::Never => 3u8,
                };
                out.push(tag);
            }
            encode_uleb128(f.assumes.len() as u64, &mut out);
            for pred in &f.assumes {
                encode_constraint_pred(pred, &strings, &mut out);
            }
            encode_expr(&f.body, &strings, flags, &mut out);
        }

        if flags & MCORE_BIN_FLAG_ORIGINS_V2 != 0 {
            encode_uleb128(self.origins.len() as u64, &mut out);
            for o in &self.origins {
                encode_uleb128(strings.id(&o.cyclic_message) as u64, &mut out);
            }
        }
        if flags & MCORE_BIN_FLAG_CAFS_V2 != 0 {
            encode_uleb128(self.cafs.len() as u64, &mut out);
            for c in &self.cafs {
                encode_uleb128(strings.id(&c.func) as u64, &mut out);
                match c.origin {
                    Some(o) => {
                        out.push(1);
                        encode_uleb128(u64::from(o.0), &mut out);
                    }
                    None => out.push(0),
                }
            }
        }

        out
    }

    /// Decodes a `FrontendCoreModule` from `MCOR` binary bytes.
    pub fn from_binary_bytes(bytes: &[u8]) -> Result<Self, String> {
        parse_frontend_core_binary(bytes)
    }
}

/// Decodes and validates a `FrontendCoreModule` from `MCOR` binary bytes.
pub fn parse_frontend_core_binary(bytes: &[u8]) -> Result<FrontendCoreModule, String> {
    if bytes.len() < 8 {
        return Err(format!(
            "truncated mcore-ir binary header: expected at least 8 bytes, got {}",
            bytes.len()
        ));
    }
    if &bytes[0..4] != MCORE_BIN_MAGIC {
        return Err("invalid mcore-ir binary magic (expected 'MCOR')".to_owned());
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    match u32::from(version) {
        MCORE_IR_SCHEMA_VERSION => {
            if flags != MCORE_BIN_FLAGS {
                return Err(format!(
                    "unsupported mcore-ir binary flags {flags} (expected {MCORE_BIN_FLAGS})"
                ));
            }
        }
        MCORE_IR_SCHEMA_VERSION_V2 => {
            if flags & !MCORE_BIN_KNOWN_FLAGS_V2 != 0 {
                return Err(format!("unsupported mcore-ir v2 binary flags {flags:#06x}"));
            }
        }
        other => {
            return Err(format!(
                "unsupported mcore-ir binary schema_version {other} (expected 1 or 2)"
            ));
        }
    }

    let mut cursor = BinaryCursor::new(&bytes[8..]);

    let str_count = cursor.read_count()?;
    let mut strings = Vec::with_capacity(str_count);
    for idx in 0..str_count {
        let len = cursor.read_count()?;
        let slice = cursor.read_bytes(len)?;
        let s = std::str::from_utf8(slice)
            .map_err(|e| format!("invalid UTF-8 in mcore-ir string table entry {idx}: {e}"))?;
        strings.push(s.to_owned());
    }

    let source_lang = if cursor.read_bool("source_lang")? {
        Some(cursor.read_str(&strings)?)
    } else {
        None
    };

    let ctor_count = cursor.read_count()?;
    let mut ctors = Vec::with_capacity(ctor_count);
    for _ in 0..ctor_count {
        let name = cursor.read_str(&strings)?;
        let tag = cursor.read_u32()?;
        let arity = cursor.read_usize()?;
        let field_names = cursor.read_str_vec(&strings)?;
        let ft_len = cursor.read_count()?;
        let mut field_types = Vec::with_capacity(ft_len);
        for _ in 0..ft_len {
            field_types.push(decode_val_type(cursor.read_u8()?, version)?);
        }
        ctors.push(FrontendCtor {
            name,
            tag,
            arity,
            field_names,
            field_types,
        });
    }

    let builtin_count = cursor.read_count()?;
    let mut builtins = Vec::with_capacity(builtin_count);
    for _ in 0..builtin_count {
        let name = cursor.read_str(&strings)?;
        let arity = cursor.read_usize()?;
        let kind = decode_builtin_kind(cursor.read_u8()?)?;
        builtins.push(FrontendBuiltin { name, arity, kind });
    }

    let mut host_effects = Vec::new();
    if u32::from(version) == MCORE_IR_SCHEMA_VERSION_V2
        && (flags & MCORE_BIN_FLAG_HOST_EFFECTS) != 0
    {
        let he_count = cursor.read_count()?;
        host_effects.reserve(he_count);
        for _ in 0..he_count {
            let eff = if cursor.read_bool("HostEffect.eff")? {
                Some(cursor.read_str(&strings)?)
            } else {
                None
            };
            let op = cursor.read_str(&strings)?;
            let plen = cursor.read_count()?;
            let mut params = Vec::with_capacity(plen);
            for _ in 0..plen {
                params.push(decode_val_type(cursor.read_u8()?, version)?);
            }
            let ret = decode_val_type(cursor.read_u8()?, version)?;
            let purity = decode_purity(cursor.read_u8()?)?;
            let import_module = if cursor.read_bool("HostEffect.import_module")? {
                Some(cursor.read_str(&strings)?)
            } else {
                None
            };
            let import_name = if cursor.read_bool("HostEffect.import_name")? {
                Some(cursor.read_str(&strings)?)
            } else {
                None
            };
            let metered = cursor.read_bool("HostEffect.metered")?;
            host_effects.push(FrontendHostEffect {
                eff,
                op,
                params,
                ret,
                purity,
                import_module,
                import_name,
                metered,
            });
        }
    }

    let func_count = cursor.read_count()?;
    let mut funcs = Vec::with_capacity(func_count);
    for _ in 0..func_count {
        let name = cursor.read_str(&strings)?;
        let is_pub = cursor.read_bool("is_pub")?;
        let params = cursor.read_str_vec(&strings)?;
        let pt_len = cursor.read_count()?;
        let mut param_types = Vec::with_capacity(pt_len);
        for _ in 0..pt_len {
            param_types.push(decode_val_type(cursor.read_u8()?, version)?);
        }
        let ret_type = decode_val_type(cursor.read_u8()?, version)?;
        let constraints = cursor.read_str_vec(&strings)?;
        let erased_len = cursor.read_count()?;
        let mut erased_params = BTreeSet::new();
        for _ in 0..erased_len {
            erased_params.insert(cursor.read_usize()?);
        }
        let mut unique_params = BTreeSet::new();
        if u32::from(version) == MCORE_IR_SCHEMA_VERSION_V2
            && (flags & MCORE_BIN_FLAG_UNIQUE_V2) != 0
        {
            let unique_len = cursor.read_count()?;
            for _ in 0..unique_len {
                unique_params.insert(cursor.read_usize()?);
            }
        }
        let inline_hint = if u32::from(version) == MCORE_IR_SCHEMA_VERSION_V2
            && (flags & MCORE_BIN_FLAG_INLINE_HINT_V2) != 0
        {
            match cursor.read_u8()? {
                0 => InlineHint::None,
                1 => InlineHint::Inlinable,
                2 => InlineHint::Always,
                3 => InlineHint::Never,
                other => return Err(format!("invalid inline hint tag {other}")),
            }
        } else {
            InlineHint::None
        };
        let assumes_len = cursor.read_count()?;
        let mut assumes = Vec::with_capacity(assumes_len);
        for _ in 0..assumes_len {
            assumes.push(decode_constraint_pred(&mut cursor, &strings)?);
        }
        let body = decode_expr(&mut cursor, &strings, version, flags)?;
        funcs.push(FrontendFunc {
            name,
            is_pub,
            params,
            param_types,
            ret_type,
            constraints,
            erased_params,
            unique_params,
            assumes,
            inline_hint,
            body,
        });
    }

    let is_v2 = u32::from(version) == MCORE_IR_SCHEMA_VERSION_V2;
    let mut origins = Vec::new();
    if is_v2 && (flags & MCORE_BIN_FLAG_ORIGINS_V2) != 0 {
        let count = cursor.read_count()?;
        origins.reserve(count);
        for _ in 0..count {
            origins.push(RuntimeOrigin {
                cyclic_message: cursor.read_str(&strings)?,
            });
        }
    }
    let mut cafs = Vec::new();
    if is_v2 && (flags & MCORE_BIN_FLAG_CAFS_V2) != 0 {
        let count = cursor.read_count()?;
        cafs.reserve(count);
        for _ in 0..count {
            let func = cursor.read_str(&strings)?;
            let origin = if cursor.read_bool("CafDecl.origin")? {
                Some(OriginId(cursor.read_u32()?))
            } else {
                None
            };
            cafs.push(CafDecl { func, origin });
        }
    }

    if cursor.remaining() != 0 {
        return Err(format!(
            "unexpected {} trailing byte(s) in mcore-ir binary",
            cursor.remaining()
        ));
    }

    let module = FrontendCoreModule {
        schema_version: u32::from(version),
        source_lang,
        ctors,
        builtins,
        host_effects,
        funcs,
        origins,
        cafs,
    };
    if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 == 0
        && module.funcs.iter().any(|func| {
            func.param_types.contains(&FrontendValType::EffectWitness)
                || func.ret_type == FrontendValType::EffectWitness
        })
    {
        return Err("EffectWitness value type requires the effect-keys binary flag".to_owned());
    }
    module.validate_structural()?;
    Ok(module)
}

struct StringInterner<'a> {
    map: HashMap<&'a str, usize>,
    entries: Vec<&'a str>,
}

impl<'a> StringInterner<'a> {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            entries: Vec::new(),
        }
    }

    fn intern(&mut self, s: &'a str) -> usize {
        if let Some(&id) = self.map.get(s) {
            return id;
        }
        let id = self.entries.len();
        self.entries.push(s);
        self.map.insert(s, id);
        id
    }

    fn id(&self, s: &str) -> usize {
        self.map[s]
    }
}

fn constraint_pred_var(pred: &ConstraintPred) -> &str {
    match pred {
        ConstraintPred::GtZero(v) | ConstraintPred::GeZero(v) | ConstraintPred::NeZero(v) => v,
    }
}

fn check_expr_depth(root: &FrontendExpr, max_depth: usize) -> Result<(), String> {
    let mut stack = vec![(root, 1usize)];
    while let Some((expr, depth)) = stack.pop() {
        if depth > max_depth {
            return Err(format!(
                "mcore-ir expression nesting depth {depth} exceeds limit {max_depth}"
            ));
        }
        let next = depth + 1;
        match expr {
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
                stack.push((body, next));
                stack.push((value, next));
            }
            FrontendExpr::LetRec { bindings, body } => {
                stack.push((body, next));
                for rb in bindings {
                    stack.push((&rb.value, next));
                }
            }
            FrontendExpr::Force(e)
            | FrontendExpr::Resume(e)
            | FrontendExpr::Throw(e)
            | FrontendExpr::Assume { body: e, .. } => {
                stack.push((e, next));
            }
            FrontendExpr::Join { body, cont, .. }
            | FrontendExpr::While {
                cond: body,
                body: cont,
            }
            | FrontendExpr::TryCatch {
                body,
                handler: cont,
                ..
            } => {
                stack.push((cont, next));
                stack.push((body, next));
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => {
                for a in args {
                    stack.push((a, next));
                }
            }
            FrontendExpr::MakeCon { fields, .. } => {
                for f in fields {
                    stack.push((f, next));
                }
            }
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push((v, next));
                }
            }
            FrontendExpr::RecordGet { record, .. } => {
                stack.push((record, next));
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push((value, next));
                stack.push((record, next));
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push((d, next));
                }
                for a in alts {
                    stack.push((&a.body, next));
                }
                stack.push((scrutinee, next));
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push((else_br, next));
                stack.push((then_br, next));
                stack.push((cond, next));
            }
            FrontendExpr::Closure { captures, .. } => {
                for c in captures {
                    stack.push((c, next));
                }
            }
            FrontendExpr::CallClosure { closure, args, .. } => {
                for a in args {
                    stack.push((a, next));
                }
                stack.push((closure, next));
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push((rb, next));
                }
                for h in handlers {
                    stack.push((&h.body, next));
                }
                stack.push((body, next));
            }
        }
    }
    Ok(())
}

fn collect_effect_arg_strings<'a>(
    arg: &'a EffectKeyArgExpr<FrontendExpr>,
    strings: &mut StringInterner<'a>,
) {
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                collect_effect_arg_strings(child, strings);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            if let FrontendExpr::Var(name) = value.as_ref() {
                strings.intern(name);
            }
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

fn collect_expr_strings<'a>(root: &'a FrontendExpr, strings: &mut StringInterner<'a>) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            FrontendExpr::Var(s) | FrontendExpr::StrLit(s) => {
                strings.intern(s);
            }
            FrontendExpr::HostOpaqueLit { type_tag, .. } => {
                strings.intern(type_tag);
            }
            FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased => {}
            FrontendExpr::MakeEffectWitness { arg } => collect_effect_arg_strings(arg, strings),
            FrontendExpr::Let {
                name, value, body, ..
            }
            | FrontendExpr::LetThunk {
                name, value, body, ..
            } => {
                strings.intern(name);
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetRec { bindings, body } => {
                stack.push(body);
                for rb in bindings.iter().rev() {
                    strings.intern(&rb.name);
                    stack.push(&rb.value);
                }
            }
            FrontendExpr::Force(e) | FrontendExpr::Resume(e) | FrontendExpr::Throw(e) => {
                stack.push(e);
            }
            FrontendExpr::While { cond, body } => {
                stack.push(body);
                stack.push(cond);
            }
            FrontendExpr::TryCatch {
                body,
                catch_var,
                handler,
            } => {
                strings.intern(catch_var);
                stack.push(handler);
                stack.push(body);
            }
            FrontendExpr::RecordMake { fields } => {
                for (label, val) in fields.iter().rev() {
                    strings.intern(label);
                    stack.push(val);
                }
            }
            FrontendExpr::RecordGet { record, label } => {
                strings.intern(label);
                stack.push(record);
            }
            FrontendExpr::RecordSet {
                record,
                label,
                value,
            } => {
                strings.intern(label);
                stack.push(value);
                stack.push(record);
            }
            FrontendExpr::Join {
                name,
                params,
                body,
                cont,
            } => {
                strings.intern(name);
                for p in params {
                    strings.intern(p);
                }
                stack.push(cont);
                stack.push(body);
            }
            FrontendExpr::Jump { name, args } | FrontendExpr::BuiltinCall { name, args } => {
                strings.intern(name);
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            FrontendExpr::Prim { args, .. } => {
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            FrontendExpr::MakeCon {
                ctor_name, fields, ..
            } => {
                strings.intern(ctor_name);
                for f in fields.iter().rev() {
                    stack.push(f);
                }
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts.iter().rev() {
                    strings.intern(&a.ctor_name);
                    for b in &a.bindings {
                        strings.intern(b);
                    }
                    stack.push(&a.body);
                }
                stack.push(scrutinee);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            FrontendExpr::App { func, args, .. } => {
                strings.intern(func);
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            FrontendExpr::Closure { func, captures } => {
                strings.intern(func);
                for c in captures.iter().rev() {
                    stack.push(c);
                }
            }
            FrontendExpr::CallClosure { closure, args, .. } => {
                for a in args.iter().rev() {
                    stack.push(a);
                }
                stack.push(closure);
            }
            FrontendExpr::Perform {
                eff,
                op,
                effect_key,
                args,
            } => {
                if let Some(key) = effect_key {
                    for arg in &key.args {
                        collect_effect_arg_strings(arg, strings);
                    }
                }
                if let Some(e) = eff {
                    strings.intern(e);
                }
                strings.intern(op);
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            FrontendExpr::HostCall { eff, op, args } => {
                if let Some(e) = eff {
                    strings.intern(e);
                }
                strings.intern(op);
                for a in args.iter().rev() {
                    stack.push(a);
                }
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((v, rb)) = ret {
                    strings.intern(v);
                    stack.push(rb);
                }
                for h in handlers.iter().rev() {
                    strings.intern(&h.op);
                    if let Some(EffectKeyMatchExpr::Exact(key)) = &h.effect_match {
                        for arg in &key.args {
                            collect_effect_arg_strings(arg, strings);
                        }
                    }
                    for p in &h.params {
                        strings.intern(p);
                    }
                    stack.push(&h.body);
                }
                stack.push(body);
            }
            FrontendExpr::Assume { pred, body } => {
                strings.intern(constraint_pred_var(pred));
                stack.push(body);
            }
        }
    }
}

fn encode_uleb128(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

const fn zigzag_encode(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

const fn zigzag_decode(v: u64) -> i64 {
    ((v >> 1) as i64) ^ (-((v & 1) as i64))
}

fn encode_str_slice(slice: &[String], strings: &StringInterner<'_>, out: &mut Vec<u8>) {
    encode_uleb128(slice.len() as u64, out);
    for s in slice {
        encode_uleb128(strings.id(s) as u64, out);
    }
}

const fn val_type_tag(vt: FrontendValType) -> u8 {
    match vt {
        FrontendValType::Scalar => 0,
        FrontendValType::HeapPtr => 1,
        FrontendValType::SmallInt => 2,
        FrontendValType::Unknown => 3,
        FrontendValType::HostOpaque => 4,
        FrontendValType::Float64 => 5,
        FrontendValType::Bytes => 6,
        FrontendValType::Simd128 => 7,
        FrontendValType::Simd256 => 8,
        FrontendValType::TaggedImm63 => 9,
        FrontendValType::EffectWitness => 10,
    }
}

fn decode_val_type(tag: u8, version: u16) -> Result<FrontendValType, String> {
    match tag {
        0 => Ok(FrontendValType::Scalar),
        1 => Ok(FrontendValType::HeapPtr),
        2 => Ok(FrontendValType::SmallInt),
        3 => Ok(FrontendValType::Unknown),
        4 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => Ok(FrontendValType::HostOpaque),
        5 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => Ok(FrontendValType::Float64),
        6 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => Ok(FrontendValType::Bytes),
        10 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
            Ok(FrontendValType::EffectWitness)
        }
        _ => Err(format!(
            "invalid ValType tag {tag} for schema_version {version}"
        )),
    }
}

fn check_expr_bigint_bounds(root: &FrontendExpr) -> Result<(), String> {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            FrontendExpr::BigIntLit { words, .. } => {
                if words.len() > MAX_EXACT_INT_WORDS {
                    return Err(format!(
                        "BigIntLit words length {} exceeds MAX_EXACT_INT_WORDS ({MAX_EXACT_INT_WORDS})",
                        words.len()
                    ));
                }
            }
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetRec { bindings, body } => {
                let mut seen = BTreeSet::new();
                for rb in bindings {
                    if rb.name.is_empty() {
                        return Err("LetRec binding has empty name".to_owned());
                    }
                    if !seen.insert(rb.name.as_str()) {
                        return Err(format!("duplicate binding '{}' in LetRec", rb.name));
                    }
                    stack.push(&rb.value);
                }
                stack.push(body);
            }
            FrontendExpr::Force(e)
            | FrontendExpr::Resume(e)
            | FrontendExpr::Throw(e)
            | FrontendExpr::Assume { body: e, .. } => {
                stack.push(e);
            }
            FrontendExpr::Join { body, cont, .. }
            | FrontendExpr::While {
                cond: body,
                body: cont,
            }
            | FrontendExpr::TryCatch {
                body,
                handler: cont,
                ..
            } => {
                stack.push(cont);
                stack.push(body);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => stack.extend(args),
            FrontendExpr::MakeCon { fields, .. } => stack.extend(fields),
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordGet { record, .. } => {
                stack.push(record);
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(value);
                stack.push(record);
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts {
                    stack.push(&a.body);
                }
                stack.push(scrutinee);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            FrontendExpr::Closure { captures, .. } => stack.extend(captures),
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.extend(args);
                stack.push(closure);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push(rb);
                }
                for h in handlers {
                    stack.push(&h.body);
                }
                stack.push(body);
            }
        }
    }
    Ok(())
}

/// Rejects each `App` in `f` with a wrong number of arguments, and each `Closure` with an unknown
/// target or too many captures (ADR 0294). `arity` holds the number of parameters of every
/// function of the module, with the erased ones, which are taken out of the calls later.
fn check_call_arity(f: &FrontendFunc, arity: &HashMap<&str, usize>) -> Result<(), String> {
    let mut stack = vec![&f.body];
    while let Some(expr) = stack.pop() {
        match expr {
            FrontendExpr::App { func, args, .. } => {
                if let Some(&takes) = arity.get(func.as_str())
                    && args.len() != takes
                {
                    return Err(format!(
                        "func '{}' calls '{func}' with {} argument(s), but it takes {takes}",
                        f.name,
                        args.len()
                    ));
                }
            }
            FrontendExpr::Closure { func, captures } => {
                let Some(&takes) = arity.get(func.as_str()) else {
                    return Err(format!("unknown closure target '{func}'"));
                };
                if captures.len() > takes {
                    return Err(format!(
                        "func '{}' captures {} value(s) for '{func}', but it takes {takes}",
                        f.name,
                        captures.len()
                    ));
                }
            }
            _ => {}
        }
        match expr {
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetRec { bindings, body } => {
                stack.push(body);
                for rb in bindings {
                    stack.push(&rb.value);
                }
            }
            FrontendExpr::Force(e)
            | FrontendExpr::Resume(e)
            | FrontendExpr::Throw(e)
            | FrontendExpr::Assume { body: e, .. } => {
                stack.push(e);
            }
            FrontendExpr::Join { body, cont, .. }
            | FrontendExpr::While {
                cond: body,
                body: cont,
            }
            | FrontendExpr::TryCatch {
                body,
                handler: cont,
                ..
            } => {
                stack.push(cont);
                stack.push(body);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => stack.extend(args),
            FrontendExpr::MakeCon { fields, .. } => stack.extend(fields),
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordGet { record, .. } => {
                stack.push(record);
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(value);
                stack.push(record);
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts {
                    stack.push(&a.body);
                }
                stack.push(scrutinee);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            FrontendExpr::Closure { captures, .. } => stack.extend(captures),
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.extend(args);
                stack.push(closure);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push(rb);
                }
                for h in handlers {
                    stack.push(&h.body);
                }
                stack.push(body);
            }
        }
    }
    Ok(())
}

fn expr_has_bigint_lit(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| {
        matches!(
            e,
            FrontendExpr::BigIntLit { .. }
                | FrontendExpr::Prim {
                    op: PrimOp::ExactIsSmall | PrimOp::ExactSmallVal | PrimOp::ExactFromSmall,
                    ..
                }
        )
    })
}

fn expr_origin_out_of_range(e: &FrontendExpr, origin_count: usize) -> bool {
    let out = |m: CycleMode| m.origin().is_some_and(|o| o.0 as usize >= origin_count);
    match e {
        FrontendExpr::LetThunk { cycle_mode, .. } => out(*cycle_mode),
        FrontendExpr::LetRec { bindings, .. } => bindings.iter().any(|b| out(b.cycle_mode)),
        _ => false,
    }
}

fn expr_has_blackhole_at(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| match e {
        FrontendExpr::LetThunk { cycle_mode, .. } => cycle_mode.origin().is_some(),
        FrontendExpr::LetRec { bindings, .. } => {
            bindings.iter().any(|b| b.cycle_mode.origin().is_some())
        }
        _ => false,
    })
}

fn expr_has_int_kinds(root: &FrontendExpr) -> bool {
    expr_any(
        root,
        &|e| matches!(e, FrontendExpr::Prim { kind, .. } if *kind != IntKind::Unresolved),
    )
}

fn expr_has_letrec(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| matches!(e, FrontendExpr::LetRec { .. }))
}

fn expr_has_host_opaque_lit(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| matches!(e, FrontendExpr::HostOpaqueLit { .. }))
}

fn expr_has_ext_v2(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| match e {
        FrontendExpr::FloatLit(_) => true,
        FrontendExpr::Prim { op, .. } => (14..=47).contains(&prim_op_tag(*op)),
        _ => false,
    })
}

fn expr_has_mut_exc_v2(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| match e {
        FrontendExpr::While { .. } | FrontendExpr::Throw(_) | FrontendExpr::TryCatch { .. } => true,
        FrontendExpr::Prim { op, .. } => {
            *op == PrimOp::ArrayUnshare || (48..=58).contains(&prim_op_tag(*op))
        }
        _ => false,
    })
}

fn expr_has_host_call_v2(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| matches!(e, FrontendExpr::HostCall { .. }))
}

fn expr_has_record_v2(root: &FrontendExpr) -> bool {
    expr_any(root, &|e| {
        matches!(
            e,
            FrontendExpr::RecordMake { .. }
                | FrontendExpr::RecordGet { .. }
                | FrontendExpr::RecordSet { .. }
        )
    })
}

fn validate_effect_arg(
    arg: &EffectKeyArgExpr<FrontendExpr>,
    params: &[FrontendValType],
    depth: usize,
) -> Result<(), String> {
    if depth > MCORE_MAX_EXPR_DEPTH {
        return Err("effect key nesting depth exceeded".to_owned());
    }
    match arg {
        EffectKeyArgExpr::Type { origin, name, args } => {
            if origin.is_empty() || name.is_empty() {
                return Err("empty effect type identity".to_owned());
            }
            for arg in args {
                validate_effect_arg(arg, params, depth + 1)?;
            }
        }
        EffectKeyArgExpr::Literal(_) => {}
        EffectKeyArgExpr::Tuple(items) => {
            for item in items {
                validate_effect_arg(item, params, depth + 1)?;
            }
        }
        EffectKeyArgExpr::EvidenceParam(index) => {
            if params.get(*index as usize) != Some(&FrontendValType::EffectWitness) {
                return Err(format!(
                    "effect evidence parameter {index} does not name an EffectWitness parameter"
                ));
            }
        }
        EffectKeyArgExpr::RuntimeWitness(_) => {
            return Err("runtime effect witness is not valid in frontend IR".to_owned());
        }
        EffectKeyArgExpr::FromValue { value, kind } => {
            if !matches!(value.as_ref(), FrontendExpr::Var(_)) {
                return Err("effect witness conversion requires a bound value".to_owned());
            }
            if *kind == LiteralKind::Tuple {
                return Err("tuple effect witness conversion requires element witnesses".to_owned());
            }
        }
    }
    Ok(())
}

fn validate_effect_sites(root: &FrontendExpr, params: &[FrontendValType]) -> Result<(), String> {
    let error = std::cell::RefCell::new(None);
    expr_any(root, &|expr| {
        let result = match expr {
            FrontendExpr::Perform {
                effect_key: Some(key),
                ..
            } => {
                if key.effect.is_empty() {
                    Err("empty effect key name".to_owned())
                } else {
                    key.args
                        .iter()
                        .try_for_each(|arg| validate_effect_arg(arg, params, 1))
                }
            }
            FrontendExpr::MakeEffectWitness { arg } => validate_effect_arg(arg, params, 1),
            FrontendExpr::Handle { handlers, .. } => {
                handlers
                    .iter()
                    .try_for_each(|handler| match &handler.effect_match {
                        Some(EffectKeyMatchExpr::Exact(key)) => {
                            if key.effect.is_empty() {
                                Err("empty effect handler key".to_owned())
                            } else {
                                key.args
                                    .iter()
                                    .try_for_each(|arg| validate_effect_arg(arg, params, 1))
                            }
                        }
                        Some(EffectKeyMatchExpr::EffectWide(effect)) if effect.is_empty() => {
                            Err("empty effect-wide handler key".to_owned())
                        }
                        _ => Ok(()),
                    })
            }
            _ => Ok(()),
        };
        if let Err(reason) = result {
            *error.borrow_mut() = Some(reason);
            true
        } else {
            false
        }
    });
    error.into_inner().map_or(Ok(()), Err)
}

fn expr_has_effect_keys(root: &FrontendExpr) -> bool {
    expr_any(root, &|expr| match expr {
        FrontendExpr::Perform { effect_key, .. } => effect_key.is_some(),
        FrontendExpr::MakeEffectWitness { .. } => true,
        FrontendExpr::Handle { handlers, .. } => handlers
            .iter()
            .any(|handler| handler.effect_match.is_some()),
        _ => false,
    })
}

fn expr_any(root: &FrontendExpr, pred: &dyn Fn(&FrontendExpr) -> bool) -> bool {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        if pred(expr) {
            return true;
        }
        match expr {
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetRec { bindings, body } => {
                stack.push(body);
                for rb in bindings {
                    stack.push(&rb.value);
                }
            }
            FrontendExpr::Force(e)
            | FrontendExpr::Resume(e)
            | FrontendExpr::Throw(e)
            | FrontendExpr::Assume { body: e, .. } => {
                stack.push(e);
            }
            FrontendExpr::Join { body, cont, .. }
            | FrontendExpr::While {
                cond: body,
                body: cont,
            }
            | FrontendExpr::TryCatch {
                body,
                handler: cont,
                ..
            } => {
                stack.push(cont);
                stack.push(body);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => stack.extend(args),
            FrontendExpr::MakeCon { fields, .. } => stack.extend(fields),
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordGet { record, .. } => {
                stack.push(record);
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(value);
                stack.push(record);
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts {
                    stack.push(&a.body);
                }
                stack.push(scrutinee);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            FrontendExpr::Closure { captures, .. } => stack.extend(captures),
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.extend(args);
                stack.push(closure);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push(rb);
                }
                for h in handlers {
                    stack.push(&h.body);
                }
                stack.push(body);
            }
        }
    }
    false
}

/// Applies `f` to every `CycleMode` in `root` (`LetThunk` and `LetRec` bindings).
pub fn for_each_cycle_mode_mut(root: &mut FrontendExpr, f: &mut dyn FnMut(&mut CycleMode)) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            FrontendExpr::Var(_)
            | FrontendExpr::IntLit(_)
            | FrontendExpr::BoolLit(_)
            | FrontendExpr::StrLit(_)
            | FrontendExpr::HostOpaqueLit { .. }
            | FrontendExpr::BigIntLit { .. }
            | FrontendExpr::FloatLit(_)
            | FrontendExpr::UnitLit
            | FrontendExpr::Erased
            | FrontendExpr::MakeEffectWitness { .. } => {}
            FrontendExpr::Let { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetThunk {
                value,
                body,
                cycle_mode,
                ..
            } => {
                f(cycle_mode);
                stack.push(body);
                stack.push(value);
            }
            FrontendExpr::LetRec { bindings, body } => {
                stack.push(body);
                for rb in bindings {
                    f(&mut rb.cycle_mode);
                    stack.push(&mut rb.value);
                }
            }
            FrontendExpr::Force(e)
            | FrontendExpr::Resume(e)
            | FrontendExpr::Throw(e)
            | FrontendExpr::Assume { body: e, .. } => {
                stack.push(e);
            }
            FrontendExpr::Join { body, cont, .. }
            | FrontendExpr::While {
                cond: body,
                body: cont,
            }
            | FrontendExpr::TryCatch {
                body,
                handler: cont,
                ..
            } => {
                stack.push(cont);
                stack.push(body);
            }
            FrontendExpr::Jump { args, .. }
            | FrontendExpr::Prim { args, .. }
            | FrontendExpr::App { args, .. }
            | FrontendExpr::BuiltinCall { args, .. }
            | FrontendExpr::HostCall { args, .. }
            | FrontendExpr::Perform { args, .. } => stack.extend(args.iter_mut()),
            FrontendExpr::MakeCon { fields, .. } => stack.extend(fields.iter_mut()),
            FrontendExpr::RecordMake { fields } => {
                for (_, v) in fields {
                    stack.push(v);
                }
            }
            FrontendExpr::RecordGet { record, .. } => {
                stack.push(record);
            }
            FrontendExpr::RecordSet { record, value, .. } => {
                stack.push(value);
                stack.push(record);
            }
            FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            } => {
                if let Some(d) = default {
                    stack.push(d);
                }
                for a in alts {
                    stack.push(&mut a.body);
                }
                stack.push(scrutinee);
            }
            FrontendExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            FrontendExpr::Closure { captures, .. } => stack.extend(captures.iter_mut()),
            FrontendExpr::CallClosure { closure, args, .. } => {
                stack.extend(args.iter_mut());
                stack.push(closure);
            }
            FrontendExpr::Handle {
                body,
                handlers,
                ret,
            } => {
                if let Some((_, rb)) = ret {
                    stack.push(rb);
                }
                for h in handlers {
                    stack.push(&mut h.body);
                }
                stack.push(body);
            }
        }
    }
}

const fn builtin_kind_tag(kind: BuiltinKind) -> u8 {
    match kind {
        BuiltinKind::Div => 0,
        BuiltinKind::Stub => 1,
    }
}

fn decode_builtin_kind(tag: u8) -> Result<BuiltinKind, String> {
    match tag {
        0 => Ok(BuiltinKind::Div),
        1 => Ok(BuiltinKind::Stub),
        _ => Err(format!("invalid BuiltinKind tag {tag}")),
    }
}

const fn purity_tag(p: Purity) -> u8 {
    match p {
        Purity::TotalPure => 0,
        Purity::PartialPure => 1,
        Purity::ReadOnlyEffect => 2,
        Purity::MutOrHostEffect => 3,
    }
}

fn decode_purity(tag: u8) -> Result<Purity, String> {
    match tag {
        0 => Ok(Purity::TotalPure),
        1 => Ok(Purity::PartialPure),
        2 => Ok(Purity::ReadOnlyEffect),
        3 => Ok(Purity::MutOrHostEffect),
        _ => Err(format!("invalid Purity tag {tag}")),
    }
}

fn encode_cycle_mode(mode: CycleMode, out: &mut Vec<u8>) {
    match mode {
        CycleMode::StrictCycleError => out.push(0),
        CycleMode::Blackhole => out.push(1),
        CycleMode::BlackholeAt(o) => {
            out.push(2);
            encode_uleb128(u64::from(o.0), out);
        }
    }
}

fn decode_cycle_mode(cursor: &mut BinaryCursor<'_>, flags: u16) -> Result<CycleMode, String> {
    match cursor.read_u8()? {
        0 => Ok(CycleMode::StrictCycleError),
        1 => Ok(CycleMode::Blackhole),
        2 if flags & MCORE_BIN_FLAG_ORIGINS_V2 != 0 => {
            Ok(CycleMode::BlackholeAt(OriginId(cursor.read_u32()?)))
        }
        tag => Err(format!("invalid CycleMode tag {tag}")),
    }
}

const fn handler_kind_tag(kind: HandlerKind) -> u8 {
    match kind {
        HandlerKind::TailResumptive => 0,
        HandlerKind::Abortive => 1,
        HandlerKind::GeneralCont => 2,
        HandlerKind::CaptureCont => 3,
    }
}

fn decode_handler_kind(tag: u8) -> Result<HandlerKind, String> {
    match tag {
        0 => Ok(HandlerKind::TailResumptive),
        1 => Ok(HandlerKind::Abortive),
        2 => Ok(HandlerKind::GeneralCont),
        3 => Ok(HandlerKind::CaptureCont),
        _ => Err(format!("invalid HandlerKind tag {tag}")),
    }
}

const fn int_kind_tag(kind: IntKind) -> u8 {
    match kind {
        IntKind::Unresolved => 0,
        IntKind::Wrap64 => 1,
        IntKind::Exact => 2,
    }
}

/// Reads the kind that follows the tag of `op` in a module with `MCORE_BIN_FLAG_INT_KINDS_V2`.
fn decode_int_kind(
    op: PrimOp,
    flags: u16,
    cursor: &mut BinaryCursor<'_>,
) -> Result<IntKind, String> {
    if flags & MCORE_BIN_FLAG_INT_KINDS_V2 == 0 || !op.has_int_kind() {
        return Ok(IntKind::Unresolved);
    }
    match cursor.read_u8()? {
        0 => Ok(IntKind::Unresolved),
        1 => Ok(IntKind::Wrap64),
        2 => Ok(IntKind::Exact),
        tag => Err(format!("invalid integer kind tag {tag}")),
    }
}

const fn prim_op_tag(op: PrimOp) -> u8 {
    match op {
        PrimOp::Add => 0,
        PrimOp::Sub => 1,
        PrimOp::Mul => 2,
        PrimOp::Div => 3,
        PrimOp::Mod => 4,
        PrimOp::Neg => 5,
        PrimOp::Eq => 6,
        PrimOp::Ne => 7,
        PrimOp::Lt => 8,
        PrimOp::Le => 9,
        PrimOp::Gt => 10,
        PrimOp::Ge => 11,
        PrimOp::Append => 12,
        PrimOp::StrEq => 13,
        PrimOp::BitAnd => 14,
        PrimOp::BitOr => 15,
        PrimOp::BitXor => 16,
        PrimOp::BitNot => 17,
        PrimOp::Shl => 18,
        PrimOp::AShr => 19,
        PrimOp::LShr => 20,
        PrimOp::UDiv => 21,
        PrimOp::UMod => 22,
        PrimOp::ULt => 23,
        PrimOp::ULe => 24,
        PrimOp::UGt => 25,
        PrimOp::UGe => 26,
        PrimOp::FAdd => 27,
        PrimOp::FSub => 28,
        PrimOp::FMul => 29,
        PrimOp::FDiv => 30,
        PrimOp::FNeg => 31,
        PrimOp::FSqrt => 32,
        PrimOp::FAbs => 33,
        PrimOp::FEq => 34,
        PrimOp::FNe => 35,
        PrimOp::FLt => 36,
        PrimOp::FLe => 37,
        PrimOp::FGt => 38,
        PrimOp::FGe => 39,
        PrimOp::IntToFloat => 40,
        PrimOp::FloatToInt => 41,
        PrimOp::FRound32 => 42,
        PrimOp::StrLen => 43,
        PrimOp::StrByteAt => 44,
        PrimOp::CharToStr => 45,
        PrimOp::IntToStr => 46,
        PrimOp::StrSlice => 47,
        PrimOp::RefNew => 48,
        PrimOp::RefGet => 49,
        PrimOp::RefSet => 50,
        PrimOp::ArrayNew => 51,
        PrimOp::ArrayLen => 52,
        PrimOp::ArrayGet => 53,
        PrimOp::ArraySet => 54,
        PrimOp::BytesNew => 55,
        PrimOp::BytesLen => 56,
        PrimOp::BytesGet => 57,
        PrimOp::BytesSet => 58,
        PrimOp::ExactIsSmall => 59,
        PrimOp::ExactSmallVal => 60,
        PrimOp::ExactFromSmall => 61,
        PrimOp::BytesCopy => 62,
        PrimOp::BytesGetU32 => 63,
        PrimOp::BytesSetU32 => 64,
        PrimOp::BytesFill => 65,
        PrimOp::FloatToBits => 66,
        PrimOp::BitsToFloat => 67,
        PrimOp::ArrayUnshare => 68,
        PrimOp::UMulHi
        | PrimOp::ExactLen
        | PrimOp::ExactNeg
        | PrimOp::ExactWord
        | PrimOp::ExactNew
        | PrimOp::ExactSetWord
        | PrimOp::ExactFinish
        | PrimOp::ExactToStr
        | PrimOp::ExactIsNull
        | PrimOp::ExactFailed => panic!("an operation of the exact-integer library has no tag"),
        PrimOp::ClosureArity => panic!("an operation of the lowering of effects has no tag"),
    }
}

fn decode_prim_op(tag: u8, version: u16) -> Result<PrimOp, String> {
    match tag {
        0 => Ok(PrimOp::Add),
        1 => Ok(PrimOp::Sub),
        2 => Ok(PrimOp::Mul),
        3 => Ok(PrimOp::Div),
        4 => Ok(PrimOp::Mod),
        5 => Ok(PrimOp::Neg),
        6 => Ok(PrimOp::Eq),
        7 => Ok(PrimOp::Ne),
        8 => Ok(PrimOp::Lt),
        9 => Ok(PrimOp::Le),
        10 => Ok(PrimOp::Gt),
        11 => Ok(PrimOp::Ge),
        12 => Ok(PrimOp::Append),
        13 => Ok(PrimOp::StrEq),
        14..=47 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => match tag {
            14 => Ok(PrimOp::BitAnd),
            15 => Ok(PrimOp::BitOr),
            16 => Ok(PrimOp::BitXor),
            17 => Ok(PrimOp::BitNot),
            18 => Ok(PrimOp::Shl),
            19 => Ok(PrimOp::AShr),
            20 => Ok(PrimOp::LShr),
            21 => Ok(PrimOp::UDiv),
            22 => Ok(PrimOp::UMod),
            23 => Ok(PrimOp::ULt),
            24 => Ok(PrimOp::ULe),
            25 => Ok(PrimOp::UGt),
            26 => Ok(PrimOp::UGe),
            27 => Ok(PrimOp::FAdd),
            28 => Ok(PrimOp::FSub),
            29 => Ok(PrimOp::FMul),
            30 => Ok(PrimOp::FDiv),
            31 => Ok(PrimOp::FNeg),
            32 => Ok(PrimOp::FSqrt),
            33 => Ok(PrimOp::FAbs),
            34 => Ok(PrimOp::FEq),
            35 => Ok(PrimOp::FNe),
            36 => Ok(PrimOp::FLt),
            37 => Ok(PrimOp::FLe),
            38 => Ok(PrimOp::FGt),
            39 => Ok(PrimOp::FGe),
            40 => Ok(PrimOp::IntToFloat),
            41 => Ok(PrimOp::FloatToInt),
            42 => Ok(PrimOp::FRound32),
            43 => Ok(PrimOp::StrLen),
            44 => Ok(PrimOp::StrByteAt),
            45 => Ok(PrimOp::CharToStr),
            46 => Ok(PrimOp::IntToStr),
            47 => Ok(PrimOp::StrSlice),
            _ => unreachable!(),
        },
        48..=58 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => match tag {
            48 => Ok(PrimOp::RefNew),
            49 => Ok(PrimOp::RefGet),
            50 => Ok(PrimOp::RefSet),
            51 => Ok(PrimOp::ArrayNew),
            52 => Ok(PrimOp::ArrayLen),
            53 => Ok(PrimOp::ArrayGet),
            54 => Ok(PrimOp::ArraySet),
            55 => Ok(PrimOp::BytesNew),
            56 => Ok(PrimOp::BytesLen),
            57 => Ok(PrimOp::BytesGet),
            58 => Ok(PrimOp::BytesSet),
            _ => unreachable!(),
        },
        59..=68 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => match tag {
            59 => Ok(PrimOp::ExactIsSmall),
            60 => Ok(PrimOp::ExactSmallVal),
            61 => Ok(PrimOp::ExactFromSmall),
            62 => Ok(PrimOp::BytesCopy),
            63 => Ok(PrimOp::BytesGetU32),
            64 => Ok(PrimOp::BytesSetU32),
            65 => Ok(PrimOp::BytesFill),
            66 => Ok(PrimOp::FloatToBits),
            67 => Ok(PrimOp::BitsToFloat),
            68 => Ok(PrimOp::ArrayUnshare),
            _ => unreachable!(),
        },
        _ => Err(format!("invalid PrimOp tag {tag}")),
    }
}

fn encode_constraint_pred(pred: &ConstraintPred, strings: &StringInterner<'_>, out: &mut Vec<u8>) {
    match pred {
        ConstraintPred::GtZero(v) => {
            out.push(0);
            encode_uleb128(strings.id(v) as u64, out);
        }
        ConstraintPred::GeZero(v) => {
            out.push(1);
            encode_uleb128(strings.id(v) as u64, out);
        }
        ConstraintPred::NeZero(v) => {
            out.push(2);
            encode_uleb128(strings.id(v) as u64, out);
        }
    }
}

fn decode_constraint_pred(
    cursor: &mut BinaryCursor<'_>,
    strings: &[String],
) -> Result<ConstraintPred, String> {
    let tag = cursor.read_u8()?;
    let var = cursor.read_str(strings)?;
    match tag {
        0 => Ok(ConstraintPred::GtZero(var)),
        1 => Ok(ConstraintPred::GeZero(var)),
        2 => Ok(ConstraintPred::NeZero(var)),
        _ => Err(format!("invalid ConstraintPred tag {tag}")),
    }
}

fn encode_key_string(value: &str, out: &mut Vec<u8>) {
    encode_uleb128(value.len() as u64, out);
    out.extend_from_slice(value.as_bytes());
}

fn decode_key_string(cursor: &mut BinaryCursor<'_>) -> Result<String, String> {
    let length = cursor.read_count()?;
    let bytes = cursor.read_bytes(length)?;
    String::from_utf8(bytes.to_vec()).map_err(|_| "invalid UTF-8 in effect key".to_owned())
}

fn encode_literal(literal: &LiteralIdentity, out: &mut Vec<u8>) {
    match literal {
        LiteralIdentity::Int(value) => {
            out.push(0);
            encode_key_string(value, out);
        }
        LiteralIdentity::Rational(value) => {
            out.push(1);
            encode_key_string(value, out);
        }
        LiteralIdentity::Char(value) => {
            out.push(2);
            encode_uleb128(u64::from(*value), out);
        }
        LiteralIdentity::String(value) => {
            out.push(3);
            encode_key_string(value, out);
        }
        LiteralIdentity::Symbol(value) => {
            out.push(4);
            encode_key_string(value, out);
        }
        LiteralIdentity::Tuple(values) => {
            out.push(5);
            encode_uleb128(values.len() as u64, out);
            for value in values {
                encode_literal(value, out);
            }
        }
    }
}

fn decode_literal(cursor: &mut BinaryCursor<'_>, depth: usize) -> Result<LiteralIdentity, String> {
    if depth > MCORE_MAX_EXPR_DEPTH {
        return Err("effect literal nesting depth exceeded".to_owned());
    }
    match cursor.read_u8()? {
        0 => Ok(LiteralIdentity::Int(decode_key_string(cursor)?)),
        1 => Ok(LiteralIdentity::Rational(decode_key_string(cursor)?)),
        2 => {
            let code = cursor.read_u32()?;
            let value =
                char::from_u32(code).ok_or_else(|| format!("invalid effect character {code}"))?;
            Ok(LiteralIdentity::Char(value))
        }
        3 => Ok(LiteralIdentity::String(decode_key_string(cursor)?)),
        4 => Ok(LiteralIdentity::Symbol(decode_key_string(cursor)?)),
        5 => {
            let count = cursor.read_count()?;
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(decode_literal(cursor, depth + 1)?);
            }
            Ok(LiteralIdentity::Tuple(values))
        }
        tag => Err(format!("invalid effect literal tag {tag}")),
    }
}

fn literal_kind_tag(kind: LiteralKind) -> u8 {
    match kind {
        LiteralKind::Int => 0,
        LiteralKind::Rational => 1,
        LiteralKind::Char => 2,
        LiteralKind::String => 3,
        LiteralKind::Symbol => 4,
        LiteralKind::Tuple => 5,
    }
}

fn decode_literal_kind(tag: u8) -> Result<LiteralKind, String> {
    match tag {
        0 => Ok(LiteralKind::Int),
        1 => Ok(LiteralKind::Rational),
        2 => Ok(LiteralKind::Char),
        3 => Ok(LiteralKind::String),
        4 => Ok(LiteralKind::Symbol),
        5 => Ok(LiteralKind::Tuple),
        _ => Err(format!("invalid effect literal kind {tag}")),
    }
}

fn encode_effect_arg(
    arg: &EffectKeyArgExpr<FrontendExpr>,
    strings: &StringInterner<'_>,
    flags: u16,
    out: &mut Vec<u8>,
) {
    match arg {
        EffectKeyArgExpr::Type { origin, name, args } => {
            out.push(0);
            encode_key_string(origin, out);
            encode_key_string(name, out);
            encode_uleb128(args.len() as u64, out);
            for child in args {
                encode_effect_arg(child, strings, flags, out);
            }
        }
        EffectKeyArgExpr::Literal(value) => {
            out.push(1);
            encode_literal(value, out);
        }
        EffectKeyArgExpr::Tuple(items) => {
            out.push(4);
            encode_uleb128(items.len() as u64, out);
            for item in items {
                encode_effect_arg(item, strings, flags, out);
            }
        }
        EffectKeyArgExpr::EvidenceParam(index) => {
            out.push(2);
            encode_uleb128(u64::from(*index), out);
        }
        EffectKeyArgExpr::FromValue { value, kind } => {
            out.push(3);
            out.push(literal_kind_tag(*kind));
            let mut bytes = Vec::new();
            encode_expr(value, strings, flags, &mut bytes);
            encode_uleb128(bytes.len() as u64, out);
            out.extend_from_slice(&bytes);
        }
        EffectKeyArgExpr::RuntimeWitness(_) => {
            panic!("runtime effect witness cannot be encoded in MCOR");
        }
    }
}

fn decode_effect_arg(
    cursor: &mut BinaryCursor<'_>,
    strings: &[String],
    version: u16,
    flags: u16,
    depth: usize,
) -> Result<EffectKeyArgExpr<FrontendExpr>, String> {
    if depth > MCORE_MAX_EXPR_DEPTH {
        return Err("effect key nesting depth exceeded".to_owned());
    }
    match cursor.read_u8()? {
        0 => {
            let origin = decode_key_string(cursor)?;
            let name = decode_key_string(cursor)?;
            let count = cursor.read_count()?;
            let mut args = Vec::with_capacity(count);
            for _ in 0..count {
                args.push(decode_effect_arg(
                    cursor,
                    strings,
                    version,
                    flags,
                    depth + 1,
                )?);
            }
            Ok(EffectKeyArgExpr::Type { origin, name, args })
        }
        1 => Ok(EffectKeyArgExpr::Literal(decode_literal(
            cursor,
            depth + 1,
        )?)),
        2 => Ok(EffectKeyArgExpr::EvidenceParam(cursor.read_u32()?)),
        4 => {
            let count = cursor.read_count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(decode_effect_arg(
                    cursor,
                    strings,
                    version,
                    flags,
                    depth + 1,
                )?);
            }
            Ok(EffectKeyArgExpr::Tuple(items))
        }
        3 => {
            let kind = decode_literal_kind(cursor.read_u8()?)?;
            let length = cursor.read_count()?;
            let bytes = cursor.read_bytes(length)?;
            let mut nested = BinaryCursor::new(bytes);
            let value = decode_expr(&mut nested, strings, version, flags)?;
            if nested.remaining() != 0 {
                return Err("trailing bytes in effect witness expression".to_owned());
            }
            Ok(EffectKeyArgExpr::FromValue {
                value: Box::new(value),
                kind,
            })
        }
        tag => Err(format!("invalid effect key argument tag {tag}")),
    }
}

fn encode_effect_key(
    key: Option<&EffectKeyExpr<FrontendExpr>>,
    strings: &StringInterner<'_>,
    flags: u16,
    out: &mut Vec<u8>,
) {
    match key {
        Some(key) => {
            out.push(1);
            encode_key_string(&key.effect, out);
            encode_uleb128(key.args.len() as u64, out);
            for arg in &key.args {
                encode_effect_arg(arg, strings, flags, out);
            }
        }
        None => out.push(0),
    }
}

fn decode_effect_key(
    cursor: &mut BinaryCursor<'_>,
    strings: &[String],
    version: u16,
    flags: u16,
) -> Result<Option<EffectKeyExpr<FrontendExpr>>, String> {
    if !cursor.read_bool("effect key")? {
        return Ok(None);
    }
    let effect = decode_key_string(cursor)?;
    let count = cursor.read_count()?;
    let mut args = Vec::with_capacity(count);
    for _ in 0..count {
        args.push(decode_effect_arg(cursor, strings, version, flags, 1)?);
    }
    Ok(Some(EffectKeyExpr { effect, args }))
}

fn encode_effect_match(
    matcher: Option<&EffectKeyMatchExpr<FrontendExpr>>,
    strings: &StringInterner<'_>,
    flags: u16,
    out: &mut Vec<u8>,
) {
    match matcher {
        None => out.push(0),
        Some(EffectKeyMatchExpr::Exact(key)) => {
            out.push(1);
            encode_effect_key(Some(key), strings, flags, out);
        }
        Some(EffectKeyMatchExpr::EffectWide(effect)) => {
            out.push(2);
            encode_key_string(effect, out);
        }
    }
}

fn decode_effect_match(
    cursor: &mut BinaryCursor<'_>,
    strings: &[String],
    version: u16,
    flags: u16,
) -> Result<Option<EffectKeyMatchExpr<FrontendExpr>>, String> {
    match cursor.read_u8()? {
        0 => Ok(None),
        1 => Ok(Some(EffectKeyMatchExpr::Exact(
            decode_effect_key(cursor, strings, version, flags)?
                .ok_or_else(|| "missing exact effect key".to_owned())?,
        ))),
        2 => Ok(Some(EffectKeyMatchExpr::EffectWide(decode_key_string(
            cursor,
        )?))),
        tag => Err(format!("invalid effect handler match tag {tag}")),
    }
}

enum EncodeWork<'a> {
    Expr(&'a FrontendExpr),
    Byte(u8),
    Str(&'a str),
    Alt(&'a FrontendAlt),
    Handler(&'a FrontendHandler),
    RecBinding(&'a FrontendRecBinding),
}

fn encode_expr(root: &FrontendExpr, strings: &StringInterner<'_>, flags: u16, out: &mut Vec<u8>) {
    let mut stack = vec![EncodeWork::Expr(root)];
    while let Some(item) = stack.pop() {
        match item {
            EncodeWork::Byte(b) => out.push(b),
            EncodeWork::Str(s) => encode_uleb128(strings.id(s) as u64, out),
            EncodeWork::Alt(a) => {
                encode_uleb128(u64::from(a.tag), out);
                encode_uleb128(strings.id(&a.ctor_name) as u64, out);
                encode_str_slice(&a.bindings, strings, out);
                stack.push(EncodeWork::Expr(&a.body));
            }
            EncodeWork::Handler(h) => {
                encode_uleb128(strings.id(&h.op) as u64, out);
                encode_str_slice(&h.params, strings, out);
                out.push(handler_kind_tag(h.kind));
                if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 {
                    encode_effect_match(h.effect_match.as_ref(), strings, flags, out);
                }
                stack.push(EncodeWork::Expr(&h.body));
            }
            EncodeWork::RecBinding(rb) => {
                encode_uleb128(strings.id(&rb.name) as u64, out);
                encode_cycle_mode(rb.cycle_mode, out);
                stack.push(EncodeWork::Expr(&rb.value));
            }
            EncodeWork::Expr(expr) => match expr {
                FrontendExpr::Var(v) => {
                    out.push(0);
                    encode_uleb128(strings.id(v) as u64, out);
                }
                FrontendExpr::IntLit(n) => {
                    out.push(1);
                    encode_uleb128(zigzag_encode(*n), out);
                }
                FrontendExpr::BoolLit(b) => {
                    out.push(2);
                    out.push(u8::from(*b));
                }
                FrontendExpr::StrLit(s) => {
                    out.push(3);
                    encode_uleb128(strings.id(s) as u64, out);
                }
                FrontendExpr::UnitLit => out.push(4),
                FrontendExpr::Erased => out.push(5),
                FrontendExpr::Let {
                    name,
                    value,
                    body,
                    purity,
                } => {
                    out.push(6);
                    encode_uleb128(strings.id(name) as u64, out);
                    match purity {
                        Some(p) => {
                            out.push(1);
                            out.push(purity_tag(*p));
                        }
                        None => out.push(0),
                    }
                    stack.push(EncodeWork::Expr(body));
                    stack.push(EncodeWork::Expr(value));
                }
                FrontendExpr::LetThunk {
                    name,
                    cycle_mode,
                    value,
                    body,
                } => {
                    out.push(7);
                    encode_uleb128(strings.id(name) as u64, out);
                    encode_cycle_mode(*cycle_mode, out);
                    stack.push(EncodeWork::Expr(body));
                    stack.push(EncodeWork::Expr(value));
                }
                FrontendExpr::Force(e) => {
                    out.push(8);
                    stack.push(EncodeWork::Expr(e));
                }
                FrontendExpr::Join {
                    name,
                    params,
                    body,
                    cont,
                } => {
                    out.push(9);
                    encode_uleb128(strings.id(name) as u64, out);
                    encode_str_slice(params, strings, out);
                    stack.push(EncodeWork::Expr(cont));
                    stack.push(EncodeWork::Expr(body));
                }
                FrontendExpr::Jump { name, args } => {
                    out.push(10);
                    encode_uleb128(strings.id(name) as u64, out);
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::Prim { op, kind, args } => {
                    out.push(11);
                    out.push(prim_op_tag(*op));
                    if flags & MCORE_BIN_FLAG_INT_KINDS_V2 != 0 && op.has_int_kind() {
                        out.push(int_kind_tag(*kind));
                    }
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::MakeCon {
                    tag,
                    ctor_name,
                    fields,
                } => {
                    out.push(12);
                    encode_uleb128(u64::from(*tag), out);
                    encode_uleb128(strings.id(ctor_name) as u64, out);
                    encode_uleb128(fields.len() as u64, out);
                    for f in fields.iter().rev() {
                        stack.push(EncodeWork::Expr(f));
                    }
                }
                FrontendExpr::Case {
                    scrutinee,
                    alts,
                    default,
                } => {
                    out.push(13);
                    match default {
                        Some(d) => {
                            stack.push(EncodeWork::Expr(d));
                            stack.push(EncodeWork::Byte(1));
                        }
                        None => stack.push(EncodeWork::Byte(0)),
                    }
                    for a in alts.iter().rev() {
                        stack.push(EncodeWork::Alt(a));
                    }
                    // Write alts_count right after scrutinee completes: encode_expr writes pre-order,
                    // so we encode alts_count via a tiny helper work item? Actually we can push Uleb!
                    //Wait: pushing Uleb directly works if EncodeWork has Uleb, or encode alts_count before scrutinee!
                    // Let's keep alts_count before scrutinee? No, let's check: putting alts_count before scrutinee avoids needing a Uleb variant, OR adding Uleb(usize) is 1 line!
                    // Actually, putting `alts.len()` right here (before `scrutinee`) makes encoding & decoding symmetric and avoids any extra stack item!
                    encode_uleb128(alts.len() as u64, out);
                    stack.push(EncodeWork::Expr(scrutinee));
                }
                FrontendExpr::If {
                    cond,
                    then_br,
                    else_br,
                } => {
                    out.push(14);
                    stack.push(EncodeWork::Expr(else_br));
                    stack.push(EncodeWork::Expr(then_br));
                    stack.push(EncodeWork::Expr(cond));
                }
                FrontendExpr::App {
                    func,
                    args,
                    is_tail,
                } => {
                    out.push(15);
                    encode_uleb128(strings.id(func) as u64, out);
                    out.push(u8::from(*is_tail));
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::BuiltinCall { name, args } => {
                    out.push(16);
                    encode_uleb128(strings.id(name) as u64, out);
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::Closure { func, captures } => {
                    out.push(17);
                    encode_uleb128(strings.id(func) as u64, out);
                    encode_uleb128(captures.len() as u64, out);
                    for c in captures.iter().rev() {
                        stack.push(EncodeWork::Expr(c));
                    }
                }
                FrontendExpr::CallClosure {
                    closure,
                    args,
                    is_tail,
                } => {
                    out.push(18);
                    out.push(u8::from(*is_tail));
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                    stack.push(EncodeWork::Expr(closure));
                }
                FrontendExpr::HostCall { eff, op, args } => {
                    out.push(33);
                    match eff {
                        Some(e) => {
                            out.push(1);
                            encode_uleb128(strings.id(e) as u64, out);
                        }
                        None => out.push(0),
                    }
                    encode_uleb128(strings.id(op) as u64, out);
                    encode_uleb128(args.len() as u64, out);
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::Perform {
                    eff,
                    op,
                    effect_key,
                    args,
                } => {
                    out.push(19);
                    match eff {
                        Some(e) => {
                            out.push(1);
                            encode_uleb128(strings.id(e) as u64, out);
                        }
                        None => out.push(0),
                    }
                    encode_uleb128(strings.id(op) as u64, out);
                    encode_uleb128(args.len() as u64, out);
                    if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 {
                        encode_effect_key(effect_key.as_ref(), strings, flags, out);
                    }
                    for a in args.iter().rev() {
                        stack.push(EncodeWork::Expr(a));
                    }
                }
                FrontendExpr::MakeEffectWitness { arg } => {
                    out.push(34);
                    encode_effect_arg(arg, strings, flags, out);
                }
                FrontendExpr::Handle {
                    body,
                    handlers,
                    ret,
                } => {
                    out.push(20);
                    encode_uleb128(handlers.len() as u64, out);
                    match ret {
                        Some((v, rb)) => {
                            stack.push(EncodeWork::Expr(rb));
                            stack.push(EncodeWork::Str(v));
                            stack.push(EncodeWork::Byte(1));
                        }
                        None => stack.push(EncodeWork::Byte(0)),
                    }
                    for h in handlers.iter().rev() {
                        stack.push(EncodeWork::Handler(h));
                    }
                    stack.push(EncodeWork::Expr(body));
                }
                FrontendExpr::Resume(e) => {
                    out.push(21);
                    stack.push(EncodeWork::Expr(e));
                }
                FrontendExpr::Assume { pred, body } => {
                    out.push(22);
                    encode_constraint_pred(pred, strings, out);
                    stack.push(EncodeWork::Expr(body));
                }
                FrontendExpr::HostOpaqueLit { type_tag, handle } => {
                    out.push(23);
                    encode_uleb128(strings.id(type_tag) as u64, out);
                    encode_uleb128(*handle, out);
                }
                FrontendExpr::BigIntLit { neg, words } => {
                    out.push(24);
                    out.push(u8::from(*neg));
                    encode_uleb128(words.len() as u64, out);
                    for &w in words {
                        encode_uleb128(w, out);
                    }
                }
                FrontendExpr::FloatLit(v) => {
                    out.push(26);
                    out.extend_from_slice(&v.to_bits().to_le_bytes());
                }
                FrontendExpr::LetRec { bindings, body } => {
                    out.push(25);
                    encode_uleb128(bindings.len() as u64, out);
                    stack.push(EncodeWork::Expr(body));
                    for rb in bindings.iter().rev() {
                        stack.push(EncodeWork::RecBinding(rb));
                    }
                }
                FrontendExpr::While { cond, body } => {
                    out.push(27);
                    stack.push(EncodeWork::Expr(body));
                    stack.push(EncodeWork::Expr(cond));
                }
                FrontendExpr::Throw(e) => {
                    out.push(28);
                    stack.push(EncodeWork::Expr(e));
                }
                FrontendExpr::TryCatch {
                    body,
                    catch_var,
                    handler,
                } => {
                    out.push(29);
                    encode_uleb128(strings.id(catch_var) as u64, out);
                    stack.push(EncodeWork::Expr(handler));
                    stack.push(EncodeWork::Expr(body));
                }
                FrontendExpr::RecordMake { fields } => {
                    out.push(30);
                    encode_uleb128(fields.len() as u64, out);
                    for (label, val) in fields.iter().rev() {
                        stack.push(EncodeWork::Expr(val));
                        stack.push(EncodeWork::Str(label));
                    }
                }
                FrontendExpr::RecordGet { record, label } => {
                    out.push(31);
                    encode_uleb128(strings.id(label) as u64, out);
                    stack.push(EncodeWork::Expr(record));
                }
                FrontendExpr::RecordSet {
                    record,
                    label,
                    value,
                } => {
                    out.push(32);
                    encode_uleb128(strings.id(label) as u64, out);
                    stack.push(EncodeWork::Expr(value));
                    stack.push(EncodeWork::Expr(record));
                }
            },
        }
    }
}

struct BinaryCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> BinaryCursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        let Some(&b) = self.bytes.get(self.pos) else {
            return Err("unexpected EOF while reading mcore-ir binary".to_owned());
        };
        self.pos += 1;
        Ok(b)
    }

    fn read_bool(&mut self, field: &str) -> Result<bool, String> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!("invalid boolean tag {other} for '{field}'")),
        }
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        if len > self.remaining() {
            return Err(format!(
                "unexpected EOF while reading {len} byte(s) (remaining {})",
                self.remaining()
            ));
        }
        let slice = &self.bytes[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    fn read_uleb128(&mut self) -> Result<u64, String> {
        let mut val = 0u64;
        let mut shift = 0u32;
        for _ in 0..10 {
            let byte = self.read_u8()?;
            if shift == 63 && byte > 1 {
                return Err("ULEB128 integer overflow".to_owned());
            }
            val |= u64::from(byte & 0x7f) << shift;
            if (byte & 0x80) == 0 {
                return Ok(val);
            }
            shift += 7;
        }
        Err("ULEB128 integer exceeded 10 bytes".to_owned())
    }

    fn read_usize(&mut self) -> Result<usize, String> {
        let v = self.read_uleb128()?;
        usize::try_from(v).map_err(|_| format!("integer {v} exceeds usize range"))
    }

    fn read_count(&mut self) -> Result<usize, String> {
        let n = self.read_usize()?;
        if n > self.remaining() {
            return Err(format!(
                "mcore-ir count {n} exceeds remaining {} byte(s)",
                self.remaining()
            ));
        }
        Ok(n)
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let start = self.pos;
        if let Some(v) = crate::sym::read_uleb128_u32_slice(self.bytes, &mut self.pos) {
            return Ok(v);
        }
        self.pos = start;
        let v = self.read_uleb128()?;
        u32::try_from(v).map_err(|_| format!("integer {v} exceeds u32 range"))
    }

    fn read_str(&mut self, strings: &[String]) -> Result<String, String> {
        let id = self.read_usize()?;
        strings.get(id).cloned().ok_or_else(|| {
            format!(
                "out-of-bounds string table index {id} (len {})",
                strings.len()
            )
        })
    }

    fn read_str_vec(&mut self, strings: &[String]) -> Result<Vec<String>, String> {
        let len = self.read_count()?;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push(self.read_str(strings)?);
        }
        Ok(out)
    }
}

enum DecodeFrame {
    Let {
        depth: usize,
        name: String,
        purity: Option<Purity>,
        value: Option<FrontendExpr>,
    },
    LetThunk {
        depth: usize,
        name: String,
        cycle_mode: CycleMode,
        value: Option<FrontendExpr>,
    },
    LetRec {
        depth: usize,
        total: usize,
        bindings: Vec<FrontendRecBinding>,
        pending_name: Option<String>,
        pending_mode: Option<CycleMode>,
    },
    Force,
    Join {
        depth: usize,
        name: String,
        params: Vec<String>,
        body: Option<FrontendExpr>,
    },
    Jump {
        depth: usize,
        name: String,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    Prim {
        depth: usize,
        op: PrimOp,
        kind: IntKind,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    MakeCon {
        depth: usize,
        tag: u32,
        ctor_name: String,
        total: usize,
        fields: Vec<FrontendExpr>,
    },
    CaseScrutinee {
        depth: usize,
        alts_count: usize,
    },
    CaseAltBody {
        depth: usize,
        scrutinee: Box<FrontendExpr>,
        alts: Vec<FrontendAlt>,
        remaining_alts_after: usize,
        alt_tag: u32,
        alt_ctor_name: String,
        alt_bindings: Vec<String>,
    },
    CaseDefault {
        scrutinee: Box<FrontendExpr>,
        alts: Vec<FrontendAlt>,
    },
    If {
        depth: usize,
        cond: Option<FrontendExpr>,
        then_br: Option<FrontendExpr>,
    },
    App {
        depth: usize,
        func: String,
        is_tail: bool,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    BuiltinCall {
        depth: usize,
        name: String,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    Closure {
        depth: usize,
        func: String,
        total: usize,
        captures: Vec<FrontendExpr>,
    },
    CallClosureClosure {
        depth: usize,
        is_tail: bool,
        args_count: usize,
    },
    CallClosureArgs {
        depth: usize,
        closure: Box<FrontendExpr>,
        is_tail: bool,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    HostCall {
        depth: usize,
        eff: Option<String>,
        op: String,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    Perform {
        depth: usize,
        eff: Option<String>,
        op: String,
        effect_key: Option<EffectKeyExpr<FrontendExpr>>,
        total: usize,
        args: Vec<FrontendExpr>,
    },
    HandleBody {
        depth: usize,
        handlers_count: usize,
    },
    HandleHandlerBody {
        depth: usize,
        body: Box<FrontendExpr>,
        handlers: Vec<FrontendHandler>,
        remaining_handlers_after: usize,
        op: String,
        effect_match: Option<EffectKeyMatchExpr<FrontendExpr>>,
        params: Vec<String>,
        kind: HandlerKind,
    },
    HandleRetBody {
        body: Box<FrontendExpr>,
        handlers: Vec<FrontendHandler>,
        ret_var: String,
    },
    Resume,
    Assume {
        pred: ConstraintPred,
    },
    While {
        depth: usize,
        cond: Option<FrontendExpr>,
    },
    Throw,
    TryCatch {
        depth: usize,
        catch_var: String,
        body: Option<FrontendExpr>,
    },
    RecordMake {
        depth: usize,
        total: usize,
        fields: Vec<(String, FrontendExpr)>,
        pending_label: String,
    },
    RecordGet {
        label: String,
    },
    RecordSet {
        depth: usize,
        label: String,
        record: Option<FrontendExpr>,
    },
}

fn decode_expr(
    cursor: &mut BinaryCursor<'_>,
    strings: &[String],
    version: u16,
    flags: u16,
) -> Result<FrontendExpr, String> {
    let mut frames: Vec<DecodeFrame> = Vec::new();
    let mut next_depth = 1usize;

    'outer: loop {
        if next_depth > MCORE_MAX_EXPR_DEPTH {
            return Err(format!(
                "mcore-ir expression nesting depth {next_depth} exceeds limit {MCORE_MAX_EXPR_DEPTH}"
            ));
        }

        let tag = cursor.read_u8()?;
        let mut completed: Option<FrontendExpr> = None;

        match tag {
            0 => completed = Some(FrontendExpr::Var(cursor.read_str(strings)?)),
            1 => completed = Some(FrontendExpr::IntLit(zigzag_decode(cursor.read_uleb128()?))),
            2 => completed = Some(FrontendExpr::BoolLit(cursor.read_bool("BoolLit")?)),
            3 => completed = Some(FrontendExpr::StrLit(cursor.read_str(strings)?)),
            4 => completed = Some(FrontendExpr::UnitLit),
            5 => completed = Some(FrontendExpr::Erased),
            6 => {
                let name = cursor.read_str(strings)?;
                let purity = if cursor.read_bool("Let.purity")? {
                    Some(decode_purity(cursor.read_u8()?)?)
                } else {
                    None
                };
                frames.push(DecodeFrame::Let {
                    depth: next_depth,
                    name,
                    purity,
                    value: None,
                });
                next_depth += 1;
            }
            7 => {
                let name = cursor.read_str(strings)?;
                let cycle_mode = decode_cycle_mode(cursor, flags)?;
                frames.push(DecodeFrame::LetThunk {
                    depth: next_depth,
                    name,
                    cycle_mode,
                    value: None,
                });
                next_depth += 1;
            }
            8 => {
                frames.push(DecodeFrame::Force);
                next_depth += 1;
            }
            9 => {
                let name = cursor.read_str(strings)?;
                let params = cursor.read_str_vec(strings)?;
                frames.push(DecodeFrame::Join {
                    depth: next_depth,
                    name,
                    params,
                    body: None,
                });
                next_depth += 1;
            }
            10 => {
                let name = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::Jump {
                        name,
                        args: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::Jump {
                        depth: next_depth,
                        name,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            11 => {
                let op = decode_prim_op(cursor.read_u8()?, version)?;
                let kind = decode_int_kind(op, flags, cursor)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::Prim {
                        op,
                        kind,
                        args: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::Prim {
                        depth: next_depth,
                        op,
                        kind,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            12 => {
                let ctor_tag = cursor.read_u32()?;
                let ctor_name = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::MakeCon {
                        tag: ctor_tag,
                        ctor_name,
                        fields: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::MakeCon {
                        depth: next_depth,
                        tag: ctor_tag,
                        ctor_name,
                        total: count,
                        fields: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            13 => {
                let alts_count = cursor.read_count()?;
                frames.push(DecodeFrame::CaseScrutinee {
                    depth: next_depth,
                    alts_count,
                });
                next_depth += 1;
            }
            14 => {
                frames.push(DecodeFrame::If {
                    depth: next_depth,
                    cond: None,
                    then_br: None,
                });
                next_depth += 1;
            }
            15 => {
                let func = cursor.read_str(strings)?;
                let is_tail = cursor.read_bool("App.is_tail")?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::App {
                        func,
                        args: Vec::new(),
                        is_tail,
                    });
                } else {
                    frames.push(DecodeFrame::App {
                        depth: next_depth,
                        func,
                        is_tail,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            16 => {
                let name = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::BuiltinCall {
                        name,
                        args: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::BuiltinCall {
                        depth: next_depth,
                        name,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            17 => {
                let func = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::Closure {
                        func,
                        captures: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::Closure {
                        depth: next_depth,
                        func,
                        total: count,
                        captures: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            18 => {
                let is_tail = cursor.read_bool("CallClosure.is_tail")?;
                let args_count = cursor.read_count()?;
                frames.push(DecodeFrame::CallClosureClosure {
                    depth: next_depth,
                    is_tail,
                    args_count,
                });
                next_depth += 1;
            }
            19 => {
                let eff = if cursor.read_bool("Perform.eff")? {
                    Some(cursor.read_str(strings)?)
                } else {
                    None
                };
                let op = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                let effect_key = if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 {
                    decode_effect_key(cursor, strings, version, flags)?
                } else {
                    None
                };
                if count == 0 {
                    completed = Some(FrontendExpr::Perform {
                        eff,
                        op,
                        effect_key,
                        args: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::Perform {
                        depth: next_depth,
                        eff,
                        op,
                        effect_key,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            34 if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 => {
                let arg = decode_effect_arg(cursor, strings, version, flags, 1)?;
                completed = Some(FrontendExpr::MakeEffectWitness { arg });
            }
            20 => {
                let handlers_count = cursor.read_count()?;
                frames.push(DecodeFrame::HandleBody {
                    depth: next_depth,
                    handlers_count,
                });
                next_depth += 1;
            }
            21 => {
                frames.push(DecodeFrame::Resume);
                next_depth += 1;
            }
            22 => {
                let pred = decode_constraint_pred(cursor, strings)?;
                frames.push(DecodeFrame::Assume { pred });
                next_depth += 1;
            }
            23 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let type_tag = cursor.read_str(strings)?;
                let handle = cursor.read_uleb128()?;
                completed = Some(FrontendExpr::HostOpaqueLit { type_tag, handle });
            }
            24 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let neg = cursor.read_bool("BigIntLit.neg")?;
                let wlen = cursor.read_count()?;
                if wlen > MAX_EXACT_INT_WORDS {
                    return Err(format!(
                        "BigIntLit words length {wlen} exceeds MAX_EXACT_INT_WORDS ({MAX_EXACT_INT_WORDS})"
                    ));
                }
                let mut words = Vec::with_capacity(wlen);
                for _ in 0..wlen {
                    words.push(cursor.read_uleb128()?);
                }
                completed = Some(FrontendExpr::BigIntLit { neg, words });
            }
            25 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let count = cursor.read_count()?;
                if count == 0 {
                    frames.push(DecodeFrame::LetRec {
                        depth: next_depth,
                        total: 0,
                        bindings: Vec::new(),
                        pending_name: None,
                        pending_mode: None,
                    });
                } else {
                    let name = cursor.read_str(strings)?;
                    let cycle_mode = decode_cycle_mode(cursor, flags)?;
                    frames.push(DecodeFrame::LetRec {
                        depth: next_depth,
                        total: count,
                        bindings: Vec::with_capacity(count),
                        pending_name: Some(name),
                        pending_mode: Some(cycle_mode),
                    });
                }
                next_depth += 1;
            }
            26 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let mut raw = [0u8; 8];
                for slot in &mut raw {
                    *slot = cursor.read_u8()?;
                }
                completed = Some(FrontendExpr::FloatLit(f64::from_le_bytes(raw)));
            }
            27 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                frames.push(DecodeFrame::While {
                    depth: next_depth,
                    cond: None,
                });
                next_depth += 1;
            }
            28 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                frames.push(DecodeFrame::Throw);
                next_depth += 1;
            }
            29 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let catch_var = cursor.read_str(strings)?;
                frames.push(DecodeFrame::TryCatch {
                    depth: next_depth,
                    catch_var,
                    body: None,
                });
                next_depth += 1;
            }
            30 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::RecordMake { fields: Vec::new() });
                } else {
                    let first_label = cursor.read_str(strings)?;
                    frames.push(DecodeFrame::RecordMake {
                        depth: next_depth,
                        total: count,
                        fields: Vec::with_capacity(count),
                        pending_label: first_label,
                    });
                    next_depth += 1;
                }
            }
            31 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let label = cursor.read_str(strings)?;
                frames.push(DecodeFrame::RecordGet { label });
                next_depth += 1;
            }
            32 if u32::from(version) >= MCORE_IR_SCHEMA_VERSION_V2 => {
                let label = cursor.read_str(strings)?;
                frames.push(DecodeFrame::RecordSet {
                    depth: next_depth,
                    label,
                    record: None,
                });
                next_depth += 1;
            }
            33 => {
                if u32::from(version) < MCORE_IR_SCHEMA_VERSION_V2
                    || (flags & MCORE_BIN_FLAG_HOST_CALL_V2) == 0
                {
                    return Err(
                        "HostCall opcode (33) requires v2 schema with MCORE_BIN_FLAG_HOST_CALL_V2"
                            .to_owned(),
                    );
                }
                let eff = if cursor.read_bool("HostCall.eff")? {
                    Some(cursor.read_str(strings)?)
                } else {
                    None
                };
                let op = cursor.read_str(strings)?;
                let count = cursor.read_count()?;
                if count == 0 {
                    completed = Some(FrontendExpr::HostCall {
                        eff,
                        op,
                        args: Vec::new(),
                    });
                } else {
                    frames.push(DecodeFrame::HostCall {
                        depth: next_depth,
                        eff,
                        op,
                        total: count,
                        args: Vec::with_capacity(count),
                    });
                    next_depth += 1;
                }
            }
            other => return Err(format!("unknown FrontendExpr tag {other}")),
        }

        let Some(mut expr) = completed else {
            continue;
        };

        while let Some(frame) = frames.pop() {
            match frame {
                DecodeFrame::Let {
                    depth,
                    name,
                    purity,
                    value: None,
                } => {
                    frames.push(DecodeFrame::Let {
                        depth,
                        name,
                        purity,
                        value: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::Let {
                    name,
                    purity,
                    value: Some(val),
                    ..
                } => {
                    expr = FrontendExpr::Let {
                        name,
                        value: Box::new(val),
                        body: Box::new(expr),
                        purity,
                    };
                }
                DecodeFrame::LetThunk {
                    depth,
                    name,
                    cycle_mode,
                    value: None,
                } => {
                    frames.push(DecodeFrame::LetThunk {
                        depth,
                        name,
                        cycle_mode,
                        value: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::LetThunk {
                    name,
                    cycle_mode,
                    value: Some(val),
                    ..
                } => {
                    expr = FrontendExpr::LetThunk {
                        name,
                        cycle_mode,
                        value: Box::new(val),
                        body: Box::new(expr),
                    };
                }
                DecodeFrame::LetRec {
                    depth,
                    total,
                    mut bindings,
                    pending_name,
                    pending_mode,
                } => {
                    if let (Some(name), Some(cycle_mode)) = (pending_name, pending_mode) {
                        bindings.push(FrontendRecBinding {
                            name,
                            cycle_mode,
                            value: Box::new(expr),
                        });
                        if bindings.len() < total {
                            let next_name = cursor.read_str(strings)?;
                            let next_mode = decode_cycle_mode(cursor, flags)?;
                            frames.push(DecodeFrame::LetRec {
                                depth,
                                total,
                                bindings,
                                pending_name: Some(next_name),
                                pending_mode: Some(next_mode),
                            });
                        } else {
                            frames.push(DecodeFrame::LetRec {
                                depth,
                                total,
                                bindings,
                                pending_name: None,
                                pending_mode: None,
                            });
                        }
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::LetRec {
                        bindings,
                        body: Box::new(expr),
                    };
                }
                DecodeFrame::Force => {
                    expr = FrontendExpr::Force(Box::new(expr));
                }
                DecodeFrame::Join {
                    depth,
                    name,
                    params,
                    body: None,
                } => {
                    frames.push(DecodeFrame::Join {
                        depth,
                        name,
                        params,
                        body: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::Join {
                    name,
                    params,
                    body: Some(body),
                    ..
                } => {
                    expr = FrontendExpr::Join {
                        name,
                        params,
                        body: Box::new(body),
                        cont: Box::new(expr),
                    };
                }
                DecodeFrame::Jump {
                    depth,
                    name,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::Jump {
                            depth,
                            name,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Jump { name, args };
                }
                DecodeFrame::Prim {
                    depth,
                    op,
                    kind,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::Prim {
                            depth,
                            op,
                            kind,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Prim { op, kind, args };
                }
                DecodeFrame::MakeCon {
                    depth,
                    tag,
                    ctor_name,
                    total,
                    mut fields,
                } => {
                    fields.push(expr);
                    if fields.len() < total {
                        frames.push(DecodeFrame::MakeCon {
                            depth,
                            tag,
                            ctor_name,
                            total,
                            fields,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::MakeCon {
                        tag,
                        ctor_name,
                        fields,
                    };
                }
                DecodeFrame::CaseScrutinee { depth, alts_count } => {
                    let scrutinee = Box::new(expr);
                    if alts_count > 0 {
                        let alt_tag = cursor.read_u32()?;
                        let alt_ctor_name = cursor.read_str(strings)?;
                        let alt_bindings = cursor.read_str_vec(strings)?;
                        frames.push(DecodeFrame::CaseAltBody {
                            depth,
                            scrutinee,
                            alts: Vec::with_capacity(alts_count),
                            remaining_alts_after: alts_count - 1,
                            alt_tag,
                            alt_ctor_name,
                            alt_bindings,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    if cursor.read_bool("Case.default")? {
                        frames.push(DecodeFrame::CaseDefault {
                            scrutinee,
                            alts: Vec::new(),
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Case {
                        scrutinee,
                        alts: Vec::new(),
                        default: None,
                    };
                }
                DecodeFrame::CaseAltBody {
                    depth,
                    scrutinee,
                    mut alts,
                    remaining_alts_after,
                    alt_tag,
                    alt_ctor_name,
                    alt_bindings,
                } => {
                    alts.push(FrontendAlt {
                        tag: alt_tag,
                        ctor_name: alt_ctor_name,
                        bindings: alt_bindings,
                        body: expr,
                    });
                    if remaining_alts_after > 0 {
                        let next_tag = cursor.read_u32()?;
                        let next_ctor_name = cursor.read_str(strings)?;
                        let next_bindings = cursor.read_str_vec(strings)?;
                        frames.push(DecodeFrame::CaseAltBody {
                            depth,
                            scrutinee,
                            alts,
                            remaining_alts_after: remaining_alts_after - 1,
                            alt_tag: next_tag,
                            alt_ctor_name: next_ctor_name,
                            alt_bindings: next_bindings,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    if cursor.read_bool("Case.default")? {
                        frames.push(DecodeFrame::CaseDefault { scrutinee, alts });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Case {
                        scrutinee,
                        alts,
                        default: None,
                    };
                }
                DecodeFrame::CaseDefault { scrutinee, alts } => {
                    expr = FrontendExpr::Case {
                        scrutinee,
                        alts,
                        default: Some(Box::new(expr)),
                    };
                }
                DecodeFrame::If {
                    depth,
                    cond: None,
                    then_br: None,
                } => {
                    frames.push(DecodeFrame::If {
                        depth,
                        cond: Some(expr),
                        then_br: None,
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::If {
                    depth,
                    cond: Some(cond),
                    then_br: None,
                } => {
                    frames.push(DecodeFrame::If {
                        depth,
                        cond: Some(cond),
                        then_br: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::If {
                    cond: Some(cond),
                    then_br: Some(then_br),
                    ..
                } => {
                    expr = FrontendExpr::If {
                        cond: Box::new(cond),
                        then_br: Box::new(then_br),
                        else_br: Box::new(expr),
                    };
                }
                DecodeFrame::If { cond: None, .. } => unreachable!(),
                DecodeFrame::App {
                    depth,
                    func,
                    is_tail,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::App {
                            depth,
                            func,
                            is_tail,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::App {
                        func,
                        args,
                        is_tail,
                    };
                }
                DecodeFrame::BuiltinCall {
                    depth,
                    name,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::BuiltinCall {
                            depth,
                            name,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::BuiltinCall { name, args };
                }
                DecodeFrame::Closure {
                    depth,
                    func,
                    total,
                    mut captures,
                } => {
                    captures.push(expr);
                    if captures.len() < total {
                        frames.push(DecodeFrame::Closure {
                            depth,
                            func,
                            total,
                            captures,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Closure { func, captures };
                }
                DecodeFrame::CallClosureClosure {
                    depth,
                    is_tail,
                    args_count,
                } => {
                    let closure = Box::new(expr);
                    if args_count == 0 {
                        expr = FrontendExpr::CallClosure {
                            closure,
                            args: Vec::new(),
                            is_tail,
                        };
                    } else {
                        frames.push(DecodeFrame::CallClosureArgs {
                            depth,
                            closure,
                            is_tail,
                            total: args_count,
                            args: Vec::with_capacity(args_count),
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                }
                DecodeFrame::CallClosureArgs {
                    depth,
                    closure,
                    is_tail,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::CallClosureArgs {
                            depth,
                            closure,
                            is_tail,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::CallClosure {
                        closure,
                        args,
                        is_tail,
                    };
                }
                DecodeFrame::HostCall {
                    depth,
                    eff,
                    op,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::HostCall {
                            depth,
                            eff,
                            op,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::HostCall { eff, op, args };
                }
                DecodeFrame::Perform {
                    depth,
                    eff,
                    op,
                    effect_key,
                    total,
                    mut args,
                } => {
                    args.push(expr);
                    if args.len() < total {
                        frames.push(DecodeFrame::Perform {
                            depth,
                            eff,
                            op,
                            effect_key,
                            total,
                            args,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Perform {
                        eff,
                        op,
                        effect_key,
                        args,
                    };
                }
                DecodeFrame::HandleBody {
                    depth,
                    handlers_count,
                } => {
                    let body = Box::new(expr);
                    if handlers_count > 0 {
                        let op = cursor.read_str(strings)?;
                        let params = cursor.read_str_vec(strings)?;
                        let kind = decode_handler_kind(cursor.read_u8()?)?;
                        let effect_match = if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 {
                            decode_effect_match(cursor, strings, version, flags)?
                        } else {
                            None
                        };
                        frames.push(DecodeFrame::HandleHandlerBody {
                            depth,
                            body,
                            handlers: Vec::with_capacity(handlers_count),
                            remaining_handlers_after: handlers_count - 1,
                            op,
                            effect_match,
                            params,
                            kind,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    if cursor.read_bool("Handle.ret")? {
                        let ret_var = cursor.read_str(strings)?;
                        frames.push(DecodeFrame::HandleRetBody {
                            body,
                            handlers: Vec::new(),
                            ret_var,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Handle {
                        body,
                        handlers: Vec::new(),
                        ret: None,
                    };
                }
                DecodeFrame::HandleHandlerBody {
                    depth,
                    body,
                    mut handlers,
                    remaining_handlers_after,
                    op,
                    effect_match,
                    params,
                    kind,
                } => {
                    handlers.push(FrontendHandler {
                        op,
                        effect_match,
                        params,
                        kind,
                        body: expr,
                    });
                    if remaining_handlers_after > 0 {
                        let next_op = cursor.read_str(strings)?;
                        let next_params = cursor.read_str_vec(strings)?;
                        let next_kind = decode_handler_kind(cursor.read_u8()?)?;
                        let next_match = if flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2 != 0 {
                            decode_effect_match(cursor, strings, version, flags)?
                        } else {
                            None
                        };
                        frames.push(DecodeFrame::HandleHandlerBody {
                            depth,
                            body,
                            handlers,
                            remaining_handlers_after: remaining_handlers_after - 1,
                            op: next_op,
                            effect_match: next_match,
                            params: next_params,
                            kind: next_kind,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    if cursor.read_bool("Handle.ret")? {
                        let ret_var = cursor.read_str(strings)?;
                        frames.push(DecodeFrame::HandleRetBody {
                            body,
                            handlers,
                            ret_var,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::Handle {
                        body,
                        handlers,
                        ret: None,
                    };
                }
                DecodeFrame::HandleRetBody {
                    body,
                    handlers,
                    ret_var,
                } => {
                    expr = FrontendExpr::Handle {
                        body,
                        handlers,
                        ret: Some((ret_var, Box::new(expr))),
                    };
                }
                DecodeFrame::Resume => {
                    expr = FrontendExpr::Resume(Box::new(expr));
                }
                DecodeFrame::Assume { pred } => {
                    expr = FrontendExpr::Assume {
                        pred,
                        body: Box::new(expr),
                    };
                }
                DecodeFrame::While { depth, cond: None } => {
                    frames.push(DecodeFrame::While {
                        depth,
                        cond: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::While {
                    cond: Some(cond), ..
                } => {
                    expr = FrontendExpr::While {
                        cond: Box::new(cond),
                        body: Box::new(expr),
                    };
                }
                DecodeFrame::Throw => {
                    expr = FrontendExpr::Throw(Box::new(expr));
                }
                DecodeFrame::TryCatch {
                    depth,
                    catch_var,
                    body: None,
                } => {
                    frames.push(DecodeFrame::TryCatch {
                        depth,
                        catch_var,
                        body: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::TryCatch {
                    catch_var,
                    body: Some(body),
                    ..
                } => {
                    expr = FrontendExpr::TryCatch {
                        body: Box::new(body),
                        catch_var,
                        handler: Box::new(expr),
                    };
                }
                DecodeFrame::RecordMake {
                    depth,
                    total,
                    mut fields,
                    pending_label,
                } => {
                    fields.push((pending_label, expr));
                    if fields.len() < total {
                        let next_label = cursor.read_str(strings)?;
                        frames.push(DecodeFrame::RecordMake {
                            depth,
                            total,
                            fields,
                            pending_label: next_label,
                        });
                        next_depth = depth + 1;
                        continue 'outer;
                    }
                    expr = FrontendExpr::RecordMake { fields };
                }
                DecodeFrame::RecordGet { label } => {
                    expr = FrontendExpr::RecordGet {
                        record: Box::new(expr),
                        label,
                    };
                }
                DecodeFrame::RecordSet {
                    depth,
                    label,
                    record: None,
                } => {
                    frames.push(DecodeFrame::RecordSet {
                        depth,
                        label,
                        record: Some(expr),
                    });
                    next_depth = depth + 1;
                    continue 'outer;
                }
                DecodeFrame::RecordSet {
                    label,
                    record: Some(record),
                    ..
                } => {
                    expr = FrontendExpr::RecordSet {
                        record: Box::new(record),
                        label,
                        value: Box::new(expr),
                    };
                }
            }
        }

        return Ok(expr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_func(name: &str, body: FrontendExpr) -> FrontendFunc {
        FrontendFunc {
            name: name.to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: FrontendValType::Scalar,
            constraints: vec![],
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: vec![],
            inline_hint: InlineHint::None,
            body,
        }
    }

    #[test]
    fn adr0109_i5_validate_rejects_unknown_closure_target() {
        let missing_module = FrontendCoreModule {
            origins: Vec::new(),
            cafs: Vec::new(),
            schema_version: MCORE_IR_SCHEMA_VERSION,
            source_lang: Some("emet".to_owned()),
            ctors: vec![],
            builtins: vec![],
            host_effects: vec![],
            funcs: vec![minimal_func(
                "main",
                FrontendExpr::Closure {
                    func: "Missing.fn".to_owned(),
                    captures: vec![],
                },
            )],
        };
        let err = missing_module
            .validate()
            .expect_err("unknown closure target must fail validate()");
        assert!(
            err.contains("unknown closure target 'Missing.fn'"),
            "unexpected error: {err}"
        );

        let valid_module = FrontendCoreModule {
            origins: Vec::new(),
            cafs: Vec::new(),
            schema_version: MCORE_IR_SCHEMA_VERSION,
            source_lang: Some("emet".to_owned()),
            ctors: vec![],
            builtins: vec![],
            host_effects: vec![],
            funcs: vec![
                minimal_func(
                    "main",
                    FrontendExpr::Closure {
                        func: "helper".to_owned(),
                        captures: vec![],
                    },
                ),
                minimal_func("helper", FrontendExpr::IntLit(42)),
            ],
        };
        valid_module
            .validate()
            .expect("defined closure target must pass validate()");
    }
}
