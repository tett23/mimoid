//! Computation expressions: `builder { ... }` is calls of the members of the builder (F#
//! specification, 6.3.10). A list or an array with items like `for` is a computation expression
//! with a builder of lists, whose members compute the items at once.

use super::iterate::{Range, range_of};
use super::{
    Binding, LowerCtx, Pat, TypedExpr, error_at, incomplete_match, is_array_form, is_list_form,
    only_child_rule, tuple_ctor_for_len, unsupported_expression, with_caught,
};
use crate::typeck::{core_of, is_plain, yields};
use mimoid::frontend_ir::FrontendExpr;
use mimoid_lang_common::ir::{app, if_else, let_in, make_con, throw_expr, unit, var};
use mimoid_lang_common::names::{ModulePath, qualified_symbol};
use mimoid_lang_common::peghs::{CstNode, Pos};
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// The builder of a computation expression.
#[derive(Clone)]
pub(super) struct Builder {
    /// The variable that holds the value of the builder.
    var: String,
    type_name: Option<String>,
    /// The start of the computation expression.
    at: Pos,
    /// Whether an expression among the items that is not of the type `unit` is an item of the
    /// result: the builder can yield, and no item has `yield`.
    is_implicit: bool,
    source: Source,
}

/// Where a builder is defined.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The builder of `seq`, whose items are computed when they are read.
    Sequence,
    /// The builder of a list or an array.
    List,
    /// Another builder of the embedded library.
    Library,
    Inputs,
}

/// What a function or a clause does with the variables of its pattern.
#[derive(Clone)]
pub(super) enum Body {
    Block(CstNode),
    /// The items of a computation expression.
    Items(Builder, Vec<CstNode>),
    /// `-> block` in a computation expression.
    Yield(Builder, CstNode),
}

impl Body {
    /// The body `block` of a clause or a branch, which has items in a computation expression.
    pub(super) fn of_block(block: &CstNode, builder: Option<&Builder>) -> Self {
        match builder {
            Some(b) => Self::Items(b.clone(), owned(&block.child_rules("SeqItem"))),
            None => Self::Block(block.clone()),
        }
    }
}

/// Whether the keyword of a binding is `use`.
pub(super) fn is_use(keyword: &CstNode) -> bool {
    keyword.collect_text().trim() == "use"
}

fn owned(items: &[&CstNode]) -> Vec<CstNode> {
    items.iter().map(|&n| n.clone()).collect()
}

impl LowerCtx {
    pub(super) fn lower_body(
        &mut self,
        body: &Body,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        match body {
            Body::Block(block) => Ok(self.lower_block_at(block, env, scope)?.expr),
            Body::Items(b, items) => {
                let items: Vec<&CstNode> = items.iter().collect();
                self.lower_items(b, &items, env, scope)
            }
            Body::Yield(b, block) => {
                let value = self.lower_block_at(block, env, scope)?.expr;
                self.call_member(b, "Yield", vec![value])
            }
        }
    }

    /// `builder { items }`. The computation expression is at `node`.
    pub(super) fn lower_computation(
        &mut self,
        builder: TypedExpr,
        node: &CstNode,
        items: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let info = builder
            .type_name
            .as_deref()
            .and_then(|name| self.lookup_type_info(name))
            .ok_or_else(|| error_at(node, "cannot determine the type of the builder"))?;
        let is_library = |name: &str| {
            let symbol = qualified_symbol(&ModulePath::from_dotted("Builders"), name);
            info.ctor_sym.as_ref() == Some(&symbol)
        };
        let source = if is_library("SeqBuilder") {
            Source::Sequence
        } else if is_library("__ListBuilder") {
            Source::List
        } else if is_library("AsyncBuilder") {
            Source::Library
        } else {
            Source::Inputs
        };
        // The operands of `seq { first .. last }` are computed when the sequence is made.
        if source == Source::Sequence
            && let [item] = items
            && is_plain(item)
            && let core = core_of(item)
            && core.kind == "RangeExpr"
            && core.has_token("..")
        {
            return self.lower_range_expr(core, env, scope);
        }
        let mut b = Builder {
            var: self.fresh.fresh("_ce_b"),
            type_name: builder.type_name,
            at: node.span.start,
            is_implicit: false,
            source,
        };
        b.is_implicit = ["Yield", "Combine", "Delay"]
            .iter()
            .all(|member| self.has_member(&b, member))
            && !items.iter().any(|item| yields(item));
        let mut scope = scope.clone();
        scope.insert(b.var.clone());
        let mut body = self.lower_items(&b, items, env, &scope)?;
        if self.has_member(&b, "Delay") {
            body = self.delay(&b, body, &scope)?;
        }
        if self.has_member(&b, "Run") {
            body = self.call_member(&b, "Run", vec![body])?;
        }
        Ok(TypedExpr::scalar(let_in(b.var, builder.expr, body)))
    }

