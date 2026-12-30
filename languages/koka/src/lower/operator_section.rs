//! Expand sections in call arguments before type checking (ADRs 0383 and 0386).

use mimoid_lang_common::peghs::{CstNode, Span};

const SELECTOR_RECEIVER: &str = "$section-receiver";

pub(super) fn expand(root: &mut CstNode) {
    visit(root, false);
}

fn visit(node: &mut CstNode, inside_context: bool) {
    let starts_context = matches!(node.kind.as_str(), "Atom" | "Indexer") && node.has_token("ctx");
    for child in &mut node.children {
        visit(
            child,
            inside_context || (starts_context && child.kind == "NtlExpr"),
        );
    }
    if node.kind == "Argument" && !inside_context {
        let container = if let Some(index) = node.children.iter().position(|c| c.kind == "AExpr") {
            &mut node.children[index]
        } else {
            node
        };
        if let Some(expr) = container.children.iter_mut().find(|c| c.kind == "Expr")
            && let Some(lambda) = section_lambda(expr)
        {
            expr.children = vec![lambda];
        }
    }
}

fn section_lambda(expr: &CstNode) -> Option<CstNode> {
    let [basic] = expr.children.as_slice() else {
        return None;
    };
    let [op] = basic.children.as_slice() else {
        return None;
    };
    if basic.kind != "BasicExpr" || op.kind != "OpExpr" {
        return None;
    }
    if let Some((body, hole)) = selector_body(expr, op) {
        return Some(lambda(body, [SELECTOR_RECEIVER], [hole]));
    }

    let (operator, holes) = section_parts(op)?;
    let names = ["section-left", "section-right"];
    let [left, right] = std::array::from_fn(|index| {
        let span = holes[index].clone();
        let id = rule(
            "IdCon",
            span.clone(),
            vec![identifier(names[index], span.clone())],
        );
        let atom = rule("Atom", span.clone(), vec![id]);
        let app = rule("AppExpr", span.clone(), vec![atom]);
        rule("PrefixExpr", span, vec![app])
    });
    let mut body = expr.clone();
    body.children[0].children[0].children = vec![left, operator, right];

    Some(lambda(body, names, holes))
}

fn selector_body(expr: &CstNode, op: &CstNode) -> Option<(CstNode, Span)> {
    let [prefix] = op.children.as_slice() else {
        return None;
    };
    let [app] = prefix.children.as_slice() else {
        return None;
    };
    let [atom, suffix] = app.children.as_slice() else {
        return None;
    };
    let [wildcard] = atom.children.as_slice() else {
        return None;
    };
    let [dot, name] = suffix.children.as_slice() else {
        return None;
    };
    if prefix.kind != "PrefixExpr"
        || app.kind != "AppExpr"
        || atom.kind != "Atom"
        || wildcard.kind != "WildcardTok"
        || wildcard.text != "_"
        || suffix.kind != "DotSuffix"
        || dot.kind != "Dot"
        || name.kind != "IdCon"
    {
        return None;
    }

    let hole = wildcard.span.clone();
    let receiver = rule(
        "IdCon",
        hole.clone(),
        vec![identifier(SELECTOR_RECEIVER, hole.clone())],
    );
    let atom = rule("Atom", atom.span.clone(), vec![receiver]);
    let app = rule("AppExpr", app.span.clone(), vec![atom, suffix.clone()]);
    let prefix = rule("PrefixExpr", prefix.span.clone(), vec![app]);
    let mut body = expr.clone();
    body.children[0].children[0].children = vec![prefix];
    Some((body, hole))
}

fn lambda<const N: usize>(body: CstNode, names: [&str; N], holes: [Span; N]) -> CstNode {
    let span = body.span.clone();
    let params = names
        .into_iter()
        .zip(holes)
        .map(|(name, span)| {
            let pat = rule("PatAtom", span, vec![identifier(name, span)]);
            rule("Parameter", span, vec![rule("ParNormal", span, vec![pat])])
        })
        .collect();
    let def = rule(
        "FunDef",
        span.clone(),
        vec![rule("Parameters", span.clone(), params)],
    );
    let body = rule("BlockExpr", span.clone(), vec![body]);
    rule(
        "Lambda",
        span.clone(),
        vec![def, rule("BodyExpr", span, vec![body])],
    )
}

fn section_parts(op: &CstNode) -> Option<(CstNode, [Span; 2])> {
    match op.children.as_slice() {
        [left, operator, right] if operator.child_rule("BinOp").is_some() => {
            Some((operator.clone(), [hole_span(left)?, hole_span(right)?]))
        }
        // The identifier alphabet includes '-', so the lexer reads compact subtraction
        // as one wildcard. Split just this spelling in the argument position.
        [prefix] => {
            let wildcard = wildcard(prefix)?;
            if wildcard.text != "_-_" {
                return None;
            }
            let span = &wildcard.span;
            let mut first = span.start.clone();
            first.column += 1;
            first.offset += 1;
            let mut second = first.clone();
            second.column += 1;
            second.offset += 1;
            let left = Span {
                start: span.start.clone(),
                end: first.clone(),
            };
            let middle = Span {
                start: first,
                end: second.clone(),
            };
            let right = Span {
                start: second,
                end: span.end.clone(),
            };
            let op = token("OpTok", "-", middle.clone());
            let bin = rule("BinOp", middle.clone(), vec![op]);
            Some((rule("OperatorVar", middle, vec![bin]), [left, right]))
        }
        _ => None,
    }
}

fn hole_span(prefix: &CstNode) -> Option<Span> {
    let token = wildcard(prefix)?;
    (token.text == "_").then(|| token.span.clone())
}

fn wildcard(prefix: &CstNode) -> Option<&CstNode> {
    let [app] = prefix.children.as_slice() else {
        return None;
    };
    let [atom] = app.children.as_slice() else {
        return None;
    };
    let [wildcard] = atom.children.as_slice() else {
        return None;
    };
    (prefix.kind == "PrefixExpr"
        && app.kind == "AppExpr"
        && atom.kind == "Atom"
        && wildcard.is_token
        && wildcard.kind == "WildcardTok")
        .then_some(wildcard)
}

fn identifier(name: &str, span: Span) -> CstNode {
    rule(
        "QIdentifier",
        span.clone(),
        vec![token("VarIdTok", name, span)],
    )
}

fn token(kind: &str, text: &str, span: Span) -> CstNode {
    CstNode {
        is_token: true,
        kind: kind.to_owned(),
        label: None,
        text: text.to_owned(),
        span,
        children: Vec::new(),
    }
}

fn rule(kind: &str, span: Span, children: Vec<CstNode>) -> CstNode {
    CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span,
        children,
    }
}
