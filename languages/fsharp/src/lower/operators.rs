//! The operators. An operator is, in this order, a function that the inputs define, a member of
//! the type of an operand, or the operation of F# that the types of the operands choose. Anything
//! else is an error at the operator.

use super::choose::library;
use super::integer::is_exact;
use super::{
    Binding, LowerCtx, Resolved, TypedExpr, error_at, make_con, number, promote_if_needed,
    tuple_ctor_for_len,
};
use crate::number::Number;
use crate::typeck::{BIGINT, CHAR, FLOAT, FLOAT32, INT, STRING, core_of, integer_size, is_integer};
use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{app, call_closure, int, prim, unsupported as stop};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use mimoid_lang_common::width::wrap;
use std::collections::{BTreeMap, BTreeSet};

/// The operators that the embedded library defines. The lowering has their operations.
const LIBRARY_OPERATORS: [&str; 4] = ["(|>)", "(<|)", "(>>)", "(<<)"];

/// The operations whose type must be known when the program is compiled.
const IS_ERROR: [&str; 7] = ["&&&", "|||", "^^^", "<<<", ">>>", "~~~", "**"];

/// The name of the function that a prefix operator calls: `(~-)` for `-`, and `(!!)` for `!!`.
pub(crate) fn prefix_name(op: &str) -> String {
    if op.starts_with(['!', '~']) {
        format!("({op})")
    } else {
        format!("(~{op})")
    }
}

/// The name `(op)` of the operator that a binding, a pattern or an expression has in parentheses,
/// without the spaces of the source.
pub(crate) fn operator_name(n: &CstNode) -> Option<String> {
    let op = n.child_rule("OpName")?;
    Some(format!("({})", op.collect_text().trim()))
}

fn unresolved(name: &str) -> String {
    format!("unresolved name `{name}`")
}

pub(super) fn undetermined(op: &str) -> String {
    format!("cannot determine the type for `{op}`")
}

pub(super) fn unsupported(op: &str, ty: &Ty) -> String {
    format!("unsupported operator `{op}` for the type `{ty}`")
}

impl LowerCtx {
    /// Whether the inputs define the operator `name` outside the local variables.
    pub(crate) fn defines_operator(&self, name: &str) -> bool {
        !self.is_stdlib_unit
            && self.resolve_name(&[name.to_owned()]).is_some_and(|r| {
                !(LIBRARY_OPERATORS.contains(&name) && r.symbol() == library(name))
            })
    }

    /// `l op r` for the operator at `op_n`.
    pub(super) fn binary_operator(
        &mut self,
        op_n: &CstNode,
        l: TypedExpr,
        r: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let text = op_n.collect_text();
        let op = text.trim();
        let name = format!("({op})");
        if env.contains_key(&name) || self.defines_operator(&name) {
            return self.call_operator(op_n, name, vec![l, r], env, scope);
        }
        let is_unknown = self.is_undetermined(&[&l, &r]);
        self.operate(op, l, r)
            .or_else(|why| self.stop_at(op_n, op, is_unknown, &why))
    }

    /// The program that stops with the error `why` at `node`, when it is that the type for the
    /// arithmetic `op` is not known (ADR 0303, 5), and otherwise the error.
    pub(super) fn stop_at(
        &mut self,
        node: &CstNode,
        op: &str,
        is_unknown: bool,
        why: &str,
    ) -> Result<TypedExpr, String> {
        let error = error_at(node, why);
        if is_unknown && why == undetermined(op) && !IS_ERROR.contains(&op) {
            let message = format!("{}:{error}", self.file);
            return Ok(TypedExpr::scalar(stop(&mut self.fresh, &message)));
        }
        Err(error)
    }

    /// `-n` for a number literal right after the sign, which is one literal: `-128y` is in the
    /// range of its type, and `128y` is not.
    pub(super) fn negative_constant(
        op_n: &CstNode,
        operand: &CstNode,
    ) -> Option<Result<TypedExpr, String>> {
        let constant = core_of(operand).child_rule("Const")?;
        let start = op_n.span.start.offset;
        if op_n.collect_text().trim() != "-" || start + 1 != constant.span.start.offset {
            return None;
        }
        let text = format!("-{}", constant.collect_text().trim());
        let value = Number::parse(&text)?.value();
        Some(value.map(number).map_err(|why| error_at(op_n, &why)))
    }

    /// The operators `&&` and `||` choose whether the right operand is evaluated, so a
    /// definition of the inputs cannot take their place.
    pub(super) fn check_not_redefined(
        &self,
        op_n: &CstNode,
        env: &BTreeMap<String, Binding>,
    ) -> Result<(), String> {
        let text = op_n.collect_text();
        let op = text.trim();
        let name = format!("({op})");
        if env.contains_key(&name) || self.defines_operator(&name) {
            return Err(error_at(
                op_n,
                &format!("unsupported redefinition of the operator `{op}`"),
            ));
        }
        Ok(())
    }

