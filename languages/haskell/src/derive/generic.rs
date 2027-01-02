//! Stock `Generic` and direct-newtype `Generic1` derivation.

use super::functor::field_types_at;
use super::{P, Stock, bare_name, pat, text};
use crate::normalize::INFIX_CON;
use crate::types::Assoc;
use mimoid_lang_common::peghs::CstNode;

const G: &str = "MimoidDerive.Generics.";

/// `parts` in halves, of which the right one has one more part if their number is odd.
fn balanced(parts: &[String], op: &str, none: &str) -> String {
    match parts {
        [] => none.to_owned(),
        [one] => one.clone(),
        _ => {
            let (l, r) = parts.split_at(parts.len() / 2);
            let (l, r) = (balanced(l, op, none), balanced(r, op, none));
            format!("({l} {G}{op} {r})")
        }
    }
}

/// `e` in the constructors `L1` and `R1` of alternative `i` of `n`.
fn injected(e: String, i: usize, n: usize) -> String {
    if n < 2 {
        return e;
    }
    let left = n / 2;
    if i < left {
        format!("({G}L1 {})", injected(e, i, left))
    } else {
        format!("({G}R1 {})", injected(e, i - left, n - left))
    }
}

fn literal(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\"))
}

fn promoted_bool(b: bool) -> String {
    format!("'{P}{}", if b { "True" } else { "False" })
}

/// The marks of the fields of `cd`, `!` or `~`.
fn marks(cd: &CstNode) -> Vec<Option<char>> {
    let mark = |n: &CstNode| {
        let strict = n.child_rule("StrictMark").map(|_| '!');
        strict.or(n.child_rule("LazyMark").map(|_| '~'))
    };
    let args = cd.child_rules("ArgType").into_iter().map(mark);
    let fields = cd.child_rules("FieldDecl").into_iter().flat_map(|fd| {
        let names = fd.child_rules("VarId").len();
        std::iter::repeat_n(mark(fd), names)
    });
    args.chain(fields).collect()
}

pub(super) fn derive(t: &Stock<'_>, one: bool) -> Result<String, String> {
    let s = t.shape;
    let is_newtype = t.dd.kind == "NewtypeDecl";
    let args = t.args.clone().unwrap_or_else(|| s.params.clone());
    let (class, rep_type, from_name, to_name, field_ctor, instance_args) = if one {
        let unsupported =
            || "deriving Generic1 is not supported (ADR 0221) for this shape (ADR 0384)".to_owned();
        let (last, remaining) = s.params.split_last().ok_or_else(unsupported)?;
        let last_param = t.dd.child_rules("TyParam").into_iter().last();
        let kind = last_param.and_then(|p| p.child_rule("TypeExpr")).map(text);
        let result_kind =
            t.dd.child_rule("KindSig")
                .and_then(|sig| sig.child_rule("TypeExpr"))
                .map(text);
        let is_type =
            |kind: Option<&str>| matches!(kind, None | Some("Type" | "Data.Kind.Type" | "*"));
        let ctors = t.dd.child_rules("ConDef");
        let [ctor] = ctors.as_slice() else {
            return Err(unsupported());
        };
        if !is_newtype
            || t.args.is_some()
            || !is_type(kind.as_deref())
            || !is_type(result_kind.as_deref())
            || !field_types_at(ctor, &s.params, &args, t.synonyms)
                .is_some_and(|types| types.as_slice() == std::slice::from_ref(last))
        {
            return Err(unsupported());
        }
        ("Generic1", "Rep1", "from1", "to1", "Par1", remaining)
    } else {
        ("Generic", "Rep", "from", "to", "K1", args.as_slice())
    };
    let ty = if instance_args.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, instance_args.join(" "))
    };
    let mut sums = Vec::new();
    let (mut from, mut to) = (String::new(), String::new());
    for (i, (cd, (c, n, fields))) in t.dd.child_rules("ConDef").iter().zip(&s.ctors).enumerate() {
        let types = field_types_at(cd, &s.params, &args, t.synonyms).ok_or_else(|| {
            format!(
                "cannot derive an instance of '{class}' for '{}': a field of the constructor '{c}' has a type that is not supported",
                s.name
            )
        })?;
        let mut selectors = Vec::new();
        for ((i, ty), mark) in types.iter().enumerate().zip(marks(cd)) {
            let name = match fields.get(i) {
                Some(f) => format!("('{P}Just {})", literal(bare_name(f))),
                None => format!("'{P}Nothing"),
            };
            let source = match mark {
                Some('!') => "SourceStrict",
                Some(_) => "SourceLazy",
                None => "NoSourceStrictness",
            };
            let is_strict = !is_newtype && (mark == Some('!') || (mark.is_none() && t.strict_data));
            let decided = if is_strict {
                "DecidedStrict"
            } else {
                "DecidedLazy"
            };
            let field_rep = if one {
                format!("{G}Par1")
            } else {
                format!("({G}Rec0 {ty})")
            };
            selectors.push(format!(
                "({G}S1 ('{G}MetaSel {name} '{G}NoSourceUnpackedness '{G}{source} '{G}{decided}) {field_rep})"
            ));
        }
        let fixity = if cd.child_rule(INFIX_CON).is_some() {
            let declared = cd
                .child_rule("ConId")
                .and_then(|c| t.fixities.get(&text(c)));
            let (prec, assoc) = declared.copied().unwrap_or((9, Assoc::Left));
            let assoc = match assoc {
                Assoc::Left => "Left",
                Assoc::Right => "Right",
                Assoc::Non => "Not",
            };
            format!("('{G}InfixI '{G}{assoc}Associative {prec})")
        } else {
            format!("'{G}PrefixI")
        };
        sums.push(format!(
            "({G}C1 ('{G}MetaCons {} {fixity} {}) {})",
            literal(bare_name(c)),
            promoted_bool(!fields.is_empty()),
            balanced(&selectors, ":*:", &format!("{G}U1"))
        ));
        let values: Vec<String> = (0..*n)
            .map(|i| format!("({G}M1 ({G}{field_ctor} a{i}))"))
            .collect();
        let product = format!("({G}M1 {})", balanced(&values, ":*:", &format!("{G}U1")));
        let value = injected(product, i, s.ctors.len());
        let con = pat(c, *n, "a");
        from.push_str(&format!("  {from_name} {con} = {G}M1 {value}\n"));
        to.push_str(&format!("  {to_name} ({G}M1 {value}) = {con}\n"));
    }
    if s.ctors.is_empty() {
        from = format!("  from x = {G}M1 (case x of {{ }})\n");
        to = format!("  to ({G}M1 x) = case x of {{ }}\n");
    }
    let rep = balanced(&sums, ":+:", &format!("{G}V1"));
    Ok(format!(
        "instance {G}{class} {ty} where\n  type {G}{rep_type} {ty} = {G}D1 ('{G}MetaData {} {} \"main\" {}) {rep}\n{from}{to}",
        literal(bare_name(&s.name)),
        literal(t.module),
        promoted_bool(is_newtype)
    ))
}
