//! The expressions and patterns that the grammar reads and the lowering does not know (ADR 0277).

use crate::lower::{find_first_token_kind, split_exceptions};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeSet;

/// The errors of one file by position, in the order written.
pub(crate) type FormErrors = BTreeSet<(usize, usize, String)>;

/// The most characters of the source that a message quotes.
const QUOTE_MAX: usize = 60;

fn has(n: &CstNode, kind: &str) -> bool {
    n.children.iter().any(|c| c.kind == kind)
}

/// `ExtAttrs` is empty, attributes, or an extension such as `%foo`.
fn has_extension(n: &CstNode) -> bool {
    n.child_rules("ExtAttrs")
        .iter()
        .any(|c| c.collect_text().trim_start().starts_with('%'))
}

/// The two ends of `'a'..'z'`. OCaml has ranges of characters only.
pub(crate) fn char_range(pattern: &CstNode) -> Option<[&CstNode; 2]> {
    let ends = pattern.child_rules("SignedConstant");
    let ends: Vec<&CstNode> = ends
        .into_iter()
        .filter_map(|c| c.child_rule("Constant"))
        .filter(|c| find_first_token_kind(c, "CharLit").is_some())
        .collect();
    ends.try_into().ok()
}

/// The operator, variable, input and continuation body of a single variable binding.
pub(crate) fn variable_binding_operator(
    node: &CstNode,
) -> Option<(&CstNode, &CstNode, &CstNode, &CstNode)> {
    let operator = node.children.iter().find(|n| n.kind == "LetOpTok")?;
    let bindings = node.child_rule("LetopBindings")?;
    let [binding] = bindings.child_rules("LetopBindingBody").try_into().ok()?;
    let name = binding.child_rule("ValIdent")?.child_rule("Lid")?;
    let rhs = binding.child_rule("StrictBinding")?.child_rule("SeqExpr")?;
    Some((operator, name, rhs, node.child_rule("SeqExpr")?))
}

/// The name of the form of `n`, when the lowering does not know it.
fn unsupported_form(n: &CstNode) -> Option<&'static str> {
    if has_extension(n) {
        return Some("extension");
    }
    match n.kind.as_str() {
        "SeqExpr" if has(n, "AttrId") => Some("extension"),
        "LetBindings" if !has(n, "LetBindingsNoExt") => Some("extension"),
        "TupleElem" if !has(n, "OrExpr") => Some("labeled tuple"),
        "OpenExpr" if has(n, "LetOpTok") && variable_binding_operator(n).is_none() => {
            Some("binding operator")
        }
        "SimpleExpr" if has(n, "Hash") => Some("method call"),
        "SimpleDot" if has(n, "DotOpTok") => Some("index operator"),
        "SimpleAtom"
            if has(n, "ClassLongident") || has(n, "ClassStructure") || has(n, "LBraceLt") =>
        {
            Some("object")
        }
        "Extension" => {
            let id = n.child_rule("AttrId").map(CstNode::collect_text);
            match id.as_deref().map(str::trim) {
                Some("atomic.loc" | "extension_constructor") => None,
                _ => Some("extension"),
            }
        }
        "PatTuple" if has(n, "DotDot") => Some("partial tuple pattern"),
        "PatTupleElem" if !has(n, "PatCons") => Some("labeled tuple pattern"),
        "PatGen" if n.has_token("exception") => Some("exception pattern"),
        "PatGen" if n.has_token("effect") => Some("effect pattern"),
        "SimplePattern" if has(n, "DotDot") && char_range(n).is_none() => Some("range pattern"),
        "SignedConstant" if find_first_token_kind(n, "FloatLit").is_some() => Some("float pattern"),
        "SimpleDelimitedPattern" if has(n, "LBracketBar") => Some("array pattern"),
        _ => None,
    }
}

/// `unsupported <form> `<source>``, at the start of `n`.
pub(crate) fn form_error(form: &str, n: &CstNode) -> (usize, usize, String) {
    let mut text = String::new();
    push_source(n, &mut None, &mut text);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let quote: String = text.chars().take(QUOTE_MAX).collect();
    (
        n.span.start.line,
        n.span.start.column,
        format!("unsupported {form} `{quote}`"),
    )
}

/// The tokens of `n`, with a space where the source has something between two of them. `end`
/// is where the last token ended.
fn push_source(n: &CstNode, end: &mut Option<usize>, out: &mut String) {
    if n.is_token {
        if !n.text.is_empty() {
            if end.is_some_and(|end| end < n.span.start.offset) {
                out.push(' ');
            }
            out.push_str(&n.text);
            *end = Some(n.span.end.offset);
        }
    } else {
        n.children.iter().for_each(|c| push_source(c, end, out));
    }
}

/// Call `f` with the form of every node under `root` that the lowering does not know.
pub fn unsupported_forms(root: &CstNode, f: &mut dyn FnMut(&'static str, &CstNode)) {
    visit(root, &BTreeSet::new(), f);
}

/// `known` holds the `exception` patterns of the enclosing `match` cases (ADR 0278).
fn visit(
    root: &CstNode,
    known: &BTreeSet<*const CstNode>,
    f: &mut dyn FnMut(&'static str, &CstNode),
) {
    if root.is_token
        || matches!(
            root.kind.as_str(),
            "Attribute" | "PostItemAttribute" | "FloatingAttribute" | "CoreType"
        )
    {
        return;
    }
    if let Some(form) = unsupported_form(root)
        && !known.contains(&std::ptr::from_ref(root))
    {
        f(form, root);
    }
    let mut own = BTreeSet::new();
    if root.kind == "OpenExpr" && root.has_token("match") {
        for case in root
            .child_rules("MatchCases")
            .into_iter()
            .flat_map(|cases| cases.child_rules("MatchCase"))
        {
            let raised = case.child_rule("Pattern").map(split_exceptions);
            own.extend(
                raised
                    .into_iter()
                    .flat_map(|(_, r)| r)
                    .map(std::ptr::from_ref),
            );
        }
    }
    let below = if own.is_empty() { known } else { &own };
    root.children.iter().for_each(|c| visit(c, below, f));
}

/// One line for each error. The caller names the file of the first (ADR 0290); the others name
/// `file`. When the tree has a form of `unsupported_form`, `catch_all` is
/// false: the places where the lowering fell through say nothing more.
pub(crate) fn report(errors: &FormErrors, catch_all: bool, file: &str) -> String {
    let lines: Vec<String> = errors
        .iter()
        .filter(|(_, _, text)| {
            catch_all
                || !(text.starts_with("unsupported expression ")
                    || text.starts_with("unsupported pattern "))
        })
        .map(|(line, column, text)| format!("{line}:{column}: {text}"))
        .collect();
    lines.join(&format!("\n{file}:"))
}
