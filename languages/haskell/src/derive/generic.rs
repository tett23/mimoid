//! `deriving Generic` (ADR 0221).

use super::functor::field_types_at;
use super::{P, Stock, bare_name, pat, text};
use crate::normalize::INFIX_CON;
use crate::types::Assoc;
use mimoid_lang_common::peghs::CstNode;

/// `parts` in halves, of which the right one has one more part if their number is odd.
fn balanced(parts: &[String], op: &str, none: &str) -> String {
    match parts {
        [] => none.to_owned(),
        [one] => one.clone(),
        _ => {
            let (l, r) = parts.split_at(parts.len() / 2);
            let (l, r) = (balanced(l, op, none), balanced(r, op, none));
            format!("({l} {P}{op} {r})")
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
        format!("({P}L1 {})", injected(e, i, left))
    } else {
        format!("({P}R1 {})", injected(e, i - left, n - left))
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

pub(super) fn derive(t: &Stock<'_>) -> Result<String, String> {
    let s = t.shape;
    let is_newtype = t.dd.kind == "NewtypeDecl";
    let args = t.args.clone().unwrap_or_else(|| s.params.clone());
    let ty = if args.is_empty() {
        s.name.clone()
    } else {
        format!("({} {})", s.name, args.join(" "))
    };
    let mut sums = Vec::new();
    let (mut from, mut to) = (String::new(), String::new());
    for (i, (cd, (c, n, fields))) in t.dd.child_rules("ConDef").iter().zip(&s.ctors).enumerate() {
        let types = field_types_at(cd, &s.params, &args, t.synonyms).ok_or_else(|| {
            format!(
                "cannot derive an instance of 'Generic' for '{}': a field of the constructor '{c}' has a type that is not supported",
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
            selectors.push(format!(
                "({P}S1 ('{P}MetaSel {name} '{P}NoSourceUnpackedness '{P}{source} '{P}{decided}) ({P}Rec0 {ty}))"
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
            format!("('{P}InfixI '{P}{assoc}Associative {prec})")
        } else {
            format!("'{P}PrefixI")
        };
        sums.push(format!(
            "({P}C1 ('{P}MetaCons {} {fixity} {}) {})",
            literal(bare_name(c)),
            promoted_bool(!fields.is_empty()),
            balanced(&selectors, ":*:", &format!("{P}U1"))
        ));
        let values: Vec<String> = (0..*n).map(|i| format!("({P}M1 ({P}K1 a{i}))")).collect();
        let product = format!("({P}M1 {})", balanced(&values, ":*:", &format!("{P}U1")));
        let value = injected(product, i, s.ctors.len());
        let con = pat(c, *n, "a");
        from.push_str(&format!("  from {con} = {P}M1 {value}\n"));
        to.push_str(&format!("  to ({P}M1 {value}) = {con}\n"));
    }
    if s.ctors.is_empty() {
        from = format!("  from x = {P}M1 (case x of {{ }})\n");
        to = format!("  to ({P}M1 x) = case x of {{ }}\n");
    }
    let rep = balanced(&sums, ":+:", &format!("{P}V1"));
    Ok(format!(
        "instance {P}Generic {ty} where\n  type {P}Rep {ty} = {P}D1 ('{P}MetaData {} {} \"main\" {}) {rep}\n{from}{to}",
        literal(bare_name(&s.name)),
        literal(t.module),
        promoted_bool(is_newtype)
    ))
}
