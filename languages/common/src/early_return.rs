//! `return e` in the middle of a function (ADR 0310).
//!
//! A frontend lowers `return e` to a mark ([`early_return`]) and passes the finished body of each
//! function to [`eliminate`], which leaves no mark: what follows a mark is skipped with `Join`
//! and `Jump`.

use crate::ir::{Fresh, join_expr, jump_expr, let_in, str_lit, var};
use crate::peghs::CstNode;
use mimoid::frontend_ir::FrontendExpr;

const MARK: &str = "__early_return";

/// `return value`, written at `node`.
#[must_use]
pub fn early_return(node: &CstNode, value: FrontendExpr) -> FrontendExpr {
    mark_at(
        format!("{}:{}", node.span.start.line, node.span.start.column),
        value,
    )
}

fn mark_at(at: String, value: FrontendExpr) -> FrontendExpr {
    FrontendExpr::BuiltinCall {
        name: MARK.to_owned(),
        args: vec![value, str_lit(at)],
    }
}

/// The error for a `return` in `expr`, the whole of which is not the body of a function.
#[must_use]
pub fn misplaced_return(expr: &FrontendExpr) -> Option<String> {
    match expr {
        FrontendExpr::BuiltinCall { name, args } if name == MARK => {
            let Some(FrontendExpr::StrLit(at)) = args.get(1) else {
                unreachable!("a mark has a position");
            };
            Some(format!("{at}: unsupported return in this position"))
        }
        _ => children(expr).into_iter().find_map(misplaced_return),
    }
}

/// Whether `expr` has a mark that [`eliminate`] removes.
#[must_use]
pub fn has_return(expr: &FrontendExpr) -> bool {
    matches!(expr, FrontendExpr::BuiltinCall { name, .. } if name == MARK)
        || children(expr).into_iter().any(has_return)
}

/// Remove the marks of the body of a function. A body without one is returned as it is.
///
/// # Errors
/// A `return` that is not at a place that a jump can leave, such as the body of a loop.
pub fn eliminate(mut body: FrontendExpr, fresh: &mut Fresh) -> Result<FrontendExpr, String> {
    leave(&mut body, &Next::Result, fresh)?;
    Ok(body)
}

/// What happens to the value of an expression.
enum Next {
    /// It is the result of the function.
    Result,
    /// It is the argument of a jump to the join point.
    Join(String),
}

/// Rewrite `expr`, whose value goes to `next`, so that the value of a mark is the result of the
/// function.
fn leave(expr: &mut FrontendExpr, next: &Next, fresh: &mut Fresh) -> Result<(), String> {
    use FrontendExpr as E;
    if !has_return(expr) {
        // A jump in `expr` may go to a join point around it, which passes its own value on.
        match next {
            Next::Result => return Ok(()),
            Next::Join(join) if !ends_in_jump(expr) => {
                *expr = jump_expr(join, vec![take(expr)]);
                return Ok(());
            }
            Next::Join(_) => {}
        }
    }
    match expr {
        E::BuiltinCall { name, args } if name == MARK => {
            let mut value = take(&mut args[0]);
            leave(&mut value, &Next::Result, fresh)?;
            *expr = value;
            Ok(())
        }
        E::Let {
            name, value, body, ..
        } if has_return(value) => {
            let join = fresh.fresh("_after");
            leave(value, &Next::Join(join.clone()), fresh)?;
            let cont = take(value);
            // Otherwise every path of the value returns.
            *expr = if jumps_to(&cont, &join) {
                leave(body, next, fresh)?;
                join_expr(join, vec![std::mem::take(name)], take(body), cont)
            } else {
                cont
            };
            Ok(())
        }
        E::Let { body, .. } => leave(body, next, fresh),
        E::LetThunk { value, body, .. } if !has_return(value) => leave(body, next, fresh),
        E::LetRec { bindings, body } if !bindings.iter().any(|b| has_return(&b.value)) => {
            leave(body, next, fresh)
        }
        E::Join { body, cont, .. } => {
            leave(body, next, fresh)?;
            leave(cont, next, fresh)
        }
        E::If { cond, .. } if has_return(cond) => {
            let v = fresh.fresh("_cond");
            let value = std::mem::replace(&mut **cond, var(&v));
            *expr = let_in(v, value, take(expr));
            leave(expr, next, fresh)
        }
        E::If {
            then_br, else_br, ..
        } => {
            leave(then_br, next, fresh)?;
            leave(else_br, next, fresh)
        }
        E::Case { scrutinee, .. } if has_return(scrutinee) => {
            let v = fresh.fresh("_scrut");
            let value = std::mem::replace(&mut **scrutinee, var(&v));
            *expr = let_in(v, value, take(expr));
            leave(expr, next, fresh)
        }
        E::Case { alts, default, .. } => {
            for body in alts
                .iter_mut()
                .map(|a| &mut a.body)
                .chain(default.as_deref_mut())
            {
                leave(body, next, fresh)?;
            }
            Ok(())
        }
        _ => {
            let lets = name_operands(expr, has_return, fresh);
            if let Some(error) = misplaced_return(expr) {
                return Err(error);
            }
            if lets.is_empty() {
                return Ok(());
            }
            let call = take(expr);
            *expr = lets
                .into_iter()
                .rev()
                .fold(call, |e, (v, a)| let_in(v, a, e));
            leave(expr, next, fresh)
        }
    }
}

