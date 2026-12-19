use super::*;

pub(super) fn lower_records(program: &mut CoreProgram, fresh: &mut usize) {
    let mut labels = BTreeSet::new();
    let mut needs_get = false;
    let mut needs_set = false;
    for func in &program.funcs {
        collect_record_labels(&func.body, &mut labels, &mut needs_get, &mut needs_set);
    }
    if labels.is_empty() && !needs_get && !needs_set {
        return;
    }

    let label_ids: BTreeMap<String, i64> = labels
        .into_iter()
        .enumerate()
        .map(|(idx, lbl)| (lbl, idx as i64))
        .collect();

    for func in &mut program.funcs {
        func.body = rewrite_bottom_up(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &mut |expr| match expr {
                CoreExpr::RecordMake { fields } => {
                    let mut dedup: BTreeMap<i64, CoreExpr> = BTreeMap::new();
                    for (lbl, val) in fields {
                        let lid = label_ids[&lbl];
                        dedup.insert(lid, val);
                    }
                    let id = *fresh;
                    *fresh += 1;
                    let n = dedup.len();
                    let arr_name = format!("__rec_arr_{id}");
                    let mut bound_vals = Vec::with_capacity(n);
                    for (slot, (lid, val)) in dedup.into_iter().enumerate() {
                        let vname = format!("__rec_v_{id}_{slot}");
                        bound_vals.push((lid, vname, val));
                    }

                    let mut body = CoreExpr::Var(arr_name.clone());
                    for (slot, (lid, vname, _)) in bound_vals.iter().enumerate().rev() {
                        let val_idx = (slot * 2 + 1) as i64;
                        let key_idx = (slot * 2) as i64;
                        body = CoreExpr::Let {
                            name: "_".to_owned(),
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                args: vec![
                                    CoreExpr::Var(arr_name.clone()),
                                    CoreExpr::IntLit(val_idx),
                                    CoreExpr::Var(vname.clone()),
                                ],
                            }),
                            body: Box::new(body),
                            purity: Purity::MutOrHostEffect,
                        };
                        body = CoreExpr::Let {
                            name: "_".to_owned(),
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                args: vec![
                                    CoreExpr::Var(arr_name.clone()),
                                    CoreExpr::IntLit(key_idx),
                                    CoreExpr::IntLit(*lid),
                                ],
                            }),
                            body: Box::new(body),
                            purity: Purity::MutOrHostEffect,
                        };
                    }
                    body = CoreExpr::Let {
                        name: arr_name,
                        value: Box::new(CoreExpr::Prim {
                            op: PrimOp::ArrayNew,
                            args: vec![CoreExpr::IntLit((n * 2) as i64), CoreExpr::UnitLit],
                        }),
                        body: Box::new(body),
                        purity: Purity::MutOrHostEffect,
                    };
                    for (_, vname, val) in bound_vals.into_iter().rev() {
                        let purity = infer_expr_purity(&val);
                        body = CoreExpr::Let {
                            name: vname,
                            value: Box::new(val),
                            body: Box::new(body),
                            purity,
                        };
                    }
                    body
                }
                CoreExpr::RecordGet { record, label } => {
                    let lid = label_ids[&label];
                    CoreExpr::App {
                        func: "__mimoid_record_get".to_owned(),
                        args: vec![*record, CoreExpr::IntLit(lid)],
                        is_tail: false,
                    }
                }
                CoreExpr::RecordSet {
                    record,
                    label,
                    value,
                } => {
                    let lid = label_ids[&label];
                    CoreExpr::App {
                        func: "__mimoid_record_set".to_owned(),
                        args: vec![*record, CoreExpr::IntLit(lid), *value],
                        is_tail: false,
                    }
                }
                other => other,
            },
        );
    }

    if needs_get || needs_set {
        let mut helpers = Vec::new();
        if needs_get {
            helpers.push(make_record_bsearch_fn());
            helpers.push(make_record_get_fn());
        }
        if needs_set {
            helpers.push(make_record_lower_bound_fn());
            helpers.push(make_record_copy_fn());
            helpers.push(make_record_set_fn());
        }
        program.funcs.extend(helpers);
    }
}