    /// `op x` for the prefix operator at `op_n`.
    pub(super) fn prefix_operator(
        &mut self,
        op_n: &CstNode,
        x: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let text = op_n.collect_text();
        let op = text.trim();
        let name = prefix_name(op);
        if env.contains_key(&name) || self.defines_operator(&name) {
            return self.call_operator(op_n, name, vec![x], env, scope);
        }
        let is_unknown = self.is_undetermined(&[&x]);
        self.operate_prefix(op, x)
            .or_else(|why| self.stop_at(op_n, op, is_unknown, &why))
    }

    /// Call the function `name` that the inputs define. It may take fewer parameters than `args`
    /// and return a function.
    pub(super) fn call_operator(
        &mut self,
        node: &CstNode,
        name: String,
        mut args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let path = [name];
        let arity = match env.get(&path[0]) {
            Some(Binding::LocalFn { arity, .. }) => *arity,
            Some(_) => args.len(),
            None => match self.resolve_name(&path) {
                Some(Resolved::Func { arity, .. }) => arity,
                _ => args.len(),
            },
        };
        let rest = args.split_off(arity.min(args.len()));
        let e = self.lower_fsharp_call(node, &path, args, None, env, scope)?;
        if rest.is_empty() {
            return Ok(e);
        }
        let rest = rest.into_iter().map(|a| a.expr).collect();
        Ok(TypedExpr::scalar(call_closure(e.expr, rest)))
    }

    /// The operator `op` in parentheses, as a value.
    pub(super) fn operator_value(
        &mut self,
        node: &CstNode,
        op: &str,
        env: &BTreeMap<String, Binding>,
    ) -> Result<TypedExpr, String> {
        let name = format!("({op})");
        if let Some(b) = env.get(&name) {
            return Ok(self.eval_binding(b));
        }
        let ty = self.type_at(node);
        if !self.defines_operator(&name)
            && let Some(ty) = &ty
            && let Some(f) = self
                .function_value(op, ty)
                .map_err(|why| error_at(node, &why))?
        {
            return Ok(f);
        }
        if let Some(r) = self.resolve_name(&[name]) {
            return Ok(self.resolved_value(r));
        }
        let why = ty.map_or_else(|| undetermined(op), |ty| unsupported(op, &ty));
        Err(error_at(node, &why))
    }

    /// The call of the static member `name` that the type of one of `args` declares.
    fn member_operator(&mut self, name: &str, args: &[&TypedExpr]) -> Option<TypedExpr> {
        let (sym, arity) = args.iter().find_map(|a| {
            let info = self.lookup_type_info(a.type_name.as_deref()?)?;
            let (sym, arity, _, is_static) = info.methods.get(name)?;
            is_static.then(|| (sym.clone(), *arity))
        })?;
        let mut values: Vec<FrontendExpr> = args.iter().map(|a| a.expr.clone()).collect();
        if arity == 1 && values.len() > 1 {
            let (tag, ctor) = tuple_ctor_for_len(values.len(), &mut self.ctors.borrow_mut());
            values = vec![make_con(tag, ctor, values)];
        }
        let result = self.lookup_ret_type(&sym);
        Some(TypedExpr::scalar(app(sym, values)).with_type_name(result))
    }

    /// `l op r` for an operator that the inputs do not define as a function. The error does not
    /// say where the operator is.
    pub(super) fn operate(
        &mut self,
        op: &str,
        l: TypedExpr,
        r: TypedExpr,
    ) -> Result<TypedExpr, String> {
        let name = format!("({op})");
        if let Some(e) = self.member_operator(&name, &[&l, &r]) {
            return Ok(e);
        }
        match op {
            "=" | "<>" | "!=" | "<" | "<=" | ">" | ">=" => {
                if let Some(e) = self.compare_null(op, &l, &r) {
                    return Ok(e);
                }
                let known = [&l, &r].into_iter().filter_map(|e| e.ty.as_ref());
                let undecided = known.into_iter().find(|ty| {
                    if matches!(op, "=" | "<>" | "!=") {
                        self.has_two_equalities(ty)
                    } else {
                        self.has_no_order(ty)
                    }
                });
                if let Some(ty) = undecided {
                    return Err(unsupported(op, ty));
                }
                let is_unknown = [&l, &r].iter().all(|e| e.ty.is_none() && !e.is_string);
                let [l, r] = if is_unknown {
                    [l, r].map(|e| self.without_sequence(e))
                } else {
                    [l, r]
                };
                Ok(self.combine_fs_compare(l, op, r))
            }
            "|>" | "<|" | ">>" | "<<" => Ok(self.combine_fs_compare(l, op, r)),
            "+" | "-" | "*" | "/" | "%" => {
                let checked = self
                    .check_number(op, &l)
                    .and_then(|()| self.check_number(op, &r));
                if let Err(why) = checked {
                    // F# rejects operands of two types. A program whose types are wrong is still
                    // compiled (ADR 0303, I4), so it stops where it computes the value.
                    return match (&l.ty, &r.ty) {
                        (Some(a), Some(b)) if a != b => {
                            Ok(TypedExpr::scalar(stop(&mut self.fresh, &why)))
                        }
                        _ => Err(why),
                    };
                }
                let single = self.has_single_operands(op, &l, &r)?;
                let e = self.arithmetic(l, op, r)?;
                Ok(if single {
                    TypedExpr::float(self.round_to_single(e.expr))
                } else {
                    e
                })
            }
            "&&&" | "|||" | "^^^" | "<<<" | ">>>" => self.bit_operation(op, l, r),
            "**" if [&l, &r].iter().any(|x| x.ty.as_ref().is_some_and(is_exact)) => {
                let is_int = r.ty.as_ref() == Some(&Ty::con(INT));
                match &l.ty {
                    Some(ty) if is_exact(ty) && is_int => Ok(self.exact_power(l.expr, r.expr)),
                    _ => Err(unsupported(op, &Ty::con(BIGINT))),
                }
            }
            "**" => {
                if !l.is_float && !r.is_float {
                    let ty = l.ty.or(r.ty);
                    return Err(ty.map_or_else(|| undetermined(op), |ty| unsupported(op, &ty)));
                }
                // The C library rounds a power of `float32` in its own way.
                if self.has_single_operands(op, &l, &r)? {
                    return Err(unsupported(op, &Ty::con(FLOAT32)));
                }
                let args = [l, r].map(|e| promote_if_needed(e.expr, e.is_float, true));
                Ok(TypedExpr::float(app(library("__power"), args.to_vec())))
            }
            _ => Err(unresolved(&name)),
        }
    }