/// Put variables in place of the operands of a call up to the last one for which `found` holds,
/// and return the variables with the operands, in the order in which they are computed.
pub fn name_operands(
    expr: &mut FrontendExpr,
    found: impl Fn(&FrontendExpr) -> bool,
    fresh: &mut Fresh,
) -> Vec<(String, FrontendExpr)> {
    use FrontendExpr as E;
    let mut lets = Vec::new();
    if let Some(mut args) = operands(expr) {
        let bound = args.iter().rposition(|a| found(a)).map_or(0, |i| i + 1);
        for arg in args.drain(..bound) {
            if !matches!(
                arg,
                E::Var(_) | E::IntLit(_) | E::BoolLit(_) | E::StrLit(_) | E::UnitLit
            ) {
                let v = fresh.fresh("_arg");
                lets.push((v.clone(), std::mem::replace(arg, var(v))));
            }
        }
    }
    lets
}

fn take(expr: &mut FrontendExpr) -> FrontendExpr {
    std::mem::replace(expr, FrontendExpr::UnitLit)
}

/// The operands of a call, in the order in which they are computed.
fn operands(expr: &mut FrontendExpr) -> Option<Vec<&mut FrontendExpr>> {
    use FrontendExpr as E;
    Some(match expr {
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::MakeCon { fields: args, .. }
        | E::App { args, .. }
        | E::BuiltinCall { args, .. }
        | E::Closure { captures: args, .. }
        | E::HostCall { args, .. } => args.iter_mut().collect(),
        E::Perform {
            args, effect_key, ..
        } => {
            let mut result: Vec<_> = args.iter_mut().collect();
            if let Some(key) = effect_key {
                for arg in &mut key.args {
                    effect_arg_children_mut(arg, &mut result);
                }
            }
            result
        }
        E::CallClosure { closure, args, .. } => {
            std::iter::once(&mut **closure).chain(args).collect()
        }
        E::Force(e) | E::Resume(e) | E::Throw(e) => vec![e],
        E::RecordMake { fields } => fields.iter_mut().map(|(_, e)| e).collect(),
        E::RecordGet { record, .. } => vec![record],
        E::RecordSet { record, value, .. } => vec![record, value],
        _ => return None,
    })
}

/// Whether the value of `expr` may be the argument of a jump.
fn ends_in_jump(expr: &FrontendExpr) -> bool {
    use FrontendExpr as E;
    match expr {
        E::Jump { .. } => true,
        E::Let { body, .. } | E::LetThunk { body, .. } | E::LetRec { body, .. } => {
            ends_in_jump(body)
        }
        E::Join { body, cont, .. } => ends_in_jump(body) || ends_in_jump(cont),
        E::If {
            then_br, else_br, ..
        } => ends_in_jump(then_br) || ends_in_jump(else_br),
        E::Case { alts, default, .. } => {
            alts.iter().any(|a| ends_in_jump(&a.body))
                || default.as_deref().is_some_and(ends_in_jump)
        }
        _ => false,
    }
}

/// Whether `expr` jumps to `join`.
#[must_use]
pub fn jumps_to(expr: &FrontendExpr, join: &str) -> bool {
    matches!(expr, FrontendExpr::Jump { name, .. } if name == join)
        || children(expr).into_iter().any(|e| jumps_to(e, join))
}