    /// The function and the number of parameters of a member of the builder.
    fn member_of(&self, b: &Builder, member: &str) -> Option<(String, usize)> {
        let info = self.lookup_type_info(b.type_name.as_deref()?)?;
        let (symbol, params, is_property, is_static) = info.methods.get(member)?;
        (!is_property && !is_static).then(|| (symbol.clone(), *params))
    }

    fn has_member(&self, b: &Builder, member: &str) -> bool {
        self.member_of(b, member).is_some()
    }

    fn call_member(
        &mut self,
        b: &Builder,
        member: &str,
        args: Vec<FrontendExpr>,
    ) -> Result<FrontendExpr, String> {
        let args = match args.len() {
            0 => vec![unit()],
            1 => args,
            // `member b.Bind(x, f)` takes a tuple, and `member b.Bind x f` does not.
            n if self
                .member_of(b, member)
                .is_some_and(|(_, params)| params == 1) =>
            {
                let (tag, name) = tuple_ctor_for_len(n, &mut self.ctors.borrow_mut());
                vec![make_con(tag, name, args)]
            }
            _ => args,
        };
        let (symbol, _) = self
            .member_of(b, member)
            .filter(|(_, params)| *params == args.len())
            .ok_or_else(|| {
                let (line, column) = (b.at.line, b.at.column);
                format!("{line}:{column}: the builder has no member `{member}` for this use")
            })?;
        let args = std::iter::once(var(&b.var)).chain(args).collect();
        Ok(app(symbol, args))
    }

    /// `builder.Delay(fun () -> body)`
    fn delay(
        &mut self,
        b: &Builder,
        body: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let param = self.fresh.fresh("__unit");
        let f = self.lift_closure(vec![param], body, scope);
        self.call_member(b, "Delay", vec![f])
    }

    /// `first` and then the items `rest`.
    fn combine(
        &mut self,
        b: &Builder,
        first: FrontendExpr,
        rest: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if rest.is_empty() {
            return Ok(first);
        }
        let rest = self.lower_items(b, rest, env, scope)?;
        let rest = self.delay(b, rest, scope)?;
        self.call_member(b, "Combine", vec![first, rest])
    }

    /// `fun pattern -> body`. A value that the pattern does not take is an exception, also in
    /// `for`, unlike in a loop outside a computation expression.
    fn lower_function(
        &mut self,
        pattern: &CstNode,
        body: &Body,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let param = self.fresh.fresh("_item");
        let mut inner = scope.clone();
        inner.insert(param.clone());
        let body = match self.lower_pattern(pattern)? {
            Pat::Var(name) => {
                let mut env = env.clone();
                env.insert(name, Binding::val(param.clone(), false, false, false));
                self.lower_body(body, &env, &inner)?
            }
            Pat::Wild => self.lower_body(body, env, &inner)?,
            other => {
                let params = [(param.clone(), other)];
                self.lower_lambda_with_pats(&params, body, incomplete_match(), env, &inner)?
            }
        };
        Ok(self.lift_closure(vec![param], body, scope))
    }

