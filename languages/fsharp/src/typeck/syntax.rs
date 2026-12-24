//! The parts of the CST of F# that the inference reads (ADR 0303).

use super::{ARRAY, BOOL, CHAR, FLOAT, INT, STRING};
use crate::lower::{find_first_token_kind, only_child_rule};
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
pub(super) fn core_of(n: &CstNode) -> &CstNode {
    std::iter::successors(Some(n), |c| wrapped(c))
        .last()
        .unwrap_or(n)
}

/// Whether an item of a block is only an expression.
pub(super) fn is_plain(item: &CstNode) -> bool {
    item.child_rule("TypedExpr").is_some()
        && item.child_rule("YieldKw").is_none()
        && item.child_rule("Pattern").is_none()
}

/// Whether `n` is a lambda, whose body is checked on its own.
pub(super) fn is_lambda(n: &CstNode) -> bool {
    let core = inside_parens(n);
    core.kind == "KeywordExpr" && (core.has_token("fun") || core.has_token("function"))
}

/// The expression inside the parentheses around `n`, if there are any.
pub(super) fn inside_parens(n: &CstNode) -> &CstNode {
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
pub(super) fn is_value(n: &CstNode) -> bool {
    let core = inside_parens(n);
    match core.kind.as_str() {
        "KeywordExpr" => core.has_token("fun") || core.has_token("function"),
        "AtomCore" => {
            core.child_rule("BlockAt").is_none() && core.child_rule("BraceBody").is_none()
        }
        _ => false,
    }
}

/// Whether the items of a comprehension yield values with `yield` or `->`.
pub(super) fn yields(n: &CstNode) -> bool {
    match n.kind.as_str() {
        "YieldKw" => true,
        "ForBody" if n.has_token("->") => true,
        // A nested comprehension or a function has its own `yield`.
        "BraceBody" => false,
        "AtomCore" if n.has_token("[") || n.has_token("[|") => false,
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
    let lower = t.to_ascii_lowercase();
    let radix = lower.starts_with("0x") || lower.starts_with("0o") || lower.starts_with("0b");
    let suffix = if lower.starts_with("0x") {
        // The hexadecimal digits hide the suffixes that are digits, too.
        t.trim_start_matches(|c: char| c.is_ascii_hexdigit() || c == 'x' || c == 'X' || c == '_')
    } else {
        t.trim_start_matches(|c: char| {
            c.is_ascii_digit() || "._+-".contains(c) || (radix && "oObBx".contains(c))
        })
    };
    let suffix = if radix {
        suffix
    } else {
        suffix
            .trim_start_matches(['e', 'E'])
            .trim_start_matches(|c: char| c.is_ascii_digit() || "_+-".contains(c))
    };
    let real = !radix && (lower.contains('.') || lower.contains('e'));
    match suffix {
        "" if real => Ty::con(FLOAT),
        "" | "l" => Ty::con(INT),
        "f" | "F" | "lf" | "LF" => Ty::con(FLOAT),
        "L" => Ty::con("int64"),
        "y" => Ty::con("sbyte"),
        "uy" => Ty::con("byte"),
        "s" => Ty::con("int16"),
        "us" => Ty::con("uint16"),
        "u" | "ul" => Ty::con("uint32"),
        "UL" | "uL" => Ty::con("uint64"),
        "n" => Ty::con("nativeint"),
        "un" => Ty::con("unativeint"),
        _ => Ty::Undetermined,
    }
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
            ("1.5f", "float"),
            ("1L", "int64"),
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
        assert_eq!(constant("1I"), Ty::Undetermined);
    }

    #[test]
    fn a_format_has_its_conversions() {
        assert_eq!(
            conversions("%d%% %-8.3f %*d %s"),
            [('d', 0), ('f', 0), ('d', 1), ('s', 0)]
        );
    }
}
