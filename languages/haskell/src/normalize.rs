//! Rewrites the parse tree so that type inference and lowering see one form of each
//! construct of Haskell 2010 that has several (ADR 0223).
//!
//! - `a!i = e`, a `!` right after a token, is an operator and not a bang pattern.
//! - `(x op y) z = e` becomes `op x y z = e`.
//! - The constructor of ``a :+ b``, ``a `C` b`` and `(:+) a b` becomes a `ConId` before its
//!   `ArgType`s; an `InfixCon` node stays where the declaration is infix.
//! - `data T a where C, D :: t -> T a` has a `ConDef` for each of `C` and `D`, with the
//!   `GadtResult` of its type (ADR 0183).
//! - `a + b` in a type becomes `(+) a b`, and the head of a declaration of a type operator
//!   becomes that of any other type (ADR 0183).
//! - `data T :: Type -> Type` has a `TyParam` for the arrow (ADR 0183).
//! - `f do x` becomes `f (do x)`, and `do {f} x` becomes `(do {f}) x` (ADR 0299).
//! - A field named `(<+>)` becomes a `VarId` or `QVarId` like any other.

use crate::infer::kinds::type_op_name;
use crate::infer::{is_conname, op_nodes, op_text, text};
use mimoid_lang_common::peghs::{CstNode, Span};

/// The node of a constructor declaration that is written infix.
pub(crate) const INFIX_CON: &str = "InfixCon";

pub(crate) fn normalize_tree(n: &mut CstNode) -> Result<(), String> {
    for c in n.children.iter_mut().filter(|c| !c.is_token) {
        normalize_tree(c)?;
    }
    match n.kind.as_str() {
        "OpExpr" | "LhsExpr" => {
            split_tight_bangs(n);
            if n.kind == "LhsExpr" {
                let apps = n.child_rules("AppExpr");
                if let Some(a) = apps.iter().find_map(|a| a.child_rule("TypeArg")) {
                    return Err(format!(
                        "the type argument '{}' in a definition is not supported",
                        text(a)
                    ));
                }
                prefix_definition(n);
            }
        }
        "AppExpr" => {
            check_tight(n, "LazyPat")?;
            check_type_args(n)?;
            parenthesize_blocks(n);
        }
        "LamExpr" => {
            check_tight(n, "LazyPat")?;
            check_tight(n, "BangPat")?;
        }
        "AsPat" => {
            if let Some(p) = n
                .child_rule("SimpleExpr")
                .filter(|p| p.child_rule("LazyPat").is_some())
            {
                return Err(format!(
                    "'{}' needs parentheses after '@', as in 'v@(~p)'",
                    text(p)
                ));
            }
        }
        "TypeExpr" | "Context" | "GadtArg" | "GadtResult" => type_operators(n),
        "FamilyInst" | "FamilyEquation" => {
            star_family(n);
            type_operators(n);
        }
        "TypeAtom" => operator_atom(n),
        "InstBody" => operator_head(n, "OpInstHead"),
        "TypeDecl" | "ClassBody" | "FamilyDecl" | "DataFamily" => operator_head(n, "OpHead"),
        "ConDef" => constructor(n),
        "PatternSynAt" => pattern_synonym(n),
        // `pattern (:<|)` and `pattern (M.:<|)`.
        "ExportItem" => rename(n, "Operator", "QConId"),
        "ImportItem" => rename(n, "Operator", "ConId"),
        "DataDecl" | "NewtypeDecl" => {
            operator_head(n, "OpHead");
            kind_parameters(n);
            gadt_constructors(n);
        }
        "FieldDecl" => rename(n, "Operator", "VarId"),
        "FieldBind" => rename(n, "Operator", "QVarId"),
        _ => {}
    }
    Ok(())
}

fn rule(kind: &str, children: Vec<CstNode>) -> CstNode {
    let span = Span {
        start: children.first().map(|c| c.span.start).unwrap_or_default(),
        end: children.last().map(|c| c.span.end).unwrap_or_default(),
    };
    CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span,
        children,
    }
}

