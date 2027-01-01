//! Shared 33-variant expression AST macro for `FrontendExpr` and `CoreExpr` (root ADR 0150).

/// Generates the shared 33-variant expression AST enum body parameterized over
/// identifier type (`$id`), float representation (`$float`), `Let` purity
/// annotation (`$let_purity`), and nested binding/alternative/handler types.
///
/// Using a declarative macro lets `FrontendExpr` keep its custom stack-safe
/// `Drop` and iterative `PartialEq` (preserving `.mcor` v1/v2 wire compatibility
/// byte-for-byte) while `CoreExpr` keeps by-value pattern-match destructuring
/// without `Drop` restrictions.
#[macro_export]
macro_rules! define_expr_node {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            id: $id:ty,
            float: $float:ty,
            let_purity: $let_purity:ty,
            rec_binding: $rec_binding:ty,
            alt: $alt:ty,
            handler: $handler:ty,
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            Var($id),
            IntLit(i64),
            BoolLit(bool),
            StrLit(String),
            HostOpaqueLit {
                type_tag: String,
                handle: u64,
            },
            BigIntLit {
                neg: bool,
                words: Vec<u64>,
            },
            FloatLit($float),
            UnitLit,
            Erased,
            Let {
                name: $id,
                value: Box<Self>,
                body: Box<Self>,
                purity: $let_purity,
            },
            LetThunk {
                name: $id,
                cycle_mode: $crate::mcore::CycleMode,
                value: Box<Self>,
                body: Box<Self>,
            },
            LetRec {
                bindings: Vec<$rec_binding>,
                body: Box<Self>,
            },
            Force(Box<Self>),
            Join {
                name: $id,
                params: Vec<$id>,
                body: Box<Self>,
                cont: Box<Self>,
            },
            Jump {
                name: $id,
                args: Vec<Self>,
            },
            Prim {
                op: $crate::mcore::PrimOp,
                /// Always `Unresolved` unless [`$crate::mcore::PrimOp::has_int_kind`] (root ADR 0471).
                kind: $crate::mcore::IntKind,
                args: Vec<Self>,
            },
            MakeCon {
                tag: u32,
                ctor_name: $id,
                fields: Vec<Self>,
            },
            Case {
                scrutinee: Box<Self>,
                alts: Vec<$alt>,
                default: Option<Box<Self>>,
            },
            If {
                cond: Box<Self>,
                then_br: Box<Self>,
                else_br: Box<Self>,
            },
            App {
                func: $id,
                args: Vec<Self>,
                is_tail: bool,
            },
            BuiltinCall {
                name: $id,
                args: Vec<Self>,
            },
            Closure {
                func: $id,
                captures: Vec<Self>,
            },
            CallClosure {
                closure: Box<Self>,
                args: Vec<Self>,
                is_tail: bool,
            },
            HostCall {
                eff: Option<$id>,
                op: $id,
                args: Vec<Self>,
            },
            Perform {
                eff: Option<$id>,
                op: $id,
                effect_key: Option<$crate::frontend_ir::EffectKeyExpr<Self>>,
                args: Vec<Self>,
            },
            MakeEffectWitness {
                arg: $crate::frontend_ir::EffectKeyArgExpr<Self>,
            },
            Handle {
                body: Box<Self>,
                handlers: Vec<$handler>,
                ret: Option<($id, Box<Self>)>,
            },
            Resume(Box<Self>),
            Assume {
                pred: $crate::mcore::ConstraintPred,
                body: Box<Self>,
            },
            While {
                cond: Box<Self>,
                body: Box<Self>,
            },
            Throw(Box<Self>),
            TryCatch {
                body: Box<Self>,
                catch_var: $id,
                handler: Box<Self>,
            },
            RecordMake {
                fields: Vec<($id, Self)>,
            },
            RecordGet {
                record: Box<Self>,
                label: $id,
            },
            RecordSet {
                record: Box<Self>,
                label: $id,
                value: Box<Self>,
            },
        }
    };
}