    fn lower_items(
        &mut self,
        b: &Builder,
        items: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let Some((&item, rest)) = items.split_first() else {
            return self.call_member(b, "Zero", Vec::new());
        };
        if let Some(la) = item.child_rule("LetAt") {
            let is_use = la.child_rules("LetKw").iter().any(|k| is_use(k));
            if is_use && !matches!(b.source, Source::Sequence | Source::List) {
                return Err(unsupported_expression(la));
            }
            let rest = match item.child_rule("BlockAt") {
                Some(_) if !rest.is_empty() => return Err(unsupported_expression(item)),
                Some(inner) => owned(&inner.child_rules("SeqItem")),
                None => owned(rest),
            };
            let is_bang = la
                .child_rule("LetKw")
                .is_some_and(|k| k.collect_text().trim() == "let!");
            if is_bang {
                return self.lower_bind(b, la, rest, env, scope);
            }
            let tail = Body::Items(b.clone(), rest);
            if is_use && b.source == Source::Sequence {
                let tail = |ctx: &mut Self, env: &_, scope: &_| {
                    Ok(TypedExpr::scalar(ctx.lower_body(&tail, env, scope)?))
                };
                let e = self.lower_use(la, env, scope, tail, |ctx, body, dispose, scope| {
                    let [body, dispose] = [body, dispose].map(|e| ctx.thunk(e, scope));
                    ctx.call_member(b, "TryFinally", vec![body, dispose])
                })?;
                return Ok(e.expr);
            }
            let e = self.lower_let_at(
                la,
                env,
                scope,
                Box::new(move |ctx, env, scope| {
                    Ok(TypedExpr::scalar(ctx.lower_body(&tail, env, scope)?))
                }),
            )?;
            return Ok(e.expr);
        }
        let block = item.child_rule("BlockAt");
        if item.has_token("do!")
            && let Some(block) = block
        {
            let value = self.lower_block_at(block, env, scope)?.expr;
            let next = if rest.is_empty() && self.has_member(b, "Return") {
                self.call_member(b, "Return", vec![unit()])?
            } else {
                self.lower_items(b, rest, env, scope)?
            };
            let param = self.fresh.fresh("__unit");
            let f = self.lift_closure(vec![param], next, scope);
            return self.call_member(b, "Bind", vec![value, f]);
        }
        if item.has_token("do")
            && let Some(block) = block
        {
            let value = self.lower_block_at(block, env, scope)?.expr;
            return self.after(b, value, rest, env, scope);
        }
        if item.has_token("return") {
            let first = self.call_member(b, "Return", vec![unit()])?;
            return self.combine(b, first, rest, env, scope);
        }
        let e = item
            .child_rule("TypedExpr")
            .ok_or_else(|| unsupported_expression(item))?;
        if let Some(keyword) = item.child_rule("YieldKw") {
            let keyword = keyword.collect_text();
            let mut value = self.lower_typed_expr(e, env, scope)?;
            if keyword.trim() == "yield!" && matches!(b.source, Source::Sequence | Source::List) {
                value = self.collection(e, value)?;
            }
            let member = match keyword.trim() {
                "return" => "Return",
                "return!" => "ReturnFrom",
                "yield" => "Yield",
                "yield!" => "YieldFrom",
                _ => return Err(unsupported_expression(item)),
            };
            let first = self.call_member(b, member, vec![value.expr])?;
            return self.combine(b, first, rest, env, scope);
        }
        if !is_plain(item) {
            return Err(unsupported_expression(item));
        }
        let core = core_of(e);
        if core.kind == "KeywordExpr"
            && let Some(first) = self.lower_control(b, core, env, scope)?
        {
            return self.combine(b, first, rest, env, scope);
        }
        let is_range = core.kind == "RangeExpr" && core.has_token("..");
        if is_range {
            if !b.is_implicit || !matches!(b.source, Source::Sequence | Source::List) {
                return Err(unsupported_expression(core));
            }
            let range = self.lower_range(core, env, scope)?;
            let value = self.items_of(b, core, range)?;
            let first = self.call_member(b, "YieldFrom", vec![value.expr])?;
            return self.combine(b, first, rest, env, scope);
        }
        let value = self.lower_typed_expr(e, env, scope)?.expr;
        let is_statement = !b.is_implicit
            || self
                .is_unit(e)
                .ok_or_else(|| error_at(e, "cannot determine the type of the item"))?;
        if is_statement {
            return self.after(b, value, rest, env, scope);
        }
        let first = self.call_member(b, "Yield", vec![value])?;
        self.combine(b, first, rest, env, scope)
    }

    /// The items `rest` after a statement with the value `value`.
    fn after(
        &mut self,
        b: &Builder,
        value: FrontendExpr,
        rest: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let rest = self.lower_items(b, rest, env, scope)?;
        Ok(let_in(self.fresh.fresh("_statement"), value, rest))
    }