fn rename(n: &mut CstNode, from: &str, to: &str) {
    for c in &mut n.children {
        if !c.is_token && c.kind == from {
            to.clone_into(&mut c.kind);
        }
    }
}

fn last_token(n: &CstNode) -> Option<&CstNode> {
    if n.is_token {
        return Some(n);
    }
    n.children.iter().rev().find_map(last_token)
}

/// `n` starts right where the last token of `before` ends. Rules also span the white space
/// after their tokens, so only the token tells.
fn is_tight(before: &CstNode, n: &CstNode) -> bool {
    last_token(before).is_some_and(|t| t.span.end.offset == n.span.start.offset)
}

/// The argument of `app` that is a tight `pattern`, if there is one.
fn tight_argument(app: &CstNode, pattern: &str) -> Option<usize> {
    (1..app.children.len()).find(|&i| {
        let c = &app.children[i];
        c.child_rule(pattern).is_some_and(|p| {
            p.span.start.offset == c.span.start.offset
                && !app.children[i - 1].is_token
                && is_tight(&app.children[i - 1], c)
        })
    })
}

fn check_tight(n: &CstNode, pattern: &str) -> Result<(), String> {
    let Some(i) = tight_argument(n, pattern) else {
        return Ok(());
    };
    let c = &n.children[i];
    let mark = if pattern == "LazyPat" { '~' } else { '!' };
    Err(format!(
        "'{mark}' right after '{}' is an operator, not the start of the pattern '{}' (put a space before it)",
        text(&n.children[i - 1]),
        text(c)
    ))
}

/// A type argument needs white space before its `@`.
fn check_type_args(app: &CstNode) -> Result<(), String> {
    match app
        .children
        .windows(2)
        .find(|w| w[1].kind == "TypeArg" && is_tight(&w[0], &w[1]))
    {
        Some(w) => Err(format!(
            "the type argument '{}' needs white space before '@'",
            text(&w[1])
        )),
        None => Ok(()),
    }
}

/// `f x!y z` is `(f x) ! (y z)`.
fn split_tight_bangs(n: &mut CstNode) {
    let has_tight = |c: &CstNode| {
        let app = if c.kind == "NegTerm" {
            c.child_rule("AppExpr")
        } else {
            Some(c)
        };
        app.is_some_and(|a| a.kind == "AppExpr" && tight_argument(a, "BangPat").is_some())
    };
    if !n.children.iter().any(has_tight) {
        return;
    }
    let mut out = Vec::new();
    for mut c in std::mem::take(&mut n.children) {
        if c.kind == "NegTerm" {
            // Only the first operand keeps a leading `-`.
            let mut sign: Vec<CstNode> = Vec::new();
            for part in std::mem::take(&mut c.children) {
                if part.kind != "AppExpr" {
                    sign.push(part);
                    continue;
                }
                for piece in split_app(part) {
                    if piece.kind == "AppExpr" {
                        sign.push(piece);
                        out.push(rule("NegTerm", std::mem::take(&mut sign)));
                    } else {
                        out.push(piece);
                    }
                }
            }
        } else if c.kind == "AppExpr" {
            out.extend(split_app(c));
        } else {
            out.push(c);
        }
    }
    n.children = out;
}

fn split_app(mut app: CstNode) -> Vec<CstNode> {
    let mut out = Vec::new();
    while let Some(i) = tight_argument(&app, "BangPat") {
        let mut rest = app.children.split_off(i);
        let mut bang = rest.remove(0);
        out.push(rule("AppExpr", std::mem::take(&mut app.children)));
        let mut parts = std::mem::take(&mut bang.children)
            .into_iter()
            .flat_map(|mut c| {
                if c.kind == "BangPat" {
                    std::mem::take(&mut c.children)
                } else {
                    vec![c]
                }
            });
        let mark: Vec<CstNode> = parts.by_ref().take(1).collect();
        out.push(rule("InfixOp", vec![rule("Operator", mark)]));
        app = rule("AppExpr", parts.chain(rest).collect());
    }
    out.push(app);
    out
}