fn effect_arg_children<'a>(
    arg: &'a mimoid::frontend_ir::EffectKeyArgExpr<FrontendExpr>,
    out: &mut Vec<&'a FrontendExpr>,
) {
    use mimoid::frontend_ir::EffectKeyArgExpr;
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                effect_arg_children(child, out);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            out.push(value)
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

fn effect_arg_children_mut<'a>(
    arg: &'a mut mimoid::frontend_ir::EffectKeyArgExpr<FrontendExpr>,
    out: &mut Vec<&'a mut FrontendExpr>,
) {
    use mimoid::frontend_ir::EffectKeyArgExpr;
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                effect_arg_children_mut(child, out);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            out.push(value)
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

/// The direct parts of `expr`.
#[must_use]
pub fn children(expr: &FrontendExpr) -> Vec<&FrontendExpr> {
    use FrontendExpr as E;
    match expr {
        E::Var(_)
        | E::IntLit(_)
        | E::BoolLit(_)
        | E::StrLit(_)
        | E::HostOpaqueLit { .. }
        | E::BigIntLit { .. }
        | E::FloatLit(_)
        | E::UnitLit
        | E::Erased => Vec::new(),
        E::MakeEffectWitness { arg } => {
            let mut result = Vec::new();
            effect_arg_children(arg, &mut result);
            result
        }
        E::Let { value, body, .. } | E::LetThunk { value, body, .. } => vec![value, body],
        E::LetRec { bindings, body } => bindings
            .iter()
            .map(|b| &*b.value)
            .chain(std::iter::once(&**body))
            .collect(),
        E::Force(e) | E::Resume(e) | E::Throw(e) | E::Assume { body: e, .. } => vec![e],
        E::Join { body, cont, .. } => vec![body, cont],
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::MakeCon { fields: args, .. }
        | E::App { args, .. }
        | E::BuiltinCall { args, .. }
        | E::Closure { captures: args, .. }
        | E::HostCall { args, .. } => args.iter().collect(),
        E::Perform {
            args, effect_key, ..
        } => {
            let mut result: Vec<_> = args.iter().collect();
            if let Some(key) = effect_key {
                for arg in &key.args {
                    effect_arg_children(arg, &mut result);
                }
            }
            result
        }
        E::CallClosure { closure, args, .. } => std::iter::once(&**closure).chain(args).collect(),
        E::If {
            cond,
            then_br,
            else_br,
        } => vec![cond, then_br, else_br],
        E::Case {
            scrutinee,
            alts,
            default,
        } => std::iter::once(&**scrutinee)
            .chain(alts.iter().map(|a| &a.body))
            .chain(default.as_deref())
            .collect(),
        E::While { cond, body } => vec![cond, body],
        E::TryCatch { body, handler, .. } => vec![body, handler],
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut result = vec![&**body];
            for handler in handlers {
                if let Some(mimoid::frontend_ir::EffectKeyMatchExpr::Exact(key)) =
                    &handler.effect_match
                {
                    for arg in &key.args {
                        effect_arg_children(arg, &mut result);
                    }
                }
                result.push(&handler.body);
            }
            if let Some((_, expr)) = ret {
                result.push(expr);
            }
            result
        }
        E::RecordMake { fields } => fields.iter().map(|(_, e)| e).collect(),
        E::RecordGet { record, .. } => vec![record],
        E::RecordSet { record, value, .. } => vec![record, value],
    }
}

