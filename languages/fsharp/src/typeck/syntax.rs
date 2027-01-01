//! The parts of the CST of F# that the inference reads (ADR 0303).

use super::{ARRAY, BOOL, CHAR, STRING};
use crate::lower::{find_first_token_kind, is_array_form, is_list_form, only_child_rule};
use crate::number::Number;
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;

/// The expression inside `n` that has the same value, when `n` only wraps it.
pub(super) fn wrapped(n: &CstNode) -> Option<&CstNode> {
    let without = |other: &str, inner: &str| {
        n.child_rule(other)
            .is_none()
            .then(|| n.child_rule(inner))
            .flatten()
    };
    match n.kind.as_str() {
        "Block" => n.child_rule("BlockAt"),
        "BlockAt" | "ValueAt" => only_child_rule(n, "SeqItem").filter(|i| is_plain(i)),
        "SeqItem" if is_plain(n) => n.child_rule("TypedExpr"),
        "TypedExpr" => without("TypeWithConstraints", "AssignExpr"),
        "AssignExpr" => without("AssignExpr", "TupleExpr"),
        "TupleExpr" => only_child_rule(n, "RangeExpr"),
        "RangeExpr" if !n.has_token("..") => only_child_rule(n, "OrExpr"),
        "OrExpr" => only_child_rule(n, "AndExpr"),
        "AndExpr" => only_child_rule(n, "CompareExpr"),
        "CompareExpr" if n.child_rule("AppType").is_none() => only_child_rule(n, "HatExpr"),
        "HatExpr" => without("HatOp", "ConsExpr"),
        "ConsExpr" => without("ConsExpr", "TypeTestExpr"),
        "TypeTestExpr" => without("AppType", "AddExpr"),
        "AddExpr" => only_child_rule(n, "MulExpr"),
        "MulExpr" => only_child_rule(n, "PowExpr"),
        "PowExpr" => without("PowOp", "PrefixExpr"),
        "PrefixExpr" => {
            without("PrefixOp", "KeywordExpr").or_else(|| without("PrefixOp", "AppExpr"))
        }
        "AppExpr" => without("ArgExpr", "AppHead"),
        "AppHead" => without("AppExpr", "Atomic"),
        "ArgExpr" => without("AdjacentPrefixOp", "Atomic"),
        "Atomic" => without("PostFix", "AtomCore"),
        _ => None,
    }
}

/// The innermost expression that `n` wraps, or `n`.
pub(crate) fn core_of(n: &CstNode) -> &CstNode {
    std::iter::successors(Some(n), |c| wrapped(c))
        .last()
        .unwrap_or(n)
}

/// Unwrap `arg_expr` through parenthesized wrappers to a 2-tuple `(first, second)`.
pub(crate) fn unwrap_srtp_tuple_pair(mut node: &CstNode) -> Option<(&CstNode, &CstNode)> {
    loop {
        let c = core_of(node);
        if c.kind == "TupleExpr" {
            let items = c.child_rules("RangeExpr");
            if let [a, b] = items.as_slice() {
                return Some((a, b));
            }
            return None;
        }
        if c.kind == "AtomCore"
            && let Some(pb) = c.child_rule("ParenBody")
            && let Some(ba) = pb.child_rule("BlockAt")
        {
            node = ba;
            continue;
        }
        return None;
    }
}

/// Whether an item of a block is only an expression.
pub(crate) fn is_plain(item: &CstNode) -> bool {
    item.child_rule("TypedExpr").is_some()
        && item.child_rule("YieldKw").is_none()
        && item.child_rule("Pattern").is_none()
}

/// Whether `n` is a lambda, whose body is checked on its own.
pub(crate) fn is_lambda(n: &CstNode) -> bool {
    let core = inside_parens(n);
    core.kind == "KeywordExpr" && (core.has_token("fun") || core.has_token("function"))
}

