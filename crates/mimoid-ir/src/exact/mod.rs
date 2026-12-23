//! Arithmetic of exact integers beyond the immediate range (root ADR 0185).
//!
//! The functions are written once, as mCore, and every backend compiles them like the functions
//! of the program. An exact integer is the immediate `(n << 1) | 1` when `n` fits in 63 bits,
//! and otherwise a `TAG_BIGINT` box of 64-bit words, the lowest first, whose top word is not
//! zero. mSSA lowering computes on two immediates in place and calls these functions for the
//! rest (`mssa::exact`).
//!
//! Boxes of scratch words are reference-counted like every value, so that they go back to the
//! allocator at the end of the function that made them.

mod decimal;
mod dsl;
mod integers;
mod limbs;
mod product;
mod quotient;

use crate::builtins::ValType;
use crate::frontend_ir::{FrontendExpr, InlineHint, lower_frontend_expr};
use crate::mcore::{CoreExpr, CoreFunc, Purity};
use crate::sym::SymTable;
use dsl::{Def, Failures, X, k};
use std::collections::{BTreeMap, BTreeSet};

/// The most bits of the magnitude of an exact integer.
pub const MAX_EXACT_BITS: u64 = 1 << 32;

/// Prefix of the names of the library functions.
pub const EXACT_PREFIX: &str = "__mimoid_exact_";

/// Builtin that stops the program when a library function finds no memory. Only the library uses
/// it.
pub(crate) const HEAP_LIMIT_BUILTIN: &str = "__exact_heap_limit";

const R: ValType = ValType::Scalar;
const S: ValType = ValType::SmallInt;
const H: ValType = ValType::HeapPtr;

/// An operation of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExactFn {
    Add,
    Sub,
    Mul,
    Neg,
    /// `-1`, `0` or `1` as the first number is below, equal to or above the second.
    Cmp,
    Quot,
    Rem,
    Shl,
    Shr,
    Pow,
    BitLength,
    ToDecimal,
    FromDecimal,
}

impl ExactFn {
    pub const ALL: [Self; 13] = [
        Self::Add,
        Self::Sub,
        Self::Mul,
        Self::Neg,
        Self::Cmp,
        Self::Quot,
        Self::Rem,
        Self::Shl,
        Self::Shr,
        Self::Pow,
        Self::BitLength,
        Self::ToDecimal,
        Self::FromDecimal,
    ];

    const fn short_name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Mul => "mul",
            Self::Neg => "neg",
            Self::Cmp => "cmp",
            Self::Quot => "quot",
            Self::Rem => "rem",
            Self::Shl => "shl",
            Self::Shr => "shr",
            Self::Pow => "pow",
            Self::BitLength => "bit_length",
            Self::ToDecimal => "to_decimal",
            Self::FromDecimal => "from_decimal",
        }
    }

    /// The name of the library function.
    #[must_use]
    pub fn function(self) -> String {
        format!("{EXACT_PREFIX}{}", self.short_name())
    }

    /// The type of the result.
    #[must_use]
    pub const fn result(self) -> ValType {
        match self {
            Self::Cmp | Self::BitLength => R,
            Self::ToDecimal => H,
            _ => S,
        }
    }
}

/// The library function that the builtin `name` with `arity` arguments calls.
#[must_use]
pub fn exact_builtin(name: &str, arity: usize) -> Option<ExactFn> {
    let (function, expected) = match name {
        "__exact_quot" => (ExactFn::Quot, 2),
        "__exact_rem" => (ExactFn::Rem, 2),
        "__exact_shl" => (ExactFn::Shl, 2),
        "__exact_shr" => (ExactFn::Shr, 2),
        "__exact_pow" => (ExactFn::Pow, 2),
        "__exact_bit_length" => (ExactFn::BitLength, 1),
        "__exact_to_decimal" => (ExactFn::ToDecimal, 1),
        "__exact_from_decimal" => (ExactFn::FromDecimal, 1),
        _ => return None,
    };
    (arity == expected).then_some(function)
}

/// Whether `n` bits are above the limit.
fn too_many_bits(n: X) -> X {
    n.ugt(k(MAX_EXACT_BITS as i64))
}

/// Makes the functions of `used` and the ones they call, with their names in `syms`.
///
/// With `checked`, the program goes on after a failure: each function then looks for one after
/// every allocation and every call, and returns 0 at once.
#[must_use]
pub fn exact_library(
    used: &BTreeSet<ExactFn>,
    checked: bool,
    syms: &mut SymTable,
) -> Vec<CoreFunc> {
    if used.is_empty() {
        return Vec::new();
    }
    let failures = Failures { checked };
    let mut defs: BTreeMap<&'static str, Def> = [
        limbs::defs(failures),
        product::defs(failures),
        quotient::defs(failures),
        decimal::defs(failures),
        integers::defs(failures),
    ]
    .into_iter()
    .flatten()
    .map(|def| (def.name, def))
    .collect();
    let mut pending: Vec<String> = used.iter().map(|f| f.short_name().to_owned()).collect();
    let mut out = Vec::new();
    while let Some(name) = pending.pop() {
        // A name that is gone was handled before.
        let Some(mut def) = defs.remove(name.as_str()) else {
            continue;
        };
        qualify_calls(&mut def.body.0, &mut pending);
        out.push(core_func(&def, syms));
    }
    out
}

/// Gives the called functions their full names and adds the short ones to `called`.
fn qualify_calls(expr: &mut FrontendExpr, called: &mut Vec<String>) {
    match expr {
        FrontendExpr::App { func, args, .. } => {
            called.push(func.clone());
            func.insert_str(0, EXACT_PREFIX);
            args.iter_mut().for_each(|a| qualify_calls(a, called));
        }
        FrontendExpr::Prim { args, .. } => {
            args.iter_mut().for_each(|a| qualify_calls(a, called));
        }
        FrontendExpr::Let { value, body, .. } => {
            qualify_calls(value, called);
            qualify_calls(body, called);
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            qualify_calls(cond, called);
            qualify_calls(then_br, called);
            qualify_calls(else_br, called);
        }
        // The builders of `dsl` make no other expression with parts.
        _ => {}
    }
}

fn core_func(def: &Def, syms: &mut SymTable) -> CoreFunc {
    let name = format!("{EXACT_PREFIX}{}", def.name);
    syms.intern(&name);
    let params: Vec<String> = def.params.iter().map(|&(p, _)| p.to_owned()).collect();
    for p in &params {
        syms.intern(p);
    }
    let body: CoreExpr = lower_frontend_expr(&def.body.0, &BTreeMap::new(), syms)
        .expect("the library uses only core expressions");
    CoreFunc {
        name,
        is_pub: false,
        param_types: def.params.iter().map(|&(_, ty)| ty).collect(),
        params,
        ret_type: def.ret,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::Never,
        purity: Purity::MutOrHostEffect,
        body,
    }
}