/// The parts of an operator definition: the operator, and the patterns before and after it.
type Head = (CstNode, Vec<CstNode>);

fn is_operator(n: &CstNode) -> bool {
    (n.is_token && n.text.trim() == "$") || (!n.is_token && n.kind == "InfixOp")
}

/// The first operator of `parts` that is not a constructor.
fn variable_operator(parts: &[CstNode]) -> Option<usize> {
    parts
        .iter()
        .position(|c| is_operator(c) && !is_conname(&op_text(c)))
}

/// Rewrites `(x op y) z` and `x : xs op y` to `op x (y) z`. The plain `x op y` stays.
fn prefix_definition(lhs: &mut CstNode) {
    let operators = lhs.children.iter().filter(|c| is_operator(c)).count();
    let head = match operators {
        0 => match lhs.children.as_slice() {
            [app] => nested_head(app),
            _ => None,
        },
        1 => None,
        _ => variable_operator(&lhs.children).map(|i| split_head(&lhs.children, i)),
    };
    let Some((op, args)) = head else { return };
    let mut terms = vec![rule("SimpleExpr", vec![op])];
    terms.extend(args);
    lhs.children = vec![rule("AppExpr", terms)];
}

/// The definition head of `(head) z …`; `None` when `app` is not one, as in the pattern
/// `(C a b)`.
fn nested_head(app: &CstNode) -> Option<Head> {
    let (first, rest) = app.children.split_first()?;
    if rest.is_empty() || first.child_rule("RecordBraces").is_some() {
        return None;
    }
    let be = first.child_rule("BracketedExpr")?;
    let [e] = be.child_rules("Expr")[..] else {
        return None;
    };
    // An operator section or a type annotation is not a definition.
    if !op_nodes(be).is_empty() || e.child_rule("TypeExpr").is_some() {
        return None;
    }
    let oe = e.child_rule("OpExpr")?;
    let (op, mut args) = if let Some(i) = variable_operator(&oe.children) {
        split_head(&oe.children, i)
    } else {
        let [nt] = oe.children.as_slice() else {
            return None;
        };
        let [app] = nt.children.as_slice() else {
            return None;
        };
        prefix_head(app)?
    };
    args.extend(rest.iter().cloned());
    Some((op, args))
}

/// The head of `f x …` in parentheses.
fn prefix_head(app: &CstNode) -> Option<Head> {
    let (first, rest) = app.children.split_first()?;
    let Some(name) = first.child_rule("QName") else {
        return nested_head(app);
    };
    if rest.is_empty()
        || first.child_rule("RecordBraces").is_some()
        || is_conname(&crate::infer::name_of(name))
    {
        return None;
    }
    Some((name.clone(), rest.to_vec()))
}

fn split_head(parts: &[CstNode], i: usize) -> Head {
    let op = &parts[i];
    let name = if op.is_token {
        vec![op.clone()]
    } else {
        op.children
            .iter()
            .filter(|c| c.kind != "Backtick")
            .cloned()
            .collect()
    };
    let mut name = rule("QName", name);
    name.span = op.span;
    (name, vec![operand(&parts[..i]), operand(&parts[i + 1..])])
}

/// The operands and operators `parts` as one argument.
fn operand(parts: &[CstNode]) -> CstNode {
    if let [one] = parts {
        let app = if one.kind == "NegTerm" && one.children.len() == 1 {
            &one.children[0]
        } else {
            one
        };
        if app.kind == "AppExpr"
            && let [simple] = app.children.as_slice()
            && simple.kind == "SimpleExpr"
        {
            return simple.clone();
        }
    }
    let terms = parts
        .iter()
        .map(|p| {
            if p.kind == "AppExpr" {
                rule("NegTerm", vec![p.clone()])
            } else {
                p.clone()
            }
        })
        .collect();
    let expr = rule("Expr", vec![rule("OpExpr", terms)]);
    rule("SimpleExpr", vec![rule("BracketedExpr", vec![expr])])
}

