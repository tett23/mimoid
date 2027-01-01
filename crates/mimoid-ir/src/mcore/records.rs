use super::*;

pub(super) fn lower_records(program: &mut CoreProgram, fresh: &mut usize) {
    let mut labels: BTreeSet<SymId> = BTreeSet::new();
    let mut needs_get = false;
    let mut needs_set = false;
    for func in &program.funcs {
        collect_record_labels(&func.body, &mut labels, &mut needs_get, &mut needs_set);
    }
    if labels.is_empty() && !needs_get && !needs_set {
        return;
    }

    let mut sorted_labels: Vec<SymId> = labels.into_iter().collect();
    sorted_labels.sort_by(|&a, &b| program.syms.resolve(a).cmp(program.syms.resolve(b)));
    let mut label_ids: SymIdMap<i64> = SymIdMap::new();
    for (idx, lbl) in sorted_labels.into_iter().enumerate() {
        label_ids.insert(lbl, idx as i64);
    }

    let syms = &mut program.syms;
    let wild_sym = syms.intern("_");
    let rec_get_sym = syms.intern("__mimoid_record_get");
    let rec_set_sym = syms.intern("__mimoid_record_set");

    for func in &mut program.funcs {
        func.body = rewrite_bottom_up(
            std::mem::replace(&mut func.body, CoreExpr::UnitLit),
            &mut |expr| match expr {
                CoreExpr::RecordMake { fields } => {
                    let mut dedup: BTreeMap<i64, CoreExpr> = BTreeMap::new();
                    for (lbl, val) in fields {
                        let lid = label_ids[lbl];
                        dedup.insert(lid, val);
                    }
                    let id = *fresh;
                    *fresh += 1;
                    let n = dedup.len();
                    let arr_name = syms.intern_owned(format!("__rec_arr_{id}"));
                    let mut bound_vals = Vec::with_capacity(n);
                    for (slot, (lid, val)) in dedup.into_iter().enumerate() {
                        let vname = syms.intern_owned(format!("__rec_v_{id}_{slot}"));
                        bound_vals.push((lid, vname, val));
                    }

                    let mut body = CoreExpr::Var(arr_name);
                    for (slot, (lid, vname, _)) in bound_vals.iter().enumerate().rev() {
                        let val_idx = (slot * 2 + 1) as i64;
                        let key_idx = (slot * 2) as i64;
                        body = CoreExpr::Let {
                            name: wild_sym,
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    CoreExpr::Var(arr_name),
                                    CoreExpr::IntLit(val_idx),
                                    CoreExpr::Var(*vname),
                                ],
                            }),
                            body: Box::new(body),
                            purity: Purity::MutOrHostEffect,
                        };
                        body = CoreExpr::Let {
                            name: wild_sym,
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::ArraySet,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    CoreExpr::Var(arr_name),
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
                            kind: IntKind::Unresolved,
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
                    let lid = label_ids[label];
                    CoreExpr::App {
                        func: rec_get_sym,
                        args: vec![*record, CoreExpr::IntLit(lid)],
                        is_tail: false,
                    }
                }
                CoreExpr::RecordSet {
                    record,
                    label,
                    value,
                } => {
                    let lid = label_ids[label];
                    CoreExpr::App {
                        func: rec_set_sym,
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
            helpers.push(make_record_bsearch_fn(syms));
            helpers.push(make_record_get_fn(syms));
        }
        if needs_set {
            helpers.push(make_record_lower_bound_fn(syms));
            helpers.push(make_record_copy_fn(syms));
            helpers.push(make_record_set_fn(syms));
        }
        program.funcs.extend(helpers);
        program.rebuild_func_index();
    }
}

pub(super) fn collect_record_labels(
    root: &CoreExpr,
    labels: &mut BTreeSet<SymId>,
    needs_get: &mut bool,
    needs_set: &mut bool,
) {
    let mut stack = vec![root];
    while let Some(expr) = stack.pop() {
        match expr {
            CoreExpr::RecordMake { fields } => {
                for (l, v) in fields {
                    labels.insert(*l);
                    stack.push(v);
                }
            }
            CoreExpr::RecordGet { record, label } => {
                *needs_get = true;
                labels.insert(*label);
                stack.push(record);
            }
            CoreExpr::RecordSet {
                record,
                label,
                value,
            } => {
                *needs_set = true;
                labels.insert(*label);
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
            | CoreExpr::Erased
            | CoreExpr::MakeEffectWitness { .. } => {}
        }
    }
}

pub(super) fn prim2(op: PrimOp, a: CoreExpr, b: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    }
}

pub(super) fn prim3(op: PrimOp, a: CoreExpr, b: CoreExpr, c: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op,
        kind: IntKind::Unresolved,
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

pub(super) fn make_record_get_fn(syms: &mut SymTable) -> CoreFunc {
    let bsearch = syms.intern("__mimoid_record_bsearch");
    let rec = syms.intern("rec");
    let label_id = syms.intern("label_id");
    let body = CoreExpr::App {
        func: bsearch,
        args: vec![
            CoreExpr::Var(rec),
            CoreExpr::Var(label_id),
            CoreExpr::IntLit(0),
            prim2(
                PrimOp::AShr,
                CoreExpr::Prim {
                    op: PrimOp::ArrayLen,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(rec)],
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

pub(super) fn make_record_bsearch_fn(syms: &mut SymTable) -> CoreFunc {
    let bsearch = syms.intern("__mimoid_record_bsearch");
    let rec = syms.intern("rec");
    let label_id = syms.intern("label_id");
    let lo = syms.intern("lo");
    let hi = syms.intern("hi");
    let mid = syms.intern("mid");
    let k = syms.intern("k");
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(PrimOp::Add, CoreExpr::Var(lo), CoreExpr::Var(hi)),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var(rec),
        prim2(PrimOp::Mul, CoreExpr::Var(mid), CoreExpr::IntLit(2)),
    );
    let found_val = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var(rec),
        prim2(
            PrimOp::Add,
            prim2(PrimOp::Mul, CoreExpr::Var(mid), CoreExpr::IntLit(2)),
            CoreExpr::IntLit(1),
        ),
    );
    let search_branch = CoreExpr::If {
        cond: Box::new(prim2(PrimOp::Eq, CoreExpr::Var(k), CoreExpr::Var(label_id))),
        then_br: Box::new(found_val),
        else_br: Box::new(CoreExpr::If {
            cond: Box::new(prim2(PrimOp::Lt, CoreExpr::Var(k), CoreExpr::Var(label_id))),
            then_br: Box::new(CoreExpr::App {
                func: bsearch,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::Var(label_id),
                    prim2(PrimOp::Add, CoreExpr::Var(mid), CoreExpr::IntLit(1)),
                    CoreExpr::Var(hi),
                ],
                is_tail: true,
            }),
            else_br: Box::new(CoreExpr::App {
                func: bsearch,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::Var(label_id),
                    CoreExpr::Var(lo),
                    CoreExpr::Var(mid),
                ],
                is_tail: true,
            }),
        }),
    };
    let body = CoreExpr::If {
        cond: Box::new(prim2(PrimOp::Ge, CoreExpr::Var(lo), CoreExpr::Var(hi))),
        then_br: Box::new(CoreExpr::Throw(Box::new(CoreExpr::StrLit(
            "missing record field".to_owned(),
        )))),
        else_br: Box::new(CoreExpr::Let {
            name: mid,
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: k,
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

pub(super) fn make_record_lower_bound_fn(syms: &mut SymTable) -> CoreFunc {
    let lower_bound = syms.intern("__mimoid_record_lower_bound");
    let rec = syms.intern("rec");
    let label_id = syms.intern("label_id");
    let lo = syms.intern("lo");
    let hi = syms.intern("hi");
    let mid = syms.intern("mid");
    let k = syms.intern("k");
    let mid_expr = prim2(
        PrimOp::AShr,
        prim2(PrimOp::Add, CoreExpr::Var(lo), CoreExpr::Var(hi)),
        CoreExpr::IntLit(1),
    );
    let k_expr = prim2(
        PrimOp::ArrayGet,
        CoreExpr::Var(rec),
        prim2(PrimOp::Mul, CoreExpr::Var(mid), CoreExpr::IntLit(2)),
    );
    let body = CoreExpr::If {
        cond: Box::new(prim2(PrimOp::Ge, CoreExpr::Var(lo), CoreExpr::Var(hi))),
        then_br: Box::new(CoreExpr::Var(lo)),
        else_br: Box::new(CoreExpr::Let {
            name: mid,
            value: Box::new(mid_expr),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::Let {
                name: k,
                value: Box::new(k_expr),
                purity: Purity::TotalPure,
                body: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(PrimOp::Lt, CoreExpr::Var(k), CoreExpr::Var(label_id))),
                    then_br: Box::new(CoreExpr::App {
                        func: lower_bound,
                        args: vec![
                            CoreExpr::Var(rec),
                            CoreExpr::Var(label_id),
                            prim2(PrimOp::Add, CoreExpr::Var(mid), CoreExpr::IntLit(1)),
                            CoreExpr::Var(hi),
                        ],
                        is_tail: true,
                    }),
                    else_br: Box::new(CoreExpr::App {
                        func: lower_bound,
                        args: vec![
                            CoreExpr::Var(rec),
                            CoreExpr::Var(label_id),
                            CoreExpr::Var(lo),
                            CoreExpr::Var(mid),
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

pub(super) fn make_record_copy_fn(syms: &mut SymTable) -> CoreFunc {
    let copy_fn = syms.intern("__mimoid_record_copy");
    let src = syms.intern("src");
    let src_off = syms.intern("src_off");
    let dst = syms.intern("dst");
    let dst_off = syms.intern("dst_off");
    let count = syms.intern("count");
    let wild = syms.intern("_");
    let body = CoreExpr::If {
        cond: Box::new(prim2(PrimOp::Le, CoreExpr::Var(count), CoreExpr::IntLit(0))),
        then_br: Box::new(CoreExpr::UnitLit),
        else_br: Box::new(CoreExpr::Let {
            name: wild,
            value: Box::new(prim3(
                PrimOp::ArraySet,
                CoreExpr::Var(dst),
                CoreExpr::Var(dst_off),
                prim2(PrimOp::ArrayGet, CoreExpr::Var(src), CoreExpr::Var(src_off)),
            )),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::App {
                func: copy_fn,
                args: vec![
                    CoreExpr::Var(src),
                    prim2(PrimOp::Add, CoreExpr::Var(src_off), CoreExpr::IntLit(1)),
                    CoreExpr::Var(dst),
                    prim2(PrimOp::Add, CoreExpr::Var(dst_off), CoreExpr::IntLit(1)),
                    prim2(PrimOp::Sub, CoreExpr::Var(count), CoreExpr::IntLit(1)),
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

pub(super) fn make_record_set_fn(syms: &mut SymTable) -> CoreFunc {
    let copy_fn = syms.intern("__mimoid_record_copy");
    let lower_bound = syms.intern("__mimoid_record_lower_bound");
    let rec = syms.intern("rec");
    let label_id = syms.intern("label_id");
    let val = syms.intern("val");
    let n = syms.intern("n");
    let pos = syms.intern("pos");
    let dst = syms.intern("dst");
    let wild = syms.intern("_");

    let pos2 = prim2(PrimOp::Mul, CoreExpr::Var(pos), CoreExpr::IntLit(2));
    let n2 = prim2(PrimOp::Mul, CoreExpr::Var(n), CoreExpr::IntLit(2));
    let n1_2 = prim2(
        PrimOp::Mul,
        prim2(PrimOp::Add, CoreExpr::Var(n), CoreExpr::IntLit(1)),
        CoreExpr::IntLit(2),
    );

    let update_branch = CoreExpr::Let {
        name: dst,
        value: Box::new(prim2(PrimOp::ArrayNew, n2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: wild,
            value: Box::new(CoreExpr::App {
                func: copy_fn,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var(dst),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: wild,
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var(dst),
                    prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                    CoreExpr::Var(val),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Var(dst)),
            }),
        }),
    };

    let insert_mid_branch = CoreExpr::Let {
        name: dst,
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2.clone(), CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: wild,
            value: Box::new(CoreExpr::App {
                func: copy_fn,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var(dst),
                    CoreExpr::IntLit(0),
                    pos2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: wild,
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var(dst),
                    pos2.clone(),
                    CoreExpr::Var(label_id),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: wild,
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var(dst),
                        prim2(PrimOp::Add, pos2.clone(), CoreExpr::IntLit(1)),
                        CoreExpr::Var(val),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Let {
                        name: wild,
                        value: Box::new(CoreExpr::App {
                            func: copy_fn,
                            args: vec![
                                CoreExpr::Var(rec),
                                pos2.clone(),
                                CoreExpr::Var(dst),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(PrimOp::Add, CoreExpr::Var(pos), CoreExpr::IntLit(1)),
                                    CoreExpr::IntLit(2),
                                ),
                                prim2(
                                    PrimOp::Mul,
                                    prim2(PrimOp::Sub, CoreExpr::Var(n), CoreExpr::Var(pos)),
                                    CoreExpr::IntLit(2),
                                ),
                            ],
                            is_tail: false,
                        }),
                        purity: Purity::MutOrHostEffect,
                        body: Box::new(CoreExpr::Var(dst)),
                    }),
                }),
            }),
        }),
    };

    let insert_end_branch = CoreExpr::Let {
        name: dst,
        value: Box::new(prim2(PrimOp::ArrayNew, n1_2, CoreExpr::UnitLit)),
        purity: Purity::MutOrHostEffect,
        body: Box::new(CoreExpr::Let {
            name: wild,
            value: Box::new(CoreExpr::App {
                func: copy_fn,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var(dst),
                    CoreExpr::IntLit(0),
                    n2.clone(),
                ],
                is_tail: false,
            }),
            purity: Purity::MutOrHostEffect,
            body: Box::new(CoreExpr::Let {
                name: wild,
                value: Box::new(prim3(
                    PrimOp::ArraySet,
                    CoreExpr::Var(dst),
                    n2.clone(),
                    CoreExpr::Var(label_id),
                )),
                purity: Purity::MutOrHostEffect,
                body: Box::new(CoreExpr::Let {
                    name: wild,
                    value: Box::new(prim3(
                        PrimOp::ArraySet,
                        CoreExpr::Var(dst),
                        prim2(PrimOp::Add, n2, CoreExpr::IntLit(1)),
                        CoreExpr::Var(val),
                    )),
                    purity: Purity::MutOrHostEffect,
                    body: Box::new(CoreExpr::Var(dst)),
                }),
            }),
        }),
    };

    let body = CoreExpr::Let {
        name: n,
        value: Box::new(prim2(
            PrimOp::AShr,
            CoreExpr::Prim {
                op: PrimOp::ArrayLen,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(rec)],
            },
            CoreExpr::IntLit(1),
        )),
        purity: Purity::TotalPure,
        body: Box::new(CoreExpr::Let {
            name: pos,
            value: Box::new(CoreExpr::App {
                func: lower_bound,
                args: vec![
                    CoreExpr::Var(rec),
                    CoreExpr::Var(label_id),
                    CoreExpr::IntLit(0),
                    CoreExpr::Var(n),
                ],
                is_tail: false,
            }),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::If {
                cond: Box::new(prim2(PrimOp::Lt, CoreExpr::Var(pos), CoreExpr::Var(n))),
                then_br: Box::new(CoreExpr::If {
                    cond: Box::new(prim2(
                        PrimOp::Eq,
                        prim2(PrimOp::ArrayGet, CoreExpr::Var(rec), pos2),
                        CoreExpr::Var(label_id),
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