pub(super) fn collect_record_labels(
    root: &CoreExpr,
    labels: &mut BTreeSet<String>,
    needs_get: &mut bool,
    needs_set: &mut bool,
) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::RecordMake { fields } => {
                for (l, v) in fields {
                    labels.insert(l.clone());
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, label } => {
                *needs_get = true;
                labels.insert(label.clone());
                stack.push(record);
            }
            CoreExpr::RecordSet {
                record,
                label,
                value,
            } => {
                *needs_set = true;
                labels.insert(label.clone());
                stack.push(value);
                stack.push(record);
            }
            CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
                stack.push(body);
                stack.push(value);
            }
            CoreExpr::LetRec { bindings, body } => {
                stack.push(body);
                for b in bindings {
                    stack.push(&b.value);
                }
            }
            CoreExpr::Force(e)
            | CoreExpr::Resume(e)
            | CoreExpr::Throw(e)
            | CoreExpr::Assume { body: e, .. } => stack.push(e),
            CoreExpr::Join { body, cont, .. }
            | CoreExpr::While {
                cond: body,
                body: cont,
            } => {
                stack.push(cont);
                stack.push(body);
            }
            CoreExpr::TryCatch { body, handler, .. } => {
                stack.push(handler);
                stack.push(body);
            }
            CoreExpr::Prim { args, .. }
            | CoreExpr::App { args, .. }
            | CoreExpr::BuiltinCall { args, .. }
            | CoreExpr::Jump { args, .. }
            | CoreExpr::HostCall { args, .. }
            | CoreExpr::Perform { args, .. }
            | CoreExpr::MakeCon { fields: args, .. }
            | CoreExpr::Closure { captures: args, .. } => stack.extend(args),
            CoreExpr::CallClosure { closure, args, .. } => {
                stack.extend(args);
                stack.push(closure);
            }
            CoreExpr::If {
                cond,
                then_br,
                else_br,
            } => {
                stack.push(else_br);
                stack.push(then_br);
                stack.push(cond);
            }
            CoreExpr::Case {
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
            CoreExpr::Handle {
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
            CoreExpr::Var(_)
            | CoreExpr::IntLit(_)
            | CoreExpr::BoolLit(_)
            | CoreExpr::StrLit(_)
            | CoreExpr::HostOpaqueLit { .. }
            | CoreExpr::BigIntLit { .. }
            | CoreExpr::FloatLit(_)
            | CoreExpr::UnitLit
            | CoreExpr::Erased => {}
        }
    }
}

pub(super) fn prim2(op: PrimOp, a: CoreExpr, b: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        args: vec![a, b],
    }
}

pub(super) fn prim3(op: PrimOp, a: CoreExpr, b: CoreExpr, c: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        args: vec![a, b, c],
    }
}

pub(super) fn make_record_helper(
    name: &str,
    params: Vec<&str>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    body: CoreExpr,
) -> CoreFunc {
    let purity = infer_expr_purity(&body);
    CoreFunc {
        name: name.to_owned(),
        is_pub: false,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity,
        body,
    }
}

pub(super) fn make_record_get_fn() -> CoreFunc {
    let body = CoreExpr::App {
        func: "__mimoid_record_bsearch".to_owned(),
        args: vec![
            CoreExpr::Var("rec".to_owned()),
            CoreExpr::Var("label_id".to_owned()),
            CoreExpr::IntLit(0),
            prim2(
                PrimOp::AShr,
                CoreExpr::Prim {
                    op: PrimOp::ArrayLen,
                    args: vec![CoreExpr::Var("rec".to_owned())],
                },
                CoreExpr::IntLit(1),
            ),
        ],
        is_tail: true,
    };
    make_record_helper(
        "__mimoid_record_get",
        vec!["rec", "label_id"],
        vec![ValType::HeapPtr, ValType::Scalar],
        ValType::Unknown,
        body,
    )
}