    /// `op x` for an operator that the inputs do not define as a function.
    pub(super) fn operate_prefix(&mut self, op: &str, x: TypedExpr) -> Result<TypedExpr, String> {
        let name = prefix_name(op);
        if let Some(e) = self.member_operator(&name, &[&x]) {
            return Ok(e);
        }
        match name.as_str() {
            "(~-)" => {
                self.check_number("-", &x)?;
                if x.is_float {
                    Ok(TypedExpr::float(prim(PrimOp::FNeg, vec![x.expr])))
                } else {
                    self.integer_negation(x)
                }
            }
            "(~+)" => {
                self.check_number("+", &x)?;
                Ok(x)
            }
            "(~~~)" => {
                let ty = x.ty.ok_or_else(|| undetermined(op))?;
                let (bits, signed) = self.integer_size(&ty).ok_or_else(|| unsupported(op, &ty))?;
                let e = if signed || bits == 64 {
                    prim(PrimOp::BitNot, vec![x.expr])
                } else {
                    prim(PrimOp::BitXor, vec![x.expr, int((1 << bits) - 1)])
                };
                Ok(TypedExpr::scalar(e).of_type(&ty))
            }
            _ => Err(unresolved(&name)),
        }
    }

    /// An error when the type of `e` is known and has no arithmetic.
    fn check_number(&self, op: &str, e: &TypedExpr) -> Result<(), String> {
        let Some(ty) = &e.ty else {
            return Ok(());
        };
        let is_one_of = |types: &[&str]| types.iter().any(|t| *ty == Ty::con(t));
        let is_text = is_one_of(&[STRING, CHAR]);
        if is_one_of(&[FLOAT, FLOAT32, BIGINT])
            || (op == "+" && is_text)
            || self.integer_size(ty).is_some()
        {
            Ok(())
        } else {
            Err(unsupported(op, ty))
        }
    }

    /// The number of bits of the integers of the type `ty`, and whether they have a sign.
    pub(super) fn integer_size(&self, ty: &Ty) -> Option<(u32, bool)> {
        let Ty::Con(con) = ty else {
            return None;
        };
        integer_size(con).or_else(|| self.is_enumeration(ty).then_some((32, true)))
    }

    /// `l op r` for an operator on the bits of integers. The values of a type are in its range,
    /// so only `<<<` can leave it.
    fn bit_operation(&self, op: &str, l: TypedExpr, r: TypedExpr) -> Result<TypedExpr, String> {
        let is_shift = matches!(op, "<<<" | ">>>");
        let ty = if is_shift { l.ty } else { l.ty.or(r.ty) };
        let ty = ty.ok_or_else(|| undetermined(op))?;
        let (bits, signed) = self
            .integer_size(&ty)
            .filter(|_| !is_shift || is_integer(&ty))
            .ok_or_else(|| unsupported(op, &ty))?;
        let (x, y) = (l.expr, r.expr);
        // A shift takes the count modulo the number of bits.
        let count = |y| prim(PrimOp::BitAnd, vec![y, int(i64::from(bits) - 1)]);
        let e = match op {
            "&&&" => prim(PrimOp::BitAnd, vec![x, y]),
            "|||" => prim(PrimOp::BitOr, vec![x, y]),
            "^^^" => prim(PrimOp::BitXor, vec![x, y]),
            ">>>" if signed => prim(PrimOp::AShr, vec![x, count(y)]),
            ">>>" => prim(PrimOp::LShr, vec![x, count(y)]),
            _ => wrap(bits, signed, prim(PrimOp::Shl, vec![x, count(y)])),
        };
        Ok(TypedExpr::scalar(e).of_type(&ty))
    }
}