/// [`children`], to rewrite them.
#[must_use]
pub fn children_mut(expr: &mut FrontendExpr) -> Vec<&mut FrontendExpr> {
    use FrontendExpr as E;
    match expr {
        E::MakeEffectWitness { arg } => {
            let mut result = Vec::new();
            effect_arg_children_mut(arg, &mut result);
            result
        }
        E::Var(_)
        | E::IntLit(_)
        | E::BoolLit(_)
        | E::StrLit(_)
        | E::HostOpaqueLit { .. }
        | E::BigIntLit { .. }
        | E::FloatLit(_)
        | E::UnitLit
        | E::Erased => Vec::new(),
        E::Let { value, body, .. } | E::LetThunk { value, body, .. } => vec![value, body],
        E::LetRec { bindings, body } => bindings
            .iter_mut()
            .map(|b| &mut *b.value)
            .chain(std::iter::once(&mut **body))
            .collect(),
        E::Force(e) | E::Resume(e) | E::Throw(e) | E::Assume { body: e, .. } => vec![e],
        E::Join { body, cont, .. } => vec![body, cont],
        E::Jump { args, .. }
        | E::Prim { args, .. }
        | E::MakeCon { fields: args, .. }
        | E::App { args, .. }
        | E::BuiltinCall { args, .. }
        | E::Closure { captures: args, .. }
        | E::HostCall { args, .. }
        | E::Perform { args, .. } => args.iter_mut().collect(),
        E::CallClosure { closure, args, .. } => {
            std::iter::once(&mut **closure).chain(args).collect()
        }
        E::If {
            cond,
            then_br,
            else_br,
        } => vec![cond, then_br, else_br],
        E::Case {
            scrutinee,
            alts,
            default,
        } => std::iter::once(&mut **scrutinee)
            .chain(alts.iter_mut().map(|a| &mut a.body))
            .chain(default.as_deref_mut())
            .collect(),
        E::While { cond, body } => vec![cond, body],
        E::TryCatch { body, handler, .. } => vec![body, handler],
        E::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut result = vec![&mut **body];
            for handler in handlers {
                if let Some(mimoid::frontend_ir::EffectKeyMatchExpr::Exact(key)) =
                    &mut handler.effect_match
                {
                    for arg in &mut key.args {
                        effect_arg_children_mut(arg, &mut result);
                    }
                }
                result.push(&mut handler.body);
            }
            if let Some((_, expr)) = ret {
                result.push(expr);
            }
            result
        }
        E::RecordMake { fields } => fields.iter_mut().map(|(_, e)| e).collect(),
        E::RecordGet { record, .. } => vec![record],
        E::RecordSet { record, value, .. } => vec![record, value],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::assert_e2e_without_and_with_optimization;
    use crate::ir::{
        CtorRegistry, app, case_expr, if_else, int, make_con, make_mimoid_entry, make_module, prim,
        rt_putstr, simple_fn, unit, while_loop,
    };
    use mimoid::frontend_ir::{FrontendAlt, PrimOp};

    fn ret(e: FrontendExpr) -> FrontendExpr {
        mark_at("3:5".to_owned(), e)
    }

    /// Print `text`, then give `e`.
    fn say(text: &str, e: FrontendExpr) -> FrontendExpr {
        let_in(format!("_said_{text}"), rt_putstr(str_lit(text)), e)
    }

    fn positive() -> FrontendExpr {
        prim(PrimOp::Gt, vec![var("x"), int(0)])
    }

    /// `f(1)` returns early and `f(0)` does not.
    fn assert_runs(body: FrontendExpr, expected: &str) {
        let mut fresh = Fresh::with_prefix("t");
        let body = eliminate(body, &mut fresh).expect("eliminate");
        assert!(!has_return(&body), "{body:?}");
        let show = |n| rt_putstr(prim(PrimOp::IntToStr, vec![app("f", vec![int(n)])]));
        let entry = let_in(
            "_1",
            show(1),
            let_in("_2", rt_putstr(str_lit("|")), show(0)),
        );
        let funcs = vec![
            simple_fn("f", false, vec!["x".to_owned()], body),
            simple_fn("run", false, Vec::new(), entry),
            make_mimoid_entry("run"),
        ];
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nothing", 102, 0);
        ctors.register_fixed("Just", 103, 1);
        assert_e2e_without_and_with_optimization(&[make_module("test", ctors, funcs)], expected);
    }

    #[test]
    fn adr0310_i1_a_let_is_skipped() {
        let v = if_else(positive(), say("a", ret(int(5))), int(2));
        let body = let_in("v", v, say("b", prim(PrimOp::Add, vec![var("v"), int(1)])));
        assert_runs(body, "a5|b3");
    }

    #[test]
    fn adr0310_i1_a_condition_and_its_branches_are_left() {
        let cond = if_else(positive(), ret(int(7)), positive());
        assert_runs(if_else(cond, int(1), ret(int(2))), "7|2");
    }

    #[test]
    fn adr0310_i1_a_case_and_the_joins_of_its_patterns_are_left() {
        let con = if_else(
            positive(),
            make_con(103, "Just", vec![int(9)]),
            make_con(102, "Nothing", Vec::new()),
        );
        let case = case_expr(
            con,
            vec![FrontendAlt {
                tag: 103,
                ctor_name: "Just".to_owned(),
                bindings: vec!["n".to_owned()],
                body: ret(var("n")),
            }],
            Some(jump_expr("fail", Vec::new())),
        );
        let matched = join_expr("fail", Vec::new(), int(4), case);
        let body = let_in("v", matched, prim(PrimOp::Mul, vec![var("v"), int(10)]));
        assert_runs(body, "9|40");
    }

    #[test]
    fn adr0310_i2_the_operands_before_a_return_run_once_in_order() {
        let body = prim(
            PrimOp::Sub,
            vec![
                say("a", int(10)),
                prim(
                    PrimOp::Add,
                    vec![
                        say("b", if_else(positive(), ret(int(1)), int(2))),
                        say("c", int(3)),
                    ],
                ),
            ],
        );
        assert_runs(body, "ab1|abc5");
    }

    #[test]
    fn adr0310_i5_a_return_in_a_loop_is_an_error() {
        let body = let_in("_l", while_loop(positive(), ret(unit())), int(1));
        assert_eq!(
            eliminate(body, &mut Fresh::with_prefix("t")),
            Err("3:5: unsupported return in this position".to_owned())
        );
    }

    #[test]
    fn adr0310_i6_a_body_without_a_return_is_unchanged() {
        let body = let_in(
            "v",
            if_else(positive(), int(1), int(2)),
            join_expr("j", Vec::new(), int(0), jump_expr("j", Vec::new())),
        );
        assert_eq!(
            eliminate(body.clone(), &mut Fresh::with_prefix("t")),
            Ok(body)
        );
    }
}