/// The expression inside the parentheses around `n`, if there are any.
pub(crate) fn inside_parens(n: &CstNode) -> &CstNode {
    let core = core_of(n);
    match core
        .child_rule("ParenBody")
        .and_then(|pb| pb.child_rule("BlockAt"))
    {
        Some(inner) if core.kind == "AtomCore" => inside_parens(inner),
        _ => core,
    }
}

/// Whether a value of the expression `n` can be used at several types (the value
/// restriction).
pub(crate) fn is_value(n: &CstNode) -> bool {
    let core = inside_parens(n);
    match core.kind.as_str() {
        "KeywordExpr" => core.has_token("fun") || core.has_token("function"),
        "AtomCore" => {
            core.child_rule("BlockAt").is_none() && core.child_rule("BraceBody").is_none()
        }
        _ => false,
    }
}

/// Whether the items of a comprehension yield values with `yield` or `->`. The items next to
/// `yield!` may be values.
pub(crate) fn yields(n: &CstNode) -> bool {
    match n.kind.as_str() {
        "YieldKw" => n.collect_text().trim() == "yield",
        "ForBody" if n.has_token("->") => true,
        // A nested comprehension or a function has its own `yield`.
        "BraceBody" => false,
        "AtomCore" if is_list_form(n) || is_array_form(n) => false,
        _ => n.children.iter().any(yields),
    }
}

/// The type of a constant.
pub(super) fn constant(text: &str) -> Ty {
    let t = text.trim().trim_start_matches(['+', '-']);
    let byte = t.ends_with('B') && t.starts_with(['\'', '"', '@']);
    if t.starts_with('\'') {
        return Ty::con(if byte { "byte" } else { CHAR });
    }
    if t.contains('"') {
        return if byte {
            Ty::app(Ty::con(ARRAY), Ty::con("byte"))
        } else {
            Ty::con(STRING)
        };
    }
    if t == "true" || t == "false" {
        return Ty::con(BOOL);
    }
    Number::parse(t)
        .and_then(|n| n.type_name())
        .map_or(Ty::Undetermined, Ty::con)
}

/// The text of the string literal that `n` is, with its quotes.
pub(super) fn string_literal(n: &CstNode) -> Option<&str> {
    let core = core_of(n);
    let c = core.child_rule("Const")?;
    find_first_token_kind(c, "StringLit").map(|t| t.text.as_str())
}

/// The conversions of a format string, without `%%`: the character, and the numbers of `*`
/// before it.
pub(super) fn conversions(format: &str) -> Vec<(char, usize)> {
    let mut out = Vec::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        if chars.next_if_eq(&'%').is_some() {
            continue;
        }
        let mut stars = 0;
        while let Some(f) = chars.next_if(|c| c.is_ascii_digit() || "-+ 0#.*".contains(*c)) {
            stars += usize::from(f == '*');
        }
        if let Some(spec) = chars.next() {
            out.push((spec, stars));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_have_the_types_of_their_suffixes() {
        for (text, ty) in [
            ("1", "int"),
            ("-1", "int"),
            ("1_000", "int"),
            ("0xFF", "int"),
            ("0b101", "int"),
            ("0b101L", "int64"),
            ("1.5", "float"),
            ("1.", "float"),
            ("1e5", "float"),
            ("1.5e-3", "float"),
            ("1.5f", "float32"),
            ("1L", "int64"),
            ("1I", "bigint"),
            ("1uy", "byte"),
            ("0x1FL", "int64"),
            ("'a'", "char"),
            ("'a'B", "byte"),
            ("\"a\"", "string"),
            ("true", "bool"),
        ] {
            assert_eq!(constant(text), Ty::con(ty), "{text}");
        }
        assert_eq!(constant("1.5m"), Ty::Undetermined);
        assert_eq!(constant("1I"), Ty::Con("bigint".to_owned()));
    }

    #[test]
    fn a_format_has_its_conversions() {
        assert_eq!(
            conversions("%d%% %-8.3f %*d %s"),
            [('d', 0), ('f', 0), ('d', 1), ('s', 0)]
        );
    }
}