pub(super) fn make_record_bsearch_fn() -> CoreFunc {
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        ),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Mul,
            CoreExpr::Var("mid".to_owned()),
            CoreExpr::IntLit(2),
        ),
    );
    let found_val = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Add,
            prim2(
                PrimOp::Mul,
                CoreExpr::Var("mid".to_owned()),
                CoreExpr::IntLit(2),
            ),
            CoreExpr::IntLit(1),
        ),
    );
    let search_branch = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Eq,
            CoreExpr::Var("k".to_owned()),
            CoreExpr::Var("label_id".to_owned()),
        )),
        then_br: Box::new(found_val),
        else_br: Box::new(CoreExpr::If {
            cond: Box::new(prim2(
                PrimOp::Lt,
                CoreExpr::Var("k".to_owned()),
                CoreExpr::Var("label_id".to_owned()),
            )),
            then_br: Box::new(CoreExpr::App {
                func: "__mimoid_record_bsearch".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("mid".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    CoreExpr::Var("hi".to_owned()),
                ],
                is_tail: true,
            }),
            else_br: Box::new(CoreExpr::App {
                func: "__mimoid_record_bsearch".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    CoreExpr::Var("lo".to_owned()),
                    CoreExpr::Var("mid".to_owned()),
                ],
                is_tail: true,
            }),
        }),
    };
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Ge,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        )),
        then_br: Box::new(CoreExpr::Throw(Box::new(CoreExpr::StrLit(
            "missing record field".to_owned(),
        )))),
        else_br: Box::new(CoreExpr::Let {
            name: "mid".to_owned(),
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: "k".to_owned(),
                value: Box::new(k_expr),
                purity: Purity::TotalPure,
                body: Box::new(search_branch),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_bsearch",
        vec!["rec", "label_id", "lo", "hi"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Unknown,
        body,
    )
}

pub(super) fn make_record_lower_bound_fn() -> CoreFunc {
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        ),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var("rec".to_owned()),
        prim2(
            PrimOp::Mul,
            CoreExpr::Var("mid".to_owned()),
            CoreExpr::IntLit(2),
        ),
    );
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Ge,
            CoreExpr::Var("lo".to_owned()),
            CoreExpr::Var("hi".to_owned()),
        )),
        then_br: Box::new(CoreExpr::Var("lo".to_owned())),
        else_br: Box::new(CoreExpr::Let {
            name: "mid".to_owned(),
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: "k".to_owned(),
                value: Box::new(k_expr),
                purity: Purity::TotalPure,
                body: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(
                        PrimOp::Lt,
                        CoreExpr::Var("k".to_owned()),
                        CoreExpr::Var("label_id".to_owned()),
                    )),
                    then_br: Box::new(CoreExpr::App {
                        func: "__mimoid_record_lower_bound".to_owned(),
                        args: vec![
                            CoreExpr::Var("rec".to_owned()),
                            CoreExpr::Var("label_id".to_owned()),
                            prim2(
                                PrimOp::Add,
                                CoreExpr::Var("mid".to_owned()),
                                CoreExpr::IntLit(1),
                            ),
                            CoreExpr::Var("hi".to_owned()),
                        ],
                        is_tail: true,
                    }),
                    else_br: Box::new(CoreExpr::App {
                        func: "__mimoid_record_lower_bound".to_owned(),
                        args: vec![
                            CoreExpr::Var("rec".to_owned()),
                            CoreExpr::Var("label_id".to_owned()),
                            CoreExpr::Var("lo".to_owned()),
                            CoreExpr::Var("mid".to_owned()),
                        ],
                        is_tail: true,
                    }),
                }),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_lower_bound",
        vec!["rec", "label_id", "lo", "hi"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Scalar,
        body,
    )
}