/// Puts the blocks in an application in parentheses. A block alone stays as it is.
fn parenthesize_blocks(app: &mut CstNode) {
    if app.children.len() < 2 {
        return;
    }
    for c in &mut app.children {
        if matches!(
            c.kind.as_str(),
            "CaseExpr" | "DoExpr" | "LetExpr" | "IfExpr" | "LamExpr"
        ) {
            let block = std::mem::replace(c, rule("SimpleExpr", Vec::new()));
            *c = operand(&[rule("AppExpr", vec![block])]);
        }
    }
}

/// Puts the constructors of the `where` form of a data type in `ConDef` nodes.
fn gadt_constructors(dd: &mut CstNode) {
    let Some(at) = dd.children.iter().position(|c| c.kind == "BlockAfter") else {
        return;
    };
    let block = dd.children.remove(at);
    for con in block.child_rules("GadtCon") {
        for name in con.child_rules("GadtName") {
            let mut parts = name.children.clone();
            for c in con.children.iter().filter(|c| !c.is_token) {
                match c.kind.as_str() {
                    "Forall" | "Context" | "FieldDecl" | "GadtResult" => parts.push(c.clone()),
                    "GadtArg" => parts.push(con_arg(c.clone())),
                    _ => {}
                }
            }
            let mut cd = rule("ConDef", parts);
            constructor(&mut cd);
            dd.children.push(cd);
        }
    }
}

/// The name of a type operator: the type constructor, or the type variable between backticks.
fn type_op_node(mut op: CstNode) -> CstNode {
    let is_var = type_op_name(&op).starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
    let parts = op.children.drain(..).filter(|c| c.kind != "Backtick");
    rule(if is_var { "VarId" } else { "QConId" }, parts.collect())
}

/// An operand of a type operator as an argument.
fn type_operand(app: CstNode) -> CstNode {
    match &app.children[..] {
        [atom] if atom.kind == "TypeAtom" => atom.clone(),
        _ => rule("TypeAtom", vec![rule("TypeExpr", vec![app])]),
    }
}

/// `a + b` becomes `(+) a b`. With more operators, whose fixities are not known here, a
/// `TypeApp` has a `TypeOpApp` with the operands and the operators.
fn type_operators(n: &mut CstNode) {
    if !n.children.iter().any(|c| c.kind == "TypeOps") {
        return;
    }
    let mut out: Vec<CstNode> = Vec::new();
    for mut c in std::mem::take(&mut n.children) {
        if c.kind != "TypeOps" {
            out.push(c);
            continue;
        }
        let end = c.span.end;
        let mut parts: Vec<CstNode> = out.pop().into_iter().chain(c.children.drain(..)).collect();
        let start = parts[0].span.start;
        let mut app = if parts.len() == 3 {
            let op = rule("TypeAtom", vec![type_op_node(parts.remove(1))]);
            let sides = parts.into_iter().map(type_operand);
            rule("TypeApp", std::iter::once(op).chain(sides).collect())
        } else {
            rule("TypeApp", vec![rule("TypeOpApp", parts)])
        };
        app.span = Span { start, end };
        out.push(app);
    }
    n.children = out;
}

/// `t1 * t2` on the left of an instance of a type family is always the operator `*`.
fn star_family(n: &mut CstNode) {
    let Some(app) = n.children.iter_mut().find(|c| c.kind == "TypeApp") else {
        return;
    };
    let star = |a: &CstNode| a.child_rule("TypeStar").is_some();
    if let Some(at) = app.children.iter().position(star).filter(|i| *i > 0) {
        let right = app.children.split_off(at + 1);
        let mut star = app.children.remove(at);
        let op = rule("QConId", std::mem::take(&mut star.children));
        let left = rule("TypeApp", std::mem::take(&mut app.children));
        let args = [left, rule("TypeApp", right)].map(type_operand);
        app.children = vec![rule("TypeAtom", vec![op])];
        app.children.extend(args);
    }
}

