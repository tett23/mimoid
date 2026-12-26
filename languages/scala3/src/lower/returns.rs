//! `return` (ADR 0310).

use super::{Binding, LowerCtx, TAG_NONE, TAG_SOME, TypedExpr};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp};
use mimoid_lang_common::early_return::{early_return, eliminate, has_return};
use mimoid_lang_common::ir::{
    bool_lit, case_expr, ctor_hash, if_else, let_in, make_con, prim, str_lit, throw_expr,
    try_catch, unit, var, while_loop,
};
use mimoid_lang_common::peghs::CstNode;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The value that a `return` in a closure throws: the call of the `def`, and the result.
const LEAVE: &str = "scala__runtime__NonLocalReturnControl";

/// Where a `return` is in its `def`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Where a jump can leave the function.
    Body,
    /// In the body of a `while`, or in a `try` or a `catch`, which only end with a value.
    Inside,
    /// In the condition of a `while`.
    Condition,
    Closure,
    Finally,
}

/// The `def` that a `return` leaves.
#[derive(Clone)]
pub(super) struct Returns {
    /// The variable whose value is different for each call.
    call: String,
    /// The variable with the `Ref` that holds the result once a `return` ran in a `while` or a
    /// `try`.
    result: String,
    /// Whether the variables above are used.
    uses: Rc<(Cell<bool>, Cell<bool>)>,
    place: Place,
}

fn contains_return(node: &CstNode) -> bool {
    node.kind == "Expr1" && node.has_token("return") || node.children.iter().any(contains_return)
}

fn alternative(tag: u32, name: &str, bindings: Vec<String>, body: FrontendExpr) -> FrontendAlt {
    FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings,
        body,
    }
}

impl LowerCtx {
    /// The body of a `def`, which its `return`s leave.
    pub(super) fn lower_def_body(
        &mut self,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let outer = self.use_types(env);
        let value = self.lower_def_value(body, env, scope);
        self.types = outer;
        value
    }

    fn lower_def_value(
        &mut self,
        body: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if !contains_return(body) {
            let outer = self.returns.take();
            let value = self.lower_body(body, env, scope);
            self.returns = outer;
            return Ok(value?.expr);
        }
        let returns = Returns {
            call: self.fresh.fresh("_call"),
            result: self.fresh.fresh("_result"),
            uses: Rc::default(),
            place: Place::Body,
        };
        let mut inner = scope.clone();
        inner.insert(returns.call.clone());
        let outer = self.returns.replace(returns.clone());
        let value = self.lower_body(body, env, &inner);
        self.returns = outer;
        let mut expr = eliminate(value?.expr, &mut self.fresh)?;
        if returns.uses.0.get() {
            expr = self.catch_leave(&returns.call, expr);
        }
        if returns.uses.1.get() {
            let none = make_con(TAG_NONE, "None", Vec::new());
            expr = let_in(returns.result, prim(PrimOp::RefNew, vec![none]), expr);
        }
        Ok(expr)
    }

    /// `body`, or the result of a `return` in a closure of this call.
    fn catch_leave(&mut self, call: &str, body: FrontendExpr) -> FrontendExpr {
        let [ex, from, value] = ["_ex", "_from", "_v"].map(|n| self.fresh.fresh(n));
        let ours = prim(PrimOp::Eq, vec![var(&from), var(call)]);
        let result = if_else(ours, var(&value), throw_expr(var(&ex)));
        let tag = self.leave_tag();
        let handler = case_expr(
            var(&ex),
            vec![alternative(tag, LEAVE, vec![from, value], result)],
            Some(throw_expr(var(&ex))),
        );
        let mark = prim(PrimOp::RefNew, vec![unit()]); // default: only the `Ref` itself is used
        let_in(call, mark, try_catch(body, ex, handler))
    }

    fn leave_tag(&mut self) -> u32 {
        let tag = ctor_hash(LEAVE);
        self.ctors.register_fixed(LEAVE, tag, 2);
        tag
    }

    /// The text of a `return` whose `def` has ended.
    pub(super) fn uncaught_leave(&mut self) -> FrontendAlt {
        let tag = self.leave_tag();
        let fields = ["_from", "_v"].map(|n| self.fresh.fresh(n)).to_vec();
        alternative(
            tag,
            LEAVE,
            fields,
            str_lit("scala.runtime.NonLocalReturnControl"),
        )
    }