pub(super) fn make_record_copy_fn() -> CoreFunc {
    let body = CoreExpr::If {
        cond: Box::new(prim2(
            PrimOp::Le,
            CoreExpr::Var("count".to_owned()),
            CoreExpr::IntLit(0),
        )),
        then_br: Box::new(CoreExpr::UnitLit),
        else_br: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(prim3(
                PrimOp::ArraySet,
                CoreExpr::Var("dst".to_owned()),
                CoreExpr::Var("dst_off".to_owned()),
                prim2(
                    PrimOp::ArrayGet,
                    CoreExpr::Var("src".to_owned()),
                    CoreExpr::Var("src_off".to_owned()),
                ),
            )),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("src".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("src_off".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    CoreExpr::Var("dst".to_owned()),
                    prim2(
                        PrimOp::Add,
                        CoreExpr::Var("dst_off".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                    prim2(
                        PrimOp::Sub,
                        CoreExpr::Var("count".to_owned()),
                        CoreExpr::IntLit(1),
                    ),
                ],
                is_tail: true,
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_copy",
        vec!["src", "src_off", "dst", "dst_off", "count"],
        vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Unknown,
        body,
    )
}

pub(super) fn make_record_set_fn() -> CoreFunc {
    let pos2 = prim2(
        PrimOp::Mul,
        CoreExpr::Var("pos".to_owned()),
        CoreExpr::IntLit(2),
    );
    let n2 = prim2(
        PrimOp::Mul,
        CoreExpr::Var("n".to_owned()),
        CoreExpr::IntLit(2),
    );
    let n1_2 = prim2(
        PrimOp::Mul,
        prim2(
            PrimOp::Add,
            CoreExpr::Var("n".to_owned()),
            CoreExpr::IntLit(1),
        ),
        CoreExpr::IntLit(2),
    );

    let update_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                    CoreExpr::Var("val".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Var("dst".to_owned())),
            }),
        }),
    };

    let insert_mid_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    pos2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    pos2.clone(),
                    CoreExpr::Var("label_id".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: "_".to_owned(),
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var("dst".to_owned()),
                        prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                        CoreExpr::Var("val".to_owned()),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Let {
                        name: "_".to_owned(),
                        value: Box::new(CoreExpr::App {
                            func: "__mimoid_record_copy".to_owned(),
                            args: vec![
                                CoreExpr::Var("rec".to_owned()),
                                pos2.clone(),
                                CoreExpr::Var("dst".to_owned()),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(
                                        PrimOp::Add,
                                        CoreExpr::Var("pos".to_owned()),
                                        CoreExpr::IntLit(1),
                                    ),
                                    CoreExpr::IntLit(2),
                                ),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(
                                        PrimOp::Sub,
                                        CoreExpr::Var("n".to_owned()),
                                        CoreExpr::Var("pos".to_owned()),
                                    ),
                                    CoreExpr::IntLit(2),
                                ),
                            ],
                            is_tail: false,
                        }),
                        purity: Purity::MutOrHostEffect,
                        body: Box::new(CoreExpr::Var("dst".to_owned())),
                    }),
                }),
            }),
        }),
    };

    let insert_end_branch = CoreExpr::Let {
        name: "dst".to_owned(),
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2, CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: "_".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_copy".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("dst".to_owned()),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: "_".to_owned(),
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var("dst".to_owned()),
                    n2.clone(),
                    CoreExpr::Var("label_id".to_owned()),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: "_".to_owned(),
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var("dst".to_owned()),
                        prim2(PrimOp::Add, n2, CoreExpr::IntLit(1)),
                        CoreExpr::Var("val".to_owned()),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Var("dst".to_owned())),
                }),
            }),
        }),
    };

    let body = CoreExpr::Let {
        name: "n".to_owned(),
        value: Box::new(prim2(
            PrimOp::AShr,
            CoreExpr::Prim {
                op: PrimOp::ArrayLen,
                args: vec![CoreExpr::Var("rec".to_owned())],
            },
            CoreExpr::IntLit(1),
        )),
        purity: Purity::TotalPure,
        body: Box::new(CoreExpr::Let {
            name: "pos".to_owned(),
            value: Box::new(CoreExpr::App {
                func: "__mimoid_record_lower_bound".to_owned(),
                args: vec![
                    CoreExpr::Var("rec".to_owned()),
                    CoreExpr::Var("label_id".to_owned()),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var("n".to_owned()),
                ],
                is_tail: false,
            }),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::If {
                cond: Box::new(prim2(
                    PrimOp::Lt,
                    CoreExpr::Var("pos".to_owned()),
                    CoreExpr::Var("n".to_owned()),
                )),
                then_br: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(
                        PrimOp::Eq,
                        prim2(PrimOp::ArrayGet, CoreExpr::Var("rec".to_owned()), pos2),
                        CoreExpr::Var("label_id".to_owned()),
                    )),
                    then_br: Box::new(update_branch),
                    else_br: Box::new(insert_mid_branch),
                }),
                else_br: Box::new(insert_end_branch),
            }),
        }),
    };
    make_record_helper(
        "__mimoid_record_set",
        vec!["rec", "label_id", "val"],
        vec![ValType::HeapPtr, ValType::Scalar, ValType::Unknown],
        ValType::HeapPtr,
        body,
    )
}
