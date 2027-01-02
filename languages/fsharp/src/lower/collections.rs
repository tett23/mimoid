//! Lowering for `ResizeArray<'T>` (`System.Collections.Generic.List<'T>`) and
//! `System.Collections.Generic.Dictionary<'K, 'V>`.

use super::exceptions::{ARGUMENT, OUT_OF_RANGE, raise};
use super::{LowerCtx, TAG_CONS, TAG_NIL, TAG_TUPLE2, TypedExpr, error_at};
use crate::typeck::{
    ARRAY, BOOL, DICTIONARY, INT, LIST, RESIZE_ARRAY, UNIT, argument_of, of, two_arguments_of,
};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, case_expr, if_else, int, let_in, make_con, p1, p2, prim, str_lit, unit, var,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

const KEY_NOT_FOUND: &str = "System.Collections.Generic.KeyNotFoundException";

impl LowerCtx {
    fn array_copy_range_fn(&mut self) -> String {
        self.runtime("array_copy_range", |ctx, name| {
            let body = if_else(
                p2(P::Lt, var("i"), var("n")),
                let_in(
                    "_set",
                    prim(
                        P::ArraySet,
                        vec![var("dst"), var("i"), p2(P::ArrayGet, var("src"), var("i"))],
                    ),
                    app(
                        name,
                        vec![
                            var("src"),
                            var("dst"),
                            p2(P::Add, var("i"), int(1)),
                            var("n"),
                        ],
                    ),
                ),
                unit(),
            );
            ctx.define(name, &["src", "dst", "i", "n"], body);
        })
    }