    /// Lower with `f` a part of the `def` from which a `return` cannot jump as before.
    pub(super) fn inside<T>(&mut self, place: Place, f: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.returns.clone();
        if let Some(returns) = &mut self.returns
            && !matches!(returns.place, Place::Closure | Place::Finally)
        {
            returns.place = place;
        }
        let value = f(self);
        self.returns = outer;
        value
    }

    /// `return value` at `node`.
    pub(super) fn lower_return(
        &mut self,
        node: &CstNode,
        value: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        let Some(returns) = self.returns.clone().filter(|r| r.place != Place::Finally) else {
            let at = &node.span.start;
            return Err(format!(
                "{}:{}: unsupported return in this position",
                at.line, at.column
            ));
        };
        let ended = match returns.place {
            Place::Body => return Ok(early_return(node, value)),
            Place::Closure | Place::Finally => {
                returns.uses.0.set(true);
                let tag = self.leave_tag();
                let leave = make_con(tag, LEAVE, vec![var(&returns.call), value]);
                return Ok(throw_expr(leave));
            }
            Place::Inside => unit(), // default: nothing reads the value of the part
            Place::Condition => bool_lit(false), // default: the loop ends
        };
        returns.uses.1.set(true);
        let some = make_con(TAG_SOME, "Some", vec![value]);
        let set = prim(PrimOp::RefSet, vec![var(&returns.result), some]);
        Ok(early_return(
            node,
            let_in(self.fresh.fresh("_set"), set, ended),
        ))
    }

    /// `rest`, unless a `return` ran in the part of the `def` before it.
    fn unless_returned(
        &mut self,
        returned: impl FnOnce(&mut Self, FrontendExpr) -> Result<FrontendExpr, String>,
        rest: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        let Some(returns) = self.returns.clone() else {
            return Ok(rest);
        };
        let v = self.fresh.fresh("_v");
        let result = returned(self, var(&v))?;
        Ok(case_expr(
            prim(PrimOp::RefGet, vec![var(&returns.result)]),
            vec![
                alternative(TAG_SOME, "Some", vec![v], result),
                alternative(TAG_NONE, "None", Vec::new(), rest),
            ],
            None,
        ))
    }

    /// `while (cond) body` at `node`, whose parts were lowered inside their places.
    pub(super) fn leave_loop(
        &mut self,
        node: &CstNode,
        cond: FrontendExpr,
        body: FrontendExpr,
    ) -> Result<FrontendExpr, String> {
        if !has_return(&cond) && !has_return(&body) {
            return Ok(while_loop(cond, body));
        }
        let cond = eliminate(cond, &mut self.fresh)?;
        // default: the loop ends
        let cond = self.unless_returned(|_, _| Ok(bool_lit(false)), cond)?;
        let body = let_in(self.fresh.fresh("_seq"), body, unit()); // default: the value of a loop
        let body = eliminate(body, &mut self.fresh)?;
        let rest = self.unless_returned(|ctx, v| ctx.lower_return(node, v), unit())?; // default: the value of a loop
        Ok(let_in(
            self.fresh.fresh("_loop"),
            while_loop(cond, body),
            rest,
        ))
    }

    /// The body of a `try` and its handler at `node` after their `return`s, and whether one has
    /// any.
    pub(super) fn leave_try(
        &mut self,
        body: &mut FrontendExpr,
        handler: Option<&mut FrontendExpr>,
    ) -> Result<bool, String> {
        let marks = has_return(body) || handler.as_deref().is_some_and(has_return);
        let Some(returns) = self.returns.clone().filter(|_| marks) else {
            return Ok(false);
        };
        let take = |e: &mut FrontendExpr| std::mem::replace(e, FrontendExpr::UnitLit);
        *body = eliminate(take(body), &mut self.fresh)?;
        if let Some(handler) = handler {
            // The exception of a `finally` cancels the `return` before it.
            let none = make_con(TAG_NONE, "None", Vec::new());
            let reset = prim(PrimOp::RefSet, vec![var(&returns.result), none]);
            let rest = eliminate(take(handler), &mut self.fresh)?;
            *handler = let_in(self.fresh.fresh("_set"), reset, rest);
        }
        Ok(true)
    }

    /// The value of a `try` at `node` in which a `return` can have run.
    pub(super) fn after_try(
        &mut self,
        node: &CstNode,
        value: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let v = self.fresh.fresh("_tried");
        let rest = self.unless_returned(|ctx, r| ctx.lower_return(node, r), var(&v))?;
        Ok(TypedExpr {
            expr: let_in(v, value.expr, rest),
            ..value
        })
    }
}
