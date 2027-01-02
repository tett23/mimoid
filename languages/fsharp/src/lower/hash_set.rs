//! Lowering for `System.Collections.Generic.HashSet<'T>` backed by a mutable ref cell holding a
//! deduplicated list (`TAG_NIL` / `TAG_CONS`).

use super::{LowerCtx, TAG_CONS, TAG_NIL, TypedExpr, error_at};
use crate::typeck::{
    ARRAY, BOOL, FLOAT, FLOAT32, HASH_SET, INT, LIST, STRING, UNIT, argument_of, of,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, if_else, int, let_in, make_con, p1, p2, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

impl LowerCtx {
    fn hash_set_eq_expr(
        &mut self,
        elem_ty: Option<&Ty>,
        a: FrontendExpr,
        b: FrontendExpr,
    ) -> FrontendExpr {
        match elem_ty {
            Some(ty) if *ty == Ty::con(STRING) => {
                let eq = self.string_equals_ordinal();
                app(eq, vec![a, b])
            }
            Some(ty) if *ty == Ty::con(FLOAT) || *ty == Ty::con(FLOAT32) => {
                // `EqualityComparer<double>.Default.Equals(NaN, NaN)` is `true` in .NET.
                let [av, bv] = ["_hsa", "_hsb"].map(|n| self.fresh.fresh(n));
                let body = if_else(
                    p2(P::FEq, var(&av), var(&av)),
                    p2(P::FEq, var(&av), var(&bv)),
                    if_else(
                        p2(P::FEq, var(&bv), var(&bv)),
                        bool_lit(false),
                        bool_lit(true),
                    ),
                );
                let_in(av, a, let_in(bv, b, body))
            }
            Some(ty) => self.equal(ty, a, b),
            None => p2(P::Eq, a, b),
        }
    }

    pub(super) fn hash_set_eq_fn(&mut self, elem_ty: Option<&Ty>) -> String {
        let key = match elem_ty {
            Some(ty) => format!("hashset_eq:{ty}"),
            None => "hashset_eq:unknown".to_owned(),
        };
        let body = self.hash_set_eq_expr(elem_ty, var("a"), var("b"));
        self.runtime(&key, |ctx, name| {
            ctx.define(name, &["a", "b"], body);
        })
    }

    fn hash_set_list_contains(&mut self, elem_ty: Option<&Ty>) -> String {
        let eq_fn = self.hash_set_eq_fn(elem_ty);
        let key = format!("hashset_list_contains:{eq_fn}");
        self.runtime(&key, |ctx, name| {
            let body = case_expr(
                var("xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: bool_lit(false),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec!["h".to_owned(), "t".to_owned()],
                        body: if_else(
                            app(&eq_fn, vec![var("h"), var("item")]),
                            bool_lit(true),
                            app(name, vec![var("t"), var("item")]),
                        ),
                    },
                ],
                None,
            );
            ctx.define(name, &["xs", "item"], body);
        })
    }

    fn hash_set_list_remove(&mut self, elem_ty: Option<&Ty>) -> String {
        let eq_fn = self.hash_set_eq_fn(elem_ty);
        let key = format!("hashset_list_remove:{eq_fn}");
        let pair_tag = super::TAG_TUPLE2;
        self.runtime(&key, |ctx, name| {
            let body = case_expr(
                var("xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(
                            pair_tag,
                            "_Tuple2",
                            vec![bool_lit(false), make_con(TAG_NIL, "Nil", Vec::new())],
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec!["h".to_owned(), "t".to_owned()],
                        body: if_else(
                            app(&eq_fn, vec![var("h"), var("item")]),
                            make_con(pair_tag, "_Tuple2", vec![bool_lit(true), var("t")]),
                            case_expr(
                                app(name, vec![var("t"), var("item")]),
                                vec![FrontendAlt {
                                    tag: pair_tag,
                                    ctor_name: "_Tuple2".to_owned(),
                                    bindings: vec!["removed".to_owned(), "rest".to_owned()],
                                    body: make_con(
                                        pair_tag,
                                        "_Tuple2",
                                        vec![
                                            var("removed"),
                                            make_con(
                                                TAG_CONS,
                                                "_Cons",
                                                vec![var("h"), var("rest")],
                                            ),
                                        ],
                                    ),
                                }],
                                None,
                            ),
                        ),
                    },
                ],
                None,
            );
            ctx.define(name, &["xs", "item"], body);
        })
    }

    pub(super) fn hash_set_list_len(&mut self) -> String {
        self.runtime("hashset_list_len", |ctx, name| {
            let body = case_expr(
                var("xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: int(0),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec!["_h".to_owned(), "t".to_owned()],
                        body: p2(P::Add, int(1), app(name, vec![var("t")])),
                    },
                ],
                None,
            );
            ctx.define(name, &["xs"], body);
        })
    }

    fn hash_set_add_fn(&mut self, elem_ty: Option<&Ty>) -> String {
        let contains = self.hash_set_list_contains(elem_ty);
        let key = format!("hashset_add:{contains}");
        self.runtime(&key, |ctx, name| {
            let set_expr = p2(
                P::RefSet,
                var("s"),
                make_con(TAG_CONS, "_Cons", vec![var("item"), var("xs")]),
            );
            let body = let_in(
                "xs",
                p1(P::RefGet, var("s")),
                if_else(
                    app(&contains, vec![var("xs"), var("item")]),
                    bool_lit(false),
                    let_in("_u", set_expr, bool_lit(true)),
                ),
            );
            ctx.define(name, &["s", "item"], body);
        })
    }

    fn hash_set_from_list_fn(&mut self, elem_ty: Option<&Ty>) -> String {
        let add_fn = self.hash_set_add_fn(elem_ty);
        let key = format!("hashset_from_list:{add_fn}");
        self.runtime(&key, |ctx, name| {
            let loop_name = format!("{name}__loop");
            ctx.define(
                &loop_name,
                &["s", "xs"],
                case_expr(
                    var("xs"),
                    vec![
                        FrontendAlt {
                            tag: TAG_NIL,
                            ctor_name: "Nil".to_owned(),
                            bindings: Vec::new(),
                            body: var("s"),
                        },
                        FrontendAlt {
                            tag: TAG_CONS,
                            ctor_name: "_Cons".to_owned(),
                            bindings: vec!["h".to_owned(), "t".to_owned()],
                            body: let_in(
                                "_u",
                                app(&add_fn, vec![var("s"), var("h")]),
                                app(&loop_name, vec![var("s"), var("t")]),
                            ),
                        },
                    ],
                    None,
                ),
            );
            let body = let_in(
                "s",
                p1(P::RefNew, make_con(TAG_NIL, "Nil", Vec::new())),
                app(&loop_name, vec![var("s"), var("xs")]),
            );
            ctx.define(name, &["xs"], body);
        })
    }

    fn hash_set_from_array_fn(&mut self, elem_ty: Option<&Ty>) -> String {
        let add_fn = self.hash_set_add_fn(elem_ty);
        let key = format!("hashset_from_array:{add_fn}");
        self.runtime(&key, |ctx, name| {
            let loop_name = format!("{name}__loop");
            ctx.define(
                &loop_name,
                &["s", "arr", "n", "i"],
                if_else(
                    p2(P::Ge, var("i"), var("n")),
                    var("s"),
                    let_in(
                        "_u",
                        app(
                            &add_fn,
                            vec![var("s"), p2(P::ArrayGet, var("arr"), var("i"))],
                        ),
                        app(
                            &loop_name,
                            vec![var("s"), var("arr"), var("n"), p2(P::Add, var("i"), int(1))],
                        ),
                    ),
                ),
            );
            let body = let_in(
                "s",
                p1(P::RefNew, make_con(TAG_NIL, "Nil", Vec::new())),
                app(
                    &loop_name,
                    vec![var("s"), var("arr"), p1(P::ArrayLen, var("arr")), int(0)],
                ),
            );
            ctx.define(name, &["arr"], body);
        })
    }

    /// `HashSet()` / `new HashSet<'T>()` / `HashSet(items)` / `new HashSet<'T>(items)`.
    pub(super) fn new_hash_set(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
        expected_ty: Option<&Ty>,
    ) -> Result<TypedExpr, String> {
        let is_unit = |a: &TypedExpr| {
            a.ty.as_ref() == Some(&Ty::con(UNIT))
                || matches!(a.expr, FrontendExpr::MakeCon { tag: 0, ref fields, .. } if fields.is_empty())
        };
        let empty = || p1(P::RefNew, make_con(TAG_NIL, "Nil", Vec::new()));
        let expected_elem = expected_ty.and_then(|t| argument_of(t, HASH_SET)).cloned();
        let (expr, elem_ty) = match args.as_slice() {
            [] => (empty(), expected_elem),
            [arg] if is_unit(arg) => (empty(), expected_elem),
            [arg]
                if arg.is_array
                    || arg
                        .ty
                        .as_ref()
                        .and_then(|t| argument_of(t, ARRAY))
                        .is_some() =>
            {
                let elem_ty = arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, ARRAY))
                    .cloned()
                    .or(expected_elem);
                let from_arr = self.hash_set_from_array_fn(elem_ty.as_ref());
                (app(from_arr, vec![arg.expr.clone()]), elem_ty)
            }
            [arg] if arg.ty.as_ref().and_then(|t| argument_of(t, LIST)).is_some() => {
                let elem_ty = arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, LIST))
                    .cloned()
                    .or(expected_elem);
                let from_list = self.hash_set_from_list_fn(elem_ty.as_ref());
                (app(from_list, vec![arg.expr.clone()]), elem_ty)
            }
            [arg]
                if arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, HASH_SET))
                    .is_some() =>
            {
                let elem_ty = arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, HASH_SET))
                    .cloned()
                    .or(expected_elem);
                let from_list = self.hash_set_from_list_fn(elem_ty.as_ref());
                (
                    app(from_list, vec![p1(P::RefGet, arg.expr.clone())]),
                    elem_ty,
                )
            }
            _ => return Err(error_at(node, "unsupported call of `HashSet`")),
        };
        let out = TypedExpr::scalar(expr);
        Ok(match elem_ty {
            Some(ty) => out.of_type(&of(HASH_SET, ty)),
            None => out,
        })
    }

    /// `hs.Add(item) : bool`.
    pub(super) fn hash_set_add(&mut self, recv: TypedExpr, item: TypedExpr) -> TypedExpr {
        let elem_ty = recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, HASH_SET))
            .cloned()
            .or_else(|| item.ty.clone());
        let add_fn = self.hash_set_add_fn(elem_ty.as_ref());
        TypedExpr::scalar(app(add_fn, vec![recv.expr, item.expr])).of_type(&Ty::con(BOOL))
    }

    /// `hs.Contains(item) : bool`.
    pub(super) fn hash_set_contains(&mut self, recv: TypedExpr, item: TypedExpr) -> TypedExpr {
        let elem_ty = recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, HASH_SET))
            .cloned()
            .or_else(|| item.ty.clone());
        let contains = self.hash_set_list_contains(elem_ty.as_ref());
        TypedExpr::scalar(app(contains, vec![p1(P::RefGet, recv.expr), item.expr]))
            .of_type(&Ty::con(BOOL))
    }

    /// `hs.Remove(item) : bool`.
    pub(super) fn hash_set_remove(&mut self, recv: TypedExpr, item: TypedExpr) -> TypedExpr {
        let elem_ty = recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, HASH_SET))
            .cloned()
            .or_else(|| item.ty.clone());
        let remove = self.hash_set_list_remove(elem_ty.as_ref());
        let sv = self.fresh.fresh("_hss");
        let removed = self.fresh.fresh("_hsrem");
        let rest = self.fresh.fresh("_hsrest");
        let body = case_expr(
            app(remove, vec![p1(P::RefGet, var(&sv)), item.expr]),
            vec![FrontendAlt {
                tag: super::TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![removed.clone(), rest.clone()],
                body: if_else(
                    var(&removed),
                    let_in("_u", p2(P::RefSet, var(&sv), var(&rest)), bool_lit(true)),
                    bool_lit(false),
                ),
            }],
            None,
        );
        TypedExpr::scalar(let_in(sv, recv.expr, body)).of_type(&Ty::con(BOOL))
    }

    /// `hs.Clear() : unit`.
    pub(super) fn hash_set_clear(&mut self, recv: TypedExpr) -> TypedExpr {
        TypedExpr::scalar(p2(
            P::RefSet,
            recv.expr,
            make_con(TAG_NIL, "Nil", Vec::new()),
        ))
        .of_type(&Ty::con(UNIT))
    }

    /// `hs.Count : int`.
    pub(super) fn hash_set_count(&mut self, recv: TypedExpr) -> TypedExpr {
        let len = self.hash_set_list_len();
        TypedExpr::scalar(app(len, vec![p1(P::RefGet, recv.expr)])).of_type(&Ty::con(INT))
    }
}