    fn resize_array_add_fn(&mut self) -> String {
        let copy = self.array_copy_range_fn();
        let key = format!("resize_array_add:{copy}");
        self.runtime(&key, |ctx, name| {
            let grow = let_in(
                "ncap",
                if_else(
                    p2(P::Lt, var("cap"), int(4)),
                    int(4),
                    p2(P::Mul, var("cap"), int(2)),
                ),
                let_in(
                    "narr",
                    p2(P::ArrayNew, var("ncap"), int(0)),
                    let_in(
                        "_cp",
                        app(&copy, vec![var("arr"), var("narr"), int(0), var("n")]),
                        let_in(
                            "_setn",
                            prim(P::ArraySet, vec![var("narr"), var("n"), var("item")]),
                            let_in(
                                "_sa",
                                p2(P::RefSet, var("ar"), var("narr")),
                                p2(P::RefSet, var("lr"), p2(P::Add, var("n"), int(1))),
                            ),
                        ),
                    ),
                ),
            );
            let append_fast = let_in(
                "_setn",
                prim(P::ArraySet, vec![var("arr"), var("n"), var("item")]),
                p2(P::RefSet, var("lr"), p2(P::Add, var("n"), int(1))),
            );
            let inner = let_in(
                "arr",
                p1(P::RefGet, var("ar")),
                let_in(
                    "n",
                    p1(P::RefGet, var("lr")),
                    let_in(
                        "cap",
                        p1(P::ArrayLen, var("arr")),
                        if_else(p2(P::Lt, var("n"), var("cap")), append_fast, grow),
                    ),
                ),
            );
            let body = case_expr(
                var("ra"),
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec!["ar".to_owned(), "lr".to_owned()],
                    body: inner,
                }],
                None,
            );
            ctx.define(name, &["ra", "item"], body);
        })
    }

    /// `ResizeArray()` / `ResizeArray(capacity)` / `ResizeArray(seq)`.
    pub(super) fn new_resize_array(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
        expected_ty: Option<&Ty>,
    ) -> Result<TypedExpr, String> {
        let is_unit = |a: &TypedExpr| {
            a.ty.as_ref() == Some(&Ty::con(UNIT))
                || matches!(a.expr, FrontendExpr::MakeCon { tag: 0, ref fields, .. } if fields.is_empty())
        };
        let empty = |cap: FrontendExpr| {
            make_con(
                TAG_TUPLE2,
                "_Tuple2",
                vec![
                    p1(P::RefNew, p2(P::ArrayNew, cap, int(0))),
                    p1(P::RefNew, int(0)),
                ],
            )
        };
        let expected_elem = expected_ty
            .and_then(|t| argument_of(t, RESIZE_ARRAY))
            .cloned();
        let (expr, elem_ty) = match args.as_slice() {
            [] => (empty(int(4)), expected_elem),
            [arg] if is_unit(arg) => (empty(int(4)), expected_elem),
            [arg] if arg.ty.as_ref() == Some(&Ty::con(INT)) => {
                let cv = self.fresh.fresh("_racap");
                let cap = if_else(p2(P::Lt, var(&cv), int(4)), int(4), var(&cv));
                (let_in(cv, arg.expr.clone(), empty(cap)), expected_elem)
            }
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
                let copy = self.array_copy_range_fn();
                let [src, n, cap, dst, cp] =
                    ["_rasrc", "_ran", "_racap", "_radst", "_racp"].map(|s| self.fresh.fresh(s));
                let made = make_con(
                    TAG_TUPLE2,
                    "_Tuple2",
                    vec![p1(P::RefNew, var(&dst)), p1(P::RefNew, var(&n))],
                );
                let body = let_in(
                    &src,
                    arg.expr.clone(),
                    let_in(
                        &n,
                        p1(P::ArrayLen, var(&src)),
                        let_in(
                            &cap,
                            if_else(p2(P::Lt, var(&n), int(4)), int(4), var(&n)),
                            let_in(
                                &dst,
                                p2(P::ArrayNew, var(&cap), int(0)),
                                let_in(
                                    cp,
                                    app(copy, vec![var(&src), var(&dst), int(0), var(&n)]),
                                    made,
                                ),
                            ),
                        ),
                    ),
                );
                (body, elem_ty)
            }
            [arg] if arg.ty.as_ref().and_then(|t| argument_of(t, LIST)).is_some() => {
                let elem_ty = arg
                    .ty
                    .as_ref()
                    .and_then(|t| argument_of(t, LIST))
                    .cloned()
                    .or(expected_elem);
                let add_fn = self.resize_array_add_fn();
                let push_all =
                    self.runtime(&format!("resize_array_from_list:{add_fn}"), |ctx, name| {
                        let body = case_expr(
                            var("xs"),
                            vec![
                                FrontendAlt {
                                    tag: TAG_NIL,
                                    ctor_name: "Nil".to_owned(),
                                    bindings: Vec::new(),
                                    body: var("ra"),
                                },
                                FrontendAlt {
                                    tag: TAG_CONS,
                                    ctor_name: "_Cons".to_owned(),
                                    bindings: vec!["h".to_owned(), "t".to_owned()],
                                    body: let_in(
                                        "_u",
                                        app(&add_fn, vec![var("ra"), var("h")]),
                                        app(name, vec![var("ra"), var("t")]),
                                    ),
                                },
                            ],
                            None,
                        );
                        ctx.define(name, &["ra", "xs"], body);
                    });
                let ra_v = self.fresh.fresh("_ra");
                let body = let_in(
                    &ra_v,
                    empty(int(4)),
                    app(push_all, vec![var(&ra_v), arg.expr.clone()]),
                );
                (body, elem_ty)
            }
            _ => return Err(error_at(node, "unsupported call of `ResizeArray`")),
        };
        let out = TypedExpr::scalar(expr);
        Ok(match elem_ty {
            Some(ty) => out.of_type(&of(RESIZE_ARRAY, ty)),
            None => out,
        })
    }

    pub(super) fn resize_array_count(&mut self, recv: TypedExpr) -> TypedExpr {
        let [ar, lr] = ["_raa", "_ral"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![ar, lr.clone()],
                body: p1(P::RefGet, var(&lr)),
            }],
            None,
        );
        TypedExpr::scalar(body).of_type(&Ty::con(INT))
    }

    pub(super) fn resize_array_add(&mut self, recv: TypedExpr, item: TypedExpr) -> TypedExpr {
        let add_fn = self.resize_array_add_fn();
        TypedExpr::scalar(app(add_fn, vec![recv.expr, item.expr])).of_type(&Ty::con(UNIT))
    }

    pub(super) fn resize_array_clear(&mut self, recv: TypedExpr) -> TypedExpr {
        let [ar, lr] = ["_raa", "_ral"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![ar, lr.clone()],
                body: p2(P::RefSet, var(&lr), int(0)),
            }],
            None,
        );
        TypedExpr::scalar(body).of_type(&Ty::con(UNIT))
    }

    pub(super) fn resize_array_get(&mut self, recv: TypedExpr, index: TypedExpr) -> TypedExpr {
        let elem_ty = recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, RESIZE_ARRAY))
            .cloned();
        let [ar, lr, iv, nv] = ["_raa", "_ral", "_rai", "_ran"].map(|n| self.fresh.fresh(n));
        let oob = raise(
            OUT_OF_RANGE,
            str_lit(
                "Index was out of range. Must be non-negative and less than the size of the collection.",
            ),
        );
        let in_bounds = if_else(
            p2(P::Lt, var(&iv), int(0)),
            bool_lit(false),
            p2(P::Lt, var(&iv), var(&nv)),
        );
        let inner = let_in(
            &iv,
            index.expr,
            let_in(
                &nv,
                p1(P::RefGet, var(&lr)),
                if_else(
                    in_bounds,
                    p2(P::ArrayGet, p1(P::RefGet, var(&ar)), var(&iv)),
                    oob,
                ),
            ),
        );
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![ar, lr],
                body: inner,
            }],
            None,
        );
        let out = TypedExpr::scalar(body);
        match elem_ty {
            Some(ty) => out.of_type(&ty),
            None => out,
        }
    }

    pub(super) fn resize_array_to_array(&mut self, recv: TypedExpr) -> TypedExpr {
        let elem_ty = recv
            .ty
            .as_ref()
            .and_then(|t| argument_of(t, RESIZE_ARRAY))
            .cloned();
        let copy = self.array_copy_range_fn();
        let [ar, lr, nv, dst, cp] =
            ["_raa", "_ral", "_ran", "_radst", "_racp"].map(|n| self.fresh.fresh(n));
        let inner = let_in(
            &nv,
            p1(P::RefGet, var(&lr)),
            let_in(
                &dst,
                p2(P::ArrayNew, var(&nv), int(0)),
                let_in(
                    cp,
                    app(
                        copy,
                        vec![p1(P::RefGet, var(&ar)), var(&dst), int(0), var(&nv)],
                    ),
                    var(&dst),
                ),
            ),
        );
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![ar, lr],
                body: inner,
            }],
            None,
        );
        match elem_ty {
            Some(ty) => TypedExpr::array(body).of_type(&of(ARRAY, ty)),
            None => TypedExpr::array(body),
        }
    }

    // Dictionary<'K, 'V> --------------------------------------------------------------

    fn dict_list_try_get(&mut self, key_ty: Option<&Ty>) -> String {
        let eq_fn = self.hash_set_eq_fn(key_ty);
        let key = format!("dict_try_get:{eq_fn}");
        self.runtime(&key, |ctx, name| {
            let body = case_expr(
                var("xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(false), int(0)]),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec!["h".to_owned(), "t".to_owned()],
                        body: case_expr(
                            var("h"),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec!["k".to_owned(), "v".to_owned()],
                                body: if_else(
                                    app(&eq_fn, vec![var("k"), var("key")]),
                                    make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(true), var("v")]),
                                    app(name, vec![var("t"), var("key")]),
                                ),
                            }],
                            None,
                        ),
                    },
                ],
                None,
            );
            ctx.define(name, &["xs", "key"], body);
        })
    }

    fn dict_list_remove(&mut self, key_ty: Option<&Ty>) -> String {
        let eq_fn = self.hash_set_eq_fn(key_ty);
        let key = format!("dict_remove:{eq_fn}");
        self.runtime(&key, |ctx, name| {
            let body = case_expr(
                var("xs"),
                vec![
                    FrontendAlt {
                        tag: TAG_NIL,
                        ctor_name: "Nil".to_owned(),
                        bindings: Vec::new(),
                        body: make_con(
                            TAG_TUPLE2,
                            "_Tuple2",
                            vec![bool_lit(false), make_con(TAG_NIL, "Nil", Vec::new())],
                        ),
                    },
                    FrontendAlt {
                        tag: TAG_CONS,
                        ctor_name: "_Cons".to_owned(),
                        bindings: vec!["h".to_owned(), "t".to_owned()],
                        body: case_expr(
                            var("h"),
                            vec![FrontendAlt {
                                tag: TAG_TUPLE2,
                                ctor_name: "_Tuple2".to_owned(),
                                bindings: vec!["k".to_owned(), "v".to_owned()],
                                body: if_else(
                                    app(&eq_fn, vec![var("k"), var("key")]),
                                    make_con(TAG_TUPLE2, "_Tuple2", vec![bool_lit(true), var("t")]),
                                    case_expr(
                                        app(name, vec![var("t"), var("key")]),
                                        vec![FrontendAlt {
                                            tag: TAG_TUPLE2,
                                            ctor_name: "_Tuple2".to_owned(),
                                            bindings: vec!["rem".to_owned(), "rest".to_owned()],
                                            body: make_con(
                                                TAG_TUPLE2,
                                                "_Tuple2",
                                                vec![
                                                    var("rem"),
                                                    make_con(
                                                        TAG_CONS,
                                                        "_Cons",
                                                        vec![
                                                            make_con(
                                                                TAG_TUPLE2,
                                                                "_Tuple2",
                                                                vec![var("k"), var("v")],
                                                            ),
                                                            var("rest"),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                        }],
                                        None,
                                    ),
                                ),
                            }],
                            None,
                        ),
                    },
                ],
                None,
            );
            ctx.define(name, &["xs", "key"], body);
        })
    }

    /// `Dictionary()` / `Dictionary(capacity)`.
    pub(super) fn new_dictionary(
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
        let expr = match args.as_slice() {
            [] => empty(),
            [arg] if is_unit(arg) || arg.ty.as_ref() == Some(&Ty::con(INT)) => empty(),
            _ => return Err(error_at(node, "unsupported call of `Dictionary`")),
        };
        let out = TypedExpr::scalar(expr);
        Ok(
            match expected_ty.filter(|t| two_arguments_of(t, DICTIONARY).is_some()) {
                Some(ty) => out.of_type(ty),
                None => out,
            },
        )
    }

    pub(super) fn dictionary_count(&mut self, recv: TypedExpr) -> TypedExpr {
        let len_fn = self.hash_set_list_len();
        TypedExpr::scalar(app(len_fn, vec![p1(P::RefGet, recv.expr)])).of_type(&Ty::con(INT))
    }

    pub(super) fn dictionary_try_get(&mut self, recv: TypedExpr, key: TypedExpr) -> TypedExpr {
        let (k_ty, v_ty) = recv
            .ty
            .as_ref()
            .and_then(|t| two_arguments_of(t, DICTIONARY))
            .map(|(k, v)| (Some(k.clone()), Some(v.clone())))
            .unwrap_or((key.ty.clone(), None));
        let try_get = self.dict_list_try_get(k_ty.as_ref());
        let out = TypedExpr::scalar(app(try_get, vec![p1(P::RefGet, recv.expr), key.expr]));
        match (k_ty, v_ty) {
            (Some(_), Some(v)) => out.of_type(&crate::typeck::tuple(vec![Ty::con(BOOL), v])),
            _ => out,
        }
    }

    pub(super) fn dictionary_contains_key(&mut self, recv: TypedExpr, key: TypedExpr) -> TypedExpr {
        let k_ty = recv
            .ty
            .as_ref()
            .and_then(|t| two_arguments_of(t, DICTIONARY))
            .map(|(k, _)| k.clone())
            .or(key.ty.clone());
        let try_get = self.dict_list_try_get(k_ty.as_ref());
        let [found, unused] = ["_df", "_dv"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            app(try_get, vec![p1(P::RefGet, recv.expr), key.expr]),
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![found.clone(), unused],
                body: var(&found),
            }],
            None,
        );
        TypedExpr::scalar(body).of_type(&Ty::con(BOOL))
    }

    pub(super) fn dictionary_get(&mut self, recv: TypedExpr, key: TypedExpr) -> TypedExpr {
        let (k_ty, v_ty) = recv
            .ty
            .as_ref()
            .and_then(|t| two_arguments_of(t, DICTIONARY))
            .map(|(k, v)| (Some(k.clone()), Some(v.clone())))
            .unwrap_or((key.ty.clone(), None));
        let try_get = self.dict_list_try_get(k_ty.as_ref());
        let [found, val] = ["_df", "_dv"].map(|n| self.fresh.fresh(n));
        let missing = raise(
            KEY_NOT_FOUND,
            str_lit("The given key was not present in the dictionary."),
        );
        let body = case_expr(
            app(try_get, vec![p1(P::RefGet, recv.expr), key.expr]),
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![found.clone(), val.clone()],
                body: if_else(var(&found), var(&val), missing),
            }],
            None,
        );
        let out = TypedExpr::scalar(body);
        match v_ty {
            Some(v) => out.of_type(&v),
            None => out,
        }
    }

    pub(super) fn dictionary_add(&mut self, recv: TypedExpr, arg: TypedExpr) -> TypedExpr {
        let k_ty = recv
            .ty
            .as_ref()
            .and_then(|t| two_arguments_of(t, DICTIONARY))
            .map(|(k, _)| k.clone())
            .or_else(|| {
                arg.ty
                    .as_ref()
                    .and_then(crate::typeck::tuple_items)
                    .and_then(|items| items.first().copied().cloned())
            });
        let try_get = self.dict_list_try_get(k_ty.as_ref());
        let [dv, kv, vv, xs, found, unused] =
            ["_dref", "_dk", "_dv", "_dxs", "_df", "_du"].map(|n| self.fresh.fresh(n));
        let dup = raise(
            ARGUMENT,
            str_lit("An item with the same key has already been added."),
        );
        let insert = p2(
            P::RefSet,
            var(&dv),
            make_con(
                TAG_CONS,
                "_Cons",
                vec![
                    make_con(TAG_TUPLE2, "_Tuple2", vec![var(&kv), var(&vv)]),
                    var(&xs),
                ],
            ),
        );
        let checked = let_in(
            &xs,
            p1(P::RefGet, var(&dv)),
            case_expr(
                app(try_get, vec![var(&xs), var(&kv)]),
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec![found.clone(), unused],
                    body: if_else(var(&found), dup, insert),
                }],
                None,
            ),
        );
        let unpacked = case_expr(
            arg.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![kv, vv],
                body: checked,
            }],
            None,
        );
        TypedExpr::scalar(let_in(dv, recv.expr, unpacked)).of_type(&Ty::con(UNIT))
    }

    pub(super) fn dictionary_remove(&mut self, recv: TypedExpr, key: TypedExpr) -> TypedExpr {
        let k_ty = recv
            .ty
            .as_ref()
            .and_then(|t| two_arguments_of(t, DICTIONARY))
            .map(|(k, _)| k.clone())
            .or(key.ty.clone());
        let remove = self.dict_list_remove(k_ty.as_ref());
        let [dv, rem, rest, u] = ["_dref", "_drem", "_drest", "_du"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            app(remove, vec![p1(P::RefGet, var(&dv)), key.expr]),
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![rem.clone(), rest.clone()],
                body: if_else(
                    var(&rem),
                    let_in(u, p2(P::RefSet, var(&dv), var(&rest)), bool_lit(true)),
                    bool_lit(false),
                ),
            }],
            None,
        );
        TypedExpr::scalar(let_in(dv, recv.expr, body)).of_type(&Ty::con(BOOL))
    }

    pub(super) fn dictionary_clear(&mut self, recv: TypedExpr) -> TypedExpr {
        TypedExpr::scalar(p2(
            P::RefSet,
            recv.expr,
            make_con(TAG_NIL, "Nil", Vec::new()),
        ))
        .of_type(&Ty::con(UNIT))
    }
}