    /// `if`, `match` or `for` among the items, whose blocks have items, too. `None` for an
    /// expression without such blocks.
    fn lower_control(
        &mut self,
        b: &Builder,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Option<FrontendExpr>, String> {
        if let Some(e) = node.child_rule("IfExpr") {
            let otherwise = e.child_rule("ElseBranch");
            let otherwise = match otherwise.and_then(|e| e.child_rule("BlockAt")) {
                Some(block) => self.lower_body(&Body::of_block(block, Some(b)), env, scope)?,
                None => self.call_member(b, "Zero", Vec::new())?,
            };
            let branches = std::iter::once(e).chain(e.child_rules("ElifBranch"));
            let mut result = otherwise;
            for branch in branches.rev() {
                let [condition, block] = branch.child_rules("BlockAt")[..] else {
                    return Err(unsupported_expression(branch));
                };
                let condition = self.lower_block_at(condition, env, scope)?.expr;
                let block = self.lower_body(&Body::of_block(block, Some(b)), env, scope)?;
                result = if_else(condition, block, result);
            }
            return Ok(Some(result));
        }
        if let Some(e) = node.child_rule("MatchExpr")
            && !e.has_token("match!")
            && let Some(block) = e.child_rule("BlockAt")
            && let Some(clauses) = e.child_rule("Clauses")
        {
            let value = self.lower_block_at(block, env, scope)?.expr;
            let target = self.fresh.fresh("_m");
            let mut inner = scope.clone();
            inner.insert(target.clone());
            let unmatched = incomplete_match();
            let body = self.lower_clauses(&target, clauses, Some(b), unmatched, env, &inner)?;
            return Ok(Some(let_in(target, value, body)));
        }
        if let Some(e) = node.child_rule("ForExpr") {
            return Ok(Some(self.lower_for_item(b, e, env, scope)?));
        }
        if node.has_token("while")
            && let [condition, block] = node.child_rules("BlockAt")[..]
            && self.has_member(b, "While")
        {
            let condition = self.lower_block_at(condition, env, scope)?.expr;
            let block = self.lower_body(&Body::of_block(block, Some(b)), env, scope)?;
            let guard = self.thunk(condition, scope);
            let block = self.delayed(b, block, scope)?;
            return Ok(Some(self.call_member(b, "While", vec![guard, block])?));
        }
        if let Some(e) = node.child_rule("TryExpr")
            && let Some(&first) = e.child_rules("BlockAt").first()
        {
            return self.lower_try_item(b, e, first, env, scope).map(Some);
        }
        // `match!`
        let has_no_items = ["fun", "function", "fixed"]
            .iter()
            .any(|k| node.has_token(k))
            || node.child_rule("LetAt").is_some();
        if has_no_items {
            Ok(None)
        } else {
            Err(unsupported_expression(node))
        }
    }

    fn thunk(&mut self, body: FrontendExpr, scope: &BTreeSet<String>) -> FrontendExpr {
        let param = self.fresh.fresh("__unit");
        self.lift_closure(vec![param], body, scope)
    }

    /// The argument of `While`, `TryFinally` and `TryWith`: the members of the embedded library
    /// take the function that computes the items, and those of the inputs what `Delay` returns.
    fn delayed(
        &mut self,
        b: &Builder,
        body: FrontendExpr,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        if b.source == Source::Inputs {
            self.delay(b, body, scope)
        } else {
            Ok(self.thunk(body, scope))
        }
    }

    /// `try` among the items, whose first block is `first`.
    fn lower_try_item(
        &mut self,
        b: &Builder,
        node: &CstNode,
        first: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let clauses = node.child_rule("Clauses");
        let member = if clauses.is_some() {
            "TryWith"
        } else {
            "TryFinally"
        };
        if !self.has_member(b, member) {
            return Err(unsupported_expression(node));
        }
        let body = self.lower_body(&Body::of_block(first, Some(b)), env, scope)?;
        let body = self.delayed(b, body, scope)?;
        let last = if let Some(clauses) = clauses {
            let exception = self.fresh.fresh("_ex");
            let mut inner = scope.clone();
            inner.insert(exception.clone());
            // An exception that no clause takes goes on.
            let again = throw_expr(var(&exception));
            let env = &with_caught(env, &exception);
            let handler = self.lower_clauses(&exception, clauses, Some(b), again, env, &inner)?;
            self.lift_closure(vec![exception], handler, scope)
        } else {
            let [_, last] = node.child_rules("BlockAt")[..] else {
                return Err(unsupported_expression(node));
            };
            let last = self.lower_block_at(last, env, scope)?.expr;
            self.thunk(last, scope)
        };
        self.call_member(b, member, vec![body, last])
    }

    fn lower_for_item(
        &mut self,
        b: &Builder,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let unsupported = || unsupported_expression(node);
        let pattern = node.child_rule("Pattern").ok_or_else(unsupported)?;
        let body = node.child_rule("ForBody").ok_or_else(unsupported)?;
        let block = body.child_rule("BlockAt").ok_or_else(unsupported)?;
        let body = if body.has_token("->") {
            Body::Yield(b.clone(), block.clone())
        } else {
            Body::of_block(block, Some(b))
        };
        let over = if let Some(over) = node.child_rule("BlockAt") {
            match range_of(over).filter(|_| !env.contains_key("seq")) {
                Some(range) => {
                    let operands = self.lower_range(range, env, scope)?;
                    self.items_of(b, range, operands)?
                }
                None => {
                    let value = self.lower_block_at(over, env, scope)?;
                    self.collection(over, value)?
                }
            }
        } else if let [first, last] = node.child_rules("TypedExpr")[..]
            && node.has_token("to")
        {
            let first = self.lower_typed_expr(first, env, scope)?;
            let last = self.lower_typed_expr(last, env, scope)?;
            let step = None;
            self.items_of(b, node, Range { first, step, last })?
        } else {
            return Err(unsupported());
        };
        let f = self.lower_function(pattern, &body, env, scope)?;
        self.call_member(b, "For", vec![over.expr, f])
    }

    /// The items of the range at `node`, which only the builder of a list needs at once.
    fn items_of(&mut self, b: &Builder, node: &CstNode, range: Range) -> Result<TypedExpr, String> {
        if b.source == Source::List {
            self.range(node, range)
        } else {
            self.sequence_of_range(node, range)
        }
    }

    /// `let! pattern = value` and the items `rest`.
    fn lower_bind(
        &mut self,
        b: &Builder,
        la: &CstNode,
        rest: Vec<CstNode>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let unsupported = || unsupported_expression(la);
        // `and!` calls other members.
        let binding = only_child_rule(la, "Binding").ok_or_else(unsupported)?;
        let block = binding.child_rule("Block").ok_or_else(unsupported)?;
        let pattern = binding
            .child_rule("HeadPattern")
            .and_then(|p| p.child_rule("Pattern"))
            .ok_or_else(unsupported)?;
        let value = self.lower_block(block, env, scope)?.expr;
        let body = Body::Items(b.clone(), rest);
        let f = self.lower_function(pattern, &body, env, scope)?;
        self.call_member(b, "Bind", vec![value, f])
    }

    /// A list or an array at `node` whose items are not all one element.
    pub(super) fn lower_comprehension(
        &mut self,
        node: &CstNode,
        items: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let builder = self.call_library(node, ["Builders", "__list"], Vec::new())?;
        let items = items.child_rules("SeqItem");
        let list = self.lower_computation(builder, node, &items, env, scope)?;
        if !is_array_form(node) {
            return Ok(list);
        }
        let array = self.call_library(node, ["__CoreList", "toArray"], vec![list])?;
        Ok(TypedExpr::array(array.expr))
    }

    /// The elements of the list or the array `node`. A value of the type `unit` is not an element
    /// next to values of another type.
    pub(super) fn lower_elements(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<FrontendExpr>, String> {
        let items = node.child_rule("BlockAt");
        let items = items.map_or_else(Vec::new, |b| b.child_rules("SeqItem"));
        let units: Vec<Option<bool>> = items
            .iter()
            .map(|item| self.is_unit(item.child_rule("TypedExpr")?))
            .collect();
        let other = units
            .iter()
            .position(|own| own.is_some() && units[0].is_some() && *own != units[0]);
        if let Some(other) = other
            && !self.has_objects(node)
        {
            return Err(error_at(
                items[other],
                "the type of the element is not the type of the elements before it",
            ));
        }
        items
            .into_iter()
            .map(|item| Ok(self.lower_seq_items(&[item], env, scope)?.expr))
            .collect()
    }

    /// Whether the elements of the list or the array `node` can be of any type.
    fn has_objects(&self, node: &CstNode) -> bool {
        self.type_at(node)
            .is_some_and(|t| matches!(&t, Ty::App(_, item) if **item == Ty::con("obj")))
    }
}

/// Whether each item of a list or an array is one element of it (F# specification, 6.3.13).
pub(crate) fn has_only_elements(items: &CstNode) -> bool {
    items.child_rules("SeqItem").into_iter().all(|item| {
        let core = core_of(item);
        let is_lambda = ["fun", "function"].iter().any(|word| core.has_token(word));
        is_plain(item)
            && (core.kind != "KeywordExpr" || is_lambda)
            && !(core.kind == "RangeExpr" && core.has_token(".."))
    })
}

/// Whether `node` has a list or an array that is computed with a builder.
pub(super) fn has_comprehension(node: &CstNode) -> bool {
    let is_list = node.kind == "AtomCore" && (is_list_form(node) || is_array_form(node));
    let items = node.child_rule("BlockAt").filter(|_| is_list);
    items.is_some_and(|items| !has_only_elements(items))
        || node.children.iter().any(has_comprehension)
}