/// `(+)` in a type is a type constructor.
fn operator_atom(n: &mut CstNode) {
    if let Some(i) = n.children.iter().position(|c| c.kind == "TypeOp") {
        let op = n.children.remove(i);
        n.children = vec![type_op_node(op)];
    }
}

/// The head `a + b` or `(+) a b` of a declaration, a node `kind`, becomes the name and the
/// parameters or the arguments, as for a name with letters.
fn operator_head(n: &mut CstNode, kind: &str) {
    let Some(at) = n.children.iter().position(|c| c.kind == kind) else {
        return;
    };
    let mut head = n.children.remove(at);
    let mut name = None;
    let mut args = Vec::new();
    for c in head.children.drain(..) {
        match c.kind.as_str() {
            "TypeOp" | "HeadOp" => {
                let mut op = type_op_node(c);
                if kind == "OpHead" {
                    op.kind = "ConId".into();
                }
                name = Some(op);
            }
            "TyParam" | "TypeAtom" => args.push(c),
            "TypeApp" => args.push(type_operand(c)),
            _ => {}
        }
    }
    n.children.splice(at..at, name.into_iter().chain(args));
}

/// `data T a :: K -> Type` has a parameter for each arrow of its kind.
fn kind_parameters(n: &mut CstNode) {
    let Some(at) = n.children.iter().position(|c| c.kind == "KindSig") else {
        return;
    };
    let sig = &n.children[at];
    let arrows = sig.child_rule("TypeExpr").map_or(0, |te| {
        let tokens = te.children.iter().filter(|c| c.is_token);
        tokens.filter(|c| c.text.trim() == "->").count()
    });
    let params = (0..arrows).map(|i| {
        let mut name = rule("TEXT", Vec::new());
        name.is_token = true;
        name.text = format!("kind_{i}");
        name.span = sig.span;
        rule("TyParam", vec![rule("VarId", vec![name])])
    });
    let params: Vec<CstNode> = params.collect();
    n.children.splice(at..at, params);
}

fn constructor(cd: &mut CstNode) {
    let Some(infix) = cd.children.iter().position(|c| c.kind == "InfixConDef") else {
        rename(cd, "ConSym", "ConId");
        return;
    };
    let mut node = cd.children.remove(infix);
    let mut args = Vec::new();
    for c in std::mem::take(&mut node.children) {
        match c.kind.as_str() {
            "ConOp" => {
                cd.children.push(infix_name(&c));
                cd.children.push(rule(INFIX_CON, Vec::new()));
            }
            "ConArg" => args.push(con_arg(c)),
            _ => {}
        }
    }
    cd.children.extend(args);
}

/// The `ConId` of the operator, or of the name between backticks, in a `ConOp`.
fn infix_name(op: &CstNode) -> CstNode {
    let parts = op.children.iter().filter(|c| c.kind != "Backtick");
    let mut name = rule("ConId", parts.cloned().collect());
    name.span = op.span;
    name
}

/// The name of a pattern synonym, whichever way it is written, becomes a `ConId` with its
/// arguments after it (ADR 0199).
fn pattern_synonym(n: &mut CstNode) {
    rename(n, "ConSym", "ConId");
    let Some(at) = n.children.iter().position(|c| c.kind == "PatternSynInfix") else {
        return;
    };
    let infix = n.children.remove(at);
    let args = infix.child_rules("SimpleExpr").into_iter().cloned();
    let args = rule("PatternSynArgs", args.collect());
    let name = infix.child_rule("ConOp").map(infix_name);
    n.children.splice(at..at, name.into_iter().chain([args]));
}

/// `!T a` as the `ArgType` `!(T a)`.
fn con_arg(mut arg: CstNode) -> CstNode {
    let parts = std::mem::take(&mut arg.children)
        .into_iter()
        .map(|c| {
            if c.kind == "TypeApp" {
                rule("TypeAtom", vec![rule("TypeExpr", vec![c])])
            } else {
                c
            }
        })
        .collect();
    rule("ArgType", parts)
}
